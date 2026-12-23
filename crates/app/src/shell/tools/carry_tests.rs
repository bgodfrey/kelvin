use std::collections::HashSet;

use kelvin_engine::core::Call;
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::footprint::Footprint;
use rune::Mods;
use serde_json::json;

use super::super::keymap::Action;
use super::super::{State, View, open, select_footprints};
use super::{Active, edit, edit_keys::Edit};

fn project() -> State {
    let path = std::path::Path::new(crate::test_ref::demo("pic_programmer/pic_programmer.kicad_pro"));
    let mut s = State::blank();
    s.install(open::open(path, s.look(), None).unwrap());
    s
}

fn board() -> State {
    let mut s = project();
    s.ui.view = View::Board;
    s
}

fn footprints(s: &State) -> Vec<Footprint> {
    s.engine.as_ref().unwrap().design().pcb().footprints.iter().map(|footprint| Footprint::clone(footprint)).collect()
}

fn named(s: &State, reference: &str) -> Footprint {
    footprints(s).into_iter().find(|footprint| footprint.reference() == reference).unwrap()
}

fn depth(s: &State) -> usize {
    s.engine.as_ref().unwrap().undo_depth()
}

fn duplicate_u1(s: &mut State) {
    select_footprints(s, &["U1"]);
    s.ui.pointer = Some([700.0, 400.0]);
    s.run(Action::Command("common.Interactive.duplicate"));
    assert!(matches!(s.tools.active, Some(Active::Move(_))), "the copy follows the pointer");
}

fn click_at(s: &mut State, point: [f32; 2]) {
    edit::moved(s, point, Mods::default());
    edit::commit(s);
}

fn added(before: &[Footprint], s: &State) -> Vec<Footprint> {
    footprints(s).into_iter().filter(|footprint| !before.iter().any(|old| old.uuid == footprint.uuid)).collect()
}

#[test]
fn escape_after_a_flip_takes_the_paste_and_the_flip_back_together() {
    let mut s = board();
    let (before, start) = (footprints(&s), depth(&s));
    select_footprints(&mut s, &["U1"]);
    let origin = named(&s, "U1").pos;
    let text = s.selection_text_at(Some(origin)).expect("the selection copies");
    s.ui.pointer = Some([700.0, 400.0]);
    s.paste_text(&text);
    s.run(Action::BoardEdit(Edit::Flip));
    super::cancel(&mut s);
    assert_eq!(footprints(&s).len(), before.len(), "Esc leaves no copy");
    assert_eq!(depth(&s), start, "Esc leaves no step behind");
    assert_eq!(named(&s, "U1").layer, before.iter().find(|f| f.reference() == "U1").unwrap().layer);
}

#[test]
fn redo_and_a_history_scrub_do_nothing_while_items_follow_the_pointer() {
    let mut s = board();
    let before = footprints(&s);
    let start = depth(&s);
    duplicate_u1(&mut s);
    s.scrub_to(start);
    assert_eq!(footprints(&s).len(), before.len() + 1, "the copy still follows the pointer");
    s.run(Action::Redo);
    assert_eq!(footprints(&s).len(), before.len() + 1);
    click_at(&mut s, [820.0, 470.0]);
    assert_eq!(added(&before, &s).len(), 1);
    assert_eq!(depth(&s), start + 1);
}

fn nudge(s: &mut State, reference: &str) -> V2 {
    let footprint = named(s, reference);
    s.engine.as_mut().unwrap().apply_batch(&[Call { command: "item.move".into(), args: json!({ "ids": [footprint.uuid.to_string()], "dx": 1_000_000, "dy": 0 }) }]).unwrap();
    V2::new(footprint.pos.x + 1_000_000, footprint.pos.y)
}

#[test]
fn an_edit_from_elsewhere_during_a_carry_survives_the_click_and_escape() {
    let mut s = board();
    let before = footprints(&s);
    duplicate_u1(&mut s);
    let moved_to = nudge(&mut s, "P1");
    click_at(&mut s, [820.0, 470.0]);
    assert_eq!(added(&before, &s).len(), 1, "one copy");
    assert_eq!(named(&s, "P1").pos, moved_to, "the other edit stays");

    let before = footprints(&s);
    duplicate_u1(&mut s);
    let moved_to = nudge(&mut s, "P1");
    super::cancel(&mut s);
    assert_eq!(footprints(&s).len(), before.len(), "Esc removes the carried copy");
    assert_eq!(named(&s, "P1").pos, moved_to, "the other edit stays");
}

#[test]
fn a_point_drag_never_undoes_an_edit_that_it_did_not_make() {
    let mut s = board();
    s.canvases[super::super::BOARD].set_viewport([1200.0, 800.0]);
    s.engine_apply(Call { command: "board.add_line".into(), args: json!({ "layer": "F.SilkS", "start": [60_000_000, 60_000_000], "end": [80_000_000, 60_000_000] }) }).unwrap();
    let line: Kiid = s.last_added[0];
    s.set_selection(HashSet::from([line]));
    let zoom = s.canvases[super::super::BOARD].destination().1;
    s.canvases[super::super::BOARD].jump_to(([70_000_000.0, 60_000_000.0], zoom));
    let end = super::screen(&s, V2::new(80_000_000, 60_000_000));
    assert!(super::point_edit::begin(&mut s, end), "the end of the line is a handle");
    assert!(super::point_edit::moved(&mut s, [end[0] + 40.0, end[1] + 30.0], Mods::default()));
    let moved_to = nudge(&mut s, "P1");
    assert!(super::point_edit::moved(&mut s, [end[0] + 80.0, end[1] + 60.0], Mods::default()));
    super::point_edit::cancel(&mut s);
    assert_eq!(named(&s, "P1").pos, moved_to, "Esc takes back the drag and nothing else");
}

#[test]
fn escape_of_a_move_individually_never_undoes_an_edit_that_it_did_not_make() {
    let mut s = board();
    select_footprints(&mut s, &["U1", "U2"]);
    s.ui.pointer = Some(super::screen(&s, named(&s, "U1").pos));
    s.run(Action::MoveIndividually);
    let from = s.ui.pointer.unwrap();
    click_at(&mut s, [from[0] + 90.0, from[1]]);
    let moved_to = nudge(&mut s, "P1");
    super::cancel(&mut s);
    assert_eq!(named(&s, "P1").pos, moved_to, "the other edit stays");
}
