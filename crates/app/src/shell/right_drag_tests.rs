use std::path::Path;

use super::{State, View, open};

use crate::test_ref::pic_project as pic_path;

pub(super) fn board() -> (rune::Runtime<State>, (f32, f32)) {
    let mut rt = super::layout_tests::runtime(1440.0, 900.0);
    rt.update(|s: &mut State, _| {
        s.install(open::open(Path::new(pic_path()), s.look(), None).unwrap());
        s.manager.shown = false;
        s.set_view(View::Board);
    });
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    let canvas = super::layout_tests::rect_of(&rt, &format!("canvas{}", super::BOARD));
    (rt, (canvas[0] + canvas[2] / 2.0, canvas[1] + canvas[3] / 2.0))
}
