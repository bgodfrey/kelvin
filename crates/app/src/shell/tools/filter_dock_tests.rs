use std::path::Path;

use super::super::super::dock::{Layout, load};
use super::super::super::layout_tests::runtime;
use super::super::super::open;
use super::super::super::State;
use crate::test_ref::pic_project as pic_path;

const WIDTH: f32 = 1440.0;

fn open_pic() -> rune::Runtime<State> {
    let mut rt = runtime(WIDTH, 900.0);
    rt.update(|s: &mut State, _| {
        s.install(open::open(Path::new(pic_path()), s.look(), None).unwrap());
        s.manager.shown = false;
    });
    frames(&mut rt, 3);
    rt
}

fn frames(rt: &mut rune::Runtime<State>, count: usize) {
    for _ in 0..count {
        rt.frame(1.0 / 60.0);
    }
}

#[test]
fn the_filter_state_survives_a_restart() {
    let dir = std::env::temp_dir().join(format!("kelvin-filter-dock-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let names = ["board", "schematic", "gerber", "viewer3d", "footprint", "symbol"];
    let mut layouts = [Layout::defaults(0); 6];
    for (kind, name) in names.iter().enumerate() {
        layouts[kind].filter_open = kind % 2 == 0;
        crate::update_notice::remember_in(&dir, "docks", name, layouts[kind].to_value());
    }
    let mut rt = open_pic();
    let mut seen = [false; 6];
    rt.update(|s: &mut State, _| {
        *s.ui.docks = Layout::all_defaults();
        load(s, &dir);
        for (kind, slot) in seen.iter_mut().enumerate() {
            *slot = s.ui.docks[kind].filter_open;
        }
    });
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(seen, [true, false, true, false, true, false], "filter_open reloads per editor kind");
}
