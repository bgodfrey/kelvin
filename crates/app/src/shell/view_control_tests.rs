use super::keymap::Action;

#[test]
fn issue_25_an_arrow_key_in_the_schematic_moves_the_cursor_one_grid_step_not_a_hundred() {
    let mut s = crate::test_ref::pic_schematic();
    s.canvases[s.ui.view.canvas()].set_viewport([1000.0, 800.0]);
    let grid = i32::try_from(s.grid() / 100).expect("the grid fits");
    let center = s.canvases[s.ui.view.canvas()].world_at([500.0, 400.0]);
    let start = kelvin_engine::geom::V2::new((center[0] as i32 / grid) * grid, (center[1] as i32 / grid) * grid);
    s.ui.pointer = Some(super::tools::screen(&s, start));
    s.run(Action::CursorStep(1, 0, false));
    assert_eq!(super::tools::pointer_snapped(&s), Some(kelvin_engine::geom::V2::new(start.x + grid, start.y)), "one grid step of {grid} IU");
}
