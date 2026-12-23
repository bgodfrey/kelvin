use std::collections::HashSet;
use std::path::Path;

use super::*;

use crate::test_ref::pic_project as pic_path;

fn board() -> State {
    let path = Path::new(pic_path());
    let mut s = State::blank();
    s.install(crate::shell::open::open(path, s.look(), None).unwrap());
    s.ui.view = crate::shell::View::Board;
    s
}

#[test]
fn breaking_a_locked_track_asks_first_and_the_confirmation_breaks_it_in_one_undo_step() {
    let mut s = board();
    let count = |s: &State| s.engine.as_ref().unwrap().design().board.as_ref().map(|(_, b)| b.tracks.len()).unwrap();
    let track = first_long_track(&s).expect("the board has a long horizontal track");
    s.engine_apply(Call { command: "board_item.lock".into(), args: json!({ "ids": [track.to_string()], "mode": "lock" }) }).unwrap();
    s.set_selection(HashSet::from([track]));
    let middle = s.engine.as_ref().and_then(|e| e.design().board.as_ref()).and_then(|(_, board)| {
        board.tracks.iter().find_map(|t| match t {
            BoardTrack::Track(t) if t.uuid == track => Some(V2::new((t.start.x + t.end.x) / 2, t.start.y)),
            _ => None,
        })
    });
    s.ui.pointer = Some(screen(&s, middle.expect("the track")));
    let before = count(&s);
    s.run(Action::BreakTrack);
    assert_eq!(count(&s), before, "a locked track is not broken before the answer");
    assert!(s.tools.break_ask.is_some(), "the confirmation waits");
    super::super::break_card::close(&mut s);
    assert!(s.tools.break_ask.is_none() && count(&s) == before, "Cancel leaves the track");
    s.run(Action::BreakTrack);
    assert!(s.tools.break_ask.is_some(), "the confirmation waits again");
    let mut tx = rune::Tx::default();
    super::super::break_card::on_key(&mut s, &rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods::default() }, &mut tx);
    assert!(s.tools.break_ask.is_none(), "Enter answers the confirmation");
    assert!(count(&s) > before, "Break Track splits the locked track");
    s.history_apply(false).unwrap();
    assert_eq!(count(&s), before, "one undo step");
}
