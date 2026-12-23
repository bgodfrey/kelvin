use super::*;
use std::collections::HashSet;

use crate::shell::layout_tests::open_pic;

struct Drag {
    rt: rune::Runtime<State>,
    id: Kiid,
    window: (f32, f32),
    handle: [f32; 2],
    grid: i32,
    per_nm: f32,
}

fn zone_corner() -> Drag {
    let mut rt = open_pic(1440.0, 900.0);
    rt.update(|s: &mut State, _| {
        s.reduced_motion.set(true);
        s.set_view(View::Board);
    });
    let origin = V2::new(120_000_000, 90_000_000);
    let grid = i32::try_from(rt.state.grid()).expect("the grid fits");
    let at = |x: i32, y: i32| json!([origin.x + x * grid * 8, origin.y + y * grid * 8]);
    let call = Call { command: "board.add_zone".into(), args: json!({ "layer": "F.Cu", "points": [at(0, 0), at(4, 0), at(4, 4), at(0, 4)] }) };
    rt.state.engine_apply(call).expect("the zone is added");
    let id = rt.state.last_added[0];
    rt.state.set_selection(HashSet::from([id]));
    let (_, zoom) = rt.state.canvases[crate::shell::BOARD].destination();
    rt.state.canvases[crate::shell::BOARD].jump_to(([f64::from(origin.x), f64::from(origin.y)], zoom));
    for _ in 0..5 {
        rt.frame(1.0 / 60.0);
    }
    let canvas = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("canvas0")).expect("the board canvas").rect;
    let corner = handles_of(&rt.state, id, &Source::Board)[2].1;
    Drag { id, window: (canvas[0], canvas[1]), handle: screen(&rt.state, corner), grid, per_nm: zoom as f32, rt }
}

impl Drag {
    fn corner(&self) -> V2 {
        handles_of(&self.rt.state, self.id, &Source::Board)[2].1
    }

    fn pointer_at(&self, [x, y]: [f32; 2]) -> (f32, f32) {
        (self.window.0 + x, self.window.1 + y)
    }

    fn wait(&mut self, seconds: f32) {
        let mut t = 0.0;
        while t < seconds {
            self.rt.frame(1.0 / 60.0);
            t += 1.0 / 60.0;
        }
    }

    fn drag(&mut self, press_off_by: [f32; 2], hold: f32, steps: u32, per_step: f32) {
        let (x, y) = self.pointer_at([self.handle[0] + press_off_by[0], self.handle[1] + press_off_by[1]]);
        self.rt.pointer_move(x, y);
        self.rt.frame(1.0 / 60.0);
        self.rt.pointer_down(x, y);
        self.wait(hold);
        for step in 1..=steps {
            self.rt.pointer_move(x + per_step * step as f32, y + per_step * step as f32);
            self.rt.frame(1.0 / 60.0);
        }
        let end = per_step * steps as f32;
        self.rt.pointer_up(x + end, y + end);
        self.rt.frame(1.0 / 60.0);
    }

    fn one_grid_in_points(&self) -> f32 {
        self.grid as f32 * self.per_nm
    }
}

#[test]
fn issue_feedback_2_a_zone_corner_pressed_beside_its_handle_moves_by_the_distance_the_pointer_travels() {
    let mut d = zone_corner();
    let before = d.corner();
    let per_step = d.one_grid_in_points();
    d.drag([7.0, 5.0], 0.0, 5, per_step);
    assert_eq!(d.corner(), before + V2::new(5 * d.grid, 5 * d.grid), "5 grid steps of the pointer are 5 grid steps of the corner, wherever on the handle it was pressed");
}

#[test]
fn issue_feedback_2_a_zone_corner_held_for_a_moment_before_the_drag_still_follows_the_pointer() {
    let mut d = zone_corner();
    let before = d.corner();
    let per_step = d.one_grid_in_points();
    d.drag([0.0, 0.0], 0.7, 5, per_step);
    assert_eq!(d.corner(), before + V2::new(5 * d.grid, 5 * d.grid), "a press that waits past the disambiguation delay still drags the corner");
}
