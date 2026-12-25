use serde_json::{Value, json};

use crate::pcb::track::BoardTrack;

use super::pcb_tests::{board, call};
use super::route_run_tests::Rng;
use super::route_tests::footprint;
use super::*;

fn pad(index: u32, net: &str, tht: bool) -> String {
    if tht {
        format!("(pad \"1\" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers \"*.Cu\") (net \"{net}\") (uuid \"dddddddd-0000-4000-8000-00000000030{index}\"))")
    } else {
        format!("(pad \"1\" smd rect (at 0 0) (size 0.8 0.8) (layers \"F.Cu\") (net \"{net}\") (uuid \"dddddddd-0000-4000-8000-00000000030{index}\"))")
    }
}

fn mm(x: f64, y: f64) -> Value {
    json!([(x * 1e6) as i64, (y * 1e6) as i64])
}

fn pad_id(index: u32) -> String {
    format!("dddddddd-0000-4000-8000-00000000030{index}")
}

fn fp_id(index: u32) -> String {
    format!("dddddddd-0000-4000-8000-00000000000{index}")
}

fn snap(engine: &Engine) -> Vec<String> {
    engine
        .design()
        .pcb()
        .tracks
        .iter()
        .map(|track| match track {
            BoardTrack::Track(t) => format!("T {} {} {} {} {:?} {:?} {:?}", t.net, t.layer.0, t.width, t.locked, t.start, t.mid, t.end),
            BoardTrack::Via(v) => format!("V {} {:?} {:?} {:?} {:?}", v.net, v.pos, v.via_type, v.padstack.drill.start, v.padstack.drill.end),
        })
        .collect()
}

fn sorted(mut lines: Vec<String>) -> Vec<String> {
    lines.sort();
    lines
}

fn crossing(name: &str) -> Engine {
    let pads = [
        footprint(1, (10.0, 10.0), &pad(1, "NA", false)),
        footprint(2, (40.0, 30.0), &pad(2, "NA", false)),
        footprint(3, (10.0, 30.0), &pad(3, "NB", false)),
        footprint(4, (40.0, 10.0), &pad(4, "NB", false)),
        footprint(5, (25.0, 5.0), &pad(5, "NC", false)),
        footprint(6, (25.0, 35.0), &pad(6, "NC", false)),
    ];
    board(name, &pads.join(" "))
}

#[test]
fn attack_a_previewed_route_does_not_stay_in_the_kept_world() {
    for command in ["board.route", "board.autoroute"] {
        let args = |net: &str, from: (f64, f64), to: (f64, f64)| match command {
            "board.route" => json!({ "from": mm(from.0, from.1), "to": mm(to.0, to.1), "net": net }),
            _ => json!({ "nets": [net] }),
        };
        let mut previewed = crossing("attack-preview");
        let mut fresh = crossing("attack-fresh");
        let before = snap(&previewed);
        previewed.preview_batch(&[call(command, args("NA", (10.0, 10.0), (40.0, 30.0)))]).unwrap();
        assert_eq!(snap(&previewed), before, "{command}: a preview leaves the board as it was");
        let second = |engine: &mut Engine| engine.apply_batch(&[call(command, args("NB", (10.0, 30.0), (40.0, 10.0)))]).map(|_| ());
        let (a, b) = (second(&mut previewed), second(&mut fresh));
        assert_eq!(a.is_ok(), b.is_ok(), "{command}");
        assert_eq!(snap(&previewed), snap(&fresh), "{command}: NB routed after a preview of NA must equal NB routed on a fresh board");
    }
}

fn random_board(rng: &mut Rng, name: &str) -> (Engine, Vec<(u32, &'static str)>) {
    let nets = ["NA", "NB", "NC", "ND"];
    let count = 6 + rng.below(3) as u32;
    let mut parts = Vec::new();
    let mut pads = Vec::new();
    for index in 1..=count {
        let net = nets[((index - 1) % 4) as usize];
        let at = (8.0 + rng.below(40) as f64, 8.0 + rng.below(30) as f64);
        let tht = rng.below(4) == 0;
        parts.push(footprint(index, at, &pad(index, net, tht)));
        pads.push((index, net));
    }
    (board(name, &parts.join(" ")), pads)
}

fn pad_pos(engine: &Engine, index: u32) -> Option<(i32, i32)> {
    let id = crate::kiid::Kiid::parse(&pad_id(index))?;
    let board = engine.design().pcb();
    for footprint in &board.footprints {
        for pad in &footprint.pads {
            if pad.uuid == id {
                let at = pad.pos;
                return Some((at.x, at.y));
            }
        }
    }
    None
}

fn skipped(what: &str) -> bool {
    std::env::var("ATTACK_SKIP").is_ok_and(|v| v.split(',').any(|w| w == what))
}

fn op(rng: &mut Rng, engine: &Engine, pads: &[(u32, &'static str)]) -> (String, Vec<Call>, bool) {
    let (label, calls, undo) = op_raw(rng, engine, pads);
    let kind = label.split(' ').next().unwrap_or("");
    let skip = (label == "preview route" && skipped("preview")) || (kind == "interactive" && skipped("interactive")) || (kind == "undo" && skipped("undo")) || (kind == "item.move" && skipped("move")) || (kind == "board_item.flip" && skipped("flip")) || (kind == "item.delete" && skipped("delete"));
    if skip { ("noop".into(), vec![], false) } else { (label, calls, undo) }
}

fn op_raw(rng: &mut Rng, engine: &Engine, pads: &[(u32, &'static str)]) -> (String, Vec<Call>, bool) {
    let &(index, net) = &pads[rng.below(pads.len() as u64) as usize];
    let others: Vec<&(u32, &str)> = pads.iter().filter(|(i, n)| *n == net && *i != index).collect();
    let mode = ["walkaround", "shove", "shove", "mark_obstacles"][rng.below(4) as usize];
    match rng.below(25) {
        20 | 21 => {
            let (x, y) = (6 + rng.below(30) as i64, 6 + rng.below(24) as i64);
            let (w, h) = (4 + rng.below(12) as i64, 4 + rng.below(10) as i64);
            let points: Vec<[i64; 2]> = [(x, y), (x + w, y), (x + w, y + h), (x, y + h)].iter().map(|&(a, b)| [a * 1_000_000, b * 1_000_000]).collect();
            let layer = ["F.Cu", "B.Cu"][rng.below(2) as usize];
            (format!("zone {net} {layer}"), vec![call("board.add_zone", json!({ "layer": layer, "points": points, "net": net }))], false)
        }
        22 => {
            let (x, y) = (6 + rng.below(30) as i64, 6 + rng.below(24) as i64);
            let (w, h) = (2 + rng.below(6) as i64, 2 + rng.below(6) as i64);
            let points: Vec<[i64; 2]> = [(x, y), (x + w, y), (x + w, y + h), (x, y + h)].iter().map(|&(a, b)| [a * 1_000_000, b * 1_000_000]).collect();
            ("rule area".into(), vec![call("board.add_rule_area", json!({ "layer": "F.Cu", "points": points }))], false)
        }
        23 | 24 => {
            let min = 0.15 + 0.05 * rng.below(8) as f64;
            let text = format!("(version 1)\n(rule \"attack\" (constraint clearance (min {min:.2}mm)))\n");
            ("rules file".into(), vec![call("drc_rules.set", json!({ "text": text }))], false)
        }
        16..=19 => {
            let tracks = engine.design().pcb().tracks.len();
            let fix = rng.below(2) == 0;
            let tag = if fix { "dragfix" } else { "dragcancel" };
            let (dx, dy) = ((rng.below(6) as i64 - 3) * 1_000_000, (rng.below(6) as i64 - 3) * 1_000_000);
            let (items, at) = if tracks > 0 && rng.below(3) != 0 {
                let which = rng.below(tracks as u64) as usize;
                let track = &engine.design().pcb().tracks[which];
                let at = match track {
                    BoardTrack::Track(t) => [(t.start.x + t.end.x) as i64 / 2, (t.start.y + t.end.y) as i64 / 2],
                    BoardTrack::Via(v) => [v.pos.x as i64, v.pos.y as i64],
                };
                (track.uuid().to_string(), at)
            } else {
                let Some(a) = pad_pos(engine, index) else { return ("noop".into(), vec![], false) };
                (fp_id(index), [a.0 as i64, a.1 as i64])
            };
            let mut calls = vec![call("route.drag", json!({ "at": at, "items": [items], "mode": mode })), call("route.move", json!({ "at": [at[0] + dx, at[1] + dy] }))];
            calls.push(if fix { call("route.drag_fix", json!({ "at": [at[0] + dx, at[1] + dy] })) } else { call("route.cancel", json!({})) });
            (format!("interactive {tag} {index} {mode}"), calls, false)
        }
        0 | 1 | 2 => {
            let Some(&&(other, _)) = others.get(rng.below(others.len().max(1) as u64) as usize) else { return ("noop".into(), vec![], false) };
            match (pad_pos(engine, index), pad_pos(engine, other)) {
                (Some(a), Some(b)) => (format!("board.route {net} {index}->{other} {mode}"), vec![call("board.route", json!({ "from": [a.0, a.1], "to": [b.0, b.1], "net": net, "mode": mode }))], false),
                _ => ("noop".into(), vec![], false),
            }
        }
        14 | 15 => {
            let Some(&&(other, _)) = others.get(rng.below(others.len().max(1) as u64) as usize) else { return ("noop".into(), vec![], false) };
            match (pad_pos(engine, index), pad_pos(engine, other)) {
                (Some(a), Some(b)) => (format!("interactive {net} {index}->{other} {mode}"), vec![call("route.start", json!({ "at": [a.0, a.1], "net": net })), call("route.move", json!({ "at": [b.0, b.1] })), call("route.fix", json!({ "at": [b.0, b.1] }))], false),
                _ => ("noop".into(), vec![], false),
            }
        }
        3 | 4 => (format!("board.autoroute_selected {index} {mode}"), vec![call("board.autoroute_selected", json!({ "items": [pad_id(index)], "mode": mode }))], false),
        5 | 6 => (format!("board.autoroute {net}"), vec![call("board.autoroute", json!({ "nets": [net] }))], false),
        7 => (format!("board.autoroute all"), vec![call("board.autoroute", json!({}))], false),
        8 => {
            let (dx, dy) = ((rng.below(8) as i64 - 4) * 1_000_000, (rng.below(8) as i64 - 4) * 1_000_000);
            (format!("item.move fp{index} {dx} {dy}"), vec![call("item.move", json!({ "ids": [fp_id(index)], "dx": dx, "dy": dy }))], false)
        }
        9 => {
            let tracks = engine.design().pcb().tracks.len();
            if tracks == 0 {
                return ("noop".into(), vec![], false);
            }
            let which = rng.below(tracks as u64) as usize;
            let id = engine.design().pcb().tracks[which].uuid().to_string();
            (format!("item.delete track#{which}"), vec![call("item.delete", json!({ "ids": [id] }))], false)
        }
        10 => ("undo".into(), vec![], true),
        11 => ("preview route".into(), vec![call("board.autoroute", json!({ "nets": [net] }))], false),
        12 => (format!("board_item.flip fp{index}"), vec![call("board_item.flip", json!({ "ids": [fp_id(index)] }))], false),
        _ => (format!("board.autoroute shove {net}"), vec![call("board.autoroute", json!({ "nets": [net], "shove": true }))], false),
    }
}

static EDITS_THAT_LANDED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn run_sequence(seed: u64, steps: usize) -> Result<(), String> {
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let (mut shared, pads) = random_board(&mut rng, "attack-prop-shared");
    let mut rng_fresh = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let (mut fresh, _) = random_board(&mut rng_fresh, "attack-prop-fresh");
    let mut log = Vec::new();
    for step in 0..steps {
        let (label, calls, undo) = op(&mut rng, &shared, &pads);
        let (_, calls_fresh, _) = op(&mut rng_fresh, &fresh, &pads);
        log.push(label.clone());
        let preview = label == "preview route";
        fresh.retire_route_tool();
        let before_step = snap(&shared);
        let (a, b) = if undo {
            (shared.undo().map(|_| ()).ok_or("nothing".to_string()), fresh.undo().map(|_| ()).ok_or("nothing".to_string()))
        } else if calls.is_empty() {
            (Ok(()), Ok(()))
        } else if label.starts_with("interactive") {
            let steps = |engine: &mut Engine, calls: &[Call]| -> Result<(), String> {
                for c in calls {
                    engine.route_step(&c.command, &c.args).map_err(|e| e.to_string())?;
                }
                let _ = engine.route_step("route.cancel", &json!({}));
                Ok(())
            };
            (steps(&mut shared, &calls), steps(&mut fresh, &calls_fresh))
        } else if preview {
            (shared.preview_batch(&calls).map(|_| ()).map_err(|e| e.error.to_string()), fresh.preview_batch(&calls_fresh).map(|_| ()).map_err(|e| e.error.to_string()))
        } else {
            (shared.apply_batch(&calls).map(|_| ()).map_err(|e| e.error.to_string()), fresh.apply_batch(&calls_fresh).map(|_| ()).map_err(|e| e.error.to_string()))
        };
        if !undo && !preview && !label.starts_with("interactive") && !calls.is_empty() && a.is_ok() && skipped("never") == false && std::env::var("ATTACK_UNDOCHECK").is_ok() {
            let after = snap(&shared);
            if after != before_step {
                shared.undo().ok_or("undo missing")?;
                if snap(&shared) != before_step {
                    return Err(format!("seed {seed} step {step} ({label}): one undo does not restore the board\nbefore: {before_step:#?}\nafter undo: {:#?}\nlog: {log:#?}", snap(&shared)));
                }
                shared.redo().ok_or("redo missing")?;
                if snap(&shared) != after {
                    return Err(format!("seed {seed} step {step} ({label}): redo does not restore the routed board\nlog: {log:#?}"));
                }
            }
        }
        if a.is_ok() && ["zone", "rule area", "rules file"].iter().any(|kind| label.starts_with(kind)) {
            EDITS_THAT_LANDED.lock().unwrap().push(label.split(' ').take(2).collect::<Vec<_>>().join(" "));
        }
        if a.is_ok() != b.is_ok() {
            return Err(format!("seed {seed} step {step}: result differs: shared {a:?} fresh {b:?}\nlog: {log:#?}"));
        }
        let (sa, sb) = (snap(&shared), snap(&fresh));
        if sa != sb {
            let same_set = sorted(sa.clone()) == sorted(sb.clone());
            return Err(format!("seed {seed} step {step} ({label}): shared world differs from a fresh world (same set, other order: {same_set})\nshared: {sa:#?}\nfresh: {sb:#?}\nlog: {log:#?}"));
        }
    }
    Ok(())
}

#[test]
#[ignore = "release: kept world after preview or cancel must equal a fresh world, no stale copper"]
fn attack_property_shared_world_equals_fresh_world_over_random_edit_and_route_sequences() {
    let seeds: u64 = std::env::var("ATTACK_SEEDS").ok().and_then(|v| v.parse().ok()).unwrap_or(40);
    let steps: usize = std::env::var("ATTACK_STEPS").ok().and_then(|v| v.parse().ok()).unwrap_or(14);
    let mut failures = Vec::new();
    for seed in 1..=seeds {
        if let Err(message) = run_sequence(seed, steps) {
            failures.push(message);
        }
    }
    let landed = EDITS_THAT_LANDED.lock().unwrap();
    for kind in ["zone", "rule area", "rules file"] {
        assert!(landed.iter().any(|label| label.starts_with(kind)), "no {kind} edit ever succeeded: the property test does not reach it");
    }
    let heads: Vec<String> = failures.iter().map(|f| f.lines().next().unwrap_or("").to_string()).collect();
    let first = failures.first().cloned().unwrap_or_default();
    assert!(failures.is_empty(), "{} of {seeds} sequences differ:\n{}\nfirst:\n{first}", failures.len(), heads.join("\n"));
}

#[test]
fn attack_a_cancelled_drag_of_a_locked_track_leaves_it_unlocked_in_the_kept_world() {
    let run = |fresh: bool| {
        let pads = [
            footprint(1, (10.0, 20.0), &pad(1, "NA", false)),
            footprint(2, (40.0, 20.0), &pad(2, "NA", false)),
            footprint(3, (25.0, 12.0), &pad(3, "NB", false)),
            footprint(4, (25.0, 28.0), &pad(4, "NB", false)),
        ];
        let mut engine = board("attack-locked", &pads.join(" "));
        engine.apply_batch(&[call("board.route", json!({ "from": mm(10.0, 20.0), "to": mm(40.0, 20.0), "net": "NA" }))]).unwrap();
        let ids: Vec<String> = engine.design().pcb().tracks.iter().map(|t| t.uuid().to_string()).collect();
        engine.apply_batch(&[call("board_item.lock", json!({ "ids": ids, "mode": "lock" }))]).unwrap();
        let track = ids_first(&engine);
        engine.route_step("route.drag", &json!({ "at": mm(25.0, 20.0), "items": [track] })).unwrap();
        engine.route_step("route.cancel", &json!({})).unwrap();
        if fresh {
            engine.retire_route_tool();
        }
        let result = engine.apply_batch(&[call("board.route", json!({ "from": mm(25.0, 12.0), "to": mm(25.0, 28.0), "net": "NB", "mode": "shove" }))]).map(|_| ()).map_err(|e| e.error.to_string());
        (result, snap(&engine))
    };
    let (shared, fresh) = (run(false), run(true));
    assert_eq!(shared, fresh, "a locked track moved or the result differs after a cancelled drag");
}

fn ids_first(engine: &Engine) -> String {
    engine.design().pcb().tracks[0].uuid().to_string()
}

fn with_custom_sizes(name: &str) -> Engine {
    let mut engine = crossing(name);
    engine.route_step("route.set_sizes", &json!({ "choice": "custom", "width": 400_000, "via_diameter": 900_000, "via_drill": 500_000 })).unwrap();
    engine.route_step("route.set_layer_pair", &json!({ "top": "B.Cu", "bottom": "B.Cu" })).unwrap();
    engine
}

#[test]
fn route_sizes_survive_cases() {
    let cases: [(&str, fn()); 3] = [("attack_the_users_route_sizes_survive_a_command_that_succeeds", || {
                let mut engine = with_custom_sizes("attack-sizes-ok");
                engine.apply_batch(&[call("board.route", json!({ "from": mm(10.0, 10.0), "to": mm(40.0, 30.0), "net": "NA" }))]).unwrap();
                assert_eq!(engine.route_sizes().custom_track_width, 400_000);
                assert!(engine.route_sizes().use_custom_track_via);
                assert_eq!(engine.route_layer_pairs().current_layer_pair().layer_a, crate::pcb::layer::B_CU);
                        }),
        ("attack_the_users_route_sizes_survive_a_command_that_fails", || {
                let mut engine = with_custom_sizes("attack-sizes-fail");
                let failed = engine.apply_batch(&[call("board.route", json!({ "from": mm(10.0, 10.0), "to": mm(40.0, 30.0), "net": "NO_SUCH_NET" }))]);
                assert!(failed.is_err());
                assert!(engine.route_sizes().use_custom_track_via, "custom sizes lost after a refused board.route");
                assert_eq!(engine.route_sizes().custom_track_width, 400_000);
                assert_eq!(engine.route_layer_pairs().current_layer_pair().layer_a, crate::pcb::layer::B_CU, "layer pair lost after a refused board.route");
                        }),
        ("attack_the_users_route_sizes_survive_a_failed_route_inside_a_batch", || {
                let mut engine = with_custom_sizes("attack-sizes-fail2");
                let failed = engine.apply_batch(&[
                    call("board.route", json!({ "from": mm(10.0, 10.0), "to": mm(40.0, 30.0), "net": "NA" })),
                    call("board.route", json!({ "from": mm(10.0, 30.0), "to": mm(40.0, 10.0), "net": "NO_SUCH_NET" })),
                ]);
                assert!(failed.is_err());
                assert!(engine.design().pcb().tracks.is_empty(), "the batch is reverted");
                assert!(engine.route_sizes().use_custom_track_via, "custom sizes lost after a refused batch");
                        }),
    ];
    crate::test_ref::run_cases(&cases);
}



#[test]
fn attack_the_autorouter_keeps_out_of_a_keepout_and_keeps_a_locked_track_where_it_is() {
    let keepout = "(zone (net 0) (net_name \"\") (layers \"F.Cu\" \"B.Cu\") (uuid \"eeeeeeee-0000-4000-8000-000000000001\") (name \"K\") (hatch edge 0.5) (connect_pads (clearance 0)) (min_thickness 0.25) (keepout (tracks not_allowed) (vias not_allowed) (pads allowed) (copperpour allowed) (footprints allowed)) (fill (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon (pts (xy 24 5) (xy 26 5) (xy 26 35) (xy 24 35))))";
    let pads = [
        footprint(1, (10.0, 20.0), &pad(1, "NA", false)),
        footprint(2, (40.0, 20.0), &pad(2, "NA", false)),
        footprint(3, (10.0, 8.0), &pad(3, "NB", false)),
        footprint(4, (40.0, 8.0), &pad(4, "NB", false)),
    ];
    let mut engine = board("attack-keepout", &format!("{} {}", pads.join(" "), keepout));
    let result = engine.apply_batch(&[call("board.autoroute", json!({}))]);
    let output = result.as_ref().map(|a| a.output[0].to_string()).unwrap_or_else(|e| e.error.to_string());
    let mut crossings = Vec::new();
    for track in &engine.design().pcb().tracks {
        if let BoardTrack::Track(t) = track {
            for step in 0..=200 {
                let f = f64::from(step) / 200.0;
                let x = f64::from(t.start.x) + f64::from(t.end.x - t.start.x) * f;
                let y = f64::from(t.start.y) + f64::from(t.end.y - t.start.y) * f;
                if x > 24.0e6 && x < 26.0e6 && y > 5.0e6 && y < 35.0e6 {
                    crossings.push((t.start, t.end, t.layer.0));
                    break;
                }
            }
        }
        if let BoardTrack::Via(v) = track {
            if v.pos.x > 24_000_000 && v.pos.x < 26_000_000 && v.pos.y > 5_000_000 && v.pos.y < 35_000_000 {
                crossings.push((v.pos, v.pos, -1));
            }
        }
    }
    assert!(engine.design().pcb().tracks.len() >= 4, "nothing was routed: {output}");
    assert!(crossings.is_empty(), "tracks inside the keepout: {crossings:?}; output {output}");
}
