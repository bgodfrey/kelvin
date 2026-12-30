use crate::shell::*;

pub(in crate::shell) fn sheet_tool(s: &mut State, kind: tools::SheetDrawKind, points: &[(i32, i32)], cursor: (i32, i32), anchored: bool) {
    s.set_view(View::Schematic);
    tools::sheet_draw_scene(s, kind, points, cursor, anchored);
}

pub(in crate::shell) fn select_footprints(s: &mut State, references: &[&str]) {
    s.set_view(View::Board);
    let Some(board) = s.board() else { return };
    s.selected = std::sync::Arc::new(board.footprints.iter().filter(|f| references.contains(&f.reference())).map(|f| f.uuid).collect());
}

pub(in crate::shell) fn dialog_scene(s: &mut State, action: Action, typed: &[(&str, &str)], switched: &[&'static str]) {
    select_footprints(s, &["U1", "U2"]);
    fill_dialog(s, action, typed, switched);
}

pub(in crate::shell) fn board_tools_flyout_scene(s: &mut State) {
    s.set_view(View::Board);
    palette::menu::toggle_flyout(s, "board-tool-more", &board_strip::BOARD_FLYOUT[..]);
    if let Some(menu) = s.palette.menu.as_mut() {
        menu.open = Some(6);
    }
}

pub(in crate::shell) fn sheet_tools_flyout_scene(s: &mut State) {
    s.set_view(View::Schematic);
    palette::menu::toggle_flyout(s, "sch-tool-more", &sheet_strip::SHEET_FLYOUT[..]);
    if let Some(menu) = s.palette.menu.as_mut() {
        menu.open = Some(8);
    }
}

pub(in crate::shell) fn filter_selection_scene(s: &mut State) {
    let ids: std::collections::HashSet<_> = s.board().map(|board| {
        let track = board.tracks.iter().find_map(|item| match item {
            kelvin_engine::pcb::track::BoardTrack::Track(track) => Some(track.uuid),
            _ => None,
        });
        board.footprints.first().map(|f| f.uuid).into_iter().chain(track).chain(board.zones.first().map(|z| z.uuid)).collect()
    }).unwrap_or_default();
    s.set_view(View::Board);
    s.set_selection(ids);
    s.run(Action::FilterSelectedItems);
    if let Some(form) = s.palette.form.as_mut() {
        form.toggle("tracks", false);
        let dialog = form.dialog.expect("a dialog form");
        (dialog.changed)(form, "tracks");
        palette::form::check(s);
    }
}

pub(in crate::shell) fn convert_zone_scene(s: &mut State) {
    inspector::scene(s, "zone", false);
    s.run(Action::ConvertToZone);
    if let Some(form) = s.palette.form.as_mut() {
        form.choose("strategy", "bounding_hull");
        form.fill("gap", "0.5");
        let dialog = form.dialog.expect("a dialog form");
        (dialog.changed)(form, "strategy");
        palette::form::check(s);
    }
}

pub(in crate::shell) fn overlapping_zones(s: &mut State) {
    s.set_view(View::Board);
    let Some((at, nets)) = s.board().and_then(|board| {
        let nets: Vec<String> = board.nets.iter().filter(|net| !net.is_empty()).take(2).cloned().collect();
        board.footprints.first().map(|f| (f.pos, nets))
    }) else {
        return;
    };
    let [first, second] = nets.as_slice() else { return };
    let corner = |dx: i32, dy: i32| json!([at.x + dx * 1_000_000, at.y + dy * 1_000_000]);
    let zones = [("Top supply", "F.Cu", first, 0, 0), ("Bottom supply", "B.Cu", second, 5, 4), ("Top return", "F.Cu", second, 9, -3), ("Bottom return", "B.Cu", first, -4, 7)];
    for (name, layer, net, dx, dy) in zones {
        let points = json!([corner(dx - 8, dy - 8), corner(dx + 8, dy - 8), corner(dx + 8, dy + 8), corner(dx - 8, dy + 8)]);
        s.run_command("board.add_zone", json!({ "layer": layer, "points": points, "net": net, "name": name }));
    }
    let all: std::collections::HashSet<_> = s.board().map(|board| board.zones.iter().map(|zone| zone.uuid).collect()).unwrap_or_default();
    s.set_selection(all);
    s.zoom_to_selection(false);
}

pub(crate) fn rule_area_scene(s: &mut State, placement: bool) {
    s.set_view(View::Board);
    let Some(at) = s.board().and_then(|board| board.footprints.first().map(|f| f.pos)) else { return };
    let corner = |dx: i32, dy: i32| json!([at.x + dx, at.y + dy]);
    let points = json!([corner(-6_000_000, -6_000_000), corner(6_000_000, -6_000_000), corner(6_000_000, 6_000_000), corner(-6_000_000, 6_000_000)]);
    s.run_command("board.add_rule_area", json!({ "layer": "F.Cu", "points": points, "name": "Keepout" }));
    if placement {
        let assignment = json!({ "component_class": "Power", "conditions": [{ "type": "REFERENCE", "primary": "U1" }] });
        s.run_command("component_classes.set", json!({ "assignments": [assignment] }));
    }
    let Some(area) = s.board().and_then(|board| board.zones.iter().rev().find(|zone| zone.is_rule_area).map(|zone| zone.uuid)) else { return };
    s.set_selection(std::iter::once(area).collect());
    s.zoom_to_selection(false);
    s.item_action(model::ItemAction::RuleAreaProperties);
    if let (true, Some(form)) = (placement, s.palette.form.as_mut()) {
        form.choose("placement", "component_class");
        form.fill("component_class", "Power");
        let dialog = form.dialog.expect("a dialog form");
        (dialog.changed)(form, "placement");
        palette::form::check(s);
    }
}

pub(in crate::shell) fn sch_dialog_scene(s: &mut State, action: Action, typed: &[(&str, &str)], switched: &[&'static str]) {
    s.set_view(View::Schematic);
    fill_dialog(s, action, typed, switched);
}

pub(in crate::shell) fn pick_scene(s: &mut State, done: bool) {
    s.set_view(View::Board);
    dialog_scene(s, Action::CreateArray, &[], &["kind", "full_circle"]);
    let Some(at) = s.board().and_then(|board| board.footprints.iter().find(|f| f.reference() == "U1").map(|f| f.pos)) else { return };
    (crate::dialogs::pcb::CREATE_ARRAY.buttons[0].press)(s);
    tools::pick_hover(s, at);
    if done {
        tools::pick_click(s, at);
    }
}

pub(in crate::shell) fn find_replace_scene(s: &mut State, find: &str, step: &str) {
    s.set_view(View::Schematic);
    s.run(Action::FindAndReplace);
    if let Some(bar) = s.find_bar.as_mut() {
        bar.edit = TextEdit::new(find);
        bar.replace = TextEdit::new("BAT54");
    }
    match step {
        "idle" => {}
        "found" => find_bar::search(s, true),
        _ => find_bar::replace(s, true),
    }
}

pub(in crate::shell) fn fill_dialog(s: &mut State, action: Action, typed: &[(&str, &str)], switched: &[&'static str]) {
    s.run(action);
    let Some(form) = s.palette.form.as_mut() else { return };
    for (name, text) in typed {
        form.fill(name, text);
    }
    for name in switched {
        if let Some(field) = form.fields.iter_mut().find(|f| f.def.name == *name) {
            match &mut field.input {
                palette::form::Input::Toggle(on) => *on = Some(true),
                palette::form::Input::Choice(index) => *index = Some(1),
                palette::form::Input::Text(_) | palette::form::Input::Many(_) => {}
            }
            let dialog = form.dialog.expect("a dialog form");
            (dialog.changed)(form, name);
        }
    }
    palette::form::check(s);
}

pub(in crate::shell) fn select_first_component(s: &mut State) {
    let current = s.sheets.as_ref().map_or(0, |x| x.current);
    let found = s.doc.components.iter().position(|c| c.symbols.iter().any(|r| r.sheet == current));
    if let Some(index) = found {
        s.travel_to_component(index, false);
    }
}

pub(in crate::shell) fn open_footprint(s: &mut State, name: &str) -> Option<String> {
    s.show_footprint_editor();
    s.open_library_footprint(name.into(), true);
    s.footprint_editor.open.clone()
}

pub(in crate::shell) fn open_symbol(s: &mut State, name: &str) {
    s.show_symbol_editor();
    s.open_library_symbol(name.into(), true);
}
