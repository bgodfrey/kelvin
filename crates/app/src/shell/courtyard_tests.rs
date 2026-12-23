use std::path::Path;

use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;

use super::keymap::Action;
use super::{State, open};

use crate::test_ref::pic_project as pic_path;

struct Pair {
    moving: Kiid,
    from: V2,
    onto: V2,
}

fn loaded() -> (State, Pair) {
    let path = Path::new(pic_path());
    let mut s = State::blank();
    s.install(open::open(path, s.look(), None).unwrap());
    s.ui.view = super::View::Board;
    let (moving, from, onto) = super::tools::conflicting_pair(&s).expect("one of the first footprints collides when it moves onto another");
    let pair = Pair { moving, from, onto };
    (s, pair)
}

fn pointer(s: &State, at: V2) -> [f32; 2] {
    super::tools::screen(s, at)
}

fn cold(project: &str) -> State {
    let mut s = State::blank();
    s.install(open::open(Path::new(crate::test_ref::demo_for("courtyard-cold", project)), s.look(), None).unwrap());
    s.ui.view = super::View::Board;
    s
}

fn move_onto(s: &mut State, pair: &Pair, action: Action) {
    s.set_selection([pair.moving].into_iter().collect());
    s.ui.pointer = Some(pointer(s, pair.from));
    s.run(action);
    let target = pointer(s, pair.onto);
    super::tools::moved(s, target, &mut rune::Tx::default());
}

#[test]
fn a_footprint_released_before_the_courtyard_build_lands_is_placed_where_a_warm_move_places_it() {
    let (mut warm, pair) = loaded();
    move_onto(&mut warm, &pair, Action::Move);
    super::tools::click_at_cursor(&mut warm, false);
    let mut s = cold("pic_programmer/pic_programmer.kicad_pro");
    move_onto(&mut s, &pair, Action::Move);
    super::tools::click_at_cursor(&mut s, false);
    let placed = |s: &State| s.engine.as_ref().unwrap().design().pcb().footprints.iter().find(|f| f.uuid == pair.moving).unwrap().pos;
    assert_ne!(placed(&s), pair.from, "the footprint moved");
    assert_eq!(placed(&s), placed(&warm));
}
