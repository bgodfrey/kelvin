use serde_json::{Value, json};

use crate::core::Engine;
use crate::core::pcb_tests::{PAD, board, footprint};

const STALE: &str = "cccccccc-0000-4000-8000-0000000000ff";

fn engine_with_pad(name: &str, layers: &str) -> Engine {
    let pad = format!("(pad \"1\" smd rect (at -1 0) (size 1 1) (layers {layers}) (solder_mask_margin 0.05) (uuid \"{PAD}\"))");
    board(name, &footprint(&pad))
}

fn polygon(engine: &Engine, args: Value) -> Value {
    engine.query("pad.polygon", &args).unwrap()["pads"][0].clone()
}

fn corners(pad: &Value) -> Vec<(i64, i64)> {
    let mut points: Vec<(i64, i64)> = pad["outline"].as_array().unwrap().iter().map(|point| (point[0].as_i64().unwrap(), point[1].as_i64().unwrap())).collect();
    points.sort_unstable();
    points
}

const SQUARE: [(i64, i64); 4] = [(8_500_000, 9_500_000), (8_500_000, 10_500_000), (9_500_000, 9_500_000), (9_500_000, 10_500_000)];

#[test]
fn a_stale_id_is_listed_as_missing_and_keeps_the_other_boxes() {
    let engine = engine_with_pad("reads-stale", "\"F.Cu\"");
    let reply = engine.query("item.bounding_box", &json!({ "ids": [STALE, PAD] })).unwrap();
    assert_eq!(reply["missing"], json!([STALE]));
    assert_eq!(reply["items"], json!([{ "id": PAD, "x": 8_500_000, "y": 9_500_000, "width": 1_000_000, "height": 1_000_000 }]));
}

#[test]
fn a_mask_layer_gives_the_pad_shape_without_the_mask_margin() {
    let engine = engine_with_pad("reads-mask", "\"F.Cu\" \"F.Mask\"");
    let mask = polygon(&engine, json!({ "ids": [PAD], "layer": "F.Mask" }));
    assert_eq!(corners(&mask), SQUARE);
    assert_eq!(mask["on_layer"], true);
    assert_eq!(mask["outline_count"], 1);
}

#[test]
fn a_back_pad_answers_on_its_own_side_and_says_when_it_is_off_the_asked_layer() {
    let engine = engine_with_pad("reads-back", "\"B.Cu\"");
    let own = polygon(&engine, json!({ "ids": [PAD] }));
    assert_eq!((own["layer"].as_str(), own["on_layer"].as_bool()), (Some("B.Cu"), Some(true)));
    let front = polygon(&engine, json!({ "ids": [PAD], "layer": "F.Cu" }));
    assert_eq!((front["layer"].as_str(), front["on_layer"].as_bool()), (Some("F.Cu"), Some(false)));
    assert_eq!(corners(&front), SQUARE);
}

#[test]
fn a_millimetre_size_is_refused_and_kicads_smallest_size_is_not() {
    let engine = Engine::empty();
    let refused = engine.query("text.extents", &json!({ "text": "R1", "size": [1, 1] })).unwrap_err().to_string();
    assert!(refused.contains("nanometres"), "{refused}");
    assert!(engine.query("text.extents", &json!({ "text": "R1", "size": [1000, 999] })).is_err());
    assert!(engine.query("text.extents", &json!({ "text": "R1", "size": [1000, 1000] })).is_ok());
}

#[test]
fn a_missing_font_is_not_reported_as_the_font_that_measured() {
    let engine = Engine::empty();
    let font = |name: &str| {
        let reply = engine.query("text.extents", &json!({ "text": "R1", "font": name })).unwrap();
        (reply["font"].as_str().unwrap().to_string(), reply["font_substituted"].as_bool().unwrap())
    };
    assert_eq!(font(""), ("KiCad Font".to_string(), false));
    let (measured, substituted) = font("NoSuchFont 7c1");
    assert!(substituted && measured != "NoSuchFont 7c1", "{measured} {substituted}");
}
