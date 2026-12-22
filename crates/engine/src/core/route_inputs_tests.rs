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
fn ratsnest_pages_count_only_requested_nets_and_resume_without_repeating_an_edge() {
    let mut items = String::new();
    for (i, name) in ["A", "A", "B", "B", "C", "C"].into_iter().enumerate() {
        items.push_str(&smd(i as u32 + 1, (100.0 + 4.0 * i as f64, 100.0), (1.0, 1.0), name));
    }
    let (engine, _) = on_disk("ratsnest-page", &items, "", "{}");
    let read = |args: Value| engine.query("board.ratsnest", &args);
    let all = read(json!({})).unwrap();
    assert_eq!(all["edges"].as_array().unwrap().len(), 3);
    assert!(all.get("total").is_none());
    let counts = read(json!({"nets":["A","C","A"],"limit":0})).unwrap();
    assert_eq!(counts, json!({"nets":{"A":1,"C":1},"total":2,"edges":[]}));
    let first = read(json!({"nets":["A","C"],"limit":1})).unwrap();
    assert_eq!(first["next_from"], 1);
    let second = read(json!({"nets":["A","C"],"limit":1,"from":first["next_from"]})).unwrap();
    assert!(second.get("next_from").is_none());
    let mut xs = [&first, &second].map(|page| {
        assert_eq!(page["edges"].as_array().unwrap().len(), 1);
        assert_eq!(page["total"], 2);
        let e = &page["edges"][0];
        [e["source"]["at"][0].as_i64().unwrap(), e["target"]["at"][0].as_i64().unwrap()]
    }).concat();
    xs.sort_unstable();
    assert_eq!(xs, [100_000_000, 104_000_000, 116_000_000, 120_000_000]);
    for args in [json!({"nets":[]}),json!({"nets":["A","missing"]}),json!({"net":"A","nets":["C"]}),
        json!({"from":-1,"limit":3}),json!({"from":1}),json!({"limit":101})] {
        assert!(read(args.clone()).is_err(), "{args}");
    }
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
    let output = run(&mut engine, json!({}));
    assert_eq!(output["routed"].as_u64(), Some(1), "{output}");
    let narrowed = output["narrowed"].as_array().unwrap();
    let width = narrowed.first().and_then(|entry| entry["width_nm"].as_i64()).unwrap_or(0);
    assert!(narrowed.len() == 1 && (250_000..400_000).contains(&width), "{output}");
    assert!(laid(&engine).0.iter().all(|&(_, track)| i64::from(track) == width), "{output}");

    let first = [smd(3, (100.0, 104.0), (1.5, 1.5), "A"), smd(4, (97.5, 104.0), (1.0, 1.0), "A")].concat();
    let narrow = [smd(1, (108.0, 104.0), (0.3, 0.3), "A"), smd(2, (108.95, 104.0), (1.0, 1.0), "B")].concat();
    let (mut tracked, _) = on_disk("inputs-narrow-tracked", &format!("{}{first}{narrow}", outline((96.0, 96.0), (120.0, 112.0))), "", &project(0.5, 0.25, 0.25));
    let output = run(&mut tracked, json!({}));
    assert_eq!(output["routed"].as_u64(), Some(2), "{output}");

    let (mut strict, _) = on_disk("inputs-narrow-floor", &items, "", &project(0.5, 0.25, 0.45));
    let output = run(&mut strict, json!({}));
    assert_eq!(output["routed"].as_u64(), Some(0), "{output}");
    assert!(output["failed"][0]["reason"].as_str().unwrap().contains("no room"), "{output}");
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
fn plan_only_reports_without_changing_the_board() {
    let items = [outline((96.0, 96.0), (120.0, 112.0)), smd(1, (100.0, 100.0), (1.0, 1.0), "A"), smd(2, (116.0, 100.0), (1.0, 1.0), "A"), smd(3, (100.0, 104.0), (1.0, 1.0), "B"), smd(4, (116.0, 104.0), (1.0, 1.0), "B"), smd(5, (100.0, 108.0), (1.0, 1.0), "C"), smd(6, (116.0, 108.0), (1.0, 1.0), "C")].concat();
    let (mut engine, path) = on_disk("inputs-plan", &items, "", "{}");
    let before = std::fs::read_to_string(&path).unwrap();
    let started = std::time::Instant::now();
    let output = run(&mut engine, json!({ "plan_only": true }));
    assert!(started.elapsed().as_secs() < 2, "{:?}", started.elapsed());
    engine.save().unwrap();
    assert_eq!(output["connections"].as_u64(), Some(3), "{output}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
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
fn the_reference_net_of_a_cell_over_a_split_plane_changes_across_the_split() {
    let items = [outline((90.0,90.0),(120.0,110.0)),
        pour(1,"GND","B.Cu",(90.0,90.0),(104.5,110.0)),
        pour(2,"VDD","B.Cu",(105.5,90.0),(120.0,110.0))].concat().replace("(fill yes", "(fill yes (island_removal_mode 1)");
    let (mut engine, _) = on_disk("plane-slot", &items, "", "{}");
    engine.apply_batch(&[call("zone.fill",json!({}))]).unwrap();
    let board = engine.design().pcb();
    let map = super::pcb_route_auto::planes::PlaneMap::new(board);
    let site = |x| V2::new(x*1_000_000,100_000_000);
    assert_eq!(map.reference(F_CU,site(101)),board.find_net_by_name("GND").unwrap());
    assert_eq!(map.reference(F_CU,site(105)),-1);
    assert_eq!(map.reference(F_CU,site(109)),board.find_net_by_name("VDD").unwrap());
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
fn new_tracks_stay_on_the_given_layers_and_a_net_with_its_own_layers_uses_those() {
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
}

#[test]
fn a_connection_stays_open_rather_than_use_a_layer_that_layers_leaves_out() {
    let wall = rule_area("wall","not_allowed",(104.5,89.0),(105.5,111.0)).replace("\"F.Cu\" \"B.Cu\"","\"B.Cu\"");
    let items = [outline((90.0,90.0),(120.0,110.0)),drilled(1,(100.0,100.0),"A"),drilled(2,(110.0,100.0),"A"),wall].concat();
    let (mut engine, _) = on_disk("layers-wall", &items, "", "{}");
    let plan = run(&mut engine,json!({"layers":["B.Cu"],"plan_only":true}));
    let searched: Vec<_> = plan["layers"].as_array().unwrap().iter().map(|row| (row["layer"].as_str().unwrap(),row["searched"].as_bool().unwrap())).collect();
    assert_eq!(searched,[("F.Cu",false),("B.Cu",true)]);
    for retry in [false,true] {
        let report = run(&mut engine,json!({"layers":["B.Cu"],"retry":retry}));
        assert_eq!((&report["routed"],&report["connections"]),(&json!(0),&json!(1)),"{report}");
        assert!(engine.design().pcb().tracks.is_empty());
    }
    let free = run(&mut engine,json!({}));
    assert_eq!(free["routed"],1,"{free}");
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
fn a_target_pad_on_a_layer_that_layers_leaves_out_stays_open() {
    let items = [outline((90.0,90.0),(120.0,110.0)),drilled(1,(100.0,100.0),"A"),smd(2,(110.0,100.0),(1.0,1.0),"A")].concat();
    let (mut engine, _) = on_disk("layers-target", &items, "", "{}");
    let report = run(&mut engine,json!({"layers":["B.Cu"]}));
    assert_eq!((&report["routed"],&report["failed"][0]["kind"]),(&json!(0),&json!("no_pad_layer")),"{report}");
    assert!(engine.design().pcb().tracks.is_empty());
}

#[test]
fn a_name_that_is_no_copper_layer_of_the_board_is_refused_in_both_places() {
    let items = [smd(1,(100.0,100.0),(1.0,1.0),"A"),smd(2,(110.0,100.0),(1.0,1.0),"A")].concat();
    let (mut engine, _) = on_disk("layers-names", &items, "", "{}");
    for (names, said) in [(json!(["F.Cu","Top"]),"\"Top\" is not a copper layer"),(json!(["F.SilkS"]),"\"F.SilkS\" is not a copper layer"),(json!(["In1.Cu"]),"which has F.Cu, B.Cu"),(json!([]),"at least one copper layer")] {
        for (key, args) in [("layers",json!({"layers":names})),("intent_overrides",json!({"intent_overrides":[{"net":"A","layers":names}]}))] {
            let error = engine.apply_batch(&[call("board.autoroute",args)]).unwrap_err().error.to_string();
            assert!(error.contains(key) && error.contains(said),"{error}");
        }
    }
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
fn a_channel_that_is_44_micrometres_too_narrow_is_reported_with_its_gap_and_a_fix_that_works() {
    let pad = |i, at, size, net| smd(i, at, size, net).replace("(pad ", &format!("(property \"Reference\" \"P{i}\" (at 0 -2 0) (layer \"F.Fab\")) (pad "));
    let items = [
        outline((97.0, 95.0), (113.0, 105.0)),
        pad(1, (100.0, 100.0), (1.0, 1.0), "A"),
        pad(2, (110.0, 100.0), (1.0, 1.0), "A"),
        pad(3, (105.0, 97.38625), (1.0, 4.7725), "WALL"),
        pad(4, (105.0, 102.61375), (1.0, 4.7725), "WALL"),
    ].concat();
    let route = |tag: &str, width| {
        let (mut engine, _) = on_disk(tag, &items, "", &project(width, 0.125, 0.15));
        run(&mut engine, json!({"nets":["A"], "vias":false, "variants":false, "intent":false}))
    };
    let before = route("diag-before", 0.25);
    let row = &before["failed"][0];
    assert_eq!(row["kind"], "blocked_channel", "{before}");
    assert_eq!(row["gap_um"], 455, "{row}");
    assert_eq!(row["need_um"], 499, "{row}");
    assert!(matches!(row["blocker"].as_str().unwrap().split_whitespace().nth(1), Some("P3.1" | "P4.1")), "{row}");
    let width: f64 = row["fix"].as_str().unwrap().split_whitespace().nth(1).unwrap().parse().unwrap();
    assert_eq!(width, 0.20);
    let after = route("diag-after", width);
    assert_eq!(after["routed"], 1, "{after}");
    assert_eq!(after["failed"], json!([]));
    crate::test_ref::route_evidence("diag", &[json!({"identity":{"row":"diag"},"diag":{"fix_true":after["routed"]}})]);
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
fn a_plane_drop_can_leave_an_elongated_pad_off_centre() {
    let items = [outline((95.,95.),(110.,105.)),
        r#"(zone (net "GND") (layer "B.Cu") (uuid "eeeeeeee-0000-4000-8000-000000000411") (hatch edge 0.5) (connect_pads yes (clearance 0.2)) (min_thickness 0.1) (fill yes (island_removal_mode 1) (thermal_gap 0.3) (thermal_bridge_width 0.3)) (polygon (pts (xy 99.8 99.85) (xy 100.4 99.85) (xy 101.15 99.1) (xy 101.4 99.1) (xy 101.4 99.4) (xy 100.65 100.15) (xy 99.8 100.15))))"#.to_string(),
        smd(1,(100.,100.),(1.55,0.6),"GND")].concat();
    let (mut engine, path) = on_disk("offset-drop", &items, "", &project(0.15,0.15,0.1));
    let report = run(&mut engine, json!({}));
    assert_eq!(report["routed"], 1, "{report}");
    let pcb = engine.design().pcb();
    let via = pcb.tracks.iter().find_map(|t| match t { BoardTrack::Via(v) => Some(v.pos), _ => None });
    let via = via.unwrap();
    let centre = V2::new(100_000_000,100_000_000);
    assert!((via - centre).euclidean_norm() <= 1_500_000 && via.x - centre.x > centre.y - via.y && via.y < centre.y);
    assert!(pcb.tracks.iter().any(|item| matches!(item, BoardTrack::Track(t)
        if t.end == via && t.start.y == centre.y && (1..775_000).contains(&(t.start.x - centre.x))
            && t.end.x - t.start.x == t.start.y - t.end.y)));
    engine.save().unwrap();
    let issues = super::route_critic_tests::drc(&path);
    assert_eq!(issues.get("DanglingVia"), None, "{issues:?}");
    assert_eq!(issues.get("UnconnectedItems"), None, "{issues:?}");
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
