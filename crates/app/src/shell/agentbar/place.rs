use rune::{El, Key, col, row};

use super::super::State;
use super::super::agent::{agent_run_card, presence_dot};
use super::super::frame::{self, Frame};
use super::view::{WIDTH, line_view, mark_icon, soft};
use super::{Line, Menu, answer, line, menus, review};
use crate::theme::space;

pub fn occupies_palette(s: &State) -> bool {
    !super::chat::shown(s) && line::of(s) != Line::Off
}

pub fn palette_button(s: &State) -> Option<El> {
    if !crate::ai_switch::visible(s, super::super::keymap::Action::AgentBar) {
        return None;
    }
    let c = &s.theme.c;
    let bar = &s.agent_bar;
    let busy = bar.busy();
    let label = if busy { "Ask an agent. An agent is working" } else { "Ask an agent" };
    Some(
        soft(c, "agent-ask", label)
            .w(space::ICON_BUTTON)
            .justify_center()
            .help(label)
            .help_keys(s.keymap.caps(super::super::keymap::Action::AgentBar))
            .child(mark_icon(c, bar.agent().map(|agent| agent.like), 18.0))
            .children(busy.then(|| presence_dot(c, true)))
            .children(super::super::tour::Cue::Ask.mark(s))
            .on_press(|s: &mut State| super::toggle(s)),
    )
}

pub fn covered_below(s: &State) -> f32 {
    if line::of(s) == Line::Review { space::CONTROL + space::EDGE } else { 0.0 }
}

pub fn covered_above(_s: &State) -> f32 {
    0.0
}

pub(super) fn fits(menu: Menu, line: Line) -> bool {
    match menu {
        Menu::Model | Menu::Effort => line == Line::Ask,
        Menu::Provider => !matches!(line, Line::Off | Line::Review),
        Menu::Mode | Menu::History => matches!(line, Line::Ask | Line::Working) && (menu == Menu::History || line == Line::Ask),
        Menu::Edits => line == Line::Review,
    }
}

pub(super) fn popover(s: &State, line: Line, width: f32, room: f32) -> Option<El> {
    let menu = s.agent_bar.menu.filter(|menu| fits(*menu, line))?;
    let at_start = |menu: El| row().w_full().child(menu);
    Some(match menu {
        Menu::Model | Menu::Effort => at_start(menus::options(s, menu, width, room)),
        Menu::Provider => at_start(super::super::chrome::scrolled(menus::provider(s, width).max_h(room))),
        Menu::Mode => row().w_full().justify_end().child(menus::mode(s, width)),
        Menu::History => at_start(answer::history(s, width, room)),
        Menu::Edits => at_start(review::details(s, width, room, false)?),
    })
}

fn stack(s: &State, frame: &Frame) -> Option<El> {
    if super::chat::shown(s) { return None; }
    let line = line::of(s);
    let [_, _, free_w, free_h] = frame.focus_rect(s);
    let width = if super::super::view_strip::corners_shown(s, frame) && free_w >= 480.0 {
        super::super::view_strip::palette_room(s, frame).min(WIDTH)
    } else {
        (free_w - 2.0 * space::EDGE).clamp(0.0, WIDTH)
    };
    let pill = line_view(s, line, width)?;
    let extra = if line == Line::Review && width < super::view::COMPACT_BELOW { super::view::SEG_H + space::BUTTON_GAP } else { 0.0 };
    let room = (free_h - frame::ABOVE_PALETTE - 2.0 * space::EDGE - space::BUTTON_GAP - extra).max(0.0);
    let problem = matches!(line, Line::Ask | Line::Working | Line::NoAgent).then(|| answer::problem(s, width)).flatten();
    let column = col()
        .key("agent-stack")
        .w(width)
        .gap(space::BUTTON_GAP)
        .children(problem)
        .children(if review::review_in_dock(s) { None } else { popover(s, line, width, room) })
        .child(pill)
        .on_key(|s: &mut State, ev: &rune::KeyEvent, tx: &mut rune::Tx| {
            if ev.key != Key::Escape || (line::of(s) == Line::Review && s.agent_bar.menu.is_none()) {
                return false;
            }
            tx.instant();
            super::view::escape(s, tx)
        })
        .tab_index(2);
    Some(frame.pin_in_focus(s, row().key("agent-bar-row").justify_center().child(column), None, Some(0.0), Some(frame::PALETTE_BOTTOM), Some(0.0)))
}

pub fn layer(s: &State, frame: &Frame, notices: Option<[f32; 2]>) -> Vec<El> {
    stack(s, frame).into_iter().chain(agent_run_card(s, frame, notices)).collect()
}
