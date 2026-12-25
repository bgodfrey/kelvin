use serde_json::{Value, json};

use super::Engine;
use super::pcb_tests::board;

fn segment(id: u32, y: f64, layer: &str) -> String {
    format!("(segment (start 0 {y}) (end 10 {y}) (width 0.25) (layer \"{layer}\") (uuid \"eeeeeeee-0000-4000-8000-{id:012}\"))")
}

fn id(id: u32) -> String {
    format!("eeeeeeee-0000-4000-8000-{id:012}")
}

fn select(engine: &Engine, args: Value) -> Value {
    engine.query("board.select_point", &args).unwrap()
}

#[test]
fn a_hidden_layer_takes_its_items_out_of_the_click() {
    let engine = board("point-hidden", &[segment(1, 0.0, "F.Cu"), segment(2, 0.1, "B.Cu"), segment(3, 4.0, "F.Cu")].concat());
    let both = select(&engine, json!({ "point": [5_000_000, 50_000], "pixel": 10_000.0, "layer": "B.Cu" }));
    assert_eq!(both["ids"], json!([id(2)]), "the active layer comes first and wins");
    let hidden = select(&engine, json!({ "point": [5_000_000, 50_000], "pixel": 10_000.0, "layer": "B.Cu", "hidden_layers": ["B.Cu"] }));
    assert_eq!(hidden["ids"], json!([id(1)]), "with B.Cu hidden the click falls to F.Cu");
    let nothing = select(&engine, json!({ "point": [5_000_000, 4_000_000], "pixel": 10_000.0, "hidden_layers": ["F.Cu"] }));
    assert_eq!(nothing["ids"], json!([]));
    let refused = engine.query("board.select_point", &json!({ "point": [0, 0], "pixel": 10_000.0, "hidden_layers": ["Nope"] }));
    assert!(refused.is_err(), "a name that is no layer is refused");
}

#[test]
#[ignore = "release: carries a pick cache over two corpus boards through many edits; costly, release-tier"]
fn a_pick_cache_carried_over_deletes_undos_and_moves_equals_a_fresh_one_after_each_edit() {
    use std::sync::Arc;

    use crate::geom::V2;
    use crate::pcb::board::Board;
    use crate::pcb::expr::item::ItemId;
    use crate::pcb::item::Drawing;

    use super::PickGeometry;
    use super::pcb_item::move_footprint;

    let filled = |geometry: &PickGeometry, board: &Board| {
        geometry.fill(board, || true);
        geometry.warm(board, &(0..board.footprints.len() as u32).map(ItemId::Footprint).collect::<Vec<_>>(), 2_000.0);
        let texts: Vec<ItemId> = (0..board.drawings.len() as u32).map(ItemId::Drawing).chain((0..board.zones.len() as u32).map(ItemId::Zone)).collect();
        geometry.warm(board, &texts, 2_000.0);
    };
    for name in ["pic_programmer", "video"] {
        let file = std::path::PathBuf::from(std::env::var("KELVIN_REF").expect("KELVIN_REF is set in .cargo/config.toml")).join(format!("kicad/demos/{name}/{name}.kicad_pcb"));
        let start = crate::pcb::parse_board(&std::fs::read_to_string(file).unwrap()).unwrap();
        let largest = (0..start.footprints.len()).max_by_key(|&f| start.footprints[f].pads.len()).unwrap();
        let other = (largest + 1) % start.footprints.len();
        let mut steps: Vec<(&str, Board)> = Vec::new();
        let mut board = start.clone();
        let deleted = board.footprints.remove(largest);
        steps.push(("delete of a footprint", board.clone()));
        board.footprints.insert(largest, deleted);
        steps.push(("undo of the delete", board.clone()));
        move_footprint(&mut board.footprints[other], V2::new(1_270_000, -2_540_000));
        steps.push(("move of another footprint", board.clone()));
        board.footprints.remove(0);
        steps.push(("delete of the first footprint", board.clone()));
        if let Some(text) = board.drawings.iter().position(|drawing| matches!(drawing, Drawing::Text(_))) {
            let removed = board.drawings.remove(text);
            steps.push(("delete of a text", board.clone()));
            board.drawings.insert(text, removed);
            steps.push(("undo of the text delete", board.clone()));
        }
        if !board.zones.is_empty() {
            let removed = board.zones.remove(0);
            steps.push(("delete of a zone", board.clone()));
            board.zones.push(removed.into());
            steps.push(("the zone added at the end", board.clone()));
        }
        let mut geometry = Arc::new(PickGeometry::new(&start));
        filled(&geometry, &start);
        let mut before = start;
        for (step, after) in steps {
            let carried = PickGeometry::carried(geometry, &before, &after);
            let footprints: Vec<ItemId> = (0..after.footprints.len() as u32).map(ItemId::Footprint).collect();
            assert!(carried.cold(&after, &footprints, 2_000.0).len() <= 1, "{name}: {step} keeps the footprints that it does not change");
            assert_eq!(carried.wrong_entries(&after), Vec::<String>::new(), "{name}: {step}: what the carry keeps");
            let fresh = PickGeometry::new(&after);
            filled(&carried, &after);
            filled(&fresh, &after);
            assert_eq!(carried.differing_content(&fresh), Vec::<String>::new(), "{name}: {step}");
            assert_eq!(carried.wrong_entries(&after), Vec::<String>::new(), "{name}: {step}: after a fill");
            geometry = Arc::new(carried);
            before = after;
        }
    }
}
