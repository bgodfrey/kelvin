use std::sync::atomic::{AtomicBool, Ordering};

use rune::{Anim, Beat, Curve, Easing, Spring, SpringPair, Transition};

pub const AT_ONCE: Spring = Spring::NONE;
pub const FAST: Spring = Spring::new(0.08, 0.0);
pub const MODERATE: Spring = Spring::new(0.16, 0.0);
pub const SLOW: Spring = Spring::new(0.17, 0.0);
pub const TIP_DELAY: f64 = 0.45;
pub const RING_SECS: f32 = 0.26;
pub const RING: Curve = Curve::tween(RING_SECS, Easing::EASE_OUT);
pub const TOUR_REVEAL_SECS: f32 = 0.32;
pub const TOUR_REVEAL: Curve = Curve::tween(TOUR_REVEAL_SECS, Easing::cubic(0.32, 0.0, 0.68, 1.0));

pub const BUSY_AFTER: f64 = 0.1;
pub const TIP_ENTER: f64 = 0.08;
pub const TIP_SCALE: f32 = 1.0;
pub const DISABLED_OPACITY: f32 = 0.45;
pub const FAST_EXIT: f32 = 0.06;
pub const MODERATE_EXIT: f32 = 0.12;
pub const HAND_OVER: f32 = 0.32;
const GONE: f32 = 0.0;
pub const LAND: &[Beat] = &[Beat::new(0.0).opacity(GONE).scale(0.9), Beat::new(0.18).opacity(1.0).scale(1.0).easing(Easing::EASE_OUT)];
pub const GLINT_ONCE: &[Beat] = &[Beat::new(0.0).opacity(GONE), Beat::new(0.12).opacity(1.0), Beat::new(1.4).opacity(1.0), Beat::new(2.0).opacity(GONE)];

static REDUCED: AtomicBool = AtomicBool::new(false);

pub fn set_reduced(on: bool) {
    REDUCED.store(on, Ordering::Relaxed);
}

pub fn reduced() -> bool {
    REDUCED.load(Ordering::Relaxed)
}

pub fn ring_pose(t: f32) -> (f32, f32) {
    let e = match RING {
        Curve::Tween { easing, .. } => easing.eval(t.clamp(0.0, 1.0)),
        _ => t.clamp(0.0, 1.0),
    };
    if reduced() { (1.0, 1.0) } else { (1.7 - 0.7 * e, e) }
}

pub fn exit_tween(duration: f32) -> Curve {
    Curve::tween(duration, Easing::EASE_IN)
}

pub fn flip(shown: bool) -> Anim {
    if shown { FAST.into() } else { exit_tween(FAST_EXIT).into() }
}

fn pair(enter: Spring, exit: f32) -> SpringPair {
    SpringPair::new(enter, Spring::new(exit, 0.0))
}

pub fn at_once() -> Transition {
    Transition::none()
}

pub fn hand_over() -> Transition {
    Transition::opacity().springs(SpringPair::new(Spring::NONE, Spring::new(HAND_OVER, 0.0)))
}

pub fn fade(enter: Spring, exit: f32) -> Transition {
    Transition::opacity().springs(pair(enter, exit))
}

pub fn enter_only(enter: Spring) -> Transition {
    Transition::opacity().springs(SpringPair::new(enter, Spring::NONE))
}

pub fn drawer_aside() -> Transition {
    fade(FAST, FAST_EXIT)
}

pub fn rise(enter: Spring, exit: f32, _dy: f32) -> Transition {
    fade(enter, exit)
}
