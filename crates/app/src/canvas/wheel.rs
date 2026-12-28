// Port of KiCad 10.0.8 common/view/wx_view_controls.cpp (WX_VIEW_CONTROLS::onWheel) and common/view/zoom_controller.cpp: the wheel gestures of the canvas as the scroll settings of the preferences choose them.

use rune::WheelEvent;

pub const SHIFT: i32 = 306;
pub const ALT: i32 = 307;
pub const CONTROL: i32 = 308;

const ACCELERATION_TIMEOUT_MS: i64 = 500;
const MINIMUM_STEP: f64 = 1.05;
const DEFAULT_ACCELERATION_SCALE: f64 = 5.0;
const MANUAL_SCALE_FACTOR: f64 = 0.001;
const ROTATION_PER_POINT: f64 = if cfg!(target_os = "linux") { 1.0 } else { 3.0 };

const STEP: f64 = 1.2;
pub const NEUTRAL_ZOOM_SPEED: f64 = 5.0;
pub const STEP_POINTS: f64 = if cfg!(target_os = "linux") {
    120.0
} else if cfg!(target_os = "windows") {
    100.0
} else {
    40.0
};

pub fn steady_factor(steps: f64) -> f64 {
    (STEP.ln() * steps).exp()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DragAction {
    Pan,
    Zoom,
    Nothing,
}

impl DragAction {
    pub fn from_setting(value: i32) -> DragAction {
        match value {
            2 => DragAction::Pan,
            1 => DragAction::Zoom,
            _ => DragAction::Nothing,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ZoomController {
    Constant(f64),
    Accelerating(f64),
}

impl ZoomController {
    pub fn from_settings(speed_auto: bool, acceleration: bool, speed: i32) -> ZoomController {
        if speed_auto {
            if cfg!(target_os = "macos") {
                ZoomController::Constant(0.01)
            } else if cfg!(target_os = "linux") {
                ZoomController::Constant(0.002)
            } else if acceleration {
                ZoomController::Accelerating(DEFAULT_ACCELERATION_SCALE)
            } else {
                ZoomController::Constant(0.005)
            }
        } else if acceleration {
            ZoomController::Accelerating(f64::from(speed))
        } else {
            ZoomController::Constant(MANUAL_SCALE_FACTOR * f64::from(speed))
        }
    }

    pub fn scale_for_rotation(&self, rotation: i32, previous: Option<(i64, bool)>) -> f64 {
        match *self {
            ZoomController::Constant(scale) => {
                let rotation = rotation.clamp(-100, 100);
                let step = f64::from(rotation) * scale;
                if rotation > 0 { 1.0 + step } else { 1.0 / (1.0 - step) }
            }
            ZoomController::Accelerating(scale) => match previous {
                Some((elapsed_ms, was_positive)) if elapsed_ms < ACCELERATION_TIMEOUT_MS && (rotation > 0) == was_positive => {
                    let step = (2.05 * scale / 5.0 - (elapsed_ms / ACCELERATION_TIMEOUT_MS) as f64).max(MINIMUM_STEP);
                    if rotation < 0 { 1.0 / step } else { step }
                }
                _ => {
                    if rotation > 0 { MINIMUM_STEP } else { 1.0 / MINIMUM_STEP }
                }
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scroll {
    pub zoom: ZoomController,
    pub zoom_speed: f64,
    pub middle_drag: DragAction,
    pub right_drag: DragAction,
    pub zoom_modifier: i32,
    pub pan_horizontal_modifier: i32,
    pub reverse_zoom: bool,
    pub reverse_pan_horizontal: bool,
    pub horizontal_pan: bool,
    pub touchpad_pans: bool,
    pub steady: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gesture {
    Zoom(i32),
    ZoomSteps(f64),
    Pan(f64, f64),
}

impl Gesture {
    pub fn zooms(&self) -> bool {
        matches!(self, Gesture::Zoom(_) | Gesture::ZoomSteps(_))
    }
}

pub fn modifier_held(modifier: i32, mods: &rune::Mods) -> bool {
    match modifier {
        SHIFT => mods.shift,
        ALT => mods.alt,
        CONTROL => mods.ctrl || mods.cmd,
        _ => false,
    }
}

impl Scroll {
    pub const MOUSE: Scroll = Scroll { zoom: ZoomController::Constant(0.005), zoom_speed: 1.0, middle_drag: DragAction::Pan, right_drag: DragAction::Pan, zoom_modifier: 0, pan_horizontal_modifier: CONTROL, reverse_zoom: false, reverse_pan_horizontal: false, horizontal_pan: false, touchpad_pans: false, steady: None };

    pub fn gestures(&self, e: &WheelEvent) -> Vec<Gesture> {
        let mut gestures = Vec::new();
        let held = [(e.mods.shift, SHIFT), (e.mods.ctrl || e.mods.cmd, CONTROL), (e.mods.alt, ALT)];
        let modifiers = held.iter().filter(|(down, _)| *down).count();
        let modifier = held.iter().find(|(down, _)| *down).map_or(0, |(_, code)| *code);
        let swapped = e.mods.shift && self.zoom_modifier != SHIFT && e.dy == 0.0 && e.dx != 0.0;
        let dy = f64::from(if swapped { e.dx } else { e.dy });
        let touchpad = cfg!(target_os = "macos") && e.precise && self.touchpad_pans && self.zoom_modifier == 0;
        if touchpad && modifiers == 0 {
            if e.dx != 0.0 || e.dy != 0.0 {
                gestures.push(Gesture::Pan(f64::from(e.dx), dy));
            }
            return gestures;
        }
        let zoom_key = if touchpad { CONTROL } else { self.zoom_modifier };
        let zooms = dy != 0.0 && modifiers <= 1 && modifier == zoom_key;
        if e.dx != 0.0 && self.horizontal_pan && !swapped && !(zooms && self.steady.is_some()) {
            gestures.push(Gesture::Pan(f64::from(e.dx), 0.0));
        }
        if dy == 0.0 || modifiers > 1 {
            return gestures;
        }
        gestures.push(if zooms {
            if let Some(gain) = self.steady {
                let steps = dy / STEP_POINTS * gain;
                Gesture::ZoomSteps(if self.reverse_zoom { -steps } else { steps })
            } else {
                let rotation = (dy * ROTATION_PER_POINT).round() as i32;
                Gesture::Zoom(if self.reverse_zoom { -rotation } else { rotation })
            }
        } else if modifier == self.pan_horizontal_modifier {
            Gesture::Pan(if self.reverse_pan_horizontal { -dy } else { dy }, 0.0)
        } else {
            Gesture::Pan(0.0, dy)
        });
        gestures
    }
}

#[cfg(test)]
mod tests {
    use rune::Mods;

    use super::*;

    #[test]
    fn shift_wheel_that_the_platform_turned_sideways_pans_vertically_or_reversed_horizontally_as_set() {
        let sideways = WheelEvent::new(10.0, 0.0).mods(Mods { shift: true, ..Mods::default() });
        assert_eq!(Scroll::MOUSE.gestures(&sideways), [Gesture::Pan(0.0, 10.0)]);
        let reversed = Scroll { pan_horizontal_modifier: SHIFT, reverse_pan_horizontal: true, horizontal_pan: true, ..Scroll::MOUSE };
        assert_eq!(reversed.gestures(&sideways), [Gesture::Pan(-10.0, 0.0)]);
    }
}
