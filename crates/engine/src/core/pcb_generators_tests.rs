use serde_json::json;

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::layer::{PcbLayerId, B_CU};
use crate::pcb::board::Board;
use crate::pcb::generator::{Generator, MeanderSide, TuningMode, TuningStatus};
use crate::pcb::track::{BoardTrack, Track};

use super::design::DocId;
use super::Engine;
use super::pcb_connectivity_tests::{corpus_board, corpus_board_with};
use super::pcb_tests::call;

const ISSUE_17971: &str = "qa/data/pcbnew/issue17971/issue17971.kicad_pcb";
const PATTERN: &str = "24d674f0-f4fd-411b-8bf7-cc6e9297d826";
const IN2_CU: PcbLayerId = PcbLayerId(6);

#[test]
fn set_layer_propagates_to_member_tracks() {
    let mut engine = corpus_board(ISSUE_17971);
    let members = engine.design().pcb().generators[0].members.clone();
    assert_eq!(engine.design().pcb().generators[0].layer, B_CU);

    engine.apply_batch(&[call("item.set", json!({ "id": PATTERN, "property": "Layer", "value": "In2.Cu" }))]).unwrap();

    let board = engine.design().pcb();
    assert_eq!(board.generators[0].layer, IN2_CU);
    let member_tracks: Vec<&Track> = board
        .tracks
        .iter()
        .filter_map(|track| match track {
            BoardTrack::Track(track) if members.contains(&track.uuid) => Some(track),
            _ => None,
        })
        .collect();
    assert_eq!(member_tracks.len(), members.len());
    assert!(member_tracks.iter().all(|track| track.layer == IN2_CU));
}

fn covers(track: &Track, a: V2, b: V2) -> bool {
    let span = |p: V2, q: V2| (p.y.min(q.y), p.y.max(q.y));
    let ((low, high), (track_low, track_high)) = (span(a, b), span(track.start, track.end));
    track.mid.is_none() && track.start.x == a.x && track.end.x == a.x && track_low <= low && track_high >= high
}

#[test]
fn deleting_only_a_tuning_pattern_puts_back_its_base_lines() {
    let mut engine = corpus_board(ISSUE_17971);
    let before = engine.design().render(DocId::Board);
    let generator = engine.design().pcb().generators[0].clone();

    engine.apply_batch(&[call("board_item.delete", json!({ "ids": [PATTERN] }))]).unwrap();

    let board = engine.design().pcb();
    assert!(board.generators.is_empty());
    assert!(board.tracks.iter().all(|track| !generator.members.contains(&track.uuid())));
    for (base_line, net_name) in [(&generator.pattern.base_line, "/D-"), (&generator.pattern.base_line_coupled, "/D+")] {
        let points = &base_line.as_ref().expect("the pattern has base lines").points;
        let (a, b) = (points[0], points[points.len() - 1]);
        let net = board.nets.iter().position(|name| name == net_name).expect("the board has the net") as i32;
        let straight = board.tracks.iter().any(|track| matches!(track, BoardTrack::Track(t) if t.net == net && t.layer == B_CU && covers(t, a, b)));
        assert!(straight, "no straight track of {net_name} covers its base line");
    }

    engine.undo().unwrap();
    assert_eq!(engine.design().render(DocId::Board), before);
}

#[test]
fn moving_a_lone_tuning_pattern_slides_it_along_its_line() {
    let mut engine = corpus_board(ISSUE_17971);
    let before = engine.design().render(DocId::Board);
    let generator = engine.design().pcb().generators[0].clone();

    engine.apply_batch(&[call("board.move_tuning_pattern", json!({ "id": PATTERN, "dy": 500_000 }))]).unwrap();

    let board = engine.design().pcb();
    let moved = &board.generators[0];
    assert_eq!(moved.pattern.origin, generator.pattern.origin + V2::new(0, 500_000));
    assert!(!moved.members.is_empty());
    assert!(moved.members.iter().all(|member| board.tracks.iter().any(|track| track.uuid() == *member)));

    engine.undo().unwrap();
    assert_eq!(engine.design().render(DocId::Board), before);
}

#[test]
fn the_point_editor_sets_the_amplitude_of_a_tuning_pattern() {
    let mut engine = corpus_board(ISSUE_17971);
    let before = engine.design().render(DocId::Board);

    let points = engine.query("board_item.edit_points", &json!({ "id": PATTERN })).unwrap();
    assert_eq!(
        points,
        json!({
            "points": [[165_030_000, 68_678_006], [165_030_000, 74_219_129], [166_580_002, 68_678_006], [166_580_002, 70_178_006]],
            "lines": []
        })
    );

    let drag = json!({ "id": PATTERN, "point": 2, "to": [167_080_002, 68_678_006] });
    engine.apply_batch(&[call("board_item.move_point", drag)]).unwrap();
    let pattern = &engine.design().pcb().generators[0].pattern;
    assert_eq!(pattern.max_amplitude, 1_500_000);
    assert_eq!(pattern.initial_side, crate::pcb::generator::MeanderSide::Left);

    engine.undo().unwrap();
    assert_eq!(engine.design().render(DocId::Board), before);
}

type TrackShape = (i32, i32, Option<(i32, i32)>, i32, i32, i32, i32, i32);

fn track_shapes(board: &Board) -> Vec<TrackShape> {
    let mut shapes: Vec<TrackShape> = board
        .tracks
        .iter()
        .filter_map(|track| match track {
            BoardTrack::Track(t) => Some((t.start.x, t.start.y, t.mid.map(|m| (m.x, m.y)), t.end.x, t.end.y, t.width, t.layer.0, t.net)),
            BoardTrack::Via(_) => None,
        })
        .collect();
    shapes.sort();
    shapes
}

#[test]
fn placing_a_tuning_pattern_where_one_was_deleted_rebuilds_it() {
    let mut rebuilt = corpus_board(ISSUE_17971);
    rebuilt.apply_batch(&[call("board.regenerate_generators", json!({}))]).unwrap();
    let expected = rebuilt.design().pcb().generators[0].pattern.clone();

    let mut engine = corpus_board(ISSUE_17971);
    let member = engine.design().pcb().generators[0].members[0];
    let inside = json!({ "track": member.to_string(), "at": [0, 0], "to": [0, 0] });
    assert!(engine.apply_batch(&[call("board.place_tuning_pattern", inside)]).is_err());

    engine.apply_batch(&[call("board_item.delete", json!({ "ids": [PATTERN] }))]).unwrap();
    let before = engine.design().render(DocId::Board);
    let (origin, end) = (V2::new(165_255_001, 68_678_006), V2::new(165_255_001, 74_219_129));
    let board = engine.design().pcb();
    let d_minus = board.nets.iter().position(|name| name == "/D-").expect("the board has /D-") as i32;
    let track = board
        .tracks
        .iter()
        .find_map(|track| match track {
            BoardTrack::Track(t) if t.net == d_minus && t.layer == B_CU && covers(t, origin, origin) => Some(t.uuid),
            _ => None,
        })
        .expect("a track of /D- runs through the origin");

    let place = json!({ "track": track.to_string(), "mode": "diff_pair", "at": [origin.x, origin.y], "to": [origin.x + 500_000, end.y] });
    engine.apply_batch(&[call("board.place_tuning_pattern", place)]).unwrap();

    let board = engine.design().pcb();
    assert_eq!(board.generators.len(), 1);
    let placed = &board.generators[0];
    assert!(!placed.members.is_empty());
    let pattern = &placed.pattern;
    assert_eq!(pattern.tuning_mode, TuningMode::DiffPair);
    assert_eq!(pattern.initial_side, MeanderSide::Left);
    assert_eq!((pattern.origin, pattern.end), (origin, end));
    assert_eq!((pattern.origin, pattern.end), (expected.origin, expected.end));
    assert_eq!(pattern.base_line, expected.base_line);
    assert_eq!(pattern.base_line_coupled, expected.base_line_coupled);
    assert_eq!((pattern.track_width, pattern.diff_pair_gap), (expected.track_width, expected.diff_pair_gap));
    assert_eq!(pattern.tuning_length, expected.tuning_length);
    assert_eq!((pattern.status, expected.status), (TuningStatus::Tuned, TuningStatus::TooShort));
    assert_eq!(pattern.last_net_name, "/D-");
    assert_eq!(track_shapes(board), track_shapes(rebuilt.design().pcb()));

    engine.undo().unwrap();
    assert_eq!(engine.design().render(DocId::Board), before);
}

fn on_segment(track: &Track, p: V2) -> bool {
    let (a, b) = (track.start, track.end);
    let cross = i64::from(b.x - a.x) * i64::from(p.y - a.y) - i64::from(b.y - a.y) * i64::from(p.x - a.x);
    let within = |lo: i32, hi: i32, v: i32| lo.min(hi) <= v && v <= lo.max(hi);
    track.mid.is_none() && cross == 0 && within(a.x, b.x, p.x) && within(a.y, b.y, p.y)
}

fn place_where_deleted(relative: &str, pattern: &str, mode: &str, steps: (i64, i64)) -> (Engine, Generator, Kiid) {
    place_with(relative, pattern, mode, json!({ "spacing_steps": steps.0, "amplitude_steps": steps.1 }))
}

fn place_with(relative: &str, pattern: &str, mode: &str, extra: serde_json::Value) -> (Engine, Generator, Kiid) {
    place_in(corpus_board(relative), pattern, mode, extra)
}

fn place_in(mut engine: Engine, pattern: &str, mode: &str, extra: serde_json::Value) -> (Engine, Generator, Kiid) {
    let uuid = Kiid::parse(pattern).expect("a pattern uuid");
    let deleted = engine.design().pcb().generators.iter().find(|g| g.uuid == uuid).expect("the board has the pattern").clone();
    engine.apply_batch(&[call("board_item.delete", json!({ "ids": [pattern] }))]).unwrap();
    let others: Vec<Kiid> = engine.design().pcb().generators.iter().map(|g| g.uuid).collect();

    let p = &deleted.pattern;
    let track = engine
        .design()
        .pcb()
        .tracks
        .iter()
        .find_map(|track| match track {
            BoardTrack::Track(t) if t.layer == deleted.layer && on_segment(t, p.origin) => Some(t.uuid),
            _ => None,
        })
        .expect("a track runs through the origin");
    let points = &p.base_line.as_ref().expect("the pattern has a base line").points;
    let d = points[points.len() - 1] - points[points.len() - 2];
    let scale = 500_000.0 / f64::from(d.x).hypot(f64::from(d.y));
    let left = V2::new((f64::from(d.y) * scale).round() as i32, (-f64::from(d.x) * scale).round() as i32);
    let to = if p.initial_side == MeanderSide::Left { p.end + left } else { p.end - left };

    let mut place = json!({ "track": track.to_string(), "mode": mode, "at": [p.origin.x, p.origin.y], "to": [to.x, to.y] });
    place.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    engine.apply_batch(&[call("board.place_tuning_pattern", place)]).unwrap();
    let placed = engine.design().pcb().generators.iter().map(|g| g.uuid).find(|uuid| !others.contains(uuid)).expect("a new pattern");
    (engine, deleted, placed)
}

fn assert_placed_and_stable(engine: &mut Engine, deleted: &Generator, uuid: Kiid, mode: TuningMode) -> Generator {
    let board = engine.design().pcb();
    let placed = board.generators.iter().find(|g| g.uuid == uuid).expect("the placed pattern").clone();
    assert!(placed.members.len() > 1);
    assert_eq!(placed.pattern.tuning_mode, mode);
    assert_eq!(placed.pattern.status, TuningStatus::Tuned);
    assert_eq!(placed.pattern.initial_side, deleted.pattern.initial_side);
    assert_eq!((placed.pattern.origin, placed.pattern.end), (deleted.pattern.origin, deleted.pattern.end));
    assert_eq!(placed.pattern.base_line, deleted.pattern.base_line);
    assert_eq!(placed.pattern.spacing, 600_000);
    let shapes = track_shapes(board);

    engine.apply_batch(&[call("board.regenerate_generators", json!({ "ids": [placed.uuid.to_string()] }))]).unwrap();
    let board = engine.design().pcb();
    assert_eq!(board.generators.iter().find(|g| g.uuid == uuid).expect("the placed pattern").pattern, placed.pattern);
    assert_eq!(track_shapes(board), shapes);
    placed
}

#[test]
fn a_placed_single_track_pattern_regenerates_to_the_same_tracks() {
    let (mut engine, deleted, uuid) =
        place_where_deleted("qa/data/pcbnew/tuning_generators_load_save.kicad_pcb", "4f22a815-3048-42b3-86fa-eb71720d35ae", "single", (0, 0));
    assert_placed_and_stable(&mut engine, &deleted, uuid, TuningMode::Single);
    assert_eq!(engine.design().pcb().generators.len(), 1);
}

#[test]
fn spacing_and_amplitude_steps_change_the_pattern_as_the_tuner_keys_do() {
    let relative = "qa/data/pcbnew/tuning_generators_load_save.kicad_pcb";
    let pattern = "4f22a815-3048-42b3-86fa-eb71720d35ae";
    let settings = |steps: (i64, i64)| {
        let (engine, _, uuid) = place_where_deleted(relative, pattern, "single", steps);
        let placed = engine.design().pcb().generators.iter().find(|g| g.uuid == uuid).expect("the placed pattern").pattern.clone();
        (placed.spacing, placed.max_amplitude)
    };
    let (spacing, amplitude) = settings((0, 0));
    assert_eq!(spacing, 600_000);
    assert_eq!(settings((2, 0)), (spacing + 100_000, amplitude), "a spacing step is 50,000");
    assert_eq!(settings((0, 3)), (spacing, amplitude + 150_000), "an amplitude step is 50,000");
    let (least_spacing, least_amplitude) = settings((-1000, -1000));
    assert!(least_spacing < spacing && least_amplitude < amplitude, "the steps down stop at the least values");
}

#[test]
fn the_length_tuning_settings_become_the_settings_of_the_placed_pattern() {
    let relative = "qa/data/pcbnew/tuning_generators_load_save.kicad_pcb";
    let pattern = "4f22a815-3048-42b3-86fa-eb71720d35ae";
    let settings = json!({ "min_amplitude": 300_000, "max_amplitude": 900_000, "spacing": 650_000, "corner_style": "chamfer", "single_sided": true });
    let (engine, _, uuid) = place_with(relative, pattern, "single", settings);
    let placed = engine.design().pcb().generators.iter().find(|g| g.uuid == uuid).expect("the placed pattern").pattern.clone();
    assert_eq!((placed.min_amplitude, placed.max_amplitude, placed.spacing), (300_000, 900_000, 650_000));
    assert!(!placed.rounded && placed.single_sided);

    let target = json!({ "override_custom_rules": true, "target_length": 77_000_000 });
    let (engine, _, uuid) = place_with(relative, pattern, "single", target);
    let placed = engine.design().pcb().generators.iter().find(|g| g.uuid == uuid).expect("the placed pattern").pattern.clone();
    assert!(placed.override_custom_rules);
    assert_eq!(placed.target_length.opt, 77_000_000);

    let mut engine = corpus_board(relative);
    let track = engine.design().pcb().tracks.iter().find_map(|t| match t { BoardTrack::Track(t) => Some(t.uuid), _ => None }).unwrap();
    let origin = engine.design().pcb().generators[0].pattern.origin;
    let mut refused = |extra: serde_json::Value| {
        let mut place = json!({ "track": track.to_string(), "at": [origin.x, origin.y], "to": [origin.x, origin.y + 500_000] });
        place.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        engine.apply_batch(&[call("board.place_tuning_pattern", place)]).is_err()
    };
    assert!(refused(json!({ "target_length": 50_000_000 })), "a target needs the override");
    assert!(refused(json!({ "min_amplitude": 900_000, "max_amplitude": 300_000 })));
}

#[test]
fn a_placed_skew_pattern_regenerates_to_the_same_tracks() {
    let (mut engine, deleted, uuid) =
        place_where_deleted("qa/data/pcbnew/drc_skew/drc_skew.kicad_pcb", "4f688789-a829-400a-a4c8-42cf20536cc6", "diff_pair_skew", (0, 0));
    let placed = assert_placed_and_stable(&mut engine, &deleted, uuid, TuningMode::DiffPairSkew);
    assert_eq!(engine.design().pcb().generators.len(), 3);
    assert_eq!(placed.pattern.last_net_name, "/net3_P");
}

const TIME_DOMAIN_PROJECT: &str = r#"{
    "net_settings": {"classes": [{"name": "Default", "tuning_profile": "Stripline"}]},
    "tuning_profiles": {"tuning_profiles_impedance_geometric": [
        {"profile_name": "Stripline", "type": 0, "target_impedance": 50.0, "enable_time_domain_tuning": true,
         "via_prop_delay": 0, "layer_entries": [
            {"signal_layer": "F.Cu", "top_reference_layer": "B.Cu", "bottom_reference_layer": "B.Cu", "width": 0, "diff_pair_gap": 0, "delay": 6000},
            {"signal_layer": "B.Cu", "top_reference_layer": "F.Cu", "bottom_reference_layer": "F.Cu", "width": 0, "diff_pair_gap": 0, "delay": 6000}],
         "via_overrides": []}
    ]}
}"#;

#[test]
fn a_time_domain_length_rule_gives_the_pattern_a_target_delay() {
    let relative = "qa/data/pcbnew/tuning_generators_load_save.kicad_pcb";
    let pattern = "4f22a815-3048-42b3-86fa-eb71720d35ae";
    let rule = "(version 1)
(rule \"delay\" (constraint length (min 1000ps) (opt 1500ps) (max 2000ps)))
";
    let engine = corpus_board_with(relative, &[("kicad_pro", TIME_DOMAIN_PROJECT), ("kicad_dru", rule)]);
    let (engine, _, uuid) = place_in(engine, pattern, "single", json!({}));
    let placed = engine.design().pcb().generators.iter().find(|g| g.uuid == uuid).expect("the placed pattern").pattern.clone();
    assert!(placed.is_time_domain);
    assert_eq!((placed.target_delay.min, placed.target_delay.opt, placed.target_delay.max), (1_000_000_000, 1_500_000_000, 2_000_000_000));

    let without_rule = corpus_board_with(relative, &[("kicad_pro", TIME_DOMAIN_PROJECT)]);
    let (engine, _, uuid) = place_in(without_rule, pattern, "single", json!({}));
    let placed = engine.design().pcb().generators.iter().find(|g| g.uuid == uuid).expect("the placed pattern").pattern.clone();
    assert!(placed.is_time_domain, "a net class with a time domain profile tunes in the time domain");
}

#[test]
fn a_pattern_edit_that_is_refused_or_taken_back_leaves_the_pattern_and_its_tracks_as_they_were() {
    let mut engine = corpus_board(ISSUE_17971);
    let before = engine.design().render(DocId::Board);
    let generator = engine.design().pcb().generators[0].clone();
    let track = engine.design().pcb().tracks[0].uuid();
    let refused = engine.apply_batch(&[call("board.move_tuning_pattern", json!({ "id": track.to_string(), "dy": 500_000 }))]);
    assert!(refused.is_err(), "a track is not a generator");
    assert_eq!(engine.design().render(DocId::Board), before, "a refused edit changes nothing");
    engine.apply_batch(&[call("board.move_tuning_pattern", json!({ "id": PATTERN, "dx": 300_000, "dy": 500_000 }))]).unwrap();
    assert_ne!(engine.design().render(DocId::Board), before);
    engine.undo().unwrap();
    assert_eq!(engine.design().render(DocId::Board), before, "taking the edit back is the cancel of KiCad's edit session");
    assert_eq!(engine.design().pcb().generators[0].members, generator.members);
    assert_eq!(engine.design().pcb().generators[0].pattern.origin, generator.pattern.origin);
}

#[test]
fn delete_items_with_tracks_removes_a_tuning_pattern_that_has_no_member_left() {
    let mut engine = corpus_board(ISSUE_17971);
    assert_eq!(engine.design().pcb().generators.len(), 1);
    engine.apply_batch(&[call("board.delete_items", json!({ "tracks": true }))]).unwrap();
    assert_eq!(engine.design().pcb().generators.len(), 1, "the members were on the board when the deletion started");
    engine.apply_batch(&[call("board.delete_items", json!({ "tracks": true }))]).unwrap();
    assert!(engine.design().pcb().generators.is_empty());
    engine.undo().unwrap();
    assert_eq!(engine.design().pcb().generators.len(), 1);
}

#[test]
fn flipping_a_tuning_pattern_mirrors_its_origin_and_flips_its_layer_and_its_members_as_kicad_does() {
    use crate::pcb::layer::F_CU;
    let mut engine = corpus_board(ISSUE_17971);
    let before = engine.design().pcb().generators[0].clone();
    let centre = V2::new(before.pattern.origin.x + 5_000_000, before.pattern.origin.y);
    engine.apply_batch(&[call("board_item.flip", json!({ "ids": [PATTERN], "direction": "left_right", "center": [centre.x, centre.y] }))]).unwrap();
    let after = &engine.design().pcb().generators[0];
    assert_eq!(after.pattern.origin, V2::new(2 * centre.x - before.pattern.origin.x, before.pattern.origin.y));
    assert_eq!((after.layer, after.pattern.end), (F_CU, before.pattern.end), "the layer flips; the end point stays, as in PCB_GENERATOR::Flip");
    let tracks = engine.design().pcb().tracks.iter().filter_map(|track| match track {
        BoardTrack::Track(track) if before.members.contains(&track.uuid) => Some(track),
        _ => None,
    });
    assert!(tracks.clone().count() > 0 && tracks.into_iter().all(|track| track.layer == F_CU), "the members flip with the generator");
}
