use crate::shell::feedback::Kind;
mod boards;
mod fresh;
use fresh::Next;
pub(crate) mod newer;
pub(crate) mod report;
mod rows;
pub(crate) mod talk;
pub mod scenes;
#[cfg(test)]
mod tests;
mod view;

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Instant;

use kelvin_ax::ax::Client;
use kelvin_ax::talk::Talk;
use kelvin_engine::project::carry_over::{self, Found, Ledger, Part, Parts, Problem, Report, Scan};
use kelvin_engine::project::env_vars::Environment;
use kelvin_engine::project::library_table::LibraryTableType;
use kelvin_engine::project::start_wizard::{apply_library_defaults, apply_settings_defaults, installed_kicad, invalid_global_tables, settings_need_user_input};
use kelvin_engine::project::user_settings_dir;
use kelvin_engine::settings::settings_manager::Platform;
use rune::{El, FileDialogOptions, Key, KeyEvent, Tx, col};

use crate::ai_switch::Use;
use crate::dialogs::session_only;
use crate::connect_agents::Agents;
use crate::shell::habits::Habits;
use crate::shell::keymap::{self, Action, Preset};
use crate::ledger::{self, Event};
use crate::shell::{State, View, confirm, toasts};
use crate::theme::space;

pub use boards::Board;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    Kicad,
    Ai,
    Talk,
    Boards,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Blocked {
    NoKicad,
    Unreadable,
    TooNew,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub what: String,
    pub file: String,
    pub cause: String,
    part: Option<Part>,
    agent: Option<Client>,
}

struct Brought {
    report: Report,
    imported: Vec<Part>,
    agents: Vec<(Client, String, Result<(), String>)>,
}

enum Prepared {
    CannotSave(String),
    Imported(Brought, bool),
    Ready(fresh::Preferences, bool),
    Fresh(fresh::Started),
}

enum Phase {
    Choosing,
    Working(Receiver<Prepared>),
}

enum Entry {
    Initial,
    Project(String),
    Revisit,
    Reimport,
}

pub struct FirstRun {
    pub dir: PathBuf,
    environment: Environment,
    needs_settings: bool,
    missing: Vec<LibraryTableType>,
    scanning: Option<Receiver<(Scan, Option<PathBuf>)>>,
    pub blocked: Option<Blocked>,
    pub unreadable: Vec<Problem>,
    pub too_new: Vec<String>,
    pub installed: Option<PathBuf>,
    entry: Entry,
    pub has_ledger: bool,
    pub report: Option<Ledger>,
    pub found: Vec<Found>,
    pub source: usize,
    pub parts: Parts,
    pub see_missing: bool,
    pub folder_error: bool,
    pub ai: bool,
    pub agent_mode: bool,
    pub talk: Talk,
    pub improve: bool,
    pub agents: Agents,
    pub step: Step,
    pub boards: Vec<Board>,
    has_recent_board: bool,
    pub chosen: usize,
    pub failures: Vec<Failure>,
    pub everything_failed: bool,
    added: usize,
    imported: Vec<Part>,
    pressed: Option<Instant>,
    keys_came: bool,
    held_bar: Box<crate::shell::agentbar::Bar>,
    phase: Phase,
    preview: boards::Preview,
    thumbs: boards::Thumbs,
}

impl FirstRun {
    pub fn new(dir: PathBuf, environment: Environment, agents: Agents) -> Option<FirstRun> {
        let missing = invalid_global_tables(&dir);
        let needs_settings = settings_need_user_input(&dir);
        if !needs_settings && missing.is_empty() {
            return None;
        }
        Some(FirstRun::build(dir, environment, agents, Entry::Initial))
    }

    pub fn new_forced(dir: PathBuf, environment: Environment, agents: Agents, again: bool) -> FirstRun {
        FirstRun::build(dir, environment, agents, if again { Entry::Reimport } else { Entry::Revisit })
    }

    pub fn report(dir: PathBuf, environment: Environment, ledger: Ledger) -> FirstRun {
        let mut open = FirstRun::build(dir, environment, Agents::default(), Entry::Reimport);
        open.has_ledger = true;
        open.report = Some(ledger);
        open
    }

    fn build(dir: PathBuf, environment: Environment, agents: Agents, entry: Entry) -> FirstRun {
        let missing = invalid_global_tables(&dir);
        let needs_settings = settings_need_user_input(&dir);
        let has_ledger = carry_over::read_ledger(&dir).is_ok_and(|ledger| ledger.is_some());
        let improve = crate::usage::choices(&dir).1;
        FirstRun {
            dir,
            environment,
            needs_settings,
            missing,
            scanning: None,
            blocked: None,
            unreadable: Vec::new(),
            too_new: Vec::new(),
            installed: None,
            entry,
            has_ledger,
            report: None,
            found: Vec::new(),
            source: 0,
            parts: Parts::default(),
            see_missing: false,
            folder_error: false,
            ai: true,
            agent_mode: true,
            talk: Talk::default(),
            improve,
            agents,
            step: Step::Kicad,
            boards: Vec::new(),
            has_recent_board: false,
            chosen: 0,
            failures: Vec::new(),
            everything_failed: false,
            added: 0,
            imported: Vec::new(),
            pressed: None,
            keys_came: false,
            held_bar: Default::default(),
            phase: Phase::Choosing,
            preview: boards::Preview::default(),
            thumbs: boards::Thumbs::default(),
        }
    }

    fn reopened(&self) -> bool {
        matches!(self.entry, Entry::Revisit | Entry::Reimport)
    }

    fn requested(&self) -> Option<&str> {
        if let Entry::Project(name) = &self.entry { Some(name) } else { None }
    }

    pub fn source(&self) -> Option<&Found> {
        self.found.get(self.source)
    }

    pub fn board(&self) -> Option<&Board> {
        self.boards.get(self.chosen)
    }

    pub fn busy(&self) -> bool {
        !matches!(self.phase, Phase::Choosing)
    }

    pub fn first_step(&self) -> Step {
        if self.blocked.is_some() || !self.found.is_empty() { Step::Kicad } else { Step::Ai }
    }

    pub fn take_found(&mut self, found: Vec<Found>) {
        self.take_scan(Scan { found, ..Scan::default() }, None);
    }

    pub fn take_scan(&mut self, scan: Scan, installed: Option<PathBuf>) {
        self.installed = installed;
        self.too_new = scan.too_new;
        self.unreadable = scan.unreadable;
        self.found = scan.found;
        if let Some(found) = self.found.first() {
            let versions = self.found.iter().map(|found| format!("{}.{}", found.version.0, found.version.1)).collect();
            let parts = [found.settings.files > 0, found.keys.custom > 0, !found.colours.themes.is_empty(), found.libraries.symbol + found.libraries.footprint > 0];
            ledger::record(Event::Found { versions, parts: parts.into_iter().filter(|present| *present).count() });
        }
        self.source = 0;
        self.blocked = self.blocked_state();
        self.step = self.first_step();
        self.take_source();
    }

    fn blocked_state(&self) -> Option<Blocked> {
        if !self.found.is_empty() {
            return None;
        }
        if !self.unreadable.is_empty() {
            return Some(Blocked::Unreadable);
        }
        if !self.too_new.is_empty() {
            return Some(Blocked::TooNew);
        }
        Some(Blocked::NoKicad)
    }

    fn take_source(&mut self) {
        let libraries = !self.missing.is_empty();
        self.parts = match (self.source(), self.needs_settings) {
            (Some(_), _) if matches!(self.entry, Entry::Reimport) => Parts { settings: true, keys: true, colours: true, libraries: true },
            (Some(_), true) => Parts { settings: true, keys: true, colours: true, libraries },
            (Some(_), false) => Parts { libraries, ..Parts::default() },
            (None, _) => Parts::default(),
        };
        self.see_missing = false;
        if !matches!(self.entry, Entry::Initial) {
            return;
        }
        self.boards = self.source().map_or_else(Vec::new, boards::of);
        self.has_recent_board = !self.boards.is_empty();
        if !self.has_recent_board {
            self.boards = demo_boards();
        }
        self.chosen = 0;
        self.thumbs = boards::Thumbs::default();
    }
}

fn run(s: &mut State) -> &mut FirstRun {
    s.first_run.as_mut().expect("the first run is open")
}

fn demo_boards() -> Vec<Board> {
    ["pic_programmer", "stickhub"].iter().filter_map(|name| crate::project_manager::welcome::demo_project(name)).map(Board::demo).collect()
}

fn begin_scan(s: &State, open: &mut FirstRun) {
    let (send, receive) = channel();
    let waker = s.waker.clone();
    let spawned = rune::task::spawn("kelvin-first-run-scan", move || {
        let scan = carry_over::scan(Platform::current(), &|name| std::env::var(name).ok());
        let _ = send.send((scan, installed_kicad()));
        if let Some(waker) = waker {
            waker();
        }
    });
    match spawned {
        Ok(()) => open.scanning = Some(receive),
        Err(_) => open.take_scan(carry_over::scan(Platform::current(), &|name| std::env::var(name).ok()), installed_kicad()),
    }
}

impl State {
    pub fn check_first_run(&mut self, path: Option<&Path>) {
        ledger::record(ledger::Event::Session);
        let onboarding = ledger::read();
        self.ui.ai = onboarding.ai.unwrap_or(true);
        self.ui.outside_review = onboarding.outside_review.unwrap_or_default();
        self.ui.hints_on = onboarding.hints_on.unwrap_or(true);
        self.ui.agent_mode = onboarding.agent_mode.unwrap_or(true);
        self.ui.talk = onboarding.talk.unwrap_or_default();
        self.palette.saw_kicad_keys = onboarding.reopened.contains_key("coming_from_kicad");
        if session_only() || crate::embed::on() {
            return;
        }
        let Some(dir) = user_settings_dir() else { return };
        let Some(mut open) = FirstRun::new(dir, Environment::from_process(), Agents::default()) else { return };
        open.agents = Agents::of_this_computer();
        if let Some(name) = path.filter(|path| {
            path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| ["kicad_pro", "kicad_sch", "kicad_pcb"].iter().any(|kind| ext.eq_ignore_ascii_case(kind)))
        }).and_then(Path::file_stem) {
            open.entry = Entry::Project(name.to_string_lossy().into_owned());
        }
        self.follow_system |= !crate::update_notice::section(&open.dir, "appearance").contains_key("theme");
        let first = open.needs_settings && ledger::read().sessions <= 1;
        begin_scan(self, &mut open);
        self.open_first_run(open);
        if first {
            self.start_intro();
        }
    }

    pub fn open_first_run_again(&mut self) {
        self.open_first_run_mode(true);
    }

    pub fn show_first_run(&mut self) {
        self.open_first_run_mode(false);
    }

    fn open_first_run_mode(&mut self, again: bool) {
        if self.first_run.is_some() || session_only() {
            return;
        }
        let Some(dir) = user_settings_dir() else { return };
        let mut open = FirstRun::new_forced(dir, Environment::from_process(), Agents::default(), again);
        open.agents = Agents::of_this_computer();
        begin_scan(self, &mut open);
        self.open_first_run(open);
    }

    pub fn open_kicad_import(&mut self) {
        if self.first_run.is_some() || session_only() {
            return;
        }
        let Some(dir) = user_settings_dir() else { return };
        match carry_over::read_ledger(&dir) {
            Ok(Some(ledger)) => {
                let open = FirstRun::report(dir, Environment::from_process(), ledger);
                self.open_first_run(open);
            }
            Ok(None) => {}
            Err(error) => self.say_error(crate::shell::explain::Explained {
                title: "Could not open the KiCad import report".into(),
                cause: "Check that the import record in the settings folder is readable and intact.".into(),
                next: Some(("Retry", Action::KicadImport)),
                details: error.to_string(),
            }),
        }
    }

    pub fn open_first_run(&mut self, mut open: FirstRun) {
        if self.engine.is_none() {
            self.set_view(View::Board);
        }
        open.ai = self.ui.ai;
        open.agent_mode = self.ui.agent_mode;
        open.talk = self.ui.talk;
        open.held_bar = std::mem::take(&mut self.agent_bar);
        self.first_run = Some(Box::new(open));
    }

    pub fn first_run_primary(&mut self, animate: bool) {
        let open = run(self);
        if open.busy() || open.scanning.is_some() || open.blocked.is_some() || open.report.is_some() {
            return;
        }
        match open.step {
            Step::Kicad => open.step = Step::Ai,
            Step::Ai => open.step = if open.ai { Step::Talk } else { Step::Boards },
            Step::Talk => open.step = Step::Boards,
            Step::Boards => self.first_run_bring(animate),
            Step::Failed if open.everything_failed => self.first_run_retry(animate),
            Step::Failed => self.first_run_open(animate),
        }
        sample_agents(self);
    }

    pub fn first_run_back(&mut self) {
        let open = run(self);
        if open.busy() || open.step == Step::Failed {
            return;
        }
        let first = open.first_step();
        open.step = match open.step {
            Step::Boards if open.ai => Step::Talk,
            Step::Boards | Step::Talk => Step::Ai,
            Step::Ai => first,
            step => step,
        };
        sample_agents(self);
    }

    pub fn first_run_toggle(&mut self, part: Part) {
        let parts = &mut run(self).parts;
        match part {
            Part::Settings => parts.settings = !parts.settings,
            Part::Keys => parts.keys = !parts.keys,
            Part::Colours => parts.colours = !parts.colours,
            Part::Libraries => parts.libraries = !parts.libraries,
        }
    }

    pub fn first_run_see_missing(&mut self) {
        let open = run(self);
        open.see_missing = !open.see_missing;
    }

    pub fn first_run_pick_source(&mut self, at: usize) {
        let open = run(self);
        if at < open.found.len() && at != open.source {
            open.source = at;
            open.take_source();
        }
    }

    pub fn first_run_use_folder(&mut self, folder: &Path) {
        let open = run(self);
        match carry_over::look(folder) {
            Some(found) => {
                open.folder_error = false;
                let at = open.found.iter().position(|held| held.path == found.path).unwrap_or_else(|| {
                    open.found.push(found);
                    open.found.len() - 1
                });
                open.source = at;
                open.blocked = None;
                open.step = open.first_step();
                open.take_source();
            }
            None => open.folder_error = true,
        }
    }

    pub fn first_run_browse_folder(&mut self, tx: &mut Tx) {
        let options = FileDialogOptions { title: "Choose a KiCad settings folder".into(), ..FileDialogOptions::default() };
        tx.open_folder(options, |s: &mut State, result, _| {
            if let Ok(Some(folder)) = result
                && s.first_run.is_some()
            {
                s.first_run_use_folder(&folder);
            }
        });
    }

    pub fn first_run_use(&mut self, wanted: Use) {
        let open = run(self);
        open.ai = wanted != Use::Off;
        if open.ai {
            open.agent_mode = wanted == Use::Agents;
        }
        sample_agents(self);
    }

    pub fn first_run_talk(&mut self, level: Talk) {
        run(self).talk = level;
    }

    pub fn first_run_improve(&mut self) {
        let open = run(self);
        open.improve = !open.improve;
    }

    pub fn first_run_pick_board(&mut self, at: usize) {
        let open = run(self);
        if at < open.boards.len() {
            open.chosen = at;
        }
    }

    pub fn first_run_browse_project(&mut self, tx: &mut Tx) {
        let options = FileDialogOptions { title: "Open another project".into(), ..FileDialogOptions::default() }.filter("KiCad project", &["kicad_pro"]);
        tx.open_file(options, |s: &mut State, result, _| {
            if let Ok(Some(project)) = result
                && s.first_run.is_some()
            {
                s.first_run_add_project(project);
            }
        });
    }

    fn first_run_add_project(&mut self, project: PathBuf) {
        let open = run(self);
        if open.requested().is_some() { open.entry = Entry::Initial; }
        open.chosen = open.boards.iter().position(|board| board.project == project).unwrap_or_else(|| {
            open.boards.insert(0, Board::new(project));
            0
        });
        open.thumbs = boards::Thumbs::default();
    }

    pub fn first_run_cancel(&mut self) {
        if run(self).busy() {
            return;
        }
        self.close_first_run();
    }

    pub fn first_run_report_done(&mut self) {
        if run(self).busy() {
            return;
        }
        self.close_first_run();
    }

    pub fn first_run_report_again(&mut self) {
        if run(self).busy() {
            return;
        }
        self.close_first_run();
        self.open_first_run_again();
    }

    pub fn first_run_fix_missing(&mut self, at: usize) {
        let open = run(self);
        if open.busy() {
            return;
        }
        let Some(ledger) = open.report.as_ref() else { return };
        let Some(missing) = ledger.missing.get(at) else { return };
        let (table, variable) = (missing.table, matches!(missing.because, carry_over::Missing::VariableUnset(_)));
        self.close_first_run();
        if variable {
            self.open_configure_paths();
        } else {
            match table {
                LibraryTableType::Symbol => self.open_library_tables(kelvin_engine::library::LibraryKind::Symbol),
                LibraryTableType::Footprint => self.open_library_tables(kelvin_engine::library::LibraryKind::Footprint),
                LibraryTableType::DesignBlock => self.open_library_tables(crate::library_tables::TableKind::DesignBlock),
            }
        }
    }

    pub fn first_run_remove(&mut self) {
        let open = run(self);
        if open.busy() {
            return;
        }
        let dir = open.dir.clone();
        let keys_came = match &open.report {
            Some(ledger) => ledger.parts.keys,
            None => carry_over::read_ledger(&dir).is_ok_and(|ledger| ledger.map_or(false, |ledger| ledger.parts.keys)),
        };
        match carry_over::undo(&dir) {
            Ok(report) => {
                if keys_came {
                    self.use_keymap(Preset::Kelvin);
                }
                self.load_app_settings();
                if report.failed.is_empty() {
                    self.close_first_run();
                    self.say(Kind::Info, "Removed what was brought over. Kelvin's own settings are back.", "");
                    return;
                }
                let failures = report.failed.iter().map(|(path, cause)| format!("{}: {cause}", path.display())).collect::<Vec<_>>().join("\n");
                self.say(Kind::Refusal { near: None }, "Some files were not removed", failures);
                let open = run(self);
                open.has_ledger = carry_over::read_ledger(&dir).is_ok_and(|ledger| ledger.is_some());
                if let Ok(Some(ledger)) = carry_over::read_ledger(&dir) {
                    open.report = Some(ledger);
                }
            }
            Err(carry_over::UndoError::NothingBrought) => {
                run(self).has_ledger = false;
                self.say(Kind::Info, "Nothing was brought over", "");
            }
            Err(carry_over::UndoError::Ledger(cause)) => {
                self.say(Kind::Refusal { near: None }, "The record of what was brought over cannot be read", cause);
            }
        }
    }

    fn finish_gate(&mut self, next: Next) {
        if run(self).busy() { return; }
        if run(self).reopened() {
            self.close_first_run();
            next.open(self, true);
        } else {
            self.start_fresh(next);
        }
    }

    pub(crate) fn first_run_working(&self) -> bool {
        self.first_run.as_ref().is_some_and(|open| open.busy() || open.scanning.is_some())
    }

    pub(crate) fn first_run_take_project(&mut self, project: PathBuf) {
        match self.first_run.as_ref().map(|open| open.blocked.as_ref()) {
            Some(Some(Blocked::NoKicad | Blocked::TooNew)) => self.finish_gate(Next::Continue),
            Some(None) => self.first_run_add_project(project),
            _ => {}
        }
    }

    pub fn first_run_gate_primary(&mut self, tx: &mut Tx) {
        let open = run(self);
        match open.blocked {
            Some(_) if open.reopened() || open.blocked == Some(Blocked::Unreadable) => self.first_run_browse_folder(tx),
            Some(_) if open.requested().is_some() => self.finish_gate(Next::Continue),
            Some(_) => self.first_run_gate_open_project(),
            None => {}
        }
    }

    pub fn first_run_gate_open_project(&mut self) {
        self.finish_gate(Next::Run(Action::OpenProject));
    }

    pub fn first_run_gate_new_project(&mut self) {
        self.finish_gate(Next::Run(Action::NewProject));
    }

    pub fn first_run_open_demo(&mut self, at: usize) {
        let Some(project) = run(self).boards.get(at).map(|board| board.project.clone()) else { return };
        self.finish_gate(Next::Demo(project, Instant::now()));
    }

    fn prepare_first_run(&mut self, work: impl FnOnce() -> Prepared + Send + 'static) {
        let Some(waker) = self.waker.clone() else {
            self.finish_first_run(work());
            return;
        };
        let (send, done) = channel();
        let spawned = rune::task::spawn("kelvin-first-run", move || {
            let _ = send.send(work());
            waker();
        });
        if spawned.is_err() {
            self.say(Kind::Refusal { near: None }, "Setup could not start", "No thread was free. Try again.");
            return;
        }
        run(self).phase = Phase::Working(done);
    }

    fn finish_first_run(&mut self, prepared: Prepared) {
        run(self).phase = Phase::Choosing;
        match prepared {
            Prepared::Fresh(started) => started.finish(self),
            Prepared::CannotSave(error) => self.say(Kind::SaveFailed, "AI setting was not saved", error),
            Prepared::Imported(brought, animate) => self.first_run_settle(brought, animate),
            Prepared::Ready(prefs, animate) => self.finish_import(prefs, animate),
        }
    }

    fn first_run_bring(&mut self, animate: bool) {
        let open = run(self);
        let (enabled, agent_mode, talk, improve) = (open.ai, open.agent_mode, open.talk, open.improve);
        let version = open.source().map(|found| format!("{}.{}", found.version.0, found.version.1));
        let mut imported = open.imported.clone();
        open.pressed = Some(Instant::now());
        let source = open.source().map(|found| found.path.clone());
        let parts = open.parts;
        let clients = if open.ai { open.agents.to_connect() } else { None };
        let (dir, environment, tables) = (open.dir.clone(), open.environment.clone(), !open.missing.is_empty());
        self.prepare_first_run(move || {
            if let Err(error) = crate::ai_switch::save_mode(Some(enabled), agent_mode, talk) {
                return Prepared::CannotSave(error);
            }
            if improve != crate::usage::choices(&dir).1 {
                crate::usage::save(&dir, "improve", improve);
            }
            let report = match source {
                Some(source) => carry_over::bring_over(&dir, &source, parts),
                None => Report { library_failures: if tables { apply_library_defaults(&dir, &environment) } else { Vec::new() }, ..Report::default() },
            };
            apply_settings_defaults(&dir);
            let skill = kelvin_ax::ax::shell::skill();
            let agents = clients.into_iter().flat_map(|(machine, exe, clients)| {
                clients.into_iter().map(|(client, config)| {
                    let result = kelvin_ax::ax::connect(&machine, client, &exe, &skill, false).map(|_| ()).map_err(|error| error.cause);
                    (client, config, result)
                }).collect::<Vec<_>>()
            }).collect();
            for (part, files) in &report.brought {
                if !files.is_empty() && !imported.contains(part) {
                    imported.push(*part);
                }
            }
            if let Some(source_version) = version {
                let failed = report.failed.len() + report.library_failures.len();
                let names = imported.iter().copied().map(rows::part_name).collect();
                ledger::record(Event::Imported { source_version, names, failed });
            }
            Prepared::Imported(Brought { report, imported, agents }, animate)
        });
    }

    fn first_run_settle(&mut self, brought: Brought, animate: bool) {
        let open = run(self);
        let (enabled, agent_mode, talk) = (open.ai, open.agent_mode, open.talk);
        if !enabled && open.held_bar.running.is_some() {
            self.agent_bar = std::mem::take(&mut open.held_bar);
        }
        crate::ai_switch::apply_saved(self, enabled);
        self.ui.agent_mode = agent_mode;
        self.ui.talk = talk;
        let open = run(self);
        let Brought { report, imported, agents } = brought;
        open.imported = imported;
        open.keys_came |= open.parts.keys && report.brought.iter().any(|(part, _)| *part == Part::Keys) && !report.failed.iter().any(|failed| failed.part == Part::Keys);
        open.added += agents.iter().filter(|(_, _, result)| result.is_ok()).count();
        let mut failures: Vec<Failure> = report.failed.iter().map(|failed| Failure { what: rows::part_name(failed.part).to_owned(), file: failed.path.display().to_string(), cause: failed.error.clone(), part: Some(failed.part), agent: None }).collect();
        failures.extend(report.library_failures.iter().map(|cause| Failure { what: rows::part_name(Part::Libraries).to_owned(), file: String::new(), cause: cause.clone(), part: Some(Part::Libraries), agent: None }));
        failures.extend(agents.iter().filter_map(|(client, config, result)| result.as_ref().err().map(|cause| Failure { what: client.name().to_owned(), file: config.clone(), cause: cause.clone(), part: None, agent: Some(*client) })));
        open.everything_failed = report.brought.is_empty() && !report.failed.is_empty();
        open.failures = failures;
        if open.failures.is_empty() {
            self.first_run_open(animate);
        } else {
            open.pressed = None;
            open.step = Step::Failed;
        }
    }

    pub fn first_run_retry(&mut self, animate: bool) {
        let open = run(self);
        if open.busy() || open.failures.is_empty() {
            return;
        }
        let failed = |part| open.failures.iter().any(|failure| failure.part == Some(part));
        open.parts = Parts { settings: failed(Part::Settings), keys: failed(Part::Keys), colours: failed(Part::Colours), libraries: failed(Part::Libraries) };
        let again: Vec<Client> = open.failures.iter().filter_map(|failure| failure.agent).collect();
        open.agents.keep_only(&again);
        self.first_run_bring(animate);
    }

    fn first_run_open(&mut self, animate: bool) {
        let open = run(self);
        if open.busy() { return; }
        let (dir, keys, fresh) = (open.dir.clone(), open.keys_came, open.needs_settings);
        let custom_keys = open.source().filter(|_| keys).map_or(0, |found| found.keys.custom);
        let previous = self.keymap.preset;
        let settings = keymap::session_settings_dir();
        self.prepare_first_run(move || {
            let preset = if keys { Preset::KiCad } else { Preset::Kelvin };
            let choice = (keys || fresh).then_some((preset, custom_keys));
            Prepared::Ready(fresh::prepare(&dir, settings.as_deref(), previous, choice, false), animate)
        });
    }

    fn finish_import(&mut self, prefs: fresh::Preferences, animate: bool) {
        let open = run(self);
        let (project, keys, again) = (open.board().map(|board| board.project.clone()), open.keys_came, open.reopened());
        prefs.apply(self);
        self.load_app_settings();
        if keys {
            self.ui.habits = Habits::KICAD;
            self.apply_habits();
        }
        if again || project.is_none() {
            let open = run(self);
            let name = open.source().map_or_else(|| "KiCad".to_owned(), |found| found.name.clone());
            let agents = match (open.ai, open.added) {
                (false, _) => "AI is off".to_owned(),
                (true, 0) => String::new(),
                (true, 1) => "Kelvin added to 1 agent".to_owned(),
                (true, added) => format!("Kelvin added to {added} agents"),
            };
            let imported = !open.imported.is_empty();
            self.close_first_run();
            if !again { crate::shell::agentbar::after_setup(self); }
            if keys {
                self.say_with_action(format!("Brought over from {name}"), format!("Keys, scroll and motion now follow KiCad. {agents}").trim_end(), ("See what differs", Action::ComingFromKicad));
            } else if imported {
                self.say_with_action(format!("Brought over from {name}"), agents, ("See report", Action::KicadImport));
            }
            return;
        }
        if let Some(project) = project {
            let open = run(self);
            let pressed = open.pressed.take().unwrap_or_else(Instant::now);
            let imported = open.source().filter(|_| !open.imported.is_empty()).map(|found| (found.name.clone(), open.imported.len(), keys));
            self.close_first_run();
            crate::receipt::first_open(self, &project, pressed, imported, animate);
        }
    }

    fn close_first_run(&mut self) {
        let Some(open) = self.first_run.take() else { return };
        if open.improve != crate::usage::choices(&open.dir).1 {
            crate::usage::save(&open.dir, "improve", open.improve);
        }
        if open.requested().is_some() && matches!(self.ui.view, View::Board | View::Schematic) && self.canvases[self.ui.view.canvas()].fitted {
            self.fit(self.ui.view, false);
        }
        self.agent_bar = if self.ui.ai { open.held_bar } else { Default::default() };
        self.start_agent_listener();
        if crate::project_manager::welcome_shown(self) {
            crate::project_manager::welcome::open(self);
        }
        if let Some(waker) = self.waker.clone() {
            crate::update_notice::start(&mut self.updates, waker);
        }
        crate::usage::start(&mut self.usage);
        if let Some(path) = self.manager.shared_file.take() {
            crate::project_manager::launch(self);
            crate::project_manager::open(self, &path, false);
        }
    }
}

fn sample_agents(s: &mut State) {
    let shown = s.first_run.as_ref().is_some_and(|open| open.step == Step::Ai && open.ai);
    if shown && !s.agent_bar.open {
        crate::shell::agentbar::scenes::sample(s);
    }
}

pub fn root(s: &State, window: [f32; 2], reduced_motion: bool) -> El {
    let Some(open) = &s.first_run else { return col() };
    view::view(s, open, window)
        .child(col().key("notices").pin(None, None, Some(space::EDGE), Some(space::EDGE)).gap(8.0).items_end().child(toasts::view(s)))
        .children(confirm::view(s, window))
        .children(crate::intro::view(s, reduced_motion))
}

fn neighbour<T: Copy + PartialEq>(all: &[T; 3], now: T, forward: bool) -> T {
    let at = all.iter().position(|known| *known == now).unwrap_or_default();
    all[(at + if forward { 1 } else { all.len() - 1 }) % all.len()]
}

pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(open) = s.first_run.as_ref() else { return false };
    if open.busy() || (tx.key_repeat() && matches!(ev.key, Key::Enter | Key::Escape)) { return true; }
    let (level, wanted) = (open.talk, Use::of(open.ai, open.agent_mode));
    let (step, chosen, boards, blocked, cancel, report) = (open.step, open.chosen, open.boards.len(), open.blocked.is_some(), open.reopened() && (open.blocked.is_some() || open.step == open.first_step()), open.report.is_some());
    match ev.key {
        Key::Enter => {
            tx.instant();
            if report {
                s.first_run_report_done();
            } else if blocked {
                s.first_run_gate_primary(tx);
            } else {
                s.first_run_primary(false);
            }
        }
        Key::Escape => {
            tx.instant();
            if report {
                s.first_run_report_done();
            } else if cancel {
                s.first_run_cancel();
            } else {
                s.first_run_back();
            }
        }
        Key::Up | Key::Down if step == Step::Ai => {
            tx.instant();
            s.first_run_use(neighbour(&Use::ALL, wanted, ev.key == Key::Down));
        }
        Key::Up | Key::Down if step == Step::Talk => {
            s.first_run_talk(neighbour(&talk::LEVELS, level, ev.key == Key::Down));
            if crate::theme::motion::reduced() {
                tx.instant();
            } else {
                tx.animated();
            }
        }
        Key::Up | Key::Down if step == Step::Boards && boards > 0 => {
            tx.instant();
            let next = if ev.key == Key::Down { (chosen + 1) % boards } else { (chosen + boards - 1) % boards };
            s.first_run_pick_board(next);
        }
        _ => return false,
    }
    true
}

pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let waker = s.waker.clone();
    let Some(open) = s.first_run.as_mut() else { return false };
    let mut changed = false;
    if let Some(scanning) = &open.scanning {
        match scanning.try_recv() {
            Ok((scan, installed)) => {
                open.scanning = None;
                open.take_scan(scan, installed);
                tx.animated();
                changed = true;
            }
            Err(TryRecvError::Disconnected) => {
                open.scanning = None;
                open.take_scan(Scan::default(), None);
                changed = true;
            }
            Err(TryRecvError::Empty) => {}
        }
    }
    changed |= open.thumbs.poll(&mut open.boards, waker.clone(), &s.manager.welcome.closed);
    changed |= boards::poll_preview(s, waker);
    let Some(open) = s.first_run.as_mut() else { return changed };
    match &open.phase {
        Phase::Choosing => {}
        Phase::Working(done) => {
            match done.try_recv() {
                Ok(prepared) => {
                    s.finish_first_run(prepared);
                    changed = true;
                }
                Err(TryRecvError::Disconnected) => {
                    open.phase = Phase::Choosing;
                    s.say(Kind::Refusal { near: None }, "Setup stopped", "Try again to finish setting up Kelvin.");
                    changed = true;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
    }
    changed
}
