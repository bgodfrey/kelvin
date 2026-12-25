use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};

use crate::jobs::{RPT_SEVERITY_ERROR, RPT_SEVERITY_EXCLUSION, RPT_SEVERITY_WARNING};
use crate::libeval::units::EdaUnits;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::drc::job::DrcBoard;
use crate::pcb::drc::provider::RunOptions;
use crate::pcb::drc::report::{Providers, Violation, effective_exclusions, resolve_exclusions};
use crate::pcb::drc::run::run_tests;
use crate::pcb::track::BoardTrack;

use super::Engine;
use super::job::Job;
use super::pcb_tests::{board, call};

fn uid(group: u32, index: u32) -> String {
    format!("abababab-{group:04}-4000-8000-{index:012}")
}

fn smd(index: u32, at: (f64, f64), net: &str, layer: &str, size: f64) -> String {
    format!(
        "(footprint \"P\" (layer \"F.Cu\") (uuid \"{}\") (at {} {}) (pad \"1\" smd rect (at 0 0) (size {size} {size}) (layers \"{layer}\") (net \"{net}\") (uuid \"{}\"))) ",
        uid(1, index), at.0, at.1, uid(2, index)
    )
}

fn pad(index: u32, at: (f64, f64), net: &str) -> String {
    smd(index, at, net, "F.Cu", 1.0)
}

fn seg(index: u32, a: (f64, f64), b: (f64, f64), net: &str, extra: &str) -> String {
    format!("(segment (start {} {}) (end {} {}) (width 0.2) {extra} (layer \"F.Cu\") (net \"{net}\") (uuid \"{}\")) ", a.0, a.1, b.0, b.1, uid(3, index))
}

fn outline(x0: f64, y0: f64, x1: f64, y1: f64) -> String {
    format!("(gr_rect (start {x0} {y0}) (end {x1} {y1}) (stroke (width 0.05) (type default)) (fill no) (layer \"Edge.Cuts\") (uuid \"{}\")) ", uid(4, 1))
}

fn zone(index: u32, net: &str, x0: f64, y0: f64, x1: f64, y1: f64, clearance: f64, priority: u32) -> String {
    format!(
        "(zone (net \"{net}\") (layer \"F.Cu\") (uuid \"{}\") (hatch edge 0.5) (priority {priority}) (connect_pads yes (clearance {clearance})) (min_thickness 0.2) (filled_areas_thickness no) (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3)) (polygon (pts (xy {x0} {y0}) (xy {x1} {y0}) (xy {x1} {y1}) (xy {x0} {y1})))) ",
        uid(5, index)
    )
}

fn project(classes: &[(&str, f64, f64)]) -> String {
    let mut list = vec![r#"{"name":"Default","clearance":0.2,"track_width":0.2,"via_diameter":0.6,"via_drill":0.3,"priority":2147483647}"#.to_string()];
    let mut patterns = Vec::new();
    for (index, (net, width, clearance)) in classes.iter().enumerate() {
        list.push(format!(r#"{{"name":"C{net}","clearance":{clearance},"track_width":{width},"via_diameter":0.8,"via_drill":0.4,"priority":{index}}}"#));
        patterns.push(format!(r#"{{"netclass":"C{net}","pattern":"{net}"}}"#));
    }
    format!(r#"{{"meta":{{"filename":"b.kicad_pro","version":3}},"net_settings":{{"classes":[{}],"meta":{{"version":4}},"netclass_patterns":[{}]}}}}"#, list.join(","), patterns.join(","))
}

pub(super) fn on_disk(name: &str, items: &str, rules: &str, project: &str) -> (Engine, PathBuf) {
    let dir = crate::test_ref::scratch(&format!("critic2-{name}"));
    let file = dir.join("b.kicad_pcb");
    std::fs::write(&file, crate::pcb::write_board(&crate::pcb::board::Board::default())).unwrap();
    std::fs::write(dir.join("b.kicad_pro"), "{}").unwrap();
    let mut engine = Engine::open(&file).unwrap();
    engine.apply_batch(&[call("item.add", json!({ "document": "b.kicad_pcb", "text": items }))]).unwrap();
    engine.save().unwrap();
    drop(engine);
    std::fs::write(dir.join("b.kicad_pro"), project).unwrap();
    if !rules.is_empty() {
        std::fs::write(dir.join("b.kicad_dru"), rules).unwrap();
    }
    (Engine::open(&file).unwrap(), file)
}

pub(super) fn checked(path: &Path, report_all_track_errors: bool) -> (Vec<Violation>, BoardDesignSettings) {
    let mut drc = DrcBoard::load(path).unwrap();
    drc.refill_zones();
    drc.rebuild_connectivity();
    let expr = drc.expr_board();
    let engine = drc.engine(&expr);
    let exclusions = effective_exclusions(&expr);
    let options = RunOptions { units: EdaUnits::Mm, report_all_track_errors, test_footprints: false };
    let mut violations = run_tests(&engine, &expr, &drc.state, options, None);
    resolve_exclusions(&mut violations, &exclusions);
    let design = drc.design.clone();
    (violations, design)
}

pub(super) fn drc(path: &Path) -> BTreeMap<String, usize> {
    let (violations, design) = checked(path, false);
    let providers = Providers::new(&violations, &design, RPT_SEVERITY_ERROR | RPT_SEVERITY_WARNING | RPT_SEVERITY_EXCLUSION);
    let mut found = BTreeMap::new();
    for index in providers.markers.iter().chain(&providers.ratsnest) {
        *found.entry(format!("{:?}", violations[*index].code)).or_insert(0) += 1;
    }
    found
}

pub(super) fn added(before: &BTreeMap<String, usize>, after: &BTreeMap<String, usize>) -> Vec<String> {
    after
        .iter()
        .filter(|&(code, &count)| code != "UnconnectedItems" && count > before.get(code).copied().unwrap_or(0))
        .map(|(code, &count)| format!("{code} +{}", count - before.get(code).copied().unwrap_or(0)))
        .collect()
}

fn run(engine: &mut Engine, args: Value) -> Value {
    engine.apply_batch(&[call("board.autoroute", args)]).unwrap().output.remove(0)
}

fn saved_added(engine: &mut Engine, path: &Path, before: &BTreeMap<String, usize>) -> (Vec<String>, BTreeMap<String, usize>) {
    engine.save().unwrap();
    let after = drc(path);
    (added(before, &after), after)
}

fn rule_case(name: &str, items: &str, rules: &str, project: &str, args: Value) -> (Value, Vec<String>) {
    let (mut engine, path) = on_disk(name, items, rules, project);
    let before = drc(&path);
    let output = run(&mut engine, args);
    let (new, _) = saved_added(&mut engine, &path, &before);
    println!("[{name}] routed {} of {}; failed {}; DRC added {new:?}", output["routed"], output["connections"], output["failed"]);
    (output, new)
}

const SKEW: &str = "(version 1)\n(rule \"match\" (condition \"A.NetName == 'A' || A.NetName == 'B'\") (constraint skew (max 1mm)))\n";

#[test]
fn crit_skew_cases() {
    let cases: [(&str, fn()); 4] = [("crit_skew_the_new_net_is_the_longer_one", || {
                let items = [pad(1, (5.0, 10.0), "A"), pad(2, (45.0, 10.0), "A"), pad(3, (10.0, 20.0), "B"), pad(4, (30.0, 20.0), "B"), seg(1, (10.0, 20.0), (30.0, 20.0), "B", "")].concat();
                let (output, new) = rule_case("skew-long", &items, SKEW, "{}", json!({}));
                assert!(new.is_empty(), "{new:?} {output}");
                        }),
        ("crit_skew_the_new_net_is_the_shorter_one", || {
                let items = [pad(1, (10.0, 10.0), "A"), pad(2, (30.0, 10.0), "A"), pad(3, (5.0, 20.0), "B"), pad(4, (45.0, 20.0), "B"), seg(1, (5.0, 20.0), (45.0, 20.0), "B", "")].concat();
                let (output, new) = rule_case("skew-short", &items, SKEW, "{}", json!({}));
                assert!(new.is_empty(), "{new:?} {output}");
                        }),
        ("crit_skew_both_unrouted", || {
                let items = [pad(1, (10.0, 10.0), "A"), pad(2, (30.0, 10.0), "A"), pad(3, (5.0, 20.0), "B"), pad(4, (45.0, 20.0), "B")].concat();
                let (output, new) = rule_case("skew-both", &items, SKEW, "{}", json!({}));
                assert!(new.is_empty(), "{new:?} {output}");
                        }),
        ("crit_skew_a_clean_board_gets_no_violation_when_the_routed_net_grows_longest", || {
                let items = [
                    pad(1, (10.0, 10.0), "A"),
                    pad(2, (30.0, 10.0), "A"),
                    pad(5, (50.0, 10.0), "A"),
                    seg(1, (10.0, 10.0), (30.0, 10.0), "A", ""),
                    pad(3, (10.0, 20.0), "B"),
                    pad(4, (30.0, 20.0), "B"),
                    seg(2, (10.0, 20.0), (30.0, 20.0), "B", ""),
                ]
                .concat();
                let (output, new) = rule_case("skew-grow", &items, SKEW, "{}", json!({}));
                assert!(new.is_empty(), "{new:?} {output}");
                        }),
    ];
    crate::test_ref::run_cases(&cases);
}

#[test]
fn crit_length_window_is_refused_and_named() {
    let items = [pad(1, (10.0, 10.0), "A"), pad(2, (30.0, 10.0), "A")].concat();
    let rules = "(version 1)\n(rule \"shortnet\" (condition \"A.NetName == 'A'\") (constraint length (max 15mm)))\n";
    let (output, new) = rule_case("length", &items, rules, "{}", json!({}));
    assert!(new.is_empty(), "{new:?}");
    assert_eq!(output["routed"], 0);
    let reason = output["failed"][0]["reason"].as_str().unwrap();
    println!("reason: {reason}");
    assert!(reason.contains("shortnet") && reason.contains("15") && reason.contains("20"), "{reason}");
}

#[test]
fn crit_via_count_rule_is_kept() {
    let items = [outline(6.0, 6.0, 22.0, 14.0), pad(1, (10.0, 10.0), "A"), smd(2, (18.0, 10.0), "A", "B.Cu", 1.0)].concat();
    let rules = "(version 1)\n(rule \"novia\" (constraint via_count (max 0)))\n";
    let (output, new) = rule_case("via-count", &items, rules, "{}", json!({}));
    assert!(new.is_empty(), "{new:?} {output}");
}

#[test]
fn crit_other_rules_are_kept() {
    let items = [outline(6.0, 6.0, 22.0, 14.0), pad(1, (10.0, 10.0), "A"), pad(2, (18.0, 10.0), "A")].concat();
    let vias = [outline(6.0, 6.0, 22.0, 14.0), pad(1, (10.0, 10.0), "A"), smd(2, (18.0, 10.0), "A", "B.Cu", 1.0)].concat();
    let cases: [(&str, &str, &str); 5] = [
        ("width-max", &items, "(version 1)\n(rule \"thin\" (constraint track_width (max 0.15mm)))\n"),
        ("via-diameter", &vias, "(version 1)\n(rule \"bigvia\" (constraint via_diameter (min 1.0mm)))\n"),
        ("via-hole", &vias, "(version 1)\n(rule \"bighole\" (constraint hole_size (min 0.5mm)))\n"),
        ("annular", &vias, "(version 1)\n(rule \"ring\" (constraint annular_width (min 0.4mm)))\n"),
        ("segment-length", &items, "(version 1)\n(rule \"seglen\" (constraint track_segment_length (max 5mm)))\n"),
    ];
    let mut broken = Vec::new();
    for (name, items, rules) in cases {
        let (_, new) = rule_case(name, items, rules, "{}", json!({}));
        if !new.is_empty() {
            broken.push(format!("{name}: {new:?}"));
        }
    }
    assert!(broken.is_empty(), "{broken:#?}");
}

fn open_edges(engine: &Engine) -> usize {
    ConnectivityData::build(&mut engine.design().pcb().clone()).unconnected_edges().len()
}

fn filled_open_nets(engine: &mut Engine, path: &Path) -> Vec<String> {
    engine.save().unwrap();
    let mut drc = DrcBoard::load(path).unwrap();
    drc.refill_zones();
    drc.rebuild_connectivity();
    let mut board = drc.board.clone();
    let mut found: Vec<String> = ConnectivityData::build(&mut board).unconnected_edges().iter().map(|edge| board.nets[edge.net as usize].clone()).collect();
    found.sort();
    found
}

fn filled_unconnected(engine: &mut Engine, path: &Path) -> usize {
    engine.save().unwrap();
    drc(path).get("UnconnectedItems").copied().unwrap_or(0)
}

#[test]
fn crit_unfilled_zone_does_not_refuse_a_signal() {
    let items = [outline(100.0, 96.0, 120.0, 114.0), zone(1, "GND", 100.0, 100.0, 120.0, 110.0, 0.2, 0), pad(1, (103.0, 105.0), "GND"), pad(2, (117.0, 105.0), "GND"), pad(3, (110.0, 98.0), "A"), pad(4, (110.0, 102.0), "A")].concat();
    for (tag, args) in [("unfilled-a", json!({ "nets": ["A"] })), ("unfilled-all", json!({}))] {
        let (mut engine, path) = on_disk(tag, &items, "", "{}");
        let output = run(&mut engine, args);
        assert_eq!(output["connections"], 1, "the fill already connects GND: {output}");
        assert_eq!(output["routed"], 1, "{output}");
        let board = engine.design().pcb();
        let signal = board.find_net_by_name("A").unwrap();
        assert!(board.tracks.iter().all(|track| track.net() == signal), "{tag}");
        assert_eq!(filled_open_nets(&mut engine, &path), Vec::<String>::new(), "{tag}");
    }
}

#[test]
fn crit_one_cutter_does_not_refuse_the_innocent() {
    let mut items = vec![outline(100.0, 80.0, 160.0, 120.0), zone(1, "GND", 100.0, 100.0, 160.0, 104.0, 0.2, 0), pad(1, (102.0, 102.0), "GND"), pad(2, (158.0, 102.0), "GND"), pad(3, (106.0, 99.0), "CUT"), pad(4, (106.0, 105.0), "CUT")];
    for k in 0..6u32 {
        let x = 112.0 + f64::from(k) * 7.0;
        items.push(pad(10 + 2 * k, (x, 85.0), &format!("S{k}")));
        items.push(pad(11 + 2 * k, (x, 101.0 + f64::from(k) * 0.05), &format!("S{k}")));
    }
    let (mut control, _) = on_disk("innocent-control", &items.concat(), "", "{}");
    control.apply_batch(&[call("zone.fill", json!({}))]).unwrap();
    let alone = run(&mut control, json!({ "nets": (0..6).map(|k| format!("S{k}")).collect::<Vec<_>>(), "vias": false }));
    println!("without CUT: routed {} of {}", alone["routed"], alone["connections"]);
    let (mut engine, path) = on_disk("innocent", &items.concat(), "", "{}");
    engine.apply_batch(&[call("zone.fill", json!({}))]).unwrap();
    let mut nets = vec!["CUT".to_string()];
    nets.extend((0..6).map(|k| format!("S{k}")));
    let started = std::time::Instant::now();
    let output = run(&mut engine, json!({ "nets": nets, "vias": false }));
    let open = filled_open_nets(&mut engine, &path);
    println!("routed {} of {} in {:?}; open after {open:?}; failed {}", output["routed"], output["connections"], started.elapsed(), output["failed"]);
    assert_eq!(output["routed"], 6, "only the net that cuts the zone should fail");
}

#[test]
fn crit_a_zone_cut_from_outside_its_bounding_box() {
    let items = [outline(95.0, 90.0, 125.0, 110.0), zone(1, "GND", 100.0, 100.0, 120.0, 100.4, 0.5, 0), smd(1, (101.0, 100.2), "GND", "F.Cu", 0.4), smd(2, (119.0, 100.2), "GND", "F.Cu", 0.4), smd(3, (106.0, 99.2), "A", "F.Cu", 0.4), smd(4, (114.0, 99.2), "A", "F.Cu", 0.4)].concat();
    let (mut engine, path) = on_disk("outside-bbox", &items, "", &project(&[("A", 1.4, 0.2)]));
    engine.apply_batch(&[call("zone.fill", json!({}))]).unwrap();
    let before = filled_open_nets(&mut engine, &path);
    let output = run(&mut engine, json!({ "nets": ["A"], "vias": false }));
    let after = filled_open_nets(&mut engine, &path);
    println!("open nets {before:?} -> {after:?}; routed {}; failed {}; tracks {:?}", output["routed"], output["failed"], copper(&engine));
    assert!(!after.iter().any(|net| net == "GND"), "GND was cut: {before:?} -> {after:?}");
}

#[test]
fn crit_a_zone_cut_behind_a_higher_priority_zone() {
    let items = [
        outline(95.0, 90.0, 125.0, 118.0),
        zone(1, "GND", 100.0, 100.0, 120.0, 110.0, 0.2, 0),
        zone(2, "PWR", 108.0, 99.0, 112.0, 108.0, 0.2, 1),
        pad(1, (103.0, 105.0), "GND"),
        pad(2, (117.0, 105.0), "GND"),
        pad(5, (110.0, 101.0), "PWR"),
        pad(3, (110.0, 108.9), "A"),
        pad(4, (110.0, 113.0), "A"),
    ]
    .concat();
    let mut cut = Vec::new();
    for fill_first in [false, true] {
        let (mut engine, path) = on_disk(&format!("priority-{fill_first}"), &items, "", "{}");
        if fill_first {
            engine.apply_batch(&[call("zone.fill", json!({}))]).unwrap();
        }
        let before = filled_open_nets(&mut engine, &path);
        let output = run(&mut engine, json!({ "nets": ["A"], "vias": false }));
        let after = filled_open_nets(&mut engine, &path);
        println!("fill first {fill_first}: open nets {before:?} -> {after:?}; routed {}; failed {}", output["routed"], output["failed"]);
        if after.iter().any(|net| net == "GND") {
            cut.push(fill_first);
        }
    }
    assert!(cut.is_empty(), "GND was cut with fill_first = {cut:?}");
}

#[test]
fn crit_a_refused_route_leaves_the_board_text_identical() {
    let items = [outline(100.0, 96.0, 120.0, 114.0), zone(1, "GND", 100.0, 100.0, 120.0, 110.0, 0.2, 0), pad(1, (103.0, 105.0), "GND"), pad(2, (117.0, 105.0), "GND"), pad(3, (110.0, 98.0), "A"), pad(4, (110.0, 112.0), "A")].concat();
    let (mut engine, _) = on_disk("bytes", &items, "", "{}");
    engine.apply_batch(&[call("zone.fill", json!({}))]).unwrap();
    let text = crate::pcb::write_board(engine.design().pcb());
    let output = run(&mut engine, json!({ "nets": ["A"], "vias": false }));
    assert_eq!(output["routed"], 0, "{output}");
    assert_eq!(crate::pcb::write_board(engine.design().pcb()), text);
}

fn cancel_after(engine: &mut Engine, args: Value, steps: usize) -> Value {
    let job = Arc::new(Job::default());
    let watched = job.clone();
    let watcher = std::thread::spawn(move || {
        loop {
            let (done, total) = watched.progress();
            if total > 0 && done >= steps {
                watched.cancel();
                return;
            }
            std::hint::spin_loop();
        }
    });
    let output = run_with(engine, args, &job);
    watcher.join().unwrap();
    output
}

pub(super) fn run_with(engine: &mut Engine, args: Value, job: &Job) -> Value {
    let done = engine.autoroute_input(&args).unwrap().run(job).unwrap();
    assert!(engine.hand_over_autorouted(done));
    engine.apply_batch(&[call("board.merge_autorouted", json!({}))]).unwrap().output.remove(0)
}

#[test]
fn crit_cancel_keeps_no_cut_zone() {
    let items = [
        outline(95.0, 90.0, 140.0, 120.0),
        zone(1, "GND", 100.0, 100.0, 130.0, 110.0, 0.2, 0),
        pad(1, (103.0, 105.0), "GND"),
        pad(2, (127.0, 105.0), "GND"),
        pad(3, (110.0, 98.0), "CUT"),
        pad(4, (110.0, 112.0), "CUT"),
        pad(5, (116.0, 92.0), "S"),
        pad(6, (122.0, 103.0), "S"),
    ]
    .concat();
    let mut kept_cut = 0;
    for round in 0..5 {
        let (mut engine, path) = on_disk(&format!("cancel-{round}"), &items, "", "{}");
        engine.apply_batch(&[call("zone.fill", json!({}))]).unwrap();
        let before = filled_unconnected(&mut engine, &path);
        let output = cancel_after(&mut engine, json!({ "nets": ["CUT", "S"], "vias": false }), 2);
        let after = filled_unconnected(&mut engine, &path);
        println!("round {round}: unconnected {before} -> {after}; routed {} cancelled {}; failed {}", output["routed"], output["cancelled"], output["failed"]);
        if after + output["routed"].as_u64().unwrap() as usize > before {
            kept_cut += 1;
        }
    }
    assert_eq!(kept_cut, 0, "a cancelled run kept a cut zone");
}

fn copper(engine: &Engine) -> Vec<String> {
    let pcb = engine.design().pcb();
    let mut lines: Vec<String> = pcb
        .tracks
        .iter()
        .map(|track| match track {
            BoardTrack::Track(t) => {
                let (a, b) = ((t.start.x, t.start.y), (t.end.x, t.end.y));
                format!("T {} {} {} {:?}-{:?} {:?}", t.net, t.layer.0, t.width, a.min(b), a.max(b), t.mid)
            }
            BoardTrack::Via(v) => format!("V {} {:?}", v.net, (v.pos.x, v.pos.y)),
        })
        .collect();
    lines.sort();
    lines
}

fn by_hand(engine: &mut Engine, from: [i64; 2], to: [i64; 2], net: &str) -> bool {
    let a = engine.route_step("route.start", &json!({ "at": from, "net": net })).is_ok();
    let b = engine.route_step("route.move", &json!({ "at": to })).is_ok();
    let c = engine.route_step("route.fix", &json!({ "at": to })).is_ok();
    let _ = engine.route_step("route.cancel", &json!({}));
    a && b && c
}

#[test]
fn crit_rules_set_after_the_world_was_built_reach_the_next_route() {
    let items = [pad(1, (10.0, 10.0), "A"), pad(2, (30.0, 10.0), "A"), pad(3, (10.0, 12.0), "B"), pad(4, (30.0, 12.0), "B")].concat();
    let rules = "(version 1)\n(rule \"far\" (constraint clearance (min 3mm)))\n";
    let mm = |x: i64, y: i64| [x * 1_000_000, y * 1_000_000];
    let outcome = |name: &str, retire: bool, rules: &str| {
        let (mut engine, path) = on_disk(name, &items, "", "{}");
        by_hand(&mut engine, mm(10, 10), mm(30, 10), "A");
        if !rules.is_empty() {
            engine.apply_batch(&[call("drc_rules.set", json!({ "text": rules }))]).unwrap();
        }
        if retire {
            engine.retire_route_tool();
        }
        by_hand(&mut engine, mm(10, 12), mm(30, 12), "B");
        engine.save().unwrap();
        (copper(&engine), drc(&path).get("Clearance").copied().unwrap_or(0))
    };
    let kept = outcome("late-rules-kept", false, rules);
    let fresh = outcome("late-rules-fresh", true, rules);
    assert_ne!(fresh.0, outcome("late-rules-none", true, "").0, "the rules changed nothing, so the comparison proves nothing");
    assert_eq!(kept, fresh);
}

#[test]
fn crit_default_run_with_locked_arcs_stubs_and_teardrop_free_items() {
    let ends = [pad(1, (10.0, 10.0), "A"), pad(2, (30.0, 10.0), "A")].concat();
    let arc = format!("(arc (start 10 10) (mid 12 9) (end 14 10) (width 0.2) (layer \"F.Cu\") (net \"A\") (uuid \"{}\")) ", uid(6, 1));
    let via = |x: f64, y: f64, extra: &str| format!("(via (at {x} {y}) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") {extra} (net \"A\") (uuid \"{}\")) ", uid(7, 1));
    let group = |ids: &str| format!("(group \"keep\" (uuid \"{}\") (members {ids}))", uid(8, 1));
    let cases = [
        ("arc", arc.clone()),
        ("arc-group", format!("{arc}{}", group(&format!("\"{}\"", uid(6, 1))))),
        ("locked", seg(1, (10.0, 10.0), (15.0, 10.0), "A", "(locked yes)")),
        ("via-in-pad", format!("{}{}", via(10.0, 10.0, ""), seg(1, (10.0, 10.0), (10.3, 10.0), "A", ""))),
        ("t-target", [pad(3, (20.0, 5.0), "A"), seg(1, (20.0, 5.0), (20.0, 15.0), "A", "")].concat()),
        ("mask", seg(1, (10.0, 10.0), (15.0, 10.0), "A", "(solder_mask_margin 0.1)")),
        ("overlap", [seg(1, (10.0, 10.0), (20.0, 10.0), "A", ""), seg(2, (15.0, 10.0), (18.0, 10.0), "A", "")].concat()),
    ];
    let mut broken = Vec::new();
    for (name, extra) in cases {
        let mut engine = board(&format!("critic2-keep-{name}"), &format!("{ends}{extra}"));
        let before = engine.design().pcb().clone();
        let open_before = open_edges(&engine);
        let output = run(&mut engine, json!({}));
        let after = engine.design().pcb();
        let gone = before.tracks.iter().filter(|t| !after.tracks.iter().any(|o| o == *t)).count();
        let open_after = open_edges(&engine);
        println!("{name}: routed {} of {}, open {open_before}->{open_after}, old gone {gone}, groups same {}, failed {}", output["routed"], output["connections"], before.groups == after.groups, output["failed"]);
        if gone > 0 || before.groups != after.groups || open_after + output["routed"].as_u64().unwrap() as usize > open_before {
            broken.push(name);
        }
    }
    assert!(broken.is_empty(), "{broken:?}");
}

#[test]
fn crit_kept_world_nonet_cases() {
    let cases: [(&str, fn()); 2] = [("crit_a_route_without_a_net_is_the_same_in_a_kept_world", || {
                let bare = |index: u32, at: (f64, f64)| smd(index, at, "A", "F.Cu", 1.0).replace("(net \"A\") ", "");
                let items = [bare(1, (10.0, 10.0)), bare(2, (30.0, 10.0)), bare(3, (30.0, 20.0)), pad(4, (10.0, 30.0), "Z")].concat();
                let mm = |x: i64, y: i64| [x * 1_000_000, y * 1_000_000];
                let outcome = |name: &str, retire: bool| {
                    let (mut engine, _) = on_disk(name, &items, "", "{}");
                    let first = by_hand(&mut engine, mm(10, 10), mm(30, 10), "");
                    let _ = engine.route_step("route.finish", &json!({}));
                    let committed = copper(&engine);
                    if retire {
                        engine.retire_route_tool();
                    }
                    let digests = engine.route_world_digests().map(|(own, fresh)| own == fresh);
                    let a = engine.route_step("route.start", &json!({ "at": mm(20, 10) }));
                    let b = engine.route_step("route.move", &json!({ "at": mm(30, 20) }));
                    let c = engine.route_step("route.fix", &json!({ "at": mm(30, 20) }));
                    let said = format!("{} {} {}", a.is_ok(), b.is_ok(), c.map(|_| "ok".to_string()).unwrap_or_else(|e| e.to_string()));
                    println!("{name}: first {first} committed {committed:?}; world equal {digests:?}; second {said}; copper {:?}", copper(&engine));
                    copper(&engine)
                };
                assert_eq!(outcome("nonet-kept", false), outcome("nonet-fresh", true));
                        }),
        ("crit_a_track_started_in_empty_space_keeps_its_net_in_a_kept_world", || {
                let bare = |index: u32, at: (f64, f64)| smd(index, at, "A", "F.Cu", 1.0).replace("(net \"A\") ", "");
                let items = [bare(1, (30.0, 10.0)), pad(4, (10.0, 30.0), "GND"), pad(5, (30.0, 30.0), "GND")].concat();
                let mm = |x: i64, y: i64| [x * 1_000_000, y * 1_000_000];
                let outcome = |name: &str, retire: bool| {
                    let (mut engine, _) = on_disk(name, &items, "", "{}");
                    by_hand(&mut engine, mm(10, 10), mm(20, 10), "GND");
                    let committed = copper(&engine);
                    let equal = engine.route_world_digests().map(|(own, fresh)| own == fresh);
                    if retire {
                        engine.retire_route_tool();
                    }
                    let a = engine.route_step("route.start", &json!({ "at": mm(20, 10) }));
                    let b = engine.route_step("route.move", &json!({ "at": mm(30, 10) }));
                    let c = engine.route_step("route.fix", &json!({ "at": mm(30, 10) }));
                    let said = format!("{} {} {}", a.is_ok(), b.is_ok(), c.map(|_| "ok".to_string()).unwrap_or_else(|e| e.to_string()));
                    let _ = engine.route_step("route.cancel", &json!({}));
                    println!("{name}: committed {committed:?}; world equal before {equal:?}; second {said}; copper {:?}", copper(&engine));
                    copper(&engine)
                };
                assert_eq!(outcome("empty-kept", false), outcome("empty-fresh", true));
                        }),
    ];
    crate::test_ref::run_cases(&cases);
}

#[test]
fn a_stop_returns_the_last_verified_prefix_without_checking_again() {
    let items: String = (0..40).map(|i| {
        let y = 10.0 + f64::from(i) * 2.0;
        let net = format!("N{i}");
        pad(i * 2 + 1, (10.0, y), &net) + &pad(i * 2 + 2, (15.0, y), &net)
    }).collect();
    for (stop, checks) in [(1, 1), (32, 4)] {
        let (mut engine, _) = on_disk("checkpoint", &items, "", "{}");
        let mut job = Job::default();
        job.stop_at_checkpoint = Some(stop);
        let output = run_with(&mut engine, json!({"timing": true}), &job);
        assert_eq!(output["stopped"], "stopped", "{output}");
        assert_eq!(output["timing"]["verify"]["calls"], checks);
        assert_eq!(output["routed"], stop);
        assert_eq!(output["not_tried_count"], 40 - stop);
        assert_eq!(output["verified"]["checked_prefix"], true);
        let snapshot = job.latest().unwrap();
        assert_eq!((snapshot.clean_len, snapshot.routed, snapshot.length_nm), (stop, stop, stop as i64 * 5_000_000));
        let ids: Vec<_> = snapshot.changes.iter().filter_map(super::pcb_route_limits::written).map(|item| item.uuid()).collect();
        assert_eq!(ids.len(), stop);
        assert_eq!(ids, engine.design().pcb().tracks.iter().map(|item| item.uuid()).collect::<Vec<_>>());
    }
}

#[test]
fn a_prefix_that_passes_the_gate_still_passes_when_taken_alone() {
    let mut items = outline(5.0, 5.0, 40.0, 48.0);
    items += &zone(1, "GND", 8.0, 8.0, 35.0, 40.0, 0.2, 0);
    items += &pad(101, (9.0, 9.0), "GND");
    items += &pad(102, (34.0, 38.0), "GND");
    for i in 0..16 {
        let y = 10.0 + f64::from(i) * 1.8;
        let net = format!("N{i}");
        items += &pad(i * 2 + 1, (12.0, y), &net);
        items += &pad(i * 2 + 2, (20.0, y), &net);
    }
    let (mut engine, file) = on_disk("prefix-alone", &items, "", "{}");
    engine.apply_batch(&[call("zone.fill", json!({}))]).unwrap();
    let before = filled_unconnected(&mut engine, &file);
    let mut job = Job::default();
    job.stop_at_checkpoint = Some(8);
    let output = run_with(&mut engine, json!({"nets": (0..16).map(|i| format!("N{i}")).collect::<Vec<_>>()}), &job);
    assert_eq!(output["routed"], 8, "{output}");
    assert_eq!(filled_unconnected(&mut engine, &file) + 8, before);
    assert_eq!(drc(&file).get("Clearance").copied().unwrap_or(0), 0);
}

#[test]
fn confirmed_mains_needs_clearance_that_survives_the_project_refill() {
    let pour = |left: f64, right: f64| [
        outline(99., 99., 141., 121.),
        zone(1, "GND", left, 100., right, 120., 0.2, 0),
        pad(1, (110., 110.), "HV_BUS"),
        pad(2, (130., 110.), "HV_BUS"),
        pad(3, (116., 104.), "GND"),
        pad(4, (124., 104.), "GND"),
    ].concat();
    let items = pour(100., 140.);
    let args = json!({"nets":["HV_BUS"], "confirm_hv":["HV_BUS"]});
    let across = pour(114., 126.);
    for (name, board) in [("mains-native-gap", &items), ("mains-crossing", &across)] {
        let (mut engine, file) = on_disk(name, board, "", &project(&[]));
        let before = crate::pcb::write_board(engine.design().pcb());
        let Err(error) = engine.apply_batch(&[call("board.autoroute", args.clone())]) else {
            panic!("{name} bypassed the project refill");
        };
        assert!(error.to_string().contains("HV_BUS after project refill"), "{error}");
        assert_eq!(before, crate::pcb::write_board(engine.design().pcb()));
        assert!(!file.with_extension("kicad_dru").exists());
    }
    let rule = r#"(version 1)
(rule "mains" (condition "A.NetName == 'HV_BUS' || B.NetName == 'HV_BUS'") (constraint clearance (min 2.5mm)))
"#;
    let (mut safe, path) = on_disk("mains-native-rule", &items, rule, &project(&[]));
    let report = run(&mut safe, args);
    assert_eq!(report["routed"], 1, "{report}");
    safe.save().unwrap();
    let issues = drc(&path);
    assert_eq!(issues.get("Clearance"), None, "{issues:?}");
    assert_eq!(issues.get("UnconnectedItems"), None, "{issues:?}");
    assert_eq!(std::fs::read_to_string(path.with_extension("kicad_dru")).unwrap(), rule);
}

#[test]
fn crit_the_work_count_clock_does_not_outlive_an_autoroute() {
    use crate::router::time_limit::TimeLimit;
    let mut engine = board("critic2-clock", &[pad(1, (10.0, 10.0), "A"), pad(2, (30.0, 10.0), "A")].concat());
    for shove in [false, true] {
        run(&mut engine, json!({ "shove": shove }));
        let limit = TimeLimit::new(1);
        std::thread::sleep(std::time::Duration::from_millis(5));
        assert!(limit.expired(), "the wall clock is back after board.autoroute, shove {shove}");
        engine.undo().unwrap();
    }
}
