use serde_json::json;

use crate::geom::V2;
use crate::sch::items::LineLayer;
use crate::sch::screen::SchItem;
use crate::sch::shape::ShapeKind;

use super::sheet_fixture_tests::{open_sheet, root_items};
use super::{Call, Engine};

const ROOT: &str = "dddddddd-0000-4000-8000-0000000000ff";
const TWO_SQUARES: &str = r##"<svg width="20mm" height="10mm" viewBox="0 0 20 10"><rect x="2" y="2" width="4" height="4" fill="#ff0000"/><rect x="12" y="3" width="4" height="4" fill="#00ff00"/></svg>"##;
const LINE: &str = "0\nSECTION\n2\nENTITIES\n0\nLINE\n8\n0\n10\n1.0\n20\n2.0\n11\n4.0\n21\n6.0\n0\nENDSEC\n0\nEOF\n";

fn sheet(name: &str) -> Engine {
    let dir = crate::test_ref::scratch(&format!("sch-import-graphics-{name}"));
    std::fs::write(dir.join("two.svg"), TWO_SQUARES).unwrap();
    std::fs::write(dir.join("line.dxf"), LINE).unwrap();
    open_sheet(&dir.join("t.kicad_sch"), ROOT, "", "")
}

fn run(engine: &mut Engine, args: serde_json::Value) {
    engine.apply_batch(&[Call { command: "graphics.import".to_string(), args }]).unwrap();
}

#[test]
fn an_svg_import_makes_one_polygon_for_each_shape_and_the_point_moves_all_of_them() {
    let mut engine = sheet("svg");
    run(&mut engine, json!({ "document": "t.kicad_sch", "file": "two.svg" }));
    let plain: Vec<Vec<V2>> = root_items(&engine).iter().filter_map(|item| if let SchItem::Shape(shape) = item { Some(shape.points.clone()) } else { None }).collect();
    assert_eq!(plain.len(), 2);
    assert!(plain.iter().all(|points| points.len() == 5 && points[0] == points[4]));
    assert_eq!((plain[0].iter().map(|p| p.x).min(), plain[0].iter().map(|p| p.y).min()), (Some(20_000), Some(20_000)));
    engine.undo().unwrap();
    assert!(root_items(&engine).is_empty());

    run(&mut engine, json!({ "document": "t.kicad_sch", "file": "two.svg", "at": [2_540_000, 5_080_000] }));
    let moved: Vec<Vec<V2>> = root_items(&engine).iter().filter_map(|item| if let SchItem::Shape(shape) = item { Some(shape.points.clone()) } else { None }).collect();
    assert_eq!((moved[0].iter().map(|p| p.x).min(), moved[0].iter().map(|p| p.y).min()), (Some(20_000 + 25_400), Some(20_000 + 50_800)));
}

#[test]
fn a_dxf_line_becomes_a_graphic_line_in_the_unit_of_the_option() {
    let mut engine = sheet("dxf");
    run(&mut engine, json!({ "document": "t.kicad_sch", "file": "line.dxf", "units": "Inches" }));
    let lines: Vec<_> = root_items(&engine).into_iter().filter_map(|item| if let SchItem::Line(line) = item { Some(line) } else { None }).collect();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].layer, LineLayer::Notes);
    assert_eq!((lines[0].start, lines[0].end), (V2::new(254_000, -508_000), V2::new(1_016_000, -1_524_000)));
    assert!(root_items(&engine).iter().all(|item| !matches!(item, SchItem::Shape(shape) if shape.kind != ShapeKind::Poly)));
}

#[test]
fn an_import_refuses_a_bad_scale_a_wrong_type_and_a_missing_file() {
    let mut engine = sheet("refused");
    for (file, scale, message) in [("two.svg", 0.0, "positive"), ("a.png", 1.0, "no plugin"), ("none.svg", 1.0, "Could not read")] {
        let error = engine.apply_batch(&[Call { command: "graphics.import".to_string(), args: json!({ "document": "t.kicad_sch", "file": file, "scale": scale }) }]).unwrap_err();
        assert!(error.to_string().contains(message), "{error}");
    }
}
