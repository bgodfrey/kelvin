use serde_json::json;

use crate::pcb::track::BoardTrack;

use super::pcb_tests::{board, call};

const START: &str = "dddddddd-0000-4000-8000-000000000101";
const MIDDLE: &str = "dddddddd-0000-4000-8000-000000000102";
const BRANCH: &str = "dddddddd-0000-4000-8000-000000000103";
const OTHER: &str = "dddddddd-0000-4000-8000-000000000104";
const FIRST: &str = "dddddddd-0000-4000-8000-000000000001";
const SECOND: &str = "dddddddd-0000-4000-8000-000000000002";

fn part(id: &str, number: u8, x: i32) -> String {
    format!(
        "(footprint \"R\" (layer \"F.Cu\") (uuid \"{id}\") (at {x} 10) \
         (property \"Reference\" \"R{number}\" (at 0 -2 0) (layer \"F.Fab\") (uuid \"dddddddd-0000-4000-8000-0000000009{number:02}\") (effects (font (size 1 1) (thickness 0.15)))) \
         (property \"Value\" \"1k\" (at 0 2 0) (layer \"F.Fab\") (uuid \"dddddddd-0000-4000-8000-0000000019{number:02}\") (effects (font (size 1 1) (thickness 0.15)))) \
         (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net \"N1\") (uuid \"dddddddd-0000-4000-8000-0000000{number:02}200\")))"
    )
}

fn segment(id: &str, from: (i32, i32), to: (i32, i32), net: &str) -> String {
    format!("(segment (start {} {}) (end {} {}) (width 0.25) (layer \"F.Cu\") (net \"{net}\") (uuid \"{id}\"))", from.0, from.1, to.0, to.1)
}

fn routed() -> super::Engine {
    let text = [
        part(FIRST, 1, 10),
        part(SECOND, 2, 30),
        segment(START, (10, 10), (20, 10), "N1"),
        segment(MIDDLE, (20, 10), (30, 10), "N1"),
        segment(BRANCH, (20, 10), (20, 20), "N1"),
        segment(OTHER, (40, 40), (50, 40), "N2"),
    ]
    .join("\n");
    board("unroute", &text)
}

fn left(engine: &super::Engine) -> Vec<String> {
    let mut ids: Vec<String> = engine
        .design()
        .pcb()
        .tracks
        .iter()
        .map(|track| match track {
            BoardTrack::Track(track) => track.uuid.to_string(),
            BoardTrack::Via(via) => via.uuid.to_string(),
        })
        .collect();
    ids.sort();
    ids
}

#[test]
fn unroute_selected_cases() {
    let cases: [(&str, fn()); 2] = [("unroute_selected_deletes_the_copper_from_the_pads_of_a_footprint_up_to_the_next_pad_and_leaves_other_nets_alone", || {
                let mut engine = routed();
                assert_eq!(left(&engine).len(), 4);
                engine.apply_batch(&[call("board.unroute_selected", json!({ "ids": [FIRST] }))]).unwrap();
                assert_eq!(left(&engine), [OTHER], "the three segments of the net are gone and the other net stays");
                engine.undo().unwrap();
                assert_eq!(left(&engine).len(), 4);
                        }),
        ("unroute_selected_of_a_track_deletes_it_and_the_tracks_that_it_leads_to_as_far_as_a_pad", || {
                let mut engine = routed();
                engine.apply_batch(&[call("board.unroute_selected", json!({ "ids": [BRANCH] }))]).unwrap();
                assert_eq!(left(&engine), [OTHER]);
                        }),
    ];
    crate::test_ref::run_cases(&cases);
}


#[test]
fn unroute_segment_deletes_only_the_selected_segment_and_names_the_touching_ones_it_leaves() {
    let mut engine = routed();
    let remainder = engine.query("board.unroute_segment_remainder", &json!({ "ids": [MIDDLE] })).unwrap();
    let mut kept: Vec<&str> = remainder["ids"].as_array().unwrap().iter().map(|id| id.as_str().unwrap()).collect();
    kept.sort();
    assert_eq!(kept, [START, BRANCH], "the segments that touch the deleted one");
    engine.apply_batch(&[call("board.unroute_segment", json!({ "ids": [MIDDLE] }))]).unwrap();
    assert_eq!(left(&engine), [START, BRANCH, OTHER]);
    engine.undo().unwrap();
    assert_eq!(left(&engine).len(), 4);
}
