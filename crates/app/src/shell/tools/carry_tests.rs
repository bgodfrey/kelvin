use std::collections::HashSet;

use kelvin_engine::core::Call;
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::footprint::Footprint;
use rune::Mods;
use serde_json::json;

use super::super::keymap::Action;
use super::super::{State, View, select_footprints};
use super::{Active, edit};

fn project() -> State {
    let path = std::path::Path::new(crate::test_ref::demo("pic_programmer/pic_programmer.kicad_pro"));
    crate::shell::test_support::opened(path)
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
fn redo_and_a_history_scrub_do_nothing_while_items_follow_the_pointer() {
    let (directory, mut s) = crate::shell::plot_board_tests::board_copy("cancel-duplicate");
    let before = footprints(&s);
    let start = depth(&s);
    assert!(!s.unsaved_work());
    select_footprints(&mut s, &["U1"]);
    s.ui.pointer = None;
    s.run(Action::Command("common.Interactive.duplicate"));
    edit::cancel(&mut s);
    assert!(added(&before, &s).is_empty(), "Escape left a copy over U1 when Duplicate ran without a pointer");
    assert_eq!(depth(&s), start);
    assert!(!s.engine.as_ref().unwrap().can_redo(), "Redo brought back the copy discarded with Escape");
    assert!(!s.unsaved_work() && !s.doc.dirty, "Escape left an unedited board asking to save");
    let moved_to = nudge(&mut s, "P1");
    s.history_apply(false).unwrap();
    duplicate_u1(&mut s);
    edit::cancel(&mut s);
    assert!(!s.unsaved_work() && !s.doc.dirty, "cancelling a copy at the save point left the board dirty");
    s.history_apply(true).unwrap();
    assert_eq!(named(&s, "P1").pos, moved_to, "a cancelled copy should preserve the previous Redo");
    duplicate_u1(&mut s);
    edit::cancel(&mut s);
    assert!(s.unsaved_work() && s.doc.dirty, "a cancelled copy must preserve an earlier change");
    assert_eq!(named(&s, "P1").pos, moved_to);
    assert!(added(&before, &s).is_empty());
    s.history_apply(false).unwrap();
    duplicate_u1(&mut s);
    s.scrub_to(start);
    assert_eq!(footprints(&s).len(), before.len() + 1, "the copy still follows the pointer");
    s.run(Action::Redo);
    assert_eq!(footprints(&s).len(), before.len() + 1);
    click_at(&mut s, [820.0, 470.0]);
    assert_eq!(added(&before, &s).len(), 1);
    assert_eq!(depth(&s), start + 1);

    s.engine.as_mut().unwrap().save().unwrap();
    select_footprints(&mut s, &["P1"]);
    s.run(Action::Command("common.Interactive.duplicate"));
    s.engine.as_mut().unwrap().save().unwrap();
    edit::cancel(&mut s);
    let saved = kelvin_engine::core::Engine::open(&directory.join("pic_programmer.kicad_pro")).unwrap();
    assert_eq!(saved.design().pcb().footprints.len(), footprints(&s).len() + 1);
    assert!(s.engine.as_ref().unwrap().modified().contains(&kelvin_engine::core::DocId::Board), "the copy saved before Escape needs another save to remove it");
    drop(saved);
    drop(s);
    std::fs::remove_dir_all(directory).unwrap();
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
    let before = depth(&s);
    assert!(super::point_edit::begin(&mut s, end));
    assert!(super::point_edit::moved(&mut s, [end[0] + 40.0, end[1] + 30.0], Mods::default()));
    s.run(Action::Undo);
    assert_eq!(depth(&s), before, "Undo cancels the preview and keeps the line");
    assert!(s.tools.active.is_none());

    assert!(super::point_edit::begin(&mut s, end), "the end of the line is a handle");
    assert!(super::point_edit::moved(&mut s, [end[0] + 40.0, end[1] + 30.0], Mods::default()));
    let moved_to = nudge(&mut s, "P1");
    assert!(super::point_edit::moved(&mut s, [end[0] + 80.0, end[1] + 60.0], Mods::default()));
    super::point_edit::cancel(&mut s);
    assert_eq!(named(&s, "P1").pos, moved_to, "Esc takes back the drag and nothing else");

    s.set_selection(HashSet::from([line]));
    assert!(super::point_edit::begin(&mut s, end));
    let up = rune::Drag::at_point(rune::Phase::Up, end[0] + 40.0, end[1] + 30.0, 1200.0, 800.0, 1);
    assert!(super::point_edit::moved(&mut s, [up.x, up.y], Mods::default()));
    nudge(&mut s, "P1");
    let revised = depth(&s);
    super::primary(&mut s, &up, &mut rune::Tx::default());
    let kept = usize::from(kelvin_engine::backplane::compatible());
    assert_eq!(depth(&s), revised + kept, "release drops a preview from an older revision, and beside agents only when the held item changed");

    let line: Kiid = {
        s.engine_apply(Call { command: "board.add_line".into(), args: json!({ "layer": "F.SilkS", "start": [60_000_000, 50_000_000], "end": [80_000_000, 50_000_000] }) }).unwrap();
        s.last_added[0]
    };
    s.set_selection(HashSet::from([line]));
    let end = super::screen(&s, V2::new(80_000_000, 50_000_000));
    assert!(super::point_edit::begin(&mut s, end));
    let up = rune::Drag::at_point(rune::Phase::Up, end[0] + 40.0, end[1] + 30.0, 1200.0, 800.0, 1);
    assert!(super::point_edit::moved(&mut s, [up.x, up.y], Mods::default()));
    s.engine.as_mut().unwrap().apply_batch(&[Call { command: "item.move".into(), args: json!({ "ids": [line.to_string()], "dx": 1_000_000, "dy": 0 }) }]).unwrap();
    let revised = depth(&s);
    super::primary(&mut s, &up, &mut rune::Tx::default());
    assert_eq!(depth(&s), revised, "a change of the held item drops the drag");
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
