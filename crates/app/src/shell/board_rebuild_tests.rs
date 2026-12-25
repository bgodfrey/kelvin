use std::sync::Arc;

use kelvin_engine::core::Call;
use serde_json::json;

use super::{BOARD, State};

pub(super) fn board(in_background: bool) -> State {
    let mut s = crate::test_ref::pic_board();
    s.await_connected();
    if in_background {
        s.waker = Some(Arc::new(|| {}));
        s.first_frame = true;
    }
    s
}

fn drawn(s: &mut State) -> (Vec<u64>, usize, usize) {
    let scene = &mut s.canvases[BOARD].scene;
    s.pcb.as_mut().unwrap().drawn_digest(scene)
}

#[test]
fn a_selected_footprint_deleted_while_a_rebuild_runs_is_described_from_the_shown_board_without_a_panic() {
    let mut s = board(true);
    let (largest, id) = {
        let board = s.engine.as_ref().unwrap().design().pcb();
        let f = (0..board.footprints.len()).max_by_key(|&f| board.footprints[f].pads.len()).unwrap();
        (f, board.footprints[f].uuid)
    };
    s.set_selection(std::collections::HashSet::from([id]));
    s.engine_apply(Call { command: "board_item.rotate".into(), args: json!({ "ids": [id.to_string()] }) }).unwrap();
    assert!(s.rebuilding.is_some() && s.pcb.is_some(), "the rotate keeps the shown board while it rebuilds");
    s.engine_apply(Call { command: "item.delete".into(), args: json!({ "ids": [id.to_string()] }) }).unwrap();
    assert!(s.board_waiting.is_some(), "the delete waits beside the running rebuild");
    assert!(s.engine.as_ref().unwrap().design().pcb().footprints.iter().all(|f| f.uuid != id));
    assert!(largest < s.engine.as_ref().unwrap().design().pcb().footprints.len());
    let (lo, hi) = s.pcb.as_ref().unwrap().footprint_box(largest, false).unwrap();
    let at = kelvin_engine::geom::V2::new((lo.x + hi.x) / 2, (lo.y + hi.y) / 2);
    let picked = super::tools::board::point(&s, at, 1000.0, super::tools::Modifiers::default());
    assert!(picked.kept.iter().chain(&picked.more).any(|c| c.id == id), "a click picks from the drawn board");
    s.finish_board_rebuild();
    assert!(s.pcb.as_ref().unwrap().holds_board(s.engine.as_ref().unwrap().design().pcb()));
}

#[test]
fn a_connectivity_result_for_an_older_board_is_dropped_and_not_applied_by_index() {
    let mut s = board(false);
    let old = s.engine.as_ref().unwrap().design().board_snapshot().unwrap();
    let largest = old.footprints.iter().max_by_key(|f| f.pads.len()).unwrap().uuid.to_string();
    s.engine_apply(Call { command: "item.delete".into(), args: json!({ "ids": [largest] }) }).unwrap();
    s.await_connected();
    let drawn_before = drawn(&mut s);
    s.connecting = Some(super::pcb::spawn_connectivity(old, None));
    let mut applied = false;
    while s.connecting.is_some() {
        applied |= s.take_connected();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(!applied, "the result of the board before the delete is dropped");
    assert_eq!(drawn(&mut s), drawn_before);
}
