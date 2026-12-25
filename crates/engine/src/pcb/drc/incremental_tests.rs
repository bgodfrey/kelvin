use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

use serde_json::{Value, json};

use crate::ax::tests::narrow::{Dice, KINDS, call, deleted, id, near, point, segments};
use crate::core::Engine;
use crate::core::checks::DrcInput;
use crate::geom::V2;
use crate::libeval::units::EdaUnits;
use crate::pcb::board::Board;
use crate::progress_reporter::ProgressReporter;

use super::incremental::{Checked, Taken, Wanted};
use super::marker_list::DrcMarkers;
use super::provider::RunOptions;
use super::report::ReportContext;

const MORE_KINDS: [&str; 2] = ["move a zone corner", "re-route a track"];

pub(super) fn corpus(folder: &str, stem: &str) -> PathBuf {
    let source = crate::test_ref::reference(&format!("kicad/{folder}"));
    let dir = crate::test_ref::scratch(&format!("incremental-{stem}"));
    for entry in std::fs::read_dir(&source).unwrap().flatten() {
        let path = entry.path();
        let wanted = path.file_stem().is_some_and(|name| name == stem) && path.extension().is_some_and(|ext| ["kicad_pcb", "kicad_pro", "kicad_dru", "kicad_prl"].iter().any(|wanted| ext == *wanted));
        if wanted {
            std::fs::copy(&path, dir.join(entry.file_name())).unwrap();
        }
    }
    dir.join(format!("{stem}.kicad_pcb"))
}

fn more_call(kind: &str, board: &Board, dice: &mut Dice) -> Option<Value> {
    match kind {
        "move a zone corner" => {
            let zones: Vec<_> = board.zones.iter().filter(|zone| !zone.is_rule_area && !zone.outline.is_empty()).collect();
            let zone = dice.pick(&zones)?;
            let corner = *zone.outline[0].points.first()?;
            let to = near(dice, corner, 800_000);
            Some(json!({ "command": "board_item.move_point", "args": { "id": id(zone.uuid), "point": 0, "to": [to.x, to.y] } }))
        }
        "re-route a track" => {
            let tracks = segments(board);
            let track = dice.pick(&tracks)?;
            let middle = near(dice, V2::new(track.start.x / 2 + track.end.x / 2, track.start.y / 2 + track.end.y / 2), 700_000);
            let layer = track.layer.standard_name();
            Some(json!([
                deleted(track.uuid),
                { "command": "board.add_track", "args": { "layer": layer, "start": point(track.start), "end": point(middle) } },
                { "command": "board.add_track", "args": { "layer": layer, "start": point(middle), "end": point(track.end) } },
            ]))
        }
        _ => call(kind, board, dice),
    }
}

pub(super) type Listed = (Vec<String>, String);

pub(super) struct Run {
    pub(super) markers: DrcMarkers,
    pub(super) board: String,
    pub(super) listed: Listed,
}

pub(super) fn in_order(markers: &DrcMarkers, board: &str) -> Vec<String> {
    markers.violations().iter().map(|violation| format!("{:?} {} {:?}", violation.code, violation.serialize(), violation.position).replace(board, "BOARD")).collect()
}

pub(super) fn listed(context: &ReportContext, markers: &DrcMarkers) -> Run {
    let board = context.board_uuid.to_string();
    let plain = |text: String| text.replace(&board, "BOARD");
    let mut rows: Vec<String> = markers
        .markers
        .iter()
        .map(|marker| plain(format!("{:?} {:?} {} {:?} {:?} {:?} {:?} {:?} {:?}", marker.page, marker.code, marker.node.key, marker.node.severity, marker.node.text, marker.node.items, marker.node.comment, marker.position, marker.path)))
        .collect();
    rows.sort();
    let summary = format!("errors {} {} warnings {} {} exclusions {} ignored {:?}", markers.errors, markers.errors_overflowed, markers.warnings, markers.warnings_overflowed, markers.exclusions, markers.ignored);
    Run { markers: markers.clone(), board, listed: (rows, summary) }
}

pub(super) fn corpus_with_schematic(folder: &str, stem: &str) -> PathBuf {
    let source = crate::test_ref::reference(&format!("kicad/{folder}"));
    let dir = crate::test_ref::scratch(&format!("incremental-parity-{stem}"));
    for entry in std::fs::read_dir(&source).unwrap().flatten() {
        let path = entry.path();
        let named = path.file_name().is_some_and(|name| name == "sym-lib-table" || name == "fp-lib-table");
        let design = path.file_stem().is_some_and(|name| name == stem) && path.extension().is_some_and(|ext| ["kicad_pcb", "kicad_pro", "kicad_dru", "kicad_prl"].iter().any(|wanted| ext == *wanted));
        if named || design || path.extension().is_some_and(|ext| ext == "kicad_sch") {
            std::fs::copy(&path, dir.join(entry.file_name())).unwrap();
        }
    }
    dir.join(format!("{stem}.kicad_pcb"))
}

pub(super) fn input(engine: &Engine, wanted: Wanted) -> DrcInput {
    let mut input = DrcInput::new(engine).unwrap();
    if wanted.parity {
        input.use_open_schematic(engine).expect("the schematic gives a netlist");
    }
    input
}

pub(super) fn reference(engine: &Engine, wanted: Wanted) -> Run {
    if wanted.every {
        return incremental(engine, wanted, None).0;
    }
    let mut input = input(engine, wanted);
    if wanted.refill {
        input.refill_zones_reporting(&ProgressReporter::new(0));
    }
    let options = RunOptions { units: wanted.units, report_all_track_errors: wanted.report_all_track_errors, test_footprints: false };
    input.run(options, None, |context, checker, violations, parity| listed(context, &DrcMarkers::new(context, checker, violations, parity))).unwrap()
}

pub(super) fn incremental(engine: &Engine, wanted: Wanted, base: Option<&Checked>) -> (Run, Checked, Taken) {
    let sequential = std::env::var_os("KELVIN_DRC_SEQUENTIAL").map(|_| ProgressReporter::new(super::run::phase_count()));
    let outcome = input(engine, wanted).check_after_edit(base, wanted, sequential.as_ref(), |context, checker, violations| listed(context, &DrcMarkers::new(context, checker, violations, wanted.parity))).unwrap();
    (outcome.result, outcome.checked.expect("an uncancelled check gives a base"), outcome.taken)
}

#[derive(Default, Debug)]
struct Tally {
    edits: usize,
    mismatches: usize,
    updated: usize,
    full: BTreeMap<String, usize>,
    kinds: BTreeMap<&'static str, usize>,
    refilled: usize,
    markers: usize,
    updated_seconds: Vec<f64>,
    full_seconds: Vec<f64>,
    reference_seconds: Vec<f64>,
    held_bytes: usize,
}

pub(super) fn apply(engine: &mut Engine, call: Value) -> Result<(), String> {
    let calls = if call.is_array() { call } else { json!([call]) };
    let calls: Vec<crate::core::Call> = serde_json::from_value(calls).unwrap();
    let calls = engine.ax().resolve(&calls).map_err(|error| error.to_string())?;
    engine.apply_batch(&calls).map(|_| ()).map_err(|error| error.to_string())
}

fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted.get(sorted.len() / 2).copied().unwrap_or(0.0)
}

fn walk(path: PathBuf, edits: usize, seed: u64, wanted: Wanted, tally: &mut Tally) {
    let about = path.file_stem().unwrap().to_string_lossy().into_owned();
    let timing = std::env::var("KELVIN_EDIT_TIMING").ok();
    let mut engine = Engine::open(&path).unwrap();
    let mut dice = Dice(seed);
    let (_, first, _) = incremental(&engine, wanted, None);
    let mut base = first;
    let kinds: Vec<&'static str> = KINDS.iter().chain(&MORE_KINDS).copied().collect();
    let (mut applied, mut undoable, mut tries) = (0, 0, 0);
    while applied < edits {
        tries += 1;
        assert!(tries < 20 * (edits + kinds.len()), "{about}: too few edits apply: {tally:?}");
        let kind = kinds[dice.below(kinds.len())];
        if kind == "undo" {
            if undoable == 0 {
                continue;
            }
            engine.undo().expect("the history has an entry");
            undoable -= 1;
        } else {
            let board = engine.design().board.as_ref().map(|(_, board)| board.clone()).unwrap();
            let Some(call) = more_call(kind, &board, &mut dice) else { continue };
            if let Err(error) = apply(&mut engine, call) {
                eprintln!("{about}: {kind} refused: {error}");
                continue;
            }
            undoable += 1;
        }
        applied += 1;
        tally.edits += 1;
        *tally.kinds.entry(kind).or_default() += 1;
        if timing.as_deref() == Some("full") {
            let started = Instant::now();
            reference(&engine, wanted);
            let seconds = started.elapsed().as_secs_f64();
            tally.reference_seconds.push(seconds);
            if std::env::var_os("KELVIN_EDIT_LOG").is_some() {
                eprintln!("edit {about} {applied} {kind}: full {seconds:.3} s");
            }
            continue;
        }
        let started = Instant::now();
        let (got, checked, taken) = incremental(&engine, wanted, Some(&base));
        let seconds = started.elapsed().as_secs_f64();
        let started = Instant::now();
        let full = timing.is_none().then(|| reference(&engine, wanted));
        tally.reference_seconds.push(started.elapsed().as_secs_f64());
        if std::env::var_os("KELVIN_EDIT_LOG").is_some() {
            eprintln!("edit {about} {applied} {kind}: {taken:?} {seconds:.3} s");
        }
        match taken {
            Taken::Full(fallback) => {
                *tally.full.entry(format!("{kind}: {fallback:?}")).or_default() += 1;
                tally.full_seconds.push(seconds);
            }
            Taken::Updated { refilled, .. } => {
                tally.updated += 1;
                tally.refilled += refilled;
                tally.updated_seconds.push(seconds);
            }
        }
        tally.held_bytes = tally.held_bytes.max(checked.held_bytes());
        base = checked;
        let Some(full) = full else { continue };
        let (got_list, wanted_list) = (&got.listed, &full.listed);
        tally.markers += wanted_list.0.len();
        if got_list != wanted_list {
            tally.mismatches += 1;
            let only_got: Vec<&String> = got_list.0.iter().filter(|row| !wanted_list.0.contains(row)).collect();
            let only_wanted: Vec<&String> = wanted_list.0.iter().filter(|row| !got_list.0.contains(row)).collect();
            eprintln!("MISMATCH {about} seed {seed:#x} edit {applied} ({kind}, {taken:?}): only incremental {only_got:#?}; only full {only_wanted:#?}; summaries {} / {}", got_list.1, wanted_list.1);
            continue;
        }
        let (merged, exact) = (in_order(&got.markers, &got.board), in_order(&full.markers, &full.board));
        if merged != exact {
            tally.mismatches += 1;
            eprintln!("MISORDERED {about} seed {seed:#x} edit {applied} ({kind}, {taken:?}): {merged:#?} / {exact:#?}");
        }
    }
    eprintln!(
        "{about}: {} edits, {} mismatches, {} updated, full {:?}, median update {:.3} s, median full-path {:.3} s, median reference {:.3} s, held {} bytes",
        tally.edits,
        tally.mismatches,
        tally.updated,
        tally.full,
        median(&tally.updated_seconds),
        median(&tally.full_seconds),
        median(&tally.reference_seconds),
        tally.held_bytes
    );
}

fn env_number(name: &str, default: u64) -> u64 {
    std::env::var(name).ok().and_then(|value| value.parse().ok()).unwrap_or(default)
}

const BOARDS: [(&str, &str, usize); 9] = [
    ("demos/pic_programmer", "pic_programmer", 300),
    ("demos/stickhub", "StickHub", 200),
    ("demos/video", "video", 150),
    ("qa/data/pcbnew", "zone_filler", 150),
    ("qa/data/pcbnew", "intersectingzones", 150),
    ("qa/data/pcbnew", "notched_zones", 150),
    ("qa/data/pcbnew", "solder_mask_bridge_test", 150),
    ("qa/data/pcbnew", "multinetclasses_drc", 150),
    ("demos/jetson-agx-thor-baseboard", "jetson-agx-thor-baseboard", 20),
];

#[test]
#[ignore = "release: random edits on corpus boards; every incremental check equals the full refill and DRC of the Checks panel"]
fn incremental_checks_after_random_edits_equal_full_checks() {
    let seed = env_number("KELVIN_EDIT_SEED", 0x2545_f491_4f6c_dd1d);
    let only = std::env::var("KELVIN_EDIT_BOARD").ok();
    let scale = env_number("KELVIN_EDIT_PERCENT", 100) as usize;
    let wanted = Wanted { units: EdaUnits::Mm, report_all_track_errors: env_number("KELVIN_ALL_TRACK_ERRORS", 0) == 1, refill: env_number("KELVIN_REFILL", 1) == 1, parity: false, every: false };
    let mut mismatches = 0;
    let mut edits = 0;
    for (folder, stem, count) in BOARDS {
        if only.as_deref().is_some_and(|only| !only.split(',').any(|name| name == stem)) {
            continue;
        }
        let mut tally = Tally::default();
        walk(corpus(folder, stem), (count * scale / 100).max(1), seed, wanted, &mut tally);
        mismatches += tally.mismatches;
        edits += tally.edits;
    }
    assert_eq!(mismatches, 0, "{mismatches} of {edits} incremental checks differ from the full check");
}

#[test]
fn a_change_on_disk_to_an_input_outside_the_board_forces_a_full_check_equal_to_the_reference() {
    use super::incremental::Fallback;
    let wanted = Wanted { units: EdaUnits::Mm, report_all_track_errors: false, refill: false, parity: false, every: false };
    let path = corpus("qa/data/pcbnew", "multinetclasses_drc");
    let dir = path.parent().unwrap().to_path_buf();
    let project_path = path.with_extension("kicad_pro");
    let mut project: Value = std::fs::read_to_string(&project_path).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_else(|| json!({}));
    project["pcbnew"]["page_layout_descr_file"] = json!("sheet.kicad_wks");
    std::fs::write(&project_path, project.to_string()).unwrap();
    std::fs::write(dir.join("sheet.kicad_wks"), "(kicad_wks (version 20231118) (generator \"pl_editor\") (setup (textsize 1.5 1.5) (left_margin 10) (right_margin 10) (top_margin 10) (bottom_margin 10)))").unwrap();
    let board = crate::pcb::parse_board(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let linked = board.footprints.iter().find(|footprint| !footprint.fpid.library.is_empty()).expect("a footprint names its library");
    let (library, item) = (linked.fpid.library.clone(), linked.fpid.item.clone());
    std::fs::create_dir_all(dir.join("local.pretty")).unwrap();
    std::fs::write(dir.join("fp-lib-table"), format!("(fp_lib_table (version 7) (lib (name \"{library}\") (type \"KiCad\") (uri \"${{KIPRJMOD}}/local.pretty\") (options \"\") (descr \"\")))")).unwrap();
    let footprint_file = dir.join("local.pretty").join(format!("{item}.kicad_mod"));
    std::fs::write(&footprint_file, format!("(footprint \"{item}\" (version 20241229) (generator \"pcbnew\") (layer \"F.Cu\"))")).unwrap();
    let engine = Engine::open(&path).unwrap();
    let changes: [(&str, Box<dyn Fn()>); 4] = [
        ("project file", Box::new(|| {
            let mut project: Value = serde_json::from_str(&std::fs::read_to_string(&project_path).unwrap()).unwrap();
            project["net_settings"]["netclass_patterns"] = json!([{ "netclass": "Default", "pattern": "*" }]);
            std::fs::write(&project_path, project.to_string()).unwrap();
        })),
        ("local settings", Box::new(|| std::fs::write(path.with_extension("kicad_prl"), "{\"board\": {\"visible_layers\": \"00000000_00000000_00000000_00000001\"}}").unwrap())),
        ("drawing sheet", Box::new(|| std::fs::write(dir.join("sheet.kicad_wks"), "(kicad_wks (version 20231118) (generator \"pl_editor\") (setup (textsize 2 2)))").unwrap())),
        ("library footprint", Box::new(|| std::fs::write(&footprint_file, format!("(footprint \"{item}\" (version 20241229) (generator \"pcbnew\") (layer \"B.Cu\"))")).unwrap())),
    ];
    for (input, change) in changes {
        let (_, base, _) = incremental(&engine, wanted, None);
        change();
        let (got, _, taken) = incremental(&engine, wanted, Some(&base));
        assert_eq!(taken, Taken::Full(Fallback::OutsideChanged), "{input}");
        assert_eq!(got.listed, reference(&engine, wanted).listed, "{input}");
    }
}

fn update_after(path: &std::path::Path, edit: Value, wanted: Wanted) -> (Taken, Run, Run) {
    let mut engine = Engine::open(path).unwrap();
    let (_, base, _) = incremental(&engine, wanted, None);
    apply(&mut engine, edit).unwrap();
    let (got, _, taken) = incremental(&engine, wanted, Some(&base));
    (taken, got, reference(&engine, wanted))
}

pub(super) fn without_neck(text: &str, net: &str) -> String {
    text.lines().filter(|line| !(line.starts_with("  (segment ") && line.contains(net))).map(|line| format!("{line}\n")).collect()
}

fn connection_width_rows(run: &Run) -> Vec<&String> {
    run.listed.0.iter().filter(|row| row.contains("ConnectionWidth")).collect()
}

#[test]
fn a_narrow_connection_finding_that_lists_another_nets_track_survives_an_edit_of_that_net() {
    let wanted = Wanted { units: EdaUnits::Mm, report_all_track_errors: false, refill: true, parity: false, every: false };
    let far = "5fd40a5e-8558-46fc-9321-fcda035db40b";
    let edits = [
        ("deleted", json!({ "command": "item.delete", "args": { "ids": [format!("id:{far}")] } })),
        ("moved", json!({ "command": "item.move", "args": { "ids": [format!("id:{far}")], "dx": "0.05mm", "dy": "0mm" } })),
        ("widened", json!({ "command": "item.set", "args": { "id": format!("id:{far}"), "property": "Width", "value": 900_000 } })),
    ];
    for (about, edit) in edits {
        let path = corpus("qa/data/pcbnew", "connection_width_rules");
        let text = without_neck(&std::fs::read_to_string(&path).unwrap(), "(net 4)");
        let neck = "  (segment (start 112.5474 77.5716) (end 106.1212 77.5716) (width 0.25) (layer \"F.Cu\") (net 1)";
        let beside = "  (segment (start 112.5474 77.8316) (end 106.1212 77.8316) (width 0.25) (layer \"F.Cu\") (net 2) (tstamp ffffffff-0000-4000-8000-000000000199))\n";
        let at = text.find(neck).expect("the corpus board has the neck track");
        let end = at + text[at..].find('\n').unwrap() + 1;
        std::fs::write(&path, format!("{}{beside}{}", &text[..end], &text[end..])).unwrap();
        let (taken, got, full) = update_after(&path, edit, wanted);
        assert!(matches!(taken, Taken::Updated { .. }), "{about}: {taken:?}");
        assert!(!connection_width_rows(&full).is_empty(), "{about}: the full check finds the neck");
        assert_eq!(got.listed, full.listed, "{about}");
    }
}

#[test]
fn a_track_beside_a_neck_that_changes_net_brings_the_rule_that_finds_the_neck() {
    let wanted = Wanted { units: EdaUnits::Mm, report_all_track_errors: false, refill: true, parity: false, every: false };
    let path = corpus("qa/data/pcbnew", "connection_width_rules");
    let text = without_neck(&std::fs::read_to_string(&path).unwrap(), "(net 1)").replace("(start 112.7252 78.5622)", "(start 112.7302 78.5622)");
    let first = text.find("  (segment ").expect("the corpus board has tracks");
    let beside = "  (segment (start 112 78.8222) (end 113.2 78.8222) (width 0.25) (layer \"F.Cu\") (net 4) (tstamp ffffffff-0000-4000-8000-000000000299))\n";
    std::fs::write(&path, format!("{}{beside}{}", &text[..first], &text[first..])).unwrap();
    let net_2_neck = |run: &Run| connection_width_rows(run).iter().any(|row| row.contains("Track [net_2]"));
    assert!(!net_2_neck(&reference(&Engine::open(&path).unwrap(), wanted)), "the first item at net_2's neck is a Default class track, whose rule passes the neck");
    let edit = json!({ "command": "item.set", "args": { "id": "id:ffffffff-0000-4000-8000-000000000299", "property": "Net", "value": "net_HC" } });
    let (taken, got, full) = update_after(&path, edit, wanted);
    assert!(matches!(taken, Taken::Updated { .. }), "{taken:?}");
    assert!(net_2_neck(&full), "the first item is now a High_current track: {:#?}", connection_width_rows(&full));
    assert_eq!(got.listed, full.listed);
}
