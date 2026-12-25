use std::path::PathBuf;

use serde_json::{Value, json};

use super::super::{Call, Engine};
use crate::sch::lib_symbol::{LibItem, PinOrientation};

pub(super) fn project(name: &str) -> PathBuf {
    let dir = crate::test_ref::scratch(&format!("symbol-edit-{name}"));
    std::fs::write(dir.join("t.kicad_pro"), "{\n  \"meta\": {\n    \"filename\": \"t.kicad_pro\",\n    \"version\": 3\n  }\n}\n").unwrap();
    std::fs::write(
        dir.join("sym-lib-table"),
        "(sym_lib_table\n  (version 7)\n  (lib (name \"Lib\")(type \"KiCad\")(uri \"${KIPRJMOD}/Lib.kicad_sym\")(options \"\")(descr \"\"))\n)\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("Lib.kicad_sym"),
        "(kicad_symbol_lib\n\t(version 20251024)\n\t(generator \"kicad_symbol_editor\")\n\t(generator_version \"10.0\")\n)\n",
    )
    .unwrap();
    dir.join("t.kicad_pro")
}

fn call(command: &str, args: Value) -> Call {
    Call { command: command.to_string(), args }
}

fn apply(engine: &mut Engine, command: &str, args: Value) {
    if let Err(error) = engine.apply_batch(&[call(command, args)]) {
        panic!("{command}: {error}");
    }
}

fn lib_text(engine: &Engine) -> String {
    let design = engine.design();
    design.render(design.library("Lib").expect("the library is open"))
}

fn items(engine: &Engine, symbol: &str) -> Value {
    engine.query("lib_symbol.items", &json!({ "library": "Lib", "symbol": symbol })).unwrap()
}

fn new_symbol(engine: &mut Engine, name: &str, units: i64) {
    apply(engine, "lib_symbol.create", json!({ "library": "Lib", "name": name, "unit_count": units, "units_interchangeable": true }));
}

#[test]
fn a_new_symbol_with_pins_saves_and_undo_gives_back_the_file() {
    let path = project("new");
    let mut engine = Engine::open(&path).unwrap();
    let before = std::fs::read_to_string(path.with_file_name("Lib.kicad_sym")).unwrap();
    new_symbol(&mut engine, "R 1", 1);
    apply(&mut engine, "lib_shape.add", json!({ "library": "Lib", "symbol": "R_1", "kind": "rectangle", "points": [[-254000, -508000], [254000, 508000]] }));
    apply(&mut engine, "lib_pin.add", json!({ "library": "Lib", "symbol": "R_1", "at": [0, 1270000], "number": "1", "orientation": "up", "type": "passive" }));
    apply(&mut engine, "lib_pin.add", json!({ "library": "Lib", "symbol": "R_1", "at": [0, -1270000], "number": "2", "orientation": "down", "type": "passive" }));
    let listed = items(&engine, "R_1");
    assert_eq!(listed["items"].as_array().unwrap().len(), 3);
    let saved = engine.save().unwrap();
    assert_eq!(saved, vec![path.with_file_name("Lib.kicad_sym")]);
    let text = std::fs::read_to_string(&saved[0]).unwrap();
    assert!(text.contains("(symbol \"R_1\""), "{text}");
    assert!(text.contains("(symbol \"R_1_1_1\""), "{text}");
    assert!(text.contains("(symbol \"R_1_0_1\""), "{text}");
    let reread = Engine::open(&path).unwrap();
    assert_eq!(crate::richio::text_mode(&crate::sch::write_symbol_lib(&reread.design().library_view("Lib").unwrap())), text);
    while engine.undo().is_some() {}
    assert_eq!(lib_text(&engine), before);
}

#[test]
fn synchronized_pins_reach_every_unit_and_a_delete_takes_them_again() {
    let mut engine = Engine::open(&project("sync")).unwrap();
    new_symbol(&mut engine, "U", 3);
    apply(&mut engine, "lib_pin.add", json!({ "library": "Lib", "symbol": "U", "at": [0, 0], "number": "1", "name": "A" }));
    let listed = items(&engine, "U");
    let pins = listed["items"].as_array().unwrap();
    let numbers: Vec<&str> = pins.iter().map(|pin| pin["number"].as_str().unwrap()).collect();
    assert_eq!(numbers, ["1-UB", "1-UC", "1"]);
    let id = pins[2]["id"].as_str().unwrap();
    apply(&mut engine, "lib_pin.set", json!({ "library": "Lib", "symbol": "U", "id": id, "orientation": "left", "length": 5080000 }));
    let design = engine.design();
    let lib = design.lib(design.library("Lib").unwrap());
    for item in &lib.symbol("U").unwrap().items {
        let LibItem::Pin(pin) = item else { continue };
        assert_eq!(pin.orientation, PinOrientation::Left);
        assert_eq!(pin.length, 50800);
    }
    apply(&mut engine, "lib_item.delete", json!({ "library": "Lib", "symbol": "U", "ids": [id] }));
    assert!(items(&engine, "U")["items"].as_array().unwrap().is_empty());
}

#[test]
fn rename_duplicate_and_delete_follow_the_derived_symbols() {
    let mut engine = Engine::open(&project("derive")).unwrap();
    new_symbol(&mut engine, "Base", 1);
    apply(&mut engine, "lib_symbol.create", json!({ "library": "Lib", "name": "Child", "parent": "Base" }));
    apply(&mut engine, "lib_symbol.rename", json!({ "library": "Lib", "symbol": "Base", "new_name": "Root" }));
    let text = lib_text(&engine);
    assert!(text.contains("(extends \"Root\")"), "{text}");
    apply(&mut engine, "lib_symbol.duplicate", json!({ "library": "Lib", "symbol": "Child" }));
    assert!(lib_text(&engine).contains("(symbol \"Child_1\""));
    let refused = engine.apply_batch(&[call("lib_symbol.create", json!({ "library": "Lib", "name": "root" }))]);
    assert!(refused.is_err());
    apply(&mut engine, "lib_symbol.delete", json!({ "library": "Lib", "symbol": "Root" }));
    let design = engine.design();
    assert!(design.lib(design.library("Lib").unwrap()).symbols.is_empty());
}

#[test]
fn a_pasted_symbol_takes_a_free_name_and_flatten_removes_the_parent() {
    let mut engine = Engine::open(&project("paste")).unwrap();
    new_symbol(&mut engine, "Base", 1);
    apply(&mut engine, "lib_pin.add", json!({ "library": "Lib", "symbol": "Base", "at": [0, 0], "number": "1" }));
    apply(&mut engine, "lib_symbol.create", json!({ "library": "Lib", "name": "Child", "parent": "Base" }));
    let copied = engine.query("lib_symbol.text", &json!({ "library": "Lib", "symbol": "Child" })).unwrap();
    apply(&mut engine, "lib_symbol.add", json!({ "library": "Lib", "text": copied["text"] }));
    apply(&mut engine, "lib_symbol.flatten", json!({ "library": "Lib", "symbol": "Child" }));
    let design = engine.design();
    let lib = design.lib(design.library("Lib").unwrap());
    let pasted = lib.symbol("Child_1").unwrap();
    assert!(!pasted.is_derived);
    assert_eq!(pasted.items.len(), 1);
    assert!(!lib.symbol("Child").unwrap().is_derived);
}

#[test]
fn a_new_library_is_written_with_its_table_row_at_the_save() {
    let path = project("create");
    let mut engine = Engine::open(&path).unwrap();
    apply(&mut engine, "symbol_library.create", json!({ "path": "libs/New.kicad_sym" }));
    std::fs::create_dir_all(path.with_file_name("libs")).unwrap();
    apply(&mut engine, "lib_symbol.create", json!({ "library": "New", "name": "X" }));
    engine.save().unwrap();
    assert!(path.with_file_name("libs").join("New.kicad_sym").is_file());
    let table = std::fs::read_to_string(path.with_file_name("sym-lib-table")).unwrap();
    assert!(table.contains("(name \"New\")") && table.contains("${KIPRJMOD}/libs/New.kicad_sym"), "{table}");
    let reopened = Engine::open(&path).unwrap();
    assert!(reopened.query("lib_symbol.items", &json!({ "library": "New", "symbol": "X" })).is_ok());
}

#[test]
fn rotate_and_mirror_turn_pins_about_the_half_grid_centre() {
    let mut engine = Engine::open(&project("turn")).unwrap();
    new_symbol(&mut engine, "U", 1);
    apply(&mut engine, "lib_pin.add", json!({ "library": "Lib", "symbol": "U", "at": [-2540000, 0], "number": "1" }));
    apply(&mut engine, "lib_pin.add", json!({ "library": "Lib", "symbol": "U", "at": [2540000, 0], "number": "2", "orientation": "left" }));
    let listed = items(&engine, "U");
    let ids: Vec<Value> = listed["items"].as_array().unwrap().iter().map(|item| item["id"].clone()).collect();
    apply(&mut engine, "lib_item.rotate", json!({ "library": "Lib", "symbol": "U", "ids": ids }));
    let after = items(&engine, "U");
    assert_eq!(after["items"][0]["orientation"], "up");
    assert_eq!(after["items"][1]["orientation"], "down");
    assert_eq!(after["items"][0]["at"][0], after["items"][1]["at"][0]);
    apply(&mut engine, "lib_item.mirror", json!({ "library": "Lib", "symbol": "U", "ids": [ids[0]], "flip": "top_bottom" }));
    assert_eq!(items(&engine, "U")["items"][0]["orientation"], "down");
    assert_eq!(items(&engine, "U")["items"][0]["at"], after["items"][0]["at"]);
}

fn refused(engine: &mut Engine, command: &str, args: Value) -> String {
    match engine.apply_batch(&[call(command, args)]) {
        Ok(_) => panic!("{command} was not refused"),
        Err(error) => error.to_string(),
    }
}

fn kinds(engine: &Engine, symbol: &str) -> Vec<(String, i64, i64)> {
    let listed = items(engine, symbol);
    let mut found: Vec<(String, i64, i64)> = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| (item["kind"].as_str().unwrap().to_string(), item["unit"].as_i64().unwrap(), item["body_style"].as_i64().unwrap()))
        .collect();
    found.sort();
    found
}

#[test]
fn symbol_properties_add_and_remove_units_and_body_styles() {
    let mut engine = Engine::open(&project("props")).unwrap();
    apply(&mut engine, "lib_symbol.create", json!({ "library": "Lib", "name": "U" }));
    apply(&mut engine, "lib_shape.add", json!({ "library": "Lib", "symbol": "U", "kind": "rectangle", "points": [[-254000, -508000], [254000, 508000]] }));
    apply(&mut engine, "lib_pin.add", json!({ "library": "Lib", "symbol": "U", "at": [0, 0], "number": "1" }));
    let set = |engine: &mut Engine, args: Value| {
        let mut args = args;
        args["library"] = json!("Lib");
        args["symbol"] = json!("U");
        apply(engine, "lib_symbol.set_properties", args);
    };
    let unit_names = json!({ "library": "Lib", "symbol": "U", "unit_count": 2, "unit_names": ["B", ""] });
    assert!(refused(&mut engine, "lib_symbol.set_properties", unit_names).contains("The unit name 'B' is already in use."));
    set(&mut engine, json!({ "unit_count": 2, "units_interchangeable": false, "unit_names": ["", "PWR"], "body_styles": "demorgan" }));
    let row = |kind: &str, unit: i64, body_style: i64| (kind.to_string(), unit, body_style);
    assert_eq!(kinds(&engine, "U"), [row("pin", 1, 1), row("pin", 1, 2), row("pin", 2, 1), row("pin", 2, 2), row("shape", 0, 1)]);
    let text = lib_text(&engine);
    assert!(text.contains("(body_styles demorgan)") && text.contains("(unit_name \"PWR\")"), "{text}");
    set(&mut engine, json!({ "body_styles": "single" }));
    assert_eq!(kinds(&engine, "U"), [row("pin", 1, 1), row("pin", 2, 1), row("shape", 0, 1)]);
    let custom = json!({ "library": "Lib", "symbol": "U", "body_styles": "custom", "body_style_names": ["One", ""] });
    assert!(refused(&mut engine, "lib_symbol.set_properties", custom).contains("at least 2 entries"));
    set(&mut engine, json!({ "body_styles": "custom", "body_style_names": ["One", "Two"], "unit_count": 1 }));
    assert_eq!(kinds(&engine, "U"), [row("pin", 1, 1), row("pin", 1, 2), row("shape", 0, 1), row("shape", 0, 2)]);
    let jumpers = json!({ "library": "Lib", "symbol": "U", "jumper_pin_groups": ["1, 7"] });
    assert!(refused(&mut engine, "lib_symbol.set_properties", jumpers).contains("Pin '7' in jumper pin group 1 does not exist"));
    set(&mut engine, json!({ "power": "global", "pin_names_inside": true, "pin_name_offset": 0 }));
    let design = engine.design();
    let symbol = design.lib(design.library("Lib").unwrap()).symbol("U").unwrap().clone();
    assert_eq!(symbol.field(crate::sch::field::FieldId::Value).unwrap().text.text, "U");
    assert_eq!(symbol.pin_name_offset, 20);
    assert_eq!(symbol.body_style_names, ["One", "Two"]);
    assert!(!symbol.units_locked);
}

#[test]
fn symbol_fields_are_added_renamed_removed_and_derived_symbols_inherit_unchanged_ones() {
    let mut engine = Engine::open(&project("fields")).unwrap();
    apply(&mut engine, "lib_symbol.create", json!({ "library": "Lib", "name": "Base" }));
    let field = |symbol: &str, args: Value| {
        let mut args = args;
        args["library"] = json!("Lib");
        args["symbol"] = json!(symbol);
        args
    };
    assert!(refused(&mut engine, "lib_field.set", field("Base", json!({ "field": "Reference", "text": "12" }))).contains("start with a letter"));
    apply(&mut engine, "lib_field.set", field("Base", json!({ "field": "MPN", "text": "A1" })));
    apply(&mut engine, "lib_field.set", field("Base", json!({ "field": "Temp", "text": "x" })));
    apply(&mut engine, "lib_field.set", field("Base", json!({ "field": "Temp", "name": "Tolerance" })));
    assert!(refused(&mut engine, "lib_field.remove", field("Base", json!({ "field": "Value" }))).contains("The first 5 fields are mandatory."));
    apply(&mut engine, "lib_field.remove", field("Base", json!({ "field": "MPN" })));
    let names = |engine: &Engine, symbol: &str| -> Vec<String> {
        items(engine, symbol)["fields"].as_array().unwrap().iter().map(|field| field["name"].as_str().unwrap().to_string()).collect()
    };
    assert_eq!(names(&engine, "Base"), ["Reference", "Value", "Footprint", "Datasheet", "Description", "Tolerance"]);
    apply(&mut engine, "lib_symbol.create", json!({ "library": "Lib", "name": "Child", "parent": "Base" }));
    apply(&mut engine, "lib_field.set", field("Child", json!({ "field": "Tolerance", "visible": false })));
    let own = |engine: &Engine| -> usize {
        let design = engine.design();
        design.lib(design.library("Lib").unwrap()).symbol("Child").unwrap().fields.len()
    };
    assert_eq!(own(&engine), 5);
    apply(&mut engine, "lib_field.set", field("Child", json!({ "field": "Tolerance", "text": "5%" })));
    assert_eq!(own(&engine), 6);
    assert!(refused(&mut engine, "lib_symbol.set_properties", field("Child", json!({ "unit_count": 2 }))).contains("derives from Base"));
    apply(&mut engine, "lib_symbol.create", json!({ "library": "Lib", "name": "Other" }));
    apply(&mut engine, "lib_symbol.set_properties", field("Child", json!({ "parent": "Other" })));
    assert!(lib_text(&engine).contains("(extends \"Other\")"));
}

#[test]
fn update_fields_takes_the_parent_fields_and_removes_extra_ones_on_request() {
    let mut engine = Engine::open(&project("update")).unwrap();
    apply(&mut engine, "lib_symbol.create", json!({ "library": "Lib", "name": "Base" }));
    let on = |symbol: &str, args: Value| {
        let mut args = args;
        args["library"] = json!("Lib");
        args["symbol"] = json!(symbol);
        args
    };
    apply(&mut engine, "lib_field.set", on("Base", json!({ "field": "MPN", "text": "A1", "visible": true, "at": [254000, 0] })));
    apply(&mut engine, "lib_field.set", on("Base", json!({ "field": "Tolerance", "text": "5%" })));
    apply(&mut engine, "lib_symbol.create", json!({ "library": "Lib", "name": "Child", "parent": "Base" }));
    apply(&mut engine, "lib_field.set", on("Child", json!({ "field": "MPN", "text": "B2" })));
    apply(&mut engine, "lib_field.set", on("Child", json!({ "field": "Extra", "text": "e" })));
    assert!(refused(&mut engine, "lib_symbol.update_fields", on("Base", json!({}))).contains("no parent"));
    apply(&mut engine, "lib_symbol.update_fields", on("Child", json!({ "fields": ["MPN", "Tolerance", "Extra"] })));
    let fields = |engine: &Engine| -> Vec<(String, String, bool)> {
        let mut found: Vec<(String, String, bool)> = items(engine, "Child")["fields"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|field| !["Reference", "Value", "Footprint", "Datasheet", "Description"].contains(&field["name"].as_str().unwrap()))
            .map(|field| (field["name"].as_str().unwrap().to_string(), field["text"].as_str().unwrap().to_string(), field["visible"].as_bool().unwrap()))
            .collect();
        found.sort();
        found
    };
    let row = |name: &str, text: &str, visible: bool| (name.to_string(), text.to_string(), visible);
    assert_eq!(fields(&engine), [row("Extra", "e", false), row("MPN", "A1", true), row("Tolerance", "5%", false)]);
    apply(&mut engine, "lib_symbol.update_fields", on("Child", json!({ "remove_extra": true })));
    assert_eq!(fields(&engine), [row("MPN", "A1", true), row("Tolerance", "5%", false)]);
}

#[test]
fn save_as_with_the_replace_option_points_the_library_row_at_the_new_file() {
    let path = project("replace");
    let dir = path.parent().unwrap().to_path_buf();
    let mut engine = Engine::open(&path).unwrap();
    apply(&mut engine, "lib_symbol.create", json!({ "library": "Lib", "name": "Base" }));
    apply(&mut engine, "symbol_library.save_as", json!({ "library": "Lib", "path": "Moved.kicad_sym", "table": "replace" }));
    let table = std::fs::read_to_string(dir.join("sym-lib-table")).unwrap();
    assert!(table.contains("(name \"Lib\")") && table.contains("${KIPRJMOD}/Moved.kicad_sym") && !table.contains("/Lib.kicad_sym"), "{table}");
    assert!(std::fs::read_to_string(dir.join("Moved.kicad_sym")).unwrap().contains("(symbol \"Base\""));
}

#[test]
fn save_as_export_and_import_write_and_read_library_files() {
    let path = project("files");
    let dir = path.parent().unwrap().to_path_buf();
    let mut engine = Engine::open(&path).unwrap();
    apply(&mut engine, "lib_symbol.create", json!({ "library": "Lib", "name": "Base" }));
    apply(&mut engine, "lib_pin.add", json!({ "library": "Lib", "symbol": "Base", "at": [0, 0], "number": "1" }));
    apply(&mut engine, "lib_symbol.create", json!({ "library": "Lib", "name": "Child", "parent": "Base" }));
    apply(&mut engine, "lib_symbol.create", json!({ "library": "Lib", "name": "Other" }));

    apply(&mut engine, "symbol_library.save_as", json!({ "library": "Lib", "path": "Copy.kicad_sym", "table": "project" }));
    let copy = std::fs::read_to_string(dir.join("Copy.kicad_sym")).unwrap();
    assert!(copy.contains("(symbol \"Child\"") && copy.contains("(extends \"Base\")"), "{copy}");
    assert!(engine.query("lib_symbol.items", &json!({ "library": "Copy", "symbol": "Other" })).is_ok());
    apply(&mut engine, "symbol_library.save_as", json!({ "library": "Lib", "path": "Copy.kicad_sym" }));
    assert_eq!(std::fs::read_to_string(dir.join("Copy.bak")).unwrap(), copy);

    apply(&mut engine, "lib_symbol.export", json!({ "library": "Lib", "symbol": "Child", "path": "out.kicad_sym" }));
    apply(&mut engine, "lib_symbol.export", json!({ "library": "Lib", "symbol": "Other", "path": "out.kicad_sym" }));
    let exported = std::fs::read_to_string(dir.join("out.kicad_sym")).unwrap();
    assert!(exported.contains("(symbol \"Child\"") && exported.contains("(symbol \"Other\"") && !exported.contains("extends"), "{exported}");

    apply(&mut engine, "lib_symbol.export_svg", json!({ "library": "Lib", "symbol": "Child", "directory": "svg" }));
    let svg = std::fs::read_to_string(dir.join("svg").join("Child_unit1.svg")).unwrap();
    assert!(svg.contains("<svg"), "{svg}");
    apply(&mut engine, "lib_symbol.export_svg", json!({ "library": "Lib", "symbol": "Child", "file": "one.svg", "unit": 1, "body_style": 1 }));
    assert!(std::fs::read_to_string(dir.join("one.svg")).unwrap().contains("<svg"));
    assert!(engine.apply_batch(&[crate::core::Call { command: "lib_symbol.export_svg".into(), args: json!({ "library": "Lib", "symbol": "Child" }) }]).is_err(), "a folder or a file is needed");

    apply(&mut engine, "symbol_library.create", json!({ "path": "Into.kicad_sym" }));
    apply(&mut engine, "lib_symbol.import", json!({ "library": "Into", "path": "Copy.kicad_sym", "symbols": ["Child"] }));
    let names = |engine: &Engine| -> Vec<String> {
        let design = engine.design();
        let mut names: Vec<String> = design.lib(design.library("Into").unwrap()).symbols.iter().map(|symbol| symbol.name.clone()).collect();
        names.sort();
        names
    };
    assert_eq!(names(&engine), ["Base", "Child"]);
    apply(&mut engine, "lib_field.set", json!({ "library": "Into", "symbol": "Base", "field": "Value", "text": "Kept" }));
    apply(&mut engine, "lib_symbol.import", json!({ "library": "Into", "path": "Copy.kicad_sym", "conflicts": "skip" }));
    assert_eq!(names(&engine), ["Base", "Child", "Other"]);
    let design = engine.design();
    let base = design.lib(design.library("Into").unwrap()).symbol("Base").unwrap().clone();
    assert_eq!(base.field(crate::sch::field::FieldId::Value).unwrap().text.text, "Kept");
    assert!(refused(&mut engine, "lib_symbol.import", json!({ "library": "Into", "path": "t.kicad_pro" })).contains("Unable to find a reader"));
}

fn pins(engine: &Engine, symbol: &str) -> Vec<(String, String, bool, Value)> {
    items(engine, symbol)["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["kind"] == "pin")
        .map(|item| {
            (item["number"].as_str().unwrap().to_string(), item["type"].as_str().unwrap().to_string(), item["visible"].as_bool().unwrap(), item["at"].clone())
        })
        .collect()
}

fn pin_id(engine: &Engine, symbol: &str, number: &str) -> Value {
    let listed = items(engine, symbol);
    listed["items"].as_array().unwrap().iter().find(|item| item["number"] == number).expect("the pin exists")["id"].clone()
}

#[test]
fn stacked_pins_convert_to_one_pin_and_explode_back_to_hidden_copies() {
    let mut engine = Engine::open(&project("stacked")).unwrap();
    new_symbol(&mut engine, "U", 1);
    let before = lib_text(&engine);
    for number in ["9", "5", "B2", "7", "8"] {
        apply(&mut engine, "lib_pin.add", json!({ "library": "Lib", "symbol": "U", "at": [-2540000, 0], "number": number, "name": "TestPin", "type": "power_in" }));
    }
    apply(&mut engine, "lib_pin.add", json!({ "library": "Lib", "symbol": "U", "at": [2540000, 0], "number": "6", "orientation": "left" }));
    let one = pin_id(&engine, "U", "B2");
    apply(&mut engine, "lib_pin.convert_stacked", json!({ "library": "Lib", "symbol": "U", "ids": [one] }));
    let converted = pins(&engine, "U");
    assert_eq!(converted.iter().map(|pin| pin.0.as_str()).collect::<Vec<_>>(), ["[5,7-9,B2]", "6"]);
    assert_eq!(converted[0].3, json!([-2540000, 0]));
    let stacked = pin_id(&engine, "U", "[5,7-9,B2]");
    apply(&mut engine, "lib_pin.explode_stacked", json!({ "library": "Lib", "symbol": "U", "id": stacked }));
    let exploded = pins(&engine, "U");
    let shown: Vec<(&str, &str, bool)> = exploded.iter().map(|pin| (pin.0.as_str(), pin.1.as_str(), pin.2)).collect();
    assert_eq!(
        shown,
        [("5", "power_in", true), ("6", "input", true), ("7", "passive", false), ("8", "passive", false), ("9", "passive", false), ("B2", "passive", false)]
    );
    assert!(exploded.iter().filter(|pin| pin.0 != "6").all(|pin| pin.3 == json!([-2540000, 0])));
    let listed = items(&engine, "U");
    assert!(listed["items"].as_array().unwrap().iter().filter(|item| item["number"] != "6").all(|item| item["name"] == "TestPin"));
    for _ in 0..8 {
        engine.undo().expect("each command undoes");
    }
    assert_eq!(lib_text(&engine), before);
}

fn library_symbols(engine: &Engine, library: &str) -> Vec<(String, String, String)> {
    let design = engine.design();
    let lib = design.lib(design.library(library).expect("the library is open"));
    let mut found: Vec<(String, String, String)> = lib
        .symbols
        .iter()
        .map(|symbol| {
            let parent = if symbol.is_derived { symbol.parent_name.clone() } else { String::new() };
            let value = symbol.field(crate::sch::field::FieldId::Value).map(|value| value.text.text.clone()).unwrap_or_default();
            (symbol.name.clone(), parent, value)
        })
        .collect();
    found.sort();
    found
}

#[test]
fn save_as_copies_a_symbol_with_its_parents_and_refuses_cycles_and_unanswered_conflicts() {
    let mut engine = Engine::open(&project("save-symbol-as")).unwrap();
    new_symbol(&mut engine, "P", 1);
    apply(&mut engine, "lib_symbol.create", json!({ "library": "Lib", "name": "C", "parent": "P" }));
    apply(&mut engine, "lib_field.set", json!({ "library": "Lib", "symbol": "P", "field": "Value", "text": "Base" }));
    apply(&mut engine, "lib_field.set", json!({ "library": "Lib", "symbol": "C", "field": "Value", "text": "C" }));
    apply(&mut engine, "symbol_library.create", json!({ "path": "Other.kicad_sym" }));
    let row = |name: &str, parent: &str, value: &str| (name.to_string(), parent.to_string(), value.to_string());
    let save_as = |args: Value| {
        let mut args = args;
        args["library"] = json!("Lib");
        args
    };
    apply(&mut engine, "lib_symbol.save_as", save_as(json!({ "symbol": "C", "new_name": " C 2 " })));
    assert_eq!(library_symbols(&engine, "Lib"), [row("C", "P", "C"), row("C_2", "P", "C_2"), row("P", "", "Base")]);
    let ancestry = refused(&mut engine, "lib_symbol.save_as", save_as(json!({ "symbol": "C", "new_name": "P" })));
    assert!(ancestry.contains("Symbol 'C' cannot replace another symbol 'P' that it descends from"), "{ancestry}");
    let descendent = refused(&mut engine, "lib_symbol.save_as", save_as(json!({ "symbol": "P", "new_name": "C" })));
    assert!(descendent.contains("Symbol 'P' cannot replace another symbol 'C' that is a descendant of it."), "{descendent}");
    let itself = refused(&mut engine, "lib_symbol.save_as", save_as(json!({ "symbol": "C", "conflicts": "rename" })));
    assert!(itself.contains("Symbol 'C' already exists in library 'Lib'. Do you want to overwrite it?"), "{itself}");
    apply(&mut engine, "lib_symbol.save_as", save_as(json!({ "symbol": "C", "new_library": "Other" })));
    assert_eq!(library_symbols(&engine, "Other"), [row("C", "P", "C"), row("P", "", "P")]);
    let chain = refused(&mut engine, "lib_symbol.save_as", save_as(json!({ "symbol": "C", "new_library": "Other" })));
    assert!(chain.contains("The following symbols in the inheritance chain of 'C' already exist in library 'Other':\n  C\n  P\n"), "{chain}");
    apply(&mut engine, "lib_symbol.save_as", save_as(json!({ "symbol": "C", "new_library": "Other", "conflicts": "rename" })));
    apply(&mut engine, "lib_symbol.save_as", save_as(json!({ "symbol": "C", "new_library": "Other", "new_name": "F", "flatten": true, "conflicts": "overwrite" })));
    assert_eq!(
        library_symbols(&engine, "Other"),
        [row("C", "P", "C"), row("C_1", "P_1", "C_1"), row("F", "", "F"), row("P", "", "P"), row("P_1", "", "P_1")]
    );
}

#[test]
fn the_pin_table_exports_csv_and_imports_it_back_by_header() {
    let mut engine = Engine::open(&project("pin-table")).unwrap();
    new_symbol(&mut engine, "U", 2);
    apply(&mut engine, "lib_symbol.set_properties", json!({ "library": "Lib", "symbol": "U", "body_styles": "demorgan" }));
    apply(&mut engine, "lib_pin.add", json!({ "library": "Lib", "symbol": "U", "at": [-2540000, 1270000], "number": "1", "name": "IN,\"A\"", "synchronized": false }));
    apply(&mut engine, "lib_pin.add", json!({ "library": "Lib", "symbol": "U", "at": [2540000, 0], "number": "2", "name": "OUT", "orientation": "left",
        "type": "power_out", "length": 3810000, "visible": false, "unit": 0, "body_style": 0, "synchronized": false }));
    let table = |engine: &Engine| {
        let exported = engine.query("lib_symbol.pin_table", &json!({ "library": "Lib", "symbol": "U", "units": "mm" })).unwrap();
        exported["csv"].as_str().unwrap().to_string()
    };
    let csv = table(&engine);
    assert_eq!(
        csv,
        "\"Number\",\"Name\",\"Electrical Type\",\"Graphic Style\",\"Orientation\",\"Number Text Size\",\"Name Text Size\",\"Length\",\
         \"X Position\",\"Y Position\",\"Visible\",\"Unit\",\"Body Style\"\n\
         \"2\",\"OUT\",\"Power output\",\"Line\",\"Left\",\"1.27\",\"1.27\",\"3.81\",\"3.81\",\"0\",\"False\",\"ALL\",\"ALL\"\n\
         \"1\",\"IN,\"\"A\"\"\",\"Input\",\"Line\",\"Right\",\"1.27\",\"1.27\",\"2.54\",\"-2.54\",\"1.27\",\"True\",\"Unit A\",\"Standard\"\n"
    );
    let rows = engine.query("lib_symbol.pin_table", &json!({ "library": "Lib", "symbol": "U" })).unwrap()["pins"].clone();
    let rows = rows.as_array().unwrap();
    assert_eq!(rows.len(), 2);
    let out = rows.iter().find(|row| row["number"] == "2").unwrap();
    assert_eq!((out["type"].as_str(), out["orientation"].as_str(), out["length"].as_i64(), out["at"].clone(), out["visible"].as_bool(), out["unit"].as_i64()), (Some("power_out"), Some("left"), Some(3_810_000), json!([3_810_000, 0]), Some(false), Some(0)));
    assert!(crate::kiid::Kiid::parse(out["id"].as_str().unwrap()).is_some());
    let before = lib_text(&engine);
    apply(&mut engine, "lib_pin.import_table", json!({ "library": "Lib", "symbol": "U", "text": csv, "units": "mm" }));
    assert_eq!(lib_text(&engine), before);
    assert_eq!(table(&engine), csv);
    let tsv = "# a comment line\n\nName\tNumber\tColour\tVisible\tUnit\n VCC \t\"3\"\tred\tmaybe\tB\n";
    let errors = refused(&mut engine, "lib_pin.import_table", json!({ "library": "Lib", "symbol": "U", "text": tsv, "mode": "append" }));
    assert!(errors.contains("Unknown columns in data: Colour. These columns will be ignored."), "{errors}");
    assert!(errors.contains("The value 'maybe' can't be converted to boolean correctly, it has been interpreted as 'False'"), "{errors}");
    apply(&mut engine, "lib_pin.import_table", json!({ "library": "Lib", "symbol": "U", "text": tsv, "mode": "append", "ignore_errors": true }));
    let listed = items(&engine, "U");
    let added = listed["items"].as_array().unwrap().iter().find(|item| item["number"] == "3").expect("the pin of the table");
    assert_eq!((added["name"].as_str(), added["visible"].as_bool(), added["unit"].as_i64()), (Some("VCC"), Some(false), Some(2)));
    assert_eq!(added["type"], "unspecified");
    assert_eq!(pins(&engine, "U").len(), 3);
}

#[test]
fn the_pin_table_writes_the_rows_of_the_dialog_and_reads_a_table_without_changing_the_symbol() {
    let mut engine = Engine::open(&project("pin-table-rows")).unwrap();
    new_symbol(&mut engine, "U", 2);
    apply(&mut engine, "lib_pin.add", json!({ "library": "Lib", "symbol": "U", "at": [-2540000, 1270000], "number": "1", "name": "IN", "synchronized": false }));
    apply(&mut engine, "lib_pin.add", json!({ "library": "Lib", "symbol": "U", "at": [2540000, 0], "number": "2", "name": "OUT", "orientation": "left", "type": "power_out", "visible": false, "unit": 0, "synchronized": false }));
    let whole = engine.query("lib_symbol.pin_table", &json!({ "library": "Lib", "symbol": "U", "units": "mm" })).unwrap();
    let rows = whole["pins"].clone();
    let before = lib_text(&engine);
    let written = engine.query("lib_symbol.pin_table_text", &json!({ "library": "Lib", "symbol": "U", "units": "mm", "rows": rows })).unwrap();
    assert_eq!(written["csv"], whole["csv"], "the rows of the dialog give the text of the symbol's own export");
    let mut edited = rows.clone();
    edited[0]["name"] = json!("EDITED");
    let written = engine.query("lib_symbol.pin_table_text", &json!({ "library": "Lib", "symbol": "U", "units": "mm", "rows": [edited[0].clone()] })).unwrap();
    assert!(written["csv"].as_str().unwrap().contains("\"EDITED\"") && written["csv"].as_str().unwrap().lines().count() == 2, "an edit that OK has not applied is in the text, and only the given rows are");
    let read = engine.query("lib_pin.parse_table", &json!({ "library": "Lib", "symbol": "U", "units": "mm", "text": whole["csv"] })).unwrap();
    assert!(read["messages"].as_array().unwrap().is_empty());
    let pins = read["pins"].as_array().unwrap();
    assert_eq!(pins.len(), 2);
    for (pin, original) in pins.iter().zip(rows.as_array().unwrap()) {
        let mut same = original.clone();
        same["id"] = serde_json::Value::Null;
        same["body_style"] = pin["body_style"].clone();
        assert_eq!(pin, &same, "a symbol with one body style leaves the body style to the import");
    }
    let unknown = engine.query("lib_pin.parse_table", &json!({ "library": "Lib", "symbol": "U", "text": "Number	Colour
3	red
" })).unwrap();
    assert!(unknown["messages"][0].as_str().unwrap().contains("Unknown columns in data: Colour"));
    assert_eq!(lib_text(&engine), before, "neither query changes the symbol");
}

fn fields_of(engine: &Engine, symbol: &str) -> Vec<(String, String)> {
    let design = engine.design();
    let lib = design.lib(design.library("Lib").unwrap());
    lib.symbol(symbol).unwrap().ordered_fields().into_iter().map(|field| (field.display_name(), field.text.text.clone())).collect()
}

#[test]
fn the_fields_table_applies_cells_columns_and_derived_symbols_as_the_dialog_does() {
    let mut engine = Engine::open(&project("fields-table")).unwrap();
    apply(&mut engine, "lib_symbol.create", json!({ "library": "Lib", "name": "Base" }));
    apply(&mut engine, "lib_symbol.create", json!({ "library": "Lib", "name": "Other" }));
    apply(&mut engine, "lib_field.set", json!({ "library": "Lib", "symbol": "Base", "field": "MPN", "text": "A1" }));
    let table = engine.query("symbol_library.fields_table", &json!({ "library": "Lib" })).unwrap();
    let columns: Vec<&str> = table["columns"].as_array().unwrap().iter().map(|column| column["name"].as_str().unwrap()).collect();
    assert_eq!(
        columns,
        ["Symbol Name", "Reference", "Value", "Footprint", "Datasheet", "Description", "Keywords", "${EXCLUDE_FROM_BOM}", "${EXCLUDE_FROM_SIM}", "${EXCLUDE_FROM_BOARD}", "Power", "LocalPower", "MPN"]
    );
    assert_eq!(table["rows"][0]["values"]["MPN"], "A1");
    assert_eq!(table["rows"][1]["values"]["MPN"], "");

    let field = |engine: &Engine, symbol: &str, name: &str| fields_of(engine, symbol).into_iter().find(|(field, _)| field == name).map(|(_, text)| text);
    let other_value = field(&engine, "Other", "Value");
    apply(
        &mut engine,
        "symbol_library.apply_fields_table",
        json!({
            "library": "Lib",
            "derive": [{ "symbol": "Base", "name": "Kid" }],
            "add_fields": ["Tol"],
            "values": {
                "Base": { "Value": "BaseV", "MPN": "B2", "${EXCLUDE_FROM_BOM}": "1", "Reference": "X" },
                "Other": { "Keywords": "k", "Value": "" },
                "Kid": { "Tol": "1%" }
            }
        }),
    );
    assert_eq!(field(&engine, "Base", "Value").as_deref(), Some("BaseV"));
    assert_eq!(field(&engine, "Base", "MPN").as_deref(), Some("B2"));
    assert_eq!(field(&engine, "Base", "Reference").as_deref(), Some("U"));
    assert_eq!(field(&engine, "Base", "Tol").as_deref(), Some(""));
    assert_eq!(field(&engine, "Other", "Tol").as_deref(), Some(""));
    assert_eq!(field(&engine, "Other", "Value"), other_value);
    assert_eq!(field(&engine, "Kid", "Tol").as_deref(), Some("1%"));
    assert_eq!(field(&engine, "Kid", "Value").as_deref(), Some("Kid"));
    assert_eq!(field(&engine, "Kid", "MPN").as_deref(), Some("A1"));
    assert_eq!(library_symbols(&engine, "Lib"), [
        ("Base".to_string(), String::new(), "BaseV".to_string()),
        ("Kid".to_string(), "Base".to_string(), "Kid".to_string()),
        ("Other".to_string(), String::new(), other_value.clone().unwrap()),
    ]);
    let design = engine.design();
    let lib = design.lib(design.library("Lib").unwrap());
    assert!(lib.symbol("Base").unwrap().excluded_from_bom);
    assert_eq!(lib.symbol("Other").unwrap().keywords, "k");

    apply(
        &mut engine,
        "symbol_library.apply_fields_table",
        json!({
            "library": "Lib",
            "remove_fields": ["MPN"],
            "rename_fields": [{ "from": "Tol", "to": "Tolerance" }],
            "values": { "Other": { "Tolerance": "5%" } }
        }),
    );
    assert_eq!(field(&engine, "Base", "MPN"), None);
    assert_eq!(field(&engine, "Kid", "MPN"), None);
    assert_eq!(field(&engine, "Base", "Tol"), None);
    assert_eq!(field(&engine, "Base", "Tolerance"), None);
    assert_eq!(field(&engine, "Other", "Tolerance").as_deref(), Some("5%"));
    assert_eq!(field(&engine, "Kid", "Tolerance").as_deref(), Some("1%"));

    assert!(refused(&mut engine, "symbol_library.apply_fields_table", json!({ "library": "Lib", "add_fields": ["Value"] })).contains("already in use"));
    assert!(refused(&mut engine, "symbol_library.apply_fields_table", json!({ "library": "Lib", "derive": [{ "symbol": "Base", "name": "kid" }] })).contains("already exists"));
    assert!(refused(&mut engine, "symbol_library.apply_fields_table", json!({ "library": "Lib", "values": { "Base": { "Nope": "x" } } })).contains("no column"));

    engine.undo().unwrap();
    assert_eq!(field(&engine, "Base", "MPN").as_deref(), Some("B2"));
}

#[test]
fn imported_graphics_join_one_unit_of_the_symbol_and_a_line_is_a_polyline_of_two_points() {
    let path = project("import-graphics");
    let dir = path.parent().unwrap().to_path_buf();
    std::fs::write(dir.join("line.dxf"), "0
SECTION
2
ENTITIES
0
LINE
8
0
10
1.0
20
2.0
11
4.0
21
6.0
0
ENDSEC
0
EOF
").unwrap();
    let mut engine = Engine::open(&path).unwrap();
    new_symbol(&mut engine, "U", 2);
    let before = lib_text(&engine);
    apply(&mut engine, "lib_graphics.import", json!({ "library": "Lib", "symbol": "U", "unit": 2, "file": "line.dxf", "units": "Inches" }));
    let design = engine.design();
    let doc = design.library("Lib").unwrap();
    let symbol = design.lib(doc).symbol("U").unwrap();
    let shapes: Vec<_> = symbol.items.iter().filter_map(|item| if let LibItem::Shape(shape) = item { Some(shape) } else { None }).collect();
    assert_eq!(shapes.len(), 1);
    assert_eq!(shapes[0].unit, 2);
    assert_eq!(shapes[0].points, vec![crate::geom::V2::new(254_000, -508_000), crate::geom::V2::new(1_016_000, -1_524_000)]);
    let refused = engine.apply_batch(&[call("lib_graphics.import", json!({ "library": "Lib", "symbol": "U", "unit": 3, "file": "line.dxf" }))]);
    assert!(refused.unwrap_err().to_string().contains("outside"));
    engine.undo().unwrap();
    assert_eq!(lib_text(&engine), before);
}

fn library_names(engine: &Engine) -> Vec<String> {
    engine.design().library_view("Lib").unwrap().symbols.iter().map(|symbol| symbol.name.clone()).collect()
}

fn hand_written_library(name: &str, symbols: &[(&str, Option<&str>)]) -> Engine {
    let path = project(name);
    let font = "(effects (font (size 1.27 1.27)))";
    let body: String = symbols
        .iter()
        .map(|(symbol, parent)| {
            let extends = parent.map(|parent| format!("(extends \"{parent}\") ")).unwrap_or_default();
            format!("(symbol \"{symbol}\" {extends}(property \"Reference\" \"U\" (at 0 0 0) {font}) (property \"Value\" \"{symbol}\" (at 0 0 0) {font}))")
        })
        .collect();
    std::fs::write(
        path.with_file_name("Lib.kicad_sym"),
        format!("(kicad_symbol_lib (version 20251024) (generator \"kicad_symbol_editor\") (generator_version \"10.0\") {body})\n"),
    )
    .unwrap();
    Engine::open(&path).unwrap()
}

#[test]
fn a_deleted_derived_symbol_is_gone_from_the_saved_file_and_its_parent_stays() {
    let path = project("deleted-derived");
    let mut engine = Engine::open(&path).unwrap();
    apply(&mut engine, "lib_symbol.create", json!({ "library": "Lib", "name": "Parent" }));
    apply(&mut engine, "lib_symbol.create", json!({ "library": "Lib", "name": "Derived", "parent": "Parent" }));
    engine.save().unwrap();
    let mut engine = Engine::open(&path).unwrap();
    assert_eq!(library_names(&engine), ["Parent", "Derived"]);
    apply(&mut engine, "lib_symbol.delete", json!({ "library": "Lib", "symbol": "Derived" }));
    engine.save().unwrap();
    let text = std::fs::read_to_string(path.with_file_name("Lib.kicad_sym")).unwrap();
    assert!(text.contains("(symbol \"Parent\"") && !text.contains("Derived") && !text.contains("extends"), "{text}");
    assert_eq!(library_names(&Engine::open(&path).unwrap()), ["Parent"]);
}

#[test]
fn saving_a_library_as_a_new_file_that_does_not_exist_writes_the_parent_and_the_derived_symbol() {
    let path = project("save-as-new-file");
    let dir = path.parent().unwrap().to_path_buf();
    let mut engine = Engine::open(&path).unwrap();
    apply(&mut engine, "lib_symbol.create", json!({ "library": "Lib", "name": "Parent" }));
    apply(&mut engine, "lib_symbol.create", json!({ "library": "Lib", "name": "Derived", "parent": "Parent" }));
    engine.save().unwrap();
    assert!(!dir.join("destination.kicad_sym").exists());
    apply(&mut engine, "symbol_library.save_as", json!({ "library": "Lib", "path": "destination.kicad_sym" }));
    let written = std::fs::read_to_string(dir.join("destination.kicad_sym")).unwrap();
    assert!(written.contains("(symbol \"Parent\"") && written.contains("(symbol \"Derived\"") && written.contains("(extends \"Parent\")"), "{written}");
}

#[test]
fn a_name_cycle_in_a_hand_edited_library_never_reports_the_root_as_its_own_descendant() {
    let mut engine = hand_written_library("derived-cycle", &[("A", Some("B")), ("B", Some("A"))]);
    let mut lib = engine.design().library_view("Lib").unwrap().into_owned();
    assert_eq!(crate::sch::symbol_editor::derived_symbol_names(&lib, "B"), ["A"]);
    assert!(crate::sch::symbol_editor::derived_symbol_names(&lib, "A").is_empty());
    for symbol in &mut lib.symbols {
        symbol.is_derived = true;
    }
    assert_eq!(crate::sch::symbol_editor::derived_symbol_names(&lib, "A"), ["B"]);
    apply(&mut engine, "lib_symbol.delete", json!({ "library": "Lib", "symbol": "A" }));
    assert_eq!(library_names(&engine), ["B"]);
}

#[test]
fn an_existing_library_file_is_added_to_the_project_table_and_a_known_name_is_refused() {
    let path = project("add");
    let dir = path.parent().unwrap().to_path_buf();
    std::fs::write(dir.join("Extra.kicad_sym"), "(kicad_symbol_lib\n\t(version 20251024)\n\t(generator \"kicad_symbol_editor\")\n\t(generator_version \"10.0\")\n)\n").unwrap();
    let mut engine = Engine::open(&path).unwrap();
    assert!(engine.design().library_manager.row(crate::library::LibraryKind::Symbol, "Extra").is_err());
    apply(&mut engine, "symbol_library.add", json!({ "path": "Extra.kicad_sym" }));
    let table = std::fs::read_to_string(dir.join("sym-lib-table")).unwrap();
    assert!(table.contains("(name \"Extra\")") && table.contains("${KIPRJMOD}/Extra.kicad_sym"), "{table}");
    assert!(engine.design().library_manager.row(crate::library::LibraryKind::Symbol, "Extra").is_ok());
    let again = engine.apply_batch(&[call("symbol_library.add", json!({ "path": "Extra.kicad_sym" }))]).unwrap_err().to_string();
    assert!(again.contains("Library 'Extra' already exists."), "{again}");
    std::fs::write(dir.join("Bad.kicad_sym"), "not a library").unwrap();
    let bad = engine.apply_batch(&[call("symbol_library.add", json!({ "path": "Bad.kicad_sym" }))]).unwrap_err().to_string();
    assert!(bad.contains("Could not open the library file."), "{bad}");
    let wrong = engine.apply_batch(&[call("symbol_library.add", json!({ "path": "Extra.lib" }))]).unwrap_err().to_string();
    assert!(wrong.contains(".kicad_sym"), "{wrong}");
}

#[test]
fn copied_symbol_items_paste_with_new_ids_on_the_shown_unit_and_a_duplicate_numbers_its_pin_after_the_highest() {
    let path = project("clipboard");
    let mut engine = Engine::open(&path).unwrap();
    apply(&mut engine, "lib_symbol.create", json!({ "library": "Lib", "name": "U", "unit_count": 2, "units_interchangeable": false }));
    apply(&mut engine, "lib_shape.add", json!({ "library": "Lib", "symbol": "U", "kind": "rectangle", "points": [[-254000, -508000], [254000, 508000]], "unit": 1 }));
    apply(&mut engine, "lib_pin.add", json!({ "library": "Lib", "symbol": "U", "at": [0, 1270000], "number": "1", "orientation": "up", "type": "passive", "unit": 1 }));
    apply(&mut engine, "lib_pin.add", json!({ "library": "Lib", "symbol": "U", "at": [0, -1270000], "number": "7", "orientation": "down", "type": "passive", "unit": 1 }));
    let listed = items(&engine, "U");
    let id = |kind: &str, number: Option<&str>| -> String {
        listed["items"].as_array().unwrap().iter().find(|item| item["kind"] == kind && number.is_none_or(|n| item["number"] == n)).unwrap()["id"].as_str().unwrap().to_owned()
    };
    let (pin, shape) = (id("pin", Some("1")), id("shape", None));
    let copied = engine.query("lib_item.copy", &json!({ "library": "Lib", "symbol": "U", "ids": [pin, shape] })).unwrap()["text"].as_str().unwrap().to_owned();
    assert!(copied.contains("(number \"1\"") && !copied.contains("(number \"7\""), "{copied}");
    apply(&mut engine, "lib_item.paste", json!({ "library": "Lib", "symbol": "U", "text": copied, "unit": 2, "body_style": 1 }));
    let after = items(&engine, "U");
    let all = after["items"].as_array().unwrap();
    assert_eq!(all.len(), 5);
    let mut ids: Vec<&str> = all.iter().map(|item| item["id"].as_str().unwrap()).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 5, "the pasted items have new ids");
    assert_eq!(all.iter().filter(|item| item["unit"] == 2).count(), 2, "the pasted items sit on the shown unit");

    apply(&mut engine, "lib_item.duplicate", json!({ "library": "Lib", "symbol": "U", "ids": [pin] }));
    let numbers: Vec<String> = items(&engine, "U")["items"].as_array().unwrap().iter().filter(|item| item["kind"] == "pin").map(|item| item["number"].as_str().unwrap().to_owned()).collect();
    assert_eq!(numbers, ["1", "7", "1", "8"]);

    apply(&mut engine, "lib_item.paste", json!({ "library": "Lib", "symbol": "U", "text": "VCC rail" }));
    let last = items(&engine, "U")["items"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["kind"], "text");
    let reread = engine.query("lib_symbol.text", &json!({ "library": "Lib", "symbol": "U" })).unwrap()["text"].as_str().unwrap().to_owned();
    assert!(reread.contains("VCC rail"));
}

#[test]
fn dragging_a_side_of_a_symbol_rectangle_takes_the_pins_on_it_along_and_leaves_the_corner_pins() {
    let mut engine = Engine::open(&project("shape-drag-pins")).unwrap();
    apply(&mut engine, "lib_symbol.create", json!({ "library": "Lib", "name": "U" }));
    apply(&mut engine, "lib_shape.add", json!({ "library": "Lib", "symbol": "U", "kind": "rectangle", "points": [[-254000, -508000], [254000, 508000]] }));
    apply(&mut engine, "lib_pin.add", json!({ "library": "Lib", "symbol": "U", "at": [-2794000, 0], "number": "1" }));
    apply(&mut engine, "lib_pin.add", json!({ "library": "Lib", "symbol": "U", "at": [-2794000, -508000], "number": "2" }));
    let id = items(&engine, "U")["items"].as_array().unwrap().iter().find(|item| item["kind"] == "shape").unwrap()["id"].as_str().unwrap().to_owned();
    let pin_x = |engine: &Engine, number: &str| {
        let design = engine.design();
        let symbol = design.lib(design.library("Lib").unwrap()).symbol("U").unwrap();
        symbol.items.iter().find_map(|item| match item {
            LibItem::Pin(pin) if pin.number == number => Some(pin.position.x),
            _ => None,
        }).unwrap()
    };
    apply(&mut engine, "lib_shape.move_point", json!({ "library": "Lib", "symbol": "U", "id": id, "line": 3, "to": [-508000, 0], "drag_pins": false }));
    assert_eq!((pin_x(&engine, "1"), pin_x(&engine, "2")), (-27940, -27940));
    engine.undo().unwrap();
    apply(&mut engine, "lib_shape.move_point", json!({ "library": "Lib", "symbol": "U", "id": id, "line": 3, "to": [-508000, 0] }));
    assert_eq!((pin_x(&engine, "1"), pin_x(&engine, "2")), (-30480, -27940));
    engine.undo().unwrap();
    assert_eq!(pin_x(&engine, "1"), -27940);
}

#[test]
fn a_file_is_embedded_in_a_library_symbol_extracted_and_removed_and_undo_brings_it_back() {
    let path = project("embed");
    let dir = path.parent().unwrap().to_path_buf();
    let mut engine = Engine::open(&path).unwrap();
    new_symbol(&mut engine, "R", 1);
    std::fs::write(dir.join("part.pdf"), b"datasheet bytes").unwrap();
    let embedded = |engine: &Engine| {
        let design = engine.design();
        design.lib(design.library("Lib").unwrap()).symbol("R").unwrap().embedded_files.keys().cloned().collect::<Vec<_>>()
    };
    apply(&mut engine, "lib_symbol.add_embedded_file", json!({ "library": "Lib", "symbol": "R", "file": "part.pdf" }));
    assert_eq!(embedded(&engine), ["part.pdf"]);
    let out = dir.join("out.pdf");
    engine.extract_symbol_embedded_file("Lib", "R", "part.pdf", &out).unwrap();
    assert_eq!(std::fs::read(&out).unwrap(), b"datasheet bytes");
    apply(&mut engine, "lib_symbol.remove_embedded_file", json!({ "library": "Lib", "symbol": "R", "name": "part.pdf" }));
    assert!(embedded(&engine).is_empty());
    engine.undo().unwrap();
    assert_eq!(embedded(&engine), ["part.pdf"]);
}
