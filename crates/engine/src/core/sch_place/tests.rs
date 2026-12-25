use std::path::PathBuf;

use serde_json::{Value, json};

use crate::geom::V2;
use crate::sch::common::LineStyle;
use crate::sch::screen::SchItem;

use super::super::sheet_fixture_tests::open_sheet;
use super::super::{Call, Engine};

const G: i32 = 12_700;

fn dir(name: &str) -> PathBuf {
    let dir = crate::test_ref::scratch(&format!("sch-place-{name}"));
    dir
}

fn engine(dir: &std::path::Path) -> Engine {
    open_sheet(&dir.join("t.kicad_sch"), "cccccccc-0000-4000-8000-0000000000ff", "", "")
}

fn run(engine: &mut Engine, command: &str, mut args: Value) -> Result<(), String> {
    args["document"] = json!("t.kicad_sch");
    engine.apply_batch(&[Call { command: command.to_string(), args }]).map(|_| ()).map_err(|error| format!("{error:?}"))
}

fn edit(engine: &mut Engine, command: &str, args: Value) {
    engine.apply_batch(&[Call { command: command.to_string(), args }]).unwrap();
}

fn nm(iu: i32) -> i64 {
    i64::from(iu) * 100
}

fn added(engine: &Engine) -> SchItem {
    let design = engine.design();
    design.screen(design.documents()[0]).items.last().cloned().unwrap()
}

#[test]
fn table_cells_follow_the_cursor_on_the_grid() {
    let mut engine = engine(&dir("table"));
    let end = [nm(3 * 15 * G + 1_000), nm(4 * G)];
    run(&mut engine, "table.add", json!({ "start": [nm(G), nm(G)], "end": [nm(G) + end[0], nm(G) + end[1]], "cells": ["A", "B"] })).unwrap();
    let SchItem::Table(table) = added(&engine) else { panic!("a table") };
    assert_eq!((table.column_count, table.row_count()), (3, 2));
    assert!(table.column_widths.values().all(|&width| width == 15 * G));
    assert!(table.row_heights.values().all(|&height| height == 2 * G));
    let texts: Vec<&str> = table.cells.iter().map(|cell| cell.text.text.as_str()).collect();
    assert_eq!(texts, vec!["A", "B", "", "", "", ""]);
    assert_eq!((table.cells[4].start, table.cells[4].end), (V2::new(G + 15 * G, 3 * G), V2::new(G + 30 * G, 5 * G)));
    assert_eq!((table.border_stroke.width, table.border_stroke.style), (0, LineStyle::Solid));
    assert_eq!(table.separators_stroke.style, LineStyle::Solid);
    assert!(run(&mut engine, "table.add", json!({ "start": [0, 0], "end": [0, 0], "cells": ["A", "B"] })).is_err());
}

fn rule_area(name: &str, points: &[(i32, i32)]) -> Result<Vec<V2>, String> {
    let mut engine = engine(&dir(name));
    let points: Vec<[i64; 2]> = points.iter().map(|&(x, y)| [nm(x * G), nm(y * G)]).collect();
    run(&mut engine, "rule_area.add", json!({ "points": points }))?;
    let SchItem::RuleArea(area) = added(&engine) else { panic!("a rule area") };
    assert_eq!((area.polyline.stroke.width, area.polyline.stroke.style), (0, LineStyle::Dash));
    Ok(area.polyline.points)
}

fn grid_points(points: &[(i32, i32)]) -> Vec<V2> {
    points.iter().map(|&(x, y)| V2::new(x * G, y * G)).collect()
}

#[test]
fn rule_area_outline_cases() {
    let cases: [(&str, fn()); 2] = [("rule_area_closes_on_its_first_corner_with_45_degree_bends", || {
                let outline = rule_area("rule-close", &[(0, 0), (10, 0), (14, 10), (0, 0)]).unwrap();
                assert_eq!(outline, grid_points(&[(0, 0), (10, 0), (14, 4), (14, 10), (10, 10)]));
                        }),
        ("rule_area_ends_on_a_double_click", || {
                let outline = rule_area("rule-double", &[(0, 0), (10, 0), (10, 10)]).unwrap();
                assert_eq!(outline, grid_points(&[(0, 0), (10, 0), (10, 10)]));
                assert!(rule_area("rule-short", &[(0, 0), (10, 0)]).is_err());
                assert!(rule_area("rule-after", &[(0, 0), (10, 0), (10, 10), (0, 0), (5, 5)]).is_err());
                        }),
    ];
    crate::test_ref::run_cases(&cases);
}


#[test]
fn image_keeps_the_png_bytes() {
    let dir = dir("image");
    let mut engine = engine(&dir);
    let png = crate::core::pcb_image_tests::png_header(2, 1);
    std::fs::write(dir.join("i.png"), &png).unwrap();
    std::fs::write(dir.join("i.txt"), b"not an image").unwrap();
    run(&mut engine, "image.add", json!({ "file": "i.png", "at": [nm(G), nm(2 * G)] })).unwrap();
    let SchItem::Bitmap(bitmap) = added(&engine) else { panic!("an image") };
    assert_eq!((bitmap.position, bitmap.data, bitmap.ppi, bitmap.scale), (V2::new(G, 2 * G), png, 300, 1.0));
    assert!(run(&mut engine, "image.add", json!({ "file": "i.txt", "at": [0, 0] })).is_err());
}

#[test]
fn turning_or_mirroring_an_image_turns_its_pixels_and_moves_it_about_the_point() {
    let dir = dir("image-turn");
    let mut engine = engine(&dir);
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_fn(3, 2, |x, y| image::Rgb([(x * 80) as u8, (y * 100) as u8, 9])).write_to(&mut png, image::ImageFormat::Png).unwrap();
    std::fs::write(dir.join("i.png"), png.into_inner()).unwrap();
    run(&mut engine, "image.add", json!({ "file": "i.png", "at": [nm(10 * G), nm(20 * G)] })).unwrap();
    let SchItem::Bitmap(before) = added(&engine) else { panic!("an image") };
    let id = before.uuid.to_string();
    let size = |bitmap: &crate::sch::items::Bitmap| crate::sch::bounding_box::png_size(&bitmap.data).map(|size| (size.x, size.y));
    let pixel = |bitmap: &crate::sch::items::Bitmap, x: u32, y: u32| *image::load_from_memory(&bitmap.data).unwrap().to_rgb8().get_pixel(x, y);
    assert_eq!(size(&before), Some((3, 2)));

    edit(&mut engine, "item.rotate", json!({ "ids": [id.clone()], "clockwise": true }));
    let SchItem::Bitmap(turned) = added(&engine) else { panic!("an image") };
    assert_eq!(size(&turned), Some((2, 3)), "a quarter turn swaps the sides");
    assert_eq!(turned.position, before.position, "an image turns about its own centre");
    assert_eq!(pixel(&turned, 0, 0), pixel(&before, 2, 0), "KiCad's Rotate action passes the direction as the counterclockwise flag of the image, so a clockwise command turns the pixels counterclockwise");

    edit(&mut engine, "item.mirror", json!({ "ids": [id.clone()], "flip": "left_right" }));
    let SchItem::Bitmap(mirrored) = added(&engine) else { panic!("an image") };
    assert_eq!(size(&mirrored), Some((2, 3)));
    assert_eq!(pixel(&mirrored, 0, 0), pixel(&turned, 1, 0));

    edit(&mut engine, "item.mirror", json!({ "ids": [id], "flip": "left_right" }));
    let SchItem::Bitmap(restored) = added(&engine) else { panic!("an image") };
    assert_eq!(pixel(&restored, 0, 0), pixel(&turned, 0, 0));
}

#[test]
fn save_copy_writes_the_document_under_a_kicad_sch_name() {
    let dir = dir("save-copy");
    let mut engine = engine(&dir);
    run(&mut engine, "rule_area.add", json!({ "points": [[0, 0], [nm(10 * G), 0], [nm(10 * G), nm(10 * G)]] })).unwrap();
    for (given, written) in [("copy", "copy.kicad_sch"), ("v1.1", "v1.1.kicad_sch"), ("Upper.KICAD_SCH", "Upper.KICAD_SCH")] {
        run(&mut engine, "sheet.save_copy", json!({ "path": given })).unwrap();
        let design = engine.design();
        assert_eq!(std::fs::read_to_string(dir.join(written)).unwrap(), crate::richio::text_mode(&design.render(design.documents()[0])));
    }
    assert!(!std::fs::read_to_string(dir.join("t.kicad_sch")).unwrap().contains("rule_area"));
}

#[test]
fn a_new_power_symbol_follows_the_preference_for_global_or_local_power_and_other_symbols_do_not() {
    use crate::sch::lib_symbol::PowerKind;
    let placed = |name: &str, lib_id: &str, setting: i64| {
        let mut engine = engine(&dir(name));
        run(&mut engine, "symbol.place", json!({ "lib_id": lib_id, "at": [nm(10 * G), nm(10 * G)], "power_symbols": setting })).unwrap();
        let design = engine.design();
        let doc = design.documents()[0];
        let lib = design.lib_symbol(doc, lib_id).unwrap().clone();
        (lib.power, lib.keywords.clone())
    };
    assert_eq!(placed("power-default", "power:+5V", 0).0, PowerKind::Global, "the library's own kind");
    assert_eq!(placed("power-global", "power:+5V", 1).0, PowerKind::Global);
    let (kind, keywords) = placed("power-local", "power:+5V", 2);
    assert_eq!(kind, PowerKind::Local, "a global power symbol becomes local");
    assert!(!keywords.contains("global power"), "the keywords follow: {keywords}");
    assert_eq!(placed("plain-local", "Device:R", 2).0, PowerKind::Normal, "a symbol that is no power symbol never becomes one");
}

#[test]
fn a_power_symbol_placed_as_local_after_a_global_one_gets_its_own_numbered_cache_entry() {
    use crate::sch::lib_symbol::PowerKind;
    let mut engine = engine(&dir("power-two-kinds"));
    run(&mut engine, "symbol.place", json!({ "lib_id": "power:+5V", "at": [nm(10 * G), nm(10 * G)], "power_symbols": 1 })).unwrap();
    run(&mut engine, "symbol.place", json!({ "lib_id": "power:+5V", "at": [nm(20 * G), nm(10 * G)], "power_symbols": 2 })).unwrap();
    let design = engine.design();
    let doc = design.documents()[0];
    assert_eq!(design.lib_symbol(doc, "power:+5V").unwrap().power, PowerKind::Global, "the first entry keeps its kind");
    assert_eq!(design.lib_symbol(doc, "+5V_1").map(|lib| lib.power), Some(PowerKind::Local), "the local one is a second entry");
    let names: Vec<String> = design
        .screen(doc)
        .items
        .iter()
        .filter_map(|item| match item {
            crate::sch::screen::SchItem::Symbol(symbol) => Some(symbol.sch_symbol_library_name()),
            _ => None,
        })
        .collect();
    assert!(names.contains(&"power:+5V".to_string()) && names.contains(&"+5V_1".to_string()), "{names:?}");
}


const SYMBOL: &str = "cccccccc-0000-4000-8000-0000000000a1";

fn engine_with_symbol(name: &str, orientation: i32) -> Engine {
    let file = dir(name).join("t.kicad_sch");
    open_sheet(
        &file,
        "cccccccc-0000-4000-8000-0000000000ff",
        "",
        &format!("(symbol (lib_id \"Device:R\") (at 50.8 50.8 {orientation}) (unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no) \
                  (uuid \"{SYMBOL}\") (property \"Reference\" \"R1\" (at 53.34 49.53 0) (effects (font (size 1.27 1.27)) (justify left))) \
                  (property \"Value\" \"10k\" (at 53.34 52.07 0) (effects (font (size 1.27 1.27)) (justify left))))"),
    )
}

fn the_symbol(engine: &Engine) -> crate::sch::symbol::Symbol {
    let design = engine.design();
    design.screen(design.documents()[0]).items.iter().find_map(|item| match item {
        SchItem::Symbol(symbol) => Some(symbol.clone()),
        _ => None,
    }).unwrap()
}

#[test]
fn a_field_moves_turns_mirrors_and_hides_alone_as_kicad_does_and_the_symbol_stays() {
    for orientation in [0, 90] {
        let mut engine = engine_with_symbol(&format!("field-items-{orientation}"), orientation);
        let before = the_symbol(&engine);
        let reference = crate::sch::field::symbol_field_item_id(before.uuid, 0).to_string();
        let value = crate::sch::field::symbol_field_item_id(before.uuid, 1).to_string();

        edit(&mut engine, "item.move", json!({ "ids": [reference.clone()], "dx": nm(2 * G), "dy": 0 }));
        let moved = the_symbol(&engine);
        assert_eq!((moved.position, moved.transform), (before.position, before.transform), "the symbol stays");
        let drawn = |symbol: &crate::sch::symbol::Symbol, at: usize| crate::sch::bounding_box::field_drawn_pos(symbol, symbol.fields[at].text.pos);
        assert_eq!(drawn(&moved, 0), drawn(&before, 0) + V2::new(2 * G, 0), "the field follows the move in the drawing ({orientation})");
        assert_eq!(moved.fields[1].text.pos, before.fields[1].text.pos, "the other field stays");
        assert!(!moved.fields_autoplaced, "a moved field is placed by hand");

        edit(&mut engine, "item.rotate", json!({ "ids": [value.clone()] }));
        let turned = the_symbol(&engine);
        assert_eq!(turned.fields[1].text.angle, 90.0, "one field turns its text");
        assert_eq!(turned.fields[1].text.pos, moved.fields[1].text.pos, "and stays where it is");
        assert_eq!(turned.fields[0].text.angle, moved.fields[0].text.angle);
        assert_eq!(turned.transform, before.transform);

        edit(&mut engine, "item.mirror", json!({ "ids": [value.clone()], "flip": "left_right" }));
        let mirrored = the_symbol(&engine);
        assert_ne!(mirrored.fields[1].text.h_align, turned.fields[1].text.h_align, "the justification flips");

        edit(&mut engine, "item.delete", json!({ "ids": [reference] }));
        let hidden = the_symbol(&engine);
        assert!(!hidden.fields[0].text.visible && hidden.fields.len() == before.fields.len(), "a deleted field is hidden and stays");
        assert!(hidden.fields[1].text.visible);
        assert_eq!(hidden.uuid, before.uuid);
    }
}

#[test]
fn a_huge_table_is_refused_quickly() {
    let mut engine = engine(&dir("table-huge"));
    let depth = engine.undo_depth();
    for end in [[20_000_000_000i64, 20_000_000_000], [2_000_000_000, 2_000_000_000]] {
        let started = std::time::Instant::now();
        let refused = engine.apply_batch(&[Call { command: "table.add".to_string(), args: json!({ "document": "t.kicad_sch", "start": [0, 0], "end": end }) }]);
        assert!(started.elapsed() < std::time::Duration::from_secs(1), "{end:?}: {:?}", started.elapsed());
        match refused.unwrap_err().error {
            crate::core::CommandError::Arguments(problems) if end[0] > i32::MAX as i64 => {
                assert_eq!(problems.iter().map(|p| p.path.as_str()).collect::<Vec<_>>(), ["end[0]", "end[1]"]);
            }
            crate::core::CommandError::Argument { name, .. } if end[0] <= i32::MAX as i64 => assert_eq!(name, "end"),
            other => panic!("{end:?}: {other:?}"),
        }
        assert_eq!(engine.undo_depth(), depth);
    }
    let doc = engine.design().documents()[0];
    assert_eq!(engine.design().screen(doc).items.len(), 0);
}
