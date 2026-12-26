// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) kicad/multiboard/mb_sch_frame.cpp: the panels beside the system
// schematic, with the boards, the connections and the findings of the cross-board check.

use kelvin_engine::multiboard::erc::Violation;
use kelvin_engine::multiboard::schematic::{ConnectionType, Module};
use rune::{El, col, row, text};
use rune_kit::SegmentedControl;

use super::form;
use super::system::{Drawer, Picked, System};
use super::view::{DRAWER_H, SIDE_W, STRIP_H, button, fact, pick_row, severity};
use super::{diagram, open_window, pins};
use crate::shell::State;
use crate::shell::chrome::{Cut, group_label, scrolled};
use crate::theme::{Colors, radius, space, text as ty};

const KINDS: [ConnectionType; 4] = [ConnectionType::Direct, ConnectionType::Wire, ConnectionType::Cable, ConnectionType::Harness];

fn counted(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

pub(super) fn summary(system: &System) -> String {
    let Some(model) = system.model() else { return String::new() };
    let parts = [
        counted(model.modules.len(), "board", "boards"),
        counted(model.connections.len(), "connection", "connections"),
        counted(system.count("error"), "error", "errors"),
        counted(system.count("warning"), "warning", "warnings"),
    ];
    parts.join(" \u{b7} ")
}

fn module_details(s: &State, system: &System, module: &Module, c: &Colors) -> El {
    let board = module.board_mm.map(form::shown);
    let id = module.id.clone();
    let open_here = system.model().is_some_and(|model| s.is_open_board(module, model));
    let connectors = module.entries.iter().map(|entry| {
        let nets = entry.pins.iter().map(|pin| {
            let net = if pin.net_name.is_empty() { "not connected" } else { &pin.net_name };
            row().h(space::FIELD_H).px(space::DIALOG_PAD).gap(space::ROW_PAD).items_center()
                .child(text(pin.number.clone()).font(ty::FIGURE).color(c.ink_muted).w(40.0))
                .child(Cut::Middle.text(net).font(ty::FIGURE).color(if pin.net_name.is_empty() { c.ink_muted } else { c.ink }).min_w(0.0).grow(1.0))
        });
        let side = if entry.is_bottom() { "bottom" } else { "top" };
        col().child(row().h(space::ROW_H).px(space::ROW_PAD).gap(space::ROW_PAD).items_center()
            .child(text(entry.reference.clone()).font(ty::LABEL_STRONG).color(c.ink))
            .child(text(format!("{} \u{b7} {side}", counted(entry.pins.len(), "pin", "pins"))).font(ty::MICRO).color(c.ink_muted)))
            .children(nets)
    });
    col().child(group_label(c, "Board"))
        .child(fact(c, "Name", module.id.clone()))
        .child(fact(c, "File", module.pcb_path.clone()))
        .child(fact(c, "Size", format!("{} \u{d7} {} \u{d7} {} mm", board[0], board[1], board[2])))
        .children(system.is_stale(&module.id).then(|| {
            row().px(space::ROW_PAD).py(space::STRIP_PAD).child(text("The board file changed since its pins were read. Import its changes.").font(ty::LABEL).color(c.warning).wrap().min_w(0.0))
        }))
        .child(row().px(space::ROW_PAD).py(space::STRIP_PAD).gap(space::BUTTON_GAP)
            .child(button(s, "open-board", "Open board", !open_here, move |s, _| s.system_open_board(&id)))
            .child(button(s, "remove-board", "Remove", true, |s, _| s.system_delete_selected())))
        .child(group_label(c, "Connectors"))
        .children(connectors)
}

fn commit_connection(s: &mut State) {
    let form = &open_window(s).form;
    let (label, gauge, length) = (form.text(0).trim().to_owned(), form.text(2).trim().to_owned(), form.number(1, "Length"));
    let length = match length {
        Ok(length) if length >= 0.0 => length,
        Ok(_) => return open_window(s).form.problem = Some("Length: enter zero or more.".to_owned()),
        Err(problem) => return open_window(s).form.problem = Some(problem),
    };
    let Some(id) = s.system().picked_connection().map(|connection| connection.id.clone()) else { return };
    s.system_edit(|schematic| {
        if let Some(connection) = schematic.connection_mut(&id) {
            (connection.label, connection.wire_gauge, connection.cable_length_mm) = (label, gauge, length);
        }
    });
}

fn connection_details(s: &State, system: &System, c: &Colors) -> Option<El> {
    let connection = system.picked_connection()?;
    let id = connection.id.clone();
    let names: Vec<&str> = KINDS.iter().map(|kind| diagram::kind_name(*kind)).collect();
    let kind = SegmentedControl::new(&names, KINDS.iter().position(|kind| *kind == connection.kind))
        .label("Type")
        .width(Some(SIDE_W - 2.0 * space::ROW_PAD))
        .on_pick(move |s: &mut State, index, _| {
            s.system_edit(|schematic| schematic.connection_mut(&id).map(|connection| connection.kind = KINDS[index]));
        })
        .build(&s.theme.kit)
        .key("mb-kind");
    let wired = connection.kind != ConnectionType::Direct;
    let changed = open_window_form(s);
    Some(
        col().child(group_label(c, "Connection"))
            .child(fact(c, "From", format!("{} {}", connection.from_module, connection.from_entry)))
            .child(fact(c, "To", format!("{} {}", connection.to_module, connection.to_entry)))
            .child(row().px(space::ROW_PAD).py(space::STRIP_PAD).child(kind))
            .child(form::labelled(s, 0, "Name", "", commit_connection))
            .children(wired.then(|| form::labelled(s, 1, "Length", "mm", commit_connection)))
            .children(wired.then(|| form::labelled(s, 2, "Wire gauge", "", commit_connection)))
            .children(changed.then(|| form::apply(s, 0..3, commit_connection)))
            .child(row().px(space::ROW_PAD).py(space::STRIP_PAD).child(button(s, "remove-connection", "Remove", true, |s, _| s.system_delete_selected()))),
    )
}

fn open_window_form(s: &State) -> bool {
    s.multiboard.as_ref().is_some_and(|open| open.form.edited(0..3) || open.form.problem.is_some())
}

fn side(s: &State, system: &System, h: f32) -> El {
    let c = &s.theme.c;
    let Some(model) = system.model() else { return col() };
    let boards = model.modules.iter().map(|module| {
        let (id, picked) = (module.id.clone(), Picked::Module(module.id.clone()));
        let words = if system.is_stale(&id) { "changed on disk".to_owned() } else { counted(module.entries.len(), "connector", "connectors") };
        pick_row(c, format!("mb-pick-board-{id}"), system.picked.as_ref() == Some(&picked), &module.id, &words, move |s, _| s.system_pick(Some(picked.clone())))
    });
    let connections = model.connections.iter().map(|connection| {
        let picked = Picked::Connection(connection.id.clone());
        let name = if connection.label.is_empty() { &connection.id } else { &connection.label };
        let ends = format!("{} \u{2192} {}", connection.from_entry, connection.to_entry);
        pick_row(c, format!("mb-pick-connection-{}", connection.id), system.picked.as_ref() == Some(&picked), name, &ends, move |s, _| s.system_pick(Some(picked.clone())))
    });
    let details = match &system.picked {
        Some(Picked::Module(id)) => model.module(id).map(|module| module_details(s, system, module, c)),
        Some(Picked::Connection(_)) => connection_details(s, system, c),
        None => None,
    };
    let idle = system.work.is_none();
    let none = |words: &str| text(words.to_owned()).font(ty::LABEL).color(c.ink_muted).px(space::ROW_PAD).wrap();
    let rows = scrolled(col().key("mb-side").h(h - STRIP_H).min_h(0.0))
        .child(group_label(c, "Boards"))
        .children(model.modules.is_empty().then(|| none("Add the boards of the system first.")))
        .children(boards)
        .child(group_label(c, "Connections"))
        .children(model.connections.is_empty().then(|| none("Connect two boards by their connectors.")))
        .children(connections)
        .children(details);
    col().w(SIDE_W)
        .h(h)
        .border_sides([0.0, 0.0, 0.0, 0.5], c.rule)
        .child(row().h(STRIP_H).px(space::ROW_PAD).gap(space::BUTTON_GAP).items_center()
            .child(button(s, "add-board", "Add board\u{2026}", idle, |s, tx| s.system_choose_board(tx)))
            .child(button(s, "add-connection", "Connect\u{2026}", model.modules.len() > 1, |s, _| s.system_ask_connection())))
        .child(rows)
}

fn finding(system: &System, at: usize, violation: &Violation, c: &Colors) -> El {
    let picked = if violation.connection.is_empty() { Picked::Module(violation.from[0].clone()) } else { Picked::Connection(violation.connection.clone()) };
    let row_at = system.model().and_then(|model| {
        let connection = model.connections.iter().find(|connection| connection.id == violation.connection)?;
        let known = |map: &kelvin_engine::multiboard::schematic::PinMapping| map.from_pin == violation.from[2] && map.to_pin == violation.to[2];
        Some((connection.id.clone(), connection.pin_mappings.iter().position(known)?))
    });
    row().key(format!("mb-finding-{at}"))
        .min_h(space::ROW_H)
        .px(space::ROW_PAD)
        .gap(space::ROW_PAD)
        .items_center()
        .radius(radius::ROW)
        .cursor(rune::Cursor::Pointer)
        .hover(c.hover)
        .press(c.pressed)
        .role("row")
        .focusable(true)
        .label(violation.message.clone())
        .on_press(move |s: &mut State| {
            s.system_pick(Some(picked.clone()));
            let system = s.system();
            system.rows = row_at.clone().into_iter().collect();
            if !system.rows.is_empty() {
                system.drawer = Drawer::Pins;
                system.only_problems = false;
            }
        })
        .child(text(violation.severity).font(ty::LABEL_STRONG).color(severity(c, violation.severity)).w(64.0))
        .child(text(pins::rule_name(violation)).font(ty::LABEL).color(c.ink).w(152.0))
        .child(Cut::Tail.text(violation.message.clone()).font(ty::LABEL).color(c.ink_muted).min_w(0.0).grow(1.0))
}

fn checks(system: &System, h: f32, c: &Colors) -> El {
    if system.violations.is_empty() {
        let words = if system.is_checking() { "Checking\u{2026}" } else { "No findings: every mapped pin agrees on both sides." };
        return col().h(h).center().child(text(words).font(ty::LABEL).color(c.ink_muted));
    }
    scrolled(col().key("mb-findings").h(h).min_h(0.0).px(space::STRIP_PAD)).children(system.violations.iter().enumerate().map(|(at, violation)| finding(system, at, violation, c)))
}

fn drawer(s: &State, system: &System, w: f32, h: f32) -> El {
    let c = &s.theme.c;
    let checks_label = format!("Checks {}", system.violations.len());
    let tabs = SegmentedControl::new(&["Pins", checks_label.as_str()], Some(if system.drawer == Drawer::Pins { 0 } else { 1 }))
        .label("Panel")
        .fit()
        .on_pick(|s: &mut State, index, _| s.system().drawer = if index == 0 { Drawer::Pins } else { Drawer::Checks })
        .build(&s.theme.kit)
        .key("mb-drawer");
    let strip = row().h(STRIP_H).px(space::EDGE).gap(space::BUTTON_GAP).items_center().child(tabs)
        .children((system.drawer == Drawer::Pins).then(|| pins::tools(s, system)));
    let room = (h - STRIP_H).max(0.0);
    let content = match system.drawer {
        Drawer::Pins => pins::view(s, system, w, room),
        Drawer::Checks => checks(system, room, c),
    };
    col().size(w, h).border_sides([0.5, 0.0, 0.0, 0.0], c.rule).child(strip).child(content)
}

pub(super) fn view(s: &State, system: &System, [w, h]: [f32; 2]) -> El {
    let main_w = (w - SIDE_W).max(0.0);
    let drawer_h = DRAWER_H.min(h * 0.45);
    let area = [main_w, (h - drawer_h).max(0.0)];
    let count = system.model().map_or(0, |model| model.modules.len());
    let compare = system.work.is_none() && count > 0;
    let fit = row().pin(None, Some(space::EDGE), Some(space::EDGE), None).gap(space::BUTTON_GAP)
        .child(button(s, "import", "Import board changes\u{2026}", compare, |s, _| s.system_compare(false)))
        .child(button(s, "push", "Update boards\u{2026}", compare, |s, _| s.system_compare(true)))
        .child(button(s, "arrange", "Arrange", count > 1, |s, _| s.diagram_arrange()))
        .child(button(s, "fit", "Fit", system.look.is_some(), |s, _| s.diagram_fit()));
    row().w_full().h(h)
        .child(col().w(main_w).child(rune::el().size(area[0], area[1]).child(diagram::view(s, system, area)).child(fit)).child(drawer(s, system, main_w, drawer_h)))
        .child(side(s, system, h))
}
