use rune::{Cursor, El, Icon, Key, auto_grow, col, edit_access, el, icon, row, text, text_input};
use rune_kit::glyphs;

use super::super::State;
use super::super::agent::presence_dot;
use super::super::chrome::{Cut, Weight, button_caps, button_caps_if, surface};
use super::super::icons;
use super::super::keymap::Action;
use super::super::model::AgentMode;
use kelvin_ax::programs::agents::Like;
use super::{Menu, close, close_menu, glyph, submit, toggle_menu};
use crate::connect_agents::marks;
use crate::theme::{Colors, motion, radius, space, text as ty};
use kelvin_ax::access::Level;

pub const WIDTH: f32 = 640.0;
pub const COMPACT_BELOW: f32 = 520.0;
pub(super) const SEG_H: f32 = space::ICON_BUTTON;
pub(super) const PAD: f32 = 4.0;
const INPUT_LINES: usize = 5;

pub(super) fn mark_of(like: Option<Like>) -> &'static Icon {
    like.and_then(marks::of_like).unwrap_or(&glyphs::SPARKLE)
}

pub(in crate::shell) fn mark_icon(c: &Colors, like: Option<Like>, size: f32) -> El {
    let color = match like {
        Some(Like::Claude) => crate::theme::marks::claude_mark(),
        Some(Like::Codex | Like::Droid | Like::OpenCode | Like::Acp) => c.ink,
        None => c.ink_muted,
    };
    icon(mark_of(like), size).color(color)
}

pub(super) fn pill(c: &Colors, key: &'static str, width: f32) -> El {
    surface(c).key(key).w(width).min_w(0.0).shrink().padding(PAD).radius(radius::FULL).transition(motion::at_once()).role("region").label("Ask an agent")
}

pub(super) fn divider(c: &Colors) -> El {
    el().w(1.0).h(space::DIVIDER_H).mx(crate::theme::step::HALF).fill(c.rule).a11y_hidden()
}

pub(super) fn soft(c: &Colors, key: impl Into<String>, label: impl Into<String>) -> El {
    row().key(key.into()).h(SEG_H).items_center().radius(radius::FULL).hover(c.hover).press(c.pressed).cursor(Cursor::Pointer).focusable(true).role("button").label(label.into())
}

pub(super) fn action_button(s: &State, key: &str, label: &str, action: Action, primary: bool, compact: bool) -> El {
    let caps = if compact { Vec::new() } else { s.keymap.caps(action) };
    button_caps(&s.theme.kit, &s.theme.c, key, label, caps, Weight::of(primary)).on_press(move |s: &mut State| s.run(action))
}

pub(super) fn action_button_if(s: &State, key: &str, label: &str, action: Action, primary: bool, compact: bool, enabled: bool) -> El {
    let caps = if compact { Vec::new() } else { s.keymap.caps(action) };
    let button = button_caps_if(&s.theme.kit, &s.theme.c, key, label, caps, Weight::of(primary), enabled);
    if enabled { button.on_press(move |s: &mut State| s.run(action)) } else { button }
}

pub(super) fn provider_label(s: &State) -> String {
    let bar = &s.agent_bar;
    match bar.agent() {
        Some(agent) => format!("Agent {}, {}. Choose agent", agent.name, super::shown_path(&agent.program)),
        None => "No agent. Choose agent".to_owned(),
    }
}

pub(super) fn mark_button(s: &State) -> El {
    let c = &s.theme.c;
    let like = s.agent_bar.agent().map(|agent| agent.like);
    soft(c, "agent-mark", provider_label(s))
        .pl(8.0)
        .pr(crate::theme::step::S1H)
        .gap(4.0)
        .child(mark_icon(c, like, 16.0))
        .child(icon(&icons::CHEVRON_DOWN, 12.0).color(c.ink_muted))
        .on_press(|s: &mut State| toggle_menu(s, Menu::Provider))
}

pub(super) fn history_button(s: &State) -> El {
    let c = &s.theme.c;
    soft(c, "agent-history", "Conversation history")
        .w(SEG_H)
        .justify_center()
        .help("Conversation history")
        .child(icon(&glyph::HISTORY, 16.0).color(c.ink_muted))
        .on_press(|s: &mut State| toggle_menu(s, Menu::History))
}

pub(super) fn access_words(level: Level) -> &'static str {
    match level {
        Level::Read => "The agent can inspect this design. Edits require write access.",
        Level::Design => "Can read and edit the board and schematic.",
        Level::Project => "Can edit the design and write project files.",
        Level::All => "Can edit files, use the network and open programs.",
    }
}

pub(super) fn mode_name(mode: AgentMode) -> &'static str {
    match mode {
        AgentMode::Review => "Review",
        AgentMode::ApplyThenReview => "Auto-apply",
        AgentMode::TrustedLive => "Trusted",
    }
}

pub(super) fn edits_wait(s: &State) -> bool {
    s.agent_bar.level != Level::Read && s.doc.agent.mode == AgentMode::Review
}

pub(super) fn mode_button(s: &State, compact: bool) -> El {
    let c = &s.theme.c;
    let level = s.agent_bar.level;
    let read_only = level == Level::Read;
    let word = if read_only { "Read-only" } else { mode_name(s.doc.agent.mode) };
    soft(c, "agent-mode", format!("Agent changes: {word}. {}", access_words(level)))
        .px(8.0)
        .gap(4.0)
        .children((!compact).then(|| icon(&glyph::ACCESS, 14.0).color(if read_only { c.warning } else { c.ink_muted })))
        .child(text(word).font(ty::LABEL).color(if read_only { c.warning } else { c.ink }).max_lines(1))
        .child(icon(&icons::CHEVRON_DOWN, 12.0).color(c.ink_muted))
        .on_press(|s: &mut State| toggle_menu(s, Menu::Mode))
}

pub(super) fn send_button(s: &State) -> El {
    let c = &s.theme.c;
    let editor = super::editor_chat(s);
    let preparing = editor && !s.agent_bar.pictures.pending.is_empty();
    let ready = !preparing && (!s.agent_bar.edit.text.trim().is_empty() || (editor && !s.agent_bar.pictures.ready.is_empty()));
    let button = row().key("agent-send").size(SEG_H, SEG_H).items_center().justify_center().radius(radius::FULL).fill(if ready { c.ink } else { c.well }).role("button").label("Send").child(icon(&glyph::SEND, 16.0).color(if ready { c.panel } else { c.ink_muted }));
    if ready {
        button.help("Send").cursor(Cursor::Pointer).focusable(true).on_press(submit)
    } else {
        button.disabled(true).help(if preparing { "Preparing images…" } else { "Type a request to send" })
    }
}

fn on_key(s: &mut State, ev: &rune::KeyEvent, tx: &mut rune::Tx) -> bool {
    if s.agent_bar.edit.is_composing() {
        return false;
    }
    let nothing_typed = s.agent_bar.edit.text.is_empty() && !s.agent_bar.edit.has_history();
    let passed = s.keymap.actions(ev, tx, s.area()).into_iter().find(|action| matches!(action, Action::AcceptProposal | Action::RejectProposal | Action::StopAgent | Action::AgentBar | Action::AgentWorkspace | Action::KeepAgentRun | Action::UndoAgentRun) || (nothing_typed && matches!(action, Action::Undo | Action::Redo)));
    if let Some(action) = passed {
        if tx.key_repeat() && matches!(action, Action::AcceptProposal | Action::RejectProposal) { return true; }
        tx.instant();
        s.run(action);
        return true;
    }
    if super::tasks::mention_key(s, ev, tx) { return true; }
    match ev.key {
        Key::Enter if !ev.mods.shift => {
            tx.instant();
            if super::tasks::shown(s) && s.agent_bar.agent().is_none() {
                super::tasks::logins::open(s);
            } else {
                submit(s);
            }
            true
        }
        Key::Escape => {
            tx.instant();
            escape(s, tx);
            true
        }
        _ => false,
    }
}

pub(in crate::shell) fn escape(s: &mut State, tx: &mut rune::Tx) -> bool {
    if let Some(menu) = close_menu(s) {
        tx.return_focus(trigger_key(menu), true);
        return true;
    }
    if super::tasks::escape(s, tx) { return true; }
    if s.agent_bar.open {
        if !super::chat::shown(s) {
            close(s);
        }
        if let Some(canvas) = super::super::canvas_key(s) {
            tx.focus(canvas, true);
        } else {
            tx.blur();
        }
        return true;
    }
    false
}

pub(super) fn trigger_key(menu: Menu) -> &'static str {
    match menu {
        Menu::Provider | Menu::Model | Menu::Effort => "agent-mark",
        Menu::Mode => "agent-mode",
        Menu::History => "agent-history",
        Menu::Edits => "agent-summary",
    }
}

pub(super) fn input(s: &State) -> El {
    let c = &s.theme.c;
    let bar = &s.agent_bar;
    let name = bar.agent().map_or("the agent", |agent| agent.name.as_str());
    let bots = super::tasks::shown(s);
    let hint = if bots && bar.history.active.bot == super::tasks::Bot::Projects && bar.history.active.turns.is_empty() {
        "Describe your idea in a sentence or two".to_owned()
    } else if bots {
        format!("Message {}", bar.history.active.bot.title(bar))
    } else if bar.docked && super::editor_chat(s) && bar.pictures.ready.is_empty() && bar.pictures.pending.is_empty() {
        "Ask a question, paste or drop an image…".to_owned()
    } else { "Ask about this design…".to_owned() };
    let field = text_input(&bar.edit, if bots { ty::MESSAGE } else { ty::BODY })
        .color(c.ink)
        .key("agent-input")
        .label(format!("Ask {name}"))
        .placeholder(hint, c.ink_muted)
        .caret(c.accent, c.text_selection)
        .on_edit(edit_access(|s: &mut State| &mut s.agent_bar.edit))
        .on_input_key(on_key);
    let field = super::images::field(s, field);
    let field = if bar.docked || bots { field } else { field.autofocus() };
    let area = col().key("agent-field").grow(1.0).min_w(0.0).min_h(SEG_H).justify_center()
        .children(super::images::previews(s)).child(auto_grow(field, 1, INPUT_LINES));
    if bar.docked { area } else { super::images::target(s, area) }
}

fn example_row(s: &State) -> El {
    let c = &s.theme.c;
    let send = soft(c, "agent-send", "Preview the local routing example")
        .w(SEG_H).justify_center().fill(c.ink).autofocus()
        .help("Preview the local routing example")
        .child(icon(&glyph::SEND, 16.0).color(c.panel))
        .children(super::super::tour::Cue::Send.mark(s))
        .on_press_tx(super::super::tour::review_example);
    row().items_center().gap(space::ROW_PAD)
        .child(el().size(SEG_H, SEG_H).center().child(mark_icon(c, None, 16.0)))
        .child(Cut::Tail.text("Route R1.2 to D1.2 on F.Cu.").font(ty::BODY).color(c.ink).grow(1.0).min_w(0.0))
        .child(icon(&glyph::ACCESS, 14.0).color(c.ink_muted))
        .child(text(mode_name(AgentMode::Review)).font(ty::LABEL).color(c.ink))
        .child(send)
}

fn ask_row(s: &State, compact: bool) -> El {
    let c = &s.theme.c;
    let model = (!compact && s.agent_bar.agent().is_some_and(|agent| agent.like != Like::Droid)).then(|| {
        let choice = s.agent_bar.choice();
        let name = if choice.model.is_empty() { "Model".to_owned() } else { choice.model_title() };
        soft(c, "agent-model", format!("Choose model. {name}")).px(crate::theme::step::S1H).gap(crate::theme::step::S1)
            .child(Cut::Tail.text(name).font(ty::LABEL).color(c.ink).max_w(112.0).max_lines(1))
            .child(icon(&icons::CHEVRON_DOWN, 12.0).color(c.ink_muted))
            .on_press(|s: &mut State| toggle_menu(s, Menu::Model))
    });
    row().gap(4.0).items_end().child(mark_button(s)).children(model).child(divider(c).mb(crate::theme::step::S1H)).child(input(s)).children((!compact).then(|| super::chat::open_button(s))).child(mode_button(s, compact)).child(send_button(s))
}

pub(super) fn step_words(s: &State) -> String {
    let bar = &s.agent_bar;
    let name = bar.agent().map_or("The agent", |agent| agent.name.as_str());
    let said = s.doc.agent.session.as_ref().filter(|session| bar.running.as_ref().is_some_and(|run| !run.sessions.is_empty()) && session.name == name).map(|session| session.activity.clone()).filter(|words| !words.trim().is_empty());
    said.or_else(|| bar.history.active.turns.last().and_then(|turn| turn.steps.last().cloned())).unwrap_or_else(|| if s.engine.is_none() { format!("{name} is thinking…") } else { format!("{name} is reading the design\u{2026}") })
}

pub(super) fn elapsed(secs: u32) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

fn working_row(s: &State, compact: bool) -> El {
    let c = &s.theme.c;
    let started = s.agent_bar.started().unwrap_or(s.ui.now);
    let words = step_words(s);
    row()
        .gap(4.0)
        .items_center()
        .h(SEG_H)
        .child(mark_button(s))
        .child(divider(c))
        .child(el().w(14.0).h(SEG_H).items_center().justify_center().child(presence_dot(c, true)))
        .child(Cut::Tail.text(&words).key("agent-step").font(ty::BODY).color(c.ink).max_lines(1).grow(1.0).min_w(0.0).help(words).role("status"))
        .children((!compact).then(|| text(elapsed((s.ui.now - started).max(0.0) as u32)).font(ty::FIGURE).color(c.ink_muted).pr(4.0)))
        .child(history_button(s))
        .child(action_button(s, "agent-stop", "Stop", Action::StopAgent, false, compact))
}

fn notice_row(s: &State, line: super::Line) -> El {
    let c = &s.theme.c;
    let (words, action) = match line {
        super::Line::Opening => ("Opening project…".to_owned(), None),
        super::Line::NoProject => ("Open a project to ask an agent.".to_owned(), Some(button_caps(&s.theme.kit, c, "agent-open", "Open project\u{2026}", s.keymap.caps(Action::OpenProject), Weight::Primary).on_press(|s: &mut State| {
            close(s);
            s.run(Action::OpenProject);
        }))),
        _ if !s.agent_bar.needs_access.is_empty() => ("Allow an agent to start".to_owned(), Some(button_caps(&s.theme.kit, c, "agent-accounts", "Accounts", Vec::new(), Weight::Secondary)
            .on_press(super::super::bots::open_accounts))),
        _ => ("No agent connected".to_owned(), Some(button_caps(&s.theme.kit, c, "agent-install", "Install…", Vec::new(), Weight::Secondary).on_press(|s: &mut State| super::chat::set(s, true)))),
    };
    let connect = (line == super::Line::NoAgent && s.agent_bar.needs_access.is_empty()).then(|| action_button(s, "agent-connect-outside", "Connect\u{2026}", Action::ConnectAgentOutside, false, true));
    row()
        .gap(crate::theme::step::S1H)
        .items_center()
        .h(SEG_H)
        .child(mark_button(s))
        .child(divider(c))
        .child(Cut::Tail.text(&words).key("agent-notice").font(ty::BODY).color(c.ink).max_lines(1).grow(1.0).min_w(0.0).help(words).role("status"))
        .children(action)
        .children(connect)
        .child(close_button(s))
}

fn close_button(s: &State) -> El {
    let c = &s.theme.c;
    soft(c, "agent-close", "Close the agent bar").w(SEG_H).justify_center().help("Close").child(icon(&glyphs::CLOSE, 12.0).color(c.ink_muted)).on_press(|s: &mut State| close(s))
}

pub(super) fn line_view(s: &State, line: super::Line, width: f32) -> Option<El> {
    let c = &s.theme.c;
    let compact = width < COMPACT_BELOW;
    let inner = match line {
        super::Line::Off => return None,
        super::Line::Review => return Some(super::review::bar_row(s, width, compact)),
        super::Line::Ask if s.tour_agent_intro() => example_row(s),
        super::Line::Ask => ask_row(s, compact),
        super::Line::Working => working_row(s, compact),
        super::Line::NoProject | super::Line::Opening | super::Line::NoAgent => notice_row(s, line),
    };
    Some(pill(c, "agent-bar", width).child(inner))
}
