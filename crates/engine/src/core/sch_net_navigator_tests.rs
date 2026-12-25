
use serde_json::{Value, json};

use super::sheet_fixture_tests::open_sheet;
use super::Engine;

const ROOT: &str = "dddddddd-0000-4000-8000-0000000000ff";

fn wire(from: (f64, f64), to: (f64, f64), id: u32) -> String {
    format!("(wire (pts (xy {} {}) (xy {} {})) (stroke (width 0) (type default)) (uuid \"dddddddd-0000-4000-8000-0000000001{id:02x}\"))", from.0, from.1, to.0, to.1)
}

fn label(text: &str, at: (f64, f64), id: u32) -> String {
    format!("(label \"{text}\" (at {} {} 0) (effects (font (size 1.27 1.27)) (justify left bottom)) (uuid \"dddddddd-0000-4000-8000-0000000002{id:02x}\"))", at.0, at.1)
}

fn engine() -> Engine {
    let dir = crate::test_ref::scratch("net-navigator");
    let file = dir.join("t.kicad_sch");
    let items = [
        wire((25.4, 25.4), (50.8, 25.4), 1),
        label("SIG", (25.4, 25.4), 1),
        wire((101.6, 25.4), (127.0, 25.4), 2),
        label("SIG", (127.0, 25.4), 2),
        wire((25.4, 76.2), (50.8, 76.2), 3),
        label("OTHER", (25.4, 76.2), 3),
    ];
    open_sheet(&file, ROOT, "", &items.join(" "))
}

fn tree(engine: &Engine, args: Value) -> Value {
    engine.query("schematic.net_navigator", &args).unwrap()
}

fn names(tree: &Value) -> Vec<String> {
    let mut names: Vec<String> = tree["nets"].as_array().unwrap().iter().map(|net| net["name"].as_str().unwrap().to_owned()).collect();
    names.sort();
    names
}

fn items(net: &Value) -> Vec<String> {
    net["sheets"][0]["items"].as_array().unwrap().iter().map(|item| item["text"].as_str().unwrap().to_owned()).collect()
}

#[test]
fn net_navigator_tree_cases() {
    let cases: [(&str, fn()); 4] = [("the_tree_lists_each_named_net_with_its_sheet_and_the_items_sorted_by_text", || {
                let engine = engine();
                let all = tree(&engine, json!({}));
                assert_eq!(all["root"], "Nets");
                assert_eq!(names(&all), ["/OTHER", "/SIG"]);
                let sig = all["nets"].as_array().unwrap().iter().find(|net| net["name"] == "/SIG").unwrap();
                assert_eq!(sig["sheets"].as_array().unwrap().len(), 1);
                assert_eq!(sig["sheets"][0]["path"], "t");
                assert_eq!(items(sig), ["Label 'SIG' at (127 mm, 25.4 mm)", "Label 'SIG' at (25.4 mm, 25.4 mm)"]);
                assert!(sig["expanded"].as_bool().unwrap(), "a schematic of one sheet expands the sheet");
                        }),
        ("the_units_of_the_item_texts_follow_the_option", || {
                let engine = engine();
                let all = tree(&engine, json!({ "units": "mils", "filter": "OTHER" }));
                assert_eq!(items(&all["nets"][0]), ["Label 'OTHER' at (1000 mils, 3000 mils)"]);
                        }),
        ("the_filter_matches_as_a_wildcard_pattern_or_a_regular_expression", || {
                let engine = engine();
                assert_eq!(names(&tree(&engine, json!({ "filter": "sig" }))), ["/SIG"], "a text without a wildcard is a substring, case ignored");
                assert_eq!(names(&tree(&engine, json!({ "filter": "*O*R" }))), ["/OTHER"]);
                assert_eq!(names(&tree(&engine, json!({ "filter": "^/OTH", "regex": true }))), ["/OTHER"]);
                assert!(names(&tree(&engine, json!({ "filter": "(", "regex": true }))).is_empty(), "an invalid expression matches no net");
                        }),
        ("a_highlighted_net_is_the_root_and_the_filter_does_not_apply", || {
                let engine = engine();
                let one = tree(&engine, json!({ "net": "/SIG", "filter": "OTHER" }));
                assert_eq!(one["root"], "/SIG");
                assert!(one["single_net"].as_bool().unwrap());
                assert_eq!(names(&one), ["/SIG"]);
                        }),
    ];
    crate::test_ref::run_cases(&cases);
}




fn connection_at(engine: &Engine, at: [i64; 2]) -> String {
    engine.query("schematic.connection_at", &json!({ "sheet": 0, "at": at, "slop": 1000 })).unwrap()["net"].as_str().unwrap().to_owned()
}

#[test]
fn the_connection_at_a_point_is_the_net_of_the_wire_or_label_there_and_empty_elsewhere() {
    let engine = engine();
    assert_eq!(connection_at(&engine, [381_000, 254_000]), "/SIG", "on the wire");
    assert_eq!(connection_at(&engine, [254_000, 254_000]), "/SIG", "on the label");
    assert_eq!(connection_at(&engine, [381_000, 762_000]), "/OTHER");
    assert_eq!(connection_at(&engine, [381_000, 500_000]), "", "between the wires");
}
