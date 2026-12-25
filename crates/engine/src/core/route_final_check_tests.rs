use std::path::Path;

use serde_json::{Value, json};

use super::Engine;
use super::pcb_route_check::Joins;
use super::pcb_tests::call;
use super::route_critic_tests::{checked, on_disk};
use crate::pcb::drc::code::DrcCode;

fn id(group: u32, index: u32) -> String {
    format!("dddddddd-{group:04}-4000-8000-{index:012}")
}

fn outline(x: f64, y: f64) -> String {
    format!("(gr_rect (start 96 96) (end {x} {y}) (stroke (width 0.05) (type default)) (fill no) (layer \"Edge.Cuts\") (uuid \"{}\")) ", id(3, 1))
}

fn pad(index: u32, at: (f64, f64), shape: &str, size: f64, net: &str, more: &str) -> String {
    format!(
        "(footprint \"P\" (layer \"F.Cu\") (uuid \"{}\") (at {} {}) (pad \"1\" smd {shape} (at 0 0) (size {size} {size}) (layers \"F.Cu\") (net \"{net}\") {more} (uuid \"{}\"))) ",
        id(1, index), at.0, at.1, id(2, index)
    )
}

fn track(index: u32, a: (f64, f64), b: (f64, f64), net: &str) -> String {
    format!("(segment (start {} {}) (end {} {}) (width 0.2) (layer \"F.Cu\") (net \"{net}\") (uuid \"{}\")) ", a.0, a.1, b.0, b.1, id(6, index))
}

fn project(exclusions: &[String]) -> String {
    let exclusions: Vec<Value> = exclusions.iter().map(|key| json!([key, ""])).collect();
    json!({
        "meta": { "filename": "b.kicad_pro", "version": 3 },
        "board": { "design_settings": { "drc_exclusions": exclusions, "rules": { "min_track_width": 0.1 } } },
        "net_settings": { "classes": [{ "name": "Default", "clearance": 0.15, "track_width": 0.2, "via_diameter": 0.6, "via_drill": 0.3, "diff_pair_width": 0.2, "diff_pair_gap": 0.3, "priority": 2147483647 }], "meta": { "version": 4 } },
    }).to_string()
}

fn run(engine: &mut Engine, command: &str, args: Value) -> Value {
    engine.apply_batch(&[call(command, args)]).unwrap().output.remove(0)
}

fn active(engine: &mut Engine, file: &Path, code: DrcCode) -> Vec<String> {
    engine.save().unwrap();
    checked(file, true).0.iter().filter(|violation| violation.code == code && !violation.excluded).map(|violation| violation.serialize()).collect()
}

#[test]
fn a_teardrop_that_apply_makes_never_cuts_a_pour_from_its_pads() {
    let teardrops = "(teardrops (best_length_ratio 1) (max_length 2) (best_width_ratio 1) (max_width 2) (curved_edges no) (filter_ratio 0.9) (enabled yes) (allow_two_segments no) (prefer_zone_connections no))";
    let neck = format!(
        "(zone (net \"GND\") (layer \"F.Cu\") (uuid \"{}\") (hatch edge 0.5) (connect_pads yes (clearance 0.2)) (min_thickness 0.1) (filled_areas_thickness no) (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3)) (polygon (pts (xy 111.3 110.4) (xy 115.3 110.4) (xy 115.3 113.5) (xy 115 113.5) (xy 115 110.56) (xy 111.6 110.56) (xy 111.6 113.5) (xy 111.3 113.5)))) ",
        id(4, 1)
    );
    let items = [outline(140.0, 124.0), neck, pad(1, (110.0, 110.0), "circle", 2.0, "SIG", teardrops), pad(2, (130.0, 110.0), "circle", 1.0, "SIG", ""), pad(3, (111.45, 113.0), "rect", 0.25, "GND", ""), pad(4, (115.15, 113.0), "rect", 0.25, "GND", "")].concat();
    let (mut engine, _) = on_disk("teardrop-neck", &items, "", &project(&[]));
    run(&mut engine, "zone.fill", json!({}));
    assert_eq!(Joins::new(engine.design().pcb()).unconnected_nets().count(), 1, "the pour joins the two GND pads");
    let output = run(&mut engine, "board.autoroute", json!({}));
    let board = engine.design().pcb();
    let open: Vec<&str> = Joins::new(board).unconnected_nets().map(|net| board.net_name(net)).collect();
    assert!(!open.contains(&"GND"), "{open:?} {output}");
}

#[test]
fn an_old_gap_error_does_not_pay_for_the_gaps_of_a_new_meander() {
    let ends = [(1, 106.0, "D+", 110.0), (2, 130.0, "D+", 110.0), (3, 106.0, "D-", 110.6), (4, 130.0, "D-", 110.6)].map(|(index, x, net, y)| pad(index, (x, y), "rect", 0.3, net, "")).concat();
    let items = [outline(140.0, 124.0), ends, track(1, (106.0, 110.0), (130.0, 110.0), "D+"), track(2, (106.0, 110.6), (130.0, 110.6), "D-")].concat();
    let (mut engine, file) = on_disk("matcher-gap", &items, "(version 1)\n(rule \"gap\" (condition \"A.inDiffPair('*')\") (constraint diff_pair_gap (max 0.3mm)))", &project(&[]));
    let before = active(&mut engine, &file, DrcCode::DiffPairGapOutOfRange).len();
    assert_eq!(before, 1, "the pair starts with one gap error");
    let output = run(&mut engine, "board.match_lengths", json!({ "nets": ["D+", "D-"], "target": 24_300_000, "within": 20_000, "preview": false }));
    let after = active(&mut engine, &file, DrcCode::DiffPairGapOutOfRange).len();
    assert!(after <= before, "{before} then {after}: {output}");
}

#[test]
fn an_old_bridge_of_a_mask_opening_does_not_pay_for_tracks_that_run_on_through_it() {
    let opening = format!("(gr_rect (start 110 110) (end 120 120) (stroke (width 0) (type default)) (fill yes) (layer \"F.Mask\") (uuid \"{}\")) ", id(3, 2));
    let ends = [(1, 112.0, "D+", 112.0), (2, 130.0, "D+", 112.0), (3, 112.0, "D-", 112.5), (4, 130.0, "D-", 112.5)].map(|(index, x, net, y)| pad(index, (x, y), "rect", 0.3, net, "")).concat();
    let items = [outline(140.0, 124.0), opening, ends].concat();
    for excluded in [false, true] {
        for command in ["board.route_pairs", "board.autoroute"] {
            let (mut plain, file) = on_disk("mask-run", &items, "", &project(&[]));
            let mut keys = active(&mut plain, &file, DrcCode::SoldermaskBridge);
            assert_eq!(keys.len(), 1, "the two pads share the opening");
            keys.truncate(usize::from(excluded));
            drop(plain);
            let (mut engine, file) = on_disk("mask-run", &items, "", &project(&keys));
            let before = active(&mut engine, &file, DrcCode::SoldermaskBridge).len();
            assert_eq!(before, usize::from(!excluded));
            let args = if command == "board.route_pairs" { json!({ "preview": false }) } else { json!({}) };
            let output = run(&mut engine, command, args);
            engine.save().unwrap();
            let exposed: f64 = engine.design().pcb().tracks.iter().filter_map(|item| match item {
                crate::pcb::track::BoardTrack::Track(track) => Some(track),
                _ => None,
            }).map(|track| {
                let inside = |x: i32| f64::from(x.clamp(112_150_000, 120_000_000));
                let deep = track.start.y > 110_000_000 && track.end.y > 110_000_000 && track.layer == crate::pcb::layer::F_CU;
                if deep { (inside(track.start.x) - inside(track.end.x)).abs() / 1e6 } else { 0.0 }
            }).sum();
            assert!(exposed < 8.0, "{command} excluded {excluded}: {exposed:.2} mm of new copper lies bare: {output}");
        }
    }
}

#[test]
fn the_full_report_shows_a_length_warning() {
    let area = format!(
        "(zone (net 0) (net_name \"\") (layers \"F.Cu\") (uuid \"{}\") (name \"Bay\") (hatch edge 0.5) (connect_pads (clearance 0)) (min_thickness 0.25) (keepout (tracks allowed) (vias allowed) (pads allowed) (copperpour allowed) (footprints allowed)) (fill (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon (pts (xy 112 108) (xy 128 108) (xy 128 112) (xy 112 112)))) ",
        id(5, 1)
    );
    let items = [outline(140.0, 124.0), area, pad(1, (110.0, 110.0), "rect", 1.0, "SIG", ""), pad(2, (130.0, 110.0), "rect", 1.0, "SIG", "")].concat();
    let (mut engine, file) = on_disk("length-warning", &items, "(version 1)\n(rule \"short\" (severity warning) (condition \"A.intersectsArea('Bay')\") (constraint length (max 10mm)))", &project(&[]));
    let output = run(&mut engine, "board.autoroute", json!({ "check": "full" }));
    assert_eq!(active(&mut engine, &file, DrcCode::LengthOutOfRange).len(), 1, "{output}");
    let rows = output["warnings"].as_array().cloned().unwrap_or_default();
    assert!(rows.iter().any(|row| row["code"] == "length_out_of_range"), "{output}");
}

#[test]
fn a_skew_rule_is_matched_against_its_longest_signal_whether_asked_for_or_not() {
    let signal = |index: u32, net: &str, y: f64, long: f64| [pad(index * 2, (110.0, y), "rect", 0.3, net, ""), pad(index * 2 + 1, (110.0 + long, y), "rect", 0.3, net, ""), track(index, (110.0, y), (110.0 + long, y), net)].concat();
    let items = [outline(140.0, 124.0), signal(1, "D0", 104.0, 10.0), signal(2, "D1", 110.0, 10.0), signal(3, "D2", 116.0, 15.0)].concat();
    let (mut engine, file) = on_disk("matcher-reference", &items, "(version 1)\n(rule \"BUS\" (condition \"A.NetName == 'D*'\") (constraint skew (max 0.2mm)))", &project(&[]));
    let before = active(&mut engine, &file, DrcCode::SkewOutOfRange).len();
    let output = run(&mut engine, "board.match_lengths", json!({ "nets": ["D0", "D1"], "preview": false }));
    let after = active(&mut engine, &file, DrcCode::SkewOutOfRange).len();
    let claimed = output["signals"].as_array().unwrap().iter().filter(|row| row["rule"] == "BUS" && row["state"] == "matched").count();
    assert!(claimed == 0 || after == 0, "{before} then {after}: {output}");
}

#[test]
fn an_old_length_error_does_not_skip_the_check_with_new_teardrops() {
    let teardrops = "(teardrops (best_length_ratio 1) (max_length 2) (best_width_ratio 1) (max_width 2) (curved_edges no) (filter_ratio 0.9) (enabled yes) (allow_two_segments no) (prefer_zone_connections no))";
    let ring = format!(
        "(zone (net \"GND\") (layer \"F.Cu\") (uuid \"{}\") (hatch edge 0.5) (connect_pads yes (clearance 0.2)) (min_thickness 0.1) (filled_areas_thickness no) (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3)) (polygon (pts (xy 111.3 110.4) (xy 115.3 110.4) (xy 115.3 113.5) (xy 115 113.5) (xy 115 110.56) (xy 111.6 110.56) (xy 111.6 113.5) (xy 111.3 113.5)))) ",
        id(4, 1)
    );
    let items = [
        outline(140.0, 124.0), ring, pad(1, (110.0, 110.0), "circle", 2.0, "SIG", teardrops), pad(2, (130.0, 110.0), "circle", 1.0, "SIG", ""),
        pad(3, (111.45, 113.0), "rect", 0.25, "GND", ""), pad(4, (115.15, 113.0), "rect", 0.25, "GND", ""),
        track(1, (110.0, 110.0), (110.0, 106.0), "SIG"), track(2, (110.0, 106.0), (130.0, 106.0), "SIG"), track(3, (130.0, 106.0), (130.0, 110.0), "SIG"),
    ].concat();
    let (mut engine, _) = on_disk("teardrop-waived", &items, "(version 1)\n(rule \"SHORT\" (condition \"A.NetName == 'SIG'\") (constraint length (max 19mm)))", &project(&[]));
    run(&mut engine, "zone.fill", json!({}));
    let output = run(&mut engine, "board.match_lengths", json!({ "nets": ["SIG"], "preview": false }));
    run(&mut engine, "zone.fill", json!({}));
    let board = engine.design().pcb();
    let open: Vec<&str> = Joins::new(board).unconnected_nets().map(|net| board.net_name(net)).collect();
    assert!(!open.contains(&"GND"), "{open:?} {output}");
}
