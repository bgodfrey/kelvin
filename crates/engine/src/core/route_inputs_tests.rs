use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::layer::F_CU;
use crate::pcb::track::{BoardTrack, Track};
use crate::router::pns_kicad_iface::BoardChange;

use super::Engine;
use super::args::Args;
use super::pcb_route::RouterInputs;
use super::pcb_route_auto::{AUTOROUTE, Entry, Plan};
use super::pcb_route_check::settle;
use super::pcb_tests::call;
use super::route_critic_tests::on_disk;

fn id(group: u32, index: u32) -> String {
    format!("eeeeeeee-{group:04}-4000-8000-{index:012}")
}

fn smd(index: u32, at: (f64, f64), size: (f64, f64), net: &str) -> String {
    format!(
        "(footprint \"P\" (layer \"F.Cu\") (uuid \"{}\") (at {} {}) (pad \"1\" smd rect (at 0 0) (size {} {}) (layers \"F.Cu\") (net \"{net}\") (uuid \"{}\"))) ",
        id(1, index), at.0, at.1, size.0, size.1, id(2, index)
    )
}

fn outline(a: (f64, f64), b: (f64, f64)) -> String {
    format!("(gr_rect (start {} {}) (end {} {}) (stroke (width 0.05) (type default)) (fill no) (layer \"Edge.Cuts\") (uuid \"{}\")) ", a.0, a.1, b.0, b.1, id(3, 1))
}

fn pour(index: u32, net: &str, layer: &str, a: (f64, f64), b: (f64, f64)) -> String {
    format!(
        "(zone (net \"{net}\") (layer \"{layer}\") (uuid \"{}\") (hatch edge 0.5) (connect_pads yes (clearance 0.2)) (min_thickness 0.2) (filled_areas_thickness no) (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3)) (polygon (pts (xy {x0} {y0}) (xy {x1} {y0}) (xy {x1} {y1}) (xy {x0} {y1})))) ",
        id(4, index), x0 = a.0, y0 = a.1, x1 = b.0, y1 = b.1
    )
}

fn rule_area(name: &str, tracks: &str, a: (f64, f64), b: (f64, f64)) -> String {
    format!(
        "(zone (net 0) (net_name \"\") (layers \"F.Cu\" \"B.Cu\") (uuid \"{}\") (name \"{name}\") (hatch edge 0.5) (connect_pads (clearance 0)) (min_thickness 0.25) (keepout (tracks {tracks}) (vias {tracks}) (pads allowed) (copperpour allowed) (footprints allowed)) (fill (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon (pts (xy {x0} {y0}) (xy {x1} {y0}) (xy {x1} {y1}) (xy {x0} {y1})))) ",
        id(5, 1), x0 = a.0, y0 = a.1, x1 = b.0, y1 = b.1
    )
}

fn project(class_width: f64, clearance: f64, min_track: f64) -> String {
    format!(r#"{{"meta":{{"filename":"b.kicad_pro","version":3}},"board":{{"design_settings":{{"rules":{{"min_track_width":{min_track}}}}}}},"net_settings":{{"classes":[{{"name":"Default","clearance":{clearance},"track_width":{class_width},"via_diameter":0.8,"via_drill":0.4,"priority":2147483647}}],"meta":{{"version":4}}}}}}"#)
}

fn run(engine: &mut Engine, args: Value) -> Value {
    engine.apply_batch(&[call("board.autoroute", args)]).unwrap().output.remove(0)
}

fn laid(engine: &Engine) -> (Vec<(i32, i32)>, usize) {
    let mut widths = Vec::new();
    let mut vias = 0;
    for track in engine.design().pcb().tracks.iter() {
        match track {
            BoardTrack::Track(track) => widths.push((track.layer.0 as i32, track.width)),
            BoardTrack::Via(_) => vias += 1,
        }
    }
    (widths, vias)
}

#[test]
fn a_layer_with_a_pour_and_no_tracks_is_searched() {
    let items = [outline((96.0, 96.0), (120.0, 112.0)), smd(1, (100.0, 104.0), (1.0, 1.0), "A"), smd(2, (116.0, 104.0), (1.0, 1.0), "A"), smd(3, (108.0, 104.0), (1.0, 16.0), "WALL"), pour(1, "GND", "B.Cu", (97.0, 97.0), (119.0, 111.0))].concat();
    let (mut engine, _) = on_disk("inputs-pour", &items, "", "{}");
    let output = run(&mut engine, json!({}));
    assert_eq!((output["routed"].as_u64(), output["vias"].as_u64()), (Some(1), Some(2)), "{output}");
}

#[test]
fn a_pad_that_leaves_no_room_for_the_class_width_gets_a_narrower_track() {
    let items = [outline((96.0, 96.0), (120.0, 112.0)), smd(1, (100.0, 104.0), (0.3, 0.3), "A"), smd(2, (99.05, 104.0), (1.0, 1.0), "B"), smd(3, (108.0, 104.0), (1.5, 1.5), "A")].concat();
    let (mut engine, _) = on_disk("inputs-narrow", &items, "", &project(0.5, 0.25, 0.25));
    let output = run(&mut engine, json!({"nets":["A"]}));
    assert_eq!(output["routed"].as_u64(), Some(1), "{output}");
    let narrowed = output["narrowed"].as_array().unwrap();
    let width = narrowed.first().and_then(|entry| entry["width_nm"].as_i64()).unwrap_or(0);
    assert!(narrowed.len() == 1 && (250_000..400_000).contains(&width), "{output}");
    let widest = if crate::backplane::compatible() { 500_000 } else { width };
    let widths: Vec<i64> = laid(&engine).0.iter().map(|&(_, track)| i64::from(track)).collect();
    assert_eq!((widths.iter().min(), widths.iter().max()), (Some(&width), Some(&widest)), "only the end at the narrow pad is thin with the switch: {output}");

    let (mut whole, _) = on_disk("inputs-narrow-whole", &format!("{items}{}", rule_area("gate", "not_allowed", (103.0, 95.0), (105.0, 111.02))), "", &project(0.5, 0.25, 0.25));
    let output = run(&mut whole, json!({}));
    let row = &output["narrowed"][0];
    let least = laid(&whole).0.iter().map(|&(_, track)| i64::from(track)).min();
    assert_eq!(least, Some(370_000), "0.5 mm of edge clearance leaves 0.375 mm for the track 0.6875 mm from the outline: {output}");
    assert!(row["width_nm"].as_i64() == least && row["class_width_nm"] == 500_000 && row["net"] == "A", "a run of the whole board names its narrower tracks too: {output}");

    let first = [smd(3, (100.0, 104.0), (1.5, 1.5), "A"), smd(4, (97.5, 104.0), (1.0, 1.0), "A")].concat();
    let narrow = [smd(1, (108.0, 104.0), (0.3, 0.3), "A"), smd(2, (108.95, 104.0), (1.0, 1.0), "B")].concat();
    let (mut tracked, _) = on_disk("inputs-narrow-tracked", &format!("{}{first}{narrow}", outline((96.0, 96.0), (120.0, 112.0))), "", &project(0.5, 0.25, 0.25));
    let output = run(&mut tracked, json!({"nets":["A"]}));
    assert_eq!(output["routed"].as_u64(), Some(2), "{output}");

    let (mut strict, _) = on_disk("inputs-narrow-floor", &items, "", &project(0.5, 0.25, 0.45));
    let output = run(&mut strict, json!({"nets":["A"]}));
    assert_eq!(output["routed"].as_u64(), Some(0), "{output}");
    assert!(output["failed"][0]["reason"].as_str().unwrap().contains("no room"), "{output}");
}

#[test]
fn a_power_link_may_be_a_quarter_of_the_class_width_beside_a_fine_pin_with_the_switch() {
    let pins = [smd(1, (104.0, 102.0), (1.45, 0.5), "A"), smd(2, (104.0, 102.65), (1.45, 0.5), "X"), smd(3, (104.0, 103.3), (1.45, 0.5), "Y")].concat();
    let routed = |name: &str, other: (f64, f64)| {
        let items = [outline((96.0, 96.0), (120.0, 112.0)), pins.clone(), smd(4, other, (1.45, 0.5), "A")].concat();
        let (mut engine, _) = on_disk(name, &items, "", &project(0.8, 0.25, 0.15));
        let output = run(&mut engine, json!({"nets":["A"]}));
        let widths: Vec<i32> = laid(&engine).0.iter().map(|&(_, width)| width).collect();
        (output["routed"].as_u64(), widths.iter().min().copied(), widths.iter().max().copied())
    };
    let on = crate::backplane::compatible();
    let short = if on { (Some(1), Some(250_000), Some(250_000)) } else { (Some(0), None, None) };
    assert_eq!(routed("inputs-fine-pins", (104.0, 103.95)), short, "0.8 mm wide by its class, 0.3 mm fit");
    let long = if on { (Some(1), Some(250_000), Some(800_000)) } else { (Some(0), None, None) };
    assert_eq!(routed("inputs-fine-pins-far", (116.0, 103.95)), long, "a long line is thin beside its fine pin only");
}

#[test]
fn read_back_removes_a_dangling_stub_and_reports_an_unjoined_connection() {
    let items = [outline((96.0, 96.0), (120.0, 112.0)), smd(1, (100.0, 104.0), (1.0, 1.0), "A"), smd(2, (116.0, 104.0), (1.0, 1.0), "A")].concat();
    let (engine, file) = on_disk("inputs-read-back", &items, "", "{}");
    let board = engine.design().pcb();
    let plan = Plan::read(board, &file, &Args::parse(AUTOROUTE.args, &json!({})).unwrap()).unwrap();
    let stub = Track { uuid: Kiid::random(), locked: false, net: plan.connections[0].net, start: plan.connections[0].from, end: V2::new(plan.connections[0].from.x + 2_000_000, plan.connections[0].from.y + 2_000_000), mid: None, width: 800_000, layer: F_CU, has_solder_mask: false, local_solder_mask_margin: None };
    let mut log = vec![Entry { of: vec![0], changes: vec![BoardChange::Add { item: BoardTrack::Track(stub), group: None }], narrowed: None }];
    let mut failed = BTreeMap::new();
    let inputs = RouterInputs::of(engine.design(), engine.project.as_ref(), None, None);
    let report = settle(&plan, board, &inputs, &mut log, &mut failed, &super::job::Job::default());
    assert_eq!((report.unjoined, report.dangling_removed), (1, 1));
    assert!(log.is_empty(), "no change is left");
    assert_eq!(failed.get(&0).map(String::as_str), Some("the laid copper does not join its two ends"));
}

pub(super) fn a_pad_outside_a_poured_zone() -> String {
    [outline((96.0, 96.0), (120.0, 112.0)), pour(1, "GND", "F.Cu", (100.0, 100.0), (106.0, 108.0)), smd(1, (101.0, 104.0), (1.0, 1.0), "GND"), smd(2, (112.0, 104.0), (1.0, 1.0), "GND")].concat()
}

#[test]
fn a_connection_that_ends_in_a_zone_is_listed_as_skipped() {
    let (mut engine, _) = on_disk("inputs-zone", &a_pad_outside_a_poured_zone(), "", "{}");
    engine.apply_batch(&[call("zone.fill", json!({}))]).unwrap();
    let output = run(&mut engine, json!({}));
    let skipped = output["skipped"].as_array().unwrap();
    assert_eq!(skipped.len(), 1, "{output}");
    assert!([&skipped[0]["from_name"], &skipped[0]["to_name"]].iter().any(|name| name.as_str().is_some_and(|name| name.contains("zone F.Cu"))), "{output}");
    assert_eq!((output["connections"].as_u64(), output["routed"].as_u64()), (Some(0), Some(0)), "{output}");
}

#[test]
fn a_detour_longer_than_the_window_is_found() {
    let items = [outline((90.0, 50.0), (140.0, 170.0)), smd(1, (100.0, 100.0), (1.0, 1.0), "A"), smd(2, (120.0, 100.0), (1.0, 1.0), "A"), rule_area("wall", "not_allowed", (108.0, 65.0), (112.0, 170.0))].concat();
    let (mut engine, _) = on_disk("inputs-detour", &items, "", "{}");
    let output = run(&mut engine, json!({}));
    assert_eq!(output["routed"].as_u64(), Some(1), "{output}");
}

#[test]
fn the_width_that_a_rule_sets_at_the_target_end_is_read() {
    let items = [outline((96.0, 96.0), (120.0, 112.0)), smd(1, (100.0, 104.0), (1.0, 1.0), "A"), smd(2, (116.0, 104.0), (0.5, 0.5), "A"), rule_area("narrow", "allowed", (113.0, 101.0), (119.0, 107.0))].concat();
    let rules = "(version 1)\n(rule n (condition \"A.intersectsArea('narrow')\") (constraint track_width (min 0.15mm) (opt 0.15mm) (max 0.15mm)))\n";
    let (mut engine, _) = on_disk("inputs-rule-width", &items, rules, &project(0.25, 0.2, 0.1));
    let output = run(&mut engine, json!({}));
    assert_eq!(output["routed"].as_u64(), Some(1), "{output}");
    let widths = laid(&engine).0;
    assert!(!widths.is_empty() && widths.iter().all(|&(_, width)| width == 150_000), "{widths:?} {output}");
}

#[test]
fn a_pad_on_a_net_with_a_pour_beside_it_is_connected_by_a_via() {
    let items = [outline((90.0,90.0),(120.0,110.0)),
        pour(1,"GND","B.Cu",(90.0,90.0),(120.0,110.0)).replace("(fill yes", "(fill yes (island_removal_mode 1)"),
        smd(1,(100.0,100.0),(1.0,1.0),"GND")].concat();
    let (mut engine, file) = on_disk("plane-drop", &items, "", "{}");
    let source = std::fs::read(&file).unwrap();
    let before = crate::pcb::write_board(engine.design().pcb());
    let input = engine.autoroute_input(&json!({})).unwrap();
    assert_eq!(input.describe().unwrap()["connections"], 1);
    let preview = input.run(&super::job::Job::default()).unwrap();
    assert_eq!(preview.output()["routed"], 1);
    assert!(preview.output()["warnings"].as_array().unwrap().iter().any(|warning| warning["code"] == "zones_filled_before_search"));
    assert_eq!(crate::pcb::write_board(engine.design().pcb()), before);
    assert!(engine.hand_over_autorouted(preview));
    engine.apply_batch(&[call("board.merge_autorouted", json!({"nets":[]}))]).unwrap();
    assert_eq!(crate::pcb::write_board(engine.design().pcb()), before);
    engine.apply_batch(&[call("zone.fill",json!({}))]).unwrap();
    let report = run(&mut engine,json!({"timing":true}));
    assert_eq!(report["routed"],1,"{report}");
    assert_eq!(report["vias"],1,"{report}");
    let mut total = 0.0;
    for item in engine.design().pcb().tracks.iter() {
        match item {
            BoardTrack::Via(v) => assert!(super::pcb_route_limits::apart(v.pos,V2::new(100_000_000,100_000_000)) <= 2_500_000.0),
            BoardTrack::Track(t) => total += super::pcb_route_limits::apart(t.start,t.end),
        }
    }
    assert!(total>0.0 && total<=1_500_000.0,"{total}");
    engine.save().unwrap();
    let saved = std::fs::read(&file).unwrap();
    let duplicate = crate::test_ref::scratch("plane-drop-repeat").join("b.kicad_pcb");
    std::fs::write(&duplicate, source).unwrap();
    std::fs::write(duplicate.with_extension("kicad_pro"), "{}").unwrap();
    let mut again = Engine::open(&duplicate).unwrap();
    again.apply_batch(&[call("zone.fill",json!({}))]).unwrap();
    run(&mut again,json!({}));
    again.save().unwrap();
    assert!(std::fs::read(duplicate).unwrap() == saved, "the saved plane drop changed");
    let found = super::route_critic_tests::drc(&file);
    for code in ["UnconnectedItems","DanglingVia","DanglingTrack","Clearance","StarvedThermal"] {
        assert_eq!(found.get(code).copied().unwrap_or_default(),0,"{found:?}");
    }
}

#[test]
fn a_clock_that_must_not_split_a_plane_stays_open_where_a_signal_can_cross() {
    let items = [outline((90.0,90.0),(120.0,110.0)),
        pour(1,"GND","B.Cu",(90.0,90.0),(104.5,110.0)),
        pour(2,"VDD","B.Cu",(105.5,90.0),(120.0,110.0)),
        smd(1,(103.0,100.0),(1.0,1.0),"A"), smd(2,(107.0,100.0),(1.0,1.0),"A")].concat().replace("(fill yes", "(fill yes (island_removal_mode 1)");
    let (mut engine, _) = on_disk("plane-crossing", &items, "", "{}");
    engine.apply_batch(&[call("zone.fill",json!({}))]).unwrap();
    let clock = run(&mut engine,json!({"nets":["A"],"vias":false,"intent_overrides":[{"net":"A","role":"clock"}]}));
    assert_eq!(clock["routed"],0,"{clock}");
    assert_eq!(clock["failed"].as_array().unwrap().len(),1,"{clock}");
    assert!(engine.design().pcb().tracks.is_empty());
    let signal = run(&mut engine,json!({"nets":["A"],"vias":false,"variants":false}));
    assert_eq!(signal["routed"],1,"{signal}");
    assert_eq!(signal["vias"],0);
}

fn drilled(index: u32, at: (f64, f64), net: &str) -> String {
    smd(index, at, (1.0, 1.0), net).replace("smd rect", "thru_hole circle").replace("(layers \"F.Cu\") (net", "(drill 0.5) (layers \"*.Cu\") (net")
}

fn track_layers(engine: &Engine, net: &str) -> std::collections::BTreeSet<String> {
    let board = engine.design().pcb();
    board.tracks.iter().filter_map(|item| match item {
        BoardTrack::Track(track) if board.net_name(track.net) == net => Some(board.layer_name(track.layer)),
        _ => None,
    }).collect()
}

#[test]
fn new_tracks_follow_the_given_layers_the_power_layers_and_the_track_directions_and_a_net_with_its_own_layers_uses_those() {
    let items = [outline((90.0,90.0),(120.0,110.0)),
        drilled(1,(100.0,97.0),"A"), drilled(2,(110.0,97.0),"A"),
        drilled(3,(100.0,103.0),"B"), drilled(4,(110.0,103.0),"B")].concat();
    for (all, own) in [("F.Cu","B.Cu"),("B.Cu","F.Cu")] {
        let (mut engine, _) = on_disk("layers-own", &items, "", "{}");
        let report = run(&mut engine,json!({"layers":[all],"intent_overrides":[{"net":"B","layers":[own]}]}));
        assert_eq!(report["routed"],2,"{report}");
        for (net, layer) in [("A",all),("B",own)] {
            assert_eq!(track_layers(&engine,net).into_iter().collect::<Vec<_>>(),[layer],"{net}");
        }
    }
    let pair = [outline((90.0,90.0),(120.0,110.0)),
        drilled(1,(100.0,97.0),"A"), drilled(2,(110.0,97.0),"A"),
        drilled(3,(100.0,103.0),"D_P"), drilled(4,(110.0,103.0),"D_P"),
        drilled(5,(100.0,105.0),"D_N"), drilled(6,(110.0,105.0),"D_N")].concat();
    let typed_power = |items: &str, power: &str| {
        let (engine, file) = on_disk("layers-power", items, "", "{}");
        drop(engine);
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, text.replace(&format!("\"{power}\" signal"), &format!("\"{power}\" power"))).unwrap();
        let engine = Engine::open(&file).unwrap();
        assert_eq!(engine.design().pcb().power_layers().len(),1);
        engine
    };
    let on_the_front = [outline((90.0,90.0),(120.0,110.0)),
        smd(1,(100.0,97.0),(1.0,1.0),"A"), smd(2,(110.0,97.0),(1.0,1.0),"A"),
        drilled(3,(100.0,103.0),"B"), drilled(4,(110.0,103.0),"B")].concat();
    let mut engine = typed_power(&on_the_front, "F.Cu");
    let report = run(&mut engine,json!({}));
    assert_eq!((&report["routed"],&report["failed"][0]["kind"]),(&json!(1),&json!("no_pad_layer")),"{report}");
    assert_eq!(report["failed"][0]["fix"],"Set the type of F.Cu to signal in Board Setup.");
    assert!(track_layers(&engine,"A").is_empty());
    for (power, signal) in [("F.Cu","B.Cu"),("B.Cu","F.Cu")] {
        let mut engine = typed_power(&pair, power);
        assert!(engine.apply_batch(&[call("board.autoroute", json!({"layers":["F.Cu","B.Cu"]}))]).is_err());
        let report = run(&mut engine,json!({}));
        assert_eq!(report["routed"],3,"{report}");
        for net in ["A","D_P","D_N"] {
            assert_eq!(track_layers(&engine,net).into_iter().collect::<Vec<_>>(),[signal],"{power} is a power layer: {net}");
        }
        let (mut engine, _) = on_disk("layers-pair", &pair, "", "{}");
        run(&mut engine,json!({"layers":[signal]}));
        for net in ["D_P","D_N"] {
            assert_eq!(track_layers(&engine,net).into_iter().collect::<Vec<_>>(),[signal],"only {signal} was given: {net}");
        }
    }
    let upright = [outline((90.0,90.0),(120.0,140.0)),
        smd(1,(95.0,95.0),(1.0,1.0),"A"), smd(2,(95.0,135.0),(1.0,1.0),"A"),
        smd(3,(110.0,95.0),(0.5,0.5),"D_P"), smd(4,(110.0,135.0),(0.5,0.5),"D_P"),
        smd(5,(117.0,95.0),(0.5,0.5),"D_N"), smd(6,(117.0,135.0),(0.5,0.5),"D_N")].concat();
    for (front, back, costs, crosses) in [("none","none",json!({}),false),("vertical","horizontal",json!({}),false),("horizontal","vertical",json!({}),true),("horizontal","vertical",json!({"via_mm":30}),false),("horizontal","vertical",json!({"across_percent":0}),false)] {
        let (mut engine, _) = on_disk("layers-direction", &upright, "", "{}");
        for (layer, direction) in [("F.Cu",front),("B.Cu",back)] {
            engine.apply_batch(&[call("board_layers.set_track_direction",json!({"layer":layer,"direction":direction}))]).unwrap();
        }
        engine.apply_batch(&[call("board_layers.set_route_costs",costs.clone())]).unwrap();
        let report = run(&mut engine,json!({}));
        assert_eq!(report["routed"],3,"{report}");
        assert_eq!(track_layers(&engine,"A").contains("B.Cu"),crosses,"F.Cu prefers {front}, costs {costs}: {report}");
        for net in ["D_P","D_N"] {
            assert_eq!(track_layers(&engine,net).into_iter().collect::<Vec<_>>(),["F.Cu"],"F.Cu prefers {front}: {net}");
        }
    }
    let cut = [outline((90.0,90.0),(120.0,110.0)), pour(1,"GND","B.Cu",(90.0,97.0),(120.0,103.0)),
        drilled(1,(95.0,100.0),"GND"), drilled(2,(115.0,100.0),"GND"),
        drilled(3,(105.0,91.0),"A"), drilled(4,(105.0,109.0),"A")].concat();
    let mut engine = typed_power(&cut, "F.Cu");
    engine.apply_batch(&[call("zone.fill",json!({}))]).unwrap();
    let report = run(&mut engine,json!({}));
    for net in ["A","GND"] {
        assert!(!track_layers(&engine,net).contains("F.Cu"),"{net}: {report}");
    }
    let chip_pads: String = (0..16).map(|pin| format!("(pad \"{pin}\" smd rect (at {} {}) (size 0.4 1) (layers \"F.Cu\") (net \"N{pin}\") (uuid \"{}\"))", f64::from(pin % 8) * 0.8, f64::from(pin / 8) * 5.0, id(6,pin + 1))).collect();
    let ends: String = (0..16).map(|pin| drilled(10 + pin, (92.0 + 3.0 * f64::from(pin % 8), if pin < 8 { 92.0 } else { 118.0 }), &format!("N{pin}"))).collect();
    let chip = [outline((90.0,90.0),(120.0,120.0)), ends, format!("(footprint \"U\" (layer \"F.Cu\") (uuid \"{}\") (at 100 103) (property \"Reference\" \"U1\" (at 0 0) (layer \"F.SilkS\") (uuid \"{}\")) {chip_pads})", id(1,90), id(1,91))].concat();
    let tight = [outline((90.0,90.0),(120.0,110.0)),
        smd(1,(100.05,100.0),(0.18,1.0),"A"), smd(2,(99.65,100.0),(0.18,1.0),"X"), smd(3,(100.45,100.0),(0.18,1.0),"Y"),
        drilled(4,(112.0,100.0),"A"), drilled(5,(95.0,95.0),"B"), drilled(6,(112.0,95.0),"B")].concat();
    let mut engine = typed_power(&tight, "F.Cu");
    run(&mut engine,json!({}));
    assert!(track_layers(&engine,"A").is_empty());
    let long = [outline((90.0,90.0),(120.0,110.0)), smd(1,(95.0,100.0),(0.5,0.5),"A"), smd(2,(115.0,100.0),(0.5,0.5),"A"),
        format!("(segment (start 95 100) (end 115 100) (width 0.2) (layer \"F.Cu\") (net \"A\") (uuid \"{}\"))", id(7,1))].concat();
    let fan = [outline((90.0,90.0),(120.0,110.0)), pour(1,"GND","B.Cu",(90.0,90.0),(120.0,110.0)).replace("(fill yes", "(fill yes (island_removal_mode 1)"),
        smd(1,(97.0,100.0),(1.0,1.0),"GND")].concat();
    for (power, takes) in [("F.Cu",false),("B.Cu",true)] {
        let mut engine = typed_power(&chip, power);
        let named = engine.apply_batch(&[call("board.escape", json!({"chips":["U1"],"preview":false}))]);
        assert_eq!(named.is_ok(),takes,"{power} is a power layer: {:?}",named.err());
        engine.apply_batch(&[call("board.escape", json!({"preview":false}))]).unwrap();
        let on: std::collections::BTreeSet<String> = (0..16).flat_map(|pin| track_layers(&engine,&format!("N{pin}"))).collect();
        assert_eq!(on.into_iter().collect::<Vec<_>>(),if takes { vec!["F.Cu"] } else { Vec::new() },"{power} is a power layer");
        let mut engine = typed_power(&fan, power);
        engine.apply_batch(&[call("zone.fill",json!({}))]).unwrap();
        engine.apply_batch(&[call("board.fanout", json!({"nets":["GND"],"preview":false}))]).unwrap();
        assert_eq!(track_layers(&engine,"GND").contains("F.Cu"),takes,"{power} is a power layer");
        let mut engine = typed_power(&long, power);
        engine.apply_batch(&[call("board.match_lengths", json!({"nets":["A"],"target":24_000_000,"preview":false}))]).unwrap();
        assert_eq!(engine.design().pcb().tracks.iter().count() > 1,takes,"{power} is a power layer");
    }
}

#[test]
fn a_pad_reaches_a_plane_on_a_layer_that_takes_no_tracks_but_not_from_one() {
    let items = [outline((90.0,90.0),(120.0,110.0)),
        pour(1,"GND","B.Cu",(90.0,90.0),(120.0,110.0)).replace("(fill yes", "(fill yes (island_removal_mode 1)"),
        smd(1,(97.0,100.0),(1.0,1.0),"GND")].concat();
    let (mut engine, _) = on_disk("layers-plane", &items, "", "{}");
    engine.apply_batch(&[call("zone.fill",json!({}))]).unwrap();
    let refused = run(&mut engine,json!({"layers":["B.Cu"]}));
    assert_eq!((&refused["routed"],&refused["connections"]),(&json!(0),&json!(1)),"{refused}");
    assert_eq!((&refused["failed"][0]["kind"],&refused["failed"][0]["fix"]),(&json!("no_pad_layer"),&json!("Add F.Cu to the layers for GND.")),"{refused}");
    assert!(engine.design().pcb().tracks.is_empty());
    let dropped = run(&mut engine,json!({"layers":["F.Cu"]}));
    assert_eq!((&dropped["routed"],&dropped["vias"]),(&json!(1),&json!(1)),"{dropped}");
    assert_eq!(track_layers(&engine,"GND").into_iter().collect::<Vec<_>>(),["F.Cu"]);
}

#[test]
fn an_obstructed_plane_drop_names_the_unrouted_pad() {
    let items = [outline((90.0,90.0),(120.0,110.0)),
        pour(1,"GND","B.Cu",(90.0,90.0),(120.0,110.0)).replace("(fill yes", "(fill yes (island_removal_mode 1)"),
        smd(1,(100.0,100.0),(1.0,1.0),"GND"),rule_area("block","not_allowed",(98.0,98.0),(102.0,102.0))].concat();
    let (mut engine, _) = on_disk("plane-blocked", &items, "", "{}");
    engine.apply_batch(&[call("zone.fill",json!({}))]).unwrap();
    let report = run(&mut engine,json!({}));
    assert_eq!(report["routed"],0,"{report}");
    assert_eq!(report["connections"],1,"{report}");
    assert_eq!(report["failed"][0]["net"],"GND");
    assert!(report["failed"][0]["reason"].as_str().unwrap().starts_with("NoPlaneSite:"),"{report}");
    assert!(engine.design().pcb().tracks.is_empty());
}

#[test]
fn a_three_pad_branch_rejects_an_open_overrun_but_allows_an_unfinished_minimum() {
    let items = [
        smd(1, (100.0, 100.0), (1.0, 1.0), "N"),
        smd(2, (112.0, 100.0), (1.0, 1.0), "N"),
        smd(3, (106.0, 110.0), (1.0, 1.0), "N"),
    ].concat();
    for (name, min, max, partial, complete) in [("branch-max", 0, 10, true, true), ("branch-min", 25, 30, false, true), ("branch-fit", 15, 25, false, false)] {
        let rules = format!(r#"(version 1)
(rule window (condition "A.NetName == 'N'") (constraint length (min {min}mm) (max {max}mm)))"#);
        let (engine, file) = on_disk(name, &items, &rules, "{}");
        let board = engine.design().pcb();
        let inputs = RouterInputs::of(engine.design(), engine.project.as_ref(), None, None);
        let plan = Plan::read(board, &file, &Args::parse(AUTOROUTE.args, &json!({})).unwrap()).unwrap();
        let node = V2::new(106_000_000, 100_000_000);
        let mut changes = Vec::new();
        for (i, end) in [V2::new(100_000_000,100_000_000), V2::new(112_000_000,100_000_000), V2::new(106_000_000,110_000_000)].into_iter().enumerate() {
            let track = Track {
                uuid: Kiid::random(), locked: false, net: board.find_net_by_name("N").unwrap(), start: node, end, mid: None, width: 200_000,
                layer: F_CU, has_solder_mask: false, local_solder_mask_margin: None,
            };
            changes.push(BoardChange::Add {item: BoardTrack::Track(track), group: None});
            if i == 0 {
                continue;
            }
            let log = [Entry {of: (0..i).collect(), changes: changes.clone(), narrowed: None}];
            let failures = super::pcb_route_verify::breaches(&plan, board, &inputs, &log, &mut Default::default(), &Default::default());
            let reasons: Vec<_> = failures.iter().map(|(at,b)| (*at,b.reason.as_str())).collect();
            if if i == 1 {partial} else {complete} {
                assert_eq!(reasons.len(), 1, "{name} {i} {reasons:?}");
                assert_eq!(reasons[0].0, 0);
                assert!(reasons[0].1.starts_with("the length rule cannot be met"), "{reasons:?}");
            } else {
                assert!(reasons.is_empty(), "{name} {i} {reasons:?}");
            }
        }
    }
}

#[test]
fn a_retry_routes_to_the_connected_pad_of_a_same_layer_pour_and_undo_restores_the_open() {
    let (mut engine, path) = on_disk("inputs-retry-zone", &a_pad_outside_a_poured_zone(), "", "{}");
    engine.apply_batch(&[call("zone.fill", json!({}))]).unwrap();
    let before = crate::pcb::write_board(engine.design().pcb());
    let plan = run(&mut engine, json!({"retry":true,"plan_only":true}));
    assert_eq!(plan["connections"], 1, "{plan}");
    assert_eq!(crate::pcb::write_board(engine.design().pcb()), before);
    let output = run(&mut engine, json!({"retry":true, "vias":false}));
    assert_eq!((output["routed"].as_u64(),output["board_opens"].as_u64()), (Some(1), Some(0)), "{output}");
    let (tracks, vias) = laid(&engine);
    assert!(!tracks.is_empty() && tracks.iter().all(|&(layer,_)| layer == F_CU.0 as i32) && vias == 0);
    engine.save().unwrap();
    let checks = super::route_critic_tests::drc(&path);
    assert!(checks.keys().all(|rule| matches!(rule.as_str(), "LibFootprintIssues" | "LibFootprintMismatch")), "{checks:?}");
    engine.undo().unwrap();
    assert_eq!(crate::pcb::write_board(engine.design().pcb()), before);
}

#[test]
fn retry_does_not_attach_a_pad_to_a_floating_pour_or_route_an_unrequested_net() {
    let empty = [
        outline((96.0, 96.0), (120.0, 112.0)),
        pour(1, "GND", "F.Cu", (100.0, 100.0), (106.0, 108.0)).replace("(fill yes", "(fill yes (island_removal_mode 1)"),
        smd(2, (112.0, 104.0), (1.0, 1.0), "GND"),
    ].concat();
    let (mut engine, _) = on_disk("inputs-retry-floating", &empty, "", "{}");
    let output = run(&mut engine, json!({"retry":true}));
    assert_eq!(output["connections"], 0, "{output}");
    assert_eq!(engine.design().pcb().tracks.len(), 0);
    let items = [a_pad_outside_a_poured_zone(), smd(3,(115.,100.),(0.5,0.5),"S"), smd(4,(115.,106.),(0.5,0.5),"S")].concat();
    let (mut engine, _) = on_disk("inputs-retry-one-net", &items, "", "{}");
    let output = run(&mut engine, json!({"retry":true, "nets":["S"]}));
    assert_eq!((output["routed"].as_u64(), output["board_opens"].as_u64()), (Some(1),Some(1)), "{output}");
    let board = engine.design().pcb();
    assert!(board.tracks.iter().all(|track| board.net_name(track.net()) == "S"));
}

#[test]
fn a_retry_plans_from_the_zone_outline_when_the_stale_fill_stops_short_of_the_other_pad() {
    let items = a_pad_outside_a_poured_zone().replace("(at 112 104)", "(at 105 104)").replace("(xy 100 108))))",
        r#"(xy 100 108))) (filled_polygon (layer "F.Cu") (pts (xy 100 100) (xy 103 100) (xy 103 108) (xy 100 108))))"#);
    let (mut engine, _) = on_disk("inputs-retry-stale", &items, "", "{}");
    let before = crate::pcb::write_board(engine.design().pcb());
    assert_eq!(super::pcb_route_check::Joins::new(engine.design().pcb()).unconnected_nets().count(), 1);
    let fresh = run(&mut engine, json!({"plan_only":true, "retry":true}));
    assert_eq!(fresh["connections"], 0, "{fresh}");
    assert_eq!(crate::pcb::write_board(engine.design().pcb()), before);
    engine.apply_batch(&[call("zone.fill", json!({}))]).unwrap();
    let explicit = run(&mut engine, json!({"plan_only":true, "retry":true}));
    assert_eq!(super::pcb_route_check::Joins::new(engine.design().pcb()).unconnected_nets().count(), 0);
    assert_eq!(fresh["nets"], explicit["nets"]);
    assert_eq!(explicit["connections"], 0, "{explicit}");
}

#[test]
fn pads_on_opposite_islands_of_one_pour_are_not_joined_by_the_zone_id() {
    use crate::pcb::board_connected_item::ItemRef;
    use super::pcb_route_check::Joins;

    let items = [
        outline((96., 96.), (122., 112.)),
        pour(1, "GND", "F.Cu", (100., 100.), (118., 108.)),
        smd(1, (102., 104.), (1., 1.), "GND"),
        smd(2, (105., 104.), (1., 1.), "GND"),
        smd(3, (113., 104.), (1., 1.), "GND"),
        smd(4, (116., 104.), (1., 1.), "GND"),
        smd(5, (109., 104.), (1., 10.), "SIGNAL"),
    ].concat();
    let (mut engine, _) = on_disk("inputs-pad-islands", &items, "", "{}");
    engine.apply_batch(&[call("zone.fill", json!({}))]).unwrap();
    let board = engine.design().pcb();
    let joins = Joins::new(board);
    let zone = ItemRef::Zone(0);
    let pad = |x| ItemRef::Pad { footprint: board.footprints.iter().position(|fp| fp.pads[0].pos.x == x * 1_000_000).unwrap() as u32, pad: 0 };
    for x in [102, 105, 109, 113, 116] {
        assert_eq!(joins.joined(zone, pad(x)), x != 109);
        assert_eq!(joins.joined(pad(x), zone), x != 109);
        for y in [102, 105, 109, 113, 116] {
            assert_eq!(joins.joined(pad(x), pad(y)), x.cmp(&109) == y.cmp(&109), "{x} vs {y}");
        }
    }
}

#[test]
fn a_shared_rule_answer_never_crosses_from_one_net_to_another() {
    for (test, wide) in [("A.NetName == A.Type", "Track"), ("A.NetName == 'P\\\"X'", "P\\\"X")] {
        let items = [outline((96.0, 96.0), (120.0, 112.0)), rule_area("Bay", "allowed", (98.0, 98.0), (118.0, 110.0)), smd(1, (108.0, 104.0), (1.0, 1.0), "GND"), smd(2, (100.0, 100.0), (0.5, 0.5), "SIG"), smd(3, (100.0, 108.0), (0.5, 0.5), wide)].concat();
        let (engine, _) = on_disk("mesh-shared-answer", &items, &format!("(version 1)\n(rule \"bay\" (condition \"A.intersectsArea('Bay') && {test}\") (constraint clearance (min 1mm)))"), "{}");
        let board = engine.design().pcb();
        let inputs = RouterInputs::of(engine.design(), engine.project.as_ref(), None, None);
        let wide = wide.replace('\\', "");
        let net = |name: &str| crate::router::pns_kicad_iface::net_handle(board.nets.iter().position(|net| net == name).unwrap() as i32);
        for order in [["SIG", &wide], [&wide, "SIG"]] {
            let mut tool = inputs.build(board).unwrap();
            for name in order {
                let mut reached = 0;
                let probe = crate::router::router_tool::FieldProbe::Track { layer: F_CU, width: 200_000 };
                tool.visit_obstacle_items(net(name), None, None, None, probe, V2::new(108_000_000, 105_000_000), 2_000_000, &mut |_, reach, _, _| reached = reached.max(reach));
                assert_eq!(reached >= 1_000_000, name == wide, "{name} in {order:?}: {reached}");
            }
        }
    }
}

#[test]
fn a_pad_on_one_layer_of_a_zone_has_not_met_its_other_layer() {
    let plane = format!("(zone (net \"GND\") (layers \"F.Cu\" \"B.Cu\") (uuid \"{}\") (hatch edge 0.5) (connect_pads yes (clearance 0.2)) (min_thickness 0.2) (filled_areas_thickness no) (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3) (island_removal_mode 1)) (polygon (pts (xy 98 98) (xy 106 98) (xy 106 110) (xy 98 110)))) ", id(4, 1));
    let items = [outline((96.0, 96.0), (124.0, 112.0)), plane, smd(1, (102.0, 104.0), (1.0, 1.0), "GND"), smd(2, (110.0, 104.0), (1.0, 1.0), "S"), smd(3, (118.0, 104.0), (1.0, 1.0), "S")].concat();
    let (mut engine, _) = on_disk("mesh-one-layer", &items, "(version 1)\n(rule \"v\" (condition \"A.NetName == 'GND'\") (constraint via_count (max 0)))", "{}");
    engine.apply_batch(&[call("zone.fill", json!({}))]).unwrap();
    let output = run(&mut engine, json!({}));
    assert_eq!((&output["connections"], &output["routed"]), (&json!(2), &json!(1)), "{output}");
}

fn rejoined(engine: &mut Engine, a: (i32, i32), b: (i32, i32)) -> bool {
    engine.apply_batch(&[call("zone.fill", json!({}))]).unwrap();
    let board = engine.design().pcb();
    let pad = |(x, y): (i32, i32)| crate::pcb::board_connected_item::ItemRef::Pad { footprint: board.footprints.iter().position(|part| part.pads[0].pos == V2::new(x * 1_000_000, y * 1_000_000)).unwrap() as u32, pad: 0 };
    super::pcb_route_check::Joins::new(board).joined(pad(a), pad(b))
}

#[test]
fn a_pad_under_the_bow_of_an_arc_is_not_joined_until_copper_reaches_it() {
    let arc = format!("(arc (start 110 110) (mid 115 115) (end 120 110) (width 0.2) (locked yes) (layer \"F.Cu\") (net \"A\") (uuid \"{}\")) ", id(6, 1));
    let items = [outline((106.0, 100.0), (124.0, 124.0)), smd(1, (110.0, 110.0), (0.5, 0.5), "A"), smd(2, (120.0, 110.0), (0.5, 0.5), "A"), smd(3, (115.0, 110.0), (0.5, 0.5), "A"), smd(4, (110.0, 119.0), (0.5, 0.5), "B"), smd(5, (120.0, 119.0), (0.5, 0.5), "B"), arc].concat();
    let (mut engine, _) = on_disk("mesh-arc", &items, "", "{}");
    let output = run(&mut engine, json!({}));
    assert_eq!(output["routed"], 2, "{output}");
    assert!(rejoined(&mut engine, (110, 110), (115, 110)), "{output}");
}

fn errors(engine: &mut Engine, file: &std::path::Path, code: &str) -> usize {
    engine.save().unwrap();
    super::route_critic_tests::drc(file).get(code).copied().unwrap_or(0)
}

#[test]
fn a_signal_never_cuts_the_neck_that_joins_two_ground_pads() {
    let under = |index: u32, at: (f64, f64)| smd(index, at, (1.0, 1.0), "GND").replace("F.Cu", "B.Cu");
    let neck = format!("(zone (net \"GND\") (layer \"F.Cu\") (uuid \"{}\") (hatch edge 0.5) (connect_pads yes (clearance 0.2)) (min_thickness 0.2) (filled_areas_thickness no) (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3)) (polygon (pts (xy 100 100) (xy 108 100) (xy 108 104.75) (xy 112 104.75) (xy 112 100) (xy 120 100) (xy 120 110) (xy 112 110) (xy 112 105.25) (xy 108 105.25) (xy 108 110) (xy 100 110)))) ", id(4, 1));
    let items = [outline((99.9, 99.9), (120.1, 110.1)), neck, smd(1, (103.0, 105.0), (1.0, 1.0), "GND"), smd(2, (117.0, 105.0), (1.0, 1.0), "GND"), under(3, (102.0, 108.0)), under(6, (105.0, 108.0)), smd(4, (110.0, 101.0), (1.0, 1.0), "S"), smd(5, (110.0, 109.0), (1.0, 1.0), "S")].concat();
    let (mut engine, _) = on_disk("mesh-neck", &items, "(version 1)\n(rule \"v\" (condition \"A.NetName == 'GND'\") (constraint via_count (max 0)))", "{}");
    assert!(rejoined(&mut engine, (103, 105), (117, 105)));
    let output = run(&mut engine, json!({}));
    assert!(rejoined(&mut engine, (103, 105), (117, 105)), "{output}");
}

#[test]
fn a_lone_leg_has_no_pair_rule_but_a_retry_follows_a_connected_mate_at_class_width() {
    let items = [outline((96.0, 96.0), (124.0, 114.0)), smd(1, (100.0, 105.0), (1.0, 1.0), "D+"), smd(2, (120.0, 105.0), (1.0, 1.0), "D+"), smd(3, (110.0, 108.0), (1.0, 1.0), "D-")].concat();
    let (mut engine, file) = on_disk("mesh-lone-leg", &items, "(version 1)\n(rule \"u\" (constraint diff_pair_uncoupled (max 1mm)))", "{}");
    let output = run(&mut engine, json!({}));
    assert_eq!(errors(&mut engine, &file, "DiffPairUncoupledLengthTooLong"), 0, "{output}");

    let items = items + &smd(4, (120.0, 108.0), (1.0, 1.0), "D-")
        + &format!("(segment (start 110 108) (end 120 108) (width 0.33) (layer \"F.Cu\") (net \"D-\") (uuid \"{}\"))", id(7, 1));
    let project = r#"{"net_settings":{"classes":[{"name":"Default","track_width":0.2},{"name":"USB","diff_pair_width":0.33,"diff_pair_gap":0.15}],"netclass_patterns":[{"netclass":"USB","pattern":"D*"}]}}"#;
    let (mut engine, _) = on_disk("retry-fixed-mate", &items, "", project);
    let mate = engine.design().pcb().tracks[0].clone();
    let mut narrow = json!({"nets":["D+"],"retry":true,"pairs":false,"intent_overrides":[{"net":"D+","width_mm":0.105}]});
    let refused = engine.apply_batch(&[call("board.autoroute", narrow.clone())]).err().expect("retry narrowed the pair");
    let reason = refused.error.to_string();
    assert!(reason.contains("0.33 mm") && reason.contains("0.105 mm"), "{reason}");
    let mut other = narrow.clone();
    other["intent_overrides"][0]["net"] = json!("D-");
    other["plan_only"] = json!(true);
    assert_eq!(run(&mut engine, other)["nets"][0]["width_nm"], 330000);
    narrow["intent_overrides"][0]["soft"] = json!(true);
    narrow["plan_only"] = json!(true);
    assert_eq!(run(&mut engine, narrow)["nets"][0]["width_nm"], 105000);
    let output = run(&mut engine, json!({"nets":["D+"],"retry":true,"shove":true}));
    assert_eq!(output["board_opens"], 0, "{output}");
    assert_eq!(output["pairs"][0]["pair"], json!(["D+","D-"]), "{output}");
    assert!(engine.design().pcb().tracks.contains(&mate));
    assert!(laid(&engine).0.iter().all(|&(_, width)| width == 330_000));
}

#[test]
fn a_pair_keeps_the_via_count_of_each_leg() {
    let under = |index: u32, at: (f64, f64), net: &str| smd(index, at, (0.5, 0.5), net).replace("F.Cu", "B.Cu");
    let items = [outline((96.0, 96.0), (124.0, 114.0)), smd(1, (100.0, 105.0), (0.5, 0.5), "D+"), smd(2, (100.0, 106.0), (0.5, 0.5), "D-"), under(3, (120.0, 105.0), "D+"), under(4, (120.0, 106.0), "D-")].concat();
    let (mut engine, file) = on_disk("mesh-via-count", &items, "(version 1)\n(rule \"z\" (condition \"A.NetName == 'D+'\") (constraint via_count (max 0)))", "{}");
    let output = run(&mut engine, json!({}));
    assert_eq!(errors(&mut engine, &file, "ViaCountOutOfRange"), 0, "{output}");
}

#[test]
fn an_old_mask_bridge_does_not_hide_a_new_one_on_the_same_opening() {
    let opening = format!("(gr_rect (start 110 110) (end 120 120) (stroke (width 0.05) (type default)) (fill yes) (layer \"F.Mask\") (uuid \"{}\")) ", id(3, 2));
    let items = [outline((100.0, 104.0), (130.0, 126.0)), opening, smd(1, (112.0, 112.0), (0.5, 0.5), "X"), smd(2, (118.0, 112.0), (0.5, 0.5), "Y"), smd(3, (105.0, 117.0), (0.5, 0.5), "T"), smd(4, (125.0, 117.0), (0.5, 0.5), "T")].concat();
    let (mut engine, file) = on_disk("mesh-mask", &items, "", "{}");
    let before = errors(&mut engine, &file, "SoldermaskBridge");
    assert!(before > 0);
    let output = run(&mut engine, json!({}));
    assert_eq!(output["routed"], 1, "{output}");
    assert_eq!(errors(&mut engine, &file, "SoldermaskBridge"), before, "{output}");
}

#[test]
fn checkpoints_keep_the_matched_pair_and_ignore_offers_after_cancellation() {
    use super::job::Job;
    use super::pcb_route_auto::{Checked, Checkpoints};
    let items = [
        outline((96.0, 96.0), (120.0, 112.0)),
        smd(1, (100.0, 104.0), (1.0, 0.3), "D+"), smd(2, (116.0, 104.0), (1.0, 0.3), "D+"),
        smd(3, (100.0, 104.5), (1.0, 0.3), "D-"), smd(4, (116.0, 104.5), (1.0, 0.3), "D-"),
    ].concat();
    let (engine, file) = on_disk("mesh-offer", &items, "", "{}");
    let board = engine.design().pcb();
    let inputs = RouterInputs::of(engine.design(), engine.project.as_ref(), None, None);
    let plan = Plan::read(board, &file, &Args::parse(AUTOROUTE.args, &json!({})).unwrap()).unwrap();
    let nets = plan.connections.iter().map(|c| c.net).collect();
    let mut spec = super::pcb_route_spec::Spec::read(board, &file, inputs.project_file(), None, &nets, None);
    let job = Job::default();
    let mut checkpoints = Checkpoints::default();
    let candidate = |shorten: i32| {
        let log = plan.connections.iter().enumerate().map(|(i, c)| {
            let mut end = c.to;
            if i == 0 {
                end.x -= (c.to.x - c.from.x).signum() * shorten;
            }
            let item = BoardTrack::Track(Track {
                uuid: Kiid::random(), locked: false, net: c.net, start: c.from, end, mid: None, width: 200_000,
                layer: F_CU, has_solder_mask: false, local_solder_mask_margin: None,
            });
            Entry { of: vec![i], changes: vec![BoardChange::Add { item, group: None }], narrowed: None }
        }).collect();
        Checked { board_open: 0, open: 0, pairs: 1, log, tried: Default::default() }
    };
    assert!(checkpoints.offer(&plan, board, &inputs, candidate(400_000), &job, &mut spec));
    assert!(checkpoints.offer(&plan, board, &inputs, candidate(0), &job, &mut spec));
    assert!(!checkpoints.offer(&plan, board, &inputs, candidate(400_000), &job, &mut spec));
    let mut late = Checkpoints::default();
    job.cancel();
    assert!(!late.offer(&plan, board, &inputs, candidate(0), &job, &mut spec));
    assert_eq!(late.held_open(), None);
}
