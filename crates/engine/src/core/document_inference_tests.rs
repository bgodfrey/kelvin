use std::path::PathBuf;

use serde_json::{Value, json};

use super::{Call, Engine};

const ROOT: &str = "aaaaaaaa-0000-4000-8000-0000000000ff";
const WIRE: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const LABEL: &str = "bbbbbbbb-0000-4000-8000-0000000000aa";

fn call(command: &str, args: Value) -> Call {
    Call { command: command.to_string(), args }
}

fn minimal_schematic(uuid: &str, extra: &str) -> String {
    format!("(kicad_sch (version 20260306) (generator \"eeschema\") (generator_version \"10.0\") (uuid \"{uuid}\") (paper \"A4\") (lib_symbols) {extra} (embedded_fonts no))\n")
}

fn one_schematic(name: &str) -> (PathBuf, Engine) {
    let dir = crate::test_ref::scratch(&format!("document-inference-{name}"));
    let file = dir.join("t.kicad_sch");
    std::fs::write(&file, minimal_schematic(ROOT, "")).unwrap();
    (dir, Engine::open(&file).unwrap())
}

fn three_schematics(name: &str) -> Engine {
    let (_dir, mut engine) = one_schematic(name);
    for sheet in ["a.kicad_sch", "b.kicad_sch"] {
        engine
            .apply_batch(&[call(
                "sheet.add",
                json!({ "document": "t.kicad_sch", "name": sheet.trim_end_matches(".kicad_sch"), "file": sheet, "at": [25_400_000, 25_400_000], "size": [25_400_000, 12_700_000] }),
            )])
            .unwrap();
    }
    engine
}

fn runs_without_document(engine: &mut Engine, command: &str, args: Value) {
    let applied = engine.apply_batch(&[call(command, args)]).unwrap_or_else(|error| panic!("{command} without document: {error}"));
    assert!(
        applied.output.iter().any(|value| value["document"] == "t.kicad_sch"),
        "{command} names the inferred document in its reply: {:?}",
        applied.output
    );
}

#[test]
fn a_command_without_document_runs_on_the_only_schematic() {
    let point = [25_400_000, 25_400_000];
    let segment = [[0, 0], [25_400_000, 0]];

    let (_dir, mut engine) = one_schematic("symbol-place");
    runs_without_document(&mut engine, "symbol.place", json!({ "lib_id": "Device:R", "at": point }));

    let (_dir, mut engine) = one_schematic("wire-add");
    runs_without_document(&mut engine, "wire.add", json!({ "points": segment }));

    let (_dir, mut engine) = one_schematic("bus-add");
    runs_without_document(&mut engine, "bus.add", json!({ "points": segment }));

    let (_dir, mut engine) = one_schematic("line-add");
    runs_without_document(&mut engine, "line.add", json!({ "points": segment }));

    let (_dir, mut engine) = one_schematic("junction-add");
    runs_without_document(&mut engine, "junction.add", json!({ "at": point }));

    let (_dir, mut engine) = one_schematic("sheet-add");
    runs_without_document(
        &mut engine,
        "sheet.add",
        json!({ "name": "Sub", "file": "sub.kicad_sch", "at": point, "size": [25_400_000, 12_700_000] }),
    );

    let (_dir, mut engine) = one_schematic("bus-entry-add");
    runs_without_document(&mut engine, "bus_entry.add", json!({ "at": point }));

    let (_dir, mut engine) = one_schematic("text-add");
    runs_without_document(&mut engine, "text.add", json!({ "text": "hello", "at": point }));

    let (_dir, mut engine) = one_schematic("text-box-add");
    runs_without_document(&mut engine, "text_box.add", json!({ "text": "hello", "start": point, "end": [76_200_000, 50_800_000] }));

    let (_dir, mut engine) = one_schematic("shape-add");
    runs_without_document(&mut engine, "shape.add", json!({ "kind": "circle", "points": [point, [50_800_000, 25_400_000]] }));

    let (_dir, mut engine) = one_schematic("table-add");
    runs_without_document(&mut engine, "table.add", json!({ "start": point, "end": [127_000_000, 76_200_000] }));

    let (_dir, mut engine) = one_schematic("rule-area-add");
    runs_without_document(&mut engine, "rule_area.add", json!({ "points": [[0, 0], [25_400_000, 0], [25_400_000, 25_400_000]] }));

    let (dir, mut engine) = one_schematic("image-add");
    std::fs::write(dir.join("i.png"), crate::core::pcb_image_tests::png_header(2, 1)).unwrap();
    runs_without_document(&mut engine, "image.add", json!({ "file": "i.png", "at": point }));

    let (dir, mut engine) = one_schematic("graphics-import");
    std::fs::write(
        dir.join("two.svg"),
        "<svg width=\"20mm\" height=\"10mm\" viewBox=\"0 0 20 10\"><rect x=\"2\" y=\"2\" width=\"4\" height=\"4\" fill=\"#ff0000\"/></svg>",
    )
    .unwrap();
    runs_without_document(&mut engine, "graphics.import", json!({ "file": "two.svg" }));

    let (dir, mut engine) = one_schematic("sheet-import");
    std::fs::write(
        dir.join("imp.kicad_sch"),
        minimal_schematic(
            "cccccccc-0000-4000-8000-0000000000ff",
            &format!("(wire (pts (xy 0 0) (xy 100 0)) (stroke (width 0) (type default)) (uuid \"{WIRE}\"))"),
        ),
    )
    .unwrap();
    runs_without_document(&mut engine, "sheet.import", json!({ "file": "imp.kicad_sch" }));

    let (dir, mut engine) = one_schematic("sheet-add-from-file");
    std::fs::write(dir.join("src.kicad_sch"), minimal_schematic("cccccccc-0000-4000-8000-0000000000ff", "")).unwrap();
    runs_without_document(
        &mut engine,
        "sheet.add_from_file",
        json!({ "source": "src.kicad_sch", "file": "fromfile.kicad_sch", "at": point, "size": [25_400_000, 12_700_000] }),
    );

    let (_dir, mut engine) = one_schematic("sheet-save-copy");
    runs_without_document(&mut engine, "sheet.save_copy", json!({ "path": "copyout.kicad_sch" }));

    let (_dir, mut engine) = one_schematic("item-add");
    runs_without_document(
        &mut engine,
        "item.add",
        json!({ "text": format!("(wire (pts (xy 0 0) (xy 100 0)) (stroke (width 0) (type default)) (uuid \"{WIRE}\"))") }),
    );

    let (_dir, mut engine) = one_schematic("clipboard-paste");
    runs_without_document(&mut engine, "clipboard.paste", json!({ "text": "Hello (world" }));
}

#[test]
fn issue_39_a_label_or_no_connect_at_a_point_runs_on_the_only_schematic() {
    let point = [25_400_000, 25_400_000];

    let (_dir, mut engine) = one_schematic("label-add");
    runs_without_document(&mut engine, "label.add", json!({ "text": "CANH", "at": point }));

    let (_dir, mut engine) = one_schematic("no-connect-add");
    runs_without_document(&mut engine, "no_connect.add", json!({ "at": point }));

    let mut engine = three_schematics("label-add-refusal");
    let refused = engine.apply_batch(&[call("label.add", json!({ "text": "CANH", "at": point }))]).unwrap_err().to_string();
    assert!(refused.contains("3 schematic documents") && refused.contains("b.kicad_sch"), "{refused}");
}

#[test]
fn queries_without_document_run_on_the_only_schematic() {
    let (_dir, mut engine) = one_schematic("queries");
    engine
        .apply_batch(&[call(
            "item.add",
            json!({ "document": "t.kicad_sch", "text": format!("(wire (pts (xy 0 0) (xy 100 0)) (stroke (width 0) (type default)) (uuid \"{WIRE}\"))") }),
        )])
        .unwrap();

    let grid = engine.query("grid.snap", &json!({ "at": [25_400_000, 25_400_000] })).unwrap();
    assert_eq!(grid["document"], "t.kicad_sch");
    let terminal = engine.query("terminal.point", &json!({ "at": [0, 0], "layer": "wire" })).unwrap();
    assert_eq!(terminal["document"], "t.kicad_sch");
    let label = engine.query("schematic.wire_label_name", &json!({ "at": [5000, 0] })).unwrap();
    assert_eq!(label["document"], "t.kicad_sch");
    let items = engine.query("items", &json!({})).unwrap();
    assert_eq!(items["document"], "t.kicad_sch");
}

#[test]
fn design_block_commands_run_without_document_on_the_only_document() {
    let dir = crate::test_ref::scratch("document-inference-blocks");
    std::fs::write(dir.join("p.kicad_pro"), "{}\n").unwrap();
    std::fs::write(dir.join("p.kicad_sch"), minimal_schematic(ROOT, "")).unwrap();
    let mut engine = Engine::open(&dir.join("p.kicad_pro")).unwrap();
    engine.apply_batch(&[call("design_block.create_library", json!({ "path": "Blocks.kicad_blocks", "description": "test" }))]).unwrap();
    engine
        .apply_batch(&[call("symbol.place", json!({ "document": "p.kicad_sch", "lib_id": "Device:R", "at": [25_400_000, 25_400_000], "id": "dddddddd-0000-4000-8000-000000000001" }))])
        .unwrap();
    engine
        .apply_batch(&[call("design_block.save_selection", json!({ "ids": ["dddddddd-0000-4000-8000-000000000001"], "library": "Blocks", "name": "divider" }))])
        .unwrap();

    let placed = engine
        .apply_batch(&[call("design_block.place", json!({ "block": "Blocks:divider", "at": [76_200_000, 25_400_000] }))])
        .unwrap();
    assert!(placed.output.iter().any(|value| value["document"] == "p.kicad_sch"), "{:?}", placed.output);
    let sheet = engine
        .apply_batch(&[call(
            "design_block.place_as_sheet",
            json!({ "block": "Blocks:divider", "at": [25_400_000, 76_200_000], "size": [25_400_000, 12_700_000] }),
        )])
        .unwrap();
    assert!(sheet.output.iter().any(|value| value["document"] == "p.kicad_sch"), "{:?}", sheet.output);
}

#[test]
fn with_three_schematics_the_refusal_lists_them_by_name() {
    let mut engine = three_schematics("refusal");
    let refused = engine.apply_batch(&[call("wire.add", json!({ "points": [[0, 0], [25_400_000, 0]] }))]).unwrap_err();
    let text = refused.to_string();
    for expected in ["3 schematic documents", "t.kicad_sch", "a.kicad_sch", "b.kicad_sch", "give one"] {
        assert!(text.contains(expected), "{text} names {expected:?}");
    }
}

#[test]
fn a_wrong_document_is_still_an_error() {
    let (_dir, mut engine) = one_schematic("wrong-document");
    let refused = engine
        .apply_batch(&[call("wire.add", json!({ "document": "nope.kicad_sch", "points": [[0, 0], [25_400_000, 0]] }))])
        .unwrap_err();
    assert!(refused.to_string().contains("nope.kicad_sch"), "{refused}");
}

#[test]
fn an_item_names_its_schematic_document() {
    let mut engine = three_schematics("item-names");
    engine
        .apply_batch(&[call(
            "sheet.add",
            json!({ "document": "t.kicad_sch", "name": "Sub", "file": "sub.kicad_sch", "at": [76_200_000, 25_400_000], "size": [25_400_000, 12_700_000] }),
        )])
        .unwrap();
    engine
        .apply_batch(&[call("label.add", json!({ "document": "sub.kicad_sch", "text": "NET1", "at": [25_400_000, 25_400_000], "id": LABEL }))])
        .unwrap();

    let applied = engine
        .apply_batch(&[call("schematic.replace", json!({ "find": "NET1", "replace": "NET2", "item": LABEL }))])
        .unwrap();
    assert!(applied.output.iter().any(|value| value["document"] == "sub.kicad_sch"), "{:?}", applied.output);
    let items = engine.query("items", &json!({ "document": "sub.kicad_sch" })).unwrap();
    assert!(items["items"].as_array().unwrap().iter().any(|item| item["label"] == "NET2"), "{items}");
}

const ZONE: &str = "eeeeeeee-0000-4000-8000-000000000070";
const TEXT: &str = "eeeeeeee-0000-4000-8000-000000000074";
const PART: &str = "eeeeeeee-0000-4000-8000-000000000075";
const SYMBOL: &str = "eeeeeeee-0000-4000-8000-000000000071";

fn board_and_schematic(name: &str) -> Engine {
    let dir = crate::test_ref::scratch(&format!("document-inference-{name}"));
    let font = "(effects (font (size 1.27 1.27)))";
    let symbol = format!(
        "(symbol (lib_id \"Device:R\") (at 50.8 50.8 0) (unit 1) (uuid \"{SYMBOL}\") \
         (property \"Reference\" \"R1\" (at 53.34 50.8 90) {font}) (property \"Value\" \"10k\" (at 50.8 50.8 90) {font}))"
    );
    let board = format!(
        "(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") \
         (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)) (net 0 \"\") (net 1 \"GND\") \
         (footprint \"R\" (layer \"F.Cu\") (uuid \"{PART}\") (at 110 110) (property \"Reference\" \"R1\" (at 0 0 0) (layer \"F.Cu\") {font})) \
         (gr_text \"REV\" (at 100 100) (layer \"F.Cu\") (uuid \"{TEXT}\") {font}) \
         (zone (net \"GND\") (layer \"F.Cu\") (uuid \"{ZONE}\") (hatch edge 0.5) (connect_pads (clearance 0.5)) (min_thickness 0.25) \
         (polygon (pts (xy 0 0) (xy 10 0) (xy 10 10) (xy 0 10)))))\n"
    );
    std::fs::write(dir.join("p.kicad_pro"), "{}\n").unwrap();
    std::fs::write(dir.join("p.kicad_sch"), minimal_schematic(ROOT, &symbol)).unwrap();
    std::fs::write(dir.join("p.kicad_pcb"), board).unwrap();
    Engine::open(&dir.join("p.kicad_pro")).unwrap()
}

fn listed(engine: &Engine, args: Value) -> Value {
    let args = engine.ax().resolve_query("items", &args).unwrap();
    engine.query("items", &args).unwrap()
}

fn found(reply: &Value) -> (&str, Vec<&str>) {
    (reply["document"].as_str().unwrap(), reply["items"].as_array().unwrap().iter().map(|item| item["id"].as_str().unwrap()).collect())
}

#[test]
fn a_unique_id_or_a_one_sided_kind_names_the_document_of_the_items_query() {
    let engine = board_and_schematic("by-id");
    assert_eq!(found(&listed(&engine, json!({ "id": ZONE }))), ("p.kicad_pcb", vec![ZONE]));
    assert_eq!(found(&listed(&engine, json!({ "ids": [SYMBOL] }))), ("p.kicad_sch", vec![SYMBOL]));
    assert_eq!(found(&listed(&engine, json!({ "kind": "zone" }))), ("p.kicad_pcb", vec![ZONE]));
    assert_eq!(found(&listed(&engine, json!({ "kind": "gr_text" }))), ("p.kicad_pcb", vec![TEXT]));
    assert_eq!(found(&listed(&engine, json!({ "kind": "symbol" }))), ("p.kicad_sch", vec![SYMBOL]));
}

#[test]
fn an_explicit_document_scopes_a_name_that_both_editors_hold() {
    let engine = board_and_schematic("scoped-name");
    assert_eq!(found(&listed(&engine, json!({ "document": "p.kicad_sch", "ids": ["R1"] }))), ("p.kicad_sch", vec![SYMBOL]));
    assert_eq!(found(&listed(&engine, json!({ "document": "p.kicad_pcb", "ids": ["R1"] }))), ("p.kicad_pcb", vec![PART]));
}

#[test]
fn the_items_query_refuses_what_it_cannot_place_and_says_where_the_items_are() {
    let engine = board_and_schematic("refused");
    let refused = |args: Value| engine.query("items", &args).unwrap_err().to_string();
    let apart = refused(json!({ "ids": [ZONE, SYMBOL] }));
    assert!(apart.contains(&format!("p.kicad_pcb has {ZONE}")) && apart.contains(&format!("p.kicad_sch has {SYMBOL}")), "{apart}");
    let outside = refused(json!({ "document": "p.kicad_sch", "ids": [ZONE] }));
    assert!(outside.contains("it is in p.kicad_pcb"), "{outside}");
    let either = refused(json!({ "kind": "arc" }));
    assert!(either.contains("p.kicad_sch") && either.contains("p.kicad_pcb"), "{either}");
    let gone = refused(json!({ "ids": [WIRE] }));
    assert!(gone.contains("no longer in the design"), "{gone}");
}

#[test]
fn an_id_that_two_sheets_hold_is_refused_until_a_document_is_given() {
    let dir = crate::test_ref::scratch("document-inference-shared-id");
    let sheet = |file: &str, uuid: &str, x: &str| {
        format!("(sheet (at {x} 25.4) (size 25.4 12.7) (uuid \"{uuid}\") (property \"Sheetname\" \"{file}\" (at 0 0 0)) (property \"Sheetfile\" \"{file}.kicad_sch\" (at 0 0 0)))")
    };
    let sheets = format!("{} {}", sheet("a", "cccccccc-0000-4000-8000-000000000001", "25.4"), sheet("b", "cccccccc-0000-4000-8000-000000000002", "76.2"));
    let wire = format!("(wire (pts (xy 0 0) (xy 100 0)) (stroke (width 0) (type default)) (uuid \"{WIRE}\"))");
    std::fs::write(dir.join("t.kicad_sch"), minimal_schematic(ROOT, &sheets)).unwrap();
    std::fs::write(dir.join("a.kicad_sch"), minimal_schematic("cccccccc-0000-4000-8000-0000000000aa", &wire)).unwrap();
    std::fs::write(dir.join("b.kicad_sch"), minimal_schematic("cccccccc-0000-4000-8000-0000000000bb", &wire)).unwrap();
    let engine = Engine::open(&dir.join("t.kicad_sch")).unwrap();

    for (query, args) in [("items", json!({ "ids": [WIRE] })), ("item.properties", json!({ "id": WIRE })), ("item", json!({ "id": WIRE }))] {
        let refused = engine.query(query, &args).unwrap_err().to_string();
        assert!(refused.contains("a.kicad_sch") && refused.contains("b.kicad_sch"), "{query}: {refused}");
    }
    assert_eq!(found(&listed(&engine, json!({ "document": "b.kicad_sch", "ids": [WIRE] }))), ("b.kicad_sch", vec![WIRE]));
}
