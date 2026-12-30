use rune::{Cursor, El, col, el, icon, row, text};
use rune_kit::glyphs;

use super::super::chrome::{Cut, face, icon_button, panel};
use super::super::keymap::Action;
use super::super::props::Edit;
use super::super::tools::filter;
use super::super::dock;
use super::super::{State, vertex_pane};
use super::{ACTION_BUTTONS, ACTIONS_PER_ROW, HEAD_H, PropValue, Selection, actions_block, editing_banner, entries, group_section, list_scroll, members, selected_group, stand_in_row};
use crate::theme::{Colors, radius, space, text as ty};

const GROUP_H: f32 = 100.0;
const STAND_IN_H: f32 = 3.0 * space::ROW_H + 8.0;
const GROUP_SECTION_H: f32 = 6.0 * space::ROW_H + 16.0;
const VERTEX_PANE_H: f32 = 330.0;
const DETAILS_SHARE: f32 = 0.55;
const FILTER_SHARE: f32 = 0.4;
const PINNED_ACTIONS_SHARE: f32 = 0.4;

#[derive(Clone, Copy)]
struct Split {
    upper: f32,
    details: f32,
    filter: f32,
}

fn actions_height(sel: &Selection) -> f32 {
    match sel.actions.len() {
        0 => 0.0,
        n if n <= ACTION_BUTTONS => 44.0,
        n => n.div_ceil(ACTIONS_PER_ROW) as f32 * space::ROW_H + 8.0,
    }
}

fn wanted(s: &State, sel: &Selection) -> f32 {
    let lines = entries(s, sel).count() + sel.members.len() + usize::from(!sel.members.is_empty()) + usize::from(sel.remaining != 0) + 1;
    let mut height = HEAD_H + lines as f32 * space::ROW_H + actions_height(sel);
    height += if members::group(s).is_some() { GROUP_H } else { 0.0 };
    height += if s.editing_object().is_some() { space::ROW_H } else { 0.0 };
    height += if sel.stand_in.is_some() { STAND_IN_H } else { 0.0 };
    height += if selected_group(s).is_some() { GROUP_SECTION_H } else { 0.0 };
    height += super::super::signals::height(s) + super::super::crosstalk::height(s);
    height += if s.vertex_pane.is_some() { VERTEX_PANE_H } else { 0.0 };
    height
}

fn divide(height: f32, filter: f32, wanted: Option<f32>) -> Split {
    let available = (height - filter).max(0.0);
    let details = wanted.map_or(0.0, |wanted| wanted.min(available * DETAILS_SHARE));
    Split { upper: available - details, details, filter }
}

fn split(s: &State, height: f32) -> Split {
    let selection = s.doc.selection.as_ref().filter(|_| s.tour.is_none() && (dock::tucked(s) || s.ui.inspector_open && !dock::properties::docked(s)));
    let mut split = divide(height, filter::height(s, s.ui.now, height * FILTER_SHARE), selection.map(|sel| wanted(s, sel)));
    if let Some(selection) = selection {
        let actions = actions_height(selection);
        let pinned = if actions <= split.details * PINNED_ACTIONS_SHARE { actions } else { 0.0 };
        let room = split.details - HEAD_H - pinned;
        if room >= space::ROW_H {
            let extra = room % space::ROW_H;
            split.upper += extra;
            split.details -= extra;
        }
    }
    split
}

pub fn navigator_room(s: &State, height: f32) -> f32 {
    split(s, height).upper
}

fn lock_button(s: &State, c: &Colors) -> Option<El> {
    if s.editing_object().is_some() {
        return None;
    }
    let p = s.inspected("Locked").filter(|p| p.edit == Edit::Toggle)?;
    let on = p.value == PropValue::Flag(true);
    let mixed = p.value == PropValue::Mixed;
    let words = if mixed {
        "Some of the selected items are locked. Press to change them."
    } else if on {
        "Locked. Press to unlock."
    } else {
        "Unlocked. Press to lock."
    };
    let ink = if on { c.ink } else { c.ink_muted.alpha(if mixed { 0.8 } else { 0.45 }) };
    Some(
        el().key("inspector-lock")
            .size(space::ROW_H, space::ROW_H)
            .center()
            .radius(radius::TIP)
            .cursor(Cursor::Pointer)
            .hover(c.hover)
            .press(c.pressed)
            .role("switch")
            .label("Locked")
            .checked(on)
            .help(words)
            .on_press_tx(|s: &mut State, tx| s.begin_edit("Locked", tx))
            .child(icon(&glyphs::LOCK, 16.0).color(ink)),
    )
}

fn heading(s: &State, sel: &Selection, c: &Colors) -> El {
    let name = Cut::Middle.text(super::one_line(&super::super::net_name::display_net(&sel.reference))).font(ty::BODY_STRONG).color(c.ink).min_w(0.0).shrink();
    let kind = (!sel.kind.is_empty()).then(|| text(&sel.kind).font(ty::LABEL).color(c.ink_muted));
    let value = (!sel.value.is_empty()).then(|| Cut::Middle.text(&sel.value).font(ty::LABEL).color(c.ink_muted).min_w(0.0));
    let clear = icon_button(c, "inspector-clear".into(), &glyphs::CLOSE, space::ROW_H, false)
        .label("Clear selection")
        .help("Clear selection")
        .help_keys(s.keymap.caps(Action::ClearSelection))
        .on_press(|s: &mut State| s.run(Action::ClearSelection));
    row().key("inspector-head")
        .w_full()
        .h(HEAD_H)
        .pl(space::DIALOG_PAD)
        .pr(4.0)
        .gap(4.0)
        .items_center()
        .child(col().min_w(0.0).grow(1.0).child(row().gap(8.0).items_center().min_w(0.0).child(name).children(kind)).children(value))
        .children(lock_button(s, c))
        .child(clear)
}

pub fn details(s: &State, sel: &Selection, height: f32) -> El {
    let c = &s.theme.c;
    let actions = actions_block(s, sel, c);
    let pinned = actions_height(sel) <= height * PINNED_ACTIONS_SHARE;
    let (pinned, trailing) = if pinned { (actions, None) } else { (None, actions) };
    let mut tail: Vec<El> = Vec::new();
    tail.extend(group_section(s, c));
    tail.extend(vertex_pane::section(s));
    tail.extend(trailing);
    panel(c)
        .key("inspector")
        .w_full()
        .h(height)
        .min_h(0.0)
        .border_sides([0.5, 0.0, 0.0, 0.0], c.rule)
        .instant_changes()
        .child(
            face(col().h_full().min_h(0.0), "inspector-face")
                .child(heading(s, sel, c))
                .children(members::group(s))
                .children(editing_banner(s, c))
                .children(sel.stand_in.as_ref().map(|note| stand_in_row(s, note, c)))
                .child(list_scroll(s, sel, tail))
                .children(pinned),
        )
}

pub fn navigator(s: &State, width: f32, height: f32, upper: El) -> El {
    let split = split(s, height);
    let above = col().key("navigator-upper").w_full().h(split.upper).min_h(0.0).min_w(0.0).clip_rounded(0.0).child(upper);
    let selection = s.doc.selection.as_ref().filter(|_| split.details > 0.0).map(|sel| details(s, sel, split.details));
    let selection_filter = filter::panel_in(s, s.ui.now, Some(split.filter));
    col().key("navigator").w(width).h(height).min_h(0.0).min_w(0.0).child(above).children(selection).children(selection_filter)
}
