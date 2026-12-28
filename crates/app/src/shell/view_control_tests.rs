use super::keymap::Action;

#[test]
fn issue_25_an_arrow_key_steps_one_grid_step_and_a_locked_move_drops_the_blocked_steps() {
    let mut s = crate::test_ref::pic_schematic();
    s.canvases[s.ui.view.canvas()].set_viewport([1000.0, 800.0]);
    let grid = i32::try_from(s.grid() / 100).expect("the grid fits");
    let center = s.canvases[s.ui.view.canvas()].world_at([500.0, 400.0]);
    let start = kelvin_engine::geom::V2::new((center[0] as i32 / grid) * grid, (center[1] as i32 / grid) * grid);
    s.ui.pointer = Some(super::tools::screen(&s, start));
    s.run(Action::CursorStep(1, 0, false));
    assert_eq!(super::tools::pointer_snapped(&s), Some(kelvin_engine::geom::V2::new(start.x + grid, start.y)), "one grid step of {grid} IU");

    let mut s = crate::test_ref::pic_board();
    let part = |s: &super::State| s.board().unwrap().footprints.iter().find(|footprint| footprint.reference() == "U1").map(|footprint| (footprint.uuid, footprint.pos)).unwrap();
    let (id, before) = part(&s);
    let canvas = s.ui.view.canvas();
    s.canvases[canvas].set_viewport([1000.0, 800.0]);
    s.canvases[canvas].jump_to(([f64::from(before.x), f64::from(before.y)], 1.6e-5));
    s.set_selection([id].into_iter().collect());
    s.ui.pointer = Some(super::tools::screen(&s, before));
    s.run(Action::Move);
    for (dx, dy, fast) in [(1, 0, false), (0, -1, true), (0, -1, false)] {
        s.run(Action::CursorStep(dx, dy, fast));
    }
    s.run(Action::CursorClick);
    let grid = i32::try_from(s.grid()).expect("the grid fits");
    assert_eq!(part(&s).1, kelvin_engine::geom::V2::new(before.x + grid, before.y - grid), "Ctrl+Up under a horizontal lock is dropped, not applied by the next Up");
}
