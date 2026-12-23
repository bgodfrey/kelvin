use serde_json::{Value, json};

use crate::geom::V2;
use crate::pcb::footprint::Footprint;

use crate::core::pcb_tests::{board, call};
use crate::core::Engine;

const OUTLINE: &str = "(gr_rect (start 0 0) (end 40 30) (stroke (width 0.1) (type default)) (fill no) (layer \"Edge.Cuts\") (uuid \"dddddddd-0000-4000-8000-000000000090\"))";

fn uuid(number: u32) -> String {
    format!("dddddddd-0000-4000-8000-{number:012}")
}

fn part(reference: &str, number: u32, at: (f64, f64), courtyard: (f64, f64), pads: &[(&str, (f64, f64), &str)], extra: &str) -> String {
    let mut text = format!(
        "(footprint \"{reference}\" (layer \"F.Cu\") (uuid \"{}\") (at {} {}) {extra} \
         (property \"Reference\" \"{reference}\" (at 0 -4 0) (layer \"F.Fab\") (uuid \"{}\") (effects (font (size 1 1) (thickness 0.15)))) \
         (fp_rect (start -{} -{}) (end {} {}) (stroke (width 0.05) (type solid)) (fill no) (layer \"F.CrtYd\") (uuid \"{}\"))",
        uuid(number),
        at.0,
        at.1,
        uuid(number + 1),
        courtyard.0,
        courtyard.1,
        courtyard.0,
        courtyard.1,
        uuid(number + 2)
    );
    for (index, (name, place, net)) in pads.iter().enumerate() {
        text.push_str(&format!("(pad \"{name}\" smd rect (at {} {}) (size 0.8 0.8) (layers \"F.Cu\") (net \"{net}\") (uuid \"{}\"))", place.0, place.1, uuid(number + 3 + index as u32)));
    }
    text.push(')');
    text
}

fn chip(extra: &str) -> String {
    part("U1", 100, (20.0, 15.0), (6.0, 4.0), &[("1", (-5.0, -3.0), "VCC"), ("4", (5.0, -3.0), "VCC"), ("5", (0.0, 3.0), "GND"), ("6", (-5.0, 3.0), "SIG")], extra)
}

fn cap(reference: &str, number: u32, at: (f64, f64)) -> String {
    part(reference, number, at, (1.2, 0.8), &[("1", (-0.5, 0.0), "VCC"), ("2", (0.5, 0.0), "GND")], "")
}

fn decoupled_board() -> Engine {
    board("decouple", &format!("{OUTLINE}{}{}{}", chip(""), cap("C1", 200, (36.0, 5.0)), cap("C2", 300, (36.0, 25.0))))
}

fn footprint<'a>(engine: &'a Engine, reference: &str) -> &'a Footprint {
    engine.design().pcb().footprints.iter().find(|footprint| footprint.reference() == reference).unwrap()
}

fn pad_of<'a>(engine: &'a Engine, reference: &str, number: &str) -> V2 {
    footprint(engine, reference).pads.iter().find(|pad| pad.number == number).unwrap().pos
}

fn nm(distance: V2) -> f64 {
    f64::from(distance.x).hypot(f64::from(distance.y)) / 1e6
}

fn run(engine: &mut Engine, command: &str, args: Value) -> Value {
    engine.apply_batch(&[call(command, args)]).unwrap().output.remove(0)
}

fn extent(engine: &Engine, reference: &str, half: (f64, f64)) -> (f64, f64, f64, f64) {
    let at = footprint(engine, reference);
    let turned = (at.orient.degrees().abs() as i64 % 180) == 90;
    let (w, h) = if turned { (half.1, half.0) } else { half };
    let (x, y) = (f64::from(at.pos.x) / 1e6, f64::from(at.pos.y) / 1e6);
    (x - w, y - h, x + w, y + h)
}

fn overlap(a: (f64, f64, f64, f64), b: (f64, f64, f64, f64)) -> bool {
    a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3
}

#[test]
fn each_decoupling_capacitor_takes_its_own_power_pin_not_the_ground_pin_and_clears_the_part() {
    let mut engine = decoupled_board();
    let before = (footprint(&engine, "C1").pos, footprint(&engine, "C2").pos);
    let depth = engine.undo_depth();
    let output = run(&mut engine, "board.decouple", json!({ "ic": "U1", "caps": ["C1", "C2"], "max_dist_mm": 3 }));
    let pins: Vec<&str> = output["placed"].as_array().unwrap().iter().map(|row| row["pin"].as_str().unwrap()).collect();
    assert_eq!(pins, ["U1.4", "U1.1"], "C1 is nearest to pin 4; C2 then takes the pin that is left: {output}");
    assert!(output.get("left").is_none(), "{output}");
    for (reference, pin) in [("C1", "4"), ("C2", "1")] {
        let reach = nm(pad_of(&engine, reference, "1") - pad_of(&engine, "U1", pin));
        assert!(reach < 3.0, "{reference} pad 1 is {reach} mm from U1.{pin}: {output}");
        assert!(!overlap(extent(&engine, reference, (1.2, 0.8)), extent(&engine, "U1", (6.0, 4.0))), "{reference} sits on the courtyard of U1");
    }
    assert_ne!(before, (footprint(&engine, "C1").pos, footprint(&engine, "C2").pos));
    assert_eq!(engine.undo_depth(), depth + 1);
    engine.undo().unwrap();
    assert_eq!(before, (footprint(&engine, "C1").pos, footprint(&engine, "C2").pos));
}

#[test]
fn a_group_beside_an_anchor_keeps_clear_of_the_anchor_and_a_locked_part_is_refused() {
    let mut engine = board("group-anchor", &format!("{OUTLINE}{}{}{}", chip(""), cap("C1", 200, (36.0, 5.0)), part("C2", 300, (36.0, 25.0), (1.2, 0.8), &[("1", (-0.5, 0.0), "VCC"), ("2", (0.5, 0.0), "GND")], "(locked yes)")));
    let error = engine.apply_batch(&[call("board.place_group", json!({ "parts": ["C1", "C2"], "anchor": "U1", "side": "E" }))]).unwrap_err().error.to_string();
    assert!(error.contains("C2 is locked"), "{error}");
    let output = run(&mut engine, "board.place_group", json!({ "parts": ["C1"], "anchor": "U1", "side": "E", "spacing_mm": 1 }));
    let (left, _, _, _) = extent(&engine, "C1", (1.2, 0.8));
    assert!(left >= 26.0 + 0.9, "C1 starts at least the spacing right of the courtyard of U1, which ends at x 26: {output}");
    assert!(!overlap(extent(&engine, "C1", (1.2, 0.8)), extent(&engine, "U1", (6.0, 4.0))));
}

#[test]
fn a_part_in_the_channel_is_nudged_out_but_connectors_and_locked_parts_stay() {
    let blocker = part("R1", 200, (20.0, 15.0), (1.0, 0.6), &[("1", (-0.5, 0.0), "A"), ("2", (0.5, 0.0), "B")], "");
    let connector = part("J1", 300, (28.0, 15.0), (1.0, 0.6), &[("1", (0.0, 0.0), "C")], "");
    let pinned = part("R2", 400, (12.0, 15.0), (1.0, 0.6), &[("1", (-0.5, 0.0), "D"), ("2", (0.5, 0.0), "E")], "(locked yes)");
    let mut engine = board("channel", &format!("{OUTLINE}{blocker}{connector}{pinned}"));
    let before = (footprint(&engine, "R1").pos, footprint(&engine, "J1").pos, footprint(&engine, "R2").pos);
    let output = run(&mut engine, "board.open_channel", json!({ "from_mm": [5, 15], "to_mm": [35, 15], "width_mm": 0.6 }));
    let moved: Vec<&str> = output["moved"].as_array().unwrap().iter().map(|row| row["ref"].as_str().unwrap()).collect();
    assert_eq!(moved, ["R1"], "{output}");
    let (_, top, _, bottom) = extent(&engine, "R1", (1.0, 0.6));
    assert!(top >= 15.3 || bottom <= 14.7, "R1 is out of the corridor of 0.6 mm around y 15: {output}");
    assert_eq!((footprint(&engine, "J1").pos, footprint(&engine, "R2").pos), (before.1, before.2));
    assert_eq!(output["clear"], json!(false), "the connector and the locked part still lie in the corridor and are left: {output}");
    let stays: Vec<&str> = output["left"].as_array().unwrap().iter().map(|row| row["what"].as_str().unwrap()).collect();
    assert_eq!(stays, ["J1 in the corridor", "R2 in the corridor"], "{output}");
}
