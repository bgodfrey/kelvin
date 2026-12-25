use serde_json::json;

use super::sheet_fixture_tests::{FONT, open_sheet};
use super::Engine;


fn symbol(reference: &str, value: &str, uuid: u32, y: u32) -> String {
    format!(
        "(symbol (lib_id \"Device:R\") (at 50.8 {y} 0) (unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no) \
         (uuid \"aaaaaaaa-0000-4000-8000-0000000000{uuid:02}\") (property \"Reference\" \"{reference}\" (at 53.34 {y} 90) {FONT}) \
         (property \"Value\" \"{value}\" (at 50.8 {y} 90) {FONT}) (property \"MPN\" \"x{reference}\" (at 50.8 {y} 0) {FONT}) \
         (instances (project \"t\" (path \"/aaaaaaaa-0000-4000-8000-0000000000ff\" (reference \"{reference}\") (unit 1)))))"
    )
}

fn open(name: &str) -> Engine {
    let dir = crate::test_ref::scratch(&format!("core-fields-table-{name}"));
    open_sheet(
        &dir.join("t.kicad_sch"),
        "aaaaaaaa-0000-4000-8000-0000000000ff",
        &format!("(symbol \"Device:R\" (exclude_from_sim no) (in_bom yes) (on_board yes) (property \"Reference\" \"R\" (at 0 0 0) {FONT}) (property \"Value\" \"R\" (at 0 0 0) {FONT}))"),
        &format!("{} {} {}", symbol("R1", "10k", 20, 50), symbol("R2", "10k", 21, 60), symbol("R3", "4k7", 22, 70)),
    )
}

fn preset(group: bool) -> serde_json::Value {
    json!({
        "name": "t", "sort_field": "Reference", "sort_asc": true, "filter_string": "", "group_symbols": group,
        "exclude_dnp": false, "include_excluded_from_bom": true,
        "fields_ordered": [
            { "name": "Reference", "label": "Reference", "show": true, "group_by": false },
            { "name": "Value", "label": "Value", "show": true, "group_by": true },
            { "name": "MPN", "label": "MPN", "show": true, "group_by": false },
            { "name": "${QUANTITY}", "label": "Qty", "show": true, "group_by": false },
        ],
    })
}

#[test]
fn the_table_groups_symbols_by_the_columns_of_its_preset_and_lists_the_columns_of_the_dialog() {
    let engine = open("group");
    let table = engine.query("symbol.fields_table", &json!({ "preset": preset(true) })).unwrap();
    let names: Vec<&str> = table["columns"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
    assert_eq!(names[..4], ["Reference", "Value", "MPN", "${QUANTITY}"]);
    assert!(names.contains(&"Footprint") && names.contains(&"${ITEM_NUMBER}"), "the other columns follow: {names:?}");
    let cell = |row: usize, column: usize| table["rows"][row]["cells"][column].as_str().unwrap().to_owned();
    assert_eq!(table["rows"].as_array().unwrap().len(), 2, "R1 and R2 share a value");
    assert_eq!((cell(0, 0), cell(0, 1), cell(0, 3)), ("R1, R2".to_owned(), "10k".to_owned(), "2".to_owned()));
    assert_eq!(cell(0, 2), "-- mixed values --");
    assert_eq!((cell(1, 0), cell(1, 1), cell(1, 3)), ("R3".to_owned(), "4k7".to_owned(), "1".to_owned()));
    assert_eq!(table["rows"][0]["symbols"].as_array().unwrap().len(), 2);

    let flat = engine.query("symbol.fields_table", &json!({ "preset": preset(false) })).unwrap();
    assert_eq!(flat["rows"].as_array().unwrap().len(), 3, "without grouping every symbol has its row");
}

#[test]
fn the_sheet_scopes_need_a_document_and_the_root_sheet_holds_every_symbol() {
    let engine = open("scope");
    assert!(engine.query("symbol.fields_table", &json!({ "scope": "sheet" })).is_err());
    let name = engine.design().name(super::design::DocId::Screen(0));
    let sheet = engine.query("symbol.fields_table", &json!({ "scope": "sheet_down", "document": name, "preset": preset(false) })).unwrap();
    assert_eq!(sheet["rows"].as_array().unwrap().len(), 3);
}

#[test]
fn a_format_gives_the_text_of_the_export_tab_with_the_delimiters_of_the_format() {
    let engine = open("export");
    let format = |field: &str, string: &str| {
        json!({ "name": "", "field_delimiter": field, "string_delimiter": string, "ref_delimiter": ",", "ref_range_delimiter": "", "keep_tabs": false, "keep_line_breaks": false })
    };
    let csv = engine.query("symbol.fields_table", &json!({ "preset": preset(true), "format": format(",", "\"") })).unwrap();
    let text = csv["export"].as_str().unwrap();
    assert!(text.starts_with("\"Reference\",\"Value\",\"MPN\",\"Qty\"\n"), "the header holds the labels of the shown columns: {text:?}");
    assert!(text.contains("\"R1,R2\",\"10k\""), "a group lists its references with the reference delimiter: {text:?}");
    let semicolons = engine.query("symbol.fields_table", &json!({ "preset": preset(true), "format": format(";", "'") })).unwrap();
    assert!(semicolons["export"].as_str().unwrap().starts_with("'Reference';'Value';'MPN';'Qty'\n"));
    assert!(engine.query("symbol.fields_table", &json!({ "preset": preset(true) })).unwrap().get("export").is_none());
    assert!(engine.query("symbol.fields_table", &json!({ "format": { "name": "x" } })).is_err());
}

#[test]
fn a_symbol_below_a_dnp_sheet_shows_the_attribute_on_and_the_cell_is_inherited() {
    let dir = crate::test_ref::scratch("core-fields-table-inherited");
    let lib = format!(
        "(lib_symbols (symbol \"Device:R\" (exclude_from_sim no) (in_bom yes) (on_board yes) (property \"Reference\" \"R\" (at 0 0 0) {FONT}) (property \"Value\" \"R\" (at 0 0 0) {FONT})))"
    );
    let at = |reference: &str, uuid: u32, path: &str| {
        symbol(reference, "10k", uuid, 50).replace("/aaaaaaaa-0000-4000-8000-0000000000ff", path)
    };
    let sheet_id = "bbbbbbbb-0000-4000-8000-0000000000aa";
    std::fs::write(
        dir.join("sub.kicad_sch"),
        format!(
            "(kicad_sch (version 20260306) (generator \"eeschema\") (generator_version \"10.0\") (uuid \"cccccccc-0000-4000-8000-0000000000cc\") (paper \"A4\") {lib} {} (embedded_fonts no))
",
            at("R2", 31, &format!("/aaaaaaaa-0000-4000-8000-0000000000ff/{sheet_id}"))
        ),
    )
    .unwrap();
    let sheet = format!(
        "(sheet (at 101.6 50.8) (size 25.4 12.7) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp yes)          (stroke (width 0.1524) \
         (type solid)) (fill (color 0 0 0 0.0000)) (uuid \"{sheet_id}\")          (property \"Sheetname\" \"S\" (at 101.6 50.0884 0) {FONT}) \
         (property \"Sheetfile\" \"sub.kicad_sch\" (at 101.6 64.0846 0) \
         {FONT})          (instances (project \"t\" (path \"/aaaaaaaa-0000-4000-8000-0000000000ff\" (page \"2\")))))"
    );
    std::fs::write(
        dir.join("t.kicad_sch"),
        format!(
            "(kicad_sch (version 20260306) (generator \"eeschema\") (generator_version \"10.0\") (uuid \"aaaaaaaa-0000-4000-8000-0000000000ff\") (paper \"A4\") {lib} {} {sheet} (embedded_fonts no))
",
            at("R1", 30, "/aaaaaaaa-0000-4000-8000-0000000000ff")
        ),
    )
    .unwrap();
    let engine = Engine::open(&dir.join("t.kicad_sch")).unwrap();
    let mut preset = preset(false);
    preset["fields_ordered"].as_array_mut().unwrap().push(json!({ "name": "${DNP}", "label": "DNP", "show": true, "group_by": false }));
    let table = engine.query("symbol.fields_table", &json!({ "preset": preset })).unwrap();
    let names: Vec<&str> = table["columns"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
    let column = names.iter().position(|name| *name == "${DNP}").unwrap();
    let rows = table["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    let state = |reference: &str| {
        let row = rows.iter().find(|row| row["cells"][0].as_str() == Some(reference)).unwrap();
        (row["cells"][column].as_str().unwrap().to_owned(), row["inherited"][column].as_bool().unwrap())
    };
    assert_eq!(state("R1"), ("0".to_owned(), false));
    assert_eq!(state("R2"), ("1".to_owned(), true));
}
