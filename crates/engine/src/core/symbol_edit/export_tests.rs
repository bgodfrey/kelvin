use serde_json::json;

use crate::sch::screen::SchItem;

use super::super::{Call, Engine};

const FONT: &str = "(effects (font (size 1.27 1.27)))";
const R1: &str = "eeeeeeee-0000-4000-8000-000000000001";
const GND: &str = "eeeeeeee-0000-4000-8000-000000000002";
const GONE: &str = "eeeeeeee-0000-4000-8000-000000000003";

fn lib_symbol(name: &str, power: bool, nickname: &str) -> String {
    let id = if nickname.is_empty() { name.to_string() } else { format!("{nickname}:{name}") };
    format!(
        "(symbol \"{id}\" {} (exclude_from_sim no) (in_bom yes) (on_board yes) \
         (property \"Reference\" \"{}\" (at 2.032 0 90) {FONT}) (property \"Value\" \"{name}\" (at 0 0 90) {FONT}) \
         (symbol \"{name}_1_1\" (pin passive line (at 0 3.81 270) (length 1.27) (name \"~\" {FONT}) (number \"1\" {FONT}))))",
        if power { "(power)" } else { "" },
        if power { "#PWR" } else { "R" }
    )
}

fn placed(id: &str, lib_id: &str, reference: &str, y: f64) -> String {
    format!(
        "(symbol (lib_id \"{lib_id}\") (at 50.8 {y} 0) (unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no) \
         (uuid \"{id}\") (property \"Reference\" \"{reference}\" (at 53.34 {y} 90) {FONT}) \
         (property \"Value\" \"{reference}\" (at 50.8 {y} 90) {FONT}) \
         (pin \"1\" (uuid \"{}\")) \
         (instances (project \"t\" (path \"/eeeeeeee-0000-4000-8000-0000000000ff\" (reference \"{reference}\") (unit 1)))))",
        id.replace("-00000000000", "-00000000001")
    )
}

fn project(name: &str) -> Engine {
    project_with(name, "")
}

fn project_with(name: &str, extra: &str) -> Engine {
    let dir = crate::test_ref::scratch(&format!("export-symbols-{name}"));
    std::fs::write(dir.join("t.kicad_pro"), "{}").unwrap();
    let row = |name: &str| format!("(lib (name \"{name}\") (type \"KiCad\") (uri \"${{KIPRJMOD}}/{name}.kicad_sym\") (options \"\") (descr \"\"))");
    std::fs::write(dir.join("sym-lib-table"), format!("(sym_lib_table (version 7) {} {})", row("Lib"), row("Out"))).unwrap();
    let header = "(kicad_symbol_lib (version 20241209) (generator \"kicad_symbol_editor\") (generator_version \"9.0\")";
    std::fs::write(dir.join("Lib.kicad_sym"), format!("{header} {} {})\n", lib_symbol("R", false, ""), lib_symbol("GND", true, ""))).unwrap();
    std::fs::write(dir.join("Out.kicad_sym"), format!("{header} {})\n", lib_symbol("Old", false, ""))).unwrap();
    std::fs::write(
        dir.join("t.kicad_sch"),
        format!(
            "(kicad_sch (version 20260306) (generator \"eeschema\") (generator_version \"10.0\") \
             (uuid \"eeeeeeee-0000-4000-8000-0000000000ff\") (paper \"A4\") (lib_symbols {} {}) {} {} {} (embedded_fonts no))\n",
            lib_symbol("R", false, "Lib"),
            lib_symbol("GND", true, "Lib"),
            placed(R1, "Lib:R", "R1", 50.8),
            placed(GND, "Lib:GND", "#PWR01", 63.5),
            extra
        ),
    )
    .unwrap();
    Engine::open(&dir.join("t.kicad_sch")).unwrap()
}

fn apply(engine: &mut Engine, args: serde_json::Value) {
    engine.apply_batch(&[Call { command: "schematic.export_symbols".to_string(), args }]).unwrap();
}

fn library_names(engine: &Engine, nickname: &str) -> Vec<String> {
    let mut names: Vec<String> = engine.design().library_view(nickname).unwrap().symbols.iter().map(|symbol| symbol.name.clone()).collect();
    names.sort();
    names
}

fn links(engine: &Engine) -> (Vec<String>, Vec<String>) {
    let design = engine.design();
    let screen = design.screen(design.documents()[0]);
    let symbols = screen
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol.lib_id.format()),
            _ => None,
        })
        .collect();
    (symbols, screen.lib_symbols.keys().cloned().collect())
}

#[test]
fn an_export_adds_the_non_power_symbols_and_keeps_the_links() {
    let mut engine = project("plain");
    apply(&mut engine, json!({ "library": "Out" }));
    assert_eq!(library_names(&engine, "Out"), ["Old", "R"]);
    assert_eq!(links(&engine), (vec!["Lib:R".to_string(), "Lib:GND".to_string()], vec!["Lib:GND".to_string(), "Lib:R".to_string()]));
}

#[test]
fn a_dropped_library_is_read_from_its_file_again_and_leaves_no_undo() {
    let mut engine = project("drop");
    apply(&mut engine, json!({ "library": "Out" }));
    let open = engine.design().library("Out").unwrap();
    assert!(engine.modified().contains(&open));
    engine.drop_library(open);
    assert_eq!(library_names(&engine, "Out"), ["Old"]);
    assert!(!engine.has_unsaved_changes());
    assert!(engine.undo().is_none());
    apply(&mut engine, json!({ "library": "Out" }));
    assert_eq!(library_names(&engine, "Out"), ["Old", "R"]);
}

#[test]
fn an_export_with_links_moves_the_symbols_to_the_exported_ones_and_undo_gives_them_back() {
    let mut engine = project("links");
    apply(&mut engine, json!({ "library": "Out", "include_power": true, "update_links": true }));
    assert_eq!(library_names(&engine, "Out"), ["GND", "Old", "R"]);
    assert_eq!(links(&engine), (vec!["Out:R".to_string(), "Out:GND".to_string()], vec!["Out:GND".to_string(), "Out:R".to_string()]));
    let design = engine.design();
    let screen = design.screen(design.documents()[0]);
    let linked = screen.lib_symbols.get("Out:R").expect("the cache holds the exported symbol");
    assert_eq!(linked.lib_id.format(), "Out:R");
    assert!(
        screen.items.iter().any(|item| matches!(item, SchItem::Symbol(symbol) if symbol.pins.iter().all(|pin| pin.lib_pin.is_some()))),
        "the symbols link their pins to the library symbol again"
    );
    engine.undo().expect("the export is one undo entry");
    assert_eq!(library_names(&engine, "Out"), ["Old"]);
    assert_eq!(links(&engine), (vec!["Lib:R".to_string(), "Lib:GND".to_string()], vec!["Lib:GND".to_string(), "Lib:R".to_string()]));
}

fn gone() -> String {
    placed(GONE, "Gone:Old", "R7", 76.2)
}

#[test]
fn the_library_links_rows_list_the_identifiers_with_their_references_and_the_orphans_with_candidates() {
    let engine = project_with("rows", &gone());
    let rows = engine.query("symbol.library_links", &json!({})).unwrap();
    assert_eq!(
        rows,
        json!({ "rows": [
            { "lib_id": "Gone:Old", "references": "R7", "orphan": true, "candidates": ["Out:Old"] },
            { "lib_id": "Lib:GND", "references": "#PWR01", "orphan": false, "candidates": [] },
            { "lib_id": "Lib:R", "references": "R1", "orphan": false, "candidates": [] },
        ] })
    );
}

#[test]
fn a_link_change_loads_the_new_symbol_and_undo_gives_the_old_link_back() {
    let mut engine = project_with("set", &gone());
    let set = |engine: &mut Engine, links: serde_json::Value| engine.apply_batch(&[Call { command: "symbol.set_library_links".to_string(), args: json!({ "links": links }) }]);
    assert!(set(&mut engine, json!([{ "from": "Gone:Old", "to": "Out:Missing" }])).is_err(), "a symbol that cannot be loaded refuses the command");
    assert!(set(&mut engine, json!([{ "from": "Gone:Old", "to": "Out" }])).is_err(), "an identifier without a name is not valid");
    set(&mut engine, json!([{ "from": "Gone:Old", "to": "Out:Old" }, { "from": "Lib:R", "to": "Lib:R" }])).unwrap();
    assert_eq!(links(&engine), (vec!["Lib:R".to_string(), "Lib:GND".to_string(), "Out:Old".to_string()], vec!["Lib:GND".to_string(), "Lib:R".to_string(), "Out:Old".to_string()]));
    let design = engine.design();
    let screen = design.screen(design.documents()[0]);
    assert!(
        screen.items.iter().any(|item| matches!(item, SchItem::Symbol(symbol) if symbol.lib_id.format() == "Out:Old" && symbol.pins.iter().all(|pin| pin.lib_pin.is_some()))),
        "the symbol links its pins to the new library symbol"
    );
    engine.undo().expect("the change is one undo entry");
    assert_eq!(links(&engine).0, ["Lib:R", "Lib:GND", "Gone:Old"]);
}
