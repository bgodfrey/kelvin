use crate::shell::feedback::Kind;
pub(crate) mod circuit;
mod memory;
pub(crate) mod scenes;
pub(crate) mod shared;
pub(crate) mod split;
pub(crate) mod split_memory;
pub(crate) mod sync;
pub(crate) mod tab_strip;

use std::path::{Path, PathBuf};

use super::attach::Event;
use super::open::Opening;
use super::keymap::Action;
use super::leaving::Resolved;
use super::{Class, State, View, tools};

pub use memory::resident_bytes;

#[derive(Default)]
pub struct Workspace {
    tabs: Vec<Tab>,
    active: usize,
    pub supplies: crate::fields_table::supply::Supplies,
    pub circuit: Option<circuit::Clip>,
    pub written: Vec<PathBuf>,
    last_disk_poll: f64,
}

#[derive(Default)]
struct Tab {
    parked: Option<Box<State>>,
    memory: Memory,
    asked: bool,
    resolved: Option<Resolved>,
    changed: Vec<shared::ChangedElsewhere>,
    quiet: bool,
    announced: bool,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Memory {
    #[default]
    Unknown,
    Opening(u64),
    Measured(u64),
}

pub struct TabInfo {
    pub index: usize,
    pub title: String,
    pub unsaved: bool,
    pub changed_on_disk: bool,
    pub active: bool,
    pub memory: Memory,
    pub agent: Option<String>,
}

impl Workspace {
    fn ensure_first(&mut self) {
        if self.tabs.is_empty() {
            self.tabs.push(Tab::default());
            self.active = 0;
        }
    }

    pub fn count(&self) -> usize {
        self.tabs.len().max(1)
    }

    pub fn active(&self) -> usize {
        self.active
    }

    pub(crate) fn parked_mut(&mut self) -> impl Iterator<Item = &mut State> {
        self.tabs.iter_mut().filter_map(|tab| tab.parked.as_deref_mut())
    }

    pub(crate) fn parked(&self) -> impl Iterator<Item = &State> {
        self.tabs.iter().filter_map(|tab| tab.parked.as_deref())
    }
}

pub(crate) fn hand_app_to(from: &mut State, to: &mut State) {
    hand_app(from, to, true);
}

fn hand_app(from: &mut State, to: &mut State, viewports: bool) {
    super::bots::close_preview(from);
    super::bots::close_preview(to);
    let kept_by_the_window = [Class::Window, Class::Carried];
    from.swap_fields(to, &kept_by_the_window);
    from.ui.swap_fields(&mut to.ui, &kept_by_the_window);
    from.ui.outside_review = to.ui.outside_review;
    let (leaving, window): (Vec<_>, Vec<_>) = std::mem::take(&mut to.ui.toasts).into_iter().partition(|toast| toast.undo);
    let mut toasts = window;
    for mut toast in std::mem::take(&mut from.ui.toasts) {
        if !toast.undo {
            toast.id = to.ui.next_toast;
            to.ui.next_toast += 1;
            toast.born = to.ui.now;
            toast.leaving = false;
        }
        toasts.retain(|shown| shown.title != toast.title);
        toasts.push(toast);
    }
    toasts.drain(..toasts.len().saturating_sub(3));
    to.ui.toasts = toasts;
    from.ui.toasts = leaving;
    from.leaving.hand_to(&mut to.leaving);
    to.waker = from.waker.take();
    for (canvas, old) in to.canvases.iter_mut().zip(&from.canvases).filter(|_| viewports) {
        canvas.set_viewport(old.viewport());
    }
}

fn hand_tab_over(from: &mut State, to: &mut State, viewports: bool) {
    hand_app(from, to, viewports);
    from.manager.swap_fields(&mut to.manager, &[Class::Tab]);
    from.palette.swap_fields(&mut to.palette, &[Class::Tab]);
    from.ui.swap_fields(&mut to.ui, &[Class::Carried]);
    to.palette.menu = None;
}

fn hand_tab_to(from: &mut State, to: &mut State) {
    hand_tab_over(from, to, true);
    super::dock::reflect(to);
    split::settle(to);
    hand_agents_back(from, to);
    super::agentbar::chat::hand_over(from, to);
}

fn hand_agents_back(from: &mut State, to: &mut State) {
    std::mem::swap(&mut from.agents, &mut to.agents);
    to.agents.events = from.agents.events.take();
    let port = from.agents.port.or(to.agents.port);
    (from.agents.port, to.agents.port) = (port, port);
    let token = from.agents.token.clone().or_else(|| to.agents.token.clone());
    (from.agents.token, to.agents.token) = (token.clone(), token);
    to.agents.owners = from.agents.owners.clone();
    to.agents.wake_window = None;
    from.agents.wake_window = to.waker.clone();
}

pub(crate) fn route_agent_event(s: &mut State, event: Event) -> Option<Event> {
    if s.tour.is_none() && s.owns_agent_event(&event) {
        return Some(event);
    }
    let (session, now, touring) = (event.session(), s.ui.now, s.tour.is_some());
    let Some(at) = s.workspace.tabs.iter().position(|tab| tab.parked.as_deref().is_some_and(|parked| parked.owns_agent_event(&event))) else {
        return match s.state_behind_tour() {
            Some(origin) => {
                origin.agent_event(event);
                origin.settle_ended();
                None
            }
            None => Some(event),
        };
    };
    let parked = s.workspace.tabs[at].parked.as_deref_mut()?;
    if !touring && let Some(departing) = parked.release_session(session, now) {
        s.agents.arrive(departing, now);
        return Some(event);
    }
    parked.agent_event(event);
    parked.agents.note_frame(now);
    parked.agent_events();
    None
}

pub fn tabs(s: &State) -> Vec<TabInfo> {
    let w = &s.workspace;
    if w.tabs.len() < 2 {
        let title = if s.doc.project.is_empty() && matches!(s.opening, Opening::Empty) { "Kelvin".to_owned() } else { title_of(s) };
        let memory = w.tabs.first().map_or(Memory::Unknown, |tab| tab.memory);
        return vec![TabInfo { index: 0, title, changed_on_disk: shared::changed(s), unsaved: s.doc.dirty || s.symbol_editor.edited || s.unsaved_jobset().is_some(), active: true, memory, agent: s.agents.waits_for_review().map(str::to_owned) }];
    }
    w.tabs
        .iter()
        .enumerate()
        .map(|(index, tab)| {
            let state = tab.parked.as_deref().unwrap_or(s);
            let agent = state.agents.waits_for_review().map(str::to_owned);
            TabInfo { index, changed_on_disk: !tab.changed.is_empty(), title: title_of(state), unsaved: state.doc.dirty || state.symbol_editor.edited || state.unsaved_jobset().is_some(), active: index == w.active, memory: tab.memory, agent }
        })
        .collect()
}

fn title_of(s: &State) -> String {
    match &s.opening {
        Opening::Loading { path, .. } | Opening::Failed { path, .. } if s.doc.project.is_empty() => {
            path.file_stem().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned())
        }
        _ if s.doc.project.is_empty() => "New tab".to_owned(),
        _ => s.doc.project.clone(),
    }
}

pub(crate) fn opened_file(s: &State) -> Option<PathBuf> {
    if let Some(p) = &s.product { return Some(p.path.clone()); }
    match (&s.opening, s.engine.as_ref()) {
        (_, Some(engine)) => {
            let design = engine.design();
            let root = design.schematic.as_ref().and_then(|schematic| schematic.screens.get(schematic.hierarchy.first()?.screen)).map(|loaded| loaded.file.clone());
            engine.project.as_ref().map(|project| project.path.clone()).or_else(|| design.board.as_ref().map(|(file, _)| file.clone())).or(root)
        }
        (Opening::Loading { path, .. } | Opening::Failed { path, .. }, None) => Some(asked_file(path)),
        _ => None,
    }
}

fn asked_file(path: &Path) -> PathBuf {
    if super::assembly::matches(path) { return path.to_owned(); }
    if path.is_dir() {
        return super::open::project_file(path).unwrap_or_else(|_| path.to_path_buf());
    }
    let project = path.with_extension("kicad_pro");
    if project.is_file() { project } else { path.to_path_buf() }
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

pub fn tab_of(s: &State, path: &Path) -> Option<usize> {
    let wanted = asked_file(path);
    let w = &s.workspace;
    if w.tabs.is_empty() {
        return opened_file(s).filter(|file| same_file(file, &wanted)).map(|_| 0);
    }
    w.tabs.iter().enumerate().find_map(|(index, tab)| {
        let state = tab.parked.as_deref().unwrap_or(s);
        opened_file(state).filter(|file| same_file(file, &wanted)).map(|_| index)
    })
}

pub fn another_tab_holds(s: &State, folder: &Path) -> bool {
    s.workspace.parked().any(|tab| tab.engine.as_ref().is_some_and(|engine| same_file(&engine.design().dir, folder)))
}

pub fn parked_scenes(s: &State) -> Vec<u64> {
    s.workspace.parked().flat_map(|state| state.canvases.iter().map(|canvas| canvas.scene.id())).collect()
}

pub(in crate::shell) fn why_busy(s: &State) -> Option<&'static str> {
    if s.plugin_runs() {
        Some("A plugin runs in this tab. Try again when it ends.")
    } else if s.engine_running() {
        Some("A command still runs in this tab. Try again when it ends.")
    } else if s.saving.is_some() {
        Some("This tab is saving. Try again when the save ends.")
    } else if s.checks.fill.is_some() {
        Some("A zone fill still runs in this tab. Try again when it ends.")
    } else if s.checks.running.is_some() {
        Some("A check still runs in this tab. Try again when it ends.")
    } else if s.autoplace_run.is_some() {
        Some("The autoplacer still runs in this tab. Try again when it ends.")
    } else if s.library_load.as_ref().is_some_and(super::library_load::LibraryLoad::reported) {
        Some("A library is still loading in this tab. Try again when it ends.")
    } else if matches!(s.opening, Opening::Loading { .. }) {
        Some("This tab is still opening its project. Try again when it ends.")
    } else if super::modal_open(s) || s.confirm.is_open() {
        Some("A dialog is open in this tab. Close it first.")
    } else if s.console_alive() {
        Some("The Python console of this tab is open. Close it first.")
    } else {
        None
    }
}

pub fn busy(s: &State) -> bool {
    why_busy(s).is_some()
}

fn refuse_if_busy(s: &mut State) -> bool {
    let Some(why) = why_busy(s) else { return false };
    super::bell::ring();
    s.say(Kind::Refusal { near: None }, "Not now", why);
    true
}

pub fn show(s: &mut State, index: usize) -> bool {
    if index != s.workspace.active && refuse_if_busy(s) {
        return false;
    }
    activate(s, index)
}

fn settle(s: &mut State) {
    super::whats_new::withdraw(s);
    tools::route::give_back_now(s);
    tools::selection_tool(s);
    s.finish_edit();
    s.ui.marquee = None;
    s.ui.pointer = None;
    s.ui.pointer_held = None;
    shared::spread(s);
}

pub fn activate(s: &mut State, index: usize) -> bool {
    s.workspace.ensure_first();
    if s.tour.is_some() || index == s.workspace.active || index >= s.workspace.tabs.len() || busy(s) {
        return false;
    }
    let Some(mut incoming) = s.workspace.tabs[index].parked.take() else { return false };
    settle(s);
    let left = s.workspace.active;
    hand_tab_to(s, &mut incoming);
    std::mem::swap(s, &mut *incoming);
    s.workspace.tabs[left].parked = Some(incoming);
    s.workspace.active = index;
    super::assembly::refresh(s);
    s.manager.shown = s.product.is_none() && s.engine.is_none() && !matches!(s.opening, Opening::Loading { .. });
    s.emphasize();
    true
}

pub fn step(s: &mut State, forward: bool) -> bool {
    let count = s.workspace.count();
    if count < 2 {
        return false;
    }
    let next = if forward { (s.workspace.active + 1) % count } else { (s.workspace.active + count - 1) % count };
    show(s, next)
}

pub(super) fn park_and_add(s: &mut State) {
    s.workspace.ensure_first();
    settle(s);
    let mut fresh = Box::new(State::blank());
    fresh.ui.docks.clone_from(&s.ui.docks);
    fresh.ui.split_dock = s.ui.split_dock;
    fresh.ui.panels = s.ui.panels;
    let left = s.workspace.active;
    hand_tab_to(s, &mut fresh);
    std::mem::swap(s, &mut *fresh);
    s.workspace.tabs[left].parked = Some(fresh);
    s.workspace.tabs.push(Tab::default());
    s.workspace.active = s.workspace.tabs.len() - 1;
    s.ui.view = View::Board;
}

pub(in crate::shell) fn park_for_tour(s: &mut State) -> Box<State> {
    s.workspace.ensure_first();
    let mut fresh = Box::new(State::blank());
    hand_tab_to(s, &mut fresh);
    fresh.agent_bar = Box::default();
    std::mem::swap(s, &mut *fresh);
    s.ui.view = View::Board;
    fresh
}

fn retire(s: &mut State) {
    s.ui.marquee = None;
    s.ui.pointer = None;
    s.ui.pointer_held = None;
}

pub(in crate::shell) fn unpark_from_tour(s: &mut State, mut origin: Box<State>, resized: bool) -> Box<State> {
    retire(s);
    hand_tab_over(s, &mut origin, resized);
    hand_agents_back(s, &mut origin);
    std::mem::swap(s, &mut *origin);
    s.emphasize();
    origin
}

pub fn new_tab(s: &mut State) {
    if s.tour_closed() {
        return;
    }
    if refuse_if_busy(s) {
        return;
    }
    if s.engine.is_none() && matches!(s.opening, Opening::Empty) {
        crate::project_manager::start(s);
        return;
    }
    park_and_add(s);
    crate::project_manager::start(s);
}

pub fn open_project(s: &mut State, file: PathBuf, override_foreign: bool) -> bool {
    if s.tour_closed() {
        return false;
    }
    if let Some(index) = tab_of(s, &file) {
        s.manager.shown = false;
        if index != s.workspace.active() {
            show(s, index);
        }
        return true;
    }
    if s.product.is_none() && s.engine.is_none() && !matches!(s.opening, Opening::Loading { .. }) {
        return false;
    }
    if refuse_if_busy(s) {
        return true;
    }
    park_and_add(s);
    crate::project_manager::open_in_place(s, file, override_foreign);
    true
}

pub fn nothing_to_close(s: &State) -> bool {
    s.workspace.count() == 1 && (s.ds.is_some() || matches!(s.opening, Opening::Empty))
}

pub fn close_active(s: &mut State) {
    if refuse_if_busy(s) {
        return;
    }
    s.before_leaving_the_project(remove_active);
}

pub fn close_tab(s: &mut State, index: usize) {
    let from = s.workspace.active();
    if index == from {
        return close_active(s);
    }
    if !show(s, index) || refuse_if_busy(s) {
        return;
    }
    let back = if from > index { from - 1 } else { from };
    s.before_leaving_the_project(move |s| {
        remove_active(s);
        activate(s, back);
    });
}

fn remove_active(s: &mut State) {
    s.agent_arrivals();
    shared::spread(s);
    crate::project_manager::close_current(s);
    s.workspace.ensure_first();
    if s.workspace.tabs.len() == 1 {
        s.agents_forget_project();
        s.switch_project(None);
        s.palette.swap_fields(&mut Default::default(), &[Class::Tab]);
        s.palette.menu = None;
        s.ui.palette_open = false;
        s.workspace.tabs[0].memory = Memory::Unknown;
        crate::project_manager::start(s);
        return;
    }
    let closing = s.workspace.active;
    let next = if closing + 1 < s.workspace.tabs.len() { closing + 1 } else { closing - 1 };
    let mut incoming = s.workspace.tabs[next].parked.take().expect("a parked tab holds its project");
    hand_tab_to(s, &mut incoming);
    std::mem::swap(s, &mut *incoming);
    incoming.hand_sessions_to(s);
    super::drop_later(incoming.engine.take());
    super::drop_later(incoming.pcb.take());
    drop(incoming);
    s.workspace.tabs.remove(closing);
    s.workspace.active = if next > closing { next - 1 } else { next };
    s.emphasize();
}

pub fn holds(s: &State) -> bool {
    s.workspace.parked().any(|state| state.saving.is_some() || state.unsaved_work())
}

pub fn forget_quit(s: &mut State) {
    for tab in &mut s.workspace.tabs {
        tab.asked = false;
        tab.resolved = None;
    }
}

pub fn resolved_by_the_user(s: &State) -> Option<Resolved> {
    s.workspace.tabs.get(s.workspace.active).and_then(|tab| tab.resolved)
}

pub fn resolve(s: &mut State, resolved: Resolved) {
    s.workspace.ensure_first();
    let active = s.workspace.active;
    s.workspace.tabs[active].resolved = Some(resolved);
}

pub fn unresolved(s: &State) -> bool {
    s.workspace.tabs.iter().any(|tab| tab.parked.as_deref().is_some_and(|parked| parked.unsaved_work() && !parked.answered(tab.resolved)))
}

pub fn ask_before_quit(s: &mut State, quit: impl FnOnce(&mut State) + 'static) {
    s.workspace.ensure_first();
    forget_quit(s);
    ask_next(s, Box::new(quit));
}

fn ask_next(s: &mut State, quit: Box<dyn FnOnce(&mut State)>) {
    let active = s.workspace.active;
    if !s.workspace.tabs[active].asked {
        s.workspace.tabs[active].asked = true;
        return s.before_quitting_the_tab(move |s, resolved| {
            if let Some(tab) = s.workspace.tabs.get_mut(active) {
                tab.resolved = Some(resolved);
            }
            ask_next(s, quit)
        });
    }
    let waiting = s.workspace.tabs.iter().position(|tab| !tab.asked && tab.parked.as_deref().is_some_and(State::unsaved_work));
    match waiting {
        Some(index) if activate(s, index) => ask_next(s, quit),
        Some(index) => {
            let name = tabs(s).get(index).map(|tab| tab.title.clone()).unwrap_or_default();
            let why = why_busy(s).unwrap_or_default();
            super::bell::ring();
            super::leaving::cancel(s);
            s.say(Kind::Refusal { near: None }, "Kelvin did not quit", format!("{name} has unsaved changes. {why}"));
        }
        None if s.unsaved_work() && !s.answered(s.workspace.tabs[active].resolved) => {
            s.workspace.tabs[active].asked = false;
            s.workspace.tabs[active].resolved = None;
            ask_next(s, quit)
        }
        None => match s.workspace.tabs.iter().position(|tab| tab.parked.as_deref().is_some_and(|parked| parked.unsaved_work() && !parked.answered(tab.resolved))) {
            Some(index) => {
                s.workspace.tabs[index].asked = false;
                s.workspace.tabs[index].resolved = None;
                ask_next(s, quit)
            }
            None => quit(s),
        },
    }
}

pub fn left(s: &mut State) {
    for tab in &mut s.workspace.tabs {
        let Some(parked) = tab.parked.as_deref_mut() else { continue };
        parked.shutdown_plugin_processes();
        parked.finish_saving();
        split_memory::save_views(parked);
        parked.write_view_settings();
        let keep = parked.unsaved_work() && !parked.answered(tab.resolved);
        parked.close_autosave(keep);
        crate::project_manager::release(parked, keep);
    }
}

pub fn poll(s: &mut State, now: f64) -> bool {
    measure(s);
    let mut changed = s.fields_table_follow() | s.supplies_poll() | split::follow(s) | split::build_model(s) | sync::poll(s, now) | shared::spread(s);
    changed |= poll_disk(s, now);
    shared::announce(s);
    shared::ask_when_due(s);
    for tab in &mut s.workspace.tabs {
        if let Some(parked) = tab.parked.as_deref_mut() {
            parked.agents.note_frame(now);
            changed |= parked.autosave_tick(now) | parked.agent_events() | parked.take_plugin_tests() | super::agentbar::poll(parked);
        }
    }
    changed
}

pub(crate) fn away_or_saving(s: &State) -> bool {
    s.away.is_some() || s.saving.is_some()
}

const DISK_POLL_SECONDS: f64 = 2.0;

pub(super) fn tick(s: &mut State, now: f64, tx: &mut rune::Tx) -> bool {
    let changed = poll(s, now);
    if !rune::is_headless() && s.engine.is_some() && matches!(s.opening, Opening::Ready) && !s.confirm.is_open() && !shared::changed(s) {
        let next = s.workspace.last_disk_poll + DISK_POLL_SECONDS;
        tx.wake_at(if next > now { next } else { now + DISK_POLL_SECONDS });
    }
    changed
}

fn poll_disk(s: &mut State, now: f64) -> bool {
    if crate::embed::on() || rune::is_headless() || !matches!(s.opening, Opening::Ready) || s.confirm.is_open() || away_or_saving(s) {
        return false;
    }
    if now - s.workspace.last_disk_poll < DISK_POLL_SECONDS {
        return false;
    }
    s.workspace.last_disk_poll = now;
    let Some(engine) = s.engine.as_ref() else { return false };
    let files = engine.disk_changes();
    !files.is_empty() && shared::external(s, &files)
}

pub fn run(s: &mut State, action: Action) {
    match action {
        Action::NewTab => new_tab(s),
        Action::NextTab => {
            step(s, true);
        }
        Action::PreviousTab => {
            step(s, false);
        }
        Action::SplitView => split::toggle(s),
        Action::FocusLeftHalf => split::focus(s, s.split.left),
        Action::FocusRightHalf => split::focus(s, s.split.right),
        Action::SplitViewModel => split::toggle_model(s),
        Action::SplitSchematic3d => split::toggle_schematic_model(s),
        Action::SwapSplitSides => split::swap(s),
        Action::ToggleSplitLink => split::toggle_link(s),
        Action::SplitWithSchematic => split::split_with(s, View::Schematic),
        Action::SplitWithBoard => split::split_with(s, View::Board),
        Action::SplitWith3d => split::split_with(s, View::Board3d),
        Action::CloseSplit => split::close_split(s),
        Action::ToggleBoardCheck => sync::toggle(s),
        Action::FullWidthPane => split::full_width(s),
        Action::ToggleBom => s.toggle_bom(),
        Action::CopyCircuit => circuit::copy(s),
        Action::PasteCircuit => circuit::paste(s),
        _ => {}
    }
}

fn measure(s: &mut State) {
    let loading = matches!(s.opening, Opening::Loading { .. });
    let settled = matches!(s.opening, Opening::Ready) && s.connecting.is_none() && s.rebuilding.is_none();
    s.workspace.ensure_first();
    let active = s.workspace.active;
    let memory = s.workspace.tabs[active].memory;
    s.workspace.tabs[active].memory = match memory {
        Memory::Unknown | Memory::Measured(_) if loading => resident_bytes().map_or(Memory::Unknown, Memory::Opening),
        Memory::Opening(before) if settled => resident_bytes().map_or(Memory::Unknown, |after| {
            let added = after.saturating_sub(before);
            eprintln!("kelvin: {} added {:.0} MB resident", s.doc.project, added as f64 / 1e6);
            Memory::Measured(added)
        }),
        other => other,
    };
    if matches!(memory, Memory::Opening(_)) && matches!(s.workspace.tabs[active].memory, Memory::Measured(_)) {
        warn_on_memory(s);
    }
}

const MEMORY_SHARE: f64 = 0.6;

fn warn_on_memory(s: &mut State) {
    let held: u64 = s.workspace.tabs.iter().map(|tab| if let Memory::Measured(bytes) = tab.memory { bytes } else { 0 }).sum();
    let Some(physical) = memory::physical_bytes() else { return };
    if s.workspace.tabs.len() < 2 || (held as f64) < MEMORY_SHARE * physical as f64 {
        return;
    }
    let gb = |bytes: u64| bytes as f64 / 1e9;
    s.say(Kind::Info, "Open tabs use much memory", format!("The {} open projects hold about {:.1} GB of this computer's {:.0} GB. Close a tab you do not need to keep Kelvin quick.", s.workspace.tabs.len(), gb(held), gb(physical)));
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod recheck_tests;


#[cfg(test)]
mod mouse_orbit_tests;
