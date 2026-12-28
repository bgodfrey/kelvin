use rune::{Align, Color, Cursor, El, Side, col, el, row, text};

use super::super::{State, faces};
use crate::shell::chrome::{Cut, pressable, scrolled, surface};
use crate::theme::{motion, radius, space, step, stroke, text as ty};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Open {
    Face,
    Mate,
    Project,
    Starts,
}

pub(super) fn quiet(s: &State, key: impl Into<String>, label: impl Into<String>) -> El {
    let c = &s.theme.c;
    pressable(row().key(key.into()), c)
        .h(space::ROW_H).px(step::S2).gap(step::S1H).items_center().min_w(0.0).radius(radius::BUTTON)
        .fill(Color::TRANSPARENT).cursor(Cursor::Pointer).focusable(true)
        .focus_ring(stroke::RING, 1.0, c.focus_ring).role("button").label(label.into())
}

pub(super) fn heading(s: &State, words: &str) -> El {
    text(words).font(ty::BODY_MEDIUM).color(s.theme.c.ink)
}

pub(super) fn words(s: &State, value: impl Into<String>) -> El {
    text(value.into()).font(ty::LABEL).color(s.theme.c.ink_muted).wrap()
}

pub(super) fn toggle(s: &mut State, open: Open) {
    s.bots.picking = None;
    s.bots.page.open = if s.bots.page.open == Some(open) { None } else { Some(open) };
}

pub(super) fn menu(s: &State, key: &'static str, anchor: &str, width: f32, rows: impl IntoIterator<Item = El>) -> El {
    surface(&s.theme.c).key(key).w(width).padding(step::S1).gap(step::HALF)
        .transition(motion::fade(motion::FAST, motion::FAST_EXIT))
        .anchored_fit(anchor, Side::Bottom, Align::Start, step::S1)
        .modal(true, |s: &mut State| s.bots.page.open = None)
        .child(scrolled(col().key("page-menu-list").min_h(0.0).shrink().focus_group()).children(rows))
}

pub(super) fn item(s: &State, key: String, lead: Option<El>, title: &str, selected: bool) -> El {
    let c = &s.theme.c;
    quiet(s, key, title).h(space::CONTROL).radius(radius::ROW).w_full().gap(step::S2)
        .checked(selected)
        .fill(if selected { c.selected_wash } else { Color::TRANSPARENT })
        .children(lead)
        .child(Cut::Tail.text(title).font(ty::BODY).color(c.ink).max_lines(1).grow(1.0).min_w(0.0))
        .children(selected.then(|| rune::icon(&rune_kit::glyphs::CHECK_SMALL, 14.0).color(c.ink).a11y_hidden()))
}

pub(super) fn sheet(s: &State, width: f32) -> El {
    let c = &s.theme.c;
    let ids: Vec<&String> = s.bots.order.iter().collect();
    let rows = |size: f32| {
        col().gap(step::S4)
            .child(row().flex_wrap().gap(step::S4).items_center()
                .children(ids.iter().map(|id| faces::face(s, id, size))))
            .child(row().flex_wrap().gap(step::S4).items_center()
                .children((0..faces::OUTLINES.max(faces::MARKS)).map(|n| faces::made(kelvin_ax::bots::Face { outline: (n % faces::OUTLINES) as u8, mark: n as u8, color: (n % faces::COLORS) as u8 }, size))))
            .child(row().flex_wrap().gap(step::S5).items_center().px(step::S1)
                .children(ids.iter().take(6).map(|id| faces::alive(s, id, size))))
    };
    col().key("bot-faces").w(width).padding(step::S6).gap(BETWEEN_SIZES)
        .children([16.0, 28.0, 56.0].map(|size| {
            col().gap(step::S2).child(text(format!("{size} px")).font(ty::LABEL).color(c.ink)).child(rows(size))
        }))
        .child(el().h(1.0).a11y_hidden())
}

const BETWEEN_SIZES: f32 = 2.0 * step::S4;
