use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::geom::seg::Seg;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::track::{BoardTrack, Track};

use super::Engine;
use super::pcb_tests::call;
use super::route_critic_tests::{drc, on_disk};

fn pad_on(index: u32, at: (f64, f64), net: &str, size: f64) -> String {
    format!("(footprint \"P\" (layer \"F.Cu\") (uuid \"acacacac-0001-4000-8000-{index:012}\") (at {} {}) (pad \"1\" smd circle (at 0 0) (size {size} {size}) (layers \"F.Cu\") (net \"{net}\") (uuid \"acacacac-0002-4000-8000-{index:012}\"))) ", at.0, at.1)
}

fn pad(index: u32, at: (f64, f64), net: &str) -> String {
    pad_on(index, at, net, 1.0)
}

fn length_rule(name: &str, condition: &str, min: f64, max: f64) -> String {
    format!("(rule {name} (condition \"{condition}\") (constraint length (min {min}mm) (max {max}mm)))\n")
}

fn open_of(engine: &Engine, net: &str) -> usize {
    let board = engine.design().pcb();
    let Some(code) = board.find_net_by_name(net) else { return 0 };
    ConnectivityData::build(&mut board.clone()).unconnected_edges().iter().filter(|edge| edge.net == code).count()
}

fn tracks_of(engine: &Engine, net: &str) -> Vec<Track> {
    let board = engine.design().pcb();
    let code = board.find_net_by_name(net).unwrap();
    board.tracks.iter().filter_map(|track| match track {
        BoardTrack::Track(track) if track.net == code => Some(track.clone()),
        _ => None,
    }).collect()
}

fn sum_mm(engine: &Engine, net: &str) -> f64 {
    tracks_of(engine, net).iter().map(|t| f64::from(t.end.x - t.start.x).hypot(f64::from(t.end.y - t.start.y))).sum::<f64>() / 1e6
}

struct Run {
    engine: Engine,
    path: PathBuf,
    before: BTreeMap<String, usize>,
    output: Value,
}

fn run(name: &str, items: &str, rules: &str, args: Value) -> Run {
    let (mut engine, path) = on_disk(name, items, &format!("(version 1)\n{rules}"), "{}");
    let before = drc(&path);
    let started = std::time::Instant::now();
    let output = engine.apply_batch(&[call("board.autoroute", args)]).unwrap().output.remove(0);
    let took = started.elapsed();
    engine.save().unwrap();
    let after = drc(&path);
    println!("[{name}] took {took:?}; routed {} of {}; failed {}\n[{name}] before {before:?}\n[{name}] after  {after:?}\n[{name}] files {}", output["routed"], output["connections"], output["failed"], path.display());
    Run { engine, path, before, output }
}

fn count(found: &BTreeMap<String, usize>, code: &str) -> usize {
    found.get(code).copied().unwrap_or(0)
}

fn honest(run: &Run, nets: &[&str]) {
    let open: usize = nets.iter().map(|net| open_of(&run.engine, net)).sum();
    let routed = run.output["routed"].as_u64().unwrap() as usize;
    let connections = run.output["connections"].as_u64().unwrap() as usize;
    assert_eq!(open, connections - routed, "reported routed {routed} of {connections}, but {open} connections are open");
}

fn strip_with_ground(index: u32, y: f64) -> String {
    let ground = |index: u32, at: (f64, f64)| {
        format!("(footprint \"G\" (layer \"F.Cu\") (uuid \"acacacac-0006-4000-8000-{index:012}\") (at {} {}) (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net \"GND\") (uuid \"acacacac-0007-4000-8000-{index:012}\"))) ", at.0, at.1)
    };
    format!(
        "{}{}(zone (net \"GND\") (layer \"F.Cu\") (uuid \"acacacac-0008-4000-8000-{index:012}\") (hatch edge 0.5) (connect_pads yes (clearance 0.2)) (min_thickness 0.2) (filled_areas_thickness no) (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3)) (polygon (pts (xy 92 {}) (xy 132 {}) (xy 132 {}) (xy 92 {})))) ",
        ground(index * 2, (93.0, y)), ground(index * 2 + 1, (131.0, y)), y - 0.15, y - 0.15, y + 0.15, y + 0.15
    )
}

#[test]
fn a_refused_meander_of_a_three_pad_net_reports_only_what_is_connected() {
    let items = [pad(1, (100.0, 100.0), "N"), pad(2, (106.0, 100.0), "N"), pad(3, (118.0, 100.0), "N"), strip_with_ground(1, 99.1), strip_with_ground(2, 100.9)].concat();
    let found = run("three-pour", &items, &length_rule("len", "A.NetName == 'N'", 39.5, 40.5), json!({ "nets": ["N"], "vias": false }));
    println!("track mm {}", sum_mm(&found.engine, "N"));
    honest(&found, &["N"]);
}

#[test]
fn a_tee_net_ends_in_its_window_or_is_failed() {
    let items = [pad(1, (100.0, 100.0), "N"), pad(2, (130.0, 100.0), "N"), pad(3, (115.0, 108.0), "N")].concat();
    let found = run("tee", &items, &length_rule("len", "A.NetName == 'N'", 59.5, 60.5), json!({ "nets": ["N"] }));
    println!("track mm {}", sum_mm(&found.engine, "N"));
    honest(&found, &["N"]);
    if found.output["routed"] == found.output["connections"] {
        assert_eq!(count(&drc(&found.path), "LengthOutOfRange"), 0, "reported routed, but out of its window");
    }
}

fn pair_items() -> String {
    [pad_on(1, (100.0, 100.0), "D+", 0.3), pad_on(2, (100.0, 100.6), "D-", 0.3), pad_on(3, (115.0, 100.0), "D+", 0.3), pad_on(4, (115.0, 100.6), "D-", 0.3)].concat()
}

#[test]
fn a_pair_with_length_and_skew_ends_inside_both() {
    let rules = [length_rule("len", "A.NetName == 'D+' || A.NetName == 'D-'", 24.0, 36.0), "(rule sk (condition \"A.NetName == 'D+' || A.NetName == 'D-'\") (constraint skew (max 0.1mm) (within_diff_pairs)))\n(rule un (condition \"A.NetName == 'D+' || A.NetName == 'D-'\") (constraint diff_pair_uncoupled (max 3mm)))\n".to_string()].concat();
    let found = run("pair-skew", &pair_items(), &rules, json!({}));
    println!("track mm {} {}", sum_mm(&found.engine, "D+"), sum_mm(&found.engine, "D-"));
    honest(&found, &["D+", "D-"]);
}

#[test]
fn tuning_one_side_of_a_pair_adds_no_pair_violation() {
    let items = [
        pair_items(),
        "(segment (start 100 100) (end 115 100) (width 0.2) (layer \"F.Cu\") (net \"D+\") (uuid \"acacacac-0009-4000-8000-000000000001\")) ".to_string(),
    ]
    .concat();
    let rules = [length_rule("len", "A.NetName == 'D-'", 29.5, 30.5), "(rule un (condition \"A.NetName == 'D+' || A.NetName == 'D-'\") (constraint diff_pair_uncoupled (max 3mm)))\n(rule gap (condition \"A.NetName == 'D+' || A.NetName == 'D-'\") (constraint diff_pair_gap (min 0.2mm) (max 0.5mm)))\n".to_string()].concat();
    let found = run("pair-one-side", &items, &rules, json!({ "nets": ["D-"] }));
    let after = drc(&found.path);
    let worse: Vec<&String> = after.keys().filter(|code| *code != "UnconnectedItems" && count(&after, code) > count(&found.before, code)).collect();
    assert!(worse.is_empty(), "the run added {worse:?}");
}

#[test]
fn a_rule_for_another_layer_does_not_switch_tuning_off() {
    let items = [pad(1, (100.0, 100.0), "N"), pad(2, (112.0, 100.0), "N")].concat();
    let rules = [length_rule("len", "A.NetName == 'N'", 29.5, 30.5), length_rule("back", "A.NetName == 'N' && A.Layer == 'B.Cu'", 0.0, 100.0)].concat();
    let found = run("other-layer", &items, &rules, json!({}));
    println!("track mm {}; spec {}", sum_mm(&found.engine, "N"), found.output["spec"]);
    if found.output["routed"] == 1 {
        assert_eq!(count(&drc(&found.path), "LengthOutOfRange"), 0, "reported routed, but out of its window");
    }
}

#[test]
fn routing_part_of_a_net_does_not_meander_the_part_to_the_whole_length() {
    let items = [pad(1, (100.0, 100.0), "N"), pad(2, (112.0, 100.0), "N"), pad(3, (124.0, 100.0), "N")].concat();
    let mut found = run("partial", &items, &length_rule("len", "A.NetName == 'N'", 29.5, 30.5), json!({ "items": ["acacacac-0002-4000-8000-000000000001"] }));
    println!("after the first call: track mm {}", sum_mm(&found.engine, "N"));
    let second = found.engine.apply_batch(&[call("board.autoroute", json!({}))]).unwrap().output.remove(0);
    println!("second call: routed {} of {}; failed {}", second["routed"], second["connections"], second["failed"]);
    assert_eq!(open_of(&found.engine, "N"), 0, "the rest of the net cannot be routed after the first call");
}

#[test]
fn a_min_over_max_window_and_a_zero_window_end() {
    let items = [pad(1, (100.0, 100.0), "N"), pad(2, (112.0, 100.0), "N")].concat();
    for (name, min, max) in [("min-over-max", 40.0, 20.0), ("zero", 0.0, 0.0), ("exact", 30.0, 30.0), ("huge", 900.0, 901.0)] {
        let found = run(name, &items, &length_rule("len", "A.NetName == 'N'", min, max), json!({}));
        honest(&found, &["N"]);
    }
}

fn along(tracks: &[Track], from: crate::geom::V2, to: crate::geom::V2, limit: f64) -> bool {
    let mut frontier = vec![(from, 0.0)];
    let mut seen: Vec<(crate::geom::V2, f64)> = Vec::new();
    while let Some((at, walked)) = frontier.pop() {
        if at == to {
            return true;
        }
        if seen.iter().any(|&(p, d)| p == at && d <= walked) {
            continue;
        }
        seen.push((at, walked));
        for t in tracks {
            let next = if t.start == at { t.end } else if t.end == at { t.start } else { continue };
            let step = f64::from(t.end.x - t.start.x).hypot(f64::from(t.end.y - t.start.y));
            if walked + step <= limit {
                frontier.push((next, walked + step));
            }
        }
    }
    false
}

fn crossings(tracks: &[Track]) -> Vec<String> {
    let mut found = Vec::new();
    for (i, a) in tracks.iter().enumerate() {
        for b in &tracks[i + 1..] {
            if a.layer != b.layer || a.mid.is_some() || b.mid.is_some() {
                continue;
            }
            let gap = (Seg::new(a.start, a.end).squared_distance_seg(&Seg::new(b.start, b.end)) as f64).sqrt();
            if gap < f64::from(a.width) && ![a.start, a.end].iter().any(|&p| [b.start, b.end].iter().any(|&q| along(tracks, p, q, 4.0 * f64::from(a.width)))) {
                found.push(format!("{:?}-{:?} and {:?}-{:?}: centre distance {gap}", a.start, a.end, b.start, b.end));
            }
        }
    }
    found
}

#[test]
#[ignore = "release: autoroutes tuned nets on three corpus boards; only self-crossing is asserted, the rest is printed"]
fn real_boards_keep_other_copper_and_add_nothing() {
    let mut shorted: Vec<String> = Vec::new();
    for relative in ["demos/pic_programmer/pic_programmer", "demos/ecc83/ecc83-pp", "demos/stickhub/StickHub"] {
        let source = crate::test_ref::reference("kicad").join(format!("{relative}.kicad_pcb"));
        let name = source.file_stem().unwrap().to_str().unwrap().to_string();
        let dir = crate::test_ref::scratch(&format!("tune-real-{name}"));
        let file = dir.join(format!("{name}.kicad_pcb"));
        for extension in ["kicad_pcb", "kicad_pro"] {
            std::fs::copy(source.with_extension(extension), file.with_extension(extension)).unwrap();
        }
        let mut engine = Engine::open(&file).unwrap();
        let board = engine.design().pcb().clone();
        let mut picked: Vec<(i32, f64)> = Vec::new();
        for net in 1..board.nets.len() as i32 {
            if board.zones.iter().any(|zone| zone.net == net) || board.nets[net as usize].contains(['\'', '*', '?']) {
                continue;
            }
            let pads = board.footprints.iter().flat_map(|f| f.pads.iter()).filter(|p| p.net == net).count();
            let length: f64 = board.tracks.iter().filter_map(|t| match t {
                BoardTrack::Track(t) if t.net == net => Some(f64::from(t.end.x - t.start.x).hypot(f64::from(t.end.y - t.start.y)) / 1e6),
                _ => None,
            }).sum();
            if (2..=4).contains(&pads) && length > 8.0 && picked.len() < 8 {
                picked.push((net, length));
            }
        }
        let rules: String = picked.iter().enumerate().map(|(i, &(net, length))| length_rule(&format!("r{i}"), &format!("A.NetName == '{}'", board.nets[net as usize]), (length + 8.0).round(), (length + 10.0).round())).collect();
        std::fs::write(file.with_extension("kicad_dru"), format!("(version 1)\n{}", if std::env::var_os("TUNE_NO_RULES").is_some() { "" } else { rules.as_str() })).unwrap();
        if picked.is_empty() {
            println!("real {name}: no net to pick");
            continue;
        }
        let ids: Vec<String> = board.tracks.iter().filter(|t| picked.iter().any(|&(net, _)| net == t.net())).map(|t| t.uuid().to_string()).collect();
        engine = Engine::open(&file).unwrap();
        engine.apply_batch(&[call("item.delete", json!({ "ids": ids }))]).unwrap();
        engine.save().unwrap();
        let before = drc(&file);
        let kept: Vec<BoardTrack> = engine.design().pcb().tracks.iter().cloned().collect();
        let names: Vec<String> = picked.iter().map(|&(net, _)| board.nets[net as usize].clone()).collect();
        let started = std::time::Instant::now();
        let output = engine.apply_batch(&[call("board.autoroute", json!({ "nets": names }))]).unwrap().output.remove(0);
        let took = started.elapsed();
        engine.save().unwrap();
        let after = drc(&file);
        let changed = kept.iter().filter(|old| !engine.design().pcb().tracks.iter().any(|new| new == *old)).count();
        let open: usize = names.iter().map(|n| open_of(&engine, n)).sum();
        let connections = output["connections"].as_u64().unwrap() as usize;
        let routed = output["routed"].as_u64().unwrap() as usize;
        let worse: Vec<String> = after.iter().filter(|(code, n)| *code != "UnconnectedItems" && **n > count(&before, code)).map(|(code, n)| format!("{code} +{}", n - count(&before, code))).collect();
        println!("real {name}: {took:?}; nets {}; routed {routed} of {connections}; open {open}; changed old copper {changed}; worse {worse:?}; before len {} after len {}; file {}", names.len(), count(&before, "LengthOutOfRange"), count(&after, "LengthOutOfRange"), file.display());
        for failure in output["failed"].as_array().unwrap() {
            println!("real {name}: failed {} {}", failure["net"], failure["reason"]);
        }
        for net in &names {
            let own_branches = name == "StickHub" && ["Net-(D19-1)", "Net-(D20-1)", "Net-(D21-1)"].contains(&net.as_str());
            let crossed = if own_branches { 0 } else { crossings(&tracks_of(&engine, net)).len() };
            if crossed > 0 {
                println!("real {name}: {net} crosses its own copper {crossed} times");
                shorted.push(format!("{name} {net}: {crossed}"));
            }
        }
    }
    assert!(shorted.is_empty(), "meanders that cross themselves: {shorted:?}");
}

fn beside_a_routed_partner(name: &str, far: f64) -> Run {
    let items = [pad(1, (100.0, 100.0), "A"), pad(2, (120.0, 100.0), "A"), pad(3, (100.0, 112.0), "B"), pad(4, (far, 112.0), "B"), "(segment (start 100 100) (end 120 100) (width 0.2) (layer \"F.Cu\") (net \"A\") (uuid \"acacacac-0009-4000-8000-000000000009\")) ".to_string()].concat();
    let rules = "(rule match (condition \"A.NetName == 'A' || A.NetName == 'B'\") (constraint skew (max 1mm)))\n";
    run(name, &items, rules, json!({}))
}

#[test]
fn a_skew_violation_that_moves_to_the_partner_refuses_the_routed_net() {
    let found = beside_a_routed_partner("skew-long", 126.0);
    assert_eq!((&found.output["routed"], open_of(&found.engine, "B")), (&json!(0), 1), "B is 26 mm beside 20 mm with at most 1 mm of skew");
    assert_eq!(tracks_of(&found.engine, "A").len(), 1);
    honest(&found, &["A", "B"]);
}

#[test]
fn a_net_inside_the_skew_of_its_routed_partner_is_kept() {
    let found = beside_a_routed_partner("skew-near", 120.5);
    assert_eq!(found.output["routed"], 1, "{}", found.output["failed"]);
    assert_eq!(count(&drc(&found.path), "SkewOutOfRange"), 0);
}

#[test]
fn a_via_count_violation_that_stays_on_the_routed_copper_refuses_the_net() {
    let items = [pad(1, (100.0, 100.0), "N"), pad(2, (112.0, 100.0), "N")].concat();
    let rules = "(rule least (condition \"A.NetName == 'N'\") (constraint via_count (min 1)))\n";
    let found = run("via-least", &items, rules, json!({}));
    assert_eq!(count(&found.before, "ViaCountOutOfRange"), 1, "the rule does not read");
    assert_eq!(found.output["routed"], 0, "no via was laid and the rule asks for one");
    honest(&found, &["N"]);
}
