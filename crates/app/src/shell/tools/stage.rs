use super::*;

pub fn via_scene(s: &mut State) {
    route_scene(s, "head");
    via_card::open(s, "through");
}

pub fn sheet_scene_at(s: &mut State, [at_x, at_y]: [f64; 2], points_per_mm: f64) {
    use kelvin_engine::sch::items::LineLayer;
    use kelvin_engine::sch::screen::SchItem;
    s.set_view(View::Schematic);
    let target = V2::new((at_x * 1e4) as i32, (at_y * 1e4) as i32);
    let symbol = s.engine.as_ref().and_then(|engine| {
        let design = engine.design();
        let document = crate::shell::palette::form::sheet_of(s).0?;
        let sheet = design.screen(design.document(&document).unwrap());
        let ends: Vec<V2> = sheet.items.iter().flat_map(|item| match item {
            SchItem::Line(line) if line.layer == LineLayer::Wire => vec![line.start, line.end],
            _ => Vec::new(),
        }).collect();
        sheet.items.iter().filter_map(|item| match item {
            SchItem::Symbol(symbol) => {
                let wired = kelvin_engine::sch::wires::connection_points(item, &sheet.lib_symbols).into_iter().filter(|pin| ends.contains(pin)).count();
                (wired >= 2).then_some((symbol.uuid, symbol.position))
            }
            _ => None,
        }).min_by_key(|(_, position)| {
            let dx = i64::from(position.x - target.x);
            let dy = i64::from(position.y - target.y);
            dx * dx + dy * dy
        })
    });
    let Some((id, position)) = symbol else {
        eprintln!("kelvin: scene set-up craft-rubber: no wired symbol near the target");
        s.canvases[super::super::SHEET].jump_to(([at_x * 1e4, at_y * 1e4], points_per_mm * 1e-4));
        return;
    };
    s.canvases[super::super::SHEET].jump_to(([f64::from(position.x), f64::from(position.y)], points_per_mm * 1e-4));
    s.set_selection([id].into_iter().collect());
    let from = screen(s, position);
    s.ui.pointer = Some(from);
    s.run(Action::Move);
    edit::moved(s, screen(s, position + V2::new(6 * 12_700, 4 * 12_700)), rune::Mods::default());
}

pub fn offset_scene(s: &mut State, from: [f32; 2], to: [f32; 2]) {
    start_offset(s);
    measure::click(s, from, Mods::default());
    measure::click(s, to, Mods::default());
}

pub fn microwave_line_scene(s: &mut State, from: [f32; 2], to: [f32; 2]) {
    microwave_line::click(s, from, Mods::default());
    microwave_line::moved(s, to, Mods::default());
}

pub fn table_properties_scene(s: &mut State, filled: bool) {
    let layer = s.doc.layer(s.doc.active_layer).map(|row| row.name.clone()).unwrap_or_default();
    s.run_command("board.add_table", serde_json::json!({ "layer": layer, "start": [146_000_000, 80_000_000], "end": [236_000_000, 98_000_000] }));
    let added = std::mem::take(&mut s.last_added).into_iter().collect();
    s.set_selection(added);
    s.item_action(crate::shell::model::ItemAction::TableProperties);
    let samples = ["Layer", "Width", "Clearance", "Note", "F.Cu", "0.25", "0.2", "Signal", "In1.Cu", "0.2", "0.2", "Ground\\nplane", "B.Cu", "0.25", "${R1:VALUE}", ""];
    if let Some(draft) = s.palette.form.as_mut().and_then(|form| form.table.as_mut()).filter(|_| filled) {
        for (cell, sample) in draft.cells.iter_mut().zip(samples) {
            *cell = rune::TextEdit::new(sample);
        }
    }
    crate::shell::palette::form::check(s);
}

pub fn group_properties_scene(s: &mut State) {
    let mut ids = Vec::new();
    for (y, width) in [(90_000_000_i64, 250_000_i64), (93_000_000, 400_000)] {
        s.run_command("board.add_track", serde_json::json!({ "layer": "F.Cu", "start": [150_000_000, y], "end": [160_000_000, y], "width": width }));
        ids.extend(std::mem::take(&mut s.last_added));
    }
    let ids: Vec<String> = ids.iter().map(ToString::to_string).collect();
    s.run_command("board_item.group", serde_json::json!({ "ids": ids }));
    s.run_command("board_group.set", serde_json::json!({ "id": s.engine.as_ref().map(|engine| engine.design().pcb().groups[0].uuid.to_string()), "name": "Power stage", "library_link": "Blocks:Buck" }));
    let member = s.engine.as_ref().and_then(|engine| engine.design().pcb().groups[0].members.first().copied());
    s.set_selection(member.into_iter().collect());
    s.run(crate::shell::keymap::Action::GroupProperties);
    if let Some(details) = s.palette.form.as_mut().and_then(|form| form.details.as_deref_mut()) {
        details.selected = Some(1);
    }
}
