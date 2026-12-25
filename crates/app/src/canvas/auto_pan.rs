// Port of KiCad 10.0.8 common/view/wx_view_controls.cpp (WX_VIEW_CONTROLS::handleAutoPanning, onTimer): the view pans while a tool holds the pointer at the edge of the canvas.

use super::Canvas;

const ZONE_FRACTION: f64 = 0.06;
const ZONE_MIN: f64 = 32.0;
const ZONE_MAX: f64 = 72.0;
const HOLD_ZONES: f64 = 2.0;
const FULL_SPEED_POINTS_PER_SECOND: f64 = 800.0;
const MAX_STEP_SECONDS: f64 = 0.05;

fn auto_pan_zone([width, height]: [f64; 2]) -> f64 {
    let smaller = width.min(height);
    (ZONE_FRACTION * smaller).clamp(ZONE_MIN, ZONE_MAX).min(smaller / 2.0).max(0.0)
}

pub fn auto_pan_vector(point: [f64; 2], viewport: [f64; 2]) -> [f64; 2] {
    let zone = auto_pan_zone(viewport);
    let depth = |distance: f64| if zone > 0.0 { (1.0 - distance / zone).clamp(0.0, 1.0) } else { 0.0 };
    let along = |at: f64, size: f64| depth(size - at).powi(2) - depth(at).powi(2);
    [along(point[0], viewport[0]), along(point[1], viewport[1])]
}

pub fn edge_hold(point: [f64; 2], viewport: [f64; 2]) -> Option<[f64; 2]> {
    let reach = HOLD_ZONES * auto_pan_zone(viewport);
    let sides = [(point[0], 0), (viewport[0] - point[0], 1), (point[1], 2), (viewport[1] - point[1], 3)];
    let (distance, side) = sides.into_iter().min_by(|a, b| a.0.total_cmp(&b.0))?;
    if distance > reach {
        return None;
    }
    let [inside_x, inside_y] = [point[0].clamp(0.0, viewport[0]), point[1].clamp(0.0, viewport[1])];
    Some(match side {
        0 => [0.0, inside_y],
        1 => [viewport[0], inside_y],
        2 => [inside_x, 0.0],
        _ => [inside_x, viewport[1]],
    })
}

impl Canvas {
    pub fn set_auto_pan(&mut self, [direction_x, direction_y]: [f64; 2], acceleration: i32) {
        let speed = FULL_SPEED_POINTS_PER_SECOND * (0.5 + f64::from(acceleration) / 5.0);
        self.auto_pan = [direction_x * speed, direction_y * speed];
    }

    pub fn auto_pan_step(&mut self, clock: f64) -> bool {
        if self.auto_pan == [0.0; 2] {
            self.auto_panned_at = None;
            return false;
        }
        let seconds = self.auto_panned_at.map_or(0.0, |last| (clock - last).clamp(0.0, MAX_STEP_SECONDS));
        self.auto_panned_at = Some(clock);
        self.flight = None;
        self.center = [
            self.center[0] + self.mirror_x() * self.auto_pan[0] * seconds / self.points_per_nm,
            self.center[1] + self.auto_pan[1] * seconds / self.points_per_nm,
        ];
        true
    }
}
