use super::State;
use super::keymap::Action;
use crate::theme::motion;

impl State {
    pub(super) fn zoom_by_step(&mut self, a: Action) {
        let view = self.ui.view.canvas();
        let at_pointer = matches!(a, Action::ZoomIn | Action::ZoomOut);
        let factor = self.zoom_step_factor(matches!(a, Action::ZoomIn | Action::V3dZoomInCenter));
        let pointer = if at_pointer { self.ui.pointer.map(|[point_x, point_y]| [f64::from(point_x), f64::from(point_y)]) } else { None };
        let canvas = &mut self.canvases[view];
        let inside = pointer.filter(|&[point_x, point_y]| point_x >= 0.0 && point_y >= 0.0 && point_x <= canvas.viewport()[0] && point_y <= canvas.viewport()[1]);
        let target = canvas.zoom_target(inside, factor, self.ui.common.input_center_on_zoom);
        if self.ui.by_key { canvas.jump_to(target) } else { canvas.fly_to(target, motion::MODERATE.into()) }
        if at_pointer && self.ui.common.input_center_on_zoom {
            let [width, height] = self.canvases[view].viewport();
            self.warp_pointer([width as f32 / 2.0, height as f32 / 2.0]);
        }
    }
}
