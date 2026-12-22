use rune::TextEdit;

use super::super::keymap::Action;
use super::super::{State, select_first_component};
use super::form;
use super::{Target, open_form};

pub fn kicad_word(s: &mut State) {
    s.set_view(super::super::View::Board);
    query(s, "Design Rules Checker");
}

pub fn key_search(s: &mut State) {
    s.set_view(super::super::View::Board);
    query(s, "ctrl+shift+f");
}

pub fn work_like(s: &mut State) {
    query(s, "work like");
}

pub(in crate::shell) fn query(s: &mut State, text: &str) {
    s.ui.palette_open = true;
    s.ui.query = TextEdit::new(text);
}

fn fill(s: &mut State, name: &str, text: &str) {
    if let Some(form) = s.palette.form.as_mut() {
        form.fill(name, text);
    }
    form::check(s);
}

fn form_for(s: &mut State, command: &str, selected: bool) {
    if selected {
        select_first_component(s);
    }
    s.ui.palette_open = true;
    open_form(s, command);
}

pub fn recent(s: &mut State) {
    for target in [Target::Command(Action::ZoomFit), Target::Engine("item.move"), Target::Command(Action::ToggleUnits)] {
        s.palette.remember(target);
    }
    query(s, "");
}

pub fn engine(s: &mut State) {
    query(s, ">item");
}

pub fn disabled(s: &mut State) {
    query(s, ">undo");
}

pub fn form(s: &mut State) {
    form_for(s, "item.move", true);
    fill(s, "dx", "2.54");
}

pub fn form_error(s: &mut State) {
    form_for(s, "item.move", true);
    fill(s, "dx", "two");
}

pub fn form_missing(s: &mut State) {
    form_for(s, "item.set", false);
}

pub fn context_menu(s: &mut State) {
    select_first_component(s);
    super::menu::open(s, [720.0, 420.0]);
}

pub fn show_context_menu_action(s: &mut State) {
    use super::super::{SHEET, View, keymap::Action, tools};
    s.set_view(View::Schematic);
    let Some((lo, hi)) = s.sheets.as_ref().and_then(|sheets| sheets.bounds_of(&s.canvases[SHEET].scene, 0)) else { return };
    let local = tools::screen(s, kelvin_engine::geom::V2::new((lo.x + hi.x) / 2, (lo.y + hi.y) / 2));
    s.ui.pointer = Some(local);
    s.ui.pointer_window = Some([local[0] + 40.0, local[1] + 30.0]);
    s.run(Action::ShowContextMenu);
}

pub fn context_select(s: &mut State) {
    s.set_view(super::super::View::Board);
    let track = s.engine.as_ref().and_then(|engine| engine.design().board.as_ref().and_then(|(_, board)| board.tracks.first().map(|track| track.uuid())));
    if let Some(track) = track {
        s.set_selection([track].into_iter().collect());
    }
    super::menu::open(s, [720.0, 300.0]);
    if let Some(menu) = s.palette.menu.as_mut() {
        menu.open = menu.rows.iter().position(|r| matches!(r, super::menu::Row::Submenu { title: "Select", .. }));
    }
}

pub fn context_footprint(s: &mut State) {
    s.set_view(super::super::View::Board);
    let footprint = s.engine.as_ref().and_then(|engine| engine.design().board.as_ref().and_then(|(_, board)| board.footprints.iter().find(|f| !f.pads.is_empty()).map(|f| f.uuid)));
    if let Some(footprint) = footprint {
        s.set_selection([footprint].into_iter().collect());
    }
    super::menu::open(s, [720.0, 120.0]);
    if let Some(menu) = s.palette.menu.as_mut() {
        menu.open = menu.rows.iter().position(|r| matches!(r, super::menu::Row::Submenu { title: "Position", .. }));
    }
}

fn footprint_editor_pad(s: &mut State) {
    s.show_footprint_editor();
    s.open_library_footprint("footprints:TO-92".into(), true);
    let Some(document) = s.footprint_editor.open.clone() else { return };
    let pad = s.engine.as_ref().and_then(|engine| {
        let doc = engine.design().document(&document).ok()?;
        engine.design().footprint(doc).pads.iter().find(|pad| pad.number == "2").map(|pad| pad.uuid)
    });
    s.set_selection(pad.into_iter().collect());
    super::menu::open(s, [720.0, 120.0]);
}

pub fn context_footprint_editor_pad(s: &mut State) {
    footprint_editor_pad(s);
}

pub fn context_footprint_editor_zoom(s: &mut State) {
    footprint_editor_pad(s);
    if let Some(menu) = s.palette.menu.as_mut() {
        menu.open = menu.rows.iter().position(|r| matches!(r, super::menu::Row::Submenu { title: "Zoom", .. }));
    }
}

pub fn context_zone(s: &mut State) {
    s.set_view(super::super::View::Board);
    let zone = s.engine.as_ref().and_then(|engine| engine.design().board.as_ref().and_then(|(_, board)| board.zones.first().map(|z| z.uuid)));
    if let Some(zone) = zone {
        s.set_selection([zone].into_iter().collect());
    }
    super::menu::open(s, [720.0, 60.0]);
    if let Some(menu) = s.palette.menu.as_mut() {
        menu.open = menu.rows.iter().position(|r| matches!(r, super::menu::Row::Submenu { title: "Zones", .. }));
    }
}

pub fn context_symbol(s: &mut State) {
    s.set_view(super::super::View::Schematic);
    let symbol = s.sheets.as_ref().zip(s.engine.as_ref().and_then(|engine| engine.design().schematic.as_ref())).and_then(|(sheets, schematic)| {
        let screen = sheets.screen(schematic);
        screen.items.iter().find_map(|item| match item {
            kelvin_engine::sch::screen::SchItem::Symbol(symbol) if screen.lib_symbols.get(&symbol.sch_symbol_library_name()).is_some_and(|lib| lib.power == kelvin_engine::sch::lib_symbol::PowerKind::Normal) => Some(symbol.uuid),
            _ => None,
        })
    });
    if let Some(symbol) = symbol {
        s.set_selection([symbol].into_iter().collect());
    }
    super::menu::open(s, [720.0, 60.0]);
    if let Some(menu) = s.palette.menu.as_mut() {
        menu.open = menu.rows.iter().position(|r| matches!(r, super::menu::Row::Submenu { title: "Attributes", .. }));
    }
}

pub fn context_symbol_units(s: &mut State) {
    s.set_view(super::super::View::Schematic);
    let count = s.engine.as_ref().and_then(|engine| engine.design().schematic.as_ref()).map_or(0, |schematic| schematic.hierarchy.len());
    for index in 0..count {
        s.go_to_sheet(index);
        let symbol = s.sheets.as_ref().zip(s.engine.as_ref().and_then(|engine| engine.design().schematic.as_ref())).and_then(|(sheets, schematic)| {
            let screen = sheets.screen(schematic);
            screen.items.iter().find_map(|item| match item {
                kelvin_engine::sch::screen::SchItem::Symbol(symbol) if screen.lib_symbols.get(&symbol.sch_symbol_library_name()).is_some_and(|lib| lib.unit_count >= 2) => Some(symbol.uuid),
                _ => None,
            })
        });
        if let Some(symbol) = symbol {
            s.set_selection([symbol].into_iter().collect());
            break;
        }
    }
    super::menu::open(s, [720.0, 60.0]);
    if let Some(menu) = s.palette.menu.as_mut() {
        menu.open = menu.rows.iter().position(|r| matches!(r, super::menu::Row::Submenu { title: "Symbol Unit", .. }));
    }
}

pub fn context_table_cell(s: &mut State) {
    s.set_view(super::super::View::Schematic);
    let document = s.engine.as_ref().map(|engine| {
        let schematic = engine.design().schematic();
        schematic.screens[schematic.hierarchy[0].screen].file.file_name().unwrap_or_default().to_string_lossy().into_owned()
    });
    let Some(document) = document else { return };
    s.engine_call(kelvin_engine::core::Call {
        command: "table.add".into(),
        args: serde_json::json!({ "document": document, "start": [20_000_000, 20_000_000], "end": [140_000_000, 60_000_000], "cells": (0..40).map(|k| format!("c{k}")).collect::<Vec<_>>() }),
    });
    let table = s.engine.as_ref().and_then(|engine| engine.design().schematic.as_ref()).and_then(|schematic| {
        s.sheets.as_ref()?.screen(schematic).items.iter().find_map(|item| match item {
            kelvin_engine::sch::screen::SchItem::Table(table) => Some((table.column_count as usize, table.cells.iter().map(|cell| cell.uuid).collect::<Vec<_>>())),
            _ => None,
        })
    });
    if let Some((columns, ids)) = table {
        s.set_selection([ids[0], ids[1], ids[columns], ids[columns + 1]].into_iter().collect());
    }
    s.probe_to(kelvin_engine::geom::V2::new(200_000, 200_000), kelvin_engine::geom::V2::new(1_400_000, 600_000), false);
    super::menu::open(s, [720.0, 60.0]);
}

pub fn edit_symbol_copy(s: &mut State) {
    s.set_view(super::super::View::Schematic);
    let id = s.engine.as_ref().and_then(|engine| engine.design().schematic.as_ref()).and_then(|schematic| {
        schematic.screens.iter().flat_map(|loaded| &loaded.screen.items).find_map(|item| match item {
            kelvin_engine::sch::screen::SchItem::Symbol(symbol) if symbol.lib_id.is_valid() && !symbol.lib_id.lib_nickname.is_empty() => Some(symbol.uuid),
            _ => None,
        })
    });
    if let Some(id) = id {
        std::sync::Arc::make_mut(&mut s.selected).insert(id);
        s.edit_schematic_symbol();
        s.symbol_call("lib_field.set", serde_json::json!({ "field": "Value", "text": "EDITED" }));
    }
}

pub fn probe_pin(s: &mut State) {
    s.set_view(super::super::View::Schematic);
    let reference = s.doc.components.iter().find(|component| s.pin_of(&component.reference, "1").is_some()).map(|component| component.reference.clone()).unwrap_or_default();
    let mut mail = format!(r#"$PART: "{reference}" $PAD: "1""#);
    s.express_mail(crate::shell::kiway::Frame::Schematic, crate::shell::kiway::Mail::CrossProbe, &mut mail);
    s.zoom_to_selection(false);
    s.canvases[super::super::SHEET].points_per_nm *= 0.04;
}

pub fn context_pins(s: &mut State) {
    s.set_view(super::super::View::Schematic);
    s.ui.eeschema.input_allow_unconstrained_pin_swaps = true;
    let count = s.engine.as_ref().and_then(|engine| engine.design().schematic.as_ref()).map_or(0, |schematic| schematic.hierarchy.len());
    for index in 0..count {
        s.go_to_sheet(index);
        let pins = s.sheets.as_ref().zip(s.engine.as_ref().and_then(|engine| engine.design().schematic.as_ref())).and_then(|(sheets, schematic)| {
            let screen = sheets.screen(schematic);
            screen.items.iter().find_map(|item| match item {
                kelvin_engine::sch::screen::SchItem::Symbol(symbol) if symbol.pins.len() >= 2 && screen.lib_symbols.get(&symbol.sch_symbol_library_name()).is_some_and(|lib| lib.power == kelvin_engine::sch::lib_symbol::PowerKind::Normal) => {
                    Some(symbol.pins.iter().take(2).map(|pin| pin.uuid).collect::<std::collections::HashSet<_>>())
                }
                _ => None,
            })
        });
        if let Some(pins) = pins {
            s.set_selection(pins);
            break;
        }
    }
    super::menu::open(s, [720.0, 60.0]);
    if let Some(menu) = s.palette.menu.as_mut() {
        menu.open = menu.rows.iter().position(|r| matches!(r, super::menu::Row::Submenu { title: "Pin Helpers", .. }));
    }
}

pub fn wire_tool_menu(s: &mut State) {
    s.set_view(super::super::View::Schematic);
    super::super::tools::sheet_draw_scene(s, super::super::tools::SheetDrawKind::Wire, &[(100_000_000, 60_000_000)], (115_000_000, 60_000_000), true);
    super::menu::open(s, [720.0, 300.0]);
}

pub fn symbol_context_menu(s: &mut State) {
    s.show_symbol_editor();
    s.open_library_symbol("Device:R".into(), true);
    let pin = s.symbol_editor.parts.iter().find(|p| p.label.starts_with("Pin 1")).map(|p| p.id);
    s.set_selection(pin.into_iter().collect());
    super::menu::open(s, [720.0, 420.0]);
}

pub fn symbol_context_zoom(s: &mut State) {
    symbol_context_menu(s);
    if let Some(menu) = s.palette.menu.as_mut() {
        menu.open = menu.rows.iter().position(|r| matches!(r, super::menu::Row::Submenu { title: "Zoom", .. }));
    }
}

pub fn route_menu(s: &mut State) {
    super::super::tools::route_scene(s, "head");
    super::menu::open(s, [720.0, 300.0]);
}

pub fn draw_menu(s: &mut State) {
    super::super::tools::draw_scene(s, "polygon", "started");
    super::menu::open(s, [720.0, 420.0]);
}

pub fn tune_menu(s: &mut State) {
    super::super::tools::tune_scene(s, "hover");
    let canvas = &mut s.canvases[super::super::BOARD];
    if canvas.points_per_nm > 14.0 / 1_000_000.0 {
        canvas.points_per_nm = 14.0 / 1_000_000.0;
    }
    super::menu::open(s, [720.0, 420.0]);
}

pub fn via_menu(s: &mut State) {
    super::super::tools::draw_scene(s, "via", "started");
    super::menu::open(s, [720.0, 420.0]);
}

pub fn route_menu_corners(s: &mut State) {
    route_menu(s);
    if let Some(menu) = s.palette.menu.as_mut() {
        menu.open = menu.rows.iter().position(|r| matches!(r, super::menu::Row::Submenu { title: "Track Corner Mode", .. }));
    }
}

pub fn context_zoom(s: &mut State) {
    context_menu(s);
    if let Some(menu) = s.palette.menu.as_mut() {
        menu.open = menu.rows.iter().position(|r| matches!(r, super::menu::Row::Submenu { title: "Zoom", .. }));
    }
}

pub fn context_grid(s: &mut State) {
    context_menu(s);
    if let Some(menu) = s.palette.menu.as_mut() {
        menu.open = menu.rows.iter().position(|r| matches!(r, super::menu::Row::Submenu { title: "Grid", .. }));
    }
}

pub fn menus(s: &mut State) {
    query(s, "/");
}

pub fn menus_search(s: &mut State) {
    query(s, "/export");
}

pub fn form_failed(s: &mut State) {
    form_for(s, "item.set", true);
    fill(s, "property", "Color of the moon");
    fill(s, "value", "1");
}
