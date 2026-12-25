use rune::{Cursor, El, el, icon, row, text};

use super::{focus, showing_both, split, toggle_link};
use crate::shell::chrome::{self, Cut, Weight};
use crate::shell::frame::{BAR_H, CANVAS_TOP, PALETTE_BOTTOM};
use crate::shell::keymap::Action;
use crate::shell::{State, View, icons};
use crate::theme::{motion, radius, size, space, stroke, text as ty};

const HEAD_H: f32 = space::ROW_H;
const TOP: f32 = CANVAS_TOP - BAR_H;
const ACTION_ROOM: f32 = 150.0;

pub(super) fn pane_name(view: View) -> &'static str {
    match view {
        View::Board => "Board",
        View::Schematic => "Schematic",
        View::Board3d => "3D",
        other => other.name(),
    }
}

pub fn pane_top(s: &State) -> f32 {
    if showing_both(s) { TOP + HEAD_H + space::BUTTON_GAP } else { TOP }
}

pub(super) fn head(s: &State, view: View) -> El {
    let c = &s.theme.c;
    let focused = s.ui.view == view;
    let name = pane_name(view);
    let ink = if focused { c.ink } else { c.ink_muted };
    let label = if focused { format!("{name} view, focused. Opens the split view menu.") } else { format!("Focus the {name} view") };
    let head = row().key(format!("pane-head-{}", view.name()));
    let head = if view == View::Board3d { head.fill(c.panel) } else { head };
    head
        .pin(Some(space::EDGE), Some(TOP), None, None)
        .h(HEAD_H)
        .px(space::ROW_PAD)
        .gap(space::STRIP_GAP)
        .items_center()
        .radius(radius::ROW)
        .role("button")
        .label(label)
        .focus_selected(focused)
        .focusable(true)
        .cursor(Cursor::Pointer)
        .hover(c.hover)
        .press(c.pressed)
        .motion(motion::FAST)
        .help(if focused { "Split view menu" } else { "Make this the active view" })
        .on_press(move |s: &mut State| pressed(s, view))
        .child(chrome::weighted(name, ty::LABEL, ty::LABEL_STRONG, focused, ink))
        .children(focused.then(|| icon(&icons::CHEVRON_DOWN, 12.0).color(c.ink_muted).a11y_hidden()))
}

fn pressed(s: &mut State, view: View) {
    if s.ui.view == view {
        crate::shell::titlebar::toggle_split_menu(s);
    } else {
        focus(s, view);
    }
}

pub(super) fn link_toggle(s: &State) -> El {
    let c = &s.theme.c;
    let linked = split(s).linked;
    let mark = el().size(size::STATUS_DOT, size::STATUS_DOT).radius(radius::FULL).a11y_hidden();
    let mark = if linked { mark.fill(c.ink_muted) } else { mark.border(stroke::HAIRLINE, c.ink_muted) };
    row().key("split-link")
        .pin(None, Some(TOP), Some(space::EDGE), None)
        .h(HEAD_H)
        .px(space::ROW_PAD)
        .gap(space::ROW_PAD)
        .items_center()
        .radius(radius::ROW)
        .role("switch")
        .checked(linked)
        .label("Link the two views")
        .focusable(true)
        .cursor(Cursor::Pointer)
        .hover(c.hover)
        .press(c.pressed)
        .motion(motion::FAST)
        .help(if linked { "Selecting in one view moves the other. Press to keep each view where it is." } else { "Each view keeps its own position. Press to link them." })
        .on_press(toggle_link)
        .child(mark)
        .child(text(if linked { "Linked" } else { "Unlinked" }).font(ty::LABEL).color(c.ink_muted))
}

pub(super) fn notice(s: &State, view: View) -> Option<El> {
    if !showing_both(s) || s.ui.view == view {
        return None;
    }
    let (missing, id) = split(s).missing.filter(|(missing, id)| *missing == view && s.selected.contains(id))?;
    let component = s.doc.components.iter().find(|component| component.footprint_id == Some(id) || component.symbols.iter().any(|symbol| symbol.id == id))?;
    let (words, label, action) = match missing {
        View::Board if component.footprint.is_empty() => (format!("{} has no footprint assigned", component.reference), "Assign footprints\u{2026}", Action::AssignFootprints),
        View::Board => (format!("{} is not on the board", component.reference), "Update board\u{2026}", Action::UpdatePcbFromSchematic),
        View::Schematic => (format!("{} has no symbol in the schematic", component.reference), "Update from schematic\u{2026}", Action::UpdatePcbFromSchematic),
        _ => return None,
    };
    let c = &s.theme.c;
    let room = rune::memo::layout_size(&format!("pane-{}", view.name())).map_or(size::POPOVER_W, |[width, _]| (width - space::EDGE * 2.0).min(size::POPOVER_W));
    let pill = chrome::pill(c)
        .key(format!("split-missing-{}", view.name()))
        .px(space::EDGE)
        .gap(space::ROW_PAD)
        .items_center()
        .role("status")
        .label(&words)
        .child(el().size(size::STATUS_DOT, size::STATUS_DOT).radius(radius::FULL).fill(c.warning).a11y_hidden())
        .child(Cut::Tail.text(words).font(ty::LABEL).color(c.ink).max_w((room - ACTION_ROOM).max(size::DOT * 12.0)))
        .child(chrome::button(&s.theme.kit, "split-missing-action", label, Weight::Secondary).on_press(move |s: &mut State| s.run(action)));
    Some(row().key("split-missing-row").pin(Some(space::EDGE), None, Some(space::EDGE), Some(PALETTE_BOTTOM)).justify_center().child(pill))
}
