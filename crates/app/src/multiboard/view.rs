// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) kicad/multiboard/mb_frame.cpp (MB_FRAME's menus, toolbar and
// status bar): the window around the two multi-board editors in Kelvin's look.

use std::path::PathBuf;

use kelvin_engine::multiboard::assembly::Assembly;
use kelvin_engine::multiboard::schematic::Schematic;
use rune::{Cursor, El, Tx, col, el, row, spacer, text};
use rune_kit::{Button, ButtonVariant, ControlSize, SegmentedControl};

use super::document::Model;
use super::{MultiBoard, Page, TITLE, assembly_view, changes, connect, documents_in, system_view};
use crate::shell::State;
use crate::shell::chrome::{self, Cut, Weight};
use crate::shell::parts;
use crate::theme::{Colors, motion, radius, space, text as ty};

pub(super) const SIDE_W: f32 = 320.0;
pub(super) const DRAWER_H: f32 = 264.0;
pub(super) const STRIP_H: f32 = 40.0;
const EMPTY_W: f32 = 420.0;

pub(super) fn button(s: &State, key: &str, label: &str, enabled: bool, press: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    Button::new(label).variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).disabled(!enabled).on_press_tx(press).build(&s.theme.kit).key(format!("mb-{key}"))
}

pub(super) fn pick_row(c: &Colors, key: String, on: bool, words: &str, detail: &str, press: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    row().key(key)
        .min_h(space::ROW_H)
        .px(space::ROW_PAD)
        .gap(space::ROW_PAD)
        .items_center()
        .radius(radius::ROW)
        .cursor(Cursor::Pointer)
        .hover(c.hover)
        .press(c.pressed)
        .motion(motion::FAST)
        .focusable(true)
        .role("row")
        .checked(on)
        .label(format!("{words}, {detail}"))
        .fill(if on { c.active } else { rune::Color::TRANSPARENT })
        .on_press_tx(press)
        .child(Cut::Middle.text(words).font(if on { ty::LABEL_STRONG } else { ty::LABEL }).color(c.ink).min_w(0.0).grow(1.0))
        .child(Cut::Middle.text(detail).font(ty::MICRO).color(c.ink_muted).min_w(0.0))
}

pub(super) fn fact(c: &Colors, name: &str, value: impl Into<String>) -> El {
    row().min_h(space::FIELD_H)
        .px(space::ROW_PAD)
        .gap(space::ROW_PAD)
        .items_center()
        .child(text(name).font(ty::LABEL).color(c.ink_muted).w(112.0))
        .child(Cut::Middle.text(value).font(ty::FIGURE).color(c.ink).min_w(0.0).grow(1.0))
}

pub(super) fn severity(c: &Colors, name: &str) -> rune::Color {
    match name {
        "error" => c.error,
        "warning" => c.warning,
        _ => c.ink_muted,
    }
}

fn title(open: &MultiBoard) -> String {
    let (name, modified) = match open.page {
        Page::System => open.system.doc.as_ref().map(|doc| (doc.name(), doc.modified())),
        Page::Assembly => open.assembly.doc.as_ref().map(|doc| (doc.name(), doc.modified())),
    }
    .unwrap_or_default();
    match (name.is_empty(), modified) {
        (true, _) => TITLE.to_owned(),
        (false, true) => format!("{name} \u{b7} not saved"),
        (false, false) => name,
    }
}

fn header(s: &State, open: &MultiBoard) -> El {
    let c = &s.theme.c;
    let page = SegmentedControl::new(&["System", "3D assembly"], Some(if open.page == Page::System { 0 } else { 1 }))
        .label("View")
        .fit()
        .on_pick(|s: &mut State, index, _| s.multi_board_show_page(if index == 0 { Page::System } else { Page::Assembly }))
        .build(&s.theme.kit)
        .key("mb-page");
    let (undo, redo, modified) = match open.page {
        Page::System => open.system.doc.as_ref().map(|doc| (doc.can_undo(), doc.can_redo(), doc.modified())),
        Page::Assembly => open.assembly.doc.as_ref().map(|doc| (doc.can_undo(), doc.can_redo(), doc.modified())),
    }
    .unwrap_or_default();
    let actions = row()
        .gap(space::BUTTON_GAP)
        .items_center()
        .child(button(s, "undo", "Undo", undo, |s, _| s.multi_board_step(true)))
        .child(button(s, "redo", "Redo", redo, |s, _| s.multi_board_step(false)))
        .child(button(s, "open", "Open\u{2026}", true, |s, tx| s.multi_board_choose(tx)))
        .child(button(s, "save", "Save", modified, |s, _| {
            s.multi_board_save();
        }))
        .child(button(s, "close", "Close", true, |s, _| s.close_multi_board()));
    let name = row().gap(space::EDGE).items_center().min_w(0.0).child(page).child(Cut::Middle.text(title(open)).font(ty::BODY_STRONG).color(c.ink).min_w(0.0));
    parts::header_bar(c, name, actions)
}

fn status(open: &MultiBoard, c: &Colors) -> El {
    let busy = match open.page {
        Page::System => open.system.work.as_ref().map(|(label, _)| *label).or_else(|| open.system.is_checking().then_some("Checking the connections\u{2026}")),
        Page::Assembly => open.assembly.busy(),
    };
    let summary = match open.page {
        Page::System => system_view::summary(&open.system),
        Page::Assembly => assembly_view::summary(&open.assembly),
    };
    let (note, error) = open.note.clone().unwrap_or_default();
    row().h(space::CONTROL)
        .px(space::DIALOG_PAD)
        .gap(space::EDGE)
        .items_center()
        .border_sides([0.5, 0.0, 0.0, 0.0], c.rule)
        .child(text(summary).font(ty::LABEL).color(c.ink_muted))
        .children(busy.map(|busy| text(busy).key("mb-busy").role("status").font(ty::LABEL).color(c.ink)))
        .child(spacer())
        .child(Cut::Tail.text(note).key("mb-note").role(if error { "alert" } else { "status" }).font(ty::LABEL).color(if error { c.error } else { c.ink }).min_w(0.0))
}

fn empty(s: &State, open: &MultiBoard) -> El {
    let c = &s.theme.c;
    let (words, about, label, extension) = match open.page {
        Page::System => ("No system schematic is open", "A system schematic lists the boards of a product and which connector plugs into which. It checks the pins of both sides against each other.", "New system\u{2026}", Schematic::EXTENSION),
        Page::Assembly => ("No assembly is open", "An assembly places the boards in space by their connectors, finds collisions and exports one STEP file.", "New assembly\u{2026}", Assembly::EXTENSION),
    };
    let page = open.page;
    let found: Vec<PathBuf> = s.multi_board_folder().map(|folder| documents_in(&folder, extension)).unwrap_or_default();
    let rows = found.into_iter().map(|path| {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        pick_row(c, format!("mb-found-{name}"), false, &name, "", move |s, _| s.multi_board_open_file(&path))
    });
    let from_system = page == Page::Assembly && open.system.model().is_some_and(|model| !model.modules.is_empty());
    let primary = chrome::button(&s.theme.kit, "mb-new", if from_system { "Place the boards of this system\u{2026}" } else { label }, Weight::Primary);
    col().grow(1.0)
        .min_h(0.0)
        .center()
        .child(
            col().w(EMPTY_W)
                .gap(space::EDGE)
                .child(text(words).font(ty::BODY_STRONG).color(c.ink))
                .child(text(about).font(ty::LABEL).color(c.ink_muted).wrap())
                .children(rows)
                .child(row().gap(space::BUTTON_GAP).child(primary.on_press_tx(move |s: &mut State, tx| if from_system { s.assembly_create_from_system(tx) } else { s.multi_board_create(page, tx) })).child(button(s, "open-empty", "Open\u{2026}", true, |s, tx| s.multi_board_choose(tx)))),
        )
}

pub fn view(s: &State, open: &MultiBoard, window: [f32; 2]) -> El {
    let c = &s.theme.c;
    let body = [window[0], (window[1] - space::HEADER_H - space::CONTROL).max(0.0)];
    let content = match open.page {
        Page::System if open.system.doc.is_some() => system_view::view(s, &open.system, body),
        Page::Assembly if open.assembly.doc.is_some() => assembly_view::view(s, &open.assembly, body),
        _ => empty(s, open),
    };
    let page = col()
        .key("multi-board")
        .w_full()
        .h_full()
        .fill(c.panel)
        .role("region")
        .label(TITLE)
        .focusable(true)
        .autofocus()
        .child(header(s, open))
        .child(el().w_full().h(body[1]).min_h(0.0).child(content))
        .child(status(open, c));
    el().key("multi-board-window")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .modal_tx(false, |_: &mut State, _| {})
        .child(page)
        .children(open.connect.as_ref().map(|form| connect::view(s, form, window)))
        .children(open.system.preview.as_ref().map(|preview| changes::view(s, preview, window)))
}
