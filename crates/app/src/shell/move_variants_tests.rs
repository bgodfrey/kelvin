use kelvin_engine::geom::V2;

use super::keymap::Action;
use super::State;

const STEP: i32 = 10_000_000;

use crate::test_ref::pic_board as loaded;

fn position(s: &State, reference: &str) -> V2 {
    let board = s.engine.as_ref().unwrap().design().pcb();
    board.footprints.iter().find(|f| f.reference() == reference).unwrap().pos
}

fn select(s: &mut State, references: &[&str]) {
    let board = s.engine.as_ref().unwrap().design().pcb();
    let ids = board.footprints.iter().filter(|f| references.contains(&f.reference())).map(|f| f.uuid).collect();
    s.set_selection(ids);
}

fn point(s: &State, at: V2) -> [f32; 2] {
    super::tools::screen(s, at)
}

fn move_cursor(s: &mut State, at: V2) {
    let target = point(s, at);
    super::tools::moved(s, target, &mut rune::Tx::default());
}

fn status(s: &State) -> String {
    super::tools::status(s).unwrap_or_default()
}

fn start_individually(s: &mut State) {
    select(s, &["U1", "U2"]);
    let at = position(s, "U1");
    s.ui.pointer = Some(point(s, at));
    s.run(Action::MoveIndividually);
    assert!(status(s).contains("item 1 of 2"), "{}", status(s));
}

fn current(s: &State) -> &'static str {
    ["U1", "U2"].into_iter().find(|r| s.shown_selection().len() == 1 && s.shown_selection().contains(&s.engine.as_ref().unwrap().design().pcb().footprints.iter().find(|f| f.reference() == *r).unwrap().uuid)).unwrap()
}

#[test]
fn escape_puts_back_the_items_that_were_already_placed() {
    let mut s = loaded();
    start_individually(&mut s);
    let first = current(&s);
    let from_first = position(&s, first);
    move_cursor(&mut s, from_first + V2::new(STEP, 0));
    super::tools::commit_move(&mut s);
    assert_ne!(position(&s, first), from_first);
    super::tools::cancel(&mut s);
    assert!(s.tools.active.is_none());
    assert_eq!(position(&s, first), from_first, "cancel reverts the placed item");
}
