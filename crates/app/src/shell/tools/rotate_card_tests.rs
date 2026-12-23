use kelvin_engine::core::Call;
use kelvin_engine::pcb::footprint::Footprint;
use rune::Key;
use serde_json::json;

use super::super::keymap::Action;
use super::super::{State, View, open, select_footprints};
use super::rotate_card::{press, type_into};

const ROTATE_BY_ANGLE: Action = Action::Command("kelvin.Edit.rotateByAngle");

fn board() -> State {
    let path = std::path::Path::new(crate::test_ref::demo("pic_programmer/pic_programmer.kicad_pro"));
    let mut s = State::blank();
    s.install(open::open(path, s.look(), None).unwrap());
    s.ui.view = View::Board;
    s
}

fn footprint(s: &State, reference: &str) -> Footprint {
    s.engine.as_ref().unwrap().design().pcb().footprints.iter().find(|footprint| footprint.reference() == reference).map(|footprint| Footprint::clone(footprint)).unwrap()
}

fn depth(s: &State) -> usize {
    s.engine.as_ref().unwrap().undo_depth()
}

fn turned_by(s: &State, reference: &str, start: &Footprint) -> f64 {
    (footprint(s, reference).orient.0 - start.orient.0).rem_euclid(360.0)
}

fn open_on_u1(s: &mut State) {
    select_footprints(s, &["U1"]);
    s.run(ROTATE_BY_ANGLE);
    assert!(s.tools.rotate.is_some(), "the angle input opens over the selection");
}

#[test]
fn enter_turns_the_footprint_by_exactly_the_typed_angle_in_one_undo_step() {
    let mut s = board();
    let (start, steps) = (footprint(&s, "U1"), depth(&s));
    open_on_u1(&mut s);
    type_into(&mut s, "45");
    assert_eq!(turned_by(&s, "U1", &start), 45.0, "the preview shows the real rotation in the model");
    press(&mut s, Key::Enter);
    assert!(s.tools.rotate.is_none());
    assert!(!s.engine.as_ref().unwrap().drafting(), "the preview draft is gone");
    assert_eq!(turned_by(&s, "U1", &start), 45.0, "the commit turns by exactly 45.0 degrees");
    assert_eq!(depth(&s), steps + 1, "one undo step");
    s.history_apply(false).unwrap();
    assert_eq!(footprint(&s, "U1"), start, "one undo takes the turn back");
}

#[test]
fn escape_leaves_the_footprint_and_the_history_exactly_as_they_were() {
    let mut s = board();
    let (start, steps) = (footprint(&s, "U1"), depth(&s));
    let (revision, unsaved) = (s.engine.as_ref().unwrap().revision(), super::super::plot::unsaved(s.engine.as_ref().unwrap()));
    open_on_u1(&mut s);
    type_into(&mut s, "22.5");
    assert_eq!(turned_by(&s, "U1", &start), 22.5);
    type_into(&mut s, "-30");
    assert_eq!(turned_by(&s, "U1", &start), 330.0, "each keystroke turns from the original, not from the last preview");
    press(&mut s, Key::Escape);
    let engine = s.engine.as_ref().unwrap();
    assert!(!s.tools.rotate.is_some() && !engine.drafting());
    assert_eq!(footprint(&s, "U1"), start, "orientation, position and pads are the originals");
    assert_eq!((depth(&s), engine.can_redo(), engine.revision(), super::super::plot::unsaved(engine)), (steps, false, revision, unsaved), "no history, redo or unsaved trace");
}

#[test]
fn any_other_engine_command_ends_the_preview_instead_of_failing_busy() {
    let mut s = board();
    let start = footprint(&s, "U1");
    open_on_u1(&mut s);
    type_into(&mut s, "45");
    s.engine_call(Call { command: "board_item.flip".into(), args: json!({ "ids": [start.uuid.to_string()], "direction": "top_bottom" }) });
    assert!(s.tools.rotate.is_none());
    assert!(!s.engine.as_ref().unwrap().drafting());
    assert_eq!(turned_by(&s, "U1", &start), 0.0, "the abandoned preview left no turn behind");
    assert_ne!(footprint(&s, "U1").layer, start.layer, "the flip went through");
}
