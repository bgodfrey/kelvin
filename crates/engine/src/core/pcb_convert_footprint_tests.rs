use serde_json::json;

use crate::pcb::footprint::Footprint;
use crate::pcb::item::Drawing;
use crate::pcb::shape::ShapeType;

use super::footprint_edit::tests::write_library_project;
use super::{Call, DocId, Engine};

const RECT: &str = "dddddddd-0000-4000-8000-000000000010";
const PAD: &str = "dddddddd-0000-4000-8000-000000000003";
const FOOTPRINT: &str = "(footprint \"R\" (version 20241229) (generator \"pcbnew\") (layer \"F.Cu\") \
     (property \"Reference\" \"REF**\" (at 0 -2 0) (layer \"F.SilkS\") (uuid \"dddddddd-0000-4000-8000-000000000001\") \
     (effects (font (size 1 1) (thickness 0.15)))) \
     (property \"Value\" \"R\" (at 0 2 0) (layer \"F.Fab\") (uuid \"dddddddd-0000-4000-8000-000000000002\") \
     (effects (font (size 1 1) (thickness 0.15)))) \
     (attr smd) \
     (fp_rect (start -3 -3) (end 3 3) (stroke (width 0.1) (type solid)) (fill no) (layer \"F.SilkS\") (uuid \"dddddddd-0000-4000-8000-000000000010\")) \
     (pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (uuid \"dddddddd-0000-4000-8000-000000000003\")))";

fn call(command: &str, args: serde_json::Value) -> Call {
    Call { command: command.to_string(), args }
}

fn library_footprint(name: &str) -> Engine {
    let dir = crate::test_ref::scratch(&format!("convert-fp-{name}"));
    write_library_project(&dir, FOOTPRINT);
    std::fs::write(
        dir.join("p.kicad_pcb"),
        "(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)) (setup (pad_to_mask_clearance 0)))",
    )
    .unwrap();
    let mut engine = Engine::open(&dir.join("p.kicad_pro")).unwrap();
    engine.apply_batch(&[call("footprint.edit", json!({ "footprint": "Test:R" }))]).unwrap();
    engine
}

fn footprint(engine: &Engine) -> &Footprint {
    engine.design().footprint(engine.design().document("Test:R").unwrap())
}

fn kinds(footprint: &Footprint) -> Vec<ShapeType> {
    footprint.drawings.iter().filter_map(|drawing| if let Drawing::Shape(shape) = drawing { Some(shape.base.shape) } else { None }).collect()
}

fn run(engine: &mut Engine, command: &str, args: serde_json::Value) -> Result<(), String> {
    engine.apply_batch(&[call(command, args)]).map(|_| ()).map_err(|error| format!("{error:?}"))
}

#[test]
fn a_pad_and_a_rectangle_of_the_open_footprint_convert_into_polygons_inside_it() {
    let mut engine = library_footprint("polygon");
    let before = engine.design().render(DocId::Board);
    run(&mut engine, "board_item.convert_to_polygon", json!({ "ids": [PAD], "layer": "F.SilkS" })).unwrap();
    assert!(footprint(&engine).pads.is_empty(), "the pad is the original and goes with the conversion");
    assert_eq!(kinds(footprint(&engine)), [ShapeType::Rectangle, ShapeType::Poly]);
    let Some(Drawing::Shape(poly)) = footprint(&engine).drawings.iter().find(|drawing| matches!(drawing, Drawing::Shape(shape) if shape.base.shape == ShapeType::Poly)) else { panic!("a polygon") };
    let points: Vec<_> = poly.base.poly[0][0].points.iter().map(|point| (point.x, point.y)).collect();
    assert!(points.iter().all(|&(x, y)| (-1_500_000..=-500_000).contains(&x) && (-500_000..=500_000).contains(&y)), "the polygon is the pad outline in the footprint frame: {points:?}");
    assert!(engine.design().pcb().drawings.is_empty(), "nothing lands on the board");
    engine.undo().unwrap();
    assert_eq!(footprint(&engine).pads.len(), 1);
    assert_eq!(engine.design().render(DocId::Board), before);

    run(&mut engine, "board_item.convert_to_polygon", json!({ "ids": [RECT], "layer": "F.Fab", "delete_originals": false })).unwrap();
    assert_eq!(kinds(footprint(&engine)), [ShapeType::Rectangle, ShapeType::Poly]);
}

#[test]
fn a_rectangle_of_the_open_footprint_converts_into_a_rule_area_inside_it() {
    let mut engine = library_footprint("rule-area");
    run(&mut engine, "board_item.convert_to_rule_area", json!({ "ids": [RECT], "layer": "F.Cu", "delete_originals": false })).unwrap();
    assert_eq!(footprint(&engine).zones.len(), 1);
    assert!(footprint(&engine).zones[0].is_rule_area);
    assert!(engine.design().pcb().zones.is_empty());
}
