use kelvin_engine::core::Engine;
use serde_json::{Value, json};

use crate::Mode;
use crate::tests::{go, value};

const CUTOUT_BOARD: &str = r#"(kicad_pcb
	(version 20260206)
	(generator "pcbnew")
	(generator_version "10.0")
	(general (thickness 1.6))
	(paper "A4")
	(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
	(net 0 "")
	(gr_rect (start 100 100) (end 140 130) (stroke (width 0.1) (type default)) (fill no) (layer "Edge.Cuts") (uuid "66666666-6666-6666-6666-666666666660"))
	(gr_line (start 110 110) (end 120 110) (stroke (width 0.1) (type default)) (layer "Edge.Cuts") (uuid "66666666-6666-6666-6666-666666666661"))
	(gr_line (start 120 110) (end 120 120) (stroke (width 0.1) (type default)) (layer "Edge.Cuts") (uuid "66666666-6666-6666-6666-666666666662"))
	(gr_line (start 120 120) (end 110 120) (stroke (width 0.1) (type default)) (layer "Edge.Cuts") (uuid "66666666-6666-6666-6666-666666666663"))
	(gr_line (start 110 120) (end 110 110) (stroke (width 0.1) (type default)) (layer "Edge.Cuts") (uuid "66666666-6666-6666-6666-666666666664"))
)
"#;

#[test]
fn set_outline_keeps_a_cutout_drawn_as_lines_when_asked() {
    let file = crate::testing::scratch("set-outline-keeps").join("t.kicad_pcb");
    std::fs::write(&file, CUTOUT_BOARD).unwrap();
    let mut engine = Engine::open(&file).unwrap();
    let reply = value(go(&mut engine, "return kelvin.board.setOutline({rect: [90, 90, 150, 140], keep_cutouts: true})", Mode::Apply));
    assert_eq!(reply["removed"], json!(1), "only the old outline is deleted: {reply}");
    assert_eq!(value(go(&mut engine, "kelvin.find({kind: \"shape\", layer: \"Edge.Cuts\"}).length", Mode::Apply)), json!(5));
}

const SHAPES_BOARD: &str = r#"(kicad_pcb
	(version 20260206)
	(generator "pcbnew")
	(generator_version "10.0")
	(general (thickness 1.6))
	(paper "A4")
	(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user) (25 "Edge.Cuts" user))
	(net 0 "")
	(gr_poly (pts (xy 100 100) (xy 105 100) (xy 105 105)) (stroke (width 0.15) (type solid)) (fill no) (layer "F.SilkS") (uuid "55555555-5555-5555-5555-555555555551"))
	(gr_line (start 100 100) (end 110 100) (stroke (width 0.2) (type solid)) (layer "F.SilkS") (uuid "55555555-5555-5555-5555-555555555552"))
)
"#;

#[test]
fn set_points_refuses_a_shape_that_would_vanish_and_changes_nothing() {
    let file = crate::testing::scratch("set-points-refused").join("t.kicad_pcb");
    std::fs::write(&file, SHAPES_BOARD).unwrap();
    let mut engine = Engine::open(&file).unwrap();
    let reply = value(go(
        &mut engine,
        r#"const poly = "55555555-5555-5555-5555-555555555551", line = "55555555-5555-5555-5555-555555555552";
const tries = [[poly, [[100, 100], [106, 100], [106, 100], [100, 100]]], [line, [[100, 110], [100, 110]]]];
const refused = tries.map(([id, points]) => kelvin.attempt(() => kelvin.shape.setPoints(id, points)).ok);
return {refused, poly: kelvin.item(poly).points, line: kelvin.item(line).points};"#,
        Mode::Apply,
    ));
    assert_eq!(reply["refused"], json!([false, false]), "{reply}");
    let numbers = |value: &Value| value.as_array().unwrap().iter().filter_map(Value::as_f64).collect::<Vec<_>>();
    assert_eq!(numbers(&reply["poly"]), vec![100.0, 100.0, 105.0, 100.0, 105.0, 105.0], "{reply}");
    assert_eq!(numbers(&reply["line"]), vec![100.0, 100.0, 110.0, 100.0], "{reply}");
}
