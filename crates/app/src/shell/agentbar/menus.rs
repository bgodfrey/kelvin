use rune::{Cursor, El, col, el, icon, row, text};
use rune_kit::glyphs;

use super::super::State;
use super::super::chrome::{Cut, surface};
use super::super::icons;
use super::super::keymap::Action;
use super::super::model::AgentMode;
use super::view::{access_words, mark_icon, mode_name};
use super::{Menu, choose, new_conversation, set_mode, shown_path, toggle_menu};
use crate::theme::{Colors, motion, radius, space, text as ty};
use kelvin_ax::access::Level;

pub(super) const MENU_W: f32 = 340.0;

pub(super) fn card(c: &Colors, key: &'static str, width: f32) -> El {
    surface(c).key(key).w(width.min(MENU_W)).min_w(0.0).padding(4.0).gap(crate::theme::step::HALF).radius(radius::PANEL).transition(motion::rise(motion::MODERATE, motion::MODERATE_EXIT, -6.0))
}

pub(super) fn item(c: &Colors, key: impl Into<String>, lead: El, title: &str, detail: Option<&str>, selected: bool) -> El {
    let words = col().gap(crate::theme::step::HAIR).grow(1.0).min_w(0.0).child(Cut::Tail.text(title.to_owned()).font(ty::LABEL_STRONG).color(c.ink).max_lines(1)).children(detail.map(|detail| text(detail.to_owned()).font(ty::LABEL).color(c.ink_muted).wrap()));
    row().key(key.into())
        .gap(8.0)
        .items_center()
        .min_h(space::ROW_H)
        .px(space::ROW_PAD)
        .py(4.0)
        .radius(radius::ROW)
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .role("button")
        .label(match detail {
            Some(detail) => format!("{title}. {detail}"),
            None => title.to_owned(),
        })
        .fill(if selected { c.selected_wash } else { c.panel.alpha(0.0) })
        .child(lead)
        .child(words)
        .children(selected.then(|| icon(&glyphs::CHECK_SMALL, 14.0).color(c.ink)))
}

fn rule(c: &Colors) -> El {
    el().h(1.0).mx(space::ROW_PAD).my(crate::theme::step::HALF).fill(c.rule).a11y_hidden()
}

fn note(c: &Colors, words: String) -> El {
    text(words).font(ty::LABEL).color(c.ink_muted).wrap().px(space::ROW_PAD).py(4.0)
}

pub(super) fn provider(s: &State, width: f32) -> El {
    let c = &s.theme.c;
    let bar = &s.agent_bar;
    let running = bar.running.is_some();
    let mut menu = card(c, "agent-provider-menu", width);
    if running {
        menu = menu.child(item(c, "agent-menu-stop", icon(&icons::STOP, 14.0).color(c.ink), "Stop the run", Some("Ends the work of every agent. A change waiting for review is dropped."), false).on_press(|s: &mut State| {
            s.agent_bar.menu = None;
            s.run(Action::StopAgent);
        }));
        menu = menu.child(rule(c));
    }
    if bar.agents.is_empty() {
        menu = menu.child(note(c, "No agent found on this computer.".to_owned()));
    }
    for (index, agent) in bar.agents.iter().enumerate() {
        let twins = bar.agents.iter().filter(|other| other.like == agent.like).count() > 1;
        let detail = if twins {
            Some(shown_path(&agent.program))
        } else {
            let kind = agent.like.shown();
            (!agent.name.eq_ignore_ascii_case(kind)).then(|| kind.to_owned())
        };
        let entry = item(c, format!("agent-pick-{index}"), mark_icon(c, Some(agent.like), 16.0), &agent.name, detail.as_deref(), index == bar.chosen);
        menu = menu.child(if running && index != bar.chosen { super::super::chrome::disabled_with(entry, Some("Stop the run to switch agent")) } else { entry.on_press(move |s: &mut State| choose(s, index)) });
    }
    if !running && super::line::of(s) == super::Line::Ask && bar.agent().is_some_and(|agent| agent.like != super::agents::Like::Droid) {
        menu = menu.child(rule(c));
        let choice = bar.choice();
        let effort = bar.agent().is_some_and(|agent| agent.like != super::agents::Like::OpenCode || !bar.catalog().efforts(agent.like, &choice.model).is_empty());
        for (field, key, title) in [(Menu::Model, "agent-menu-model", "Model"), (Menu::Effort, "agent-menu-effort", "Reasoning effort")].into_iter().take(if effort { 2 } else { 1 }) {
            let value = choice.title(field);
            let entry = super::view::soft(c, key, format!("{title}. {value}")).px(space::ROW_PAD).gap(crate::theme::step::S1H).radius(radius::ROW)
                .child(text(title).font(ty::LABEL_STRONG).color(c.ink))
                .child(rune::spacer())
                .child(Cut::Tail.text(value).font(ty::LABEL).color(c.ink_muted).max_lines(1))
                .child(icon(&icons::CHEVRON_DOWN, 12.0).color(c.ink_muted))
                .on_press(move |s: &mut State| toggle_menu(s, field));
            menu = menu.child(entry);
        }
    }
    if let Some(problem) = bar.problem.as_deref().filter(|_| !bar.agents.is_empty()) {
        menu = menu.child(rule(c)).child(note(c, problem.to_owned()));
    }
    let lead = |glyph: &'static rune::Icon| icon(glyph, 14.0).color(c.ink_muted);
    menu = menu.child(rule(c));
    let docked = super::chat::shown(s);
    if !docked {
        menu = menu.child(item(c, "agent-menu-chat", lead(&super::glyph::CHAT), "Chat sidebar", None, false).on_press(|s: &mut State| super::chat::move_to(s, true)));
        menu = menu.child(item(c, "agent-menu-history", lead(&super::glyph::HISTORY), "History", None, false).on_press(|s: &mut State| toggle_menu(s, Menu::History)));
    }
    if !docked && !running && !bar.conversation.turns.is_empty() {
        menu = menu.child(item(c, "agent-menu-new", lead(&icons::PLUS), "New conversation", None, false).on_press(|s: &mut State| {
            new_conversation(s);
            s.agent_bar.edit.focused = true;
        }));
    }
    menu = menu.child(item(c, "agent-menu-look", lead(&icons::REFRESH), "Rescan for agents", None, false).on_press(|s: &mut State| {
        super::look_again(s);
        s.agent_bar.menu = None;
    }));
    menu.child(item(c, "agent-menu-connect", lead(&icons::PLUGIN), "Connect agents outside Kelvin\u{2026}", None, false).on_press(|s: &mut State| {
        s.agent_bar.menu = None;
        s.run(Action::ConnectAgentOutside);
    }))
}

pub(super) fn mode(s: &State, width: f32) -> El {
    let c = &s.theme.c;
    let level = s.agent_bar.level;
    let menu = card(c, "agent-mode-menu", width);
    let access = col().key("agent-access").gap(crate::theme::step::HALF).px(space::ROW_PAD).py(4.0);
    if level == Level::Read {
        return menu.child(access
            .child(text("Read-only").font(ty::LABEL_STRONG).color(c.warning))
            .child(text(access_words(level)).font(ty::LABEL).color(c.ink_muted).wrap()));
    }
    let access = access
        .child(text("Session access").font(ty::LABEL_STRONG).color(c.ink))
        .child(text(access_words(level)).font(ty::LABEL).color(c.ink_muted).wrap());
    let current = s.doc.agent.mode;
    let pick = |mode: AgentMode| move |s: &mut State| {
        set_mode(s, mode);
        s.agent_bar.menu = None;
        s.agent_bar.edit.focused = true;
    };
    let lead = || el().w(16.0).h(16.0);
    menu.child(item(c, "agent-mode-review", lead(), mode_name(AgentMode::Review), Some("Accept or reject each proposal before it applies."), current == AgentMode::Review).on_press(pick(AgentMode::Review)))
        .child(item(c, "agent-mode-auto", lead(), mode_name(AgentMode::ApplyThenReview), Some("Apply edits immediately. Keep or undo the whole run at the end."), current == AgentMode::ApplyThenReview).on_press(pick(AgentMode::ApplyThenReview)))
        .child(item(c, "agent-mode-trusted", lead(), mode_name(AgentMode::TrustedLive), Some("Apply edits and save inside the project without asking. Undo the run any time."), current == AgentMode::TrustedLive).on_press(pick(AgentMode::TrustedLive)))
        .child(rule(c))
        .child(access)
}

pub(super) fn options(s: &State, field: Menu, width: f32, room: f32) -> El {
    let c = &s.theme.c;
    let bar = &s.agent_bar;
    let Some(agent) = bar.agent() else { return el() };
    let choice = bar.choice();
    let (title, selected, entries) = if field == Menu::Model {
        ("Model", &choice.model, bar.catalog().names(agent.like))
    } else {
        ("Reasoning effort", &choice.effort, bar.catalog().efforts(agent.like, &choice.model))
    };
    let mut menu = super::super::chrome::scrolled(card(c, "agent-options", width).max_h(room))
        .child(note(c, format!("{} · {title}", agent.name)));
    for (id, label) in std::iter::once(("", "Default")).chain(entries.iter().copied()) {
        let value = id.to_owned();
        menu = menu.child(item(c, format!("agent-option-{id}"), el().w(2.0), label, None, selected == id)
            .on_press(move |s: &mut State| super::select_option(s, field, &value)));
    }
    if entries.is_empty() && field == Menu::Model {
        let why = match agent.like {
            super::agents::Like::OpenCode => bar.model_list_problem().unwrap_or("Reading OpenCode's models\u{2026}"),
            _ => "No local model list. Run Codex once and reopen this menu.",
        };
        menu = menu.child(note(c, why.to_owned()));
    }
    if bar.conversation.sessions.contains_key(&agent.name) {
        menu = menu.child(rule(c)).child(note(c, "Changing this starts a fresh session. Earlier messages stay in History.".to_owned()));
    }
    menu
}
