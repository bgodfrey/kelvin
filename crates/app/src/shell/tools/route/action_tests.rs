use std::collections::HashSet;
use std::path::Path;

use super::*;

use crate::test_ref::pic_project as pic_path;

fn board() -> State {
    let path = Path::new(pic_path());
    let mut s = crate::shell::test_support::opened(path);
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
    let middle = s.board().and_then(|board| {
        board.tracks.iter().find_map(|t| match t {
            BoardTrack::Track(t) if t.uuid == track => Some(V2::new((t.start.x + t.end.x) / 2, t.start.y)),
            _ => None,
        })
    });
    s.ui.pointer = Some(screen(&s, middle.expect("the track")));
    s.set_active_layer(LayerId::B_CU);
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
    assert_eq!(s.doc.active_layer, LayerId::B_CU, "Break Track leaves the active layer");
    s.history_apply(false).unwrap();
    assert_eq!(count(&s), before, "one undo step");
    s.ui.pointer = None;
    s.run(Action::RouteSingleTrack);
    s.run(Action::RouteWidthNext);
    assert!(!routing_now(&s), "the route tool waits for its first click");
    assert_eq!(s.doc.active_layer, LayerId::B_CU, "a width key before the first click leaves the active layer");
    for (key, from, to) in [(Action::RoutePlaceBlindVia, LayerId::F_CU, LayerId::B_CU), (Action::RoutePlaceMicroVia, LayerId::B_CU, LayerId::F_CU)] {
        super::super::end_active(&mut s);
        let middle = s.board().and_then(|board| {
            board.tracks.iter().find_map(|t| match t {
                BoardTrack::Track(t) if t.mid.is_none() && t.layer.0 == i32::from(from.0) && (t.end.x - t.start.x).abs() > 8_000_000 => Some(V2::new((t.start.x + t.end.x) / 2, (t.start.y + t.end.y) / 2)),
                _ => None,
            })
        });
        s.set_active_layer(from);
        s.run(key);
        assert_eq!(s.doc.active_layer, from, "a blind or micro via key without the route tool leaves the active layer");
        s.run(Action::RouteSingleTrack);
        s.run(key);
        assert_eq!(s.doc.active_layer, to, "a via key before the first click switches to the other layer");
        let [x, y] = screen(&s, middle.expect("a long track on the layer"));
        primary(&mut s, &Drag::at_point(Phase::Up, x, y, 0.0, 0.0, 1), Mods::default());
        assert!(route(&mut s).is_some_and(|r| r.routing && r.placing_via), "the route starts on the track with a via");
    }
}
