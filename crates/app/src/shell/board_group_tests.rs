use std::collections::HashSet;

use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use serde_json::json;

use super::keymap::Action;
use super::palette::{Target, disabled};
use super::tools::{Area, Modifiers, click_at_cursor, editor, per_point, screen};
use super::{State, View};


struct Fixture {
    s: State,
    first: Kiid,
    second: Kiid,
    outside: Kiid,
    group: Kiid,
}

fn track(s: &mut State, y: i64) -> Kiid {
    s.run_command("board.add_track", json!({ "layer": "F.Cu", "start": [150_000_000, y], "end": [160_000_000, y], "width": 250_000 }));
    std::mem::take(&mut s.last_added).into_iter().next().expect("the track is added")
}

const EMPTY_BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew") (generator_version "9.0")
  (general (thickness 1.6)) (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0)) (net 0 "")
  (gr_rect (start 140 80) (end 170 120) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts") (uuid "dddddddd-0000-4000-8000-000000000001")))
"#;

fn fixture() -> Fixture {
    let dir = crate::test_ref::scratch("board-group");
    std::fs::write(dir.join("g.kicad_pcb"), EMPTY_BOARD).unwrap();
    std::fs::write(dir.join("g.kicad_pro"), "{}").unwrap();
    let mut s = super::test_support::opened(dir.join("g.kicad_pro"));
    s.set_view(View::Board);
    let (first, second, outside) = (track(&mut s, 90_000_000), track(&mut s, 93_000_000), track(&mut s, 110_000_000));
    s.run_command("board_item.group", json!({ "ids": [first.to_string(), second.to_string()] }));
    let group = s.engine.as_ref().unwrap().design().pcb().groups.last().expect("the group exists").uuid;
    Fixture { s, first, second, outside, group }
}

fn picked(s: &State, x: i32, y: i32) -> Vec<Kiid> {
    editor(s).point(s, V2::new(x, y), 5.0 * per_point(s), Modifiers::default()).kept.into_iter().map(|candidate| candidate.id).collect()
}

fn on(first: bool) -> (i32, i32) {
    (155_000_000, if first { 90_000_000 } else { 93_000_000 })
}

#[test]
fn group_selection_cases() {
    let cases: &[(&str, fn())] = &[
        ("a_click_on_a_member_of_a_group_selects_the_group_and_a_box_takes_the_group_in_place_of_its_members", || {
    let f = fixture();
    let (x, y) = on(true);
    assert_eq!(picked(&f.s, x, y), [f.group], "the click on a member takes the group");
    assert_eq!(picked(&f.s, 155_000_000, 110_000_000), [f.outside], "a track of no group stays itself");
    let area = Area::Rect { lo: V2::new(149_000_000, 89_000_000), hi: V2::new(161_000_000, 94_000_000), touching: false };
    assert_eq!(editor(&f.s).area(&f.s, &area), [f.group], "the box takes the group once");
}),
        ("enter_group_selects_the_members_and_leave_group_selects_the_group_again", || {
    let mut f = fixture();
    f.s.set_selection(HashSet::from([f.group]));
    assert!(disabled(&f.s, &Target::Command(Action::GroupEnter)).is_none(), "one selected group can be entered");
    assert!(disabled(&f.s, &Target::Command(Action::GroupLeave)).is_some(), "no group is entered yet");
    f.s.run(Action::GroupEnter);
    assert_eq!(f.s.entered_group(), Some(f.group));
    assert_eq!(*f.s.selected, HashSet::from([f.first, f.second]), "the members of the group are selected");
    let (x, y) = on(true);
    assert_eq!(picked(&f.s, x, y), [f.first], "inside the group a click takes the member");
    assert!(picked(&f.s, 155_000_000, 110_000_000).is_empty(), "an item outside the group cannot be taken");
    f.s.run(Action::GroupLeave);
    assert_eq!(f.s.entered_group(), None);
    assert_eq!(*f.s.selected, HashSet::from([f.group]), "leaving selects the group");
}),
        ("a_click_outside_the_entered_group_leaves_it_and_escape_leaves_it_after_the_selection_is_cleared", || {
    let mut f = fixture();
    f.s.set_selection(HashSet::from([f.group]));
    f.s.run(Action::GroupEnter);
    f.s.ui.pointer = Some(screen(&f.s, V2::new(155_000_000, 110_000_000)));
    click_at_cursor(&mut f.s, false);
    assert_eq!(f.s.entered_group(), None, "a click outside the bounding box of the group leaves it");
    assert_eq!(*f.s.selected, HashSet::from([f.outside]), "and selects the item under the click");
    f.s.set_selection(HashSet::from([f.group]));
    f.s.run(Action::GroupEnter);
    super::tools::cancel(&mut f.s);
    assert!(f.s.selected.is_empty() && f.s.entered_group().is_some(), "the first Escape clears the selection");
    super::tools::cancel(&mut f.s);
    assert_eq!(f.s.entered_group(), None, "the second Escape leaves the group");
}),
    ];
    crate::test_cases::run_cases(cases);
}


