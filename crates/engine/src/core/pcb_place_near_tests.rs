use serde_json::{Value, json};

use crate::geom::V2;
use crate::pcb::footprint::Footprint;

use super::pcb_tests::{call, project_with_library_and};
use super::*;

fn outline(x: f64, y: f64) -> String {
    format!("(gr_rect (start 0 0) (end {x} {y}) (stroke (width 0.1) (type default)) (fill no) (layer \"Edge.Cuts\") (uuid \"dddddddd-0000-4000-8000-000000000090\"))")
}

fn part(layer: &str, copper: &str) -> String {
    format!(
        "(footprint \"U\" (layer \"{layer}\") (uuid \"dddddddd-0000-4000-8000-000000000011\") (at 15 15) \
         (property \"Reference\" \"U1\" (at 0 -4 0) (layer \"F.Fab\") (uuid \"dddddddd-0000-4000-8000-000000000012\") (effects (font (size 1 1) (thickness 0.15)))) \
         (pad \"1\" smd rect (at 0 0) (size 1.5 1.5) (layers \"{copper}\") (net \"VCC\") (uuid \"dddddddd-0000-4000-8000-000000000013\")) \
         (pad \"2\" smd rect (at 0 2.5) (size 1.5 1.5) (layers \"{copper}\") (net \"GND\") (uuid \"dddddddd-0000-4000-8000-000000000014\")))"
    )
}

fn place(engine: &mut Engine, args: Value) -> Result<(), String> {
    engine.apply_batch(&[call("board.place_footprint", args)]).map(|_| ()).map_err(|error| error.error.to_string())
}

fn placed(engine: &Engine) -> &Footprint {
    engine.design().pcb().footprints.iter().find(|footprint| footprint.reference() == "R9").expect("R9 is placed")
}

fn near(value: Value) -> Value {
    json!({ "footprint": "Test:R", "reference": "R9", "nets": { "1": "VCC" }, "near": value })
}

#[test]
fn a_footprint_placed_near_a_pad_is_clear_inside_the_board_and_the_same_as_one_placed_there() {
    let text = format!("{}{}", outline(30.0, 30.0), part("F.Cu", "F.Cu"));
    let mut engine = project_with_library_and(&text);
    let applied = engine.apply_batch(&[call("board.place_footprint", near(json!("U1.1")))]).unwrap();
    assert!(applied.output[0]["left"].is_null(), "only the part it is placed beside is in the way, so nothing is left undone: {}", applied.output[0]);
    let found = placed(&engine).clone();
    let connected = found.pads[0].pos - V2::new(15_000_000, 15_000_000);
    assert!(connected.euclidean_norm() < 3_000_000, "pad 1 is beside U1.1: {connected:?}");
    for pad in &engine.design().pcb().footprints[0].pads {
        let gap = pad.pos - found.pads[0].pos;
        assert!(gap.x.abs() >= 1_250_000 || gap.y.abs() >= 1_250_000, "pad 1 is clear of {:?}: {gap:?}", pad.number);
    }
    let mut again = project_with_library_and(&text);
    place(&mut again, near(json!("U1:1"))).unwrap();
    assert_eq!(placed(&again).pos, found.pos, "the same board gives the same spot");

    let mut there = project_with_library_and(&text);
    let mut args = near(Value::Null);
    args["at"] = json!([found.pos.x, found.pos.y]);
    place(&mut there, args).unwrap();
    let places = |footprint: &Footprint| (footprint.pos, footprint.layer, footprint.pads.iter().map(|pad| pad.pos).collect::<Vec<_>>(), footprint.fields.iter().map(|field| field.text.base.pos).collect::<Vec<_>>());
    assert_eq!(places(placed(&there)), places(&found));
}

#[test]
fn place_footprint_near_a_crowded_pin_says_where_it_went_and_why() {
    let blocker = "(footprint \"C\" (layer \"F.Cu\") (uuid \"dddddddd-0000-4000-8000-000000000091\") (at 18 15) \
        (property \"Reference\" \"C1\" (at 0 -4 0) (layer \"F.Fab\") (uuid \"dddddddd-0000-4000-8000-000000000092\") (effects (font (size 1 1) (thickness 0.15)))) \
        (fp_rect (start -2 -2) (end 2 2) (stroke (width 0.05) (type solid)) (fill none) (layer \"F.CrtYd\") (uuid \"dddddddd-0000-4000-8000-000000000093\")) \
        (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net \"GND\") (uuid \"dddddddd-0000-4000-8000-000000000094\")))";
    let text = format!("{}{}{}", outline(30.0, 30.0), part("F.Cu", "F.Cu"), blocker);
    let mut engine = project_with_library_and(&text);
    let applied = engine.apply_batch(&[call("board.place_footprint", near(json!("U1.1")))]).unwrap();
    let output = &applied.output[0];
    assert_eq!(output["placed"], "R9", "{output}");
    let left = &output["left"][0];
    assert_eq!(left["what"], "free spot beside U1.1", "{output}");
    let why = left["why"].as_str().unwrap();
    assert!(why.contains("mm from beside U1.1") && why.contains("blocked by") && why.contains("C1"), "{output}");
    assert_eq!(left["at"], output["at_mm"], "{output}");
    let at = output["at_mm"].as_array().unwrap();
    assert_eq!(placed(&engine).pos, V2::new((at[0].as_f64().unwrap() * 1e6) as i32, (at[1].as_f64().unwrap() * 1e6) as i32), "{output}");
    assert!(left["fix"].as_str().unwrap().starts_with("pass at: ["), "{output}");
}

#[test]
fn a_footprint_near_a_corner_stays_inside_the_outline_and_a_full_board_is_refused() {
    let mut engine = project_with_library_and(&outline(30.0, 30.0));
    place(&mut engine, json!({ "footprint": "Test:R", "reference": "R9", "near": [-3_000_000, -3_000_000] })).unwrap();
    let at = placed(&engine).pads[0].pos;
    assert!(at.x >= 500_000 && at.y >= 500_000, "{at:?}");
    let mut full = project_with_library_and(&outline(1.0, 1.0));
    let message = place(&mut full, json!({ "footprint": "Test:R", "near": ["0.5mm", "0.5mm"] })).unwrap_err();
    assert!(message.contains("no free spot within 30 mm") && message.contains("side: back"), "{message}");
    let message = place(&mut full, json!({ "footprint": "Test:R", "near": "U7.1" })).unwrap_err();
    assert!(message.contains("no footprint U7"), "{message}");
    let message = place(&mut full, json!({ "footprint": "Test:R" })).unwrap_err();
    assert!(message.contains("one of `at` and `near`"), "{message}");
}

fn two_pads(text: &str) -> Engine {
    let engine = project_with_library_and(text);
    let library = engine.design().file(DocId::Board).with_file_name("test.pretty");
    std::fs::write(
        library.join("C2.kicad_mod"),
        "(footprint \"C2\" (version 20241229) (generator \"pcbnew\") (layer \"F.Cu\") \
         (property \"Reference\" \"REF**\" (at 0 -2 0) (layer \"F.SilkS\") (uuid \"dddddddd-0000-4000-8000-000000000021\") (effects (font (size 1 1) (thickness 0.15)))) \
         (pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (uuid \"dddddddd-0000-4000-8000-000000000022\")) \
         (pad \"2\" smd rect (at 1 0) (size 1 1) (layers \"F.Cu\") (uuid \"dddddddd-0000-4000-8000-000000000023\")))",
    )
    .unwrap();
    engine
}

#[test]
fn a_footprint_that_shares_two_nets_is_turned_to_face_them_and_equals_one_placed_there() {
    for layer in ["F.Cu", "B.Cu"] {
        let text = format!("{}{}", outline(30.0, 30.0), part(layer, layer));
        let mut engine = two_pads(&text);
        place(&mut engine, json!({ "footprint": "Test:C2", "reference": "R9", "nets": { "1": "GND", "2": "VCC" }, "near": "U1.1" })).unwrap();
        let found = placed(&engine).clone();
        let target = engine.design().pcb().footprints[0].clone();
        let reach = |a: V2, b: V2| (a - b).euclidean_norm();
        assert!(reach(found.pads[1].pos, target.pads[0].pos) < reach(found.pads[0].pos, target.pads[0].pos), "{layer}: the VCC pad faces U1.1");
        assert!(reach(found.pads[0].pos, target.pads[1].pos) < reach(found.pads[1].pos, target.pads[1].pos), "{layer}: the GND pad faces U1.2");

        let side = if layer == "B.Cu" { "back" } else { "front" };
        let states = |footprint: &Footprint| (footprint.pos, footprint.layer, footprint.orient.degrees(), footprint.pads.iter().map(|pad| pad.pos).collect::<Vec<_>>(), footprint.fields.iter().map(|field| (field.text.base.pos, field.text.base.angle.degrees())).collect::<Vec<_>>());
        let same = [0.0, 90.0, 180.0, -90.0].into_iter().any(|orientation| {
            let mut there = two_pads(&text);
            place(&mut there, json!({ "footprint": "Test:C2", "reference": "R9", "at": [found.pos.x, found.pos.y], "side": side, "orientation": orientation })).unwrap();
            states(placed(&there)) == states(&found)
        });
        assert!(same, "{layer}: the turned footprint is one that Place Footprint gives with some orientation");
    }
}

#[test]
fn the_supply_pad_of_a_decoupling_capacitor_faces_the_supply_pin_it_is_placed_near() {
    let dir = crate::test_ref::scratch("near-facing");
    for entry in std::fs::read_dir(crate::test_ref::reference("kicad/demos/pic_programmer")).unwrap().flatten() {
        if entry.path().is_file() {
            std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
        }
    }
    for side in ["front", "back"] {
        let mut engine = Engine::open(&dir.join("pic_programmer.kicad_pro")).unwrap();
        let args = json!({ "footprint": "Capacitor_SMD:C_0805_2012Metric", "reference": "C50", "nets": { "1": "VCC", "2": "GND" }, "near": "U2.14", "side": side });
        place(&mut engine, args).unwrap();
        let named = |reference: &str| engine.design().pcb().footprints.iter().find(|footprint| footprint.reference() == reference).unwrap();
        let pin = named("U2").pads.iter().find(|pad| pad.number == "14").unwrap().pos;
        let reach: Vec<f64> = named("C50").pads.iter().map(|pad| (pad.pos - pin).euclidean_norm() as f64 / 1e6).collect();
        assert!(reach[0] <= reach[1], "{side}: supply pad {} mm, ground pad {} mm from U2.14", reach[0], reach[1]);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

fn open_outline() -> String {
    let line = |n: u32, x1: f64, y1: f64, x2: f64, y2: f64| {
        format!("(gr_line (start {x1} {y1}) (end {x2} {y2}) (stroke (width 0.1) (type solid)) (layer \"Edge.Cuts\") (uuid \"dddddddd-0000-4000-8000-0000000000a{n}\"))")
    };
    format!("{}{}{}{}", line(1, 0.0, 0.0, 30.0, 0.0), line(2, 30.0, 0.0, 30.0, 30.0), line(3, 30.0, 30.0, 0.0, 30.0), line(4, 0.0, 30.0, 0.0, 0.1))
}

#[test]
fn place_near_honours_an_unsaved_courtyard_clearance_rule() {
    let text = format!("{}{}", outline(40.0, 40.0), part("F.Cu", "F.Cu"));
    let mut engine = project_with_library_and(&text);
    let _ = std::fs::remove_file(engine.design().file(DocId::Board).with_extension("kicad_dru"));
    engine
        .apply_batch(&[call("drc_rules.set", json!({ "text": "(version 1)\n(rule \"ctx\" (constraint courtyard_clearance (min 5mm)))\n" }))])
        .unwrap();
    place(&mut engine, near(json!("U1.1"))).unwrap();
    let board = engine.design().pcb();
    let target = board.footprints.iter().find(|footprint| footprint.reference() == "U1").unwrap();
    let found = placed(&engine);
    let a = crate::pcb::item_bbox::footprint_bbox(board, target, false).unwrap();
    let b = crate::pcb::item_bbox::footprint_bbox(board, found, false).unwrap();
    let gx = (a.left() - b.right()).max(b.left() - a.right()).max(0);
    let gy = (a.top() - b.bottom()).max(b.top() - a.bottom()).max(0);
    let apart = f64::from(gx).hypot(f64::from(gy)).round() as i64;
    assert!(apart >= 4_999_999, "courtyards {apart} nm apart");
    let markers = engine.query("drc.markers", &json!({})).unwrap();
    let violations: Vec<Value> = markers["pages"]
        .as_array()
        .map(|pages| {
            pages
                .iter()
                .filter(|page| page["title"].as_str().is_some_and(|title| title.starts_with("Violations")))
                .flat_map(|page| page["markers"].as_array().cloned().unwrap_or_default())
                .collect()
        })
        .unwrap_or_default();
    assert!(
        violations.iter().all(|marker| !marker["text"].as_str().unwrap_or_default().to_lowercase().contains("courtyard")),
        "{markers}"
    );
}

#[test]
fn near_takes_nanometres_only() {
    let text = outline(60.0, 60.0);
    let mut by_number = project_with_library_and(&text);
    place(&mut by_number, json!({ "footprint": "Test:R", "reference": "R9", "near": [50_000_000, 30_000_000] })).unwrap();
    let mut by_string = project_with_library_and(&text);
    place(&mut by_string, json!({ "footprint": "Test:R", "reference": "R9", "near": ["50mm", "30mm"] })).unwrap();
    assert_eq!(placed(&by_number).pos, placed(&by_string).pos, "numbers are nanometres, strings carry units");
    for bad in [json!([50, 30]), json!([12000.5, 1])] {
        let mut engine = project_with_library_and(&text);
        let message = place(&mut engine, json!({ "footprint": "Test:R", "near": bad })).unwrap_err();
        assert!(message.contains("whole nanometres"), "{message}");
    }
    let mut zero = project_with_library_and(&text);
    place(&mut zero, json!({ "footprint": "Test:R", "reference": "R9", "near": [0, 0] })).unwrap();
}

#[test]
fn place_near_on_an_open_outline_says_the_edge_was_not_checked() {
    let at = json!({ "footprint": "Test:R", "reference": "R9", "near": [15_000_000, 15_000_000] });
    let mut open = project_with_library_and(&open_outline());
    let applied = open.apply_batch(&[call("board.place_footprint", at.clone())]).unwrap();
    let output = &applied.output[0];
    assert_eq!(output["edge_checked"], false, "{output}");
    assert!(output["warning"].as_str().unwrap().contains("did not check the board edge"), "{output}");
    let mut bare = project_with_library_and("");
    let applied = bare.apply_batch(&[call("board.place_footprint", at.clone())]).unwrap();
    let output = &applied.output[0];
    assert_eq!(output["edge_checked"], false, "{output}");
    assert!(output["warning"].as_str().unwrap().contains("the board has no outline"), "{output}");
    let mut closed = project_with_library_and(&outline(30.0, 30.0));
    let applied = closed.apply_batch(&[call("board.place_footprint", at)]).unwrap();
    let output = &applied.output[0];
    assert_eq!(output["edge_checked"], true, "{output}");
    assert!(output.get("warning").is_none(), "{output}");
}
