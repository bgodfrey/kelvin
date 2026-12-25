
use std::collections::BTreeSet;
use std::path::PathBuf;

use serde_json::json;

use crate::kiid::Kiid;

use super::sheet_fixture_tests::{open_sheet, write_sheet};
use super::*;

const WIRE_A: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const WIRE_B: &str = "aaaaaaaa-0000-4000-8000-000000000002";
const LABEL: &str = "aaaaaaaa-0000-4000-8000-000000000003";

fn scratch(name: &str) -> PathBuf {
    let dir = crate::test_ref::scratch(&format!("core-{name}"));
    let file = dir.join("t.kicad_sch");
    write_sheet(&file, "aaaaaaaa-0000-4000-8000-0000000000ff", "", "");
    file
}

fn call(command: &str, args: serde_json::Value) -> Call {
    Call { command: command.to_string(), args }
}

fn wire(id: &str, x: i32) -> String {
    format!("(wire (pts (xy {x} 0) (xy {x} 10)) (stroke (width 0) (type default)) (uuid \"{id}\"))")
}

fn engine(name: &str) -> Engine {
    let mut engine = Engine::open(&scratch(name)).unwrap();
    let text = format!(
        "{} {} (label \"N1\" (at 5 5 0) (effects (font (size 1.27 1.27))) (uuid \"{LABEL}\"))",
        wire(WIRE_A, 0),
        wire(WIRE_B, 20)
    );
    engine.apply_batch(&[call("item.add", json!({ "document": "t.kicad_sch", "text": text }))]).unwrap();
    engine
}

fn text(engine: &Engine) -> String {
    engine.design().render(engine.design().documents()[0])
}

#[test]
fn arguments_parse_once_and_errors_name_the_argument() {
    let defs = find_command("item.move").unwrap().args;
    let args = Args::parse(defs, &json!({ "ids": [WIRE_A], "dx": 1_270_000 })).unwrap();
    assert_eq!(args.ids("ids"), &[Kiid::parse(WIRE_A).unwrap()]);
    assert_eq!((args.int("dx"), args.int("dy")), (1_270_000, 0));

    let failure = |value| match Args::parse(defs, &value) {
        Err(CommandError::Argument { name, .. }) => name,
        other => panic!("{other:?}"),
    };
    assert_eq!(failure(json!({ "dx": 1 })), "ids");
    assert_eq!(failure(json!({ "ids": [WIRE_A], "dx": "1mm" })), "dx");
    assert_eq!(failure(json!({ "ids": ["not-a-uuid"] })), "ids");
    assert_eq!(failure(json!({ "ids": [] })), "ids");
    assert_eq!(failure(json!({ "ids": [WIRE_A], "angle": 90 })), "angle");
    assert_eq!(failure(json!([1, 2])), "args");

    let items = find_query("items").unwrap().args;
    assert!(Args::parse(items, &json!({ "document": "t.kicad_sch", "kind": "wire", "box": [0, 0, 10, 10] })).is_ok());
    assert!(matches!(Args::parse(items, &json!({ "document": "x", "kind": "pads" })), Err(CommandError::Argument { name, .. }) if name == "kind"));
    assert!(matches!(Args::parse(items, &json!({ "document": "x", "box": [0, 0, 10] })), Err(CommandError::Argument { name, .. }) if name == "box"));
}

#[test]
fn schemas_carry_types_requirements_defaults_and_values() {
    let schema = args::schema(find_command("item.move").unwrap().args);
    assert_eq!(schema["required"], json!(["ids"]));
    assert_eq!(schema["additionalProperties"], json!(false));
    assert_eq!(schema["properties"]["ids"]["type"], "array");
    assert_eq!(schema["properties"]["dx"], json!({ "type": "integer", "default": 0, "description": "The offset to the right, in nanometres." }));
    let items = args::schema(find_query("items").unwrap().args);
    assert_eq!(items["properties"]["kind"]["enum"][0], "symbol");
    assert_eq!(items["properties"]["box"]["minItems"], 4);
    assert_eq!(items["properties"]["limit"]["default"], 100);
}

#[test]
fn registry_rows_are_well_formed_and_name_real_kicad_actions() {
    let mut names = BTreeSet::new();
    for def in COMMANDS {
        let (noun, verb) = def.name.split_once('.').unwrap_or_else(|| panic!("{} is not noun.verb", def.name));
        assert!(!noun.is_empty() && !verb.is_empty() && !verb.contains('.'), "{}", def.name);
        assert!(def.description.ends_with('.'), "{}", def.name);
        for action in def.kicad_actions {
            assert!(crate::action::find_action(action).is_some(), "{} names unknown action {action}", def.name);
        }
        assert!(names.insert(def.name), "{} twice", def.name);
    }
    for def in QUERIES.iter().chain(VCS_QUERIES) {
        assert!(def.description.ends_with('.'), "{}", def.name);
        assert!(names.insert(def.name), "{} twice", def.name);
    }
    for def in VCS_COMMANDS {
        let (noun, verb) = def.name.split_once('.').unwrap_or_else(|| panic!("{} is not noun.verb", def.name));
        assert!(noun == "vcs" && !verb.is_empty() && !verb.contains('.'), "{}", def.name);
        assert!(def.description.ends_with('.'), "{}", def.name);
        assert!(names.insert(def.name), "{} twice", def.name);
    }
    let all_args = COMMANDS
        .iter()
        .flat_map(|def| def.args)
        .chain(QUERIES.iter().flat_map(|def| def.args))
        .chain(VCS_QUERIES.iter().flat_map(|def| def.args))
        .chain(VCS_COMMANDS.iter().flat_map(|def| def.args));
    for arg in all_args.filter(|arg| arg.default.is_some()) {
        assert!(Args::parse(std::slice::from_ref(arg), &json!({})).is_ok(), "the default of {} does not parse", arg.name);
    }
}

#[test]
fn a_batch_with_a_failing_call_changes_nothing() {
    let mut engine = engine("atomic");
    let before = text(&engine);
    let revision = engine.revision();
    let error = engine
        .apply_batch(&[
            call("item.move", json!({ "ids": [WIRE_A], "dx": 1_000_000 })),
            call("item.delete", json!({ "ids": [WIRE_B] })),
            call("item.delete", json!({ "ids": ["bbbbbbbb-0000-4000-8000-000000000000"] })),
        ])
        .unwrap_err();
    assert_eq!((error.index, error.command.as_str()), (2, "item.delete"));
    assert!(matches!(error.error, CommandError::UnknownItem(_)));
    assert_eq!(text(&engine), before);
    assert_eq!(engine.revision(), revision);
    assert!(engine.undo().is_some_and(|undone| undone.diff.removed.len() == 3));
    assert!(engine.undo().is_none());
}

#[test]
fn a_preview_returns_the_diff_of_the_apply_and_changes_nothing() {
    let mut engine = engine("preview");
    let before = text(&engine);
    let calls = [
        call("item.move", json!({ "ids": [WIRE_A], "dy": 2_540_000 })),
        call("item.delete", json!({ "ids": [WIRE_B] })),
        call("item.add", json!({ "document": "t.kicad_sch", "text": wire("aaaaaaaa-0000-4000-8000-000000000009", 40) })),
    ];
    let preview = engine.preview_batch(&calls).unwrap();
    assert_eq!(text(&engine), before);
    assert_eq!(preview.modified.iter().map(|change| change.id.as_str()).collect::<Vec<_>>(), [WIRE_A]);
    assert_eq!(preview.removed[0].id, WIRE_B);
    assert_eq!(preview.added[0].kind, "wire");
    let applied = engine.apply_batch(&calls).unwrap();
    assert_eq!(applied.diff, preview);
    assert_eq!(applied.description, "Move items, Delete items, Add items");
    assert_ne!(text(&engine), before);
}

#[test]
fn undo_and_redo_give_back_the_exact_text() {
    let mut engine = engine("undo");
    let states = [text(&engine)];
    let mut states = states.to_vec();
    for calls in [
        vec![call("item.move", json!({ "ids": [WIRE_A, LABEL], "dx": 1_270_000 }))],
        vec![call("item.delete", json!({ "ids": [WIRE_A] })), call("item.move", json!({ "ids": [WIRE_B], "dx": -100 }))],
        vec![call("item.replace", json!({ "id": WIRE_B, "text": wire(WIRE_B, 77) }))],
    ] {
        engine.apply_batch(&calls).unwrap();
        states.push(text(&engine));
    }
    for expected in states.iter().rev().skip(1) {
        engine.undo().unwrap();
        assert_eq!(&text(&engine), expected);
    }
    for expected in states.iter().skip(1) {
        engine.redo().unwrap();
        assert_eq!(&text(&engine), expected);
    }
    assert_eq!(engine.revision(), 1 + 3 + 3 + 3);
}

#[test]
fn commands_refuse_what_the_file_cannot_hold() {
    let mut engine = engine("refuse");
    let refuse = |engine: &mut Engine, command: &str, args| engine.apply_batch(&[call(command, args)]).unwrap_err().error;
    assert!(matches!(refuse(&mut engine, "item.add", json!({ "document": "t.kicad_sch", "text": wire(WIRE_A, 5) })), CommandError::DuplicateItem(_)));
    assert!(matches!(refuse(&mut engine, "item.move", json!({ "ids": [WIRE_A], "dx": 150 })), CommandError::Argument { .. }));
    assert!(matches!(refuse(&mut engine, "item.add", json!({ "document": "t.kicad_sch", "text": "(paper \"A3\")" })), CommandError::Text(_)));
    assert!(matches!(refuse(&mut engine, "item.add", json!({ "document": "nope.kicad_sch", "text": wire(WIRE_A, 5) })), CommandError::UnknownDocument(_)));
    assert!(matches!(refuse(&mut engine, "item.replace", json!({ "id": WIRE_A, "text": wire(WIRE_B, 5) })), CommandError::Argument { .. }));
    assert!(matches!(refuse(&mut engine, "noun.verb", json!({})), CommandError::UnknownCommand(_)));
}

const FOOTPRINT: &str = "bbbbbbbb-0000-4000-8000-000000000001";
const PAD: &str = "bbbbbbbb-0000-4000-8000-000000000002";
const TRACK: &str = "bbbbbbbb-0000-4000-8000-000000000003";

fn board(name: &str) -> Engine {
    let dir = crate::test_ref::scratch(&format!("core-{name}"));
    let file = dir.join("b.kicad_pcb");
    std::fs::write(&file, crate::pcb::write_board(&crate::pcb::board::Board::default())).unwrap();
    let mut engine = Engine::open(&file).unwrap();
    let property = |name: &str, value: &str, y: i32, id: &str| {
        format!("(property \"{name}\" \"{value}\" (at 0 {y} 0) (layer \"F.Fab\") (uuid \"{id}\") (effects (font (size 1 1) (thickness 0.15))))")
    };
    let text = format!(
        "(footprint \"R\" (layer \"F.Cu\") (uuid \"{FOOTPRINT}\") (at 10 10) {} {} \
         (pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (net \"N1\") (uuid \"{PAD}\")))",
        property("Reference", "R1", -2, "bbbbbbbb-0000-4000-8000-000000000004"),
        property("Value", "10k", 2, "bbbbbbbb-0000-4000-8000-000000000005"),
    );
    engine.apply_batch(&[call("item.add", json!({ "document": "b.kicad_pcb", "text": text }))]).unwrap();
    engine
}

#[test]
fn a_footprint_moves_with_its_pads_and_fields_and_its_pad_is_not_an_item() {
    let mut engine = board("footprint");
    let before = text(&engine);
    engine.apply_batch(&[call("item.move", json!({ "ids": [FOOTPRINT], "dx": 1_000_000, "dy": -500_000 }))]).unwrap();
    let footprint = &engine.design().pcb().footprints[0];
    assert_eq!((footprint.pos.x, footprint.pos.y), (11_000_000, 9_500_000));
    assert_eq!((footprint.pads[0].pos.x, footprint.pads[0].pos.y), (10_000_000, 9_500_000));
    assert_eq!(footprint.fields[0].text.base.pos.y, 7_500_000);
    let shown = engine.query("item", &json!({ "id": FOOTPRINT })).unwrap();
    assert_eq!(shown["kind"], "footprint");
    let shown = shown["text"].as_str().unwrap();
    assert!(shown.starts_with("(footprint \"R\"\n") && shown.contains("(at 11 9.5)") && shown.contains("(at -1 0)"), "{shown}");
    let indented: String = shown.lines().map(|line| format!("\t{line}\n")).collect();
    assert!(text(&engine).contains(&indented), "{indented}");
    let listed = engine.query("items", &json!({ "document": "b.kicad_pcb" })).unwrap();
    assert_eq!(listed["items"][0], json!({ "id": FOOTPRINT, "kind": "footprint", "x": 11_000_000, "y": 9_500_000, "label": "R1 10k" }));

    assert!(engine.apply_batch(&[call("item.delete", json!({ "ids": [PAD] }))]).is_err(), "a pad without free pads is refused, as in KiCad's DeleteItems");
    assert_eq!(engine.design().pcb().footprints[0].pads.len(), 1, "the pad stays");
    engine.undo().unwrap();
    assert_eq!(text(&engine), before);
}

#[test]
fn a_track_on_a_new_net_adds_the_net_and_undo_takes_it_away() {
    let mut engine = board("nets");
    let (before, nets) = (text(&engine), engine.design().pcb().nets.clone());
    let segment = format!("(segment (start 0 0) (end 5 0) (width 0.25) (layer \"F.Cu\") (net \"N9\") (uuid \"{TRACK}\"))");
    let added = engine.apply_batch(&[call("item.add", json!({ "document": "b.kicad_pcb", "text": segment }))]).unwrap();
    assert_eq!(added.diff.added[0].kind, "segment");
    assert_eq!(engine.design().pcb().nets, [nets.clone(), vec!["N9".to_string()]].concat());
    let shown = engine.query("item", &json!({ "id": TRACK })).unwrap();
    let indented: String = shown["text"].as_str().unwrap().lines().map(|line| format!("\t{line}\n")).collect();
    assert!(indented.contains("(net \"N9\")") && text(&engine).contains(&indented), "{indented}");
    engine.undo().unwrap();
    assert_eq!((text(&engine), engine.design().pcb().nets.clone()), (before, nets));
    let refused = engine.apply_batch(&[call("item.add", json!({ "document": "b.kicad_pcb", "text": "(net 3 \"N3\")" }))]).unwrap_err();
    assert!(matches!(refused.error, CommandError::Text(_)));
}

#[test]
fn queries_list_and_show_items() {
    let engine = engine("query");
    let listed = engine.query("items", &json!({ "document": "t.kicad_sch", "kind": "wire", "limit": 1 })).unwrap();
    assert_eq!((listed["total"].as_u64(), listed["items"].as_array().map(Vec::len)), (Some(2), Some(1)));
    assert_eq!(listed["items"][0]["x"], 0);
    let shown = engine.query("item", &json!({ "id": LABEL })).unwrap();
    assert_eq!(shown["kind"], "label");
    assert!(shown["text"].as_str().unwrap().starts_with("(label \"N1\"\n"));
    let summary = engine.query("summary", &json!({})).unwrap();
    assert_eq!(summary["documents"][0]["counts"]["wire"], 2);
    assert_eq!(summary["documents"][0]["modified"], true);
}

fn property<'a>(listed: &'a serde_json::Value, name: &str) -> &'a serde_json::Value {
    listed["properties"].as_array().unwrap().iter().find(|property| property["name"] == name).unwrap_or_else(|| panic!("no property {name}"))
}

#[test]
fn item_set_changes_one_property_through_a_commit_and_undo_restores_the_bytes() {
    let mut engine = engine("set");
    let before = text(&engine);
    let listed = engine.query("item.properties", &json!({ "id": LABEL })).unwrap();
    assert_eq!(listed["kind"], "label");
    let text_property = property(&listed, "Text");
    assert_eq!((text_property["value"].as_str(), text_property["writable"].as_bool()), (Some("N1"), Some(true)));
    let size = property(&listed, "Text Size");
    assert_eq!((size["unit"].as_str(), size["value"].as_i64()), (Some("nm"), Some(1_270_000)));
    engine.apply_batch(&[call("item.set", json!({ "id": LABEL, "property": "Text", "value": "N2" }))]).unwrap();
    assert!(text(&engine).contains("(label \"N2\"") && !text(&engine).contains("(label \"N1\""));
    engine.apply_batch(&[call("item.set", json!({ "id": LABEL, "property": "Text Size", "value": 2_540_000 }))]).unwrap();
    assert!(text(&engine).contains("(size 2.54 2.54)"));
    engine.undo().unwrap();
    engine.undo().unwrap();
    assert_eq!(text(&engine), before);
    engine.redo().unwrap();
    assert!(text(&engine).contains("(label \"N2\""));
}

#[test]
fn item_set_names_why_a_value_is_not_set() {
    let mut engine = engine("set-refused");
    let before = text(&engine);
    let mut refuse = |args: serde_json::Value| engine.apply_batch(&[call("item.set", args)]).unwrap_err().error;
    assert!(matches!(refuse(json!({ "id": LABEL, "property": "No Such Thing", "value": 1 })), CommandError::UnknownProperty(_)));
    assert!(matches!(refuse(json!({ "id": LABEL, "property": "Text Size", "value": 2_540_050 })), CommandError::Argument { .. }));
    assert!(matches!(refuse(json!({ "id": LABEL, "property": "Text", "value": 5 })), CommandError::Argument { .. }));
    assert!(matches!(refuse(json!({ "id": "bbbbbbbb-0000-4000-8000-000000000000", "property": "Text", "value": "x" })), CommandError::UnknownItem(_)));
    assert_eq!(text(&engine), before);
}

const FIELD: &str = "bbbbbbbb-0000-4000-8000-000000000004";

#[test]
fn item_set_reaches_a_pad_and_a_field_inside_a_footprint() {
    let mut engine = board("set-children");
    let before = text(&engine);
    let pad = engine.query("item.properties", &json!({ "id": PAD })).unwrap();
    assert_eq!((pad["kind"].as_str(), pad["holder"].as_str()), (Some("pad"), Some(FOOTPRINT)));
    assert_eq!(property(&pad, "Size X")["value"], 1_000_000);
    engine.apply_batch(&[call("item.set", json!({ "id": PAD, "property": "Size X", "value": 1_500_000 }))]).unwrap();
    assert!(text(&engine).contains("(size 1.5 1)"));
    engine.apply_batch(&[call("item.set", json!({ "id": FIELD, "property": "Text", "value": "R9" }))]).unwrap();
    assert!(text(&engine).contains("\"Reference\" \"R9\""));
    engine.undo().unwrap();
    engine.undo().unwrap();
    assert_eq!(text(&engine), before);
}

#[test]
fn a_footprint_component_class_adds_the_classes_of_the_project_rules_to_its_own() {
    let dir = crate::test_ref::scratch("core-component-class");
    let rule = r#"{"component_class": "Alpha", "conditions": {"REFERENCE": {"primary": "R1"}}, "conditions_operator": "ALL"}"#;
    std::fs::write(dir.join("c.kicad_pro"), format!(r#"{{"component_class_settings": {{"assignments": [{rule}]}}}}"#)).unwrap();
    let footprint = format!(
        "(footprint \"R\" (layer \"F.Cu\") (uuid \"{FOOTPRINT}\") (at 10 10) \
         (property \"Reference\" \"R1\" (at 0 -2 0) (layer \"F.Fab\") (uuid \"{FIELD}\") (effects (font (size 1 1) (thickness 0.15)))) \
         (component_classes (class \"Zed\")))"
    );
    let empty = crate::pcb::write_board(&crate::pcb::board::Board::default());
    let board = format!("{}{footprint})\n", empty.trim_end().strip_suffix(')').unwrap());
    std::fs::write(dir.join("c.kicad_pcb"), board).unwrap();
    let class = |file: &str| {
        let engine = Engine::open(&dir.join(file)).unwrap();
        property(&engine.query("item.properties", &json!({ "id": FOOTPRINT })).unwrap(), "Component Class")["value"].clone()
    };
    assert_eq!(class("c.kicad_pro"), "Alpha,Zed");
    std::fs::remove_file(dir.join("c.kicad_pro")).unwrap();
    assert_eq!(class("c.kicad_pcb"), "Zed");
}

#[test]
fn a_hierarchical_label_shape_goes_to_the_labels_of_the_same_text_and_undo_gives_it_back() {
    let mut engine = engine("set-shape");
    let label = |id: &str, y: i32| {
        format!("(hierarchical_label \"SIG\" (shape input) (at 1 {y} 0) (effects (font (size 1.27 1.27))) (uuid \"{id}\"))")
    };
    let (first, second) = ("aaaaaaaa-0000-4000-8000-000000000011", "aaaaaaaa-0000-4000-8000-000000000012");
    let added = format!("{} {}", label(first, 1), label(second, 3));
    engine.apply_batch(&[call("item.add", json!({ "document": "t.kicad_sch", "text": added }))]).unwrap();
    let before = text(&engine);
    engine.apply_batch(&[call("item.set", json!({ "id": first, "property": "Shape", "value": "Output" }))]).unwrap();
    assert_eq!(text(&engine).matches("(shape output)").count(), 2);
    engine.undo().unwrap();
    assert_eq!(text(&engine), before);
}

#[test]
fn a_save_after_an_edit_keeps_the_page_numbers_of_a_legacy_root() {
    let dir = crate::test_ref::scratch("core-legacy-root");
    let sheet = "aaaaaaaa-0000-4000-8000-000000000010";
    std::fs::write(
        dir.join("t.kicad_sch"),
        format!(
            "(kicad_sch (version 20210406) (generator eeschema) (uuid aaaaaaaa-0000-4000-8000-0000000000ff) (paper \"A4\") \
             (lib_symbols) (sheet (at 50.8 50.8) (size 20.32 10.16) (stroke (width 0) (type solid) (color 0 0 0 0)) \
             (fill (color 0 0 0 0.0000)) (uuid {sheet}) \
             (property \"Sheet name\" \"Sub\" (id 0) (at 50.8 50.0 0) (effects (font (size 1.27 1.27)) (justify left bottom))) \
             (property \"Sheet file\" \"sub.kicad_sch\" (id 1) (at 50.8 61.5 0) (effects (font (size 1.27 1.27)) (justify left top)))) \
             (sheet_instances (path \"/\" (page \"1\")) (path \"/{sheet}\" (page \"5\"))))\n"
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join("sub.kicad_sch"),
        "(kicad_sch (version 20210406) (generator eeschema) (uuid aaaaaaaa-0000-4000-8000-0000000000fe) (paper \"A4\") (lib_symbols))\n",
    )
    .unwrap();
    let pages = |engine: &Engine| -> Vec<String> { engine.design().schematic().hierarchy.iter().map(|path| path.page_number.clone()).collect() };
    let mut engine = Engine::open(&dir.join("t.kicad_sch")).unwrap();
    assert_eq!(pages(&engine), ["1", "5"]);
    engine.apply_batch(&[call("item.add", json!({ "document": "t.kicad_sch", "text": wire(WIRE_A, 0) }))]).unwrap();
    let written = engine.save().unwrap();
    assert_eq!(written.len(), 2);
    let reopened = Engine::open(&dir.join("t.kicad_sch")).unwrap();
    assert_eq!(pages(&reopened), ["1", "5"]);
    assert!(std::fs::read_to_string(dir.join("sub.kicad_sch")).unwrap().contains(&format!("(version {})", sch::SEXPR_SCHEMATIC_FILE_VERSION)));
}

#[test]
fn field_columns_add_rename_and_remove_the_fields_of_every_symbol() {
    let dir = crate::test_ref::scratch("core-field-columns");
    let font = "(effects (font (size 1.27 1.27)))";
    let mut engine = open_sheet(
        &dir.join("t.kicad_sch"),
        "aaaaaaaa-0000-4000-8000-0000000000ff",
        &format!("(symbol \"Device:R\" (exclude_from_sim no) (in_bom yes) (on_board yes) (property \"Reference\" \"R\" (at 0 0 0) {font}) (property \"Value\" \"R\" (at 0 0 0) {font}))"),
        &format!("(symbol (lib_id \"Device:R\") (at 50.8 50.8 0) (unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no) \
                  (uuid \"aaaaaaaa-0000-4000-8000-000000000020\") (property \"Reference\" \"R1\" (at 53.34 50.8 90) {font}) \
                  (property \"Value\" \"10k\" (at 50.8 50.8 90) {font}) (property \"MPN\" \"123\" (at 50.8 50.8 0) {font}) \
                  (instances (project \"t\" (path \"/aaaaaaaa-0000-4000-8000-0000000000ff\" (reference \"R1\") (unit 1)))))"),
    );
    let fields = |engine: &Engine| -> Vec<(String, String)> {
        let table = engine.query("symbol.fields", &json!({})).unwrap();
        let fields = table["rows"][0]["fields"].as_object().unwrap();
        fields
            .iter()
            .filter(|(name, _)| !["Reference", "Value", "Footprint", "Datasheet", "Description"].contains(&name.as_str()))
            .map(|(name, value)| (name.clone(), value.as_str().unwrap().to_string()))
            .collect()
    };
    let mut apply = |command: &str, args: serde_json::Value| engine.apply_batch(&[call(command, args)]).is_ok();
    assert!(!apply("symbol.add_field", json!({ "name": "value" })));
    assert!(!apply("symbol.add_field", json!({ "name": "MPN" })));
    assert!(!apply("symbol.rename_field", json!({ "from": "Value", "to": "Worth" })));
    assert!(apply("symbol.add_field", json!({ "name": "Fuzz" })));
    assert!(apply("symbol.rename_field", json!({ "from": "MPN", "to": "PartNo" })));
    assert_eq!(fields(&engine), [("Fuzz".to_string(), String::new()), ("PartNo".to_string(), "123".to_string())]);
    let mut apply = |command: &str, args: serde_json::Value| engine.apply_batch(&[call(command, args)]).is_ok();
    assert!(apply("symbol.rename_field", json!({ "from": "Fuzz", "to": "Gone" })));
    assert!(apply("symbol.remove_field", json!({ "name": "PartNo" })));
    assert!(!apply("symbol.remove_field", json!({ "name": "PartNo" })));
    assert!(fields(&engine).is_empty());
}

#[test]
fn a_query_with_an_optional_argument_left_out_answers_and_does_not_panic() {
    let engine = engine("optional-args");
    let error = engine.query("schematic.item_name", &json!({})).unwrap_err();
    assert!(matches!(&error, CommandError::Argument { name, .. } if name == "id"), "{error:?}");
    let drop = engine.query("sheet.drop_target", &json!({ "ids": [WIRE_A], "dx": 0, "dy": 0, "x": 0, "y": 0 })).unwrap();
    assert_eq!(drop["sheet"], serde_json::Value::Null);
}
