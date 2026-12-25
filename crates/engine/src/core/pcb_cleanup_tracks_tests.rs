use serde_json::{Value, json};

use super::Engine;
use super::design::DocId;
use super::pcb_tests::{board, call, footprint};

fn uuid(n: u32) -> String {
    format!("dddddddd-0000-4000-8000-{n:012}")
}

fn segment(n: u32, (x1, y1): (f64, f64), (x2, y2): (f64, f64), net: &str) -> String {
    format!("(segment (start {x1} {y1}) (end {x2} {y2}) (width 0.25) (layer \"F.Cu\") (net \"{net}\") (uuid \"{}\"))", uuid(n))
}

fn via(n: u32, (x, y): (f64, f64)) -> String {
    format!("(via (at {x} {y}) (size 0.8) (drill 0.4) (layers \"F.Cu\" \"B.Cu\") (net \"N1\") (uuid \"{}\"))", uuid(n))
}

fn clean(engine: &mut Engine, args: Value) -> Vec<String> {
    let applied = engine.apply_batch(&[call("board.cleanup_tracks_and_vias", args)]).unwrap();
    applied.output[0]["report"].as_array().unwrap().iter().map(|row| row["message"].as_str().unwrap().to_string()).collect()
}

fn track_count(engine: &Engine) -> usize {
    engine.design().pcb().tracks.len()
}

#[test]
fn cleanup_tracks_removes_duplicates_and_zero_length_tracks_and_merges_collinear_segments_in_one_undo_step() {
    let items = [
        segment(1, (0.0, 0.0), (5.0, 0.0), "N1"),
        segment(2, (5.0, 0.0), (10.0, 0.0), "N1"),
        segment(3, (10.0, 0.0), (10.0, 5.0), "N1"),
        segment(4, (0.0, 10.0), (5.0, 10.0), "N1"),
        segment(5, (5.0, 10.0), (0.0, 10.0), "N1"),
        segment(6, (20.0, 0.0), (20.0, 0.0), "N1"),
        via(7, (30.0, 0.0)),
        via(8, (30.0, 0.0)),
    ]
    .join("\n");
    let mut engine = board("cleanup-tracks", &items);
    let before = engine.design().render(DocId::Board);
    assert_eq!(clean(&mut engine, json!({ "dry_run": true })), ["Remove duplicate track"], "KiCad removes duplicate segments without any option");
    let options = json!({ "redundant_vias": true, "merge_collinear": true });
    let mut dry = options.clone();
    dry["dry_run"] = json!(true);
    let messages = clean(&mut engine, dry);
    assert_eq!(messages, ["Remove duplicate track", "Remove zero-length track", "Remove redundant via", "Merge co-linear tracks"]);
    assert_eq!(engine.design().render(DocId::Board), before, "a dry run changes nothing");

    assert_eq!(clean(&mut engine, options), messages);
    assert_eq!(track_count(&engine), 4, "the second of two collinear segments, a duplicate, a null track and a via are gone");
    let merged = engine.design().pcb().tracks.iter().find_map(|track| match track {
        crate::pcb::track::BoardTrack::Track(track) if track.uuid.to_string() == uuid(1) => Some((track.start, track.end)),
        _ => None,
    });
    assert_eq!(merged, Some((crate::geom::V2::new(0, 0), crate::geom::V2::new(10_000_000, 0))));
    engine.undo().unwrap();
    assert_eq!(engine.design().render(DocId::Board), before, "one undo step");
}

#[test]
fn cleanup_tracks_removes_dangling_tracks_until_none_is_left_and_keeps_locked_and_filtered_items() {
    let pad = "(pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net \"N1\") (uuid \"cccccccc-0000-4000-8000-000000000002\"))";
    let items = [
        footprint(pad),
        segment(1, (10.0, 10.0), (15.0, 10.0), "N1"),
        segment(2, (15.0, 10.0), (15.0, 15.0), "N1"),
        segment(3, (15.0, 10.0), (20.0, 10.0), "N1"),
    ]
    .join("\n");
    let mut engine = board("cleanup-dangling", &items);
    let before = engine.design().render(DocId::Board);
    let dry = clean(&mut engine, json!({ "dangling_tracks": true, "dry_run": true }));
    assert_eq!(dry, ["Remove track not connected at both ends"; 3], "a dry run sees the tracks that its own marks leave dangling, as the real run does");
    assert_eq!(clean(&mut engine, json!({ "dangling_tracks": true, "layer": "B.Cu" })).len(), 0, "the layer filter keeps the tracks on F.Cu");
    assert_eq!(clean(&mut engine, json!({ "dangling_tracks": true, "selected_only": true, "selection": [uuid(3)] })).len(), 1);
    engine.undo().unwrap();
    assert_eq!(clean(&mut engine, json!({ "dangling_tracks": true })).len(), 3);
    assert_eq!(track_count(&engine), 0);
    engine.undo().unwrap();
    assert_eq!(engine.design().render(DocId::Board), before);
    assert!(engine.apply_batch(&[call("board.cleanup_tracks_and_vias", json!({ "net": "NoSuchNet" }))]).is_err());
}

#[test]
fn cleanup_tracks_refills_the_zones_before_and_after_only_when_asked_and_not_on_a_dry_run() {
    let pad = "(pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net \"N1\") (uuid \"cccccccc-0000-4000-8000-000000000002\"))";
    let zone = "(zone (net \"N1\") (layer \"F.Cu\") (uuid \"eeeeeeee-0000-4000-8000-000000000001\") (hatch edge 0.5) (connect_pads (clearance 0.3)) (min_thickness 0.25) (fill yes (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon (pts (xy 5 5) (xy 25 5) (xy 25 25) (xy 5 25))))";
    let items = [footprint(pad), segment(1, (30.0, 30.0), (30.0, 30.0), "N1"), zone.to_owned()].join("\n");
    let filled = |engine: &Engine| engine.design().pcb().zones.iter().any(|zone| !zone.fills.is_empty());
    let fresh = |name: &str| board(name, &items);
    let mut dry = fresh("cleanup-refill-dry");
    clean(&mut dry, json!({ "merge_collinear": true, "refill_zones": true, "dry_run": true }));
    assert!(!filled(&dry), "a dry run fills nothing");
    let mut plain = fresh("cleanup-refill-off");
    let rows = clean(&mut plain, json!({ "merge_collinear": true }));
    assert_eq!(rows.len(), 1);
    assert!(!filled(&plain) && track_count(&plain) == 0, "without the option the zones stay as they are");
    let mut refilled = fresh("cleanup-refill-on");
    clean(&mut refilled, json!({ "merge_collinear": true, "refill_zones": true }));
    assert!(filled(&refilled) && track_count(&refilled) == 0, "with the option the zones are filled");
    refilled.undo().unwrap();
    assert!(!filled(&refilled) && track_count(&refilled) == 1, "the fills and the cleanup are one undo step");
}

#[test]
#[ignore = "release: loops KiCad QA corpus boards/expectations for the tracks cleaner"]
fn the_tracks_cleaner_finds_the_items_that_kicads_regression_test_expects() {
    let Ok(reference) = std::env::var("KELVIN_REF") else { return };
    let corpus = std::path::Path::new(&reference).join("kicad/qa/data/pcbnew");
    const CASES: [(&str, [bool; 6], usize); 6] = [
        ("issue2904", [false, false, false, true, false, false], 9),
        ("issue5093", [false, false, false, false, true, false], 117),
        ("issue7004", [false, true, false, false, false, true], 25),
        ("issue8883", [true, true, true, true, false, true], 81),
        ("issue10916", [false, false, true, false, false, false], 0),
        ("issue19574", [false, false, true, false, false, false], 2),
    ];
    let mut found = Vec::new();
    for (name, [shorts, vias, tracks, dangling, in_pads, dangling_vias], expected) in CASES {
        let relative = format!("qa/data/pcbnew/{name}.kicad_pcb");
        if !corpus.join(format!("{name}.kicad_pcb")).is_file() {
            continue;
        }
        let project = std::fs::read_to_string(corpus.join(format!("{name}.kicad_pro"))).ok();
        let companions: Vec<(&str, &str)> = project.iter().map(|text| ("kicad_pro", text.as_str())).collect();
        let mut engine = super::pcb_connectivity_tests::corpus_board_with(&relative, &companions);
        engine.apply_batch(&[call("zone.fill", json!({}))]).unwrap();
        let args = json!({
            "remove_shorting": shorts, "redundant_vias": vias, "merge_collinear": tracks,
            "dangling_tracks": dangling, "tracks_in_pads": in_pads, "dangling_vias": dangling_vias, "dry_run": true,
        });
        let dry = clean(&mut engine, args.clone()).len();
        let again = clean(&mut engine, args).len();
        found.push((name, dry, again, expected));
    }
    assert_eq!(found.len(), CASES.len(), "every board of the regression test is in the corpus");
    let wrong: Vec<String> = found
        .iter()
        .filter(|(_, dry, again, expected)| (dry, again) != (expected, expected))
        .map(|(name, dry, again, expected)| format!("{name}: expected {expected}, found {dry} and {again}"))
        .collect();
    assert!(wrong.is_empty(), "KiCad's FailedToCleanRegressionTests: {wrong:?}");
}
