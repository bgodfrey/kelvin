use std::path::PathBuf;

use serde_json::json;

use crate::core::{Call, DocId, Engine};
use crate::project::drawing_sheet::{DEFAULT_DRAWING_SHEET, DrawingSheet, DsItemKind};

fn call(command: &str, args: serde_json::Value) -> Call {
    Call { command: command.to_string(), args }
}

fn scratch(name: &str, text: &str) -> PathBuf {
    let dir = crate::test_ref::scratch(&format!("ds-core-{name}"));
    let path = dir.join("sheet.kicad_wks");
    std::fs::write(&path, text).unwrap();
    path
}

fn engine(name: &str) -> Engine {
    Engine::open(&scratch(name, DEFAULT_DRAWING_SHEET)).unwrap()
}

fn assert_near(found: (f64, f64), expected: (f64, f64)) {
    assert!((found.0 - expected.0).abs() < 0.01 && (found.1 - expected.1).abs() < 0.01, "{found:?} is not near {expected:?}");
}

fn rendered(engine: &Engine) -> String {
    engine.design().render(DocId::DrawingSheet)
}

fn apply(engine: &mut Engine, command: &str, args: serde_json::Value) {
    engine.apply_batch(&[call(command, args)]).unwrap_or_else(|error| panic!("{command}: {error}"));
}

#[test]
fn a_line_added_by_the_tool_ends_where_the_pointer_went_and_undo_removes_it() {
    let mut engine = engine("add");
    let before = rendered(&engine);
    let count = engine.design().drawing_sheet_doc().state.sheet.items.len();
    apply(&mut engine, "ds_item.add", json!({ "kind": "line", "x": 50.0, "y": 60.0, "end_x": 80.0, "end_y": 60.0 }));
    let state = &engine.design().drawing_sheet_doc().state;
    let item = &state.sheet.items[count];
    assert!(matches!(item.kind, DsItemKind::Segment));
    assert_near((item.pos.pos.x, item.pos.pos.y), (297.0 - 10.0 - 50.0, 210.0 - 10.0 - 60.0));
    assert_near((item.end.pos.x, item.end.pos.y), (297.0 - 10.0 - 80.0, 210.0 - 10.0 - 60.0));
    engine.undo().unwrap();
    assert_eq!(rendered(&engine), before);
    engine.redo().unwrap();
    assert_eq!(engine.design().drawing_sheet_doc().state.sheet.items.len(), count + 1);
}

fn corpus(relative: &str) -> String {
    std::fs::read_to_string(crate::test_ref::reference(&format!("kicad/{relative}"))).expect("the sheet is read")
}

fn template_sheets() -> Vec<String> {
    let Ok(entries) = std::fs::read_dir("D:/KiCad/share/kicad/template") else { return Vec::new() };
    let mut sheets: Vec<String> = entries.flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|extension| extension == "kicad_wks")).filter_map(|path| std::fs::read_to_string(path).ok()).collect();
    sheets.sort();
    sheets
}

#[test]
fn every_scripted_change_of_every_sheet_writes_a_stable_file_and_undo_gives_back_the_bytes() {
    let mut sheets: Vec<String> = [
        "demos/interf_u/pagelayout_logo.kicad_wks",
        "demos/vme-wren/cern-ohl-left.kicad_wks",
        "qa/data/cli/basic_test/custom_ds.kicad_wks",
        "qa/data/eeschema/netlists/issue24220/cartiglio_IPSES.kicad_wks",
    ]
    .iter()
    .map(|relative| corpus(relative))
    .collect();
    sheets.extend(template_sheets());
    sheets.push(DEFAULT_DRAWING_SHEET.to_string());
    let script = [
        ("ds_item.add", json!({ "kind": "line", "x": 40.0, "y": 50.0, "end_x": 90.0, "end_y": 50.0 })),
        ("ds_item.add", json!({ "kind": "rectangle", "x": 20.0, "y": 20.0, "end_x": 60.0, "end_y": 40.0 })),
        ("ds_item.add", json!({ "kind": "text", "x": 30.0, "y": 30.0, "text": "scripted" })),
        ("ds_item.move", json!({ "indexes": [0], "dx": 1.5, "dy": -2.0 })),
        ("ds_item.set", json!({ "index": 0, "property": "info", "value": "scripted comment" })),
        ("ds_item.set", json!({ "index": 0, "property": "page_option", "value": "First page only" })),
        ("ds_item.set_point", json!({ "index": 0, "point": "start", "x": 12.0, "y": 13.0 })),
        ("ds_settings.set", json!({ "property": "left_margin", "value": 12.0 })),
        ("ds_settings.set", json!({ "property": "default_text_width", "value": 2.0 })),
        ("ds_settings.reset", json!({})),
        ("ds_item.delete", json!({ "indexes": [0] })),
    ];
    assert!(sheets.len() >= 5, "{} sheets", sheets.len());
    for (number, text) in sheets.iter().enumerate() {
        let mut engine = Engine::open(&scratch("script", text)).unwrap();
        for (command, args) in &script {
            let before = rendered(&engine);
            let Ok(_) = engine.apply_batch(&[call(command, args.clone())]) else { continue };
            let after = rendered(&engine);
            let reparsed = DrawingSheet::parse(&after).unwrap_or_else(|error| panic!("sheet {number} {command}: {error}")).write();
            assert_eq!(reparsed, after, "sheet {number} {command}: the written file is not a fixed point of the reader and the writer");
            if after != before {
                engine.undo().unwrap();
                assert_eq!(rendered(&engine), before, "sheet {number} {command}: undo");
                engine.redo().unwrap();
            }
        }
    }
}

#[test]
fn a_drawing_sheet_without_a_file_starts_empty_and_save_as_names_and_writes_it() {
    let mut engine = Engine::new_drawing_sheet();
    let empty = DrawingSheet::empty_sheet().items.len();
    assert_eq!(engine.design().drawing_sheet_doc().state.sheet.items.len(), empty, "the unnamed sheet is the empty sheet of KiCad");
    assert!(engine.save().unwrap().is_empty(), "an unnamed sheet writes nothing");
    let dir = crate::test_ref::scratch("ds-unnamed");
    let path = dir.join("new.kicad_wks");
    assert_eq!(engine.save_drawing_sheet_as(&path).unwrap(), vec![path.clone()]);
    assert_eq!(engine.design().drawing_sheet_doc().path, path);
    assert_eq!(DrawingSheet::parse(&std::fs::read_to_string(&path).unwrap()).unwrap().items.len(), empty, "the file holds the empty sheet");
}
