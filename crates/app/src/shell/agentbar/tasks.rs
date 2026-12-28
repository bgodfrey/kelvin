mod faces;
pub(super) mod follow;
mod mentions;
pub(super) mod logins;
mod roster;
mod settings;
mod view;

use rune::{Color, Cursor, El, Key, KeyEvent, TextEdit, Tx, icon, row, text};

use super::super::keymap::Action;
use super::super::{State, View, icons};
use super::store::Conversation;
use super::{Line, glyph, line};
use crate::theme::{motion, radius, space, step, text as ty};
pub(in crate::shell) use faces::Bot;
pub(in crate::shell) use view::root;
pub(super) use view::welcome;
pub(super) use mentions::{choose_mention, mention_key};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Direction {
    Contacts,
    Journal,
    Focus,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Pane {
    #[default]
    Conversation,
    History,
    Bots,
    Details,
    Settings,
    Accounts,
}

struct Inspection {
    sheet: Option<(usize, Option<kelvin_engine::kiid::Kiid>)>,
    follow: Option<follow::Follow>,
    view: View,
    cameras: Vec<([f64; 2], f64, bool)>,
}

pub(super) struct Workspace {
    direction: Direction,
    was_open: bool,
    was_docked: bool,
    pane: Pane,
    inspection: Option<Inspection>,
    collapsed: bool,
    query: TextEdit,
    form: Option<settings::Form>,
    accounts: logins::Accounts,
    mentions: mentions::Picker,
}

pub(in crate::shell) fn shown(s: &State) -> bool {
    s.agent_bar.workspace.is_some()
}

fn work(s: &State) -> &Workspace {
    s.agent_bar.workspace.as_ref().expect("agent mode is open")
}

fn editing(s: &mut State) -> &mut Workspace {
    s.agent_bar.workspace.as_mut().expect("agent mode is open")
}

pub(super) fn enter(s: &mut State, direction: Direction) {
    let was_open = s.agent_bar.open;
    let was_docked = s.agent_bar.docked;
    if !was_open && s.agent_bar.running.is_none() {
        s.agent_bar.scan();
    }
    super::follow_project(s);
    s.agent_bar.reload_bots();
    let bar = &mut s.agent_bar;
    bar.workspace = Some(Workspace { direction, was_open, was_docked, pane: Pane::Conversation, inspection: None, collapsed: false, query: TextEdit::default(), form: None, accounts: Default::default(), mentions: Default::default() });
    if bar.history.active.bot == Bot::Assistant && bar.history.active.turns.is_empty() && bar.edit.text.is_empty() {
        bar.history.active.bot = Bot::Projects;
        bar.bot_defaults(Bot::Projects);
    }
    bar.open = true;
    bar.menu = None;
    bar.edit.focused = true;
}

pub(in crate::shell) fn home(s: &mut State, headless: bool) {
    crate::project_manager::launch(s);
    if !headless { after_setup(s); }
}

pub(crate) fn after_setup(s: &mut State) {
    if !cfg!(test) && !rune::is_headless() && !shown(s) && s.first_run.is_none() && s.engine.is_none()
        && crate::project_manager::welcome_shown(s) && crate::ai_switch::agent_mode(s) {
        super::super::bots::enter(s);
    }
}

pub(in crate::shell) fn toggle(s: &mut State) {
    if !crate::ai_switch::agent_mode(s) {
        return;
    }
    if shown(s) {
        stop_inspecting(s);
        let bar = &mut s.agent_bar;
        if let Some(old) = bar.workspace.take() {
            bar.open = old.was_open;
            bar.docked = old.was_docked;
            bar.menu = None;
            bar.edit.focused = false;
            bar.save();
        }
    } else if s.bots.shown {
        super::super::bots::leave(s);
    } else {
        super::super::bots::enter(s);
    }
}

pub(in crate::shell) fn switch(s: &State, wide: bool) -> El {
    let c = &s.theme.c;
    let active = shown(s);
    let label = if active { "Back to editor" } else { "Open agent mode" };
    row().key("agent-workspace").h(space::ROW_H).px(step::S2).gap(step::S1H).items_center()
        .radius(radius::BUTTON).fill(Color::TRANSPARENT).hover(c.hover).press(c.pressed)
        .motion(motion::FAST).cursor(Cursor::Pointer).focusable(true)
        .role("button").label(label).help(label).help_keys(s.keymap.caps(Action::AgentWorkspace))
        .child(icon(if active { &icons::COLUMNS } else { &glyph::TASKS }, 16.0).color(c.ink))
        .children(wide.then(|| text(if active { "Editor" } else { "Agents" }).font(ty::BODY_MEDIUM).color(c.ink)))
        .on_press(|s: &mut State| s.run(Action::AgentWorkspace))
}

pub(super) fn contacts(s: &State) -> bool {
    shown(s) && work(s).direction != Direction::Journal
}

fn sidebar(s: &State, width: f32) -> f32 {
    if work(s).direction == Direction::Focus || width < 700.0 {
        0.0
    } else if work(s).collapsed || (work(s).inspection.is_some() && width < 1210.0) {
        72.0
    } else {
        (width * 0.235).clamp(264.0, 340.0)
    }
}

pub(in crate::shell) fn drawing_left(s: &State, width: f32) -> Option<f32> {
    s.agent_bar.workspace.as_ref()?.inspection.as_ref()?;
    let start = sidebar(s, width);
    Some(if width < 820.0 { 0.0 } else { start + ((width - start) * 0.415).clamp(340.0, 500.0) })
}

pub(super) fn inspecting(s: &State) -> bool {
    s.agent_bar.workspace.as_ref().is_some_and(|work| work.inspection.is_some())
}

fn stop_inspecting(s: &mut State) {
    if let Some(saved) = editing(s).inspection.take() {
        if let Some((index, group)) = saved.sheet {
            follow::visit(s, index, group);
        }
        s.set_view(saved.view);
        super::jobs::casing::clear_overlay(s);
        for (canvas, (centre, zoom, fitted)) in s.canvases.iter_mut().zip(saved.cameras) {
            canvas.jump_to((centre, zoom));
            canvas.fitted = fitted;
        }
    }
}

pub(super) fn inspect(s: &mut State) {
    if !shown(s) { return; }
    if work(s).inspection.is_some() {
        stop_inspecting(s);
        return;
    }
    let saved = Inspection { sheet: s.sheets.as_ref().map(|s| (s.current, s.entered)), follow: None, view: s.ui.view, cameras: s.canvases.iter().map(|c| (c.center, c.points_per_nm, c.fitted)).collect() };
    editing(s).inspection = Some(saved);
    let view = if s.pcb.is_some() { View::Board } else { View::Schematic };
    s.set_view(view);
    let [_, _, width, height] = super::super::frame::Frame::of(s, s.ui.window_size).free();
    s.canvases[view.canvas()].set_viewport([f64::from(width), f64::from(height)]);
    if view == View::Board && s.agents.ghost.as_ref().is_some_and(|g| g.bounds().is_some()) {
        locate(s);
    } else {
        s.fit(view, false);
    }
}

fn locate(s: &mut State) {
    let Some(bounds) = s.agents.ghost.as_ref().and_then(|ghost| ghost.bounds()) else { return };
    let (lo, hi) = (bounds.origin(), bounds.end());
    let centre = [(f64::from(lo.x) + f64::from(hi.x)) / 2.0, (f64::from(lo.y) + f64::from(hi.y)) / 2.0];
    let canvas = &mut s.canvases[super::super::BOARD];
    let [width, height] = canvas.viewport();
    let wide = (f64::from(hi.x) - f64::from(lo.x)).max(16e6);
    let high = (f64::from(hi.y) - f64::from(lo.y)).max(16e6);
    canvas.jump_to((centre, (width / wide).min(height / high) / 2.4));
}

fn title(chat: &Conversation) -> &str {
    let prompt = chat.turns.first().map_or(chat.draft.as_str(), |turn| turn.prompt.as_str());
    prompt.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("New conversation")
}

fn show(s: &mut State, pane: Pane) {
    let work = editing(s);
    work.pane = if work.pane == pane { Pane::Conversation } else { pane };
    s.agent_bar.menu = None;
}

fn open(s: &mut State, id: Option<u64>, bot: Bot) {
    if s.agent_bar.history.active.id != id.unwrap_or(u64::MAX) {
        if s.agent_bar.running.is_some() || s.agents.pending.is_some() {
            s.agent_bar.problem = Some("Finish this run before switching conversations.".into());
            return;
        }
        super::select_chat(s, id);
        if id.is_none() {
            s.agent_bar.history.active.bot = bot;
            s.agent_bar.bot_defaults(bot);
            s.agent_bar.save();
        }
    }
    if shown(s) {
        let work = editing(s);
        work.pane = Pane::Conversation;
        work.query = TextEdit::default();
        work.mentions = mentions::Picker::default();
    }
}

pub(super) fn open_bot(s: &mut State, bot: Bot) {
    let history = &s.agent_bar.history;
    let id = if history.active.bot == bot {
        Some(history.active.id)
    } else {
        history.saved.iter().filter(|c| c.bot == bot).map(|c| c.id).max()
    };
    open(s, id, bot);
}

pub(super) fn escape(s: &mut State, tx: &mut Tx) -> bool {
    if !shown(s) { return false; }
    if work(s).pane != Pane::Conversation {
        editing(s).pane = Pane::Conversation;
    } else if !work(s).query.text.is_empty() {
        editing(s).query = TextEdit::default();
    } else if work(s).inspection.is_some() {
        stop_inspecting(s);
    } else {
        tx.blur();
    }
    true
}

pub(in crate::shell) fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.key == Key::Escape {
        return super::view::escape(s, tx);
    }
    let allow = |action: &Action| matches!(action, Action::AgentWorkspace | Action::StopAgent | Action::RejectProposal | Action::AcceptProposal | Action::KeepAgentRun | Action::UndoAgentRun);
    if let Some(action) = s.keymap.actions(ev, tx, s.area()).into_iter().find(allow) {
        tx.instant();
        s.run(action);
        return true;
    }
    if let Key::Text(value) = &ev.key && !ev.mods.alt && !ev.mods.ctrl && !ev.mods.cmd && work(s).pane == Pane::Conversation && matches!(line::of(s), Line::Ask | Line::NoAgent) {
        s.agent_bar.edit.paste(value);
        tx.focus("agent-input", false);
        return true;
    }
    false
}
