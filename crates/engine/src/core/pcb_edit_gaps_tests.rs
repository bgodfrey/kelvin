use serde_json::json;

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::track::BoardTrack;

use super::CommandError;
use super::pcb_tests::{FOOTPRINT, PAD, board, call, footprint};

const SEGMENT: &str = "eeeeeeee-0000-4000-8000-000000000101";
const SEGMENT2: &str = "eeeeeeee-0000-4000-8000-000000000102";
const GENERATOR: &str = "12121212-0000-4000-8000-000000000301";

fn segment(id: &str, start: f64, end: f64, y: f64) -> String {
    format!("(segment (start {start} {y}) (end {end} {y}) (width 0.25) (layer \"F.Cu\") (uuid \"{id}\"))")
}

fn segment_track(engine: &super::Engine, id: &str) -> (V2, V2) {
    let id = Kiid::parse(id).unwrap();
    engine.design().pcb().tracks.iter().find_map(|track| match track {
        BoardTrack::Track(track) if track.uuid == id => Some((track.start, track.end)),
        _ => None,
    }).expect("the segment")
}

#[test]
fn move_exact_moves_one_straight_segment() {
    let mut engine = board("edit-gaps-segment", &segment(SEGMENT, 10.0, 15.0, 10.0));
    engine.apply_batch(&[call("board_item.move_exact", json!({ "ids": [SEGMENT], "dx": 1_000_000 }))]).unwrap();
    assert_eq!(segment_track(&engine, SEGMENT), (V2::new(11_000_000, 10_000_000), V2::new(16_000_000, 10_000_000)), "start and end both moved 1 mm");
}

#[test]
fn move_exact_moves_a_footprint_with_a_tuning_pattern() {
    let generated = format!("(generated (uuid \"{GENERATOR}\") (type tuning_pattern) (layer \"F.Cu\") (members \"{SEGMENT2}\"))");
    let text = format!("{}{}{}", footprint(""), segment(SEGMENT2, 20.0, 25.0, 20.0), generated);
    let mut engine = board("edit-gaps-tuning", &text);
    let origin = engine.design().pcb().generators[0].pattern.origin;
    engine.apply_batch(&[call("board_item.move_exact", json!({ "ids": [GENERATOR, FOOTPRINT], "dx": 1_000_000 }))]).unwrap();
    assert_eq!(segment_track(&engine, SEGMENT2), (V2::new(21_000_000, 20_000_000), V2::new(26_000_000, 20_000_000)), "the pattern tracks moved");
    assert_eq!(engine.design().pcb().generators[0].pattern.origin, origin + V2::new(1_000_000, 0), "the pattern moved");
    assert_eq!(engine.design().pcb().footprints[0].pos, V2::new(11_000_000, 10_000_000), "the footprint moved");
}

#[test]
fn a_repeated_pad_id_moves_the_pad_once() {
    let pad = format!("(pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (uuid \"{PAD}\"))");
    let mut engine = board("edit-gaps-pad-move", &footprint(&pad));
    let before = engine.design().pcb().footprints[0].pads[0].pos;
    engine.apply_batch(&[call("item.move", json!({ "ids": [PAD, PAD], "dx": 100_000 }))]).unwrap();
    assert_eq!(engine.design().pcb().footprints[0].pads[0].pos, before + V2::new(100_000, 0), "moved 0.1 mm exactly, not twice");
}

#[test]
fn deleting_a_pad_alone_is_refused_with_the_reason() {
    let pad = format!("(pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (uuid \"{PAD}\"))");
    let mut engine = board("edit-gaps-pad-delete", &footprint(&pad));
    let refused = engine.apply_batch(&[call("item.delete", json!({ "ids": [PAD] }))]).unwrap_err();
    assert!(matches!(refused.error, CommandError::Refused(_)), "{refused:?}");
    let message = format!("{:?}", refused.error);
    assert!(message.contains(PAD) && message.contains("A pad is not deleted by itself"), "{message}");
    assert_eq!(engine.design().pcb().footprints[0].pads.len(), 1, "the pad stays");
}
