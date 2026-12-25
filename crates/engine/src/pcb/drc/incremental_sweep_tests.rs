use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde_json::{Value, json};

use crate::ax::tests::narrow::{Dice, KINDS, call as random_call, segments};
use crate::core::Engine;
use crate::core::checks::DrcInput;
use crate::kiid::Kiid;
use crate::libeval::drc_rule::DrcConstraintType;
use crate::libeval::units::EdaUnits;
use crate::pcb::board::Board;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::track::BoardTrack;

use super::incremental::{Checked, Fallback, Taken, Wanted};
use super::incremental_formal_tests::{deletes, differs, moves, sets};
use super::incremental_tests::{Run, apply, corpus, corpus_with_schematic, incremental, input, listed, reference};
use super::marker_list::DrcMarkers;

const FAR: i32 = 25_000_000;
const CHAIN_STEPS: usize = 8;

#[derive(Default)]
struct Tally {
    edits: usize,
    updated: usize,
    full: BTreeMap<String, usize>,
    mismatches: Vec<String>,
    skipped: usize,
}

fn mm(value: i32) -> String {
    format!("{}mm", f64::from(value) / 1e6)
}

fn env_number(name: &str, default: u64) -> u64 {
    std::env::var(name).ok().and_then(|value| value.parse().ok()).unwrap_or(default)
}

fn board_of(engine: &Engine) -> std::sync::Arc<Board> {
    engine.design().board.as_ref().map(|(_, board)| board.clone()).expect("the design has a board")
}

fn say(text: &str) {
    eprintln!("{text}");
}

fn record(tally: &mut Tally, about: &str, label: &str, taken: Taken, got: &Run, full: &Run) {
    tally.edits += 1;
    match taken {
        Taken::Full(reason) => *tally.full.entry(format!("{} {reason:?}", label.split(' ').next().unwrap_or(label))).or_default() += 1,
        Taken::Updated { .. } => tally.updated += 1,
    }
    if let Some(difference) = differs(got, full) {
        let text = format!("MISMATCH {about} {label} {taken:?}: {difference}");
        say(&text);
        tally.mismatches.push(text);
    }
}

fn single(engine: &mut Engine, wanted: Wanted, base: &Checked, about: &str, label: &str, call: Value, tally: &mut Tally) {
    let edit = call.to_string();
    if let Err(error) = apply(engine, call) {
        say(&format!("{about} {label} refused: {error}"));
        return;
    }
    let (got, _, taken) = incremental(engine, wanted, Some(base));
    let full = reference(engine, wanted);
    record(tally, about, &format!("{label} {edit}"), taken, &got, &full);
    engine.undo().expect("the edit is in the history");
}

fn sampled<T: Copy>(items: &[T], cap: usize) -> Vec<T> {
    let stride = items.len().div_ceil(cap.max(1)).max(1);
    items.iter().step_by(stride).copied().collect()
}

fn single_edits(engine: &mut Engine, wanted: Wanted, base: &Checked, about: &str, cap: usize, until: Instant, tally: &mut Tally) {
    let board = board_of(engine);
    let footprints: Vec<Kiid> = board.footprints.iter().map(|footprint| footprint.uuid).collect();
    let tracks: Vec<(Kiid, i32)> = segments(&board).iter().map(|track| (track.uuid, track.net)).collect();
    let vias: Vec<Kiid> = board.tracks.iter().filter_map(|track| match track { BoardTrack::Via(via) => Some(via.uuid), BoardTrack::Track(_) => None }).collect();
    let zones: Vec<Kiid> = board.zones.iter().filter(|zone| !zone.is_rule_area).map(|zone| zone.uuid).collect();
    let drawings: Vec<Kiid> = board.drawings.iter().filter(|drawing| drawing.layer() != crate::pcb::layer::EDGE_CUTS).map(|drawing| drawing.uuid()).collect();
    let nets = board.nets.len() as i32;
    for uuid in sampled(&footprints, cap) {
        for (label, call) in [("footprint delete", deletes_of(uuid)), ("footprint move", moves(&uuid.to_string(), "0.1mm", "0.05mm")), ("footprint turn", sets(&uuid.to_string(), "Orientation", json!(90)))] {
            if Instant::now() > until { return; }
            single(engine, wanted, base, about, label, call, tally);
        }
    }
    for (uuid, net) in sampled(&tracks, cap) {
        let other = board.net_name((net % nets.max(2)) + 1).to_owned();
        for (label, call) in [("track delete", deletes_of(uuid)), ("track move", moves(&uuid.to_string(), "0.05mm", "0mm")), ("track net", sets(&uuid.to_string(), "Net", json!(other))), ("track width", sets(&uuid.to_string(), "Width", json!(900_000)))] {
            if Instant::now() > until { return; }
            single(engine, wanted, base, about, label, call, tally);
        }
    }
    for uuid in sampled(&vias, cap / 2) {
        for (label, call) in [("via delete", deletes_of(uuid)), ("via move", moves(&uuid.to_string(), "0.05mm", "0.05mm"))] {
            if Instant::now() > until { return; }
            single(engine, wanted, base, about, label, call, tally);
        }
    }
    for uuid in sampled(&zones, 4) {
        for (label, call) in [("zone delete", deletes_of(uuid)), ("zone move", moves(&uuid.to_string(), "0.3mm", "0mm"))] {
            if Instant::now() > until { return; }
            single(engine, wanted, base, about, label, call, tally);
        }
    }
    for uuid in sampled(&drawings, cap / 2) {
        for (label, call) in [("drawing delete", deletes_of(uuid)), ("drawing move", moves(&uuid.to_string(), "0.1mm", "0mm"))] {
            if Instant::now() > until { return; }
            single(engine, wanted, base, about, label, call, tally);
        }
    }
}

fn deletes_of(uuid: Kiid) -> Value {
    deletes(&uuid.to_string())
}

fn probed(engine: &Engine, wanted: Wanted, base: &Checked, anchor: Kiid, probe: Kiid, layer: PcbLayerId) -> (Run, i32, Checked, Taken) {
    let outcome = input(engine, wanted)
        .check_after_edit(Some(base), wanted, None, |context, checker, violations| {
            let run = listed(context, &DrcMarkers::new(context, checker, violations, wanted.parity));
            let clearance = match (context.board.item_by_uuid(&anchor), context.board.item_by_uuid(&probe)) {
                (Some(a), Some(b)) => checker.eval_rules(context.board, DrcConstraintType::Clearance, Some(a), Some(b), layer).value.min(),
                _ => 0,
            };
            (run, clearance)
        })
        .unwrap();
    let (run, clearance) = outcome.result;
    (run, clearance, outcome.checked.expect("an uncancelled check gives a base"), outcome.taken)
}

fn follow(engine: &Engine, wanted: Wanted, base: &mut Checked, about: &str, label: &str, tally: &mut Tally) {
    let (got, checked, taken) = incremental(engine, wanted, Some(base));
    let full = reference(engine, wanted);
    record(tally, about, label, taken, &got, &full);
    *base = checked;
}

fn gap_edits(path: &Path, wanted: Wanted, about: &str, anchors: usize, until: Instant, tally: &mut Tally) {
    let mut engine = Engine::open(path).unwrap();
    let (_, mut base, _) = incremental(&engine, wanted, None);
    let board = board_of(&engine);
    let candidates: Vec<_> = segments(&board)
        .into_iter()
        .filter(|track| track.mid.is_none() && track.net != 0 && track.width % 2 == 0 && track.layer.is_copper() && (track.start.x == track.end.x) != (track.start.y == track.end.y) && (track.start.x - track.end.x).abs() + (track.start.y - track.end.y).abs() >= 1_000_000)
        .map(|track| (track.uuid, track.start, track.end, track.width, track.layer, track.net))
        .collect();
    for (anchor, start, end, width, layer, net) in sampled(&candidates, anchors) {
        if Instant::now() > until {
            return;
        }
        let Some(other_net) = (1..board.nets.len() as i32).find(|&code| code != net) else { return };
        let horizontal = start.y == end.y;
        let before = board_of(&engine).tracks.len();
        let shift = |at: crate::geom::V2| if horizontal { crate::geom::V2::new(at.x, at.y + FAR) } else { crate::geom::V2::new(at.x + FAR, at.y) };
        let add = json!({ "command": "board.add_track", "args": { "layer": layer.standard_name(), "start": [shift(start).x, shift(start).y], "end": [shift(end).x, shift(end).y], "width": width } });
        if apply(&mut engine, add).is_err() {
            continue;
        }
        let Some(probe) = board_of(&engine).tracks.iter().skip(before).find_map(|track| match track { BoardTrack::Track(segment) if segment.start == shift(start) || segment.end == shift(start) => Some(segment.uuid), _ => None }) else { continue };
        follow(&engine, wanted, &mut base, about, "gap added", tally);
        let named = board.net_name(other_net).to_owned();
        if apply(&mut engine, sets(&probe.to_string(), "Net", json!(named))).is_err() {
            continue;
        }
        let (got, clearance, checked, taken) = probed(&engine, wanted, &base, anchor, probe, layer);
        let full = reference(&engine, wanted);
        record(tally, about, "gap net", taken, &got, &full);
        base = checked;
        let mut offset = FAR;
        let edge = clearance - 500;
        for gap in [edge + 1, edge, edge - 1, edge + 1, (edge - 1).max(0), 0] {
            let target = width + gap;
            let delta = target - offset;
            offset = target;
            let (dx, dy) = if horizontal { ("0mm".to_owned(), mm(delta)) } else { (mm(delta), "0mm".to_owned()) };
            if apply(&mut engine, moves(&probe.to_string(), &dx, &dy)).is_err() {
                break;
            }
            follow(&engine, wanted, &mut base, about, &format!("gap {}{}", if gap == edge { "at " } else if gap > edge { "above " } else { "below " }, clearance), tally);
        }
    }
}

fn batched_edits(path: &Path, wanted: Wanted, about: &str, rounds: usize, until: Instant, tally: &mut Tally) {
    let mut engine = Engine::open(path).unwrap();
    let (_, base, _) = incremental(&engine, wanted, None);
    let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
    for _ in 0..rounds {
        if Instant::now() > until {
            return;
        }
        let wanted_edits = 2 + dice.below(2);
        let depth = engine.undo_depth();
        let mut labels: Vec<&str> = Vec::new();
        for _ in 0..wanted_edits * 4 {
            if labels.len() == wanted_edits {
                break;
            }
            let kind = KINDS[dice.below(KINDS.len())];
            if kind == "undo" {
                continue;
            }
            let Some(call) = random_call(kind, &board_of(&engine), &mut dice) else { continue };
            if apply(&mut engine, call).is_ok() {
                labels.push(kind);
            }
        }
        if labels.is_empty() {
            continue;
        }
        let (got, _, taken) = incremental(&engine, wanted, Some(&base));
        let full = reference(&engine, wanted);
        record(tally, about, &format!("batch {}", labels.join("+")), taken, &got, &full);
        while engine.undo_depth() > depth {
            engine.undo().expect("the history has an entry");
        }
    }
}

fn chained_edits(path: &Path, wanted: Wanted, about: &str, chains: usize, until: Instant, tally: &mut Tally) {
    let mut engine = Engine::open(path).unwrap();
    let (_, mut base, _) = incremental(&engine, wanted, None);
    let mut dice = Dice(0x2545_f491_4f6c_dd1d);
    let depth = engine.undo_depth();
    for chain in 0..chains {
        let mut done = 0;
        for step in 0..CHAIN_STEPS * 3 {
            if done == CHAIN_STEPS || Instant::now() > until {
                break;
            }
            let kind = KINDS[dice.below(KINDS.len())];
            if kind == "undo" {
                if engine.undo_depth() <= depth {
                    continue;
                }
                engine.undo().expect("the history has an entry");
            } else {
                let Some(call) = random_call(kind, &board_of(&engine), &mut dice) else { continue };
                if apply(&mut engine, call).is_err() {
                    continue;
                }
            }
            follow(&engine, wanted, &mut base, about, &format!("chain {chain} step {step} {kind}"), tally);
            done += 1;
        }
        while engine.undo_depth() > depth {
            engine.undo().expect("the history has an entry");
        }
        let (_, rebuilt, _) = incremental(&engine, wanted, None);
        base = rebuilt;
    }
}

fn plant_clearance_finding(engine: &mut Engine, beside: Option<Kiid>) -> bool {
    let board = board_of(engine);
    let Some(anchor) = segments(&board).into_iter().find(|track| track.mid.is_none() && track.net != 0 && track.layer.is_copper() && (track.start.x == track.end.x) != (track.start.y == track.end.y) && (track.start.x - track.end.x).abs() + (track.start.y - track.end.y).abs() >= 1_000_000 && beside.is_none_or(|uuid| track.uuid == uuid)) else { return false };
    let Some(other) = (1..board.nets.len() as i32).find(|&code| code != anchor.net) else { return false };
    let shift = anchor.width + 10_000;
    let at = |point: crate::geom::V2| if anchor.start.y == anchor.end.y { crate::geom::V2::new(point.x, point.y + shift) } else { crate::geom::V2::new(point.x + shift, point.y) };
    let before = board.tracks.len();
    let add = json!({ "command": "board.add_track", "args": { "layer": anchor.layer.standard_name(), "start": [at(anchor.start).x, at(anchor.start).y], "end": [at(anchor.end).x, at(anchor.end).y], "width": anchor.width } });
    if apply(engine, add).is_err() {
        return false;
    }
    let Some(planted) = board_of(engine).tracks.iter().skip(before).find_map(|track| match track { BoardTrack::Track(segment) if segment.start == at(anchor.start) || segment.end == at(anchor.start) => Some(segment.uuid), _ => None }) else { return false };
    apply(engine, sets(&planted.to_string(), "Net", json!(board.net_name(other)))).is_ok()
}

fn merged_edits(path: &Path, wanted: Wanted, about: &str, cap: usize, until: Instant, tally: &mut Tally) {
    let mut engine = Engine::open(path).unwrap();
    if !board_of(&engine).zones.iter().any(|zone| !zone.is_rule_area) {
        return;
    }
    let stamp = engine.stamp();
    let outcome = DrcInput::new(&engine).unwrap().check_after_edit(None, wanted, None, |context, checker, violations| listed(context, &DrcMarkers::new(context, checker, violations, false))).unwrap();
    let (Some((filled, _)), Some(mut base)) = (outcome.filled, outcome.checked) else { return };
    if !engine.hand_over_filled_board(filled, &stamp) || apply(&mut engine, json!({ "command": "zone.merge_filled", "args": {} })).is_err() {
        return;
    }
    base.rebase(board_of(&engine));
    let full = reference(&engine, wanted);
    record(tally, about, "merge same findings", Taken::Full(Fallback::NoBase), &outcome.result, &full);
    single_edits(&mut engine, wanted, &base, &format!("{about} after merge"), cap, until, tally);
}

fn corpus_boards(max_bytes: u64) -> Vec<(String, String)> {
    fn walk(dir: &Path, relative: &str, max_bytes: u64, out: &mut Vec<(String, String)>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if path.is_dir() {
                walk(&path, &format!("{relative}/{name}"), max_bytes, out);
            } else if name.ends_with(".kicad_pcb") && entry.metadata().is_ok_and(|meta| meta.len() <= max_bytes) {
                out.push((relative.to_owned(), name.trim_end_matches(".kicad_pcb").to_owned()));
            }
        }
    }
    let mut out = Vec::new();
    for root in ["demos", "qa/data"] {
        walk(&crate::test_ref::reference(&format!("kicad/{root}")), root, max_bytes, &mut out);
    }
    out
}

#[test]
#[ignore = "release: every corpus board, one edit at a time from one checked base, and probes at the clearance boundary; incremental equals full in content and order"]
fn every_corpus_board_gives_the_same_findings_after_single_edits_and_boundary_probes() {
    let max_bytes = env_number("KELVIN_SWEEP_MAX_KB", 6_000) * 1000;
    let setting = env_number("KELVIN_SWEEP_SETTING", 0);
    let wanted = match setting {
        0 => Wanted { units: EdaUnits::Mm, report_all_track_errors: false, refill: true, parity: false, every: false },
        1 => Wanted { units: EdaUnits::Mm, report_all_track_errors: true, refill: true, parity: false, every: false },
        2 => Wanted { units: EdaUnits::Mm, report_all_track_errors: false, refill: false, parity: false, every: false },
        3 => Wanted { units: EdaUnits::Mm, report_all_track_errors: true, refill: false, parity: true, every: false },
        _ => Wanted { units: EdaUnits::Mm, report_all_track_errors: false, refill: false, parity: false, every: true },
    };
    let (cap, anchors) = (env_number("KELVIN_SWEEP_CAP", 12) as usize, env_number("KELVIN_SWEEP_ANCHORS", 3) as usize);
    let seconds = env_number("KELVIN_SWEEP_SECONDS", 60);
    let (from, to) = (env_number("KELVIN_SWEEP_FROM", 0) as usize, env_number("KELVIN_SWEEP_TO", u64::MAX) as usize);
    let only = std::env::var("KELVIN_SWEEP_ONLY").ok();
    let mut boards = corpus_boards(max_bytes);
    boards.retain(|(_, stem)| only.as_deref().is_none_or(|only| only.split(',').any(|name| name == stem)));
    let mut total = Tally::default();
    for (index, (folder, stem)) in boards.iter().enumerate().skip(from).take(to.saturating_sub(from)) {
        let started = Instant::now();
        let path: PathBuf = if wanted.parity { corpus_with_schematic(folder, stem) } else { corpus(folder, stem) };
        let about = format!("{folder}/{stem} setting {setting}");
        let until = started + std::time::Duration::from_secs(seconds);
        let mut tally = Tally::default();
        let Ok(mut engine) = Engine::open(&path) else {
            say(&format!("{about}: does not open"));
            continue;
        };
        if engine.design().board.is_none() {
            continue;
        }
        let wanted = match wanted.parity && DrcInput::new(&engine).unwrap().use_open_schematic(&engine).is_err() {
            true => {
                say(&format!("{about}: no netlist, checked without parity as the agent's check is"));
                total.skipped += 1;
                Wanted { parity: false, ..wanted }
            }
            false => wanted,
        };
        let (first, base, _) = incremental(&engine, wanted, None);
        single_edits(&mut engine, wanted, &base, &about, cap, until, &mut tally);
        let in_findings: Vec<Kiid> = {
            let tracks: std::collections::HashSet<Kiid> = segments(&board_of(&engine)).iter().map(|track| track.uuid).collect();
            let mut seen = Vec::new();
            for uuid in first.markers.violations().iter().flat_map(|violation| violation.items.iter().copied()).filter(|uuid| tracks.contains(uuid)) {
                if !seen.contains(&uuid) {
                    seen.push(uuid);
                }
            }
            sampled(&seen, 2)
        };
        for beside in std::iter::once(None).chain(in_findings.into_iter().map(Some)) {
            let depth = engine.undo_depth();
            if plant_clearance_finding(&mut engine, beside) {
                let (_, base, _) = incremental(&engine, wanted, None);
                single_edits(&mut engine, wanted, &base, &format!("{about} with a planted finding{}", if beside.is_some() { " beside a finding" } else { "" }), cap, until, &mut tally);
            }
            while engine.undo_depth() > depth {
                engine.undo().expect("the history has an entry");
            }
        }
        gap_edits(&path, wanted, &about, anchors, until, &mut tally);
        batched_edits(&path, wanted, &about, env_number("KELVIN_SWEEP_BATCHES", 8) as usize, until, &mut tally);
        chained_edits(&path, wanted, &about, env_number("KELVIN_SWEEP_CHAINS", 2) as usize, until, &mut tally);
        if wanted.refill {
            merged_edits(&path, wanted, &about, cap, until, &mut tally);
        }
        say(&format!("board {index} {about}: {} edits, {} mismatches, {} updated, full {:?}, {:.1} s", tally.edits, tally.mismatches.len(), tally.updated, tally.full, started.elapsed().as_secs_f64()));
        total.edits += tally.edits;
        total.updated += tally.updated;
        total.mismatches.extend(tally.mismatches);
        for (kind, count) in tally.full {
            *total.full.entry(kind).or_default() += count;
        }
    }
    say(&format!("TOTAL setting {setting}: {} edits, {} mismatches, {} updated, full {:?}, {} boards without a netlist, checked without parity", total.edits, total.mismatches.len(), total.updated, total.full, total.skipped));
    assert!(total.mismatches.is_empty(), "{} of {} edits differ from the full check", total.mismatches.len(), total.edits);
}
