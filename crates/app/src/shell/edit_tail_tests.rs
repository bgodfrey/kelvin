use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use kelvin_engine::core::{Call, DocId};
use kelvin_engine::geom::V2;
use rune::{KeyEvent, KeyPlatform, Tx};
use serde_json::json;

use super::keymap::{Action, Keymap, Preset, Scope};
use super::{State, View, open};

use crate::test_ref::pic_project as pic_path;

fn board(deferring: bool) -> State {
    let mut s = State::blank();
    s.install(open::open(Path::new(pic_path()), s.look(), None).unwrap());
    s.keymap = Keymap::new(Preset::KiCad);
    s.set_view(View::Board);
    s.waker = deferring.then(|| Arc::new(|| {}) as super::Waker);
    s.first_frame = true;
    s
}

#[derive(Clone, Copy)]
enum Step {
    Move,
    Select,
    Key(&'static str),
    Redo,
}

pub(super) fn key_of(s: &State, id: &str) -> KeyEvent {
    let bind = s.keymap.binds.iter().find(|bind| bind.id == id && matches!(bind.scope, Scope::Board | Scope::Everywhere)).unwrap_or_else(|| panic!("{id} has a row"));
    let chord = bind.keys.chords_on(KeyPlatform::current()).first().unwrap_or_else(|| panic!("{id} has a key")).to_string();
    super::test_keys::event_of(&chord)
}

fn back(s: &mut State) {
    while s.engine_running() {
        s.hand_shown_board_over();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    s.take_engine_back();
}

fn send(s: &mut State, step: Step, footprint: &str) {
    back(s);
    match step {
        Step::Move => s.engine_call(Call { command: "item.move".into(), args: json!({ "ids": [footprint], "dx": 1_270_000, "dy": -635_000 }) }),
        Step::Select => {
            s.finish_edit();
            s.set_selection(HashSet::from([kelvin_engine::kiid::Kiid::parse(footprint).unwrap()]));
        }
        Step::Key(id) => {
            let event = key_of(s, id);
            assert!(super::on_key(s, &event, &mut Tx::default()), "{id} is taken");
        }
        Step::Redo => s.run_deferred(Action::Redo),
    }
}

fn settled(s: &mut State) {
    back(s);
    s.finish_edit();
    s.finish_board_rebuild();
    while s.connecting.is_some() {
        s.take_connected();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

fn board_text(s: &State) -> String {
    s.engine.as_ref().unwrap().design().render(DocId::Board)
}

fn drawn_footprints(s: &State) -> Vec<Option<(V2, V2)>> {
    let pcb = s.pcb.as_ref().unwrap();
    (0..s.engine.as_ref().unwrap().design().pcb().footprints.len()).map(|f| pcb.footprint_box(f, true)).collect()
}

#[test]
fn edit_queue_equivalence_cases() {
    let cases: &[(&str, fn())] = &[
        ("edits_sent_before_the_last_one_ends_leave_the_board_and_the_history_of_edits_run_one_at_a_time", || {
    let (mut fast, mut one) = (board(true), board(false));
    let pcb = one.engine.as_ref().unwrap().design().pcb();
    let footprint = pcb.footprints.iter().max_by_key(|f| f.pads.len()).unwrap().uuid;
    let selected = HashSet::from([footprint]);
    for s in [&mut fast, &mut one] {
        s.set_selection(selected.clone());
    }
    let footprint = footprint.to_string();
    let steps = [
        Step::Move,
        Step::Key("pcbnew.InteractiveEdit.rotateCcw"),
        Step::Key("pcbnew.InteractiveEdit.flip"),
        Step::Key("common.Interactive.undo"),
        Step::Redo,
        Step::Key("pcbnew.EditorControl.toggleLock"),
        Step::Key("pcbnew.EditorControl.toggleLock"),
        Step::Key("common.Interactive.delete"),
        Step::Key("common.Interactive.undo"),
        Step::Select,
        Step::Key("common.Interactive.delete"),
    ];
    let mut deferred = 0;
    for step in steps {
        send(&mut fast, step, &footprint);
        deferred += usize::from((fast.edit_tail_pending() || fast.away.is_some()) != matches!(step, Step::Move | Step::Select));
        send(&mut one, step, &footprint);
        settled(&mut one);
    }
    assert_eq!(deferred, steps.len(), "every edit of the fast run left its refresh to the next event");
    settled(&mut fast);
    assert_eq!(board_text(&fast), board_text(&one), "the board of the fast run");
    assert_eq!(drawn_footprints(&fast), drawn_footprints(&one), "the drawn footprints of the fast run");
    assert_eq!(fast.doc.components, one.doc.components);
    assert_eq!(fast.doc.nets, one.doc.nets);
    assert_eq!(fast.doc.layers, one.doc.layers);
    assert_eq!(fast.selected, one.selected);
    let depth = one.engine.as_ref().unwrap().undo_depth();
    assert_eq!(fast.engine.as_ref().unwrap().undo_depth(), depth);
    for _ in 0..depth {
        fast.history_apply(false).unwrap();
        one.history_apply(false).unwrap();
        settled(&mut fast);
        settled(&mut one);
        assert_eq!(board_text(&fast), board_text(&one), "the board after an undo");
        assert_eq!(drawn_footprints(&fast), drawn_footprints(&one), "the drawn footprints after an undo");
        assert_eq!(fast.doc.components, one.doc.components, "the components after an undo");
        assert_eq!(fast.doc.nets, one.doc.nets, "the nets after an undo");
    }
}),
        ("an_edit_key_sent_while_a_rebuild_runs_waits_beside_it_and_ends_on_the_scene_of_edits_run_one_at_a_time", || {
    let (mut fast, mut one) = (board(true), board(false));
    let pcb = one.engine.as_ref().unwrap().design().pcb();
    let footprint = pcb.footprints.iter().max_by_key(|f| f.pads.len()).unwrap().uuid;
    let groups = [
        ["pcbnew.InteractiveEdit.rotateCcw", "pcbnew.InteractiveEdit.rotateCcw"],
        ["common.Interactive.delete", "common.Interactive.undo"],
        ["pcbnew.InteractiveEdit.flip", "common.Interactive.undo"],
        ["pcbnew.EditorControl.toggleLock", "pcbnew.EditorControl.toggleLock"],
    ];
    for group in groups {
        for s in [&mut fast, &mut one] {
            s.set_selection(HashSet::from([footprint]));
        }
        for (n, id) in group.into_iter().enumerate() {
            send(&mut fast, Step::Key(id), "");
            back(&mut fast);
            fast.finish_edit();
            assert!(fast.rebuilding.is_some(), "{id} rebuilds the board on a thread");
            assert_eq!(fast.board_waiting.is_some(), n > 0, "{id} waits beside the running rebuild without blocking");
            send(&mut one, Step::Key(id), "");
            settled(&mut one);
        }
        settled(&mut fast);
        let drawn = |s: &mut State| {
            let scene = &mut s.canvases[super::BOARD].scene;
            s.pcb.as_mut().unwrap().drawn_digest(scene)
        };
        assert_eq!(drawn(&mut fast), drawn(&mut one), "the drawn scene after {group:?}");
        assert_eq!(board_text(&fast), board_text(&one), "the board after {group:?}");
        assert_eq!(drawn_footprints(&fast), drawn_footprints(&one), "the drawn footprints after {group:?}");
        assert_eq!(fast.selected, one.selected, "the selection after {group:?}");
    }
}),
        ("a_third_edit_key_on_one_selected_item_waits_beside_the_rebuild_and_ends_on_the_scene_of_edits_run_one_at_a_time", || {
    let (mut fast, mut one) = (board(true), board(false));
    let pcb = one.engine.as_ref().unwrap().design().pcb();
    let footprint = pcb.footprints.iter().max_by_key(|f| f.pads.len()).unwrap().uuid;
    let groups = [
        ["pcbnew.InteractiveEdit.rotateCcw", "pcbnew.InteractiveEdit.rotateCcw", "pcbnew.InteractiveEdit.rotateCcw"],
        ["pcbnew.EditorControl.toggleLock", "pcbnew.EditorControl.toggleLock", "pcbnew.InteractiveEdit.rotateCcw"],
        ["pcbnew.InteractiveEdit.rotateCcw", "pcbnew.InteractiveEdit.rotateCcw", "common.Interactive.delete"],
    ];
    for group in groups {
        for s in [&mut fast, &mut one] {
            s.set_selection(HashSet::from([footprint]));
        }
        for (n, id) in group.into_iter().enumerate() {
            send(&mut fast, Step::Key(id), "");
            back(&mut fast);
            fast.finish_edit();
            assert!(fast.rebuilding.is_some(), "{id} rebuilds the board on a thread");
            assert_eq!(fast.board_waiting.is_some(), n > 0, "key {n} ({id}) waits beside the running rebuild without blocking");
            send(&mut one, Step::Key(id), "");
            settled(&mut one);
        }
        settled(&mut fast);
        let drawn = |s: &mut State| {
            let scene = &mut s.canvases[super::BOARD].scene;
            s.pcb.as_mut().unwrap().drawn_digest(scene)
        };
        assert_eq!(drawn(&mut fast), drawn(&mut one), "the drawn scene after {group:?}");
        assert_eq!(board_text(&fast), board_text(&one), "the board after {group:?}");
        assert_eq!(drawn_footprints(&fast), drawn_footprints(&one), "the drawn footprints after {group:?}");
        assert_eq!(fast.selected, one.selected, "the selection after {group:?}");
    }
}),
    ];
    for (label, case) in cases {
        if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(*case)) {
            let message = if let Some(text) = payload.downcast_ref::<String>() {
                text.clone()
            } else if let Some(text) = payload.downcast_ref::<&str>() {
                (*text).to_owned()
            } else {
                String::new()
            };
            panic!("{label}: {message}");
        }
    }
}
