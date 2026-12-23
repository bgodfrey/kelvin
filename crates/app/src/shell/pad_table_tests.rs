use std::path::Path;

use rune::Tx;

use super::keymap::Action;
use super::{State, open};

use crate::test_ref::pic_project as pic_path;

fn footprint_editor() -> State {
    let path = Path::new(pic_path());
    let mut s = State::blank();
    s.install(open::open(path, s.look(), None).unwrap());
    s.show_footprint_editor();
    s.open_library_footprint("footprints:TO-92".into(), true);
    s
}

fn pads(s: &State) -> Vec<(String, i32, i32)> {
    let board = s.footprint_editor.board.as_ref().unwrap();
    board.footprints[0].pads.iter().map(|pad| (pad.number.clone(), pad.padstack.drill.size.x, pad.pos.x)).collect()
}

#[test]
fn the_pad_table_action_lists_the_pads_and_ok_writes_the_edits_as_one_undo_step() {
    let mut s = footprint_editor();
    let before = pads(&s);
    s.run(Action::PadTable);
    assert_eq!(s.pad_table.as_ref().map(|t| t.rows.len()), Some(before.len()));
    let mut tx = Tx::default();
    s.pad_table_begin(0, 0, Some("B"), &mut tx);
    s.pad_table_commit(0, 0, &mut tx);
    s.pad_table_begin(1, 7, Some("0.9"), &mut tx);
    s.pad_table_commit(0, 0, &mut tx);
    s.pad_table_ok();
    assert!(s.pad_table.is_none(), "OK closes the table");
    let after = pads(&s);
    assert_eq!(after[0].0, "B");
    assert_eq!(after[1].1, 900_000);
    assert_eq!(after[2], before[2]);
    s.run(Action::Undo);
    assert_eq!(pads(&s), before);
}

#[test]
fn a_length_typed_with_its_own_unit_is_that_length_whatever_unit_the_table_shows() {
    let mut s = footprint_editor();
    s.run(Action::PadTable);
    let mut tx = Tx::default();
    for (typed, nm) in [("0.9mm", "900000"), ("40 mil", "1016000"), ("0.04 in", "1016000"), ("0.5+0.4", "900000")] {
        s.pad_table_begin(1, 7, Some(typed), &mut tx);
        s.pad_table_commit(0, 0, &mut tx);
        assert_eq!(s.pad_table.as_ref().unwrap().rows[1].cells[7], nm, "{typed}");
    }
    s.pad_table_begin(1, 7, Some("nine"), &mut tx);
    s.pad_table_commit(0, 0, &mut tx);
    assert!(s.pad_table.as_ref().unwrap().status.as_ref().is_some_and(|(text, error)| *error && text.contains("not a length")), "text that is no length is refused");
}
