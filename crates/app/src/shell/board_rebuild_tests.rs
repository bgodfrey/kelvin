use std::path::Path;
use std::sync::Arc;

use kelvin_engine::core::Call;
use serde_json::json;

use super::{BOARD, State, View, open};

use crate::test_ref::pic_project as pic_path;

fn board(in_background: bool) -> State {
    let mut s = State::blank();
    s.install(open::open(Path::new(pic_path()), s.look(), None).unwrap());
    s.set_view(View::Board);
    connect(&mut s);
    if in_background {
        s.waker = Some(Arc::new(|| {}));
        s.first_frame = true;
    }
    s
}

fn connect(s: &mut State) {
    while s.connecting.is_some() {
        s.take_connected();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

fn drawn(s: &mut State) -> (Vec<u64>, usize, usize) {
    let scene = &mut s.canvases[BOARD].scene;
    s.pcb.as_mut().unwrap().drawn_digest(scene)
}

fn settled(s: &mut State) -> Vec<u64> {
    s.finish_board_rebuild();
    connect(s);
    s.canvases[BOARD].scene.digest_drawn()
}

#[test]
fn edits_made_while_a_rebuild_runs_wait_beside_it_and_end_on_the_scene_of_a_rebuild() {
    let (mut shown, mut background) = (board(false), board(true));
    let footprints: Vec<String> = {
        let board = shown.engine.as_ref().unwrap().design().pcb();
        let mut by_pads: Vec<_> = board.footprints.iter().map(|f| (f.pads.len(), f.uuid.to_string())).collect();
        by_pads.sort();
        by_pads.into_iter().rev().take(2).map(|(_, uuid)| uuid).collect()
    };
    let delete = Call { command: "item.delete".into(), args: json!({ "ids": [footprints[0]] }) };
    let moved = Call { command: "item.move".into(), args: json!({ "ids": [footprints[1]], "dx": 1_270_000, "dy": -635_000 }) };
    let rotate = Call { command: "board_item.rotate".into(), args: json!({ "ids": [footprints[1]] }) };
    enum Step {
        Apply(Call),
        Undo,
        Redo,
    }
    let runs = [
        vec![Step::Apply(delete.clone()), Step::Undo],
        vec![Step::Redo, Step::Undo, Step::Apply(moved.clone())],
        vec![Step::Apply(rotate.clone()), Step::Apply(delete.clone()), Step::Undo, Step::Undo, Step::Redo],
    ];
    for (k, run) in runs.into_iter().enumerate() {
        for (n, step) in run.iter().enumerate() {
            for s in [&mut shown, &mut background] {
                match step {
                    Step::Apply(call) => drop(s.engine_apply(call.clone()).unwrap()),
                    Step::Undo => drop(s.history_apply(false).unwrap()),
                    Step::Redo => drop(s.history_apply(true).unwrap()),
                }
            }
            shown.finish_board_rebuild();
            assert!(background.rebuilding.is_some(), "run {k}, step {n} rebuilds on a thread");
            assert_eq!(background.board_waiting.is_some(), n > 0, "run {k}, step {n} waits beside the running rebuild without blocking");
        }
        settled(&mut background);
        settled(&mut shown);
        assert_eq!(drawn(&mut background), drawn(&mut shown), "run {k} ends on the drawn scene of edits run one at a time");
        assert!(background.rebuilding.is_none() && background.board_waiting.is_none());
        assert!(background.pcb.as_ref().unwrap().holds_board(background.engine.as_ref().unwrap().design().pcb()), "run {k} ends on the board of the engine");
    }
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
    connect(&mut s);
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
