use serde_json::json;

use crate::core::Engine;
use crate::core::pcb_tests::{PAD, board, footprint};

const STALE: &str = "cccccccc-0000-4000-8000-0000000000ff";

fn engine_with_pad(name: &str, layers: &str) -> Engine {
    let pad = format!("(pad \"1\" smd rect (at -1 0) (size 1 1) (layers {layers}) (solder_mask_margin 0.05) (uuid \"{PAD}\"))");
    board(name, &footprint(&pad))
}

#[test]
fn a_stale_id_is_listed_as_missing_and_keeps_the_other_boxes() {
    let engine = engine_with_pad("reads-stale", "\"F.Cu\"");
    let reply = engine.query("item.bounding_box", &json!({ "ids": [STALE, PAD] })).unwrap();
    assert_eq!(reply["missing"], json!([STALE]));
    assert_eq!(reply["items"], json!([{ "id": PAD, "x": 8_500_000, "y": 9_500_000, "width": 1_000_000, "height": 1_000_000 }]));
}
