use kelvin_app::canvas::{STEP_POINTS, steady_factor};
use kelvin_render::model3d::camera::{ProjectionType, TrackBall};
use kelvin_render::model3d::glm;
use rune::{GesturePhase, MagnifyEvent, WheelEvent};

use super::WHEEL_ZOOM;

#[derive(Clone, Copy, PartialEq)]
enum Gesture {
    Pan,
    Orbit,
    Zoom,
}

#[derive(Default)]
pub(crate) struct Navigation {
    momentum: Option<Gesture>,
}

impl Navigation {
    pub fn stop(&mut self) {
        self.momentum = None;
    }

    pub fn pinch(&mut self, camera: &mut TrackBall, scale: f32, e: MagnifyEvent) -> bool {
        self.stop();
        zoom_about(camera, [e.x * scale, e.y * scale], 1.0 + e.delta)
    }

    pub fn wheel(&mut self, camera: &mut TrackBall, scale: f32, e: &WheelEvent) -> bool {
        let gesture = match (e.precise, e.mods.cmd, e.mods.alt) {
            (true, false, true) => Gesture::Orbit,
            (true, false, false) => Gesture::Pan,
            _ => Gesture::Zoom,
        };
        if e.momentum {
            let continues = self.momentum == Some(gesture);
            if e.phase == GesturePhase::Ended {
                self.stop();
            }
            if !continues {
                return false;
            }
        } else if e.dx != 0.0 || e.dy != 0.0 {
            self.momentum = (e.precise && gesture != Gesture::Orbit).then_some(gesture);
        }
        if !e.dx.is_finite() || !e.dy.is_finite() || (e.dx == 0.0 && e.dy == 0.0) {
            return false;
        }
        match gesture {
            Gesture::Pan => camera.pan_pixels([e.dx * scale, e.dy * scale]),
            Gesture::Orbit => {
                let [x, y] = camera.window_size.map(|v| f64::from(v) / 2.0);
                camera.orbit([x, y], [x + f64::from(e.dx * scale), y + f64::from(e.dy * scale)]);
            }
            Gesture::Zoom => {
                let factor = if e.precise {
                    steady_factor(f64::from(e.dy) / STEP_POINTS) as f32
                } else {
                    let rotation = if e.dy != 0.0 { e.dy } else { e.dx };
                    if rotation > 0.0 { WHEEL_ZOOM } else { 1.0 / WHEEL_ZOOM }
                };
                return zoom_about(camera, [e.x * scale, e.y * scale], factor);
            }
        }
        true
    }
}

pub(super) fn fit_zoom(camera: &TrackBall, scale: f32, board: &super::BoardAdapter) -> f32 {
    let [width, height] = camera.window_size.map(|v| v as f32 / scale);
    let room_x = width - 2.0 * crate::theme::space::EDGE;
    let room_y = height - 2.0 * crate::shell::frame::ABOVE_PALETTE;
    if room_x <= 0.0 || room_y <= 0.0 {
        return 1.0;
    }
    let size = board.board_size;
    let extent = (size.x as f32 / room_x).max(size.y as f32 / room_y) * board.biu_to_3d_units as f32;
    let face = if camera.projection_type == ProjectionType::Perspective { board.board_body_thickness_3du * 0.5 } else { 0.0 };
    let distance = extent * height / (2.0 * camera.frustum.tang) + face;
    (distance / -camera.camera_pos_init[2]).clamp(1.0, camera.max_zoom)
}

fn zoom_about(camera: &mut TrackBall, native: [f32; 2], factor: f32) -> bool {
    if !factor.is_finite() || factor <= 0.0 || !native.iter().all(|v| v.is_finite()) {
        return false;
    }
    let [width, height] = camera.window_size.map(|size| size as f32);
    let half_height = match camera.projection_type {
        ProjectionType::Ortho => glm::length(camera.camera_pos_init) * camera.zoom * camera.frustum.tang,
        ProjectionType::Perspective => -camera.camera_pos[2] * camera.frustum.tang,
    };
    let before = camera.zoom;
    if !camera.zoom(factor) {
        return false;
    }
    let applied = before / camera.zoom;
    let [ndc_x, ndc_y] = [2.0 * native[0] / width - 1.0, 1.0 - 2.0 * native[1] / height];
    let shift = 1.0 / applied - 1.0;
    camera.pan([ndc_x * camera.frustum.ratio * half_height * shift, ndc_y * half_height * shift, 0.0]);
    true
}
