
use serde_json::{Value, json};

use crate::core::sch_import_tests::{call, project};
use crate::core::Engine;
use super::super::sheet_fixture_tests::open_sheet;

const ROOT: &str = "dddddddd-0000-4000-8000-0000000000ff";
const CHILD: &str = "dddddddd-0000-4000-8000-0000000000fe";
const TEXT: &str = "dddddddd-0000-4000-8000-000000000011";
const GROUP: &str = "dddddddd-0000-4000-8000-000000000012";

fn pane(engine: &Engine, tab: &str, query: &str, extra: Value) -> Vec<Vec<String>> {
    let mut args = json!({ "tab": tab, "query": query });
    for (name, value) in extra.as_object().into_iter().flatten() {
        args[name] = value.clone();
    }
    let answer = engine.query("schematic.search", &args).unwrap();
    answer["rows"].as_array().unwrap().iter().map(|row| row["cells"].as_array().unwrap().iter().map(|cell| cell.as_str().unwrap().to_string()).collect()).collect()
}

fn columns(engine: &Engine, tab: &str) -> Vec<String> {
    let answer = engine.query("schematic.search", &json!({ "tab": tab })).unwrap();
    answer["columns"].as_array().unwrap().iter().map(|name| name.as_str().unwrap().to_string()).collect()
}

#[test]
fn the_tabs_list_the_symbols_power_symbols_texts_and_labels_that_the_text_matches() {
    let (_dir, mut engine) = project("search-tabs");
    engine
        .apply_batch(&[
            call("symbol.place", json!({ "document": "p.kicad_sch", "lib_id": "Device:R", "at": [50_800_000, 25_400_000], "annotate": true })),
            call("symbol.place", json!({ "document": "p.kicad_sch", "lib_id": "power:+5V", "at": [76_200_000, 25_400_000], "annotate": true })),
            call("label.add", json!({ "document": "p.kicad_sch", "text": "NET1", "at": [25_400_000, 50_800_000] })),
            call("text.add", json!({ "document": "p.kicad_sch", "text": "see NET1", "at": [25_400_000, 76_200_000] })),
        ])
        .unwrap();

    assert_eq!(
        columns(&engine, "symbols"),
        ["Reference", "Value", "Footprint", "Page", "X", "Y", "Excl. Sim", "Excl. BOM", "Excl. Board", "Excl. Pos Files", "DNP", "Library Link", "Library Description"]
    );
    let symbols = pane(&engine, "symbols", "", json!({}));
    assert_eq!(symbols.len(), 1, "a power symbol is not on the symbols tab");
    assert_eq!(&symbols[0][..6], ["R1", "R", "", "1", "50.80 mm", "25.40 mm"]);
    assert_eq!(&symbols[0][6..11], [" ", " ", " ", " ", " "]);
    assert_eq!(symbols[0][11], "Device:R");
    assert_eq!(symbols[0][12], "Resistor");

    assert_eq!(columns(&engine, "power"), ["Reference", "Value", "Page", "X", "Y"]);
    let power = pane(&engine, "power", "", json!({}));
    assert_eq!((power.len(), power[0][1].as_str(), power[0][2].as_str()), (1, "+5V", "1"));
    assert!(pane(&engine, "power", "gnd", json!({})).is_empty());

    assert_eq!(pane(&engine, "symbols", "r?", json!({})).len(), 1);
    assert!(pane(&engine, "symbols", "nosuch", json!({})).is_empty());
    assert!(pane(&engine, "symbols", "resistor", json!({})).is_empty(), "the description is a hidden field");
    assert_eq!(pane(&engine, "symbols", "resistor", json!({ "search_hidden_fields": true })).len(), 1);
    assert_eq!(pane(&engine, "symbols", "device:r", json!({ "search_metadata": true })).len(), 1, "the library link is metadata");
    assert!(pane(&engine, "symbols", "device:r", json!({})).is_empty());

    assert_eq!(columns(&engine, "labels"), ["Type", "Name", "Page", "X", "Y"]);
    let labels = pane(&engine, "labels", "net", json!({}));
    assert_eq!(labels, [["Local", "NET1", "1", "25.40 mm", "50.80 mm"]]);
    assert_eq!(columns(&engine, "text"), ["Type", "Text", "Page", "X", "Y"]);
    assert_eq!(pane(&engine, "text", "net", json!({})), [["Text", "see NET1", "1", "25.40 mm", "76.20 mm"]], "the text tab lists texts, not labels");
    assert_eq!(pane(&engine, "labels", "", json!({ "units": "mil" }))[0][3], "1000 mils");
}

#[test]
fn a_sheet_used_twice_lists_each_item_once_for_each_sheet_path_with_its_page_and_the_group_has_its_centre() {
    let dir = crate::test_ref::scratch("search-groups");
    let head = |uuid: &str| format!("(kicad_sch (version 20260306) (generator \"eeschema\") (generator_version \"10.0\") (uuid \"{uuid}\") (paper \"A4\") (lib_symbols)");
    let sheet = |name: &str, at: f64, id: u32| {
        format!(
            "(sheet (at {at} 25.4) (size 25.4 12.7) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no) (fields_autoplaced yes) \
             (stroke (width 0.1524) (type solid)) (fill (color 0 0 0 0.0)) (uuid \"dddddddd-0000-4000-8000-0000000003{id:02x}\") \
             (property \"Sheetname\" \"{name}\" (at {at} 24.7 0) (effects (font (size 1.27 1.27)) (justify left bottom))) \
             (property \"Sheetfile\" \"child.kicad_sch\" (at {at} 38.6 0) (effects (font (size 1.27 1.27)) (justify left top))) \
             (instances (project \"t\" (path \"/{ROOT}\" (page \"{}\")))))",
            id + 1
        )
    };
    std::fs::write(
        dir.join("child.kicad_sch"),
        format!(
            "{} (text \"On ${{SHEETNAME}}\" (exclude_from_sim no) (at 50.8 50.8 0) (effects (font (size 1.27 1.27)) (justify left bottom)) (uuid \"{TEXT}\")) (group \"Power stage\" (uuid \"{GROUP}\") (members \"{TEXT}\")) (embedded_fonts no))\n",
            head(CHILD)
        ),
    )
    .unwrap();
    let root = dir.join("t.kicad_sch");
    std::fs::write(&root, format!("{} {} {} (embedded_fonts no))\n", head(ROOT), sheet("A", 25.4, 1), sheet("B", 76.2, 2))).unwrap();
    let engine = Engine::open(&root).unwrap();

    let texts = pane(&engine, "text", "", json!({}));
    assert_eq!(texts.len(), 2, "one row for each sheet path");
    let pages: Vec<&str> = texts.iter().map(|row| row[2].as_str()).collect();
    assert_eq!(pages, ["2", "3"]);
    let shown: Vec<&str> = texts.iter().map(|row| row[1].as_str()).collect();
    assert_eq!(shown, ["On A", "On B"], "the text variable resolves on the sheet path of the row");

    let groups = pane(&engine, "groups", "power", json!({}));
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0][0], "Power stage");
    assert!(groups.iter().all(|row| row[2].ends_with("mm") && row[3].ends_with("mm")), "{groups:?}");
    assert!(pane(&engine, "groups", "nosuch", json!({})).is_empty());
}

#[test]
fn a_symbol_whose_library_symbol_is_missing_is_on_the_symbols_tab_even_when_its_link_names_a_power_symbol() {
    let dir = crate::test_ref::scratch("search-missing");
    let symbol = "(symbol (lib_id \"power:+5V\") (at 50.8 50.8 0) (unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no) (uuid \"dddddddd-0000-4000-8000-000000000021\") \
                  (property \"Reference\" \"#PWR01\" (at 50.8 45.72 0) (effects (font (size 1.27 1.27)))) (property \"Value\" \"+5V\" (at 50.8 55.88 0) (effects (font (size 1.27 1.27)))) \
                  (instances (project \"t\" (path \"/dddddddd-0000-4000-8000-0000000000ff\" (reference \"#PWR01\") (unit 1)))))";
    let root = dir.join("t.kicad_sch");
    let engine = open_sheet(&root, ROOT, "", &symbol);
    let symbols = pane(&engine, "symbols", "", json!({}));
    assert_eq!(symbols.len(), 1, "the symbol has no library symbol, so it is not a power symbol");
    assert_eq!(&symbols[0][..2], ["#PWR01", "+5V"]);
    assert!(pane(&engine, "power", "", json!({})).is_empty());
}
