use serde_json::json;

use crate::sch::field::FieldId;
use crate::sch::screen::SchItem;

use super::super::sheet_fixture_tests::{FONT, R1, open_two_resistors, passive_pin};
use super::super::{Call, Engine};

fn project(name: &str) -> Engine {
    let dir = crate::test_ref::scratch(&format!("sch-change-{name}"));
    std::fs::write(dir.join("t.kicad_pro"), "{}").unwrap();
    std::fs::write(
        dir.join("sym-lib-table"),
        "(sym_lib_table (version 7) (lib (name \"Lib\") (type \"KiCad\") (uri \"${KIPRJMOD}/lib.kicad_sym\") (options \"\") (descr \"\")))",
    )
    .unwrap();
    std::fs::write(
        dir.join("lib.kicad_sym"),
        format!(
            "(kicad_symbol_lib (version 20241209) (generator \"kicad_symbol_editor\") (generator_version \"9.0\") \
             (symbol \"R\" (exclude_from_sim no) (in_bom yes) (on_board yes) \
             (property \"Reference\" \"R\" (at 2.032 0 90) {FONT}) (property \"Value\" \"R\" (at 0 0 90) {FONT}) \
             (property \"Footprint\" \"Resistor_SMD:R_0603\" (at 0 0 0) (effects (font (size 1.27 1.27)) (hide yes))) \
             (property \"MPN\" \"X1\" (at 0 0 0) (effects (font (size 1.27 1.27)) (hide yes))) (symbol \"R_1_1\" {})))\n",
            passive_pin("1", 3.81, 270)
        ),
    )
    .unwrap();
    open_two_resistors(&dir)
}

fn state(engine: &Engine) -> (Vec<String>, Vec<(String, String, String, String)>) {
    let design = engine.design();
    let screen = design.screen(design.documents()[0]);
    let symbols = screen
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Symbol(symbol) => {
                let text = |name: &str| symbol.fields.iter().find(|field| field.display_name() == name).map_or("-".to_string(), |field| field.text.text.clone());
                let reference = symbol.fields.iter().find(|field| field.id == FieldId::Reference).unwrap().text.text.clone();
                Some((reference, symbol.sch_symbol_library_name(), text("Footprint"), text("MPN")))
            }
            _ => None,
        })
        .collect();
    (screen.lib_symbols.keys().cloned().collect(), symbols)
}

fn update(engine: &mut Engine, args: serde_json::Value) {
    engine.apply_batch(&[Call { command: "symbol.update".to_string(), args }]).unwrap();
}

fn row(reference: &str, lib: &str, footprint: &str, mpn: &str) -> (String, String, String, String) {
    (reference.to_string(), lib.to_string(), footprint.to_string(), mpn.to_string())
}

#[test]
fn an_update_of_one_symbol_gets_a_numbered_cache_entry_and_an_update_of_all_replaces_the_entry() {
    let mut engine = project("one");
    update(&mut engine, json!({ "ids": [R1] }));
    let (cache, symbols) = state(&engine);
    assert_eq!(cache, ["Lib:R", "R_1"]);
    assert_eq!(symbols, [row("R1", "R_1", "Resistor_SMD:R_0603", "X1"), row("R2", "Lib:R", "", "-")]);

    let mut engine = project("all");
    update(&mut engine, json!({}));
    let (cache, symbols) = state(&engine);
    assert_eq!(cache, ["Lib:R"]);
    assert_eq!(symbols, [row("R1", "Lib:R", "Resistor_SMD:R_0603", "X1"), row("R2", "Lib:R", "Resistor_SMD:R_0603", "X1")]);
}

#[test]
fn a_reference_update_keeps_the_number_and_a_missing_symbol_changes_nothing() {
    let mut engine = project("reference");
    let before = state(&engine);
    let missing = engine.apply_batch(&[Call { command: "symbol.update".to_string(), args: json!({ "new_lib_id": "Lib:Q", "reference": "R*" }) }]).unwrap();
    assert_eq!(state(&engine), before);
    assert_eq!(
        missing.output[0]["messages"],
        json!([
            { "severity": "error", "message": "R1: *** symbol not found ***" },
            { "severity": "error", "message": "R2: *** symbol not found ***" },
        ])
    );
    assert_eq!(missing.output[0]["changed"], 0);
    update(&mut engine, json!({ "reference": "r2", "fields": ["Reference"], "reset_empty": true }));
    let (_, symbols) = state(&engine);
    assert_eq!(symbols[1].0, "R2");
    assert_eq!(symbols[0], row("R1", "Lib:R", "", "-"));
    assert_eq!(symbols[1].2, "");
}

#[test]
fn fields_with_user_fields_updates_the_named_fields_and_every_user_field() {
    let mut engine = project("user-fields");
    update(&mut engine, json!({ "fields": ["Datasheet"], "user_fields": true }));
    let (_, symbols) = state(&engine);
    assert_eq!(symbols, [row("R1", "Lib:R", "", "X1"), row("R2", "Lib:R", "", "X1")], "the footprint is not named, the user field MPN is updated");
}
