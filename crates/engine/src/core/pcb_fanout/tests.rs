use serde_json::{Value, json};

use crate::geom::V2;
use crate::pcb::layer::{B_CU, F_CU};
use crate::pcb::track::{BoardTrack, Track};

use super::super::pcb_tests::{board, call};
use super::super::{DocId, Engine};

fn id(n: u32) -> String {
    format!("eeeeeeee-0000-4000-8000-{n:012}")
}

fn part(n: u32, reference: &str, x: f64, y: f64, pad: &str) -> String {
    format!(
        "(footprint \"t:p\" (layer \"F.Cu\") (uuid \"{}\") (at {x} {y}) \
         (property \"Reference\" \"{reference}\" (at 0 -2 0) (layer \"F.Fab\") (uuid \"{}\") (effects (font (size 1 1) (thickness 0.15)))) {pad})",
        id(n),
        id(n + 1)
    )
}

fn smd(n: u32) -> String {
    format!("(pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net \"GND\") (uuid \"{}\"))", id(n + 2))
}

fn through(n: u32) -> String {
    format!("(pad \"1\" thru_hole circle (at 0 0) (size 1.5 1.5) (drill 0.8) (layers \"*.Cu\" \"*.Mask\") (net \"GND\") (uuid \"{}\"))", id(n + 2))
}

fn outline() -> String {
    format!("(gr_rect (start 0 0) (end 30 20) (stroke (width 0.1) (type default)) (fill no) (layer \"Edge.Cuts\") (uuid \"{}\"))", id(1))
}

fn plane(layers: &str) -> String {
    format!(
        "(zone (net \"GND\") (layers {layers}) (uuid \"{}\") (hatch edge 0.5) (connect_pads (clearance 0.2)) (min_thickness 0.2) (filled_areas_thickness no) \
         (fill (thermal_gap 0.3) (thermal_bridge_width 0.3)) (polygon (pts (xy 0 0) (xy 30 0) (xy 30 20) (xy 0 20))))",
        id(2)
    )
}

fn no_vias_left_of_ten() -> String {
    format!(
        "(zone (layers \"F.Cu\" \"B.Cu\") (uuid \"{}\") (hatch edge 0.5) (connect_pads (clearance 0)) (min_thickness 0.25) (filled_areas_thickness no) \
         (keepout (tracks allowed) (vias not_allowed) (pads allowed) (copperpour allowed) (footprints allowed)) \
         (fill (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon (pts (xy 0 0) (xy 10 0) (xy 10 20) (xy 0 20))))",
        id(3)
    )
}

fn via(n: u32, x: f64, y: f64) -> String {
    format!("(via (at {x} {y}) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net \"GND\") (uuid \"{}\"))", id(n))
}

fn segment(n: u32, from: (f64, f64), to: (f64, f64), net: &str) -> String {
    format!("(segment (start {} {}) (end {} {}) (width 0.2) (layer \"F.Cu\") (net \"{net}\") (uuid \"{}\"))", from.0, from.1, to.0, to.1, id(n))
}

fn open(name: &str, items: &[String]) -> Engine {
    let mut engine = board(name, "");
    let calls: Vec<_> = items.iter().map(|text| call("item.add", json!({ "document": "b.kicad_pcb", "text": text }))).collect();
    engine.apply_batch(&calls).unwrap();
    engine
}

fn two_pads(name: &str, extra: &[String]) -> Engine {
    let mut items = vec![outline(), part(10, "R1", 5.0, 10.0, &smd(10)), part(20, "U1", 20.0, 10.0, &smd(20))];
    items.extend_from_slice(extra);
    open(name, &items)
}

fn fanout(engine: &mut Engine, args: Value) -> Value {
    engine.apply_batch(&[call("board.fanout", args)]).unwrap().output[0].clone()
}

fn vias(engine: &Engine) -> Vec<V2> {
    engine.design().pcb().tracks.iter().filter_map(|item| match item {
        BoardTrack::Via(via) => Some(via.pos),
        BoardTrack::Track(_) => None,
    }).collect()
}

fn tracks(engine: &Engine) -> Vec<Track> {
    engine.design().pcb().tracks.iter().filter_map(|item| match item {
        BoardTrack::Track(track) => Some(track.clone()),
        BoardTrack::Via(_) => None,
    }).collect()
}

fn reaches_back_plane(engine: &Engine, at: V2) -> bool {
    engine.design().pcb().zones.iter().any(|zone| !zone.is_rule_area && zone.hit_test_filled_area(B_CU, at, 0))
}

fn untouched(engine: &mut Engine, args: Value) -> Value {
    let (before, depth) = (engine.design().render(DocId::Board), engine.undo_depth());
    let report = fanout(engine, args);
    assert_eq!(engine.design().render(DocId::Board), before, "{report}");
    assert_eq!(engine.undo_depth(), depth, "{report}");
    report
}

#[test]
fn open_power_pads_get_a_short_stub_and_via_clear_of_other_copper_in_one_undo_step() {
    let mut engine = two_pads("fanout-add", &[plane("\"B.Cu\""), segment(40, (6.0, 8.0), (6.0, 12.0), "SIG")]);
    let (before, depth) = (engine.design().render(DocId::Board), engine.undo_depth());
    let report = fanout(&mut engine, json!({ "nets": ["GND"], "preview": false }));
    assert_eq!((&report["added_count"], &report["unresolved_count"], &report["applied"]), (&json!(2), &json!(0), &json!(true)), "{report}");
    assert_eq!(report["unconnected_after"], 0, "{report}");
    assert!(report["violations_after"].as_u64() <= report["violations_before"].as_u64(), "{report}");
    let placed = vias(&engine);
    assert_eq!(placed.len(), 2, "{report}");
    for pad in [V2::new(5_000_000, 10_000_000), V2::new(20_000_000, 10_000_000)] {
        let at = *placed.iter().find(|at| (at.x - pad.x).abs() < 2_000_000).expect("a via beside each pad");
        assert_eq!((at.x - pad.x).abs() + (at.y - pad.y).abs(), 1_000_000, "the shortest site that clears a 1 mm pad with a 0.6 mm via: {report}");
        assert!(tracks(&engine).iter().any(|track| track.layer == F_CU && track.start == pad && track.end == at && track.width == 200_000), "{report}");
        assert!(reaches_back_plane(&engine, at), "{report}");
    }
    assert!(placed.iter().all(|at| *at != V2::new(6_000_000, 10_000_000)), "the site on the SIG track is taken: {report}");
    assert_eq!(engine.undo_depth(), depth + 1);
    engine.undo().unwrap();
    assert_eq!(engine.design().render(DocId::Board), before);
}

#[test]
fn a_preview_names_what_would_be_added_and_writes_nothing() {
    let mut engine = two_pads("fanout-preview", &[plane("\"B.Cu\"")]);
    let report = untouched(&mut engine, json!({ "nets": ["GND"] }));
    assert_eq!((&report["preview"], &report["applied"], &report["added_count"]), (&json!(true), &json!(false), &json!(2)), "{report}");
    assert_eq!([&report["added"][0]["pad"], &report["added"][1]["pad"]], [&json!("R1.1"), &json!("U1.1")], "{report}");
}

#[test]
fn a_via_at_the_end_of_a_long_track_is_not_a_local_path() {
    let items = [outline(), part(10, "R1", 5.0, 10.0, &smd(10)), plane("\"B.Cu\""), via(30, 5.0, 18.0), segment(31, (5.0, 10.0), (5.0, 18.0), "GND")];
    let mut engine = open("fanout-far", &items);
    let wide = untouched(&mut engine, json!({ "nets": ["GND"], "max_distance_mm": 12 }));
    assert_eq!(wide["covered"], json!(["R1.1"]), "{wide}");
    let report = fanout(&mut engine, json!({ "nets": ["GND"], "preview": false }));
    assert_eq!((&report["covered_count"], &report["added"][0]["to"]), (&json!(0), &json!("new via")), "{report}");
    assert_eq!(vias(&engine).len(), 2, "{report}");
}

#[test]
fn a_plane_via_within_reach_is_joined_by_a_stub_instead_of_a_second_via() {
    let mut engine = open("fanout-reuse", &[outline(), part(10, "R1", 5.0, 10.0, &smd(10)), plane("\"B.Cu\""), via(30, 6.6, 10.0)]);
    let report = fanout(&mut engine, json!({ "nets": ["GND"], "preview": false }));
    assert_eq!((&report["added"][0]["to"], &report["added"][0]["at"]), (&json!("existing via"), &json!([6.6, 10.0])), "{report}");
    assert_eq!(vias(&engine), [V2::new(6_600_000, 10_000_000)], "{report}");
    let stubs = tracks(&engine);
    assert_eq!((stubs.len(), stubs[0].start, stubs[0].end), (1, V2::new(5_000_000, 10_000_000), V2::new(6_600_000, 10_000_000)), "{report}");
    assert_eq!(report["unconnected_after"], 0, "{report}");
}

#[test]
fn a_pour_on_the_pads_own_layer_is_not_a_plane() {
    let mut engine = two_pads("fanout-same-layer", &[plane("\"F.Cu\"")]);
    let report = untouched(&mut engine, json!({ "nets": ["GND"], "preview": false }));
    assert_eq!((&report["added_count"], &report["unresolved_count"]), (&json!(0), &json!(2)), "{report}");
    assert!(report["unresolved"][0]["why"].as_str().unwrap().contains("no filled zone on another copper layer"), "{report}");
}

#[test]
fn a_back_pour_that_the_filler_drops_until_a_via_holds_it_is_still_a_plane() {
    let mut engine = two_pads("fanout-probe", &[plane("\"F.Cu\" \"B.Cu\"")]);
    let report = fanout(&mut engine, json!({ "nets": ["GND"], "preview": false }));
    assert_eq!((&report["added_count"], &report["unresolved_count"]), (&json!(2), &json!(0)), "{report}");
    let placed = vias(&engine);
    assert!(placed.len() == 2 && placed.iter().all(|&at| reaches_back_plane(&engine, at)), "{report}");
}

#[test]
fn a_through_hole_pad_that_the_plane_reaches_takes_no_via() {
    let mut engine = open("fanout-through", &[outline(), part(10, "J1", 5.0, 10.0, &through(10)), plane("\"B.Cu\"")]);
    let report = untouched(&mut engine, json!({ "nets": ["GND"], "preview": false }));
    assert_eq!((&report["covered"], &report["added_count"]), (&json!(["J1.1"]), &json!(0)), "{report}");
}

#[test]
fn a_pad_left_open_does_not_cost_another_pad_its_via() {
    let mut engine = two_pads("fanout-partial", &[plane("\"B.Cu\""), no_vias_left_of_ten()]);
    let report = fanout(&mut engine, json!({ "nets": ["GND"], "preview": false }));
    assert_eq!((&report["added_count"], &report["added"][0]["pad"], &report["unresolved"][0]["pad"]), (&json!(1), &json!("U1.1"), &json!("R1.1")), "{report}");
    let placed = vias(&engine);
    assert!(placed.len() == 1 && placed[0].x > 15_000_000 && reaches_back_plane(&engine, placed[0]), "{report}");
    assert!(report["unconnected_after"].as_u64() >= Some(1) && report["unconnected_after"].as_u64() <= report["unconnected_before"].as_u64(), "{report}");
}

#[test]
fn an_addition_that_only_the_full_drc_refuses_is_not_kept() {
    let mut engine = two_pads("fanout-full-drc", &[plane("\"B.Cu\"")]);
    let rules = "(version 1)\n(rule no_ground_vias (condition \"A.NetName == 'GND'\") (constraint via_count (max 0)))";
    engine.apply_batch(&[call("drc_rules.set", json!({ "text": rules }))]).unwrap();
    let report = untouched(&mut engine, json!({ "nets": ["GND"], "preview": false }));
    assert_eq!((&report["added_count"], &report["unresolved_count"]), (&json!(0), &json!(2)), "{report}");
    let why = report["unresolved"][0]["why"].as_str().unwrap();
    assert!(why.contains("violation") || why.contains("DRC refuses the addition"), "{report}");
}

#[test]
fn a_pad_is_named_as_in_routing_and_a_name_of_two_footprints_is_refused() {
    let mut engine = two_pads("fanout-alias", &[plane("\"B.Cu\"")]);
    let report = fanout(&mut engine, json!({ "nets": ["GND"], "pads": ["U1:1"] }));
    assert_eq!((&report["pads"], &report["added"][0]["pad"]), (&json!(1), &json!("U1.1")), "{report}");
    let mut engine = open("fanout-twins", &[outline(), part(10, "U1", 5.0, 10.0, &smd(10)), part(20, "U1", 20.0, 10.0, &smd(20)), plane("\"B.Cu\"")]);
    for pad in ["U1.1", "U1:1"] {
        let error = engine.apply_batch(&[call("board.fanout", json!({ "nets": ["GND"], "pads": [pad] }))]).unwrap_err().error.to_string();
        assert!(error.contains("2 footprints"), "{error}");
    }
    assert_eq!(fanout(&mut engine, json!({ "nets": ["GND"], "pads": [id(12)] }))["pads"], 1);
}

#[test]
fn the_pad_scope_limits_the_work_and_a_wrong_name_is_refused() {
    let mut engine = two_pads("fanout-scope", &[plane("\"B.Cu\"")]);
    let report = fanout(&mut engine, json!({ "nets": ["GND"], "pads": ["U1.1"], "preview": false }));
    assert_eq!((&report["pads"], &report["added"][0]["pad"]), (&json!(1), &json!("U1.1")), "{report}");
    assert!(vias(&engine).iter().all(|at| at.x > 15_000_000), "{report}");
    for (args, argument) in [
        (json!({ "nets": ["GDN"] }), "nets"),
        (json!({ "nets": [] }), "nets"),
        (json!({ "nets": ["GND"], "pads": ["U9.1"] }), "pads"),
        (json!({ "nets": ["GND"], "max_distance_mm": 0 }), "max_distance_mm"),
    ] {
        let error = engine.apply_batch(&[call("board.fanout", args)]).unwrap_err().error.to_string();
        assert!(error.contains(&format!("'{argument}'")), "{error}");
    }
}

#[test]
fn power_pads_get_stacked_vias_in_the_pad_down_to_the_layer_of_their_plane() {
    let kind = |a: &str, b: &str| json!({ "layers": [a, b], "diameter_mm": 0.6, "drill_mm": 0.3, "micro": false });
    let whole = "(xy 95 95) (xy 115 95) (xy 115 105) (xy 95 105)";
    let plane = |n: u32, net: &str, layer: &str, corners: &str| plane(&format!("\"{layer}\"")).replace("GND", net).replace(&id(2), &id(n)).replace("(xy 0 0) (xy 30 0) (xy 30 20) (xy 0 20)", corners);
    let frame = outline().replace("(start 0 0) (end 30 20)", "(start 95 95) (end 115 105)");
    let items = |supply: &str| [frame.clone(), part(10, "R1", 100.0, 100.0, &smd(10)), part(20, "U1", 110.0, 100.0, &smd(20).replace("GND", "VCC")), plane(50, "GND", "In1.Cu", whole), plane(51, "VCC", "In2.Cu", supply)].join(" ");
    let run = |in_pad: bool| {
        let (mut engine, _) = super::super::route_run_tests::four_layers("fanout-stack", &items(whole));
        let report = fanout(&mut engine, json!({ "nets": ["GND", "VCC"], "preview": false, "in_pad": in_pad, "via_kinds": [kind("F.Cu", "In1.Cu"), kind("In1.Cu", "In2.Cu")] }));
        assert_eq!((&report["added_count"], &report["unconnected_after"]), (&json!(2), &json!(0)), "{report}");
        assert!(report["violations_after"].as_u64() <= report["violations_before"].as_u64().map(|before| before + 1), "one warning for the two holes that stand on each other: {report}");
        engine
    };
    let [ground, supply] = [V2::new(100_000_000, 100_000_000), V2::new(110_000_000, 100_000_000)];
    let engine = run(true);
    let mut placed = vias(&engine);
    placed.sort_unstable();
    assert_eq!((placed, tracks(&engine).len()), (vec![ground, supply, supply], 0));
    let engine = run(false);
    let mut placed = vias(&engine);
    placed.sort_unstable();
    assert_eq!((placed.len(), placed[1], tracks(&engine).len()), (3, placed[2], 2));
    assert!(placed.iter().all(|at| [ground, supply].iter().any(|pad| (950_000..1_200_000).contains(&(*at - *pad).euclidean_norm()))), "{placed:?}");
    let (mut engine, _) = super::super::route_run_tests::four_layers("fanout-small", &items("(xy 109 99) (xy 111 99) (xy 111 100.5) (xy 109 100.5)"));
    let report = fanout(&mut engine, json!({ "nets": ["VCC"], "in_pad": true, "via_kinds": [kind("F.Cu", "In1.Cu"), kind("In1.Cu", "In2.Cu")] }));
    assert_eq!(report["added_count"], usize::from(crate::backplane::compatible()), "a pour of 3 mm2 is the plane of its net: {report}");
}
