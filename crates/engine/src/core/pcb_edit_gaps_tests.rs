use serde_json::json;

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::track::BoardTrack;

use super::CommandError;
use super::pcb_tests::{FOOTPRINT, PAD, board, call, footprint, line, line_id};

const SEGMENT: &str = "eeeeeeee-0000-4000-8000-000000000101";
const SEGMENT2: &str = "eeeeeeee-0000-4000-8000-000000000102";
const IMAGE: &str = "ffffffff-0000-4000-8000-000000000201";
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

fn image_text() -> String {
    let png = super::pcb_image_tests::png_header(100, 50);
    format!("(image (at 20 20) (layer \"F.SilkS\") (data \"{}\") (uuid \"{IMAGE}\"))", crate::sch::items::base64_encode(&png))
}

#[test]
fn move_exact_moves_one_straight_segment() {
    let mut engine = board("edit-gaps-segment", &segment(SEGMENT, 10.0, 15.0, 10.0));
    engine.apply_batch(&[call("board_item.move_exact", json!({ "ids": [SEGMENT], "dx": 1_000_000 }))]).unwrap();
    assert_eq!(segment_track(&engine, SEGMENT), (V2::new(11_000_000, 10_000_000), V2::new(16_000_000, 10_000_000)), "start and end both moved 1 mm");
}

#[test]
fn a_circular_array_of_a_straight_segment_makes_the_copies() {
    let mut engine = board("edit-gaps-array", &segment(SEGMENT, 10.0, 15.0, 10.0));
    engine.apply_batch(&[call("board_item.create_array", json!({ "ids": [SEGMENT], "kind": "circular", "centre": [0, 0], "count": 4 }))]).unwrap();
    let starts: Vec<V2> = engine.design().pcb().tracks.iter().filter_map(|track| match track {
        BoardTrack::Track(track) => Some(track.start),
        BoardTrack::Via(_) => None,
    }).collect();
    assert_eq!(starts.len(), 4, "{starts:?}");
    let mut distinct = starts.clone();
    distinct.sort_by_key(|at| (at.x, at.y));
    distinct.dedup();
    assert_eq!(distinct.len(), 4, "{starts:?}");
}

#[test]
fn position_relative_accepts_a_straight_segment_as_reference() {
    let mut engine = board("edit-gaps-posrel", &format!("{}{}", footprint(""), segment(SEGMENT, 10.0, 15.0, 10.0)));
    engine.apply_batch(&[call("board_item.position_relative", json!({ "ids": [FOOTPRINT], "reference": "item", "reference_item": SEGMENT, "dx": 1_000_000, "dy": 0 }))]).unwrap();
    assert_eq!(engine.design().pcb().footprints[0].pos, V2::new(11_000_000, 10_000_000), "the footprint sits 1 mm right of the segment start");
}

#[test]
fn swap_still_refuses_straight_tracks() {
    let text = format!("{}{}", segment(SEGMENT, 10.0, 15.0, 10.0), segment(SEGMENT2, 20.0, 25.0, 20.0));
    let mut engine = board("edit-gaps-swap", &text);
    assert!(engine.apply_batch(&[call("board_item.swap", json!({ "ids": [SEGMENT, SEGMENT2] }))]).is_err(), "two straight tracks leave nothing to swap");
    assert_eq!(segment_track(&engine, SEGMENT).0, V2::new(10_000_000, 10_000_000), "unchanged");
    assert_eq!(segment_track(&engine, SEGMENT2).0, V2::new(20_000_000, 20_000_000), "unchanged");
}

#[test]
fn move_exact_moves_a_footprint_with_a_reference_image() {
    let text = format!("{}{}{}", footprint(""), image_text(), line(1, 0.0, 2.0, 0.0));
    let mut engine = board("edit-gaps-image", &text);
    let ids = json!([FOOTPRINT, IMAGE, line_id(1)]);
    engine.apply_batch(&[call("board_item.align", json!({ "ids": ids, "edge": "left" }))]).unwrap();
    engine.undo().unwrap();
    engine.apply_batch(&[call("board_item.distribute", json!({ "ids": ids, "axis": "horizontal", "spacing": "centers" }))]).unwrap();
    engine.undo().unwrap();
    let image_at = |engine: &super::Engine| engine.design().pcb().drawings.iter().find_map(|drawing| match drawing {
        crate::pcb::item::Drawing::ReferenceImage(image) if image.uuid == Kiid::parse(IMAGE).unwrap() => Some(image.pos),
        _ => None,
    });
    assert_eq!(image_at(&engine), Some(V2::new(20_000_000, 20_000_000)));
    engine.apply_batch(&[call("board_item.move_exact", json!({ "ids": ids, "dx": 1_000_000 }))]).unwrap();
    assert_eq!(image_at(&engine), Some(V2::new(21_000_000, 20_000_000)), "the image moved with the selection");
    assert_eq!(engine.design().pcb().footprints[0].pos, V2::new(11_000_000, 10_000_000), "the footprint moved with the selection");
}

#[test]
fn the_box_of_a_reference_image_is_its_bitmap_about_its_position() {
    use crate::geom::box2::Box2I;
    use crate::geom::V2L;
    use crate::pcb::board::Board;
    use crate::pcb::image::ReferenceImage;
    use crate::pcb::item::Drawing;
    use crate::pcb::item_bbox::drawing_bbox;
    use crate::pcb::layer::F_CU;

    let png = super::pcb_image_tests::png_header(100, 50);
    assert_eq!(crate::drawing_sheet::PngHeader::read(&png), Some(crate::drawing_sheet::PngHeader { width: 100, height: 50, ppi: 300, legacy_ppi: 300 }), "the fixture PNG is 100 by 50 at 300 ppi");
    let image = ReferenceImage { pos: V2::new(10_000_000, 20_000_000), layer: F_CU, scale: 1.0, locked: false, data: crate::sch::items::base64_encode(&png), uuid: Kiid::parse(IMAGE).unwrap(), transform_origin_offset: V2::default() };
    let bbox = drawing_bbox(&Board::default(), None, &Drawing::ReferenceImage(image)).expect("an image has a box");
    assert_eq!(bbox, Box2I::new(V2::new(5_766_667, 17_883_333), V2L::new(8_466_666, 4_233_334)), "100 by 50 pixels at 300 ppi, half sizes 4233333 and 2116667");
    assert_eq!(bbox.centre(), V2::new(10_000_000, 20_000_000));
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
