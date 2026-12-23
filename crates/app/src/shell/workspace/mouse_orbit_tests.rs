use rune::PointerButton;

use crate::shell::layout_tests::{open_pic, rect_of};
use crate::shell::{State, View};

fn board_in_3d_view() -> rune::Runtime<State> {
    let mut rt = open_pic(1440.0, 900.0);
    rt.update(|s: &mut State, _| {
        s.reduced_motion.set(true);
        s.set_view(View::Board3d);
        s.start_3d_build(false);
        for _ in 0..20_000 {
            if s.viewer3d.built.is_some() || s.viewer3d.failed.is_some() {
                break;
            }
            s.take_3d_build(f64::MAX);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(s.viewer3d.built.is_some(), "the 3D view builds: {:?}", s.viewer3d.failed);
        s.viewer3d.camera.set_cur_window_size([1200, 800]);
        s.viewer3d.scale = 1.0;
    });
    for _ in 0..5 {
        rt.frame(1.0 / 60.0);
    }
    rt
}

fn drag_across_the_view(rt: &mut rune::Runtime<State>, button: PointerButton) -> ([[f32; 4]; 4], [f32; 3], [[f32; 4]; 4], [f32; 3]) {
    let canvas = rect_of(rt, "viewer3d");
    let (x, y) = (canvas[0] + canvas[2] / 2.0, canvas[1] + canvas[3] / 2.0);
    let mut before = None;
    rt.update(|s: &mut State, _| before = Some((s.viewer3d.camera.get_rotation_matrix(), s.viewer3d.camera.camera_pos)));
    rt.pointer_move(x, y);
    rt.button_down(x, y, button);
    for step in 1..=10 {
        rt.pointer_move(x + 12.0 * step as f32, y + 6.0 * step as f32);
        rt.frame(1.0 / 60.0);
    }
    rt.button_up(x + 120.0, y + 60.0, button);
    rt.frame(1.0 / 60.0);
    let mut after = None;
    rt.update(|s: &mut State, _| after = Some((s.viewer3d.camera.get_rotation_matrix(), s.viewer3d.camera.camera_pos)));
    let (before, after) = (before.expect("read"), after.expect("read"));
    (before.0, before.1, after.0, after.1)
}

#[test]
fn issue_feedback_3_a_left_mouse_drag_across_the_3d_view_turns_the_board() {
    let mut rt = board_in_3d_view();
    let (turn, pos, turned, moved) = drag_across_the_view(&mut rt, PointerButton::Primary);
    assert_ne!(turn, turned, "a 120 by 60 point left drag turns the board");
    assert_eq!(pos, moved, "a left drag does not pan");
}
