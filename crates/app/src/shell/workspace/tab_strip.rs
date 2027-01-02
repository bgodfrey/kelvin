use std::ops::Range;

use rune::{Cursor, El, Tx, el, icon, row, text};
use rune_kit::glyphs;

use super::{TabInfo, close_tab, show, tabs};
use crate::shell::chrome::{Cut, icon_button};
use crate::shell::frame::{BAR_H, Frame};
use crate::shell::keymap::Action;
use crate::shell::{State, icons, project_menu};
use crate::theme::{motion, radius, size, space, step, text as ty};

const ROW: f32 = 36.0;
const WIDEST: f32 = 200.0;
const NARROWEST: f32 = 104.0;
const MORE_W: f32 = 72.0;
const CLOSE: f32 = 20.0;
const MORE: &str = "tabs-more";

pub(crate) fn height(s: &State) -> f32 {
    if s.workspace.count() > 1 && s.tour.is_none() { ROW } else { 0.0 }
}

fn in_view(count: usize, active: usize, room: f32) -> Range<usize> {
    if count as f32 * NARROWEST <= room {
        return 0..count;
    }
    let fits = (((room - MORE_W) / NARROWEST) as usize).clamp(1, count);
    let start = (active + 1).saturating_sub(fits);
    start..start + fits
}

fn pick(s: &mut State, index: usize) {
    if index != s.workspace.active() {
        show(s, index);
    } else if s.engine.is_some() {
        s.manager.shown = false;
    }
}

fn tab(s: &State, info: &TabInfo, width: f32) -> El {
    let c = &s.theme.c;
    let index = info.index;
    let dot = if info.changed_on_disk { Some(c.warning) } else if info.agent.is_some() { Some(c.accent) } else { info.unsaved.then_some(c.ink_muted) };
    let label = match (&info.agent, info.unsaved) {
        _ if info.changed_on_disk => format!("{}, changed on disk", info.title),
        (Some(_), _) => format!("{}, an agent waits for your review", info.title),
        (None, true) => format!("{}, edited", info.title),
        (None, false) => info.title.clone(),
    };
    let close = el()
        .key(format!("tab-close-{index}"))
        .size(CLOSE, CLOSE)
        .center()
        .radius(radius::KEYCAP)
        .role("button")
        .label(format!("Close {}", info.title))
        .help(format!("Close {}", info.title))
        .cursor(Cursor::Pointer)
        .hover(c.hover)
        .press(c.pressed)
        .on_press_tx(move |s: &mut State, tx: &mut Tx| {
            tx.instant();
            close_tab(s, index);
        })
        .child(icon(&glyphs::CLOSE, step::S2H).color(c.ink_muted));
    let font = if info.active { ty::BODY_STRONG } else { ty::BODY };
    row()
        .key(format!("tab-{index}"))
        .w(width)
        .h(space::ROW_H)
        .pl(step::S2H)
        .pr(step::S1)
        .gap(step::S1H)
        .items_center()
        .radius(radius::ROW)
        .role("tab")
        .label(label)
        .checked(info.active)
        .focusable(true)
        .cursor(Cursor::Pointer)
        .hover(c.hover)
        .press(c.pressed)
        .motion(motion::FAST)
        .fill(if info.active { c.active } else { rune::Color::TRANSPARENT })
        .on_press_tx(move |s: &mut State, tx: &mut Tx| {
            tx.instant();
            pick(s, index);
        })
        .on_middle_press(move |s: &mut State, tx: &mut Tx| {
            tx.instant();
            close_tab(s, index);
        })
        .child(row().grow(1.0).min_w(0.0).child(Cut::Middle.text(&info.title).font(font).color(if info.active { c.ink } else { c.ink_muted }).min_w(0.0).shrink()))
        .children(dot.map(|fill| el().size(size::DOT, size::DOT).radius(radius::FULL).fill(fill).a11y_hidden()))
        .child(close)
}

pub(in crate::shell) fn view(s: &State, frame: &Frame) -> Option<El> {
    if height(s) == 0.0 {
        return None;
    }
    let c = &s.theme.c;
    let (left, right) = if s.manager.shown { (0.0, 0.0) } else { (frame.sidebar, frame.inspector) };
    let list = tabs(s);
    let room = frame.window[0] - left - right - 2.0 * space::ROW_PAD - space::ICON_BUTTON - space::STRIP_GAP;
    let shown = in_view(list.len(), s.workspace.active(), room);
    let hidden = list.len() - shown.len();
    let for_tabs = if hidden > 0 { room - MORE_W } else { room };
    let width = (for_tabs / shown.len() as f32 - space::STRIP_GAP).min(WIDEST);
    let more = (hidden > 0).then(|| {
        let open = s.palette.menu.as_ref().is_some_and(|menu| menu.anchor == Some(MORE));
        row()
            .key(MORE)
            .h(space::ROW_H)
            .px(space::ROW_PAD)
            .items_center()
            .radius(radius::ROW)
            .role("button")
            .label(format!("{hidden} more open projects"))
            .help("Show all open projects")
            .cursor(Cursor::Pointer)
            .fill(if open { c.selected_wash } else { rune::Color::TRANSPARENT })
            .hover(c.hover)
            .press(c.pressed)
            .on_press_tx(|s: &mut State, tx: &mut Tx| {
                tx.instant();
                project_menu::toggle_at(s, MORE);
            })
            .child(text(format!("{hidden} more")).font(ty::LABEL).color(c.ink))
    });
    let add = icon_button(c, "tab-new".to_owned(), &icons::PLUS, space::ICON_BUTTON, false)
        .label(s.action_name(Action::NewTab))
        .help(s.action_name(Action::NewTab))
        .help_keys(s.keymap.caps(Action::NewTab))
        .on_press_tx(|s: &mut State, tx: &mut Tx| {
            tx.instant();
            s.run(Action::NewTab);
        });
    Some(
        row()
            .key("project-tabs")
            .role("tablist")
            .label("Open projects")
            .pin(Some(left), Some(BAR_H), Some(right), None)
            .h(ROW)
            .px(space::ROW_PAD)
            .gap(space::STRIP_GAP)
            .items_center()
            .fill(c.panel)
            .border_sides([0.0, 0.0, 0.5, 0.0], c.rule)
            .children(list[shown].iter().map(|info| tab(s, info, width)))
            .children(more)
            .child(add),
    )
}
