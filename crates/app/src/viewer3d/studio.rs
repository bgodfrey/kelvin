use crate::shell::explain::{ErrorKind, Explained, explain};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use kelvin_engine::pcb::layer::{PcbLayerId, B_MASK, B_SILKS, F_MASK, F_SILKS};
use kelvin_engine::pcb::model3d::viewer::board_adapter::{BoardAdapter, FOLLOW_PLOT_SETTINGS, LayerFlags};
use kelvin_engine::project::user_settings_dir;
use kelvin_engine::settings::layer_ids::{LAYER_3D_SILKSCREEN_BOTTOM, LAYER_3D_SILKSCREEN_TOP, LAYER_3D_SOLDERMASK_BOTTOM, LAYER_3D_SOLDERMASK_TOP};
use kelvin_render::model3d::camera::TrackBall;
use kelvin_render::export::Composition;
use kelvin_render::model3d::model_3d::ModelVertex;
use kelvin_render::model3d::pbr::{ModelArrays, PHOTO_SAMPLES};
use kelvin_render::model3d::spheres_gizmo::navigator_size;
use kelvin_render::model3d::turntable::turntable_camera;
use kelvin_render::model3d::pbr::{Backdrop, Instances, PlaceKey, Preset, Studio, StudioHeadless, StudioScene, View, instances, place_key};
use rune::{El, el, row, text};
use serde_json::{Value, json};

use super::Viewer3d;
use crate::shell::State;
use crate::shell::chrome::{Weight, button_if, pill};
use crate::shell::keymap::Action;
use crate::theme::{size as sizes, space, text as ty};
use crate::shell::feedback::Kind;

pub const STILL_SIZE: (u32, u32) = (3840, 2160);
pub const TURNTABLE_SIZE: (u32, u32) = (1920, 1080);
pub const TURNTABLE_FRAMES: u32 = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub studio: bool,
    pub preset: Preset,
}

impl Default for Look {
    fn default() -> Look {
        Look { studio: true, preset: Preset::default() }
    }
}

pub fn load(dir: &Path) -> Look {
    let settings = crate::kelvin_json::read(dir);
    let studio = settings.pointer("/viewer3d/look").and_then(Value::as_str) != Some("classic");
    let preset = settings.pointer("/viewer3d/lighting").and_then(Value::as_str).and_then(Preset::from_key).unwrap_or_default();
    Look { studio, preset }
}

pub fn save(dir: &Path, look: Look) -> Result<(), String> {
    crate::kelvin_json::update(dir, |settings| {
        settings["viewer3d"] = json!({ "look": if look.studio { "studio" } else { "classic" }, "lighting": look.preset.key() });
    })
}

pub fn at_start() -> Look {
    if crate::dialogs::session_only() {
        return Look::default();
    }
    user_settings_dir().map_or_else(Look::default, |dir| load(&dir))
}

const AS_MADE: [(i32, PcbLayerId); 4] = [(LAYER_3D_SOLDERMASK_TOP, F_MASK), (LAYER_3D_SOLDERMASK_BOTTOM, B_MASK), (LAYER_3D_SILKSCREEN_TOP, F_SILKS), (LAYER_3D_SILKSCREEN_BOTTOM, B_SILKS)];

pub(super) fn as_made_settings(adapter: &BoardAdapter) -> Option<(Vec<PcbLayerId>, LayerFlags)> {
    let mut visible = adapter.visible_layers();
    let missing: Vec<PcbLayerId> = AS_MADE.iter().filter(|(flag, _)| !visible.test(*flag)).map(|(_, layer)| *layer).collect();
    if adapter.cfg.current_layer_preset != FOLLOW_PLOT_SETTINGS || missing.is_empty() {
        return None;
    }
    for (flag, _) in AS_MADE {
        visible.set(flag, true);
    }
    Some((missing, visible))
}

pub struct StudioGpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub studio: Studio,
}

impl StudioGpu {
    pub fn offscreen(&self, size: (u32, u32)) -> StudioHeadless {
        StudioHeadless::on(self.device.clone(), self.queue.clone(), self.studio.share(&self.device), size)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shot {
    Still,
    Turntable,
}

#[derive(Clone, Default)]
struct Watch {
    done: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
    waker: Option<rune::Waker>,
}

impl Watch {
    fn done(&self) -> u32 {
        self.done.load(Ordering::Relaxed)
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    fn advance(&self) {
        self.done.fetch_add(1, Ordering::Relaxed);
        if let Some(wake) = &self.waker {
            wake();
        }
    }
}

type Taken = Result<Option<String>, Explained>;

pub struct Capture {
    pub shot: Shot,
    watch: Watch,
    seen: u32,
    result: Option<Receiver<Taken>>,
    blocks: bool,
    clearance: f32,
}

impl Capture {
    fn waiting(shot: Shot) -> Capture {
        Capture { shot, watch: Watch::default(), seen: 0, result: None, blocks: false, clearance: 0.0 }
    }
}

fn preset_of(action: Action) -> Option<Preset> {
    match action {
        Action::V3dLightingAuto => Some(Preset::Auto),
        Action::V3dLightingBlackGlass => Some(Preset::BlackGlass),
        Action::V3dLightingStone => Some(Preset::Stone),
        Action::V3dLightingSun => Some(Preset::Sun),
        Action::V3dLightingColour => Some(Preset::Colour),
        Action::V3dLightingPorcelain => Some(Preset::Porcelain),
        Action::V3dLightingDarkLab => Some(Preset::DarkLab),
        Action::V3dLightingWarmDesk => Some(Preset::WarmDesk),
        Action::V3dLightingDiagonal => Some(Preset::Diagonal),
        _ => None,
    }
}

pub fn lighting_action(preset: Preset) -> Action {
    match preset {
        Preset::Auto => Action::V3dLightingAuto,
        Preset::BlackGlass => Action::V3dLightingBlackGlass,
        Preset::Stone => Action::V3dLightingStone,
        Preset::Sun => Action::V3dLightingSun,
        Preset::Colour => Action::V3dLightingColour,
        Preset::Porcelain => Action::V3dLightingPorcelain,
        Preset::DarkLab => Action::V3dLightingDarkLab,
        Preset::WarmDesk => Action::V3dLightingWarmDesk,
        Preset::Diagonal => Action::V3dLightingDiagonal,
    }
}

fn free_path(dir: &Path, stem: &str, extension: &str) -> PathBuf {
    let first = dir.join(format!("{stem}.{extension}"));
    if !first.exists() {
        return first;
    }
    (2..).map(|n| dir.join(format!("{stem}-{n}.{extension}"))).find(|path| !path.exists()).expect("a free name exists")
}

struct Job {
    scene: Arc<StudioScene>,
    vertices: Vec<ModelVertex>,
    indices: Vec<u32>,
    composition: Option<Composition>,
    effects: kelvin_render::model3d::pbr::Effects,
    companion_fill: Option<u8>,
    dress_parts: bool,
    instances: Instances,
    key: PlaceKey,
    camera: TrackBall,
    preset: Preset,
    selection: [f32; 3],
}

#[cfg(windows)]
fn quiet(command: &mut std::process::Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn quiet(_: &mut std::process::Command) {}

pub fn fitted([view_x, view_y]: [i32; 2], frame: (u32, u32)) -> (u32, u32) {
    let (width, height) = (f64::from(view_x.max(1)), f64::from(view_y.max(1)));
    let scale = (f64::from(frame.0) / width).min(f64::from(frame.1) / height);
    (((width * scale).round() as u32).max(1), ((height * scale).round() as u32).max(1))
}

fn shoot(job: Job, size: (u32, u32), shot: Shot, dir: &Path, stem: &str, watch: &Watch) -> Taken {
    let mut camera = job.camera;
    camera.set_cur_window_size([size.0 as i32, size.1 as i32]);
    let arrays = || ModelArrays { vertices: &job.vertices, indices: &job.indices };
    let mut headless = StudioHeadless::new(&job.scene, arrays(), size);
    let mut photo = headless.photographer(&job.scene, arrays(), &job.instances, job.key.layers, job.dress_parts && shot == Shot::Still)
        .map_err(|reason| explain(ErrorKind::CannotWrite, &reason, Some(dir)))?;
    drop(headless);
    drop((job.vertices, job.indices));
    if shot == Shot::Still {
        if watch.cancelled() {
            return Ok(None);
        }
        let render = |photo: &mut kelvin_render::model3d::pbr::Photographer, camera: &TrackBall, close, start, span| {
            let view = View { camera, preset: job.preset, effects: job.effects, key: job.key.clone(), backdrop: Backdrop::Studio, selection: job.selection };
            photo.picture(&view, close, PHOTO_SAMPLES, |fraction| {
                if (start + fraction * span) as u32 > watch.done() {
                    watch.advance();
                }
                !watch.cancelled()
            }).map(|rgba| job.effects.png(&rgba, size))
        };
        let portion = if job.companion_fill.is_some() { 50.0 } else { 100.0 };
        let Some(png) = render(&mut photo, &camera, job.composition, 0.0, portion) else { return Ok(None) };
        let hero = if let Some(fill) = job.companion_fill {
            Composition::Hero.compose(&mut camera, &job.scene, &job.instances, fill, None)
                .map_err(|reason| explain(ErrorKind::CannotWrite, &reason, Some(dir)))?;
            let Some(close) = render(&mut photo, &camera, Some(Composition::Hero), 50.0, 50.0) else { return Ok(None) };
            Some(close)
        } else { None };
        if watch.cancelled() {
            return Ok(None);
        }
        let path = free_path(dir, &format!("{stem}-studio"), "png");
        std::fs::write(&path, png).map_err(|error| explain(ErrorKind::CannotWrite, &error.to_string(), Some(&path)))?;
        if let Some(bytes) = hero {
            let companion = free_path(dir, &format!("{stem}-studio-hero"), "png");
            std::fs::write(&companion, bytes).map_err(|error| explain(ErrorKind::CannotWrite, &error.to_string(), Some(&companion)))?;
            return Ok(Some(format!("{} and {}", path.display(), companion.display())));
        }
        return Ok(Some(path.display().to_string()));
    }
    camera = turntable_camera(camera, job.instances.bounds_min, job.instances.bounds_max, TURNTABLE_FRAMES);
    let folder = free_path(dir, &format!("{stem}-turntable"), "frames");
    let mut ffmpeg = std::process::Command::new("ffmpeg");
    ffmpeg
        .args(["-y", "-loglevel", "error", "-framerate", "30", "-i"])
        .arg(folder.join(format!("{stem}-%04d.png")))
        .args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "16", "-vf", "pad=ceil(iw/2)*2:ceil(ih/2)*2"])
        .arg(folder.join(format!("{stem}.mp4")))
        .stdin(std::process::Stdio::null());
    quiet(&mut ffmpeg);
    turntable(&folder, stem, watch, ffmpeg, |frame| {
        if frame > 0 {
            camera.rotate_z(std::f32::consts::TAU / TURNTABLE_FRAMES as f32);
        }
        let view = View { camera: &camera, preset: job.preset, effects: job.effects, key: job.key.clone(), backdrop: Backdrop::Studio, selection: job.selection };
        photo.picture(&view, None, PHOTO_SAMPLES, |_| !watch.cancelled()).map_or_else(Vec::new, |rgba| job.effects.png(&rgba, size))
    })
}

fn turntable(folder: &Path, stem: &str, watch: &Watch, encoder: std::process::Command, mut draw: impl FnMut(u32) -> Vec<u8>) -> Taken {
    let named = |error: std::io::Error| explain(ErrorKind::CannotWrite, &error.to_string(), Some(folder));
    std::fs::create_dir(folder).map_err(named)?;
    for frame in 0..TURNTABLE_FRAMES {
        if watch.cancelled() {
            std::fs::remove_dir_all(folder).map_err(named)?;
            return Ok(None);
        }
        let path = folder.join(format!("{stem}-{:04}.png", frame + 1));
        let png = draw(frame);
        if watch.cancelled() {
            watch.advance();
            std::fs::remove_dir_all(folder).map_err(named)?;
            return Ok(None);
        }
        std::fs::write(&path, png).map_err(|error| explain(ErrorKind::CannotWrite, &error.to_string(), Some(&path)))?;
        watch.advance();
    }
    match encode(encoder, watch) {
        Some(true) => Ok(Some(folder.join(format!("{stem}.mp4")).display().to_string())),
        Some(false) => Ok(Some(folder.display().to_string())),
        None => {
            std::fs::remove_dir_all(folder).map_err(named)?;
            Ok(None)
        }
    }
}

fn encode(mut encoder: std::process::Command, watch: &Watch) -> Option<bool> {
    if watch.cancelled() {
        return None;
    }
    let Ok(mut child) = encoder.spawn() else { return Some(false) };
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status.success()),
            Ok(None) if watch.cancelled() => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => return Some(false),
        }
    }
}

impl Viewer3d {
    pub fn capturing(&self) -> bool {
        self.capture.is_some()
    }

    pub(super) fn display_preset(&self) -> Preset {
        if !self.case_models.is_empty() && self.look.preset == Preset::Auto { Preset::Porcelain } else { self.look.preset }
    }

    pub fn studio_shown(&self) -> bool {
        self.look.studio && self.cfg.render_engine == 0
    }

    pub fn selection_color(&self) -> [f32; 3] {
        let color = &self.cfg.render_opengl_selection_color;
        [color.r as f32, color.g as f32, color.b as f32]
    }

    pub fn studio_key(&self, built: &super::Built, highlighted: &[usize]) -> PlaceKey {
        place_key(&built.adapter, &built.studio, highlighted)
    }

    pub fn studio_instances(&self, built: &super::Built, highlighted: &[usize]) -> (PlaceKey, Instances) {
        (self.studio_key(built, highlighted), instances(&built.adapter, &built.studio, highlighted))
    }

    pub fn capture_waits_for_gpu(&self) -> bool {
        self.capture.as_ref().is_some_and(|capture| capture.result.is_none())
    }
}

enum Launch {
    Started(Receiver<Taken>, Watch),
    Wait,
    Failed(&'static str),
}

impl State {
    fn set_look(&mut self, look: Look) {
        if look.studio && self.viewer3d.cfg.render_engine != 0 {
            self.viewer3d.set_cfg(|cfg| cfg.render_engine = 0);
            self.viewer3d.tracing.invalidate();
        }
        let before = self.viewer3d.shown_parts();
        self.viewer3d.look = look;
        if self.viewer3d.shown_parts() != before {
            self.refresh_model_parts();
        }
        if !crate::dialogs::session_only()
            && let Some(dir) = user_settings_dir()
            && let Err(reason) = save(&dir, look)
        {
            self.say(Kind::Refusal { near: None }, "3D look not saved", reason);
        }
    }

    pub(super) fn compose_studio(&mut self, preset: Preset, shot: Composition) {
        self.set_look(Look { studio: true, preset });
        self.viewer3d.moving = None;
        self.viewer3d.navigation.stop();
        if shot != Composition::Hero { self.viewer3d.studio_reference = None; }
        self.viewer3d.pending_shot = Some(shot);
    }

    pub(super) fn run_studio(&mut self, action: Action) -> bool {
        let look = self.viewer3d.look;
        match action {
            Action::V3dProduct | Action::V3dHero | Action::V3dMacro | Action::V3dEditorial => {
                self.compose_studio(look.preset, match action {
                    Action::V3dProduct => Composition::Product,
                    Action::V3dMacro => Composition::Macro,
                    Action::V3dEditorial => Composition::Editorial,
                    _ => Composition::Hero,
                });
            }
            Action::V3dStudioLook => self.set_look(Look { studio: true, ..look }),
            Action::V3dClassicLook => {
                self.viewer3d.pending_shot = None;
                self.set_look(Look { studio: false, ..look });
            }
            Action::V3dCaptureStill => self.start_studio_capture(Shot::Still),
            Action::V3dCaptureTurntable => self.start_studio_capture(Shot::Turntable),
            Action::V3dFetchModels => self.fetch_stock_models(),
            _ => match preset_of(action) {
                Some(preset) => {
                    let shot = if self.viewer3d.studio_shot == Composition::Hero { Composition::Hero } else { Composition::for_preset(preset) };
                    self.compose_studio(preset, shot);
                }
                None => return false,
            },
        }
        true
    }

    pub(super) fn studio_checked(&self, action: Action) -> Option<bool> {
        let viewer = &self.viewer3d;
        match action {
            Action::V3dStudioLook => Some(viewer.studio_shown()),
            Action::V3dClassicLook => Some(!viewer.studio_shown()),
            _ => preset_of(action).map(|preset| viewer.studio_shown() && viewer.look.preset == preset),
        }
    }

    fn start_studio_capture(&mut self, shot: Shot) {
        if self.viewer3d.capture.is_some() {
            self.say(Kind::Refusal { near: None }, "Studio capture", "A capture is still running.");
            return;
        }
        self.viewer3d.capture = Some(Capture::waiting(shot));
    }

    pub fn cancel_studio_capture(&mut self) {
        let Some(capture) = &self.viewer3d.capture else { return };
        if capture.result.is_some() {
            capture.watch.cancel.store(true, Ordering::Relaxed);
            return;
        }
        self.viewer3d.capture = None;
    }

    fn launch_studio_capture(&mut self, shot: Shot) -> Launch {
        let Some((path, _)) = self.engine.as_ref().and_then(|engine| engine.design().board.as_ref()) else {
            return Launch::Failed("Save the board first: a capture is written next to the board file.");
        };
        let dir = path.parent().unwrap_or(Path::new("")).to_path_buf();
        let stem = path.file_stem().map_or_else(|| "board".to_owned(), |stem| stem.to_string_lossy().into_owned());
        let viewer = &self.viewer3d;
        let Some(built) = viewer.built.as_ref() else { return Launch::Failed("There is no 3D view to capture.") };
        if viewer.studio_gpu.is_none() || viewer.pending_shot.is_some() {
            return Launch::Wait;
        }
        let (key, instances) = viewer.studio_instances(built, &[]);
        let size = fitted(viewer.camera.window_size, if shot == Shot::Still { STILL_SIZE } else { TURNTABLE_SIZE });
        let job = Job {
            scene: built.studio.clone(), instances, key, camera: viewer.camera.clone(), preset: viewer.look.preset, selection: viewer.selection_color(),
            vertices: built.lists.model_vertices.clone(), indices: built.lists.model_indices.clone(), composition: viewer.macro_lens.then_some(viewer.studio_shot), effects: viewer.effects,
            companion_fill: (viewer.studio_shot == Composition::Product).then_some(viewer.studio_fill), dress_parts: viewer.dress_parts,
        };
        let (send, result) = channel();
        let watch = Watch { waker: self.waker.clone(), ..Watch::default() };
        let seen = watch.clone();
        let started = std::thread::Builder::new().name("kelvin-studio-capture".into()).spawn(move || {
            let _ = send.send(shoot(job, size, shot, &dir, &stem, &seen));
            if let Some(waker) = &seen.waker {
                waker();
            }
        });
        if started.is_err() {
            return Launch::Failed("The capture thread could not start.");
        }
        Launch::Started(result, watch)
    }

    pub fn take_studio_capture(&mut self) -> bool {
        let Some(capture) = &self.viewer3d.capture else { return false };
        let shot = capture.shot;
        if capture.result.is_none() {
            let viewer = &self.viewer3d;
            if viewer.built.is_none() || viewer.building() || viewer.camera.window_size[0] <= 0 {
                if viewer.built.is_none() && !viewer.building() {
                    self.viewer3d.capture = None;
                    self.say(Kind::Refusal { near: None }, "Studio picture", "There is no 3D view to capture.");
                    return true;
                }
                return false;
            }
            match self.launch_studio_capture(shot) {
                Launch::Started(result, watch) => self.viewer3d.capture = Some(Capture { shot, watch, seen: 0, result: Some(result), blocks: rune::is_headless(), clearance: 0.0 }),
                Launch::Wait => return false,
                Launch::Failed(reason) => {
                    self.viewer3d.capture = None;
                    self.say(Kind::Refusal { near: None }, "Studio picture", format!("The studio picture could not be rendered: {}. Try again.", reason.trim_end_matches('.')));
                }
            }
            return true;
        }
        let clearance = clear_of_navigator(self);
        let Some(capture) = &mut self.viewer3d.capture else { return false };
        let moved = std::mem::replace(&mut capture.clearance, clearance) != clearance;
        let Some(result) = &capture.result else { return false };
        let received = if capture.blocks { result.recv().map_err(|_| TryRecvError::Disconnected) } else { result.try_recv() };
        let outcome = match received {
            Err(TryRecvError::Empty) => {
                let done = capture.watch.done();
                return (std::mem::replace(&mut capture.seen, done) != done) | moved;
            }
            Err(TryRecvError::Disconnected) => {
                self.viewer3d.capture = None;
                self.say(Kind::Refusal { near: None }, "Not done", "Capture failed. Try capturing the view again.");
                return true;
            }
            Ok(outcome) => outcome,
        };
        self.viewer3d.capture = None;
        match (outcome, shot) {
            (Ok(Some(path)), Shot::Still) => self.say(Kind::Info, "Picture saved", path),
            (Ok(Some(path)), Shot::Turntable) => self.say(Kind::Info, "Turntable saved", path),
            (Ok(None), _) => {}
            (Err(issue), shot) => {
                self.say_error(issue.retry(match shot {
                    Shot::Still => Action::V3dCaptureStill,
                    Shot::Turntable => Action::V3dCaptureTurntable,
                }));
            }
        }
        true
    }

    pub fn capture_scene(&mut self, shot: Shot, done: u32, cancelling: bool) {
        let (send, result) = channel();
        std::mem::forget(send);
        let watch = Watch { done: Arc::new(AtomicU32::new(done)), cancel: Arc::new(AtomicBool::new(cancelling)), waker: None };
        self.viewer3d.capture = Some(Capture { shot, watch, seen: done, result: Some(result), blocks: false, clearance: 0.0 });
    }
}

pub(super) fn progress(s: &State) -> Option<El> {
    let capture = s.viewer3d.capture.as_ref()?;
    let c = &s.theme.c;
    let done = capture.watch.done();
    let cancelling = capture.watch.cancelled();
    let (words, fraction) = match capture.shot {
        _ if cancelling => ("Cancelling\u{2026}".to_owned(), None),
        _ if capture.result.is_none() => ("Preparing the capture\u{2026}".to_owned(), None),
        Shot::Still => (format!("Rendering 4K picture {done}%"), Some(done as f32 / 100.0)),
        Shot::Turntable if done < TURNTABLE_FRAMES => (format!("Rendering turntable {done} / {TURNTABLE_FRAMES}"), Some(done as f32 / TURNTABLE_FRAMES as f32)),
        Shot::Turntable => ("Encoding the video\u{2026}".to_owned(), None),
    };
    let cancel = button_if(&s.theme.kit, "studio-capture-cancel", "Cancel", Weight::Secondary, !cancelling).on_press(State::cancel_studio_capture);
    let bar = rune_kit::Progress::new(fraction).build(&s.theme.kit).label("Capture progress").w(sizes::COLUMN_L);
    let content = pill(c)
        .key("studio-capture")
        .pl(space::ROW_PAD + space::STRIP_GAP)
        .pr(space::STRIP_PAD)
        .gap(space::ROW_PAD + space::STRIP_GAP)
        .role("group")
        .label("Studio capture")
        .child(text(words).font(ty::FIGURE).color(c.ink).min_w(sizes::COLUMN_XL))
        .child(bar)
        .child(cancel);
    let place = row().key("studio-capture-place").pin(Some(0.0), None, Some(0.0), Some(crate::shell::frame::ABOVE_PALETTE));
    Some(place.child(el().grow(1.0).min_w(clear_of_navigator(s))).child(content).child(el().grow(1.0).min_w(space::EDGE)))
}

fn clear_of_navigator(s: &State) -> f32 {
    navigator_clearance(&s.viewer3d, s.viewer3d.camera.window_size[1])
}

pub(super) fn navigator_clearance(viewer: &Viewer3d, height: i32) -> f32 {
    if !viewer.cfg.render_show_navigator || viewer.cfg.render_engine != 0 {
        return space::EDGE;
    }
    navigator_size(height) as f32 / viewer.scale + space::BUTTON_GAP
}
