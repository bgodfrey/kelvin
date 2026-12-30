use super::*;

impl Draw {
    pub fn rigged(kind: Kind, points: &[V2], cursor: V2, anchored: bool, mode: i32) -> Draw {
        let mut draw = Draw { cursor: Some((cursor, anchored)), mode, ..Draw::new(kind) };
        if kind.corners().is_some() {
            draw.corners = points.to_vec();
        } else if let Some(&first) = points.first() {
            draw.click(first);
            for &point in &points[1..] {
                draw.follow(point);
                draw.click(point);
            }
            draw.follow(cursor);
        }
        draw
    }
}

pub fn scene_unfold(s: &mut State, chain: bool, label: &str) {
    use kelvin_engine::sch::items::LineLayer;
    use kelvin_engine::sch::screen::SchItem;
    s.set_view(View::Schematic);
    let Some(document) = sheet_of(s).0 else { return };
    let (start, end) = (V2::new(1_270_000, 1_016_000), V2::new(2_540_000, 1_016_000));
    staged(s, "bus.add", json!({ "document": document, "points": [nm(start), nm(end)] }));
    staged(s, "label.add", json!({ "document": document, "text": label, "at": nm(start) }));
    let bus = {
        let Some(engine) = s.engine.as_ref() else { return };
        let design = engine.design();
        let Ok(doc) = design.document(&document) else { return };
        design.screen(doc).items.iter().find_map(|item| match item {
            SchItem::Line(line) if line.layer == LineLayer::Bus && line.start == start => Some(line.uuid),
            _ => None,
        })
    };
    let Some(bus) = bus else { return };
    s.set_selection([bus].into_iter().collect());
    s.ui.pointer = None;
    super::super::super::chooser::open_unfold(s);
    if !chain {
        return;
    }
    if let Some(chooser) = s.chooser.as_mut() {
        chooser.filter = rune::TextEdit::new("d3");
    }
    super::super::super::chooser::search_again(s);
    super::super::super::chooser::pick(s, None);
    if let Some(d) = draw(s) {
        let (first, cursor) = (V2::new(1_778_000, 762_000), V2::new(2_032_000, 508_000));
        d.cursor = Some((first, false));
        d.track(first);
        d.click(first);
        d.cursor = Some((cursor, false));
        d.track(cursor);
    }
}

pub fn scene_next_unit(s: &mut State) {
    use kelvin_engine::sch::screen::SchItem;
    s.set_view(View::Schematic);
    let Some(document) = sheet_of(s).0 else { return };
    let at = V2::new(1_270_000, 1_016_000);
    staged(s, "symbol.place", json!({ "document": document, "lib_id": "Amplifier_Operational:LM358", "at": nm(at), "annotate": true }));
    let placed = {
        let Some(engine) = s.engine.as_ref() else { return };
        let design = engine.design();
        let Ok(doc) = design.document(&document) else { return };
        design.screen(doc).items.iter().find_map(|item| match item {
            SchItem::Symbol(symbol) if symbol.position == at => Some(symbol.uuid),
            _ => None,
        })
    };
    let Some(placed) = placed else { return };
    s.set_selection([placed].into_iter().collect());
    s.ui.pointer = None;
    start_next_unit(s);
    put_cursor(s, V2::new(2_032_000, 1_016_000));
}

pub fn scene_drag(s: &mut State) {
    use kelvin_engine::sch::screen::SchItem;
    s.set_view(View::Schematic);
    let Some(document) = sheet_of(s).0 else { return };
    let symbol = {
        let Some(engine) = s.engine.as_ref() else { return };
        let design = engine.design();
        let Ok(doc) = design.document(&document) else { return };
        design.screen(doc).items.iter().find_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol.uuid),
            _ => None,
        })
    };
    let symbol = symbol.expect("the sheet has a symbol");
    s.set_selection([symbol].into_iter().collect());
    s.ui.pointer = Some([700.0, 450.0]);
    s.run(Action::DragKeep);
    super::super::edit::moved(s, [700.0, 450.0], rune::Mods::default());
    super::super::edit::moved(s, [780.0, 500.0], rune::Mods::default());
}

pub fn scene_drag_collision(s: &mut State) {
    s.set_view(View::Schematic);
    let Some(stub) = Kiid::parse("3b4eed65-c7c5-4efe-babc-151ad52f99ad") else { return };
    s.set_selection([stub].into_iter().collect());
    s.canvases[SHEET].set_viewport([1440.0, 900.0]);
    s.canvases[SHEET].fit(V2::new(1_100_000, 900_000), V2::new(2_100_000, 1_700_000), Default::default());
    let start = screen(s, V2::new(1_524_000, 1_244_600));
    let end = screen(s, V2::new(1_689_100, 1_244_600));
    s.ui.pointer = Some(start);
    s.run(Action::DragKeep);
    super::super::edit::moved(s, start, rune::Mods::default());
    super::super::edit::moved(s, end, rune::Mods::default());
}

pub fn scene_sheet_import_staged(s: &mut State) {
    s.set_view(View::Schematic);
    let Some(file) = s.engine.as_ref().and_then(|engine| std::fs::read_dir(&engine.design().dir).ok()?.flatten().map(|entry| entry.path()).find(|path| path.extension().is_some_and(|ext| ext == "kicad_sch"))) else { return };
    s.ui.pointer = Some([420.0, 300.0]);
    sheet_file_chosen(s, &file);
    put_cursor(s, V2::new(500_000, 500_000));
}

pub fn scene_image_staged(s: &mut State) {
    s.set_view(View::Schematic);
    if s.engine.is_none() {
        eprintln!("kelvin: scene set-up image-staged: no design is open");
        return;
    }
    let side = 720u32;
    let mid = side as f32 / 2.0;
    let pixels: Vec<u8> = (0..side * side).flat_map(|i| {
        let (x, y) = (i % side, i / side);
        let ring = ((x as f32 - mid).hypot(y as f32 - mid) as u32 / 48) % 2 == 0;
        if ring { [30, 120, 200, 255] } else { [235, 235, 235, 255] }
    }).collect();
    let file = std::env::temp_dir().join("kelvin-scene-image.png");
    if image::save_buffer(&file, &pixels, side, side, image::ColorType::Rgba8).is_err() {
        eprintln!("kelvin: scene set-up image-staged: cannot write the scene image");
        return;
    }
    start(s, Kind::Image);
    let at = V2::new(1_270_000, 1_143_000);
    image_chosen(s, &file, at);
    place(s, Kind::Image, at, &mut Tx::default());
    super::super::selection_tool(s);
    let ids: std::collections::HashSet<Kiid> = s.last_added.iter().copied().collect();
    if ids.is_empty() {
        eprintln!("kelvin: scene set-up image-staged: the image was not placed");
        return;
    }
    s.set_selection(ids);
    s.zoom_to_selection(false);
}

pub fn scene_label_staged(s: &mut State) {
    s.set_view(View::Schematic);
    start(s, Kind::Label);
    place(s, Kind::Label, V2::new(1_016_000, 1_016_000), &mut Tx::default());
    if let Some(form) = s.palette.form.as_mut() {
        form.fill("text", "VREF");
    }
    crate::shell::palette::form::apply(s);
    put_cursor(s, V2::new(1_270_000, 1_143_000));
}

pub fn scene_class_label_form(s: &mut State) {
    s.set_view(View::Schematic);
    start(s, Kind::ClassLabel);
    place(s, Kind::ClassLabel, V2::new(1_016_000, 1_016_000), &mut Tx::default());
    if let Some(form) = s.palette.form.as_mut() {
        form.fill("text", "Power");
        form.fill("component_class", "Analog");
    }
}

pub fn scene_sheet_pin_template(s: &mut State) {
    crate::shell::sheet_sync::scene(s);
    crate::shell::sheet_sync::toggle_pin(s, 0);
    crate::shell::sheet_sync::toggle_label(s, 1);
    crate::shell::sheet_sync::apply(s, crate::shell::sheet_sync::Change::AddSheetPins);
    if let Some(d) = draw(s) {
        d.cursor = Some((V2::new(127_004, 200_000), false));
    }
}

pub fn scene_sheet_from_file(s: &mut State) {
    s.set_view(View::Schematic);
    sheet_source_chosen(s, std::path::PathBuf::from("amp.kicad_sch"));
    if let Some(d) = draw(s) {
        d.corners = vec![V2::new(1_270_000, 1_016_000)];
        d.cursor = Some((V2::new(3_810_000, 2_540_000), false));
    }
}

pub fn scene_sheet_form(s: &mut State, browse: bool) {
    s.set_view(View::Schematic);
    start(s, Kind::Sheet);
    if let Some(d) = draw(s) {
        d.corners = vec![V2::new(1_270_000, 1_016_000), V2::new(3_810_000, 2_540_000)];
    }
    finish_corners(s, &mut Tx::default());
    s.fill_form(|form| {
        form.fill("name", "Power");
        form.fill("file", "power.kicad_sch");
        if browse {
            crate::shell::palette::form_import::show_browse(form);
        }
    });
}

pub fn scene_sheet_pin(s: &mut State, labelled: bool, typed: &str) {
    use kelvin_engine::sch::screen::SchItem;
    s.set_view(View::Schematic);
    let Some(document) = sheet_of(s).0 else { return };
    if !labelled {
        let at = V2::new(1_270_000, 1_016_000);
        staged(s, "sheet.add", json!({ "document": document, "name": "Power", "file": "power.kicad_sch", "at": nm(at), "size": nm(V2::new(1_016_000, 762_000)) }));
        let hit = sheet_edge(s, V2::new(at.x, at.y + 254_000));
        if let Some(hit) = hit {
            super::super::super::sheet_pin::open(s, hit.id, hit.name, hit.side, hit.offset);
        }
        if let Some(prompt) = s.sheet_pin.as_mut() {
            prompt.filter = rune::TextEdit::new(typed);
        }
        return;
    }
    let found = {
        let Some(engine) = s.engine.as_ref() else { return };
        let design = engine.design();
        let Ok(doc) = design.document(&document) else { return };
        design.screen(doc).items.iter().find_map(|item| match item {
            SchItem::Sheet(sheet) if !sheet.pins.is_empty() => Some((sheet.uuid, sheet.name().to_owned(), sheet.pins.iter().take(3).map(|pin| pin.uuid.to_string()).collect::<Vec<_>>())),
            _ => None,
        })
    };
    let Some((id, name, pins)) = found else { return };
    staged(s, "item.delete", json!({ "ids": pins }));
    super::super::super::sheet_pin::open(s, id, name, "left", 25_400_000);
    if let Some(prompt) = s.sheet_pin.as_mut() {
        prompt.filter = rune::TextEdit::new(typed);
    }
}

pub fn wire_zoom(s: &mut State) {
    let scale = f64::from(s.canvases[SHEET].viewport()[0].max(1440.0)) / 1_800_000.0;
    s.canvases[SHEET].jump_to(([1_775_000.0, 1_275_000.0], scale));
}
