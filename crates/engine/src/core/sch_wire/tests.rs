// Port of KiCad 10.0.8 qa/tests/eeschema/test_junction_place.cpp, and a case for SCH_EDIT_TOOL::DoDelete with
// SCH_EDIT_FRAME::DeleteJunction, whose wire merge no gate sees.

use std::path::PathBuf;

use serde_json::json;

use crate::geom::V2;
use crate::sch::screen::SchItem;
use crate::sch::wires;

use super::super::sheet_fixture_tests::write_sheet;
use super::super::{Call, Engine};

const H1: &str = "bbbbbbbb-0000-4000-8000-000000000001";
const V1: &str = "bbbbbbbb-0000-4000-8000-000000000002";
const V2_ID: &str = "bbbbbbbb-0000-4000-8000-000000000003";

fn scratch(name: &str, items: &str) -> PathBuf {
    let dir = crate::test_ref::scratch(&format!("sch-wire-{name}"));
    let file = dir.join("t.kicad_sch");
    write_sheet(&file, "bbbbbbbb-0000-4000-8000-0000000000ff", "", items);
    file
}

fn wire(id: &str, start: (i32, i32), end: (i32, i32)) -> String {
    let mm = |iu: i32| iu as f64 / 10_000.0;
    format!(
        "(wire (pts (xy {} {}) (xy {} {})) (stroke (width 0) (type default)) (uuid \"{id}\"))",
        mm(start.0),
        mm(start.1),
        mm(end.0),
        mm(end.1)
    )
}

fn junction(id: &str, at: (i32, i32)) -> String {
    format!("(junction (at {} {}) (diameter 0) (color 0 0 0 0) (uuid \"{id}\"))", at.0 as f64 / 10_000.0, at.1 as f64 / 10_000.0)
}

fn call(command: &str, args: serde_json::Value) -> Call {
    Call { command: command.to_string(), args }
}

fn items(engine: &Engine) -> &[SchItem] {
    let design = engine.design();
    &design.screen(design.documents()[0]).items
}

#[test]
fn crossing_segments_keep_junction() {
    let lines = [wire(H1, (-100, 0), (100, 0)), wire(V1, (0, -100), (0, 100)), wire(V2_ID, (20, -100), (20, 100))].join(" ");
    let mut engine = Engine::open(&scratch("crossing", &lines)).unwrap();
    let j1 = "bbbbbbbb-0000-4000-8000-000000000010";
    engine.apply_batch(&[call("item.add", json!({ "document": "t.kicad_sch", "text": junction(j1, (0, 0)) }))]).unwrap();
    assert!(items(&engine).iter().any(|item| matches!(item, SchItem::Junction(j) if j.position == V2::ZERO)));

    let batch = [
        call("item.replace", json!({ "id": H1, "text": wire(H1, (-100, 0), (20, 0)) })),
        call("item.add", json!({ "document": "t.kicad_sch", "text": wire("bbbbbbbb-0000-4000-8000-000000000011", (20, 0), (100, 0)) })),
        call("item.replace", json!({ "id": V2_ID, "text": wire(V2_ID, (20, -100), (20, 0)) })),
        call("item.add", json!({ "document": "t.kicad_sch", "text": wire("bbbbbbbb-0000-4000-8000-000000000012", (20, 0), (20, 100)) })),
        call("item.add", json!({ "document": "t.kicad_sch", "text": junction("bbbbbbbb-0000-4000-8000-000000000013", (20, 0)) })),
    ];
    engine.apply_batch(&batch).unwrap();
    let design = engine.design();
    let screen = design.screen(design.documents()[0]);
    let point = V2::new(20, 0);
    assert!(wires::is_explicit_junction(&screen.items, &screen.lib_symbols, point));
    assert_eq!(wires::buses_and_wires(&screen.items, point, false).len(), 4);
}

#[test]
fn deleting_the_stem_of_a_tee_removes_its_junction_and_merges_the_bar() {
    let stem = "bbbbbbbb-0000-4000-8000-000000000021";
    let tee = [
        wire(H1, (-1000, 0), (0, 0)),
        wire(V1, (0, 0), (1000, 0)),
        wire(stem, (0, 0), (0, 1000)),
        junction("bbbbbbbb-0000-4000-8000-000000000020", (0, 0)),
    ]
    .join(" ");
    let mut engine = Engine::open(&scratch("tee", &tee)).unwrap();
    engine.apply_batch(&[call("item.delete", json!({ "ids": [stem] }))]).unwrap();
    let left: Vec<(V2, V2)> = items(&engine)
        .iter()
        .filter_map(|item| match item {
            SchItem::Line(line) => Some((line.start, line.end)),
            _ => None,
        })
        .collect();
    assert_eq!(left.len(), 1);
    assert!(left[0] == (V2::new(-1000, 0), V2::new(1000, 0)) || left[0] == (V2::new(1000, 0), V2::new(-1000, 0)));
    assert!(!items(&engine).iter().any(|item| matches!(item, SchItem::Junction(_))));
}
