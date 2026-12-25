use serde_json::json;

use crate::kiid::Kiid;
use crate::sch::field::FieldId;
use crate::sch::screen::SchItem;

use super::sheet_fixture_tests::{R1, open_two_resistors};
use super::design::SCHEMATIC_COPY;
use super::{Call, Engine};


fn project(test: &str) -> Engine {
    let dir = crate::test_ref::scratch(&format!("sch-editor-{test}"));
    std::fs::write(dir.join("t.kicad_pro"), "{}").unwrap();
    open_two_resistors(&dir)
}

fn call(engine: &mut Engine, command: &str, args: serde_json::Value) {
    engine.apply_batch(&[Call { command: command.to_string(), args }]).unwrap();
}

fn rows(engine: &Engine) -> (Vec<String>, Vec<(String, String, String, String)>) {
    let design = engine.design();
    let screen = design.screen(design.documents()[0]);
    let text = |symbol: &crate::sch::symbol::Symbol, name: &str| symbol.fields.iter().find(|field| field.display_name() == name).map_or("-".to_string(), |field| field.text.text.clone());
    let symbols = screen
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Symbol(symbol) => {
                let reference = symbol.fields.iter().find(|field| field.id == FieldId::Reference).unwrap().text.text.clone();
                Some((reference, symbol.sch_symbol_library_name(), text(symbol, "Value"), text(symbol, "MPN")))
            }
            _ => None,
        })
        .collect();
    (screen.lib_symbols.keys().cloned().collect(), symbols)
}

#[test]
fn the_symbol_editor_copy_of_a_schematic_symbol_saves_back_into_that_symbol_and_its_cache_entry_only() {
    let mut engine = project("copy");
    let id = Kiid::parse(R1).unwrap();
    let name = engine.open_schematic_symbol(id).unwrap();

    let doc = engine.design().library(SCHEMATIC_COPY).expect("the copy is a library of its own");
    let copy = engine.design().lib(doc).symbols.iter().find(|symbol| symbol.name == name).expect("the copy holds the symbol");
    assert_eq!(copy.field(FieldId::Reference).unwrap().text.text, "R1", "the editor shows the reference of the placed symbol");
    assert_eq!(copy.field(FieldId::Value).unwrap().text.text, "10k");
    assert!(engine.modified().is_empty(), "opening the copy changes nothing");

    call(&mut engine, "lib_field.set", json!({ "library": SCHEMATIC_COPY, "symbol": name, "field": "Value", "text": "22k" }));
    call(&mut engine, "lib_field.set", json!({ "library": SCHEMATIC_COPY, "symbol": name, "field": "MPN", "text": "X9" }));
    assert_eq!(rows(&engine).1[0].2, "10k", "the schematic keeps its symbol until the save");

    call(&mut engine, "symbol.update_from_editor", json!({ "symbol": R1 }));
    let (cache, symbols) = rows(&engine);
    assert_eq!(cache, ["Lib:R", "R_1"], "the other symbol keeps the old entry");
    assert_eq!(
        symbols,
        [
            ("R1".to_string(), "R_1".to_string(), "22k".to_string(), "X9".to_string()),
            ("R2".to_string(), "Lib:R".to_string(), "10k".to_string(), "-".to_string())
        ]
    );

    engine.undo().unwrap();
    assert_eq!(rows(&engine).1[0].2, "10k", "undo takes the save back");
}

#[test]
fn a_symbol_without_a_cache_entry_or_without_an_open_copy_is_refused() {
    let mut engine = project("refused");
    let missing = Kiid::parse("eeeeeeee-0000-4000-8000-0000000000aa").unwrap();
    assert!(engine.open_schematic_symbol(missing).is_err());
    let refused = engine.apply_batch(&[Call { command: "symbol.update_from_editor".to_string(), args: json!({ "symbol": R1 }) }]);
    assert!(refused.is_err(), "no copy is open");
}

#[test]
fn the_save_takes_the_current_sheet_path_when_it_shows_the_sheet_of_the_symbol_and_falls_back_to_the_first_path_otherwise() {
    let mut engine = project("sheet-path");
    let id = Kiid::parse(R1).unwrap();
    let name = engine.open_schematic_symbol(id).unwrap();
    let path = engine.design().schematic().hierarchy[0].path.as_string();
    call(&mut engine, "lib_field.set", json!({ "library": SCHEMATIC_COPY, "symbol": name, "field": "Value", "text": "33k" }));
    call(&mut engine, "symbol.update_from_editor", json!({ "symbol": R1, "sheet_path": path }));
    assert_eq!(rows(&engine).1[0].2, "33k");
    engine.undo().unwrap();
    call(&mut engine, "symbol.update_from_editor", json!({ "symbol": R1, "sheet_path": "/eeeeeeee-0000-4000-8000-0000000000aa" }));
    assert_eq!(rows(&engine).1[0].2, "33k", "a path that shows no sheet of the symbol is ignored");
}
