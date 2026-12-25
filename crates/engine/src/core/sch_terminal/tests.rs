use std::path::PathBuf;

use serde_json::json;

use super::super::sheet_fixture_tests::open_sheet;
use super::super::Engine;

fn engine() -> Engine {
    let dir = crate::test_ref::scratch("sch-terminal-a-wire-ends");
    let file: PathBuf = dir.join("t.kicad_sch");
    open_sheet(
        &file,
        "cccccccc-0000-4000-8000-0000000000ff",
        "",
        "(wire (pts (xy 0 0) (xy 12.7 0)) (stroke (width 0) (type default)) (uuid \"cccccccc-0000-4000-8000-000000000001\")) (bus (pts (xy 0 25.4) \
         (xy 12.7 25.4)) (stroke (width 0) (type default)) (uuid \"cccccccc-0000-4000-8000-000000000002\"))",
    )
}

fn terminal(engine: &Engine, at: [i64; 2], layer: &str) -> bool {
    engine.query("terminal.point", &json!({ "document": "t.kicad_sch", "at": at, "layer": layer })).unwrap()["terminal"].as_bool().unwrap()
}

#[test]
fn a_wire_ends_on_a_wire_and_a_bus_on_a_bus_but_not_across_layers() {
    let engine = engine();
    assert!(terminal(&engine, [6_350_000, 0], "wire"));
    assert!(!terminal(&engine, [6_350_000, 1_270_000], "wire"));
    assert!(terminal(&engine, [6_350_000, 25_400_000], "bus"));
    assert!(!terminal(&engine, [6_350_000, 25_400_000], "wire"));
    assert!(!terminal(&engine, [6_350_000, 0], "bus"));
}
