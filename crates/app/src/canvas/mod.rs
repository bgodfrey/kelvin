mod auto_pan;
mod compositor;
pub mod guides;
pub mod picture;
mod timer;
mod wheel;

use kelvin_engine::geom::V2;
use kelvin_render::{Camera, Renderer, Scene, Stager, Turn, fit_margin_px};
use rune::compose::DeviceKey;
use rune::{Curve, Drag, El, GesturePhase, MagnifyEvent, Phase, PointerButton, Tx, WheelEvent};

pub use auto_pan::{auto_pan_vector, edge_hold};
pub use compositor::{CanvasCompositor, slot_rect};
pub use wheel::{DragAction, Gesture, NEUTRAL_ZOOM_SPEED, STEP_POINTS, Scroll, ZoomController, modifier_held, steady_factor};

pub const CANVAS_MARK: u32 = 0x6B76;
pub const MIN_POINTS_PER_NM: f64 = 1e-7;
pub const MAX_POINTS_PER_NM: f64 = 20.0;
const COAST_SECONDS: f64 = 0.14;
const COAST_STOP_POINTS_PER_SECOND: f64 = 4.0;
const COAST_START_POINTS_PER_SECOND: f64 = 900.0;
const COAST_LIMIT_POINTS_PER_SECOND: f64 = 4000.0;
const VELOCITY_WINDOW_SECONDS: f64 = 0.1;
const FLIGHT_SETTLED: f32 = 0.001;

#[derive(Clone, Copy, Debug, Default)]
pub struct Timing {
    pub scene_gpu_ms: f32,
    pub ui_gpu_ms: f32,
    pub encode_cpu_ms: f32,
    pub upload_cpu_ms: f32,
    pub readings: u64,
    pub clipped: Option<kelvin_render::Overflow>,
}

#[derive(Clone, Copy, Debug)]
struct Flight {
    curve: Curve,
    from: ([f64; 2], f64),
    to: ([f64; 2], f64),
    started: Option<f64>,
}

#[derive(Clone)]
pub struct GpuParts {
    pub key: DeviceKey,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub format: wgpu::TextureFormat,
}

impl GpuParts {
    pub fn renderer(&self) -> Renderer {
        let mut renderer = Renderer::new(&self.device);
        renderer.prepare_targets(&self.device, self.format);
        renderer
    }

    pub fn uploaded(&self, mut renderer: Renderer, scene: &mut Scene) -> Prepared {
        renderer.stager(&self.device, &self.queue).stage_whole(scene);
        renderer.sync(&self.device, &self.queue, scene);
        Prepared { key: self.key, renderer }
    }
}

pub struct Prepared {
    key: DeviceKey,
    renderer: Renderer,
}

pub struct Canvas {
    pub scene: Scene,
    pub gpu: Option<GpuParts>,
    pub prepared: Option<Prepared>,
    pub capture: Option<picture::Capture>,
    pub drawn_whole: bool,
    pub stager: Option<Stager>,
    pub center: [f64; 2],
    pub fitted: bool,
    pub points_per_nm: f64,
    pub rotation_deg: f64,
    pub pixels_per_point: f64,
    pub timing: Timing,
    pub calm: bool,
    smooth: bool,
    viewport: [f64; 2],
    grab: Option<[f64; 2]>,
    trail: Vec<(f64, [f64; 2])>,
    velocity: [f64; 2],
    coasted_at: f64,
    flight: Option<Flight>,
    fit: Option<(V2, V2, Insets)>,
    pin: Option<([f64; 2], [f64; 2])>,
    wheel: Option<(f64, bool)>,
    scrolling: Option<bool>,
    zoom_drag: Option<f64>,
    auto_pan: [f64; 2],
    auto_panned_at: Option<f64>,
}

pub type Insets = [f64; 4];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Touch {
    Zoom,
    PanStart,
    PanEnd,
}

impl Canvas {
    pub fn new(scene: Scene, center: [f64; 2], points_per_nm: f64) -> Canvas {
        Canvas {
            scene,
            gpu: None,
            prepared: None,
            capture: None,
            drawn_whole: false,
            stager: None,
            center,
            fitted: false,
            points_per_nm,
            rotation_deg: 0.0,
            pixels_per_point: 1.0,
            timing: Timing::default(),
            calm: false,
            smooth: true,
            viewport: [0.0; 2],
            grab: None,
            trail: Vec::new(),
            velocity: [0.0; 2],
            coasted_at: 0.0,
            flight: None,
            fit: None,
            pin: None,
            wheel: None,
            scrolling: None,
            zoom_drag: None,
            auto_pan: [0.0; 2],
            auto_panned_at: None,
        }
    }

    pub fn fit(&mut self, min: V2, max: V2, insets: Insets) {
        if self.viewport[0] > 0.0 {
            self.jump_to(self.framing(min, max, insets));
        }
        self.fit = Some((min, max, insets));
    }

    pub fn camera(&self, pixels_per_point: f64) -> Camera {
        Camera { center: self.center, pixels_per_nm: self.points_per_nm * pixels_per_point, rotation_deg: self.rotation_deg }
    }

    pub fn viewport(&self) -> [f64; 2] {
        self.viewport
    }

    pub fn set_viewport(&mut self, viewport: [f64; 2]) {
        self.viewport = viewport;
        self.recentre();
        if viewport[0] > 0.0
            && let Some((min, max, insets)) = self.fit.take() {
            self.jump_to(self.framing(min, max, insets));
        }
    }

    fn mirror_x(&self) -> f64 {
        if self.scene.mirror { -1.0 } else { 1.0 }
    }

    pub fn turn(&self) -> Turn {
        Turn::degrees(self.rotation_deg)
    }

    pub fn offset_to_world(&self, [across, down]: [f64; 2]) -> [f64; 2] {
        let [x, y] = self.turn().undo([self.mirror_x() * across, down]);
        [x / self.points_per_nm, y / self.points_per_nm]
    }

    fn from_middle(&self, point: [f64; 2]) -> [f64; 2] {
        [point[0] - self.viewport[0] / 2.0, point[1] - self.viewport[1] / 2.0]
    }

    pub fn world_direction(&self, [across, down]: [f64; 2]) -> [f64; 2] {
        self.turn().undo([self.mirror_x() * across, down])
    }

    pub fn grid_direction(&self, dx: i8, dy: i8) -> [i8; 2] {
        let turn = Turn::degrees((self.rotation_deg / 90.0).round() * 90.0);
        let [x, y] = turn.undo([self.mirror_x() * f64::from(dx), f64::from(dy)]);
        [x as i8, y as i8]
    }

    pub fn world_at(&self, point: [f64; 2]) -> [f64; 2] {
        let [x, y] = self.offset_to_world(self.from_middle(point));
        [self.center[0] + x, self.center[1] + y]
    }

    pub fn world_bounds(&self, [x0, y0, x1, y1]: [f64; 4]) -> ([f64; 2], [f64; 2]) {
        let corners = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]].map(|point| self.world_at(point));
        let lo = corners.into_iter().fold([f64::INFINITY; 2], |a, b| [a[0].min(b[0]), a[1].min(b[1])]);
        let hi = corners.into_iter().fold([f64::NEG_INFINITY; 2], |a, b| [a[0].max(b[0]), a[1].max(b[1])]);
        (lo, hi)
    }

    pub fn unmirrored_at(&self, world: [f64; 2]) -> [f64; 2] {
        let [x, y] = self.turn().apply([world[0] - self.center[0], world[1] - self.center[1]]);
        [x * self.points_per_nm + self.viewport[0] / 2.0, y * self.points_per_nm + self.viewport[1] / 2.0]
    }

    pub fn screen_at(&self, world: [f64; 2]) -> [f64; 2] {
        let [x, y] = self.turn().apply([world[0] - self.center[0], world[1] - self.center[1]]);
        [self.viewport[0] / 2.0 + self.mirror_x() * x * self.points_per_nm, self.viewport[1] / 2.0 + y * self.points_per_nm]
    }

    pub fn flip_view(&mut self) {
        let ([x, y], scale) = self.destination();
        self.cancel_navigation();
        self.jump_to(([-x, y], scale));
        self.rotation_deg = normalized_degrees(-self.rotation_deg);
    }

    pub fn rotate_to(&mut self, degrees: f64, pivot: [f64; 2]) {
        self.land();
        self.cancel_navigation();
        let fixed = self.world_at(pivot);
        self.fitted = false;
        self.fit = None;
        self.pin = None;
        self.rotation_deg = normalized_degrees(degrees);
        let [x, y] = self.offset_to_world(self.from_middle(pivot));
        self.center = [fixed[0] - x, fixed[1] - y];
    }

    pub fn framing(&self, min: V2, max: V2, insets: Insets) -> ([f64; 2], f64) {
        let [left, top, right, bottom] = insets;
        let available = [self.viewport[0] - left - right, self.viewport[1] - top - bottom];
        let [across, down] = self.turn().span([f64::from(max.x) - f64::from(min.x), f64::from(max.y) - f64::from(min.y)]);
        let spread = V2::new(across.round() as i32, down.round() as i32);
        let zoom = fit_scale(V2::ZERO, spread, available, fit_margin_px(available));
        (self.centring(min, max, insets, zoom), zoom)
    }

    pub fn centring(&self, min: V2, max: V2, insets: Insets, zoom: f64) -> [f64; 2] {
        let [left, top, right, bottom] = insets;
        let [x, y] = self.turn().undo([self.mirror_x() * (left - right) / 2.0 / zoom, (top - bottom) / 2.0 / zoom]);
        [(f64::from(min.x) + f64::from(max.x)) / 2.0 - x, (f64::from(min.y) + f64::from(max.y)) / 2.0 - y]
    }

    pub fn pin_to(&mut self, world: [f64; 2], at: [f64; 2], points_per_nm: f64) {
        self.jump_to((self.center, points_per_nm));
        self.pin = Some((world, at));
        self.recentre();
    }

    pub fn pinned(&self) -> bool {
        self.pin.is_some()
    }

    fn recentre(&mut self) {
        let Some((world, at)) = self.pin else { return };
        let [x, y] = self.offset_to_world(self.from_middle(at));
        self.center = [world[0] - x, world[1] - y];
    }

    pub fn jump_to(&mut self, (center, points_per_nm): ([f64; 2], f64)) {
        self.stop_momentum();
        self.fit = None;
        self.pin = None;
        self.flight = None;
        self.center = center;
        self.points_per_nm = points_per_nm;
    }

    pub fn flying(&self) -> bool {
        self.flight.is_some()
    }

    pub fn land(&mut self) {
        if let Some(flight) = self.flight.take() {
            self.velocity = [0.0; 2];
            (self.center, self.points_per_nm) = flight.to;
        }
    }

    pub fn destination(&self) -> ([f64; 2], f64) {
        self.flight.map_or((self.center, self.points_per_nm), |flight| flight.to)
    }

    pub fn fly_to(&mut self, (center, points_per_nm): ([f64; 2], f64), curve: Curve) {
        self.stop_momentum();
        self.fit = None;
        self.pin = None;
        if !self.smooth {
            self.jump_to((center, points_per_nm));
            return;
        }
        self.flight = Some(Flight { curve, from: (self.center, self.points_per_nm), to: (center, points_per_nm), started: None });
    }

    pub fn set_smooth(&mut self, on: bool) {
        self.smooth = on;
        if !on {
            self.velocity = [0.0; 2];
            self.land();
        }
    }

    fn halt(&mut self) {
        self.velocity = [0.0; 2];
    }

    pub fn zoom_about(&mut self, point: [f64; 2], factor: f64) {
        self.fitted = false;
        self.fit = None;
        self.pin = None;
        self.halt();
        self.flight = None;
        let [fixed_x, fixed_y] = self.world_at(point);
        self.points_per_nm = (self.points_per_nm * factor).clamp(MIN_POINTS_PER_NM, MAX_POINTS_PER_NM);
        let [x, y] = self.offset_to_world(self.from_middle(point));
        self.center = [fixed_x - x, fixed_y - y];
    }

    pub fn zoom_target(&self, point: Option<[f64; 2]>, factor: f64, center_on_point: bool) -> ([f64; 2], f64) {
        let points_per_nm = (self.points_per_nm * factor).clamp(MIN_POINTS_PER_NM, MAX_POINTS_PER_NM);
        let Some(point) = point else { return (self.center, points_per_nm) };
        let fixed = self.world_at(point);
        if center_on_point {
            return (fixed, points_per_nm);
        }
        let [x, y] = self.offset_to_world(self.from_middle(point));
        let shrink = self.points_per_nm / points_per_nm;
        ([fixed[0] - x * shrink, fixed[1] - y * shrink], points_per_nm)
    }

    pub fn zoom_by_rotation(&mut self, point: [f64; 2], rotation: i32, controller: ZoomController, clock: f64) {
        if rotation == 0 { return; }
        let previous = self.wheel.map(|(at, positive)| (((clock - at) * 1000.0) as i64, positive));
        self.wheel = Some((clock, rotation > 0));
        self.zoom_about(point, controller.scale_for_rotation(rotation, previous));
    }

    pub fn stop_momentum(&mut self) {
        self.halt();
        self.scrolling = None;
        self.wheel = None;
    }

    pub fn cancel_navigation(&mut self) {
        self.stop_momentum();
        self.grab = None;
        self.trail.clear();
        self.zoom_drag = None;
        self.set_auto_pan([0.0; 2], 0);
    }

    pub fn scroll_by(&mut self, e: &WheelEvent, settings: &Scroll, clock: f64) {
        if ![e.x, e.y, e.dx, e.dy].into_iter().all(f32::is_finite) {
            self.stop_momentum();
            return;
        }
        if !e.momentum && e.phase == GesturePhase::Began { self.stop_momentum(); }
        let gestures = settings.gestures(e);
        let zooms = gestures.iter().any(Gesture::zooms);
        if e.momentum {
            let continues = self.scrolling == Some(zooms) && !gestures.is_empty();
            if e.phase == GesturePhase::Ended {
                self.scrolling = None;
            }
            if !continues {
                return;
            }
        } else if !gestures.is_empty() {
            if !zooms { self.wheel = None; }
            self.scrolling = e.precise.then_some(zooms);
        }
        let point = [f64::from(e.x), f64::from(e.y)];
        for gesture in gestures {
            match gesture {
                Gesture::Zoom(rotation) => self.zoom_by_rotation(point, rotation, settings.zoom, clock),
                Gesture::ZoomSteps(steps) if steps.is_finite() => self.zoom_about(point, steady_factor(steps)),
                Gesture::ZoomSteps(_) => {}
                Gesture::Pan(dx, dy) => self.pan_by(dx, dy),
            }
        }
    }

    pub fn pinch_by(&mut self, e: &MagnifyEvent) {
        self.stop_momentum();
        let factor = 1.0 + f64::from(e.delta);
        if e.x.is_finite() && e.y.is_finite() && factor.is_finite() && factor > 0.0 && factor != 1.0 {
            self.zoom_about([f64::from(e.x), f64::from(e.y)], factor);
        }
    }

    pub fn pan_by(&mut self, dx: f64, dy: f64) {
        self.fitted = false;
        self.fit = None;
        self.pin = None;
        self.halt();
        self.flight = None;
        let [x, y] = self.offset_to_world([dx, dy]);
        self.center = [self.center[0] - x, self.center[1] - y];
    }

    pub fn zoom_drag(&mut self, drag: &Drag, zoom_speed: f64) {
        match drag.phase {
            Phase::Down => {
                self.fitted = false;
                self.fit = None;
                self.pin = None;
                self.flight = None;
                self.zoom_drag = Some(1.0);
            }
            Phase::Move => {
                let Some(applied) = self.zoom_drag else { return };
                let wanted = (-f64::from(drag.dy) * zoom_speed * 0.001).exp();
                self.zoom_about([f64::from(drag.start_x), f64::from(drag.start_y)], wanted / applied);
                self.zoom_drag = Some(wanted);
            }
            Phase::Up => self.zoom_drag = None,
        }
    }

    pub fn drag(&mut self, drag: &Drag, clock: f64) {
        match drag.phase {
            Phase::Down => {
                self.fitted = false;
                self.fit = None;
                self.pin = None;
                self.flight = None;
                self.grab = Some(self.center);
                self.velocity = [0.0; 2];
                self.trail.clear();
                self.trail.push((clock, self.center));
            }
            Phase::Move => {
                let Some(start) = self.grab else { return };
                let [x, y] = self.offset_to_world([f64::from(drag.dx), f64::from(drag.dy)]);
                self.center = [start[0] - x, start[1] - y];
                self.trail.push((clock, self.center));
                self.trail.retain(|(t, _)| clock - t <= VELOCITY_WINDOW_SECONDS);
            }
            Phase::Up => {
                self.grab = None;
                self.trail.retain(|(t, _)| clock - t <= VELOCITY_WINDOW_SECONDS);
                if let (Some(first), Some(last)) = (self.trail.first(), self.trail.last()) {
                    let dt = clock - first.0;
                    if dt > 0.0 && !drag.cancelled() && !self.calm {
                        self.velocity = released([(last.1[0] - first.1[0]) / dt, (last.1[1] - first.1[1]) / dt], self.points_per_nm, self.smooth);
                        self.coasted_at = clock;
                    }
                }
                self.trail.clear();
            }
        }
    }

    pub fn step(&mut self, clock: f64) -> bool {
        let flying = self.fly(clock);
        self.coast(clock) || flying
    }

    fn fly(&mut self, clock: f64) -> bool {
        if self.calm || !self.smooth {
            self.land();
        }
        let Some(flight) = self.flight.as_mut() else { return false };
        let started = *flight.started.get_or_insert(clock);
        let t = (clock - started) as f32;
        let (p, v) = match flight.curve {
            Curve::Spring(spring) => spring.sample(0.0, 0.0, 1.0, t),
            Curve::Tween { duration, easing } => {
                let x = (t / duration).clamp(0.0, 1.0);
                let (y, slope) = easing.eval_with_slope(x);
                (y, if x >= 1.0 { 0.0 } else { slope / duration })
            }
            _ => (1.0, 0.0),
        };
        let p = f64::from(p);
        let (from, to) = (flight.from, flight.to);
        self.center = [from.0[0] + (to.0[0] - from.0[0]) * p, from.0[1] + (to.0[1] - from.0[1]) * p];
        self.points_per_nm = (from.1.ln() + (to.1.ln() - from.1.ln()) * p).exp();
        if (1.0 - p).abs() < f64::from(FLIGHT_SETTLED) && v.abs() < FLIGHT_SETTLED {
            self.center = to.0;
            self.points_per_nm = to.1;
            self.flight = None;
            return false;
        }
        true
    }

    fn coast(&mut self, clock: f64) -> bool {
        let speed = self.velocity[0].hypot(self.velocity[1]) * self.points_per_nm;
        if self.grab.is_some() || speed < COAST_STOP_POINTS_PER_SECOND {
            self.velocity = [0.0; 2];
            return false;
        }
        let dt = (clock - self.coasted_at).max(0.0);
        self.coasted_at = clock;
        let kept = (-dt / COAST_SECONDS).exp();
        let travelled = COAST_SECONDS * (1.0 - kept);
        self.center = [self.center[0] + self.velocity[0] * travelled, self.center[1] + self.velocity[1] * travelled];
        self.velocity = [self.velocity[0] * kept, self.velocity[1] * kept];
        true
    }
}

fn released(velocity: [f64; 2], points_per_nm: f64, smooth: bool) -> [f64; 2] {
    let speed = velocity[0].hypot(velocity[1]) * points_per_nm;
    if !smooth || speed < COAST_START_POINTS_PER_SECOND {
        return [0.0; 2];
    }
    let kept = (speed - COAST_START_POINTS_PER_SECOND).min(COAST_LIMIT_POINTS_PER_SECOND) / speed;
    [velocity[0] * kept, velocity[1] * kept]
}

pub fn normalized_degrees(degrees: f64) -> f64 {
    let turned = if degrees.is_finite() { degrees.rem_euclid(360.0) } else { 0.0 };
    let turned = if turned > 180.0 { turned - 360.0 } else { turned };
    if turned.abs() < 1e-9 { 0.0 } else { turned }
}

pub fn fit_scale(min: V2, max: V2, [width, height]: [f64; 2], margin: f64) -> f64 {
    let [across, down] = [f64::from(max.x) - f64::from(min.x), f64::from(max.y) - f64::from(min.y)];
    let [room_x, room_y] = [(width - 2.0 * margin).max(1.0), (height - 2.0 * margin).max(1.0)];
    (room_x / across.max(1.0)).min(room_y / down.max(1.0)).clamp(MIN_POINTS_PER_NM, MAX_POINTS_PER_NM)
}

pub fn slot<S: 'static>(index: usize, access: fn(&mut S) -> &mut [Canvas], primary: fn(&mut S, &Drag, &mut Tx)) -> El {
    slot_scrolling(index, access, primary, |_| Scroll::MOUSE, |_, _| false)
}

pub fn slot_scrolling<S: 'static>(index: usize, access: fn(&mut S) -> &mut [Canvas], primary: fn(&mut S, &Drag, &mut Tx), scroll: fn(&S) -> Scroll, touch: fn(&mut S, Touch) -> bool) -> El {
    rune::effect(CANVAS_MARK + index as u32)
        .w_full()
        .h_full()
        .pointer_buttons([PointerButton::Middle, PointerButton::Secondary])
        .on_wheel(move |s: &mut S, e: WheelEvent, tx: &mut Tx| {
            let settings = scroll(s);
            access(s)[index].scroll_by(&e, &settings, tx.clock());
            if !touch(s, Touch::Zoom) {
                tx.live_only();
            }
            true
        })
        .on_magnify(move |s: &mut S, e: MagnifyEvent, tx: &mut Tx| {
            access(s)[index].pinch_by(&e);
            if !touch(s, Touch::Zoom) {
                tx.live_only();
            }
            true
        })
        .on_drag(move |s: &mut S, d: &mut Drag, tx: &mut Tx| {
            let button = tx.button();
            if matches!(button, PointerButton::Middle | PointerButton::Secondary) {
                let settings = scroll(s);
                let action = if button == PointerButton::Middle { settings.middle_drag } else { settings.right_drag };
                if d.phase == Phase::Down {
                    access(s)[index].stop_momentum();
                }
                match action {
                    DragAction::Pan => access(s)[index].drag(d, tx.clock()),
                    DragAction::Zoom => access(s)[index].zoom_drag(d, settings.zoom_speed),
                    DragAction::Nothing => {}
                }
                let edge = match (action, d.phase) {
                    (DragAction::Pan, Phase::Down) => Some(Touch::PanStart),
                    (DragAction::Pan, Phase::Up) => Some(Touch::PanEnd),
                    _ => None,
                };
                if !edge.is_some_and(|edge| touch(s, edge)) {
                    tx.live_only();
                }
            } else {
                if d.phase == Phase::Down {
                    access(s)[index].stop_momentum();
                }
                primary(s, d, tx);
            }
        })
}

