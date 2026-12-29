// Port of KiCad 10.0.8 pcbnew/pcbnew_jobs_handler.cpp (JobExportRender). The picture comes from the port of the ray
// tracer of the 3D viewer, as in kicad-cli (RENDER_3D_RAYTRACE_RAM); `frame_times` measures the OpenGL renderer.

use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};

use kelvin_engine::kicad11::{Output, refused};
use kelvin_engine::jobs::{Job, PcbRender, RenderBackground, RenderFormat, RenderQuality, RenderSide};
use kelvin_engine::pcb::export::jobs::{ensure_path_exists, full_output_path, get_board, get_board_in, JobOutcome, ERR_INVALID_INPUT_FILE, ERR_INVALID_OUTPUT_CONFLICT, ERR_UNKNOWN, OK};
use kelvin_engine::pcb::export::vrml::loaded_board_owned;
use kelvin_engine::pcb::footprint::{Footprint, Model3d};
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::connectivity::ConnectivityData;
use kelvin_engine::pcb::export::{BoardFile, Reporter, Severity};
use kelvin_engine::pcb::item_bbox::footprint_bbox;
use kelvin_engine::pcb::model3d::cache::ModelCache;
use kelvin_engine::pcb::model3d::viewer::board_adapter::{BoardAdapter, FOLLOW_PCB, FOLLOW_PLOT_SETTINGS, LEGACY_COLORS, RANGE_SCALE_3D};
use kelvin_engine::pcb::units::mm_to_iu;
use kelvin_engine::project::Project;
use kelvin_engine::settings::color4d::Color4d;
use kelvin_engine::settings::color_settings::ColorSettings;
use kelvin_engine::settings::eda_3d_viewer_settings::{new_eda_3d_viewer_settings, Eda3dViewerSettings};
use kelvin_engine::settings::settings_manager::{calculate_user_settings_path, Platform, SettingsManager};
use kelvin_engine::settings::layer_ids::{LAYER_3D_BACKGROUND_BOTTOM, LAYER_3D_BACKGROUND_TOP};
use kelvin_render::model3d::camera::{ProjectionType, TrackBall, View3dType};
use kelvin_render::model3d::raytrace_buffer::real_buffer;
use kelvin_render::model3d::create_scene::{self, OpenglScene};
use kelvin_render::model3d::raytracing::render::{render_picture, TraceSettings, TracedPicture};
use kelvin_render::model3d::raytracing::scene as raytrace_scene;
use kelvin_render::model3d::{dimension_shapes, encode_jpeg, encode_png, synth, Headless3d};

use super::common::ERR_ARGS;

pub fn run(job: &Job) -> Option<JobOutcome> {
    let Job::PcbRender(job) = job else { return None };
    let mut reporter = Reporter::default();
    let code = job_export_render(job, &mut reporter);
    Some(JobOutcome { code, reporter })
}

fn color([intensity_r, intensity_g, intensity_b]: [f64; 3]) -> Color4d {
    Color4d::new(intensity_r, intensity_g, intensity_b, 1.0)
}

fn user_settings() -> (Eda3dViewerSettings, ColorSettings) {
    let path = calculate_user_settings_path(Platform::current(), &|name| std::env::var(name).ok(), true, true);
    let mut settings = new_eda_3d_viewer_settings();
    settings.write_file = false;
    let _ = settings.load_from_file(Some(&path));
    let theme = SettingsManager::new(path).get_color_settings("user").values.clone();
    (settings.values, theme)
}

fn render_settings(job: &PcbRender, user: Eda3dViewerSettings) -> Eda3dViewerSettings {
    let defaults = Eda3dViewerSettings::default();
    let mut cfg = Eda3dViewerSettings {
        base: defaults.base,
        aui_show_layer_manager: defaults.aui_show_layer_manager,
        aui_right_panel_width: defaults.aui_right_panel_width,
        export_image_width: defaults.export_image_width,
        export_image_height: defaults.export_image_height,
        export_image_x_resolution: defaults.export_image_x_resolution,
        export_image_y_resolution: defaults.export_image_y_resolution,
        export_image_size_units: defaults.export_image_size_units,
        export_image_resolution_units: defaults.export_image_resolution_units,
        export_image_lock_aspect_ratio: defaults.export_image_lock_aspect_ratio,
        use_stackup_colors: defaults.use_stackup_colors,
        current_layer_preset: defaults.current_layer_preset,
        ..user
    };
    if job.appearance_preset.is_empty() {
        cfg.render_show_footprints_not_in_posfile = true;
        cfg.render_show_footprints_dnp = true;
        cfg.render_show_footprints_insert = true;
        cfg.render_show_footprints_normal = true;
        cfg.render_show_footprints_virtual = true;
    }
    match job.quality {
        RenderQuality::Basic => {
            cfg.render_raytrace_anti_aliasing = true;
            cfg.render_raytrace_backfloor = job.floor;
            cfg.render_raytrace_post_processing = job.floor;
            cfg.render_raytrace_procedural_textures = false;
            cfg.render_raytrace_reflections = false;
            cfg.render_raytrace_shadows = job.floor;
            cfg.render_plated_and_bare_copper = true;
            cfg.render_raytrace_refractions = true;
            cfg.render_raytrace_recursivelevel_refractions = 1;
        }
        RenderQuality::High => {
            cfg.render_raytrace_anti_aliasing = true;
            cfg.render_raytrace_backfloor = true;
            cfg.render_raytrace_post_processing = true;
            cfg.render_raytrace_procedural_textures = true;
            cfg.render_raytrace_reflections = true;
            cfg.render_raytrace_shadows = true;
            cfg.render_raytrace_refractions = true;
            cfg.render_plated_and_bare_copper = true;
        }
        RenderQuality::JobSettings => {
            cfg.render_raytrace_anti_aliasing = job.anti_alias;
            cfg.render_raytrace_backfloor = job.floor;
            cfg.render_raytrace_post_processing = job.post_process;
            cfg.render_raytrace_procedural_textures = job.procedural_textures;
        }
        RenderQuality::User => {}
    }
    cfg.render_raytrace_light_color_top = color(job.light_top_intensity);
    cfg.render_raytrace_light_color_bottom = color(job.light_bottom_intensity);
    cfg.render_raytrace_light_color_camera = color(job.light_camera_intensity);
    cfg.render_raytrace_light_color = vec![color(job.light_side_intensity); 8];
    let elevation = job.light_side_elevation;
    cfg.render_raytrace_light_elevation = vec![elevation, elevation, elevation, elevation, -elevation, -elevation, -elevation, -elevation];
    cfg.render_raytrace_light_azimuth = vec![45, 135, 225, 315, 45, 135, 225, 315];
    cfg.current_layer_preset = job.appearance_preset.clone();
    cfg.use_stackup_colors = job.use_board_stackup_colors;
    cfg
}

pub fn job_export_render(job: &PcbRender, reporter: &mut Reporter) -> i32 {
    if job.width <= 0 || job.height <= 0 {
        reporter.report("Invalid image dimensions", Severity::Error);
        return ERR_ARGS;
    }
    let window = (job.width as u32, job.height as u32);
    let Some((real_size, _)) = real_buffer(window) else {
        reporter.report("Invalid image dimensions", Severity::Error);
        return ERR_ARGS;
    };
    let Some((mut board, board_file)) = get_board_in(job.base.board_cache.as_ref(), &job.filename, reporter) else { return ERR_INVALID_INPUT_FILE };
    if refused(&board.unread(), Output::Model3d, reporter) {
        return ERR_INVALID_OUTPUT_CONFLICT;
    }
    if !job.variant.is_empty() {
        board.current_variant = job.variant.clone();
    }
    let mut base = job.base.clone();
    if base.output_path.is_empty() {
        let ext = match job.format {
            RenderFormat::Jpeg => "jpg",
            RenderFormat::Png => "png",
        };
        base.working_output_path = format!("{}-{}.{ext}", board_file.name(), side_index(job.side));
    }
    let out_path = full_output_path(&base);
    if !ensure_path_exists(&out_path, true) {
        reporter.report(format!("The output folder {} could not be created.\n", out_path.parent().map_or_else(String::new, |p| p.display().to_string())), Severity::Error);
        return ERR_INVALID_OUTPUT_CONFLICT;
    }
    let picture = trace_picture_owned(job, board, &board_file, reporter);
    let Some(rgba) = picture.map(|picture| picture.top_down_rgba()) else {
        reporter.report("The 3D picture could not be rendered.\n", Severity::Error);
        return ERR_UNKNOWN;
    };
    let bytes = match job.format {
        RenderFormat::Png => encode_png(&rgba, real_size),
        RenderFormat::Jpeg => encode_jpeg(&rgba, real_size, 90),
    };
    if write(&out_path, &bytes) {
        reporter.report("Successfully created 3D render image\n", Severity::Info);
        OK
    } else {
        reporter.report("The 3D picture could not be rendered.\n", Severity::Error);
        ERR_UNKNOWN
    }
}

fn prepare_adapter(job: &PcbRender, board: Arc<Board>, connectivity: Arc<ConnectivityData>, reporter: &mut Reporter, opengl_copper_thickness: bool) -> Option<BoardAdapter> {
    let (user, theme) = user_settings();
    let mut cfg = render_settings(job, user);
    cfg.render_opengl_copper_thickness = opengl_copper_thickness;
    let mut adapter = BoardAdapter::new(board.clone(), connectivity, dimension_shapes, cfg);
    adapter.color_settings = theme;
    adapter.is_board_view = false;
    if job.appearance_preset == FOLLOW_PCB || job.appearance_preset == FOLLOW_PLOT_SETTINGS {
        let visible = adapter.visible_layers();
        adapter.set_visible_layers(&visible);
    } else if let Some(preset) = adapter.cfg.find_preset(&job.appearance_preset).cloned() {
        adapter.set_visible_layers(&preset.layers);
        adapter.set_layer_colors(&preset.colors);
        if preset.name.to_lowercase() == LEGACY_COLORS {
            adapter.cfg.use_stackup_colors = false;
        }
    }
    if job.bg_style == RenderBackground::Transparent || (job.bg_style == RenderBackground::Default && job.format == RenderFormat::Png) {
        adapter.color_overrides.insert(LAYER_3D_BACKGROUND_TOP, Color4d::new(1.0, 1.0, 1.0, 0.0));
        adapter.color_overrides.insert(LAYER_3D_BACKGROUND_BOTTOM, Color4d::new(1.0, 1.0, 1.0, 0.0));
    }
    let footprint_box = |index: usize| footprint_bbox(&board, &board.footprints[index], true).unwrap_or_default();
    reporter.report("Loading…", Severity::Info);
    if let Err(error) = adapter.init_settings(&footprint_box, reporter) {
        reporter.report(error.message, Severity::Error);
        return None;
    }
    reporter.report("Load Raytracing: board", Severity::Info);
    reporter.report("Load Raytracing: layers", Severity::Info);
    Some(adapter)
}

enum RenderTarget<'a> {
    Raytrace,
    OpenGL,
    Reply(Option<&'a Path>, &'a [Model3d]),
}

fn prepared_with_models(job: &PcbRender, board: Board, board_file: &BoardFile, reporter: &mut Reporter, target: RenderTarget<'_>) -> Option<(BoardAdapter, ModelCache)> {
    let project = Project::open(&board_file.path.with_extension("kicad_pro")).ok();
    let board_dir = board_file.path.parent().unwrap_or(Path::new(""));
    let models = match target {
        RenderTarget::Reply(Some(folder), _) => folder,
        _ => board_dir,
    };
    let mut cache = ModelCache::new(project.as_ref(), models).substituting_missing_wrl();
    if matches!(target, RenderTarget::Reply(..)) {
        cache = cache.memory_only().with_installed_libraries();
    }
    let (board, connectivity) = loaded_board_owned(board, project.as_ref().map(|project| &project.file));
    let (board, connectivity) = (Arc::new(board), Arc::new(connectivity));
    let adapter = std::thread::scope(|scope| {
        scope.spawn(|| cache.preload_footprints(&board));
        prepare_adapter(job, board.clone(), connectivity, reporter, matches!(target, RenderTarget::OpenGL))
    })?;
    Some((adapter, cache))
}

fn new_camera(job: &PcbRender) -> TrackBall {
    let mut camera = TrackBall::new(2.0 * RANGE_SCALE_3D);
    camera.set_projection(if job.perspective { ProjectionType::Perspective } else { ProjectionType::Ortho });
    camera.set_cur_window_size([job.width, job.height]);
    camera
}

pub(crate) fn place_camera(job: &PcbRender, adapter: &BoardAdapter, camera: &mut TrackBall) {
    let cm_to_3d = (adapter.biu_to_3d_units * f64::from(mm_to_iu(10.0))) as f32;
    camera.view_command_t1(view_command(job.side));
    let [look_at_x, look_at_y, look_at_z] = camera.lookat_pos_t1;
    let [pivot_x, pivot_y, pivot_z] = [job.pivot_x as f32 * cm_to_3d, job.pivot_y as f32 * cm_to_3d, job.pivot_z as f32 * cm_to_3d];
    camera.set_look_at_pos_t1([look_at_x + pivot_x, look_at_y + pivot_y, look_at_z + pivot_z]);
    camera.pan_t1([job.pan_x as f32, job.pan_y as f32, job.pan_z as f32]);
    camera.zoom_t1(job.zoom as f32);
    camera.rotate_x_t1(deg2rad(job.rotation_x) as f32);
    camera.rotate_y_t1(deg2rad(job.rotation_y) as f32);
    camera.rotate_z_t1(deg2rad(job.rotation_z) as f32);
    camera.interpolate(1.0);
    camera.set_t0_and_t1_current_t();
    camera.parameters_changed();
}

pub fn trace_picture_owned(job: &PcbRender, board: Board, board_file: &BoardFile, reporter: &mut Reporter) -> Option<TracedPicture> {
    trace(job, board, board_file, reporter, RenderTarget::Raytrace)
}

pub(crate) fn trace_reply(job: &PcbRender, board: Board, board_file: &BoardFile, models: Option<&Path>, around: &[Model3d]) -> Option<TracedPicture> {
    trace(job, board, board_file, &mut Reporter::default(), RenderTarget::Reply(models, around))
}

const WHOLE: f32 = 0.96;
const SPAN: f32 = 0.64;

fn enlargement(picture: &TracedPicture) -> f32 {
    let size = picture.size.map(|side| side as f32);
    let seen = picture.rgba.chunks_exact(4).enumerate().filter(|(_, pixel)| pixel[3] != 0).fold([[1.0f32, -1.0f32]; 2], |seen, (i, _)| {
        let at = [i as u32 % picture.size[0], i as u32 / picture.size[0]];
        std::array::from_fn(|axis| {
            let place = 2.0 * (at[axis] as f32 + 0.5) / size[axis] - 1.0;
            [seen[axis][0].min(place), seen[axis][1].max(place)]
        })
    });
    seen.into_iter().filter(|[low, high]| low < high).map(|[low, high]| (2.0 * SPAN / (high - low)).min(WHOLE / high.max(-low))).reduce(f32::min).unwrap_or(1.0)
}

fn trace(job: &PcbRender, board: Board, board_file: &BoardFile, reporter: &mut Reporter, target: RenderTarget<'_>) -> Option<TracedPicture> {
    let around = match target { RenderTarget::Reply(_, around) => around.to_vec(), _ => Vec::new() };
    let fitted = !around.is_empty();
    let (mut adapter, mut cache) = prepared_with_models(job, board, board_file, reporter, target)?;
    if fitted {
        let z = -f64::from(adapter.footprint_z_pos(false)) / (adapter.biu_to_3d_units * 1e6);
        let models = around.into_iter().map(|mut model| { model.offset[2] += z; model }).collect();
        Arc::make_mut(&mut adapter.board).footprints.push(Footprint { models, ..Footprint::default() }.into());
    }
    let reload_started = Instant::now();
    let mut camera = new_camera(job);
    reporter.report("Loading 3D models…", Severity::Info);
    let scene = raytrace_scene::reload(&adapter, &mut cache, &mut camera);
    reporter.report(format!("Reload time {:.3} s", reload_started.elapsed().as_secs_f64()), Severity::Info);
    place_camera(job, &adapter, &mut camera);
    reporter.report("Rendering: 100 ", Severity::Info);
    let render_started = Instant::now();
    let threads = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let settings = TraceSettings::from_adapter(&adapter);
    let draw = |camera: &TrackBall, size: [i32; 2]| render_picture(&scene, camera, &settings, adapter.bg_color_top, adapter.bg_color_bot, size.map(|side| side as u32), threads, &AtomicBool::new(false));
    if fitted {
        let small = [job.width / 5, job.height / 5];
        camera.set_cur_window_size(small);
        let larger = draw(&camera, small).map_or(1.0, |picture| enlargement(&picture));
        camera.set_cur_window_size([job.width, job.height]);
        camera.zoom(larger);
    }
    let picture = draw(&camera, [job.width, job.height]);
    if settings.post_processing {
        reporter.report("Rendering: Post processing shader", Severity::Info);
    }
    reporter.report(format!("Rendering time {:.3} s", render_started.elapsed().as_secs_f64()), Severity::Info);
    std::thread::spawn(move || drop((scene, adapter, cache)));
    picture
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum MissingModels {
    AsKiCad,
    Installed,
    Synthesized,
}

fn fill(adapter: &mut BoardAdapter, cache: ModelCache, missing: MissingModels, reporter: &mut Reporter) -> ModelCache {
    if missing == MissingModels::AsKiCad {
        return cache;
    }
    let mut cache = cache.with_installed_libraries();
    if missing == MissingModels::Synthesized {
        match synth::with_stand_ins(&adapter.board, &mut cache) {
            Ok((display, made)) => {
                adapter.board = Arc::new(display);
                if !made.is_empty() {
                    reporter.report(format!("Synthesized 3D parts: {}", made.len()), Severity::Info);
                }
            }
            Err(error) => reporter.report(format!("The synthesized 3D parts could not be written: {error}"), Severity::Warning),
        }
    }
    cache
}

pub(crate) fn with_scene<R>(
    job: &PcbRender,
    board: &Board,
    board_file: &BoardFile,
    missing: MissingModels,
    reporter: &mut Reporter,
    draw: impl FnOnce(&BoardAdapter, &OpenglScene, &mut TrackBall) -> R,
) -> Option<R> {
    let (mut adapter, cache) = prepared_with_models(job, board.clone(), board_file, reporter, RenderTarget::OpenGL)?;
    let mut cache = fill(&mut adapter, cache, missing, reporter);
    let reload_started = Instant::now();
    let mut camera = new_camera(job);
    let mut scene = create_scene::reload(&adapter, &mut camera);
    reporter.report("Loading 3D models…", Severity::Info);
    scene.models = create_scene::load_3d_models(&adapter, &mut cache);
    reporter.report(format!("Reload time {:.3} s", reload_started.elapsed().as_secs_f64()), Severity::Info);
    place_camera(job, &adapter, &mut camera);
    reporter.report("Rendering: 100 ", Severity::Info);
    let render_started = Instant::now();
    let picture = draw(&adapter, &scene, &mut camera);
    reporter.report(format!("Rendering time {:.3} s", render_started.elapsed().as_secs_f64()), Severity::Info);
    Some(picture)
}

pub struct FrameTimes {
    pub load: Duration,
    pub frames: Vec<Duration>,
    pub triangles: usize,
}

pub fn frame_times(job: &PcbRender, frames: usize, step: f32) -> Result<FrameTimes, String> {
    let mut reporter = Reporter::default();
    let started = Instant::now();
    let times = get_board(&job.filename, &mut reporter).and_then(|(board, board_file)| {
        with_scene(job, &board, &board_file, MissingModels::AsKiCad, &mut reporter, |adapter, scene, camera| {
            let mut headless = Headless3d::new(scene, (job.width as u32, job.height as u32));
            let load = started.elapsed();
            let frames = (0..frames)
                .map(|_| {
                    camera.rotate_z(step);
                    let frame = Instant::now();
                    headless.draw_frame(adapter, camera);
                    frame.elapsed()
                })
                .collect();
            FrameTimes { load, frames, triangles: headless.vertex_count() / 3 }
        })
    });
    times.ok_or_else(|| reporter.messages.iter().filter(|(severity, _)| *severity == Severity::Error).map(|(_, message)| message.as_str()).collect::<Vec<_>>().join(""))
}

fn deg2rad(deg: f64) -> f64 {
    deg * std::f64::consts::PI / 180.0
}

fn write(path: &Path, bytes: &[u8]) -> bool {
    kelvin_engine::atomic_file::write_output(path, bytes).is_ok()
}

fn side_index(side: RenderSide) -> i32 {
    match side {
        RenderSide::Top => 0,
        RenderSide::Bottom => 1,
        RenderSide::Left => 2,
        RenderSide::Right => 3,
        RenderSide::Front => 4,
        RenderSide::Back => 5,
    }
}

fn view_command(side: RenderSide) -> View3dType {
    match side {
        RenderSide::Top => View3dType::Top,
        RenderSide::Bottom => View3dType::Bottom,
        RenderSide::Left => View3dType::Left,
        RenderSide::Right => View3dType::Right,
        RenderSide::Front => View3dType::Front,
        RenderSide::Back => View3dType::Back,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_of_36_pixels_or_less_is_refused_where_kicad_never_ends_and_one_of_37_pixels_gets_past_the_size_check() {
        let mut job = PcbRender::default();
        job.filename = crate::ax::tests::scratch("no-such-board").join("kelvin-no-such-board.kicad_pcb").to_string_lossy().into_owned();
        for size in [1, 32, 36] {
            (job.width, job.height) = (size, 900);
            let mut reporter = Reporter::default();
            assert_eq!(job_export_render(&job, &mut reporter), ERR_ARGS, "width {size}");
            (job.width, job.height) = (1600, size);
            assert_eq!(job_export_render(&job, &mut Reporter::default()), ERR_ARGS, "height {size}");
        }
        (job.width, job.height) = (37, 37);
        assert_eq!(job_export_render(&job, &mut Reporter::default()), ERR_INVALID_INPUT_FILE, "the size check passes and the missing board is what fails");
    }

}
