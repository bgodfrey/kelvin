use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::*;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::drc::code::DrcCode;
use crate::pcb::item::Drawing;
use crate::pcb::layer::{B_CU, EDGE_CUTS, F_CU};
use crate::pcb::track::{BoardTrack, Track, Via};

use super::super::scene::Scene;

mod formal;
mod places;

pub(crate) struct Dice(pub(crate) u64);

impl Dice {
    pub(crate) fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % bound.max(1) as u64) as usize
    }

    pub(crate) fn pick<'a, T>(&mut self, items: &'a [T]) -> Option<&'a T> {
        items.get(self.below(items.len()))
    }

    pub(crate) fn shift(&mut self, reach: i32) -> i32 {
        self.below(2 * reach as usize + 1) as i32 - reach
    }
}

fn mm(value: i32) -> String {
    format!("{}mm", f64::from(value) / 1e6)
}

pub(crate) fn point(at: V2) -> Value {
    json!([mm(at.x), mm(at.y)])
}

pub(crate) fn id(uuid: Kiid) -> String {
    format!("id:{uuid}")
}

pub(crate) fn segments(board: &Board) -> Vec<&Track> {
    board.tracks.iter().filter_map(|track| match track { BoardTrack::Track(segment) => Some(segment), BoardTrack::Via(_) => None }).collect()
}

fn vias(board: &Board) -> Vec<&Via> {
    board.tracks.iter().filter_map(|track| match track { BoardTrack::Via(via) => Some(via), BoardTrack::Track(_) => None }).collect()
}

fn moved(uuid: Kiid, dice: &mut Dice, reach: i32) -> Value {
    json!({ "command": "item.move", "args": { "ids": [id(uuid)], "dx": mm(dice.shift(reach)), "dy": mm(dice.shift(reach)) } })
}

pub(crate) fn deleted(uuid: Kiid) -> Value {
    json!({ "command": "item.delete", "args": { "ids": [id(uuid)] } })
}

fn set(uuid: Kiid, property: &str, value: Value) -> Value {
    json!({ "command": "item.set", "args": { "id": id(uuid), "property": property, "value": value } })
}

fn line(layer: &str, from: V2, to: V2) -> Value {
    json!({ "command": "board.add_line", "args": { "layer": layer, "start": point(from), "end": point(to) } })
}

pub(crate) fn near(dice: &mut Dice, at: V2, reach: i32) -> V2 {
    V2::new(at.x + dice.shift(reach), at.y + dice.shift(reach))
}

pub(crate) const KINDS: [&str; 25] = [
    "move a footprint", "turn a footprint", "move a track", "delete a track", "add a track", "add a loose track", "move a via", "delete a via", "add a via", "widen a track",
    "change a track's layer", "change a track's net", "add a silk line", "add a mask line", "add a user line", "add a copper line", "delete or move a drawing", "move a field", "move a zone", "add an edge line", "add a keepout", "fill the zones", "set a severity", "set a constraint", "undo",
];

pub(crate) fn call(kind: &str, board: &Board, dice: &mut Dice) -> Option<Value> {
    let footprints: Vec<_> = board.footprints.iter().collect();
    let tracks = segments(board);
    let vias = vias(board);
    let somewhere = |dice: &mut Dice| dice.pick(&tracks).map(|track| near(dice, track.end, 2_000_000));
    let copper: Vec<&str> = if board.copper_layer_count > 2 { vec!["F.Cu", "In1.Cu", "In2.Cu", "B.Cu"] } else { vec!["F.Cu", "B.Cu"] };
    Some(match kind {
        "move a footprint" => moved(dice.pick(&footprints)?.uuid, dice, 1_500_000),
        "turn a footprint" => set(dice.pick(&footprints)?.uuid, "Orientation", json!([0, 45, 90, 180, 270][dice.below(5)])),
        "move a track" => moved(dice.pick(&tracks)?.uuid, dice, 600_000),
        "delete a track" => deleted(dice.pick(&tracks)?.uuid),
        "add a track" => {
            let track = dice.pick(&tracks)?;
            json!({ "command": "board.add_track", "args": { "layer": track.layer.standard_name(), "start": point(track.end), "end": point(near(dice, track.end, 2_000_000)) } })
        }
        "add a loose track" => {
            let start = somewhere(dice)?;
            json!({ "command": "board.add_track", "args": { "layer": copper[dice.below(copper.len())], "start": point(start), "end": point(near(dice, start, 1_500_000)) } })
        }
        "move a via" => moved(dice.pick(&vias)?.uuid, dice, 500_000),
        "delete a via" => deleted(dice.pick(&vias)?.uuid),
        "add a via" => json!({ "command": "board.add_via", "args": { "at": point(somewhere(dice)?), "allow_drc_violations": true, "diameter": "0.6mm", "drill": "0.3mm" } }),
        "widen a track" => set(dice.pick(&tracks)?.uuid, "Width", json!([100_000, 150_000, 400_000, 900_000][dice.below(4)])),
        "change a track's layer" => {
            let track = dice.pick(&tracks)?;
            let layer = if track.layer == F_CU { "B.Cu" } else if track.layer == B_CU { "F.Cu" } else { copper[dice.below(copper.len())] };
            set(track.uuid, "Layer", json!(layer))
        }
        "change a track's net" => {
            let net = board.nets.get(1 + dice.below(board.nets.len().saturating_sub(1)))?;
            set(dice.pick(&tracks)?.uuid, "Net", json!(net))
        }
        "add a silk line" => {
            let from = somewhere(dice)?;
            line(["F.SilkS", "B.SilkS"][dice.below(2)], from, near(dice, from, 1_500_000))
        }
        "add a mask line" => {
            let from = somewhere(dice)?;
            line(["F.Mask", "B.Mask"][dice.below(2)], from, near(dice, from, 1_000_000))
        }
        "add a user line" => {
            let from = somewhere(dice)?;
            line("Dwgs.User", from, near(dice, from, 3_000_000))
        }
        "add a copper line" => {
            let from = somewhere(dice)?;
            line(["F.Cu", "B.Cu"][dice.below(2)], from, near(dice, from, 1_000_000))
        }
        "delete or move a drawing" => {
            let drawings: Vec<&Drawing> = board.drawings.iter().filter(|drawing| drawing.layer() != EDGE_CUTS).collect();
            let uuid = dice.pick(&drawings)?.uuid();
            if dice.below(2) == 0 { deleted(uuid) } else { moved(uuid, dice, 1_000_000) }
        }
        "move a field" => {
            let footprint = dice.pick(&footprints)?;
            moved(footprint.fields.first()?.text.uuid, dice, 1_500_000)
        }
        "move a zone" => {
            let zones: Vec<_> = board.zones.iter().filter(|zone| !zone.is_rule_area).collect();
            moved(dice.pick(&zones)?.uuid, dice, 300_000)
        }
        "add an edge line" => {
            let from = somewhere(dice)?;
            line("Edge.Cuts", from, near(dice, from, 4_000_000))
        }
        "add a keepout" => {
            let at = somewhere(dice)?;
            let corners: Vec<Value> = [(0, 0), (3_000_000, 0), (3_000_000, 3_000_000), (0, 3_000_000)].iter().map(|(dx, dy)| json!([at.x + dx, at.y + dy])).collect();
            let layer = ["F.Cu", "B.Cu"][dice.below(2)];
            json!({ "command": "board.add_rule_area", "args": { "layer": layer, "points": corners, "settings": { "keepout_tracks": dice.below(2) == 0, "keepout_vias": dice.below(2) == 0, "keepout_pads": dice.below(2) == 0, "keepout_zone_fills": dice.below(2) == 0, "keepout_footprints": dice.below(2) == 0 } } })
        }
        "fill the zones" => json!({ "command": "zone.fill", "args": {} }),
        "set a severity" => {
            let code = DrcCode::ALL[dice.below(DrcCode::ALL.len())];
            let severity = ["error", "warning", "ignore"][dice.below(3)];
            json!({ "command": "drc.set_severity", "args": { "code": code.settings_key(), "severity": severity } })
        }
        "set a constraint" => {
            let key = ["min_clearance", "min_track_width", "min_connection", "min_copper_edge_clearance", "min_silk_clearance", "min_hole_clearance", "min_via_diameter"][dice.below(7)];
            let value = [0, 100_000, 200_000, 500_000, 1_000_000][dice.below(5)];
            json!({ "command": "constraints.set", "args": { key: value } })
        }
        _ => return None,
    })
}

#[derive(Default, Debug)]
struct Tally {
    edits: usize,
    updated: usize,
    rebuilt: usize,
    refused: usize,
    silk_skipped: usize,
    silk_run: usize,
    copper_skipped: usize,
    tracks_narrowed: usize,
    zones_hidden: usize,
    maintained: usize,
    courtyards_shared: usize,
    fired: BTreeMap<&'static str, usize>,
    kinds: BTreeMap<&'static str, usize>,
}

type Whole = (Marker, Vec<String>, i32, Option<usize>, String, u8);

fn compared(scene: &Scene) -> Vec<Whole> {
    let outline = DrcCode::InvalidOutline.settings_key();
    let found: Vec<Whole> = scene
        .global
        .iter()
        .chain(&scene.local)
        .map(|found| {
            let (uuids, named) = if found.code == outline { (Vec::new(), Vec::new()) } else { (found.uuids.clone(), found.named.clone()) };
            ((found.code, found.position.x, found.position.y, uuids, found.detail.clone()), named, found.severity, found.sheet, format!("{:?}", found.frame), found.provider)
        })
        .collect();
    found
}

fn reporting(path: PathBuf, codes: &[DrcCode]) -> PathBuf {
    let pro = path.with_extension("kicad_pro");
    let mut project: Value = serde_json::from_str(&std::fs::read_to_string(&pro).unwrap()).unwrap();
    for code in codes {
        project["board"]["design_settings"]["rule_severities"][code.settings_key()] = json!("error");
    }
    std::fs::write(&pro, serde_json::to_string_pretty(&project).unwrap()).unwrap();
    path
}

fn walk(path: PathBuf, edits: usize, seed: u64, tally: &mut Tally) {
    let about = path.file_stem().unwrap().to_string_lossy().into_owned();
    let mut engine = Engine::open(&path).unwrap();
    let mut dice = Dice(seed);
    let mut base = Scene::of(engine.ax().scene_input().unwrap(), None);
    let mut applied = 0;
    let mut undoable = 0;
    let mut turn = dice.below(KINDS.len());
    while applied < edits {
        let kind = KINDS[turn % KINDS.len()];
        turn += 1;
        assert!(turn < 20 * (edits + KINDS.len()), "{about}: too few edits can be applied: {tally:?}");
        if kind == "undo" {
            if undoable == 0 {
                continue;
            }
            engine.undo().expect("the history has an entry");
            undoable -= 1;
        } else {
            let Some(call) = call(kind, engine.ax().board().unwrap(), &mut dice) else { continue };
            let calls: Vec<crate::core::Call> = serde_json::from_value(json!([call])).unwrap();
            let done = engine.ax().resolve(&calls).map_err(|error| error.to_string()).and_then(|calls| engine.apply_batch(&calls).map_err(|error| error.to_string()));
            if let Err(error) = done {
                tally.refused += 1;
                eprintln!("{about}: {kind} refused: {error}");
                continue;
            }
            undoable += 1;
        }
        applied += 1;
        tally.edits += 1;
        *tally.kinds.entry(kind).or_default() += 1;
        let updated = Scene::of(engine.ax().scene_input().unwrap(), Some(&base));
        let full = Scene::of(engine.ax().scene_input().unwrap(), None);
        for found in full.global.iter().chain(&full.local) {
            *tally.fired.entry(found.code).or_default() += 1;
        }
        let (got, wanted) = (compared(&updated), compared(&full));
        let only_updated: Vec<_> = got.iter().filter(|marker| !wanted.contains(marker)).collect();
        let only_full: Vec<_> = wanted.iter().filter(|marker| !got.contains(marker)).collect();
        assert!(updated.courtyards_drawn() == full.courtyards_drawn(), "{about}, seed {seed}, edit {applied} ({kind}): the courtyards of the update differ from a fresh build");
        assert!(updated.layers_equal(&full), "{about}, seed {seed}, edit {applied} ({kind}): the item layers of the update differ from a fresh build");
        tally.courtyards_shared += updated.courtyards_shared_with(&base);
        assert!(got == wanted, "{about}, seed {seed}, edit {applied} ({kind}): only in the update {only_updated:#?}; only in the full run {only_full:#?}; {} and {} markers", got.len(), wanted.len());
        match updated.dirty() {
            Some(0) => {}
            Some(_) => {
                tally.updated += 1;
                let narrowed = updated.narrowed();
                let silk = narrowed.skips(DrcCode::SilkClearance);
                tally.silk_skipped += usize::from(silk);
                tally.silk_run += usize::from(!silk);
                tally.copper_skipped += usize::from(narrowed.skips(DrcCode::ConnectionWidth));
                tally.tracks_narrowed += usize::from(narrowed.tracks.as_ref().is_some_and(|tracks| tracks.len() < engine.ax().board().unwrap().tracks.len()));
                tally.zones_hidden += usize::from(narrowed.zones_hidden.0 > 0);
                tally.maintained += updated.local.iter().filter(|found| super::super::check::is_maintained(found.provider)).count();
            }
            None => tally.rebuilt += 1,
        }
        base = updated;
    }
    eprintln!("{about}: {tally:?}");
}

fn every_narrowing_happened(tally: &Tally) {
    assert!(tally.silk_skipped > 0 && tally.silk_run > 0 && tally.copper_skipped > 0 && tally.tracks_narrowed > 0, "{tally:?}");
}

#[test]
#[ignore = "release: Random 40-edit walk on pic_programmer: incremental scene equals full run each step"]
fn a_chain_of_edits_gives_the_scene_that_a_full_run_gives() {
    let mut tally = Tally::default();
    walk(copied("pic_programmer", "pic_programmer"), 40, 0x9e37_79b9_7f4a_7c15, &mut tally);
    every_narrowing_happened(&tally);
}

#[test]
#[ignore = "release: 40-edit walk with all DRC codes reporting on pic_programmer"]
fn a_chain_of_edits_with_every_check_reporting_gives_the_scene_that_a_full_run_gives() {
    let mut tally = Tally::default();
    walk(reporting(copied("pic_programmer", "pic_programmer"), &DrcCode::ALL), 40, 0x2545_f491_4f6c_dd1d, &mut tally);
    assert!(tally.maintained > 0 && tally.courtyards_shared > 0, "{tally:?}");
}

const WALK_RULES: &str = "(version 1)\n\
    (rule via_track (condition \"A.Type == 'Via' && B.Type == 'Track'\") (constraint clearance (min 0.35mm)))\n\
    (rule pad_track (condition \"A.Type == 'Pad' && B.Type == 'Track' && A.Layer == 'F.Cu'\") (constraint clearance (min 0.3mm)))\n\
    (rule wide (condition \"A.Type == 'Track' && A.Layer == 'B.Cu'\") (constraint track_width (min 0.2mm)))\n\
    (rule holes (condition \"A.Type == 'Via'\") (constraint hole_clearance (min 0.4mm)))\n\
    (rule no_vias (layer \"B.Cu\") (condition \"A.Type == 'Via' && B.Type == 'Track' && B.Layer == 'F.Cu'\") (constraint disallow via))\n";

#[test]
#[ignore = "release: 40-edit walk under custom rules on pic_programmer"]
fn a_chain_of_edits_on_a_board_with_custom_rules_gives_the_scene_that_a_full_run_gives() {
    let mut tally = Tally::default();
    walk(changed(&copied("pic_programmer", "pic_programmer"), "walk-rules", "", WALK_RULES), 40, 0x1234_5678_9abc_def1, &mut tally);
}

#[test]
fn a_track_that_only_a_via_joins_to_a_deleted_track_is_checked_again() {
    let off_centre = DrcCode::TrackNotCenteredOnVia.settings_key();
    let count = |scene: &Scene| scene.global.iter().chain(&scene.local).filter(|found| found.code == off_centre).count();
    let apply = |engine: &mut Engine, calls: Value| {
        let calls: Vec<crate::core::Call> = serde_json::from_value(calls).unwrap();
        let calls = engine.ax().resolve(&calls).map_err(|error| error.to_string())?;
        engine.apply_batch(&calls).map(|_| ()).map_err(|error| error.to_string())
    };
    let mut raised = 0;
    for seed in [11u64, 22, 33, 44] {
        let mut engine = Engine::open(&reporting(copied("pic_programmer", "pic_programmer"), &[DrcCode::TrackNotCenteredOnVia])).unwrap();
        let mut dice = Dice(seed);
        let end = dice.pick(&segments(engine.ax().board().unwrap())).unwrap().end;
        let at = near(&mut dice, end, 2_000_000);
        let beside = |dx: i32| point(V2::new(at.x + dx, at.y));
        let added = json!([
            { "command": "board.add_via", "args": { "at": point(at), "allow_drc_violations": true, "diameter": "5mm", "drill": "0.3mm" } },
            { "command": "board.add_track", "args": { "layer": "F.Cu", "start": point(at), "end": beside(7_000_000) } },
            { "command": "board.add_track", "args": { "layer": "F.Cu", "start": beside(-2_000_000), "end": beside(-9_000_000) } },
        ]);
        if let Err(error) = apply(&mut engine, added) {
            eprintln!("seed {seed}: refused: {error}");
            continue;
        }
        let base = Scene::of(engine.ax().scene_input().unwrap(), None);
        let centred = segments(engine.ax().board().unwrap()).into_iter().find(|track| track.start == at || track.end == at).expect("the centred track is on the board").uuid;
        apply(&mut engine, json!([deleted(centred)])).unwrap();
        let updated = Scene::of(engine.ax().scene_input().unwrap(), Some(&base));
        let full = Scene::of(engine.ax().scene_input().unwrap(), None);
        assert_eq!(compared(&updated), compared(&full), "seed {seed}");
        raised += usize::from(count(&full) > count(&base));
    }
    assert!(raised > 0, "no deleted track left an off-centre track behind");
}

#[test]
#[ignore = "release: many boards; run in release: cargo test --release -p kelvin-engine --lib -- --ignored chains_of_edits"]
fn chains_of_edits_on_real_boards_give_the_scenes_that_full_runs_give() {
    let boards = [
        ("pic_programmer", "pic_programmer", 60),
        ("complex_hierarchy", "complex_hierarchy", 60),
        ("stickhub", "StickHub", 60),
        ("royalblue54L_feather", "RoyalBlue54L-Feather", 60),
        ("kit-dev-coldfire-xilinx_5213", "kit-dev-coldfire-xilinx_5213", 40),
        ("video", "video", 40),
        ("cm5_minima", "CM5_MINIMA_3", 40),
        ("openair-max", "One-Air-Max", 40),
        ("jetson-agx-thor-baseboard", "jetson-agx-thor-baseboard", 24),
    ];
    let seed = std::env::var("KELVIN_EDIT_SEED").ok().and_then(|seed| seed.parse().ok()).unwrap_or(0x2545_f491_4f6c_dd1d_u64);
    let only = std::env::var("KELVIN_EDIT_BOARD").ok();
    let mut tally = Tally::default();
    for (project, stem, edits) in boards {
        if only.as_deref().is_none_or(|only| only == project) {
            walk(copied(project, stem), edits, seed, &mut tally);
        }
    }
    if only.is_none() {
        every_narrowing_happened(&tally);
        assert!(tally.zones_hidden > 0, "{tally:?}");
    }
}

fn small(name: &str, text: &str) -> PathBuf {
    let path = scratch(name).join(format!("{name}.kicad_pcb"));
    std::fs::write(&path, text).unwrap();
    std::fs::copy(copied("pic_programmer", "pic_programmer").with_extension("kicad_pro"), path.with_extension("kicad_pro")).unwrap();
    path
}

fn apply_edit(engine: &mut Engine, call: Value) -> Result<(), String> {
    let calls: Vec<crate::core::Call> = serde_json::from_value(json!([call])).unwrap();
    let calls = engine.ax().resolve(&calls).map_err(|error| error.to_string())?;
    engine.apply_batch(&calls).map(|_| ()).map_err(|error| error.to_string())
}

fn edits_agree(about: &str, path: &PathBuf, edits: &[Value]) -> Vec<Option<usize>> {
    let mut engine = Engine::open(path).unwrap();
    let mut base = Scene::of(engine.ax().scene_input().unwrap(), None);
    let mut dirty = Vec::new();
    for (step, edit) in edits.iter().enumerate() {
        apply_edit(&mut engine, edit.clone()).unwrap_or_else(|error| panic!("{about}, edit {step}: {error}"));
        let updated = Scene::of(engine.ax().scene_input().unwrap(), Some(&base));
        let full = Scene::of(engine.ax().scene_input().unwrap(), None);
        assert_eq!(compared(&updated), compared(&full), "{about}, edit {step}: {edit}");
        dirty.push(updated.dirty());
        base = updated;
    }
    dirty
}

fn free_pad_board(first: usize) -> String {
    let tracks = [
        "(segment (start 100 100) (end 109.6 100) (width 0.25) (layer \"F.Cu\") (net 1) (uuid \"eeeeeeee-0000-4000-8000-000000000001\"))",
        "(segment (start 120 100) (end 110.4 100) (width 0.25) (layer \"F.Cu\") (net 2) (uuid \"eeeeeeee-0000-4000-8000-000000000002\"))",
        "(segment (start 100 110) (end 110 110) (width 0.25) (layer \"F.Cu\") (net 1) (uuid \"eeeeeeee-0000-4000-8000-000000000003\"))",
    ];
    let order: Vec<&str> = if first == 0 { tracks.to_vec() } else { vec![tracks[1], tracks[0], tracks[2]] };
    format!(
        "(kicad_pcb (version 20241229) (generator \"pcbnew\") (generator_version \"9.0\")\n  (general (thickness 1.6))\n  (paper \"A4\")\n  (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user))\n  (setup (pad_to_mask_clearance 0))\n  (net 0 \"\")\n  (net 1 \"A\")\n  (net 2 \"B\")\n  (net 3 \"unconnected-(J1-Pad1)\")\n  (footprint \"X\" (layer \"F.Cu\") (uuid \"eeeeeeee-0000-4000-8000-0000000000f1\") (at 110 100)\n    (property \"Reference\" \"J1\" (at 0 -2 0) (layer \"F.SilkS\") (uuid \"eeeeeeee-0000-4000-8000-0000000000f2\") (effects (font (size 1 1) (thickness 0.15))))\n    (pad \"1\" thru_hole circle (at 0 0) (size 2 2) (drill 0.8) (layers \"*.Cu\" \"*.Mask\") (net 3 \"unconnected-(J1-Pad1)\") (pintype \"free\") (uuid \"eeeeeeee-0000-4000-8000-0000000000f3\"))\n  )\n  {}\n  {}\n  {}\n)\n",
        order[0], order[1], order[2]
    )
}

fn moves(uuid: &str, dx: &str, dy: &str) -> Value {
    json!({ "command": "item.move", "args": { "ids": [format!("id:{uuid}")], "dx": dx, "dy": dy } })
}

#[test]
fn a_free_pad_that_two_tracks_of_different_nets_reach_keeps_the_net_it_took_in_either_order() {
    let ids = ["eeeeeeee-0000-4000-8000-000000000001", "eeeeeeee-0000-4000-8000-000000000002", "eeeeeeee-0000-4000-8000-000000000003"];
    let mut taken = Vec::new();
    for first in 0..2 {
        let path = small(&format!("free-pad-{first}"), &free_pad_board(first));
        let engine = Engine::open(&path).unwrap();
        let initial = compared(&Scene::of(engine.ax().scene_input().unwrap(), None));
        taken.push(initial.iter().filter(|found| found.0.0 == "track_dangling").flat_map(|found| found.1.clone()).collect::<Vec<_>>());
        let edits = [
            moves(ids[0], "0mm", "0.05mm"),
            moves(ids[1], "0mm", "-0.05mm"),
            moves(ids[2], "0mm", "0.1mm"),
            deleted(Kiid::parse(ids[0]).unwrap()),
            moves(ids[1], "0.1mm", "0mm"),
        ];
        let dirty = edits_agree(&format!("free pad, track order {first}"), &path, &edits);
        assert!(dirty.iter().any(|dirty| dirty.is_some_and(|dirty| dirty > 0)), "no edit was an update: {dirty:?}");
    }
    assert_ne!(taken[0], taken[1], "the order of the tracks does not change the net that the pad passes on");
}

#[test]
fn an_excluded_violation_and_an_include_leave_the_scene_equal_to_a_full_run() {
    let mut engine = Engine::open(&reporting(copied("pic_programmer", "pic_programmer"), &DrcCode::ALL)).unwrap();
    let mut base = Scene::of(engine.ax().scene_input().unwrap(), None);
    let all = json!({ "severities": ["error", "warning", "exclusion"] });
    let mut dice = Dice(7);
    for step in 0..6 {
        let call = if step % 3 == 0 {
            let markers = engine.query("drc.markers", &all).unwrap();
            let listed = markers["pages"][0]["markers"].as_array().unwrap().clone();
            let marker = dice.pick(&listed).expect("the board has violations");
            json!({ "command": "drc.exclude", "args": { "marker": marker["key"], "comment": "by hand" } })
        } else if step % 3 == 1 {
            let tracks = segments(engine.ax().board().unwrap());
            moved(dice.pick(&tracks).unwrap().uuid, &mut dice, 300_000)
        } else {
            let markers = engine.query("drc.markers", &json!({ "severities": ["exclusion"] })).unwrap();
            let listed = markers["pages"][0]["markers"].as_array().unwrap().clone();
            let Some(marker) = listed.first() else { continue };
            json!({ "command": "drc.include", "args": { "marker": marker["key"] } })
        };
        apply_edit(&mut engine, call.clone()).unwrap_or_else(|error| panic!("step {step}: {error}"));
        let updated = Scene::of(engine.ax().scene_input().unwrap(), Some(&base));
        let full = Scene::of(engine.ax().scene_input().unwrap(), None);
        assert_eq!(compared(&updated), compared(&full), "step {step}: {call}");
        base = updated;
    }
}

#[test]
fn a_board_with_one_uuid_on_two_tracks_gives_the_scene_that_a_full_run_gives() {
    let twin = "eeeeeeee-0000-4000-8000-0000000000aa";
    let text = free_pad_board(0).replace("(uuid \"eeeeeeee-0000-4000-8000-000000000003\")", &format!("(uuid \"{twin}\")")).replace("(uuid \"eeeeeeee-0000-4000-8000-000000000001\")", &format!("(uuid \"{twin}\")"));
    let path = small("twin-uuid", &text);
    let edits = [
        json!({ "command": "constraints.set", "args": { "min_track_width": 400_000 } }),
        moves("eeeeeeee-0000-4000-8000-0000000000f1", "0mm", "0.1mm"),
        moves("eeeeeeee-0000-4000-8000-000000000002", "0.1mm", "0mm"),
        line("Edge.Cuts", V2::new(100_000_000, 120_000_000), V2::new(105_000_000, 120_000_000)),
        json!({ "command": "constraints.set", "args": { "min_track_width": 100_000 } }),
        moves("eeeeeeee-0000-4000-8000-0000000000f1", "0.2mm", "0mm"),
    ];
    edits_agree("twin uuid", &path, &edits);
}

fn long_reach_board(items: &str) -> String {
    format!(
        "(kicad_pcb (version 20241229) (generator \"pcbnew\") (generator_version \"9.0\")\n  (general (thickness 1.6))\n  (paper \"A4\")\n  (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user))\n  (setup (pad_to_mask_clearance 0))\n  (net 0 \"\")\n  (net 1 \"A\")\n  (net 2 \"B\")\n{items})\n"
    )
}

fn ruled(name: &str, board: &str, rules: &str) -> PathBuf {
    let path = small(name, board);
    std::fs::write(path.with_extension("kicad_dru"), rules).unwrap();
    path
}

fn findings_of(path: &PathBuf, code: &str) -> usize {
    let engine = Engine::open(path).unwrap();
    compared(&Scene::of(engine.ax().scene_input().unwrap(), None)).iter().filter(|found| found.0.0 == code).count()
}

#[test]
fn a_physical_clearance_rule_larger_than_every_net_clearance_reaches_items_beyond_the_old_margin() {
    let items = "  (segment (start 100 100) (end 105 100) (width 0.25) (layer \"F.Cu\") (net 1) (uuid \"ffffffff-0000-4000-8000-000000000001\"))\n  (segment (start 100 102.5) (end 105 102.5) (width 0.25) (layer \"F.Cu\") (net 1) (uuid \"ffffffff-0000-4000-8000-000000000002\"))\n";
    let path = ruled("long-physical", &long_reach_board(items), "(version 1)\n(rule far (constraint physical_clearance (min 3mm)))\n");
    assert!(findings_of(&path, "clearance") > 0, "the rule raises no finding, so the test proves nothing");
    let moved = "ffffffff-0000-4000-8000-000000000002";
    edits_agree("long physical clearance", &path, &[moves(moved, "0mm", "0.1mm"), moves(moved, "0mm", "-0.2mm"), moves(moved, "0.5mm", "0mm")]);
}

#[test]
fn a_hole_to_hole_rule_larger_than_every_net_clearance_reaches_holes_beyond_the_old_margin() {
    let items = "  (via (at 100 100) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net 1) (uuid \"ffffffff-0000-4000-8000-000000000011\"))\n  (via (at 102.5 100) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net 2) (uuid \"ffffffff-0000-4000-8000-000000000012\"))\n";
    let path = ruled("long-hole", &long_reach_board(items), "(version 1)\n(rule holes (constraint hole_to_hole (min 3mm)))\n");
    assert!(findings_of(&path, "drill_out_of_range") + findings_of(&path, "hole_to_hole") + findings_of(&path, "drilled_holes_too_close") > 0, "the rule raises no finding");
    let moved = "ffffffff-0000-4000-8000-000000000012";
    edits_agree("long hole to hole", &path, &[moves(moved, "0.1mm", "0mm"), moves(moved, "-0.2mm", "0mm")]);
}

#[test]
fn the_scene_reports_every_error_that_the_first_error_only_run_of_the_whole_board_reports() {
    let items = "  (segment (start 100 100) (end 110 100) (width 0.25) (layer \"F.Cu\") (net 1) (uuid \"ffffffff-0000-4000-8000-000000000021\"))\n  (segment (start 100 100.3) (end 110 100.3) (width 0.25) (layer \"F.Cu\") (net 2) (uuid \"ffffffff-0000-4000-8000-000000000022\"))\n  (segment (start 100 99.7) (end 110 99.7) (width 0.25) (layer \"F.Cu\") (net 2) (uuid \"ffffffff-0000-4000-8000-000000000023\"))\n  (segment (start 100 100.6) (end 110 100.6) (width 0.25) (layer \"F.Cu\") (net 1) (uuid \"ffffffff-0000-4000-8000-000000000024\"))\n";
    let path = ruled("first-error", &long_reach_board(items), "(version 1)\n(rule near (constraint clearance (min 0.4mm)))\n");
    let engine = Engine::open(&path).unwrap();
    let whole = items_of(&checked(&engine, CheckArgs::default()), "clearance");
    let scene = items_of(&checked(&engine, CheckArgs { area: Some([90.0, 90.0, 120.0, 110.0]), ..CheckArgs::default() }), "clearance");
    assert!(!whole.is_empty(), "the board raises no clearance error");
    assert!(scene.len() > whole.len(), "the first-error-only run hides nothing here: {whole:?} against {scene:?}");
    for item in &whole {
        assert!(scene.contains(item), "{item}: in the whole-board run, not in the scene: {scene:?}");
    }
}

fn every_code_fired(tally: &Tally, codes: &[DrcCode]) {
    for code in codes {
        assert!(tally.fired.get(code.settings_key()).is_some_and(|&count| count > 0), "{}: the rule raises no finding in the walk, so the walk proves nothing for it: {tally:?}", code.settings_key());
    }
}

const RESTRICTED_RULES: &str = "(version 1)\n\
    (rule angle (constraint track_angle (min 135)))\n\
    (rule ring (constraint annular_width (min 0.5mm)))\n\
    (rule hole (constraint hole_size (min 1mm)))\n\
    (rule via (constraint via_diameter (min 0.9mm)))\n\
    (rule seg (constraint track_segment_length (min 1mm)))\n\
    (rule th (constraint text_height (min 1.2mm)))\n\
    (rule tt (constraint text_thickness (min 0.2mm)))\n\
    (rule tw (condition \"A.NetClass == 'Default'\") (constraint track_width (min 0.3mm)))\n";

const RESTRICTED_CODES: [DrcCode; 8] = [
    DrcCode::TrackAngle,
    DrcCode::AnnularWidth,
    DrcCode::DrillOutOfRange,
    DrcCode::ViaDiameter,
    DrcCode::TrackSegmentLength,
    DrcCode::TextHeight,
    DrcCode::TextThickness,
    DrcCode::TrackWidth,
];

#[test]
#[ignore = "release: Three seeded 40-edit walks firing every restricted provider on pic_programmer"]
fn a_walk_with_a_firing_rule_for_every_restricted_provider_gives_the_scene_that_a_full_run_gives() {
    let mut tally = Tally::default();
    for seed in [0x1234_5678_9abc_def1_u64, 31337, 8675309] {
        walk(reporting(changed(&copied("pic_programmer", "pic_programmer"), "walk-restricted", "", RESTRICTED_RULES), &DrcCode::ALL), 40, seed, &mut tally);
    }
    every_code_fired(&tally, &RESTRICTED_CODES);
    assert!(tally.maintained > 0, "{tally:?}");
}

#[test]
#[ignore = "release: Three seeded track-angle walks on pic_programmer with the code firing"]
fn a_track_angle_rule_walk_gives_the_scene_that_a_full_run_gives() {
    let mut tally = Tally::default();
    let rules = "(version 1)\n(rule angle (constraint track_angle (min 135)))\n";
    for seed in [0x1234_5678_9abc_def1_u64, 0x2545_f491_4f6c_dd1d, 77] {
        walk(reporting(changed(&copied("pic_programmer", "pic_programmer"), "walk-angle", "", rules), &[DrcCode::TrackAngle]), 30, seed, &mut tally);
    }
    every_code_fired(&tally, &[DrcCode::TrackAngle]);
}

fn angle_board(items: &str) -> String {
    format!(
        "(kicad_pcb (version 20241229) (generator \"pcbnew\") (generator_version \"9.0\")\n  (general (thickness 1.6))\n  (paper \"A4\")\n  (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user))\n  (setup (pad_to_mask_clearance 0))\n  (net 0 \"\")\n  (net 1 \"A\")\n{items})\n"
    )
}

const ANGLE_RULE: &str = "(version 1)\n(rule angle (constraint track_angle (min 120)))\n";
const ANGLE_FIRST: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const ANGLE_SECOND: &str = "aaaaaaaa-0000-4000-8000-000000000002";
const ANGLE_PAD: &str = "aaaaaaaa-0000-4000-8000-000000000010";

fn angle_tracks() -> String {
    format!(
        "  (segment (start 100 100) (end 105 100) (width 0.25) (layer \"F.Cu\") (net 1) (uuid \"{ANGLE_FIRST}\"))\n  (segment (start 105 100) (end 105 105) (width 0.25) (layer \"F.Cu\") (net 1) (uuid \"{ANGLE_SECOND}\"))\n"
    )
}

fn set_width(uuid: &str, width: i32) -> Value {
    json!({ "command": "item.set", "args": { "id": format!("id:{uuid}"), "property": "Width", "value": width } })
}

#[test]
fn a_track_angle_pair_keeps_both_findings_when_one_of_its_tracks_changes() {
    let path = reporting(ruled("angle-pair", &angle_board(&angle_tracks()), ANGLE_RULE), &[DrcCode::TrackAngle]);
    assert_eq!(findings_of(&path, "track_angle"), 2, "the rule raises no finding, so the test proves nothing");
    edits_agree("angle pair", &path, &[set_width(ANGLE_SECOND, 300_000), set_width(ANGLE_FIRST, 300_000), set_width(ANGLE_SECOND, 250_000), set_width(ANGLE_FIRST, 250_000)]);
}

#[test]
fn a_track_angle_finding_follows_a_pad_that_moves_onto_and_off_the_joint() {
    let pad = format!(
        "  (footprint \"X\" (layer \"F.Cu\") (uuid \"{ANGLE_PAD}\") (at 150 150)\n    (property \"Reference\" \"P1\" (at 0 -3 0) (layer \"F.SilkS\") (uuid \"aaaaaaaa-0000-4000-8000-000000000011\") (effects (font (size 1 1) (thickness 0.15))))\n    (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net 1 \"A\") (uuid \"aaaaaaaa-0000-4000-8000-000000000012\"))\n  )\n"
    );
    let path = reporting(ruled("angle-pad", &angle_board(&format!("{}{pad}", angle_tracks())), ANGLE_RULE), &[DrcCode::TrackAngle]);
    assert_eq!(findings_of(&path, "track_angle"), 2, "the rule raises no finding, so the test proves nothing");
    edits_agree("angle pad", &path, &[moves(ANGLE_PAD, "-45mm", "-50mm"), moves(ANGLE_PAD, "45mm", "50mm"), moves(ANGLE_PAD, "-45mm", "-50mm"), moves(ANGLE_PAD, "0mm", "30mm")]);
}

#[test]
#[ignore = "release: Edit walk over every restricted item kind in a firing fixture; many edits against full runs"]
fn a_walk_over_every_kind_of_restricted_item_with_a_firing_rule_for_each_gives_the_scene_that_a_full_run_gives() {
    use crate::pcb::drc::tests_maintained::{RULES, fixture};
    let (text, items) = fixture();
    let path = reporting(ruled("restricted-fixture", &text, RULES), &DrcCode::ALL);
    let engine = Engine::open(&path).unwrap();
    let fired: Vec<&str> = compared(&Scene::of(engine.ax().scene_input().unwrap(), None)).iter().map(|found| found.0.0).collect();
    for code in RESTRICTED_CODES.iter().chain(&[DrcCode::MirroredTextOnFrontLayer]) {
        assert!(fired.contains(&code.settings_key()), "{}: the fixture raises no finding", code.settings_key());
    }
    let mut edits = Vec::new();
    for number in [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 14, 18, 19, 20] {
        let uuid = items[number - 1].to_string();
        edits.push(moves(&uuid, "0.3mm", "0.1mm"));
        edits.push(moves(&uuid, "-0.3mm", "-0.1mm"));
    }
    for number in [1, 2, 3, 4, 6] {
        edits.push(set_width(&items[number - 1].to_string(), 300_000));
        edits.push(set_width(&items[number - 1].to_string(), 100_000));
    }
    edits.push(deleted(items[19]));
    edits.push(deleted(items[2]));
    edits_agree("restricted fixture", &path, &edits);
}

#[test]
fn a_free_pad_keeps_the_findings_of_net_conditioned_hole_rules_while_the_tracks_that_it_takes_its_net_from_change_in_either_order() {
    let ids = ["eeeeeeee-0000-4000-8000-000000000001", "eeeeeeee-0000-4000-8000-000000000002", "eeeeeeee-0000-4000-8000-000000000003"];
    let rules = "(version 1)\n(rule h (condition \"A.NetName == 'unconnected-(J1-Pad1)'\") (constraint hole_size (min 1mm)))\n(rule r (condition \"A.NetName == 'unconnected-(J1-Pad1)'\") (constraint annular_width (min 0.9mm)))\n";
    let mut seen = Vec::new();
    for first in 0..2 {
        let path = reporting(ruled(&format!("free-pad-rule-{first}"), &free_pad_board(first), rules), &[DrcCode::DrillOutOfRange, DrcCode::AnnularWidth]);
        let mut engine = Engine::open(&path).unwrap();
        let mut base = Scene::of(engine.ax().scene_input().unwrap(), None);
        let count = |scene: &Scene| scene.global.iter().chain(&scene.local).filter(|found| found.code == "drill_out_of_range" || found.code == "annular_width").count();
        let mut counts = vec![count(&base)];
        let edits = [deleted(Kiid::parse(ids[0]).unwrap()), deleted(Kiid::parse(ids[1]).unwrap()), moves(ids[2], "0mm", "0.1mm")];
        for (step, edit) in edits.iter().enumerate() {
            apply_edit(&mut engine, edit.clone()).unwrap_or_else(|error| panic!("order {first}, edit {step}: {error}"));
            let updated = Scene::of(engine.ax().scene_input().unwrap(), Some(&base));
            let full = Scene::of(engine.ax().scene_input().unwrap(), None);
            assert_eq!(compared(&updated), compared(&full), "order {first}, edit {step}: {edit}");
            assert!(full.renetted_items().iter().all(|item| item.to_string() != "eeeeeeee-0000-4000-8000-0000000000f3"), "propagation renets the free pad: its findings would need examining");
            counts.push(count(&full));
            base = updated;
        }
        seen.push(counts);
    }
    assert!(seen.iter().any(|counts| counts.iter().any(|&count| count > 0)), "the rules raise no finding, so the test proves nothing: {seen:?}");
}

const CROSS_SOURCE: &str = "99999999-0000-4000-8000-000000000001";

fn text_reading_board(text: &str, footprint_text: &str) -> String {
    format!(
        "(kicad_pcb (version 20241229) (generator \"pcbnew\") (generator_version \"9.0\")\n  (general (thickness 1.6))\n  (paper \"A4\")\n  (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (5 \"F.SilkS\" user) (1 \"F.Mask\" user) (25 \"Edge.Cuts\" user))\n  (setup (pad_to_mask_clearance 0))\n  (net 0 \"\")\n  (net 1 \"A\")\n  (footprint \"X\" (layer \"F.Cu\") (uuid \"{CROSS_SOURCE}\") (at 200 200)\n    (property \"Reference\" \"R2\" (at 0 -2 0) (layer \"F.SilkS\") (uuid \"99999999-0000-4000-8000-000000000002\") (effects (font (size 1 1) (thickness 0.15))))\n    (property \"Value\" \"MMMMMMMMMM\" (at 0 2 0) (layer \"F.SilkS\") (uuid \"99999999-0000-4000-8000-000000000003\") (effects (font (size 1 1) (thickness 0.15))))\n{footprint_text}  )\n{text}  (segment (start 103 98) (end 103 102) (width 0.25) (layer \"F.Cu\") (net 1) (uuid \"99999999-0000-4000-8000-000000000004\"))\n)\n"
    )
}

fn set_value(value: &str) -> Value {
    json!({ "command": "item.set", "args": { "id": "id:99999999-0000-4000-8000-000000000003", "property": "Text", "value": value } })
}

fn counts_while_the_value_changes(name: &str, board: &str, rules: &str, codes: &[DrcCode]) -> Vec<usize> {
    let path = reporting(ruled(name, board, rules), codes);
    let mut engine = Engine::open(&path).unwrap();
    let mut base = Scene::of(engine.ax().scene_input().unwrap(), None);
    let wanted: Vec<&str> = codes.iter().map(|code| code.settings_key()).collect();
    let count = |scene: &Scene| scene.global.iter().chain(&scene.local).filter(|found| wanted.contains(&found.code)).count();
    let mut counts = vec![count(&base)];
    for (step, value) in [" ", "MMMMMMMMMM", " "].into_iter().enumerate() {
        apply_edit(&mut engine, set_value(value)).unwrap_or_else(|error| panic!("{name}, edit {step}: {error}"));
        let updated = Scene::of(engine.ax().scene_input().unwrap(), Some(&base));
        let full = Scene::of(engine.ax().scene_input().unwrap(), None);
        assert_eq!(compared(&updated), compared(&full), "{name}, edit {step}: value {value:?}");
        counts.push(count(&full));
        base = updated;
    }
    counts
}

const OUTLINE_THICKNESS: &str = "(version 1)\n(rule thick (constraint text_thickness (min 1mm)))\n";

#[test]
fn text_dims_crossref_cases() {
    let cases: [(&str, fn()); 4] = [("a_text_dims_finding_of_an_outline_font_text_follows_the_value_of_its_own_footprint", || {
                let own = "    (fp_text user \"${VALUE}\" (at 0 5 0) (layer \"F.SilkS\") (uuid \"99999999-0000-4000-8000-000000000005\") (effects (font (face \"Arial\") (size 1 1) (thickness 0.15))))\n";
                let counts = counts_while_the_value_changes("text-dims-own", &text_reading_board("", own), OUTLINE_THICKNESS, &[DrcCode::TextThickness]);
                assert!(counts.windows(2).all(|pair| pair[0] != pair[1]), "the value does not change the finding, so the test proves nothing: {counts:?}");
                        }),
        ("a_text_dims_finding_of_an_outline_font_text_follows_the_value_of_another_footprint_that_it_names", || {
                let other = "  (gr_text \"${R2:VALUE}\" (at 100 100 0) (layer \"F.SilkS\") (uuid \"99999999-0000-4000-8000-000000000006\") (effects (font (face \"Arial\") (size 1 1) (thickness 0.15))))\n";
                let counts = counts_while_the_value_changes("text-dims-other", &text_reading_board(other, ""), OUTLINE_THICKNESS, &[DrcCode::TextThickness]);
                assert!(counts.windows(2).all(|pair| pair[0] != pair[1]), "the value does not change the finding, so the test proves nothing: {counts:?}");
                        }),
        ("a_copper_text_that_names_another_footprint_gives_the_findings_of_a_full_run", || {
                let copper = "  (gr_text \"${R2:VALUE}\" (at 100 100 0) (layer \"F.Cu\") (uuid \"99999999-0000-4000-8000-000000000007\") (effects (font (size 1 1) (thickness 0.15))))\n";
                let counts = counts_while_the_value_changes("cross-copper", &text_reading_board(copper, ""), "(version 1)\n", &[DrcCode::Clearance]);
                assert!(counts.windows(2).all(|pair| pair[0] != pair[1]), "the value does not change the finding, so the test proves nothing: {counts:?}");
                        }),
        ("a_cross_reference_written_with_an_escaped_colon_gives_the_findings_of_a_full_run", || {
                let copper = "  (gr_text \"${R2{colon}VALUE}\" (at 100 100 0) (layer \"F.Cu\") (uuid \"99999999-0000-4000-8000-000000000007\") (effects (font (size 1 1) (thickness 0.15))))\n";
                let counts = counts_while_the_value_changes("colon-copper", &text_reading_board(copper, ""), "(version 1)\n", &[DrcCode::Clearance]);
                assert!(counts.windows(2).all(|pair| pair[0] != pair[1]), "the value does not change the finding, so the test proves nothing: {counts:?}");
                        }),
    ];
    for (label, case) in cases {
        if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(case)) {
            panic!("case {label}: {}", payload.downcast_ref::<String>().map_or_else(|| payload.downcast_ref::<&str>().map_or("panic".to_owned(), |m| (*m).to_owned()), Clone::clone));
        }
    }
}



const COURTYARD_U1: &str = "77777777-0000-4000-8000-000000000001";



#[test]
fn the_functions_of_a_constraint_assertion_reach_the_update_guard() {
    use super::super::region::RuleReach;
    let courtyard = RuleReach::of(Some("(version 1)\n(rule k (constraint assertion \"A.intersectsCourtyard('U1') == 0\"))\n"));
    let path = RuleReach::of(Some("(version 1)\n(rule k (constraint assertion \"A.fromTo('U1-1', 'U2-1') == 0\"))\n"));
    assert!(courtyard.reads_places() && !path.local);
}


const ASSERTED_TRACK: &str = "77777777-0000-4000-8000-000000000020";

#[test]
fn an_assertion_that_reads_a_courtyard_follows_the_courtyard() {
    let board = format!(
        "(kicad_pcb (version 20241229) (generator \"pcbnew\") (generator_version \"9.0\")\n  (general (thickness 1.6))\n  (paper \"A4\")\n  (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (5 \"F.SilkS\" user) (31 \"F.CrtYd\" user) (25 \"Edge.Cuts\" user))\n  (setup (pad_to_mask_clearance 0))\n  (net 0 \"\")\n  (net 1 \"A\")\n  (footprint \"BIG\" (layer \"F.Cu\") (uuid \"{COURTYARD_U1}\") (at 100 100)\n    (property \"Reference\" \"U1\" (at 0 -6 0) (layer \"F.SilkS\") (uuid \"77777777-0000-4000-8000-000000000002\") (effects (font (size 1 1) (thickness 0.15))))\n    (fp_rect (start -5 -5) (end 5 5) (stroke (width 0.05) (type solid)) (fill none) (layer \"F.CrtYd\") (uuid \"77777777-0000-4000-8000-000000000003\"))\n  )\n  (segment (start 40 100) (end 100 100) (width 0.25) (layer \"F.Cu\") (net 1) (uuid \"{ASSERTED_TRACK}\"))\n)\n"
    );
    let rules = "(version 1)\n(rule k (constraint assertion \"A.intersectsCourtyard('U1') == 0\"))\n";
    let path = reporting(ruled("assertion-courtyard", &board, rules), &[DrcCode::AssertionFailure]);
    let mut engine = Engine::open(&path).unwrap();
    let mut base = Scene::of(engine.ax().scene_input().unwrap(), None);
    let on_track = |scene: &Scene| scene.global.iter().chain(&scene.local).filter(|found| found.code == "assertion_failure" && found.uuids.iter().any(|uuid| uuid.to_string() == ASSERTED_TRACK)).count();
    let mut seen = vec![(on_track(&base), on_track(&base))];
    for (step, edit) in [moves(COURTYARD_U1, "0mm", "40mm"), moves(COURTYARD_U1, "0mm", "-40mm"), moves(COURTYARD_U1, "0mm", "40mm")].into_iter().enumerate() {
        apply_edit(&mut engine, edit).unwrap_or_else(|error| panic!("edit {step}: {error}"));
        let updated = Scene::of(engine.ax().scene_input().unwrap(), Some(&base));
        let full = Scene::of(engine.ax().scene_input().unwrap(), None);
        assert_eq!(compared(&updated), compared(&full), "step {step}");
        seen.push((on_track(&updated), on_track(&full)));
        base = updated;
    }
    assert!(seen.iter().any(|&(_, full)| full > 0), "the assertion raises no finding on the track: {seen:?}");
    assert!(seen.iter().all(|&(updated, full)| updated == full), "{seen:?}");
}

fn class_board() -> String {
    format!(
        "(kicad_pcb (version 20241229) (generator \"pcbnew\") (generator_version \"9.0\")\n  (general (thickness 1.6))\n  (paper \"A4\")\n  (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (5 \"F.SilkS\" user) (1 \"F.Mask\" user) (31 \"F.CrtYd\" user) (25 \"Edge.Cuts\" user))\n  (setup (pad_to_mask_clearance 0))\n  (net 0 \"\")\n  (net 1 \"A\")\n  (footprint \"BIG\" (layer \"F.Cu\") (uuid \"{COURTYARD_U1}\") (at 100 100)\n    (property \"Reference\" \"U1\" (at 0 -12 0) (layer \"F.SilkS\") (uuid \"77777777-0000-4000-8000-000000000002\") (effects (font (size 2 2) (thickness 0.3))))\n    (fp_rect (start -10 -10) (end 10 10) (stroke (width 0.05) (type solid)) (fill none) (layer \"F.CrtYd\") (uuid \"77777777-0000-4000-8000-000000000003\"))\n  )\n  (footprint \"SMALL\" (layer \"F.Cu\") (uuid \"77777777-0000-4000-8000-000000000004\") (at 105 100)\n    (property \"Reference\" \"R1\" (at 0 -2 0) (layer \"F.SilkS\") (uuid \"77777777-0000-4000-8000-000000000005\") (effects (font (size 1 1) (thickness 0.15))))\n    (fp_rect (start -1 -1) (end 1 1) (stroke (width 0.05) (type solid)) (fill none) (layer \"F.CrtYd\") (uuid \"77777777-0000-4000-8000-000000000007\"))\n    (pad \"1\" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.5) (layers \"*.Cu\" \"*.Mask\") (net 1 \"A\") (uuid \"77777777-0000-4000-8000-000000000006\"))\n  )\n)\n"
    )
}

#[test]
fn a_component_class_from_a_courtyard_condition_follows_the_courtyard() {
    let rules = "(version 1)\n(rule nearh (condition \"A.hasComponentClass('near')\") (constraint hole_size (min 1mm)))\n(rule neart (condition \"A.hasComponentClass('near')\") (constraint text_height (min 1.5mm)))\n";
    let path = reporting(ruled("class-courtyard", &class_board(), rules), &[DrcCode::DrillOutOfRange, DrcCode::TextHeight]);
    let pro = path.with_extension("kicad_pro");
    let mut project: Value = serde_json::from_str(&std::fs::read_to_string(&pro).unwrap()).unwrap();
    project["component_class_settings"] = json!({ "assignments": [ { "component_class": "near", "conditions_operator": "ALL", "conditions": { "CUSTOM": { "primary": "A.intersectsCourtyard('U1')" } } } ], "meta": { "version": 0 }, "sheet_component_classes": { "enabled": false } });
    std::fs::write(&pro, serde_json::to_string_pretty(&project).unwrap()).unwrap();
    let mut engine = Engine::open(&path).unwrap();
    let mut base = Scene::of(engine.ax().scene_input().unwrap(), None);
    let count = |scene: &Scene| scene.global.iter().chain(&scene.local).filter(|found| found.code == "drill_out_of_range" || found.code == "text_height").count();
    let mut seen = vec![(count(&base), count(&base))];
    for (step, edit) in [moves(COURTYARD_U1, "60mm", "0mm"), moves(COURTYARD_U1, "-60mm", "0mm"), moves(COURTYARD_U1, "60mm", "0mm")].into_iter().enumerate() {
        apply_edit(&mut engine, edit).unwrap_or_else(|error| panic!("edit {step}: {error}"));
        let updated = Scene::of(engine.ax().scene_input().unwrap(), Some(&base));
        let full = Scene::of(engine.ax().scene_input().unwrap(), None);
        assert_eq!(compared(&updated), compared(&full), "step {step}");
        seen.push((count(&updated), count(&full)));
        base = updated;
    }
    assert!(seen.iter().any(|&(_, full)| full > 0), "the rules raise no finding: {seen:?}");
    assert!(seen.iter().all(|&(updated, full)| updated == full), "{seen:?}");
}

#[test]
fn the_track_that_claims_a_free_pad_is_walked_even_when_it_is_far_from_the_edit() {
    let pad = "  (footprint \"X\" (layer \"F.Cu\") (uuid \"66666666-0000-4000-8000-000000000001\") (at 100 100)\n    (pad \"1\" smd rect (at 0 0) (size 30 2) (layers \"F.Cu\") (net 3 \"unconnected-(J1-Pad1)\") (pintype \"free\") (uuid \"66666666-0000-4000-8000-000000000002\"))\n  )\n";
    let track = |n: u32, x: u32, to: u32, net: u32| format!("  (segment (start {x} 95) (end {x} {to}) (width 0.25) (layer \"F.Cu\") (net {net}) (uuid \"66666666-0000-4000-8000-00000000001{n}\"))\n");
    let driver = |n: u32, x: u32, y: u32, net: u32, name: &str| format!("  (footprint \"D\" (layer \"F.Cu\") (uuid \"66666666-0000-4000-8000-0000000000{n}0\") (at {x} {y})\n    (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net {net} \"{name}\") (uuid \"66666666-0000-4000-8000-0000000000{n}1\"))\n  )\n");
    let drivers = format!("{}{}", driver(3, 86, 95, 1, "A"), driver(4, 114, 130, 2, "B"));
    let far = "66666666-0000-4000-8000-000000000012";
    let board = format!(
        "(kicad_pcb (version 20241229) (generator \"pcbnew\") (generator_version \"9.0\")\n  (general (thickness 1.6))\n  (paper \"A4\")\n  (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user))\n  (setup (pad_to_mask_clearance 0))\n  (net 0 \"\")\n  (net 1 \"A\")\n  (net 2 \"B\")\n  (net 3 \"unconnected-(J1-Pad1)\")\n{pad}{drivers}{}{})\n",
        track(1, 86, 105, 1),
        track(2, 114, 130, 2),
    );
    let path = reporting(small("free-pad-claim", &board), &[DrcCode::ShortingItems, DrcCode::Clearance]);
    let mut engine = Engine::open(&path).unwrap();
    let base = Scene::of(engine.ax().scene_input().unwrap(), None);
    let on_far = |scene: &Scene| scene.local.iter().filter(|found| found.uuids.iter().any(|uuid| uuid.to_string() == far) && (found.code == "shorting_items" || found.code == "clearance")).count();
    assert!(on_far(&base) > 0, "the second track must violate the claimed pad, or the test proves nothing: {:?}", compared(&base));
    apply_edit(&mut engine, json!({ "command": "item.set", "args": { "id": format!("id:{far}"), "property": "Width", "value": 300_000 } })).unwrap();
    let updated = Scene::of(engine.ax().scene_input().unwrap(), Some(&base));
    let full = Scene::of(engine.ax().scene_input().unwrap(), None);
    assert!(updated.dirty().is_some_and(|boxes| boxes > 0), "the edit must take the update path");
    assert_eq!(compared(&updated), compared(&full));
}

