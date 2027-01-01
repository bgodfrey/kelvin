mod answer;
pub(super) mod gallery;
pub(crate) mod chat;
pub(in crate::shell) mod glyph;
pub(super) mod images;
mod jobs;
mod line;
pub(in crate::shell) mod menus;
mod place;
mod points;
mod profiles;
mod review;
mod routines;
mod save;
pub mod scenes;
pub mod store;
pub(in crate::shell) mod tasks;
pub(crate) use tasks::after_setup;
#[cfg(test)]
mod tests;
pub(in crate::shell) mod view;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::TryRecvError;

use rune::TextEdit;
use serde_json::Value;

pub use line::Line;
pub use place::{covered_above, covered_below, layer, occupies_palette, palette_button};
pub use review::preview_hidden;
pub(in crate::shell) use review::{accept_or_review, inspector as review_inspector, reset_review, review_in_dock, review_marker, review_panel};
pub(super) use view::WIDTH;

use kelvin_ax::access::Level;

use super::{State, dock};
use super::model::AgentMode;
use kelvin_ax::programs::{accounts, agents, models, run};
use agents::{Agent, Ask};
use run::{Ended, Process, Said};
use store::{History, Outcome, Turn};

const STEP_WORDS: usize = 64;
pub const LIFT: f32 = super::frame::ABOVE_PALETTE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Menu {
    Provider,
    Model,
    Effort,
    Mode,
    History,
    Edits,
}

#[derive(Clone)]
pub struct Home {
    pub store: PathBuf,
    pub work: PathBuf,
    pub config: PathBuf,
    pub dirs: Vec<PathBuf>,
    pub kelvin: Option<PathBuf>,
}

impl Home {
    pub fn of_this_computer() -> Home {
        let base = kelvin_plugins::config_dir().join("agent");
        let dirs = agents::search_dirs(std::env::var_os("PATH").as_deref(), std::env::home_dir().as_deref());
        Home { store: base.join("conversations"), work: base.join("work"), config: base.join("agents.json"), kelvin: kelvin_cli(&dirs), dirs }
    }

    #[cfg(test)]
    pub fn in_folder(base: &Path, dirs: Vec<PathBuf>, kelvin: Option<PathBuf>) -> Home {
        Home { store: base.join("store"), work: base.join("work"), config: base.join("agents.json"), dirs, kelvin }
    }
}

fn kelvin_cli(dirs: &[PathBuf]) -> Option<PathBuf> {
    let name = if cfg!(windows) { "kelvin.exe" } else { "kelvin" };
    let exe = std::env::current_exe().ok();
    let beside = exe.iter().flat_map(|exe| exe.ancestors().skip(1).take(2)).map(|dir| dir.join(name)).find(|path| path.is_file());
    beside.or_else(|| agents::find_program("kelvin", dirs))
}

pub struct Running {
    process: Process,
    pub run: String,
    pub started: f64,
    pub sessions: Vec<u64>,
    reader_done: bool,
    fresh: bool,
    key: String,
    failed: Option<String>,
}

pub struct Warm {
    process: Process,
    pub run: String,
    sessions: Vec<u64>,
    key: String,
    project: PathBuf,
}

#[derive(Default)]
pub struct Bar {
    pub open: bool,
    docked: bool,
    workspace: Option<tasks::Workspace>,
    jobs: jobs::Pool,
    profiles: profiles::Profiles,
    routines: routines::Watch,
    chat_width: f32,
    scrolled_up: bool,
    expanded_steps: std::collections::HashSet<usize>,
    shown_points: std::collections::HashSet<usize>,
    sent: bool,
    menu: Option<Menu>,
    catalog: models::Catalog,
    listed: HashMap<String, Result<models::Catalog, String>>,
    listing: Option<(String, std::sync::mpsc::Receiver<Result<models::Catalog, String>>)>,
    pub preview_off: Option<u64>,
    pub edit_at: usize,
    issue_at: Option<usize>,
    pub edit: TextEdit,
    pictures: images::Draft,
    picture_drafts: HashMap<(Option<PathBuf>, u64), images::Draft>,
    last_images: Vec<images::Picture>,
    gallery: gallery::Gallery,
    pub home: Option<Home>,
    pub agents: Vec<Agent>,
    needs_access: Vec<Agent>,
    pub chosen: usize,
    pub problem: Option<String>,
    pub project: Option<PathBuf>,
    pub history: History,
    journal: store::Journal,
    pub running: Option<Running>,
    pub warm: Option<Warm>,
    warm_search: bool,
    pub level: Level,
    save: save::SaveAs,
}

pub(crate) fn carry_conversation(s: &mut State, from: &Path, to: &Path) {
    let bar = &mut s.agent_bar;
    let active = bar.project.as_deref() == Some(from) && bar.journal.loaded;
    if active { bar.keep_draft(); }
    let Some(home) = &bar.home else { return };
    let source = if active {
        Some(&bar.history)
    } else {
        bar.journal.unsaved.get(&store::file_for(&home.store, from))
    };
    if store::carry(&home.store, from, to, source).is_err() {
        s.say(super::feedback::Kind::SaveFailed, "Could not move the conversations", "They stay with the old project. Check that the disk has room and that Kelvin can write to its settings folder.");
    }
}

impl Drop for Bar {
    fn drop(&mut self) {
        if self.journal.loaded && (self.journal.due.is_some() || self.draft_changed()) {
            self.save();
        }
        self.journal.retry(true);
        if let Some(problem) = &self.journal.problem {
            eprintln!("kelvin: {problem}");
        }
    }
}

impl Bar {
    fn choice(&self) -> models::Choice {
        self.agent().and_then(|agent| self.history.active.choices.get(&agent.session_key())).cloned().unwrap_or_default()
    }

    fn keep_pictures(&mut self) {
        if !self.pictures.is_empty() {
            self.picture_drafts.insert((self.project.clone(), self.history.active.id), std::mem::take(&mut self.pictures));
        }
    }

    fn file(&self) -> Option<PathBuf> {
        let store = &self.home.as_ref()?.store;
        Some(match &self.project {
            Some(project) => store::file_for(store, project),
            None => store.join("ideas.json"),
        })
    }

    fn draft_changed(&self) -> bool {
        self.history.active.draft != self.edit.text || self.pictures.changed(&self.history.active.draft_images)
    }

    fn keep_draft(&mut self) {
        self.history.active.draft.clone_from(&self.edit.text);
        if let Some(home) = &self.home && let Err(problem) = self.pictures.save(&home.store, &mut self.history.active.draft_images) {
            self.problem = Some(problem);
        }
    }

    fn save(&mut self) {
        self.keep_draft();
        if let Some(file) = self.file() {
            self.journal.due = None;
            self.journal.save(file, &self.history);
        }
    }

    fn select_account(&mut self) {
        self.history.active.agent = self.agent().map(|agent| agent.name.clone());
        self.history.active.account = self.agent().map(Agent::key);
    }

    pub fn agent(&self) -> Option<&Agent> {
        self.agents.get(self.chosen)
    }

    fn catalog(&self) -> &models::Catalog {
        match self.agent() {
            Some(agent) if agent.lists_models() => self.listed.get(&agent.key()).and_then(|listed| listed.as_ref().ok()).unwrap_or(&self.catalog),
            _ => &self.catalog,
        }
    }

    fn model_list_problem(&self) -> Option<&str> {
        self.listed.get(&self.agent()?.key())?.as_ref().err().map(String::as_str)
    }

    pub fn turn(&mut self) -> Option<&mut Turn> {
        self.history.active.turns.last_mut().filter(|turn| turn.outcome == Outcome::Running)
    }

    pub(in crate::shell) fn enable(&mut self, key: &str, enable: bool) {
        let (from, to) = if enable { (&mut self.needs_access, &mut self.agents) } else { (&mut self.agents, &mut self.needs_access) };
        if let Some(index) = from.iter().position(|agent| agent.key() == key) {
            to.push(from.remove(index));
            self.remember_agent();
        }
    }

    pub(in crate::shell) fn scan(&mut self) {
        let home = self.home.get_or_insert_with(Home::of_this_computer);
        self.listed.clear();
        self.listing = None;
        self.catalog = models::Catalog::default();
        self.problem = None;
        let found = match accounts::list(&home.config, &home.dirs) {
            Ok(found) => found,
            Err(error) => {
                self.problem = Some(format!("Could not read the account list. {error}"));
                agents::detect(&home.dirs)
            }
        };
        let own = match agents::configured(&home.config, &home.dirs, |name| std::env::var(name).ok()) {
            Ok(own) => own,
            Err(problem) => {
                self.problem = Some(problem.to_string());
                Vec::new()
            }
        };
        self.level = agents::level(&home.config).unwrap_or(Level::Read);
        let mut listed = agents::listed(found, own);
        listed.retain(|agent| agent.like != agents::Like::Acp || agent.lists_models());
        for agent in &mut listed { agent.use_search_path(&home.dirs); }
        let access = super::bots::allowed(home);
        (self.agents, self.needs_access) = listed.into_iter().partition(|agent| access.permits(agent));
        self.reload_bots();
        self.remember_agent();
    }

    fn remember_agent(&mut self) {
        let chat = &self.history.active;
        self.chosen = match (&chat.account, &chat.agent) {
            (Some(key), _) => self.agents.iter().position(|agent| agent.key() == *key).unwrap_or(self.agents.len()),
            (_, Some(name)) => self.agents.iter().position(|agent| &agent.name == name && accounts::profile_id(agent).is_none()).unwrap_or(self.agents.len()),
            _ => 0,
        };
        self.bot_defaults(chat.bot);
    }
}

fn project_of(s: &State) -> Option<PathBuf> {
    let engine = s.engine.as_ref()?;
    engine.project.as_ref().map(|project| project.path.clone()).or_else(|| Some(engine.design().dir.clone()).filter(|dir| !dir.as_os_str().is_empty()))
}

pub(super) fn follow_project(s: &mut State) {
    let project = project_of(s);
    if s.agent_bar.project == project && s.agent_bar.journal.loaded {
        return;
    }
    stop_all(s);
    let bar = &mut s.agent_bar;
    bar.home.get_or_insert_with(Home::of_this_computer);
    let focused = bar.edit.focused;
    let initial = (!bar.journal.loaded && !bar.edit.text.is_empty()).then(|| bar.edit.text.clone());
    if bar.journal.loaded && (bar.journal.due.is_some() || bar.draft_changed()) {
        bar.save();
    }
    if bar.journal.loaded { bar.keep_pictures(); }
    bar.project = project;
    let file = bar.file().expect("the agent folder is set");
    let (history, problem) = match bar.journal.unsaved.get(&file) {
        Some(history) => (history.clone(), None),
        None => History::load(&file, bar.project.as_deref().unwrap_or(Path::new(""))),
    };
    bar.journal.loaded = true;
    bar.history = history;
    if let Some(text) = initial && bar.history.active.draft != text {
        if !bar.history.active.draft.is_empty() || !bar.history.active.draft_images.is_empty() || !bar.history.active.turns.is_empty() {
            let id = bar.history.next_id();
            let old = std::mem::replace(&mut bar.history.active, store::Conversation { id, ..Default::default() });
            bar.history.saved.push(old);
        }
        bar.history.active.draft = text;
        bar.journal.due = Some(s.ui.now);
    }
    if problem.is_some() {
        bar.problem = problem;
    }
    restore_chat(s);
    jobs::recover_boards(&mut s.agent_bar);
    s.agent_bar.edit.focused = focused;
}

fn restore_chat(s: &mut State) {
    let bar = &mut s.agent_bar;
    bar.pictures = bar.picture_drafts.remove(&(bar.project.clone(), bar.history.active.id)).unwrap_or_else(|| {
        let mut pictures = images::Draft::default();
        if let Some(home) = &bar.home && let Err(problem) = pictures.restore(&home.store, &bar.history.active.draft_images) {
            bar.problem = Some(problem);
        }
        pictures
    });
    bar.last_images.clear();
    gallery::restore(bar, s.waker.clone());
    bar.edit = TextEdit::new(&bar.history.active.draft);
    bar.menu = None;
    bar.edit_at = 0;
    bar.scrolled_up = false;
    bar.save.clear();
    bar.expanded_steps.clear();
    bar.shown_points.clear();
    bar.remember_agent();
    s.doc.agent.mode = bar.history.active.mode;
}

pub(crate) enum Offer {
    Waiting(f64),
    Scanning(std::sync::mpsc::Receiver<Option<String>>),
}

pub(crate) fn agent_offer(s: &mut State, now: f64, tx: &mut rune::Tx) -> bool {
    if !crate::ai_switch::on(s) { return false; }
    let Some(offer) = &s.receipt.offer else { return false };
    if s.agent_bar.open || s.agent_bar.sent || s.first_run.is_some() || s.engine.is_none() {
        s.receipt.offer = None;
        return false;
    }
    if !s.ui.toasts.is_empty() {
        return false;
    }
    match offer {
        Offer::Waiting(due) if now < *due => tx.wake_at(*due),
        Offer::Waiting(_) => {
            let Some(wake) = s.waker.clone() else { return false };
            let (send, receive) = std::sync::mpsc::channel();
            s.receipt.offer = Some(Offer::Scanning(receive));
            kelvin_engine::threads::run_on_thread_or_here("kelvin-agent-offer", move || {
                let mut bar = Bar::default();
                bar.scan();
                let _ = send.send(bar.agent().map(|agent| agent.name.clone()));
                wake();
            });
        }
        Offer::Scanning(result) => {
            let name = match result.try_recv() {
                Err(TryRecvError::Empty) => return false,
                Err(TryRecvError::Disconnected) => None,
                Ok(name) => name,
            };
            s.receipt.offer = None;
            if let Some(name) = name {
                let ledger = crate::ledger::read();
                if !ledger.agents.contains_key("offered") && !ledger.agents.contains_key("first_message") {
                    crate::ledger::record(crate::ledger::Event::Agent { stage: "found".into() });
                    offer_toast(s, &name);
                    crate::ledger::record(crate::ledger::Event::Agent { stage: "offered".into() });
                    return true;
                }
            }
        }
    }
    false
}

fn offer_toast(s: &mut State, name: &str) {
    s.say_with_action(format!("{name} is on this computer."), "Ask it about your board. It sees the board through Kelvin and changes nothing until you accept.", ("Open the agent bar", super::keymap::Action::AgentBar));
}

pub(crate) fn onboarding_preview(s: &State, width: f32) -> Option<rune::El> {
    view::line_view(s, line::of(s), width.clamp(0.0, view::WIDTH))
}

pub fn toggle(s: &mut State) {
    if s.tour_agent_intro() {
        s.agent_bar.open = !s.agent_bar.open;
        return;
    }
    if s.tour_closed() {
        return;
    }
    if s.agent_bar.open {
        close(s);
        return;
    }
    if s.agent_bar.running.is_none() {
        s.agent_bar.scan();
    }
    follow_project(s);
    if let Some(&(session, _, _)) = s.agents.sessions.last() {
        s.agent_bar.level = s.level_of(session);
    }
    if !s.agent_bar.agents.is_empty() {
        crate::ledger::record(crate::ledger::Event::Agent { stage: "found".into() });
    }
    s.agent_bar.sent = crate::ledger::read().agents.contains_key("first_message");
    dock::keeping_still(s, |s| {
        s.agent_bar.open = true;
        s.agent_bar.menu = None;
    });
    s.agent_bar.edit.focused = true;
    if s.agent_bar.docked {
        dock::save_chat(s);
    }
}

pub(in crate::shell) fn mode_menu_blocked(s: &State) -> Option<&'static str> {
    line::mode_menu_blocked(s)
}

pub(in crate::shell) fn probe(s: &mut State) {
    if !s.agent_bar.open && s.agent_bar.running.is_none() {
        s.agent_bar.scan();
    }
}

pub(in crate::shell) fn show_mode_menu(s: &mut State) {
    if !s.agent_bar.open {
        toggle(s);
    }
    s.agent_bar.menu = Some(Menu::Mode);
    s.agent_bar.edit.focused = false;
}

pub fn close(s: &mut State) {
    dock::keeping_still(s, |s| {
        s.agent_bar.workspace = None;
        s.agent_bar.open = false;
        s.agent_bar.menu = None;
    });
    if s.agent_bar.docked {
        dock::save_chat(s);
    }
}

pub(super) fn edits_open(s: &State) -> bool {
    s.agent_bar.menu == Some(Menu::Edits)
}

fn toggle_menu(s: &mut State, menu: Menu) {
    let bar = &mut s.agent_bar;
    if matches!(menu, Menu::Model | Menu::Effort) {
        if bar.busy() {
            return;
        }
        let Some(agent) = bar.agent() else { return };
        bar.catalog = models::Catalog::read(agent);
    }
    bar.menu = if bar.menu == Some(menu) { None } else { Some(menu) };
    bar.edit_at = 0;
    if matches!(menu, Menu::Provider | Menu::Model | Menu::Effort) {
        list_models(s, s.agent_bar.chosen);
    }
}

fn list_models(s: &mut State, index: usize) {
    if kelvin_engine::offline::network_is_forbidden() { return; }
    let bar = &mut s.agent_bar;
    let Some(agent) = bar.agents.get(index).filter(|agent| agent.lists_models()) else { return };
    let key = agent.key();
    if bar.listed.contains_key(&key) || bar.listing.as_ref().is_some_and(|(listing, _)| *listing == key) {
        return;
    }
    let Some(home) = &bar.home else { return };
    let Some(kelvin) = home.kelvin.clone() else { return };
    let agent = agent.clone();
    let work = home.work.join("models");
    let (send, receive) = std::sync::mpsc::channel();
    let wake = s.waker.clone();
    kelvin_engine::threads::run_on_thread_or_here("kelvin-agent-models", move || {
        let listed = agent.models(&kelvin, &work);
        let _ = send.send(listed);
        if let Some(wake) = wake {
            wake();
        }
    });
    bar.listing = Some((key, receive));
}

fn hear_models(s: &mut State) -> bool {
    let bar = &mut s.agent_bar;
    let Some((key, receive)) = &bar.listing else { return false };
    let listed = match receive.try_recv() {
        Err(TryRecvError::Empty) => return false,
        Err(TryRecvError::Disconnected) => Err("The model list was not read.".to_owned()),
        Ok(listed) => listed,
    };
    bar.listed.insert(key.clone(), listed);
    bar.listing = None;
    true
}

fn select_option(s: &mut State, field: Menu, value: &str) {
    let bar = &mut s.agent_bar;
    if bar.busy() || bar.menu != Some(field) {
        return;
    }
    let Some(agent) = bar.agent().cloned() else { return };
    let mut choice = bar.choice();
    let name = agent.session_key();
    let warm = bar.warm.as_ref().is_some_and(|warm| warm.key == agent.key());
    match field {
        Menu::Model => {
            choice.model = value.to_owned();
            if !bar.catalog().efforts(agent.like, value).iter().any(|(id, _)| *id == choice.effort) {
                choice.effort.clear();
            }
        }
        Menu::Effort => choice.effort = value.to_owned(),
        _ => return,
    }
    bar.menu = Some(Menu::Provider);
    if bar.choice() == choice {
        return;
    }
    if warm {
        stop(s);
    }
    let bar = &mut s.agent_bar;
    bar.history.active.sessions.remove(&name);
    bar.history.active.choices.insert(name, choice);
    bar.history.active.override_account = true;
    bar.save();
}

fn close_menu(s: &mut State) -> Option<Menu> {
    s.agent_bar.menu.take()
}

pub(super) fn choose(s: &mut State, index: usize) {
    let bar = &mut s.agent_bar;
    bar.menu = None;
    bar.edit.focused = true;
    if bar.busy() || index >= bar.agents.len() || bar.chosen == index {
        return;
    }
    bar.chosen = index;
    bar.history.active.override_account = true;
    bar.select_account();
    bar.save();
    list_models(s, index);
}

pub(super) fn retry(s: &mut State) {
    let bar = &mut s.agent_bar;
    let Some(turn) = bar.history.active.turns.last().filter(|turn| matches!(turn.outcome, Outcome::Failed(_) | Outcome::Stopped)) else { return };
    if turn.image_count != bar.last_images.len() {
        let Some(pictures) = bar.home.as_ref().and_then(|home| gallery::for_retry(&home.store, turn)) else {
            bar.problem = Some("The images from that message are no longer available. Attach them again in a new message.".into());
            return;
        };
        bar.last_images = pictures;
    }
    let failed = bar.history.active.turns.len() - 1;
    let nothing_came = turn.steps.is_empty() && turn.reply.is_empty();
    let draft = std::mem::replace(&mut bar.edit, TextEdit::new(turn.prompt.as_str()));
    bar.menu = None;
    let pending = std::mem::take(&mut bar.pictures.pending);
    let draft_images = std::mem::replace(&mut bar.pictures.ready, std::mem::take(&mut bar.last_images));
    submit(s);
    let bar = &mut s.agent_bar;
    if !bar.pictures.ready.is_empty() { bar.last_images = std::mem::take(&mut bar.pictures.ready); }
    bar.pictures.ready = draft_images;
    bar.pictures.pending = pending;
    if bar.busy() && nothing_came {
        bar.history.active.turns.remove(failed);
    }
    bar.edit = draft;
    bar.edit.focused = true;
    bar.save();
}

pub(super) fn look_again(s: &mut State) {
    if !s.agent_bar.busy() {
        s.agent_bar.scan();
    }
}

pub(super) fn set_mode(s: &mut State, mode: AgentMode) {
    s.doc.agent.mode = mode;
    s.agent_bar.history.active.mode = mode;
    s.agent_bar.save();
}

pub fn new_conversation(s: &mut State) {
    select_chat(s, None);
}

fn select_chat(s: &mut State, id: Option<u64>) {
    if s.agent_bar.running.is_some() || s.agents.pending.is_some() {
        s.agent_bar.problem = Some("Finish this run before switching tasks.".into());
        return;
    }
    end_warm(s);
    let bar = &mut s.agent_bar;
    bar.keep_draft();
    let history = &mut bar.history;
    let next = match id {
        Some(id) => {
            let Some(index) = history.saved.iter().position(|chat| chat.id == id) else { return };
            history.saved.remove(index)
        }
        None => store::Conversation {
            id: history.next_id(),
            bot: history.active.bot,
            agent: history.active.agent.clone(),
            account: history.active.account.clone(),
            choices: history.active.choices.clone(),
            mode: history.active.mode,
            ..Default::default()
        },
    };
    let has_pictures = !bar.pictures.is_empty();
    bar.keep_pictures();
    let old = std::mem::replace(&mut bar.history.active, next);
    if !old.turns.is_empty() || !old.draft.is_empty() || has_pictures {
        bar.history.saved.push(old);
    }
    bar.problem = None;
    restore_chat(s);
    s.agent_bar.edit.focused = true;
    s.agent_bar.save();
}

fn run_id() -> String {
    let half = || std::hash::BuildHasher::hash_one(&std::collections::hash_map::RandomState::new(), std::time::SystemTime::now());
    format!("{:016x}{:016x}", half(), half())
}

fn editor_chat(s: &State) -> bool {
    let chat = &s.agent_bar.history.active;
    !tasks::shown(s) && chat.bot == tasks::Bot::Assistant && chat.task.is_none()
}

pub fn submit(s: &mut State) {
    if editor_chat(s) && !s.agent_bar.pictures.pending.is_empty() { return; }
    let prompt = s.agent_bar.edit.text.trim().to_owned();
    if prompt.is_empty() && (!editor_chat(s) || s.agent_bar.pictures.ready.is_empty()) {
        return;
    }
    if !send(s, &prompt, &prompt, Sending::Chat) {
        return;
    }
    let bar = &mut s.agent_bar;
    bar.edit = TextEdit::new("");
    bar.edit.focused = true;
    bar.menu = None;
    bar.save();
}

pub(super) enum Sending {
    Chat,
    Check,
}

pub(super) fn send(s: &mut State, prompt: &str, shown: &str, sending: Sending) -> bool {
    let fresh = matches!(sending, Sending::Check);
    if s.agent_bar.busy() {
        return false;
    }
    if !fresh && !editor_chat(s) {
        follow_project(s);
        return jobs::send(s, prompt, shown);
    }
    if s.engine.is_none() {
        s.agent_bar.problem = Some("Open a project before asking an agent.".to_owned());
        return false;
    }
    follow_project(s);
    let Some(agent) = s.agent_bar.agent().cloned() else { return false };
    if s.agents.pending.is_some() {
        s.agent_bar.problem = Some("Another change waits for your review. Accept or reject it first.".to_owned());
        return false;
    }
    let (Some(port), Some(token)) = (s.agents.port, s.agents.token.clone()) else {
        s.agent_bar.problem = Some(format!("Agents cannot reach Kelvin: port {} is taken by another program. Close it and open the project again.", super::attach::port()));
        return false;
    };
    let home = s.agent_bar.home.get_or_insert_with(Home::of_this_computer);
    let Some(kelvin) = home.kelvin.clone() else {
        s.agent_bar.problem = Some("The kelvin command is missing beside Kelvin. Reinstall Kelvin so that agents can reach the design.".to_owned());
        return false;
    };
    let work_base = home.work.clone();
    let store = home.store.clone();
    let Some(project) = s.agent_bar.project.clone() else { return false };
    let vars: Vec<(String, String)> = std::env::vars().collect();
    let run = run_id();
    let work = work_base.join(store::key_of(&project));
    let session = s.agent_bar.history.active.sessions.get(&agent.session_key()).filter(|_| !fresh).cloned();
    let now = s.ui.now;
    let key = agent.key();
    s.checks.datasheets.forget_downloads();
    let search = s.engine.as_ref().is_some_and(|engine| s.checks.datasheets.downloads_allowed(&engine.design().dir));
    if fresh || s.agent_bar.warm_search != search {
        end_warm(s);
    }
    s.agent_bar.warm_search = search;
    if !fresh && !s.agent_bar.pictures.ready.is_empty() && agent.like == agents::Like::Droid {
        s.agent_bar.problem = Some("Droid cannot take images in this chat. Choose another agent or remove the images.".into());
        return false;
    }
    let warmed = (!fresh).then(|| warmed(s, &key, prompt, now)).flatten();
    let started = match warmed {
        Some(running) => Ok(running),
        None => {
            let images = if fresh { Vec::new() } else { images::payload(&s.agent_bar.pictures.ready) };
            let ask = Ask { choice: &s.agent_bar.choice(), prompt, session: session.as_deref(), kelvin: &kelvin, target: agents::Target::Editor { port, token: token.text() }, run: &run, work: &work, search };
            Process::start_editor(&agent, &ask, vars, &images, s.waker.clone()).map(|process| Running { process, run, started: now, sessions: Vec::new(), reader_done: false, fresh, key, failed: None })
        }
    };
    let bar = &mut s.agent_bar;
    bar.select_account();
    match started {
        Ok(running) => {
            if !bar.sent {
                bar.sent = true;
                crate::ledger::record(crate::ledger::Event::Agent { stage: "first_message".into() });
            }
            bar.expanded_steps.clear();
            bar.shown_points.clear();
            bar.last_images = if fresh { Vec::new() } else { std::mem::take(&mut bar.pictures.ready) };
            let (attachments, problem) = bar.gallery.record(&store, &bar.last_images);
            bar.history.active.turns.push(Turn { agent: agent.name, image_count: attachments.len(), attachments, prompt: shown.to_owned(), steps: Vec::new(), reply: String::new(), outcome: Outcome::Running, scripts: Vec::new(), points: Vec::new() });
            bar.save.clear();
            bar.running = Some(running);
            bar.problem = problem.map(|error| format!("Message sent. {error}"));
        }
        Err(error) => bar.problem = Some(format!("{} did not start: {error}. Check {}.", agent.name, agent.program.display())),
    }
    bar.save();
    bar.running.is_some()
}

fn warmed(s: &mut State, key: &str, prompt: &str, now: f64) -> Option<Running> {
    let warm = s.agent_bar.warm.take()?;
    let joined = warm.sessions.is_empty() || warm.sessions.iter().any(|id| s.agents.sessions.iter().any(|known| known.0 == *id));
    let mut process = warm.process;
    let same = warm.key == key && s.agent_bar.project.as_ref() == Some(&warm.project) && joined && matches!(process.ended(), Ended::Running);
    (same && process.send_with_images(prompt, &images::payload(&s.agent_bar.pictures.ready)).is_ok()).then_some(Running { process, run: warm.run, started: now, sessions: warm.sessions, reader_done: false, fresh: false, key: warm.key, failed: None })
}

fn dismiss(s: &mut State, run: &str, sessions: &[u64]) {
    s.agents.owners.stop_run(run);
    s.agents.sessions.retain(|known| !sessions.contains(&known.0));
    s.settle_ended();
}

fn end_warm(s: &mut State) {
    if let Some(warm) = s.agent_bar.warm.take() {
        dismiss(s, &warm.run, &warm.sessions);
    }
}

#[cfg(test)]
pub(super) fn rest_an_idle_chat(s: &mut State) {
    let launch = agents::Launch { program: std::env::current_exe().unwrap(), args: vec!["--list".into()], env: std::env::vars().collect(), stdin: String::new(), files: Vec::new(), keep: None, acp: None };
    let process = Process::start(launch, &std::env::temp_dir(), None).unwrap();
    s.agent_bar.warm = Some(Warm { process, run: "idle".into(), sessions: Vec::new(), key: String::new(), project: PathBuf::new() });
}

pub(super) fn stop_all(s: &mut State) {
    jobs::stop(&mut s.agent_bar, true);
    stop(s);
}

pub fn stop(s: &mut State) {
    jobs::stop(&mut s.agent_bar, false);
    end_warm(s);
    let Some(mut running) = s.agent_bar.running.take() else { return };
    dismiss(s, &running.run, &running.sessions);
    running.process.stop();
    let bar = &mut s.agent_bar;
    if let Some(turn) = bar.turn() {
        turn.outcome = Outcome::Stopped;
    }
    bar.save();
}

pub fn poll(s: &mut State) -> bool {
    if s.agent_bar.preview_off.is_some() && s.agents.pending.is_none() {
        s.agent_bar.preview_off = None;
    }
    if let Some(menu) = s.agent_bar.menu
        && !place::fits(menu, line::of(s))
    {
        s.agent_bar.menu = None;
    }
    if s.agent_bar.open && s.agent_bar.project.is_none() && s.agent_bar.home.is_some() && s.agent_bar.history.active.turns.is_empty() && s.engine.is_some() {
        follow_project(s);
    }
    let listed = hear_models(s) | jobs::poll(s) | tasks::logins::poll(s) | routines::poll(s) | crate::shell::bots::poll(s);
    let bar = &mut s.agent_bar;
    if bar.open && bar.journal.loaded && bar.draft_changed() {
        bar.history.active.draft.clone_from(&bar.edit.text);
        bar.journal.due.get_or_insert(s.ui.now + 0.18);
    }
    if bar.journal.due.is_some_and(|due| s.ui.now >= due) {
        bar.save();
    }
    let listed = listed | bar.journal.retry(false) | bar.gallery.poll() | images::poll(&mut bar.pictures, &mut bar.problem, &s.waker, s.ui.now);
    let Some(running) = bar.running.as_mut() else { return listed };
    let mut heard = Vec::new();
    loop {
        match running.process.said.try_recv() {
            Ok(said) => heard.push(said),
            Err(TryRecvError::Empty) => break,
            Err(TryRecvError::Disconnected) => {
                running.reader_done = true;
                break;
            }
        }
    }
    let ended = match running.process.ended() {
        Ended::Finished { ok, last_error } if running.reader_done => Some((ok, last_error)),
        _ => None,
    };
    let answered = ended.is_none() && running.process.warm() && heard.contains(&Said::Done);
    let fresh = running.fresh;
    let changed = !heard.is_empty() || ended.is_some();
    let agent = bar.agent().map(|agent| agent.name.clone()).unwrap_or_default();
    for said in heard {
        match said {
            Said::Session(id) => {
                if !fresh && let Some(key) = bar.agent().map(Agent::session_key) {
                    bar.history.active.sessions.insert(key, id);
                    bar.save();
                }
            }
            Said::Reply(text) | Said::Note(text) => {
                if let Some(turn) = bar.turn() {
                    turn.reply = text.trim().to_owned();
                    bar.journal.due.get_or_insert(s.ui.now + 0.4);
                }
            }
            Said::Failed(cause) => {
                if let Some(running) = bar.running.as_mut() {
                    running.failed = Some(cause);
                }
            }
            Said::Fault(fault) => {
                if let Some(running) = bar.running.as_mut() {
                    running.failed = Some(fault.to_string());
                }
            }
            Said::Done | Said::Offered(_) | Said::Used(_) => {}
        }
    }
    if ended.is_some() || answered {
        let running = bar.running.take().expect("a run is running");
        let like = bar.agent().map(|agent| agent.like);
        let failed = running.failed.clone().map(|said| run::logged_cause(said, ended.as_ref().and_then(|(_, last_error)| last_error.as_deref())));
        if let Some(turn) = bar.turn() {
            turn.outcome = match (&ended, turn.reply.is_empty()) {
                _ if failed.is_some() => Outcome::Failed(failed.unwrap_or_default()),
                (None, _) | (Some((true, _)), _) | (Some((false, _)), false) => Outcome::Answered,
                (Some((false, last_error)), true) => {
                    let cause = last_error.clone().unwrap_or_else(|| format!("{agent} stopped without an answer"));
                    Outcome::Failed(match like {
                        Some(agents::Like::Codex) => format!("{cause}. {}.", agents::CODEX_WITHOUT_CONFIG),
                        Some(agents::Like::Droid) if cause.contains("unknown option '--only-tools'") => "This Droid is too old: Kelvin needs its --only-tools option. Run droid update, then try again.".to_owned(),
                        _ => cause,
                    })
                }
            };
        }
        if bar.history.active.turns.last().is_some_and(|turn| turn.outcome == Outcome::Answered) { bar.last_images.clear(); }
        bar.save();
        if bar.open && !bar.docked && s.agents.pending.is_none() {
            bar.menu = Some(Menu::History);
        }
        let ours = s.agents.pending.as_ref().is_some_and(|pending| running.sessions.contains(&pending.session));
        if answered && !fresh && let Some(project) = s.agent_bar.project.clone() {
            s.agent_bar.warm = Some(Warm { process: running.process, run: running.run, sessions: running.sessions, key: running.key, project });
        }
        if ours {
            s.settle_proposal(false);
        }
        if answered {
            s.agent_status("Attached".to_owned());
        }
    }
    changed || answered || listed
}

pub(super) fn tick(s: &State, before: f64, tx: &mut rune::Tx) -> bool {
    if let Some(due) = s.agent_bar.journal.due {
        tx.wake_at(due);
    }
    if !s.agent_bar.journal.unsaved.is_empty() {
        tx.wake_at(s.ui.now + 3.0);
    }
    jobs::tick(s, tx);
    routines::tick(s, tx);
    crate::shell::bots::tick(s, tx);
    let Some(started) = s.agent_bar.started() else { return false };
    let since = |now: f64| (now - started).max(0.0).floor();
    tx.wake_at(started + since(s.ui.now) + 1.0);
    since(s.ui.now) != since(before)
}

pub fn waiting(s: &State) -> bool {
    s.agent_bar.running.as_ref().is_some_and(|run| s.agents.pending.as_ref().is_some_and(|pending| run.sessions.contains(&pending.session)))
}

pub fn joined(s: &mut State, session: u64, run: Option<&str>) {
    let Some(run) = run else { return };
    let bar = &mut s.agent_bar;
    if let Some(running) = bar.running.as_mut().filter(|running| running.run == run) {
        running.sessions.push(session);
    } else if let Some(warm) = bar.warm.as_mut().filter(|warm| warm.run == run) {
        warm.sessions.push(session);
    }
}

pub fn holds_run(s: &State, run: &str) -> bool {
    s.agent_bar.running.as_ref().is_some_and(|running| running.run == run) || s.agent_bar.warm.as_ref().is_some_and(|warm| warm.run == run)
}

pub fn serves_run(s: &State, session: u64) -> bool {
    s.agent_bar.running.as_ref().is_some_and(|running| running.sessions.contains(&session)) || s.agent_bar.warm.as_ref().is_some_and(|warm| warm.sessions.contains(&session))
}

pub fn called(s: &mut State, session: u64, tool: &str, args: &Value) {
    let bar = &mut s.agent_bar;
    if !bar.running.as_ref().is_some_and(|running| running.sessions.contains(&session)) {
        return;
    }
    bar.save.call(tool, args);
    let words = step_words(tool, args);
    if let Some(turn) = bar.turn().filter(|turn| turn.steps.last() != Some(&words)) {
        turn.steps.push(words);
    }
}

pub fn script_applied(s: &mut State, session: u64) {
    if s.agent_bar.running.as_ref().is_some_and(|running| running.sessions.contains(&session)) {
        save::applied(s);
    }
}

pub fn step_words(tool: &str, args: &Value) -> String {
    let words = super::agent::activity(tool, args);
    let moved = args["calls"].as_array().into_iter().flatten().filter_map(|call| call.pointer("/args/ids")?.as_array());
    let ids = moved.flatten().filter_map(Value::as_str);
    let about = ["of", "ref", "query", "name"].iter().filter_map(|key| args[key].as_str());
    let about = if args["why"].is_null() { about.chain(ids).collect::<Vec<_>>().join(", ") } else { String::new() };
    let mut words = if about.is_empty() { words } else { format!("{words}: {about}") };
    if let Some((at, _)) = words.char_indices().nth(STEP_WORDS) {
        words.truncate(at);
        words.push('\u{2026}');
    }
    words
}

pub fn shown_path(path: &Path) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    match home.as_deref().and_then(|home| path.strip_prefix(home).ok()) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}
