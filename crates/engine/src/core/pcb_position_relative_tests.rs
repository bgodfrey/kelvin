use serde_json::json;

use super::design::DocId;
use super::pcb_tests::{FOOTPRINT, board, call, footprint};

const LINE: &str = "dddddddd-0000-4000-8000-000000000301";

fn line(x: f64, y: f64) -> String {
    format!("(gr_line (start {x} {y}) (end {} {y}) (layer \"F.SilkS\") (stroke (width 0.2) (type default)) (uuid \"{LINE}\"))", x + 5.0)
}

#[test]
fn position_relative_puts_the_top_left_footprint_at_the_reference_plus_the_offset_and_moves_the_other_items_with_it() {
    let items = [footprint(""), line(20.0, 30.0)].join("\n");
    let mut engine = board("position-relative", &items);
    let before = engine.design().render(DocId::Board);
    let position_of = |engine: &super::Engine| {
        let board = engine.design().pcb();
        let footprint = board.footprints[0].pos;
        let line = board.drawings.iter().find_map(|drawing| match drawing {
            crate::pcb::item::Drawing::Shape(shape) => Some(shape.base.start),
            _ => None,
        });
        (footprint, line.unwrap())
    };
    engine
        .apply_batch(&[call("board_item.position_relative", json!({ "ids": [FOOTPRINT, LINE], "reference": "point", "reference_x": 50_000_000, "reference_y": 60_000_000, "dx": 1_000_000, "dy": 2_000_000 }))])
        .unwrap();
    let (footprint, line) = position_of(&engine);
    assert_eq!((footprint.x, footprint.y), (51_000_000, 62_000_000), "the footprint is the anchor");
    assert_eq!((line.x, line.y), (61_000_000, 82_000_000), "the line moves by the same amount");
    engine.undo().unwrap();
    assert_eq!(engine.design().render(DocId::Board), before, "one undo step");

    engine.apply_batch(&[call("board_item.position_relative", json!({ "ids": [FOOTPRINT], "reference": "item", "reference_item": LINE, "dx": 0, "dy": 0 }))]).unwrap();
    assert_eq!(position_of(&engine).0, position_of(&engine).1, "the footprint lies on the reference item");
    engine.undo().unwrap();

    engine.apply_batch(&[call("board_item.position_relative", json!({ "ids": [LINE], "dx": 1_000_000, "dy": 1_000_000 }))]).unwrap();
    assert_eq!((position_of(&engine).1.x, position_of(&engine).1.y), (1_000_000, 1_000_000), "the grid origin is the default reference");
    assert!(engine.apply_batch(&[call("board_item.position_relative", json!({ "ids": [FOOTPRINT], "reference": "item" }))]).is_err(), "the reference item is required");
}
