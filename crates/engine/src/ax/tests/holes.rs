use serde_json::{Value, json};

use super::scratch;
use crate::ax::Query;
use crate::core::Engine;

const BOARD: &str = r#"(kicad_pcb (version 20260206) (generator "pcbnew") (generator_version "10.0") (general (thickness 1.6)) (paper "A4")
  (layers (0 "F.Cu" signal) (4 "In1.Cu" signal) (6 "In2.Cu" signal) (2 "B.Cu" signal) (1 "F.Mask" user) (3 "B.Mask" user) (5 "F.SilkS" user "F.Silkscreen") (25 "Edge.Cuts" user))
  (net 0 "") (net 1 "GND") (net 2 "SIG")
  (footprint "Conn:HDR" (layer "F.Cu") (uuid "11111111-0000-4000-8000-000000000001") (at 50 40 90)
    (property "Reference" "J1" (at 0 0 0) (layer "F.SilkS") (hide yes) (uuid "11111111-0000-4000-8000-0000000000a1") (effects (font (size 1 1) (thickness 0.15))))
    (property "Value" "HDR" (at 0 0 0) (layer "F.SilkS") (hide yes) (uuid "11111111-0000-4000-8000-0000000000a2") (effects (font (size 1 1) (thickness 0.15))))
    (pad "1" thru_hole circle (at 0 0 90) (size 1.8 1.8) (drill 1) (layers "*.Cu" "*.Mask") (net 1 "GND") (uuid "11111111-0000-4000-8000-000000000011"))
    (pad "2" thru_hole oval (at 2.54 0 90) (size 1.6 3) (drill oval 1 2) (layers "*.Cu" "*.Mask") (net 2 "SIG") (uuid "11111111-0000-4000-8000-000000000012"))
    (pad "3" thru_hole circle (at 5.08 0 90) (size 1.8 1.8) (drill 0.8 (offset 0.3 0.1)) (layers "*.Cu" "*.Mask") (net 1 "GND") (uuid "11111111-0000-4000-8000-000000000013"))
    (pad "" np_thru_hole circle (at 0 5 90) (size 3.2 3.2) (drill 3.2) (layers "*.Cu" "*.Mask") (uuid "11111111-0000-4000-8000-000000000014"))
    (pad "4" smd rect (at 0 -3 90) (size 1 1) (layers "F.Cu" "F.Mask") (net 2 "SIG") (uuid "11111111-0000-4000-8000-000000000015"))
  )
  (footprint "Conn:SLOTTED" (layer "B.Cu") (uuid "22222222-0000-4000-8000-000000000001") (at 80 40 30)
    (property "Reference" "J2" (at 0 0 0) (layer "F.SilkS") (hide yes) (uuid "22222222-0000-4000-8000-0000000000a1") (effects (font (size 1 1) (thickness 0.15))))
    (property "Value" "SLOTTED" (at 0 0 0) (layer "F.SilkS") (hide yes) (uuid "22222222-0000-4000-8000-0000000000a2") (effects (font (size 1 1) (thickness 0.15))))
    (pad "1" thru_hole circle (at 2 0 30) (size 1.4 1.4) (drill 0.7) (layers "*.Cu" "*.Mask") (net 1 "GND") (uuid "22222222-0000-4000-8000-000000000011"))
    (pad "2" thru_hole oval (at -2 1 30) (size 1.2 2.4) (drill oval 0.8 1.6) (layers "*.Cu" "*.Mask") (net 2 "SIG") (uuid "22222222-0000-4000-8000-000000000012"))
  )
  (footprint "Conn:HDR" (layer "F.Cu") (uuid "33333333-0000-4000-8000-000000000001") (at 20 20)
    (property "Reference" "J1" (at 0 0 0) (layer "F.SilkS") (hide yes) (uuid "33333333-0000-4000-8000-0000000000a1") (effects (font (size 1 1) (thickness 0.15))))
    (property "Value" "HDR" (at 0 0 0) (layer "F.SilkS") (hide yes) (uuid "33333333-0000-4000-8000-0000000000a2") (effects (font (size 1 1) (thickness 0.15))))
    (pad "1" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.9) (layers "*.Cu" "*.Mask") (net 1 "GND") (uuid "33333333-0000-4000-8000-000000000011"))
  )
  (via (at 60 60) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 2) (uuid "aaaaaaaa-0000-4000-8000-000000000001"))
  (via blind (at 62 60) (size 0.6) (drill 0.25) (layers "F.Cu" "In2.Cu") (net 1) (uuid "aaaaaaaa-0000-4000-8000-000000000002"))
  (via micro (at 64 60) (size 0.3) (drill 0.1) (layers "F.Cu" "In1.Cu") (net 1) (uuid "aaaaaaaa-0000-4000-8000-000000000003"))
  (via buried (at 66 60) (size 0.5) (drill 0.2) (layers "In1.Cu" "In2.Cu") (net 2) (uuid "aaaaaaaa-0000-4000-8000-000000000004"))
)
"#;

const ALL: &str = "F.Cu In1.Cu In2.Cu B.Cu";

fn opened() -> Engine {
    let file = scratch("holes").join("h.kicad_pcb");
    std::fs::write(&file, BOARD).unwrap();
    Engine::open(&file).unwrap()
}

fn found(engine: &Engine, query: Value) -> Value {
    let query: Query = serde_json::from_value(query).unwrap();
    serde_json::to_value(engine.ax().find(&query).unwrap()).unwrap()
}

fn rows(engine: &Engine, query: Value) -> Vec<Value> {
    let mut query = query;
    query["kind"] = json!("hole");
    found(engine, query)["holes"].as_array().unwrap().clone()
}

fn pads_of(engine: &Engine, query: Value) -> Vec<String> {
    rows(engine, query).iter().map(|row| row["pad"].as_str().unwrap_or("via").to_owned()).collect()
}

fn detail(engine: &Engine, id: &str) -> Value {
    let fields = ["id", "type", "pad", "net", "x", "y", "drill", "shape", "length", "slot", "from", "to", "layers", "plated", "side", "copper_at", "part_id", "ref", "source"];
    let all = rows(engine, json!({ "fields": fields, "limit": 100 }));
    let mut row = all.into_iter().find(|row| row["id"] == id).unwrap_or_else(|| panic!("no hole row {id}"));
    row.as_object_mut().unwrap().remove("selector");
    row
}

fn near(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => (a.as_f64().unwrap() - b.as_f64().unwrap()).abs() < 2e-4,
        (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| near(a, b)),
        (Value::Object(a), Value::Object(b)) => a.len() == b.len() && a.iter().all(|(key, a)| b.get(key).is_some_and(|b| near(a, b))),
        (a, b) => a == b,
    }
}

#[test]
fn contract_a_hole_row_gives_each_pad_drill_in_mm_with_ids_and_parent_and_leaves_out_smd_pads() {
    let engine = opened();
    let row = |id: &str, kind: &str, pad: &str, net: &str, at: [f64; 2], drill: f64, plated: bool, side: &str| {
        json!({ "id": id, "type": kind, "pad": pad, "net": net, "x": at[0], "y": at[1], "drill": drill, "shape": "round", "length": null, "slot": null, "from": "F.Cu", "to": "B.Cu", "layers": ALL, "plated": plated, "side": side, "copper_at": null, "ref": pad.split('.').next().unwrap(), "source": "pad" })
    };
    let with_part = |mut row: Value, part: &str| {
        row["part_id"] = json!(part);
        row
    };
    assert_eq!(detail(&engine, "11111111-0000-4000-8000-000000000011"), with_part(row("11111111-0000-4000-8000-000000000011", "pth", "J1.1", "GND", [50.0, 40.0], 1.0, true, "front"), "11111111-0000-4000-8000-000000000001"));
    assert_eq!(detail(&engine, "11111111-0000-4000-8000-000000000014"), with_part(row("11111111-0000-4000-8000-000000000014", "npth", "J1.#1", "", [55.0, 40.0], 3.2, false, "front"), "11111111-0000-4000-8000-000000000001"));
    assert_eq!(detail(&engine, "33333333-0000-4000-8000-000000000011"), with_part(row("33333333-0000-4000-8000-000000000011", "pth", "J1.1", "GND", [20.0, 20.0], 0.9, true, "front"), "33333333-0000-4000-8000-000000000001"));
    assert_eq!(detail(&engine, "22222222-0000-4000-8000-000000000011"), with_part(row("22222222-0000-4000-8000-000000000011", "pth", "J2.1", "GND", [81.7321, 39.0], 0.7, true, "back"), "22222222-0000-4000-8000-000000000001"));
    let listed = found(&engine, json!({ "kind": "hole", "fields": ["id"], "limit": 100 }));
    assert_eq!(listed["matches"], json!(11), "7 pad holes and 4 via holes; the SMD pad J1.4 has no hole: {listed}");
    assert!(!listed.to_string().contains("11111111-0000-4000-8000-000000000015"), "{listed}");
}

#[test]
fn logic_a_pad_hole_stays_at_the_pad_datum_while_the_copper_offset_is_reported_apart_and_rotated() {
    let engine = opened();
    let third = detail(&engine, "11111111-0000-4000-8000-000000000013");
    assert_eq!((third["x"].clone(), third["y"].clone()), (json!(50.0), json!(34.92)), "the drill sits at the pad position: local (5.08, 0) turned 90 degrees");
    assert!(near(&third["copper_at"], &json!([50.1, 34.62])), "the copper offset (0.3, 0.1) turns with the pad to (0.1, -0.3): {third}");
}

#[test]
fn logic_a_slot_reports_its_overall_length_its_width_and_end_centres_after_the_pad_turn_and_the_flip() {
    let engine = opened();
    let upright = detail(&engine, "11111111-0000-4000-8000-000000000012");
    let expected = json!({ "id": "11111111-0000-4000-8000-000000000012", "type": "pth", "pad": "J1.2", "net": "SIG", "x": 50.0, "y": 37.46, "drill": 1.0, "shape": "slot", "length": 2.0, "slot": [49.5, 37.46, 50.5, 37.46], "from": "F.Cu", "to": "B.Cu", "layers": ALL, "plated": true, "side": "front", "copper_at": null, "part_id": "11111111-0000-4000-8000-000000000001", "ref": "J1", "source": "pad" });
    assert!(near(&upright, &expected), "a pad turned 90 degrees lays its 1 x 2 slot along x: {upright}");
    let tilted = detail(&engine, "22222222-0000-4000-8000-000000000012");
    let expected = json!({ "id": "22222222-0000-4000-8000-000000000012", "type": "pth", "pad": "J2.2", "net": "SIG", "x": 78.7679, "y": 41.866, "drill": 0.8, "shape": "slot", "length": 1.6, "slot": [78.5679, 41.5196, 78.9679, 42.2124], "from": "F.Cu", "to": "B.Cu", "layers": ALL, "plated": true, "side": "back", "copper_at": null, "part_id": "22222222-0000-4000-8000-000000000001", "ref": "J2", "source": "pad" });
    assert!(near(&tilted, &expected), "a back pad turned 30 degrees: half the 0.8 centre run (0, 0.4) turns to (0.2, 0.3464): {tilted}");
}

#[test]
fn contract_via_holes_give_the_via_id_net_drill_and_the_copper_span_of_each_type() {
    let engine = opened();
    let via = |id: &str, kind: &str, net: &str, x: f64, drill: f64, from: &str, to: &str, layers: &str| {
        json!({ "id": id, "type": kind, "pad": null, "net": net, "x": x, "y": 60.0, "drill": drill, "shape": "round", "length": null, "slot": null, "from": from, "to": to, "layers": layers, "plated": true, "side": null, "copper_at": null, "part_id": null, "ref": null, "source": "via" })
    };
    assert_eq!(detail(&engine, "aaaaaaaa-0000-4000-8000-000000000001"), via("aaaaaaaa-0000-4000-8000-000000000001", "through", "SIG", 60.0, 0.3, "F.Cu", "B.Cu", ALL));
    assert_eq!(detail(&engine, "aaaaaaaa-0000-4000-8000-000000000002"), via("aaaaaaaa-0000-4000-8000-000000000002", "blind", "GND", 62.0, 0.25, "F.Cu", "In2.Cu", "F.Cu In1.Cu In2.Cu"));
    assert_eq!(detail(&engine, "aaaaaaaa-0000-4000-8000-000000000003"), via("aaaaaaaa-0000-4000-8000-000000000003", "micro", "GND", 64.0, 0.1, "F.Cu", "In1.Cu", "F.Cu In1.Cu"));
    assert_eq!(detail(&engine, "aaaaaaaa-0000-4000-8000-000000000004"), via("aaaaaaaa-0000-4000-8000-000000000004", "buried", "SIG", 66.0, 0.2, "In1.Cu", "In2.Cu", "In1.Cu In2.Cu"));
}

#[test]
fn contract_two_parts_with_one_reference_give_id_selectors_to_their_hole_rows_only() {
    let engine = opened();
    let listed = found(&engine, json!({ "kind": "hole", "fields": ["id", "pad"], "limit": 100 }));
    let selectors: Vec<(String, Value)> = listed["holes"].as_array().unwrap().iter().map(|row| (row["id"].as_str().unwrap().to_owned(), row["selector"].clone())).collect();
    for (id, selector) in &selectors {
        let doubled = id.starts_with("11111111") || id.starts_with("33333333");
        assert_eq!(*selector, if doubled { json!(format!("id:{id}")) } else { Value::Null }, "{id}");
    }
}

#[test]
fn contract_the_layer_filter_keeps_holes_whose_drill_span_reaches_it_and_refuses_a_layer_without_copper() {
    let engine = opened();
    let count = |layer: &str| rows(&engine, json!({ "layer": layer, "fields": ["id"], "limit": 100 })).len();
    assert_eq!((count("F.Cu"), count("In1.Cu"), count("In2.Cu"), count("B.Cu")), (10, 11, 10, 8), "7 pad holes and the through via span every layer; blind runs F to In2, micro F to In1, buried In1 to In2");
    let refused: Query = serde_json::from_value(json!({ "kind": "hole", "layer": "F.Mask" })).unwrap();
    let error = engine.ax().find(&refused).unwrap_err().to_string();
    assert!(error.contains("copper"), "{error}");
}

#[test]
fn contract_ref_value_and_net_choose_pad_holes_by_their_part_and_net_and_drop_vias_when_a_part_is_named() {
    let engine = opened();
    assert_eq!(pads_of(&engine, json!({ "ref": "J2" })), ["J2.1", "J2.2"]);
    assert_eq!(pads_of(&engine, json!({ "ref": "J1.2" })), ["J1.2"]);
    assert_eq!(pads_of(&engine, json!({ "ref": "J1" })), ["J1.1", "J1.2", "J1.3", "J1.#1", "J1.1"]);
    assert_eq!(pads_of(&engine, json!({ "value": "SLOTTED" })), ["J2.1", "J2.2"]);
    assert_eq!(pads_of(&engine, json!({ "net": "SIG" })), ["J1.2", "J2.2", "via", "via"]);
    assert_eq!(pads_of(&engine, json!({ "net": "GND" })).len(), 6);
    assert_eq!(rows(&engine, json!({ "net": "NOPE" })).len(), 0);
}

#[test]
fn logic_box_keeps_a_slot_only_where_the_slot_itself_reaches_and_not_the_corner_of_its_bounding_box() {
    let engine = opened();
    assert_eq!(pads_of(&engine, json!({ "box": [50.9, 37.0, 51.5, 38.0] })), ["J1.2"], "the slot of J1.2 ends at x 51.0");
    assert_eq!(pads_of(&engine, json!({ "box": [51.1, 37.0, 51.5, 38.0] })), Vec::<String>::new());
    assert_eq!(pads_of(&engine, json!({ "box": [79.2, 41.15, 79.36, 41.3] })), Vec::<String>::new(), "inside the bounding box of the tilted slot J2.2 but 0.67 mm from its centre line, wider than its 0.4 mm radius");
    assert_eq!(pads_of(&engine, json!({ "box": [79.0, 41.9, 79.36, 42.3] })), ["J2.2"]);
}

#[test]
fn logic_near_measures_from_the_drill_wall_nearest_first() {
    let engine = opened();
    let listed = rows(&engine, json!({ "near": [50.0, 40.0], "radius": 3.0, "fields": ["pad", "dist"] }));
    let got: Vec<(String, f64)> = listed.iter().map(|row| (row["pad"].as_str().unwrap().to_owned(), row["dist"].as_f64().unwrap())).collect();
    assert_eq!(got.len(), 2, "{listed:?}");
    assert_eq!(got[0], ("J1.1".to_owned(), 0.0));
    assert_eq!(got[1].0, "J1.2");
    assert!((got[1].1 - 2.04).abs() < 2e-4, "2.54 to the slot centre line less 0.5: {got:?}");
}
