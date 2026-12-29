// Port of KiCad 10.0.8 3d-viewer/3d_canvas/eda_3d_canvas.cpp (SetView3D, the mouse handlers, DisplayStatus),
// common/gal/hidpi_gl_3D_canvas.cpp (OnMouseMoveCamera, OnMouseWheelCamera), 3d-viewer/3d_viewer/tools/
// eda_3d_controller.cpp (the actions of the 3D viewer), 3d-viewer/3d_viewer/eda_3d_viewer_frame.cpp (LoadSettings,
// NewDisplay, setupUIConditions), 3d-viewer/dialogs/appearance_controls_3D.cpp (OnLayerVisibilityChanged for the
// model layers) and 3d-viewer/3d_rendering/raytracing/shapes3D/bbox_3d_ray.cpp (BBOX_3D::Intersect): the 3D view of
// the open board.

use crate::shell::feedback::Kind;

pub mod appearance;
mod export;
pub mod export_dialog;
mod look_bar;
mod named_save;
pub mod models_panel;
pub mod select_model;
pub(crate) mod navlib;
pub(crate) mod spnav;
mod gpu;
pub mod preview;
mod raytrace;
mod stage;
pub(crate) mod navigation;
mod parts;
pub use parts::Parts;
mod stand_ins;
pub mod stock_models;
pub mod studio;
pub mod strip;
mod viewports;
pub mod switcher;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Instant;

use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::export::vrml::loaded_board;
use kelvin_engine::pcb::export::{Reporter, Severity};
use kelvin_engine::pcb::item_bbox::footprint_bbox;
use kelvin_engine::pcb::model3d::cache::ModelCache;
use kelvin_engine::pcb::model3d::resolver::model_key;
use kelvin_engine::pcb::model3d::stock;
use kelvin_engine::pcb::model3d::viewer::board_item_ref::BoardItemRef;
use kelvin_engine::pcb::net_settings::NetSettings;
use kelvin_engine::pcb::track::BoardTrack;
use kelvin_engine::pcb::model3d::viewer::board_adapter::{BoardAdapter, DEFAULT_BACKGROUND_BOT, DEFAULT_BACKGROUND_TOP, RANGE_SCALE_3D};
use kelvin_engine::project::project_file::ProjectFile;
use kelvin_engine::settings::color_settings::{ColorSettings, create_builtin_color_settings};
use kelvin_engine::settings::eda_3d_viewer_settings::Eda3dViewerSettings;
use kelvin_render::model3d::camera::{CameraInterpolation, ProjectionType, TrackBall, View3dType};
use kelvin_render::model3d::glm::{self, Vec3};
use kelvin_render::model3d::pbr::scene::Made;
use kelvin_render::model3d::pbr::StudioScene;
use kelvin_render::model3d::raytracing::ray::Ray;
use kelvin_render::model3d::raytracing::render::{TraceSettings, intersect_board_item};
use kelvin_render::model3d::raytracing::scene::{self as raytrace_scene, RaytraceScene};
use kelvin_render::model3d::render_3d_opengl::SceneLists;
use kelvin_render::model3d::spheres_gizmo::SpheresGizmo;
use kelvin_render::model3d::synth::StandIn;
use kelvin_render::model3d::{create_scene, dimension_shapes};

use super::keymap::Action;
use crate::multiboard::MULTIBOARD_MARK;
use super::{HEADLESS_OPEN_AT, State, View};

pub use gpu::Viewer3dGpu;
pub use stage::{pane, stage, status};

pub const MARK: u32 = 0x6B33;
const DELTA_MOVE_STEP_FACTOR: f32 = 0.7;
const WHEEL_ZOOM: f32 = 1.1;
const ZOOM_STEP: f32 = 1.26;
const DEFAULT_MOVING_SPEED: f32 = 2.0;
const ARROW_MOVING_SPEED: f32 = 8.0;
const ZOOM_MOVING_SPEED: f32 = 3.0;

const STAGES: [&str; 4] = ["Building the board outline\u{2026}", "Building the board\u{2026}", "Loading 3D models\u{2026}", "Building the layers\u{2026}"];

pub struct Built {
    pub adapter: BoardAdapter,
    pub lists: SceneLists,
    pub studio: Arc<StudioScene>,
    pub raytrace: raytrace::TraceInput,
    pub kicad_background: [[f32; 4]; 2],
    pub scene_engine: i32,
    pub warning: Option<String>,
    pub seconds: f64,
    pub missing: Vec<(String, String)>,
    pub stand_ins: Vec<StandIn>,
    pub stock: stock::Plan,
}

struct Running {
    result: Receiver<Result<Built, String>>,
    stage: Arc<AtomicU8>,
}

#[cfg(test)]
thread_local! {
    static SPAWN_FAILURE: std::cell::Cell<bool> = std::cell::Cell::new(false);
}

pub struct Viewer3d {
    pub camera: TrackBall,
    pub built: Option<Built>,
    pub failed: Option<String>,
    pub drawing_error: Option<crate::crash::Crash>,
    stopped: Option<(u32, crate::crash::Crash)>,
    running: Option<Running>,
    pub(crate) stale: bool,
    pub generation: u64,
    mouse_is_moving: bool,
    dragging: bool,
    navigation: navigation::Navigation,
    pub scale: f32,
    case_models: Vec<PathBuf>,
    case_made: Vec<PathBuf>,
    model_cache: Option<((PathBuf, bool), Arc<Mutex<ModelCache>>)>,
    pub cfg: Eda3dViewerSettings,
    pub gizmo: SpheresGizmo,
    pub color_settings: ColorSettings,
    pub(crate) settings_loaded: bool,
    pub preset_name: rune::TextEdit,
    pub presets_open: bool,
    pub models_open: bool,
    pub text_open: bool,
    pub other_open: bool,
    pub options_open: bool,
    pub viewport_name: rune::TextEdit,
    pub viewports_open: bool,
    viewport_mru: Vec<String>,
    pub preset_mru: Vec<String>,
    pub switcher: Option<switcher::Switcher>,
    pub tracing: raytrace::Tracing,
    pub export_tracing: raytrace::Tracing,
    pub hover: rune::LiveText,
    hovered: Option<BoardItemRef>,
    export: Option<export::Request>,
    pub export_dialog: Option<Box<export_dialog::ExportDialog>>,
    pub models_panel: Option<Box<models_panel::ModelsPanel>>,
    pub preview: preview::Preview3d,
    pub xray_marks: Option<std::sync::Arc<Vec<kelvin_render::model3d::marks::Sheet>>>,
    pub scene_aim: Option<(bool, &'static str)>,
    pub scene_viewports: bool,
    pub mark_synthesized: bool,
    pub parts: Parts,
    moving: Option<Moving>,
    pub look: studio::Look,
    pending_shot: Option<kelvin_render::export::Composition>,
    studio_reference: Option<String>,
    studio_fill: u8,
    studio_shot: kelvin_render::export::Composition,
    macro_lens: bool,
    dress_parts: bool,
    effects: kelvin_render::model3d::pbr::Effects,
    capture: Option<studio::Capture>,
    pub studio_gpu: Option<studio::StudioGpu>,
    pub stock: stock_models::StockModels,
}

struct Moving {
    started: Option<f64>,
    speed: f32,
}

impl Default for Viewer3d {
    fn default() -> Viewer3d {
        Viewer3d {
            camera: TrackBall::new(2.0 * RANGE_SCALE_3D),
            built: None,
            failed: None,
            drawing_error: None,
            stopped: None,
            running: None,
            stale: true,
            generation: 0,
            mouse_is_moving: false,
            dragging: false,
            navigation: navigation::Navigation::default(),
            scale: 1.0,
            case_models: Vec::new(),
            case_made: Vec::new(),
            model_cache: None,
            cfg: viewer_settings(),
            gizmo: SpheresGizmo::default(),
            color_settings: create_builtin_color_settings().remove(0).values,
            settings_loaded: false,
            preset_name: rune::TextEdit::new(""),
            presets_open: false,
            models_open: true,
            text_open: false,
            other_open: false,
            options_open: false,
            viewport_name: rune::TextEdit::new(""),
            viewports_open: false,
            viewport_mru: Vec::new(),
            preset_mru: Vec::new(),
            switcher: None,
            tracing: raytrace::Tracing::default(),
            export_tracing: raytrace::Tracing::default(),
            hover: rune::LiveText::new(""),
            hovered: None,
            export: None,
            export_dialog: None,
            models_panel: None,
            preview: preview::Preview3d::default(),
            xray_marks: None,
            scene_aim: None,
            scene_viewports: false,
            mark_synthesized: false,
            parts: parts::at_start(),
            moving: None,
            look: studio::at_start(),
            pending_shot: None,
            studio_reference: None,
            studio_fill: kelvin_render::export::Composition::DEFAULT_FILL,
            studio_shot: Default::default(),
            macro_lens: false,
            dress_parts: true,
            effects: Default::default(),
            capture: None,
            studio_gpu: None,
            stock: stock_models::StockModels::default(),
        }
    }
}

pub(crate) fn blank_adapter(cfg: Eda3dViewerSettings) -> Result<BoardAdapter, String> {
    let (board, connectivity) = loaded_board(&Board::default(), None);
    let mut adapter = BoardAdapter::new(Arc::new(board), Arc::new(connectivity), dimension_shapes, cfg);
    let visible = adapter.visible_layers();
    adapter.set_visible_layers(&visible);
    adapter.init_settings(&|_| Default::default(), &mut Reporter::default()).map_err(|error| error.message)?;
    Ok(adapter)
}

fn viewer_settings() -> Eda3dViewerSettings {
    Eda3dViewerSettings::default()
}

fn build(board: Arc<Board>, project: Option<ProjectFile>, cfg: Eda3dViewerSettings, colors: ColorSettings, chrome: [f32; 4], cache: &Mutex<ModelCache>, parts: Parts, stage: &AtomicU8) -> Result<Built, String> {
    build_with_case(board, project, cfg, colors, chrome, cache, parts, stage, &[], &[])
}

fn build_with_case(board: Arc<Board>, project: Option<ProjectFile>, cfg: Eda3dViewerSettings, colors: ColorSettings, chrome: [f32; 4], cache: &Mutex<ModelCache>, parts: Parts, stage: &AtomicU8, paths: &[PathBuf], made: &[(PathBuf, Made)]) -> Result<Built, String> {
    let started = Instant::now();
    let (board, connectivity) = loaded_board(&board, project.as_ref());
    let board = Arc::new(board);
    let mut adapter = BoardAdapter::new(board.clone(), Arc::new(connectivity), dimension_shapes, cfg);
    adapter.color_settings = colors;
    let visible = adapter.visible_layers();
    adapter.set_visible_layers(&visible);
    let footprint_box = |index: usize| footprint_bbox(&board, &board.footprints[index], true).unwrap_or_default();
    let mut status = Reporter::default();
    adapter.init_settings(&footprint_box, &mut status).map_err(|error| error.message)?;
    let kicad_background = [adapter.bg_color_top, adapter.bg_color_bot];
    if kicad_background == [DEFAULT_BACKGROUND_TOP.map(|v| v as f32), DEFAULT_BACKGROUND_BOT.map(|v| v as f32)] {
        (adapter.bg_color_top, adapter.bg_color_bot) = (chrome, chrome);
    }
    let mut warning = status.messages.into_iter().find(|(severity, _)| *severity == Severity::Warning).map(|(_, message)| message);
    stage.store(1, Ordering::Relaxed);
    let (mut scene, as_made) = std::thread::scope(|scope| {
        let as_made = studio::as_made_settings(&adapter).map(|(layers, visible)| {
            let adapter = &adapter;
            scope.spawn(move || adapter.tech_layer_objects(&layers, &visible))
        });
        let scene = create_scene::reload(&adapter, &mut TrackBall::new(2.0 * RANGE_SCALE_3D));
        (scene, as_made.and_then(|thread| thread.join().ok()?.ok()))
    });
    stage.store(2, Ordering::Relaxed);
    let mut cache = cache.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let stand_ins = match parts.synthesized().then(|| stand_ins::apply(&mut adapter, &mut cache)) {
        Some(Ok(made)) => made,
        Some(Err(error)) => {
            warning.get_or_insert(format!("The synthesized 3D parts could not be written: {error}"));
            Vec::new()
        }
        None => Vec::new(),
    };
    if !paths.is_empty() {
        let opacity = if made.is_empty() { 0.34 } else { 1.0 };
        kelvin_render::export::add_case(&mut adapter, paths.iter().map(|path| (path.as_path(), 0.0)), opacity);
    }
    scene.models = create_scene::load_3d_models(&adapter, &mut cache);
    let missing = missing_models(&adapter, &scene);
    let stock = if parts.fill_missing && !missing.is_empty() { stock::plan(&board, &cache, stock::stock_footprint_dir().as_deref()) } else { stock::Plan::default() };
    stage.store(3, Ordering::Relaxed);
    let mut studio = StudioScene::new(&adapter, &scene, as_made.as_ref());
    kelvin_render::export::finish_case(&mut studio, &adapter, made.iter().map(|(path, made)| (path.as_path(), *made)));
    let studio = Arc::new(studio);
    drop(as_made);
    let lists = SceneLists::new(&scene);
    let scene: RaytraceScene = raytrace_scene::reload(&adapter, &mut cache, &mut TrackBall::new(2.0 * RANGE_SCALE_3D));
    let raytrace = raytrace::TraceInput { scene: Arc::new(scene), settings: TraceSettings::from_adapter(&adapter), background: [adapter.bg_color_top, adapter.bg_color_bot] };
    let scene_engine = adapter.cfg.render_engine;
    Ok(Built { adapter, lists, studio, raytrace, kicad_background, scene_engine, warning, seconds: started.elapsed().as_secs_f64(), missing, stand_ins, stock })
}

fn missing_models(adapter: &BoardAdapter, scene: &create_scene::OpenglScene) -> Vec<(String, String)> {
    let mut missing = Vec::new();
    for footprint in &adapter.board.footprints {
        if !adapter.is_footprint_shown(footprint) {
            continue;
        }
        for model in &footprint.models {
            if model.show && model.opacity > f64::from(f32::EPSILON) && !model.filename.is_empty() && !scene.models.contains_key(model_key(&adapter.board, footprint, &model.filename)) {
                missing.push((footprint.reference().to_owned(), model.filename.clone()));
            }
        }
    }
    missing
}

fn intersect(min: Vec3, max: Vec3, origin: Vec3, direction: Vec3) -> Option<f32> {
    let (mut near, mut far) = (f32::NEG_INFINITY, f32::INFINITY);
    for axis in 0..3 {
        let inverse = 1.0 / direction[axis];
        let (a, b) = ((min[axis] - origin[axis]) * inverse, (max[axis] - origin[axis]) * inverse);
        near = near.max(a.min(b));
        far = far.min(a.max(b));
    }
    (near <= far && far >= 0.0).then_some(near)
}

impl Viewer3d {
    pub fn building(&self) -> bool {
        self.running.is_some()
    }

    pub fn stage(&self) -> &'static str {
        self.running.as_ref().map_or("", |running| STAGES[usize::from(running.stage.load(Ordering::Relaxed)).min(STAGES.len() - 1)])
    }

    pub(crate) fn set_case_models(&mut self, paths: Vec<PathBuf>) {
        if self.case_models != paths {
            self.case_models = paths;
            self.running = None;
            self.built = None;
            self.model_cache = None;
            self.stale = true;
        }
    }

    pub fn board_changed(&mut self) {
        self.stale = true;
    }

    fn installed_model_dirs(&self) -> Vec<PathBuf> {
        self.model_cache.as_ref().map(|(_, cache)| cache.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).installed_dirs().to_vec()).unwrap_or_default()
    }

    pub(crate) fn forget_models(&mut self) {
        self.model_cache = None;
        self.running = None;
        self.stale = true;
        self.preview.forget_models();
    }

    fn delta_move(&self) -> f32 {
        DELTA_MOVE_STEP_FACTOR * self.camera.zoom
    }

    fn request_start_moving_camera(&mut self, speed: f32) {
        self.navigation.stop();
        if !self.cfg.camera_animation_enabled {
            self.camera.interpolate(1.0);
            return;
        }
        let multiplier = self.cfg.camera_moving_speed_multiplier.clamp(0, 30);
        self.moving = Some(Moving { started: None, speed: speed * (1_u32 << multiplier) as f32 / 8.0 });
    }

    fn start_move(&mut self, speed: f32) {
        if self.built.is_none() {
            self.camera.interpolate(1.0);
        } else {
            self.request_start_moving_camera(speed);
        }
    }

    pub fn step_move(&mut self, now: f64) -> bool {
        let Some(moving) = &mut self.moving else { return false };
        let started = *moving.started.get_or_insert(now);
        let elapsed = ((now - started) as f32) * moving.speed;
        self.camera.interpolate(elapsed);
        if elapsed > 1.0 {
            self.moving = None;
        }
        true
    }

    fn view(&mut self, view: View3dType) {
        if self.moving.is_some() {
            return;
        }
        self.pending_shot = None;
        self.macro_lens = false;
        self.camera.interpolation_mode = CameraInterpolation::Bezier;
        self.camera.set_t0_and_t1_current_t();
        self.camera.view_command_t1(view);
        if matches!(view, View3dType::Top | View3dType::Bottom) || (view != View3dType::Flip && self.camera.perspective_angle != 45.0) {
            self.fit_board_t1();
        }
        let speed = match view {
            View3dType::Top | View3dType::Bottom => self.camera.zoom.clamp(0.5, 1.125),
            _ => DEFAULT_MOVING_SPEED,
        };
        self.start_move(speed);
    }

    fn pan_by(&mut self, delta: Vec3) {
        if self.moving.is_some() {
            return;
        }
        self.camera.interpolation_mode = CameraInterpolation::Linear;
        self.camera.set_t0_and_t1_current_t();
        self.camera.pan_t1(delta);
        self.start_move(ARROW_MOVING_SPEED);
    }

    fn fit_board_t1(&mut self) {
        if let Some(built) = &self.built {
            self.camera.zoom_t1 = navigation::fit_zoom(&self.camera, self.scale, &built.adapter);
            self.camera.camera_pos_t1[2] = self.camera.camera_pos_init[2] * self.camera.zoom_t1;
        }
    }

    fn fit_screen(&mut self, animate: bool) {
        self.macro_lens = false;
        self.pending_shot = None;
        self.navigation.stop();
        self.moving = None;
        self.camera.interpolation_mode = CameraInterpolation::Bezier;
        self.camera.set_t0_and_t1_current_t();
        self.camera.reset_t1();
        self.fit_board_t1();
        if animate && !crate::theme::motion::reduced() {
            self.start_move(self.camera.zoom.clamp(1.0 / ZOOM_STEP, ZOOM_STEP));
        } else {
            self.camera.interpolate(1.0);
        }
    }

    fn zoom_step(&mut self, factor: f32) {
        if self.moving.is_some() {
            return;
        }
        self.camera.interpolation_mode = CameraInterpolation::Bezier;
        self.camera.set_t0_and_t1_current_t();
        if self.camera.zoom_t1(factor) {
            self.start_move(ZOOM_MOVING_SPEED);
        }
    }

    fn move_pivot(&mut self) {
        if self.moving.is_some() {
            return;
        }
        let Some(built) = &self.built else { return };
        let Some((origin, direction)) = self.camera.make_ray_at_current_mouse_position() else { return };
        let bbox = &built.adapter.board_bounding_box;
        let Some(hit) = intersect(bbox.min, bbox.max, origin, direction) else { return };
        self.camera.interpolation_mode = CameraInterpolation::Bezier;
        self.camera.set_t0_and_t1_current_t();
        self.camera.set_look_at_pos_t1(glm::add(origin, glm::scale(direction, hit)));
        self.camera.reset_xy_pos_t1();
        self.start_move(DEFAULT_MOVING_SPEED);
    }

    fn click_navigator(&mut self, [native_x, native_y]: [i32; 2]) -> bool {
        if !self.cfg.render_show_navigator || self.cfg.render_engine != 0 {
            return false;
        }
        const VIEW_TABLE: [View3dType; 6] = [View3dType::Right, View3dType::Left, View3dType::Back, View3dType::Front, View3dType::Top, View3dType::Bottom];
        self.gizmo.handle_mouse_input(native_x, self.camera.window_size[1] - native_y);
        self.gizmo.update_selection(&self.camera.get_rotation_matrix());
        let clicked = self.gizmo.selected_gizmo_sphere();
        if let Some(index) = clicked {
            self.view(VIEW_TABLE[index]);
        }
        self.gizmo.reset_selected_gizmo_sphere();
        clicked.is_some()
    }

    pub fn highlighted_footprints(&self, built: &Built, selected: &std::collections::HashSet<kelvin_engine::kiid::Kiid>) -> Vec<usize> {
        let rollover = match self.hovered {
            Some(BoardItemRef::Footprint(index)) if self.cfg.render_opengl_highlight_on_rollover => Some(index as usize),
            _ => None,
        };
        let marked = |index: usize| self.mark_synthesized && built.stand_ins.binary_search_by_key(&index, |part| part.footprint).is_ok();
        let footprints = built.adapter.board.footprints.iter().enumerate();
        footprints.filter(|(index, footprint)| selected.contains(&footprint.uuid) || rollover == Some(*index) || marked(*index)).map(|(index, _)| index).collect()
    }

    fn aim_at_model(&mut self, reference: &str) -> bool {
        let [width, height] = self.camera.window_size;
        let [centre_x, centre_y] = [width / 2, height / 2];
        let mut nearest: Option<(i64, [i32; 2])> = None;
        for row in 1..30 {
            for column in 1..40 {
                let at = [width * column / 40, height * row / 30];
                self.camera.set_cur_mouse_position(at);
                if self.item_under_pointer().is_some_and(|item| self.is_footprint_of(item, reference)) {
                    let distance = i64::from(at[0] - centre_x).pow(2) + i64::from(at[1] - centre_y).pow(2);
                    if nearest.is_none_or(|(best, _)| distance < best) {
                        nearest = Some((distance, at));
                    }
                }
            }
        }
        let Some((_, at)) = nearest else { return false };
        self.camera.set_cur_mouse_position(at);
        true
    }

    pub fn scene_options(&mut self, change: impl Fn(&mut Eda3dViewerSettings), moving: bool) {
        self.cfg = appearance::load_settings(self.look.studio);
        change(&mut self.cfg);
        self.settings_loaded = true;
        self.mouse_is_moving = moving;
    }

    fn is_footprint_of(&self, item: BoardItemRef, reference: &str) -> bool {
        let BoardItemRef::Footprint(index) = item else { return false };
        self.built.as_ref().and_then(|built| built.adapter.board.footprints.get(index as usize)).is_some_and(|footprint| footprint.reference() == reference)
    }

    fn item_under_pointer(&self) -> Option<BoardItemRef> {
        let built = self.built.as_ref()?;
        let (origin, direction) = self.camera.make_ray_at_current_mouse_position()?;
        intersect_board_item(&built.raytrace.scene, &Ray::init(origin, direction))
    }

    fn set_cfg(&mut self, change: impl Fn(&mut Eda3dViewerSettings)) {
        change(&mut self.cfg);
        if let Some(built) = &mut self.built {
            change(&mut built.adapter.cfg);
        }
    }
}

impl Viewer3d {
    pub(crate) fn stop_drawing(&mut self, crash: crate::crash::Crash) {
        self.running = None;
        self.built = None;
        self.studio_gpu = None;
        self.capture = None;
        self.export = None;
        self.moving = None;
        self.stale = true;
        self.failed = Some("An error stopped it. The board and the schematic are not affected.".to_owned());
        self.drawing_error = Some(crash);
    }
}

impl State {
    pub fn start_3d_build(&mut self, force: bool) {
        let chrome = self.theme.c.ground.premul_srgb(1.0);
        let palette = self.ui.layer_colors;
        let viewer = &mut self.viewer3d;
        if viewer.running.is_some() || !(force || viewer.stale) {
            return;
        }
        if !viewer.settings_loaded {
            viewer.cfg = appearance::load_settings(viewer.look.studio);
            viewer.settings_loaded = true;
        }
        let Some(engine) = &self.engine else { return };
        let Some((path, board)) = engine.design().board.as_ref() else { return };
        let board_dir = path.parent().unwrap_or(Path::new("")).to_path_buf();
        viewer.case_made = kelvin_ax::enclosure::models(&board_dir);
        let parts = viewer.shown_parts();
        let key = (board_dir.clone(), parts.fill_missing);
        if viewer.model_cache.as_ref().is_none_or(|(known, _)| *known != key) {
            let cache = parts.model_cache(engine.project.as_ref(), &key.0);
            viewer.model_cache = Some((key, Arc::new(Mutex::new(cache))));
        }
        let cache = viewer.model_cache.as_ref().map(|(_, cache)| cache.clone()).expect("the model cache was just set");
        let (board, project, cfg, colors) = (board.clone(), engine.project.as_ref().map(|project| project.file.clone()), viewer.cfg.clone(), palette.solid(viewer.color_settings.clone()));
        let (send, result) = channel();
        let stage = Arc::new(AtomicU8::new(0));
        let waker = self.waker.clone();
        let reported = stage.clone();
        let paths = viewer.case_models.clone();
        let made = if paths == viewer.case_made { kelvin_ax::enclosure::finishes(&board_dir) } else { Vec::new() };
        let work = move || {
            let _ = send.send(build_with_case(board, project, cfg, colors, chrome, &cache, parts, &reported, &paths, &made));
            if let Some(waker) = waker {
                waker();
            }
        };
        #[cfg(test)]
        let started = if SPAWN_FAILURE.with(|flag| flag.get()) {
            kelvin_engine::threads::spawn_or_give_back_with_stack("kelvin-3d-view", usize::MAX >> 1, work)
        } else {
            kelvin_engine::threads::spawn_or_give_back("kelvin-3d-view", work)
        };
        #[cfg(not(test))]
        let started = kelvin_engine::threads::spawn_or_give_back("kelvin-3d-view", work);
        if started.is_err() {
            viewer.failed = Some("Kelvin could not start a thread for the 3D view. Close other programs and try again.".to_owned());
            return;
        }
        viewer.stale = false;
        viewer.failed = None;
        viewer.drawing_error = None;
        viewer.running = Some(Running { result, stage });
    }

    pub fn step_3d_camera(&mut self, now: f64, tx: &mut rune::Tx) -> bool {
        if !self.viewer3d.step_move(now) {
            return false;
        }
        if self.viewer3d.moving.is_some() {
            tx.wake_after(std::time::Duration::ZERO);
            return false;
        }
        true
    }

    pub fn take_3d_scene_viewports(&mut self) -> bool {
        let viewer = &self.viewer3d;
        if !viewer.scene_viewports || viewer.built.is_none() || viewer.camera.window_size[0] <= 0 || viewer.moving.is_some() {
            return false;
        }
        self.viewer3d.scene_viewports = false;
        self.viewer3d.viewport_name = rune::TextEdit::new("Turned");
        self.save_viewport_3d();
        self.viewer3d.view(View3dType::Bottom);
        self.viewer3d.camera.interpolate(1.0);
        self.viewer3d.moving = None;
        self.viewer3d.viewport_name = rune::TextEdit::new("Underside");
        self.save_viewport_3d();
        self.apply_viewport_3d("Turned");
        self.viewer3d.viewport_name = rune::TextEdit::new("Overview");
        true
    }

    pub fn take_3d_scene_aim(&mut self) -> bool {
        let viewer = &self.viewer3d;
        let Some((click, reference)) = viewer.scene_aim else { return false };
        if viewer.built.is_none() || viewer.camera.window_size[0] <= 0 || viewer.cfg.render_engine != 0 || viewer.moving.is_some() {
            return false;
        }
        self.viewer3d.scene_aim = None;
        if self.viewer3d.aim_at_model(reference) {
            self.hover_3d();
            if click {
                self.pick_3d();
                self.viewer3d.camera.set_cur_mouse_position([1, 1]);
                self.hover_3d();
            }
        }
        true
    }

    pub fn hover_3d(&mut self) {
        let viewer = &mut self.viewer3d;
        if viewer.cfg.render_engine != 0 || viewer.mouse_is_moving || viewer.camera.window_size[0] <= 0 {
            return;
        }
        let item = viewer.item_under_pointer();
        if item == viewer.hovered {
            return;
        }
        viewer.hovered = item;
        self.show_3d_status();
    }

    fn show_3d_status(&mut self) {
        let Some((_, board)) = self.engine.as_ref().and_then(|engine| engine.design().board.as_ref()) else { return };
        let text = match self.viewer3d.hovered {
            Some(item) => {
                let project = self.engine.as_ref().and_then(|engine| engine.project.as_ref()).map(|project| &project.file);
                describe_item(board, &NetSettings::load(project, &board.legacy), item)
            }
            None => {
                let mut chosen = board.footprints.iter().filter(|footprint| self.selected.contains(&footprint.uuid));
                match (chosen.next(), chosen.next()) {
                    (Some(footprint), None) => format!("Selected  {}  {}", footprint.reference(), footprint.value()),
                    _ => String::new(),
                }
            }
        };
        self.viewer3d.hover.set(text);
    }

    pub fn pick_3d(&mut self) {
        let item = self.viewer3d.item_under_pointer();
        let Some((_, board)) = self.engine.as_ref().and_then(|engine| engine.design().board.as_ref()) else { return };
        let footprint = item.and_then(|item| match item {
            BoardItemRef::Footprint(index) | BoardItemRef::Field(index) | BoardItemRef::Pad { footprint: index, .. } => board.footprints.get(index as usize),
            _ => None,
        });
        let selected = footprint.map(|footprint| footprint.uuid).into_iter().collect();
        self.set_selection(selected);
        self.probe_other = crate::shell::workspace::split::showing_both(self);
        self.show_3d_status();
    }

    pub(crate) fn models_only_settings(&mut self) -> Eda3dViewerSettings {
        let viewer = &mut self.viewer3d;
        if !viewer.settings_loaded {
            viewer.cfg = appearance::load_settings(viewer.look.studio);
            viewer.settings_loaded = true;
        }
        let mut cfg = viewer.cfg.clone();
        (cfg.render_engine, cfg.render_grid_type, cfg.render_opengl_show_model_bbox) = (0, 0, false);
        (cfg.render_show_footprints_insert, cfg.render_show_footprints_normal, cfg.render_show_footprints_virtual) = (true, true, true);
        cfg
    }

    pub fn take_3d_failure(&mut self) -> bool {
        let Some((mark, crash)) = self.viewer3d.stopped.take() else { return false };
        if mark == MARK {
            self.viewer3d.stop_drawing(crash);
        } else if mark == MULTIBOARD_MARK {
            self.multi_board_stage_stopped(&crash.message);
        } else {
            self.viewer3d.preview.stop_drawing();
        }
        true
    }

    pub fn take_3d_build(&mut self, now: f64) -> bool {
        let viewer = &mut self.viewer3d;
        let Some(running) = &viewer.running else { return false };
        let received = match (rune::is_headless(), now >= HEADLESS_OPEN_AT) {
            (true, false) => return false,
            (true, true) => running.result.recv().map_err(|_| TryRecvError::Disconnected),
            (false, _) => running.result.try_recv(),
        };
        let result = match received {
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err("The 3D view stopped before it finished.".to_owned()),
            Ok(result) => result,
        };
        viewer.running = None;
        match result {
            Ok(mut built) => {
                eprintln!("kelvin: 3D view built in {:.0} ms, {} triangles", built.seconds * 1000.0, built.lists.vertices.len() / 3);
                built.adapter.cfg = viewer.cfg.clone();
                viewer.camera.set_board_look_at_pos(built.adapter.board_center);
                viewer.generation += 1;
                let warning = built.warning.clone();
                viewer.built = Some(built);
                if let Some(warning) = warning {
                    self.say(Kind::Info, "3D view", warning);
                }
            }
            Err(message) => viewer.failed = Some(message),
        }
        true
    }

    fn cancel_3d_build(&mut self) {
        self.viewer3d.running = None;
        self.viewer3d.stale = true;
        if self.viewer3d.built.is_none() {
            self.set_view(View::Board);
        }
    }

    fn toggle_raytracing(&mut self) -> bool {
        let viewer = &mut self.viewer3d;
        let before = viewer.shown_parts();
        viewer.set_cfg(|cfg| cfg.render_engine = i32::from(cfg.render_engine == 0));
        viewer.tracing.invalidate();
        if viewer.shown_parts() != before {
            self.refresh_model_parts();
        } else if viewer.cfg.render_engine != 0 && (viewer.running.is_some() || viewer.built.as_ref().is_some_and(|built| built.scene_engine == 0)) {
            self.new_3d_display();
        }
        true
    }

    pub(crate) fn recolor_3d(&mut self) {
        if self.viewer3d.built.is_some() || self.viewer3d.running.is_some() {
            self.new_3d_display();
        }
    }

    fn new_3d_display(&mut self) {
        self.viewer3d.running = None;
        self.start_3d_build(true);
    }

    pub fn show_3d_view(&mut self) {
        if self.ui.view == View::Footprint {
            self.toggle_footprint_3d();
            return;
        }
        self.set_view(View::Board3d);
        self.start_3d_build(false);
    }

    pub fn read_3d_status(&mut self) {
        let camera = &self.viewer3d.camera;
        let shown = self.viewer3d.built.is_some();
        self.cursor.set(if shown { format!("dx {:3.2}  dy {:3.2}", camera.camera_pos[0], camera.camera_pos[1]) } else { String::new() });
        self.zoom.set(if shown { format!("{:.0}%", 100.0 / camera.zoom) } else { String::new() });
    }

    pub fn run_3d(&mut self, action: Action) -> bool {
        if action == Action::ClearSelection && self.viewer3d.running.is_some() {
            self.cancel_3d_build();
            return true;
        }
        if self.run_studio(action) {
            return true;
        }
        if action == Action::V3dReload {
            self.start_3d_build(true);
            return true;
        }
        if action == Action::V3dShowLayersManager {
            self.toggle_appearance_manager();
            return true;
        }
        if self.run_3d_display(action) {
            return true;
        }
        let viewer = &mut self.viewer3d;
        let rotation = viewer.cfg.camera_rotation_increment.to_radians() as f32;
        let delta_move = viewer.delta_move();
        match action {
            Action::V3dViewTop => viewer.view(View3dType::Top),
            Action::V3dViewBottom => viewer.view(View3dType::Bottom),
            Action::V3dViewLeft => viewer.view(View3dType::Left),
            Action::V3dViewRight => viewer.view(View3dType::Right),
            Action::V3dViewFront => viewer.view(View3dType::Front),
            Action::V3dViewBack => viewer.view(View3dType::Back),
            Action::V3dFlip => viewer.view(View3dType::Flip),
            Action::V3dHome | Action::ZoomFit => viewer.fit_screen(true),
            Action::V3dPivot => viewer.move_pivot(),
            Action::V3dMoveLeft => viewer.pan_by([-delta_move, 0.0, 0.0]),
            Action::V3dMoveRight => viewer.pan_by([delta_move, 0.0, 0.0]),
            Action::V3dMoveUp => viewer.pan_by([0.0, delta_move, 0.0]),
            Action::V3dMoveDown => viewer.pan_by([0.0, -delta_move, 0.0]),
            Action::V3dRotateXcw => viewer.camera.rotate_x(-rotation),
            Action::V3dRotateXccw => viewer.camera.rotate_x(rotation),
            Action::V3dRotateYcw => viewer.camera.rotate_y(rotation),
            Action::V3dRotateYccw => viewer.camera.rotate_y(-rotation),
            Action::V3dRotateZcw => viewer.camera.rotate_z(-rotation),
            Action::V3dRotateZccw => viewer.camera.rotate_z(rotation),
            Action::V3dToggleOrtho => viewer.camera.toggle_projection(),
            Action::V3dToggleRaytracing => return self.toggle_raytracing(),
            Action::V3dExportImage => self.request_3d_export(export::Request::Dialog),
            Action::V3dCopyToClipboard => self.request_3d_export(export::Request::Clipboard),
            Action::ZoomIn | Action::V3dZoomInCenter => viewer.zoom_step(ZOOM_STEP),
            Action::ZoomOut | Action::V3dZoomOutCenter => viewer.zoom_step(1.0 / ZOOM_STEP),
            Action::ZoomRedraw => viewer.board_changed(),
            Action::ZoomSelection | Action::SelectAll | Action::Delete => {}
            _ => return false,
        }
        true
    }

    fn run_3d_display(&mut self, action: Action) -> bool {
        let viewer = &mut self.viewer3d;
        if let Some(grid_type) = grid_type_of(action) {
            viewer.set_cfg(|cfg| cfg.render_grid_type = grid_type);
            return true;
        }
        if let Some(mode) = material_mode_of(action) {
            viewer.cfg.render_material_mode = mode;
            self.new_3d_display();
            return true;
        }
        let Some(shown) = layer_shown(&viewer.cfg, action) else { return false };
        viewer.set_cfg(|cfg| set_layer_shown(cfg, action, !shown));
        let model_layer = !matches!(action, Action::V3dShowBboxes | Action::V3dShowNavigator);
        if model_layer && viewer.built.as_ref().is_some_and(|built| !built.lists.has_models()) {
            self.new_3d_display();
        }
        true
    }

    pub fn viewer3d_checked(&self, action: Action) -> Option<bool> {
        if let Some(checked) = self.studio_checked(action) {
            return Some(checked);
        }
        let cfg = &self.viewer3d.cfg;
        if let Some(grid_type) = grid_type_of(action) {
            return Some(cfg.render_grid_type == grid_type);
        }
        if action == Action::V3dToggleOrtho {
            return Some(self.viewer3d.camera.projection_type == ProjectionType::Ortho);
        }
        if action == Action::V3dToggleRaytracing {
            return Some(cfg.render_engine != 0);
        }
        if action == Action::V3dShowLayersManager {
            return Some(cfg.aui_show_layer_manager);
        }
        layer_shown(cfg, action)
    }
}

pub(super) fn grid_type_of(action: Action) -> Option<i32> {
    let grid_type = match action {
        Action::V3dNoGrid => 0,
        Action::V3dGrid1mm => 1,
        Action::V3dGrid2p5mm => 2,
        Action::V3dGrid5mm => 3,
        Action::V3dGrid10mm => 4,
        _ => return None,
    };
    Some(grid_type)
}

fn material_mode_of(action: Action) -> Option<i32> {
    match action {
        Action::V3dMaterialNormal => Some(0),
        Action::V3dMaterialDiffuse => Some(1),
        Action::V3dMaterialCad => Some(2),
        _ => None,
    }
}

fn layer_shown(cfg: &Eda3dViewerSettings, action: Action) -> Option<bool> {
    Some(match action {
        Action::V3dShowTht => cfg.render_show_footprints_normal,
        Action::V3dShowSmd => cfg.render_show_footprints_insert,
        Action::V3dShowVirtual => cfg.render_show_footprints_virtual,
        Action::V3dShowNotInPosFile => cfg.render_show_footprints_not_in_posfile,
        Action::V3dShowDnp => cfg.render_show_footprints_dnp,
        Action::V3dShowBboxes => cfg.render_opengl_show_model_bbox,
        Action::V3dShowNavigator => cfg.render_show_navigator,
        _ => return None,
    })
}

fn set_layer_shown(cfg: &mut Eda3dViewerSettings, action: Action, shown: bool) {
    match action {
        Action::V3dShowTht => cfg.render_show_footprints_normal = shown,
        Action::V3dShowSmd => cfg.render_show_footprints_insert = shown,
        Action::V3dShowVirtual => cfg.render_show_footprints_virtual = shown,
        Action::V3dShowNotInPosFile => cfg.render_show_footprints_not_in_posfile = shown,
        Action::V3dShowDnp => cfg.render_show_footprints_dnp = shown,
        Action::V3dShowBboxes => cfg.render_opengl_show_model_bbox = shown,
        Action::V3dShowNavigator => cfg.render_show_navigator = shown,
        _ => unreachable!("{action:?} is not a layer action"),
    }
}

fn net_text(board: &Board, net_settings: &NetSettings, net: i32) -> String {
    let name = board.net_name(net);
    format!("Net {}  Net class {}", crate::shell::net_name::display_net(name), net_settings.effective_net_class(name).human_readable_name())
}

fn describe_item(board: &Board, net_settings: &NetSettings, item: BoardItemRef) -> String {
    match item {
        BoardItemRef::Pad { footprint, pad } => {
            let Some(pad) = board.footprints.get(footprint as usize).and_then(|footprint| footprint.pads.get(pad as usize)) else { return String::new() };
            let number = if pad.number.is_empty() { String::new() } else { format!("Pad {}  ", pad.number) };
            let net = if pad.is_on_copper_layer() { net_text(board, net_settings, pad.net) } else { String::new() };
            format!("{number}{net}")
        }
        BoardItemRef::Footprint(index) => board.footprints.get(index as usize).map(|footprint| format!("{}  {}", footprint.reference(), footprint.value())).unwrap_or_default(),
        BoardItemRef::Track(index) => match board.tracks.get(index as usize) {
            Some(BoardTrack::Track(track)) => net_text(board, net_settings, track.net),
            Some(BoardTrack::Via(via)) => net_text(board, net_settings, via.net),
            None => String::new(),
        },
        BoardItemRef::Zone(index) => {
            let Some(zone) = board.zones.get(index as usize) else { return String::new() };
            let name = match (zone.name.is_empty(), zone.is_rule_area) {
                (true, _) => String::new(),
                (false, true) => format!("Rule area {}  ", zone.name),
                (false, false) => format!("Zone {}  ", zone.name),
            };
            let net = if zone.is_on_copper_layer() { net_text(board, net_settings, zone.net) } else { String::new() };
            format!("{name}{net}")
        }
        BoardItemRef::Field(_) | BoardItemRef::Other => String::new(),
    }
}

#[cfg(test)]
mod tests;
