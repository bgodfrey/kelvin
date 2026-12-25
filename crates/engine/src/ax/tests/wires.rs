use serde_json::json;

use super::{rows, scratch};
use crate::core::Engine;

const ROOT: &str = r#"(kicad_sch (version 20250114) (generator "eeschema") (generator_version "9.0") (uuid "eeeeeeee-0000-4000-8000-0000000000ff") (paper "A4")
  (lib_symbols)
  (wire (pts (xy 10.16 20.32) (xy 35.56 20.32)) (stroke (width 0) (type default)) (uuid "aaaaaaaa-0000-4000-8000-000000000001"))
  (label "TOP" (at 10.16 20.32 0) (effects (font (size 1.27 1.27)) (justify left bottom)) (uuid "bbbbbbbb-0000-4000-8000-000000000001"))
  (wire (pts (xy 50.8 50.8) (xy 53.34 54.61)) (stroke (width 0) (type default)) (uuid "aaaaaaaa-0000-4000-8000-000000000002"))
  (bus (pts (xy 10.16 30.48) (xy 35.56 30.48)) (stroke (width 0) (type default)) (uuid "aaaaaaaa-0000-4000-8000-000000000003"))
  (polyline (pts (xy 10.16 40.64) (xy 35.56 40.64)) (stroke (width 0) (type default)) (uuid "aaaaaaaa-0000-4000-8000-000000000004"))
  (sheet (at 100 100) (size 20 10) (stroke (width 0.1524) (type solid)) (fill (color 0 0 0 0.0000)) (uuid "cccccccc-0000-4000-8000-000000000001")
    (property "Sheetname" "A" (at 100 100 0)) (property "Sheetfile" "child.kicad_sch" (at 100 111 0)))
  (sheet (at 140 100) (size 20 10) (stroke (width 0.1524) (type solid)) (fill (color 0 0 0 0.0000)) (uuid "cccccccc-0000-4000-8000-000000000002")
    (property "Sheetname" "B" (at 140 100 0)) (property "Sheetfile" "child.kicad_sch" (at 140 111 0)))
  (sheet_instances (path "/" (page "1")))
)
"#;

const CHILD: &str = r#"(kicad_sch (version 20250114) (generator "eeschema") (generator_version "9.0") (uuid "ffffffff-0000-4000-8000-0000000000ff") (paper "A4")
  (lib_symbols)
  (wire (pts (xy 10.16 20.32) (xy 35.56 20.32)) (stroke (width 0) (type default)) (uuid "dddddddd-0000-4000-8000-000000000001"))
  (label "SIG" (at 10.16 20.32 0) (effects (font (size 1.27 1.27)) (justify left bottom)) (uuid "bbbbbbbb-0000-4000-8000-000000000002"))
)
"#;

fn opened() -> Engine {
    let dir = scratch("wires");
    std::fs::write(dir.join("t.kicad_sch"), ROOT).unwrap();
    std::fs::write(dir.join("child.kicad_sch"), CHILD).unwrap();
    Engine::open(&dir.join("t.kicad_sch")).unwrap()
}

#[test]
fn contract_wire_rows_cover_every_sheet_instance_in_mm_without_buses_or_graphic_lines() {
    let row = |id: &str, sheet: &str, [x1, y1, x2, y2]: [f64; 4]| json!({ "id": id, "sheet": sheet, "x1": x1, "y1": y1, "x2": x2, "y2": y2 });
    let child = "dddddddd-0000-4000-8000-000000000001";
    assert_eq!(
        rows(&opened(), json!({ "kind": "wire" })),
        json!([
            row("aaaaaaaa-0000-4000-8000-000000000001", "/", [10.16, 20.32, 35.56, 20.32]),
            row("aaaaaaaa-0000-4000-8000-000000000002", "/", [50.8, 50.8, 53.34, 54.61]),
            row(child, "/A/", [10.16, 20.32, 35.56, 20.32]),
            row(child, "/B/", [10.16, 20.32, 35.56, 20.32]),
        ])
    );
}

#[test]
fn logic_a_wire_net_is_that_of_its_sheet_instance_and_null_where_there_is_none() {
    let engine = opened();
    assert_eq!(
        rows(&engine, json!({ "kind": "wire", "fields": ["net", "length"] })),
        json!([
            { "net": "/TOP", "length": 25.4 },
            { "net": null, "length": 4.5791 },
            { "net": "/A/SIG", "length": 25.4 },
            { "net": "/B/SIG", "length": 25.4 },
        ])
    );
    assert_eq!(rows(&engine, json!({ "kind": "wire", "net": "/B/*", "fields": ["sheet"] })), json!([{ "sheet": "/B/" }]));
    assert_eq!(rows(&engine, json!({ "kind": "wire", "net": "*", "fields": ["sheet"] })), json!([{ "sheet": "/" }, { "sheet": "/A/" }, { "sheet": "/B/" }]));
}

#[test]
fn logic_box_and_near_measure_the_wire_itself_not_its_bounding_box() {
    let engine = opened();
    assert_eq!(rows(&engine, json!({ "kind": "wire", "box": [52.8, 50.8, 53.3, 51.2], "fields": ["id"] })), json!([]));
    assert_eq!(rows(&engine, json!({ "kind": "wire", "near": [53.34, 50.8], "radius": 3, "fields": ["id"] })), json!([{ "id": "aaaaaaaa-0000-4000-8000-000000000002", "dist": 2.1134 }]));
}
