use kelvin_engine::core::Engine;
use serde_json::{Value, json};

use crate::{Caller, Mode, Script, run};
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
	(zone (net "GND") (layer "B.Cu") (uuid "66666666-6666-6666-6666-666666666665") (hatch edge 0.5) (connect_pads (clearance 0.2)) (min_thickness 0.2) (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3)) (polygon (pts (xy 100.50038 100.50038) (xy 139.49962 100.50038) (xy 139.49962 129.49962) (xy 100.50038 129.49962))) (polygon (pts (xy 101 122) (xy 139 122) (xy 139 128) (xy 101 128))))
	(zone (net "GND") (layer "F.Cu") (uuid "66666666-6666-6666-6666-666666666666") (hatch edge 0.5) (connect_pads (clearance 0.2)) (min_thickness 0.2) (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3)) (polygon (pts (xy 100 100) (xy 130 100) (xy 130 101) (xy 133 101) (xy 133 100) (xy 140 100) (xy 140 130) (xy 100 130))))
	(zone (net "VCC") (layer "F.Cu") (uuid "66666666-6666-6666-6666-666666666667") (hatch edge 0.5) (connect_pads (clearance 0.2)) (min_thickness 0.2) (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3)) (polygon (pts (xy 100 105) (xy 140 105) (xy 140 130) (xy 100 130))))
	(zone (net "VCC") (layer "B.Cu") (uuid "66666666-6666-6666-6666-666666666668") (hatch edge 0.5) (priority 1) (connect_pads (clearance 0.2)) (min_thickness 0.2) (fill (thermal_gap 0.3) (thermal_bridge_width 0.3)) (polygon (pts (xy 122 105) (xy 130 105) (xy 130 115) (xy 122 115))))
)
"#;

#[test]
fn set_outline_keeps_a_cutout_and_the_pours() {
    let file = crate::testing::scratch("set-outline-keeps").join("t.kicad_pcb");
    std::fs::write(&file, CUTOUT_BOARD).unwrap();
    let mut engine = Engine::open(&file).unwrap();
    let script = Script { refill: false, ..Script::agent("return kelvin.board.setOutline({rect: [90, 90, 150, 140], keep_cutouts: true})", Caller::User) };
    let reply = value(run(&mut engine, script, Mode::Apply));
    assert_eq!(reply["removed"], json!(1), "only the old outline is deleted: {reply}");
    assert_eq!(value(go(&mut engine, "kelvin.find({kind: \"shape\", layer: \"Edge.Cuts\"}).length", Mode::Apply)), json!(5));
    assert_eq!([&reply["pours_follow"], &reply["pours_kept"]], [&json!(["GND B.Cu"]), &json!(["GND F.Cu", "VCC F.Cu"])], "a pour with a slot or beside a free strip is not replaced by the board outline: {reply}");
    let mut text = |id: &str| value(go(&mut engine, &format!("kelvin.query(\"item\", {{id: \"66666666-6666-6666-6666-{id}\"}}).text"), Mode::Apply)).to_string();
    let pour = text("666666666665");
    let parts: Vec<&str> = pour.split("(filled_polygon").collect();
    assert!(parts.len() > 1 && parts[0].contains("(xy 150 140)") && parts[0].contains("(xy 139 122)") && parts[1].contains("149."), "the pour that follows has the new outline, its cutout and copper up to the new edge: {pour}");
    let notch = text("666666666666");
    assert!(notch.split("(filled_polygon").next().unwrap().contains("(xy 130 101)"), "the 1 mm notch was lost");
    let unfilled = text("666666666668");
    assert!(unfilled.contains("(xy 122 105)") && !unfilled.contains("(fill yes") && !unfilled.contains("(filled_polygon"), "a zone without a fill gets none: {unfilled}");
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
