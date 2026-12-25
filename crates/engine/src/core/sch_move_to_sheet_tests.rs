use serde_json::json;

use crate::geom::V2;
use crate::sch::items::Line;
use crate::sch::screen::SchItem;

use super::sheet_fixture_tests::{FONT, open_sheet, write_sheet};
use super::{Call, Engine};

const ROOT: &str = "dddddddd-0000-4000-8000-0000000000ff";
const SHEET: &str = "dddddddd-0000-4000-8000-000000000001";
const WIRE: &str = "dddddddd-0000-4000-8000-000000000002";
const TEXT: &str = "dddddddd-0000-4000-8000-000000000003";
const PIN: &str = "dddddddd-0000-4000-8000-000000000004";
const OLD_WIRE: &str = "dddddddd-0000-4000-8000-000000000005";
const MM: i64 = 1_000_000;

fn project(name: &str) -> Engine {
    let dir = crate::test_ref::scratch(&format!("move-to-sheet-{name}"));
    write_sheet(
        &dir.join("s.kicad_sch"),
        "dddddddd-0000-4000-8000-0000000000fe",
        "",
        &format!("(wire (pts (xy 0 0) (xy 10 0)) (stroke (width 0) (type default)) (uuid \"{OLD_WIRE}\"))"),
    );
    let sheet = format!(
        "(sheet (at 100 50) (size 40 30) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no) \
         (stroke (width 0.1524) (type solid)) (fill (color 0 0 0 0.0000)) (uuid \"{SHEET}\") \
         (property \"Sheetname\" \"S\" (at 100 49 0) {FONT}) (property \"Sheetfile\" \"s.kicad_sch\" (at 100 81 0) {FONT}) \
         (pin \"P\" input (at 100 60 180) (uuid \"{PIN}\") {FONT}) \
         (instances (project \"t\" (path \"/{ROOT}\" (page \"2\")))))"
    );
    open_sheet(
        &dir.join("t.kicad_sch"),
        ROOT,
        "",
        &format!("{sheet} (wire (pts (xy 20 20) (xy 30 20)) (stroke (width 0) (type default)) (uuid \"{WIRE}\")) (text \"note\" (exclude_from_sim no) (at 20 40 0) {FONT} (uuid \"{TEXT}\"))"),
    )
}

fn target(engine: &Engine, ids: &[&str], delta: (i64, i64), cursor: (i64, i64), ctrl: bool) -> Option<String> {
    let reply = engine.query("sheet.drop_target", &json!({ "ids": ids, "dx": delta.0 * MM, "dy": delta.1 * MM, "x": cursor.0 * MM, "y": cursor.1 * MM, "ctrl": ctrl })).unwrap();
    reply["sheet"].as_str().map(str::to_owned)
}

fn wires(engine: &Engine, doc: usize) -> Vec<Line> {
    let design = engine.design();
    design.screen(design.documents()[doc]).items.iter().filter_map(|item| if let SchItem::Line(line) = item { Some(line.clone()) } else { None }).collect()
}

#[test]
fn a_move_drops_into_the_sheet_under_the_cursor_or_holding_the_items_and_not_onto_a_pin_or_for_graphics_alone() {
    let engine = project("target");
    let sheet = Some(SHEET.to_string());
    assert_eq!(target(&engine, &[WIRE], (90, 40), (115, 60), false), sheet, "the cursor is in the body");
    assert_eq!(target(&engine, &[WIRE], (90, 40), (0, 0), false), sheet, "the centre of the items is in the body");
    assert_eq!(target(&engine, &[WIRE], (10, 0), (0, 0), false), None, "the items and the cursor are outside");
    assert_eq!(target(&engine, &[WIRE], (80, 40), (115, 60), false), None, "an end of the wire lands on the pin");
    assert_eq!(target(&engine, &[PIN], (10, 0), (115, 60), false), None, "a sheet pin does not drop");
    assert_eq!(target(&engine, &[SHEET], (10, 0), (115, 60), false), None, "a sheet is not its own target");
    assert_eq!(target(&engine, &[TEXT], (90, 20), (115, 60), false), None, "graphics alone need Ctrl");
    assert_eq!(target(&engine, &[TEXT], (90, 20), (115, 60), true), sheet);
}

#[test]
fn the_items_join_the_sheet_at_the_origin_pushed_clear_of_the_items_there_and_undo_brings_them_back() {
    let mut engine = project("drop");
    engine.apply_batch(&[Call { command: "item.move_to_sheet".to_string(), args: json!({ "ids": [WIRE], "sheet": SHEET, "dx": 90 * MM, "dy": 40 * MM }) }]).unwrap();
    assert!(wires(&engine, 0).is_empty(), "the root has no wire");
    let inside = wires(&engine, 1);
    assert_eq!(inside.len(), 2);
    let moved = inside.iter().find(|line| line.uuid.to_string() == WIRE).unwrap();
    assert_eq!(moved.end.x - moved.start.x, 100_000, "the wire keeps its length");
    assert!((moved.start.y - 12_700).abs() < 1_000 && (moved.start.x - 12_700).abs() < 1_000, "the first free place on the 50 mil diagonal: {:?}", moved.start);
    engine.undo().unwrap();
    assert_eq!((wires(&engine, 0).len(), wires(&engine, 1).len()), (1, 1));
    assert_eq!(wires(&engine, 0)[0].start, V2::new(200_000, 200_000));
    let refused = engine.apply_batch(&[Call { command: "item.move_to_sheet".to_string(), args: json!({ "ids": [PIN], "sheet": SHEET, "dx": 0, "dy": 0 }) }]);
    assert!(refused.is_err(), "a sheet pin is refused");
}
