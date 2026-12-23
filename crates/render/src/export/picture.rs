use std::sync::Arc;

use kelvin_engine::pcb::export::Reporter;
use kelvin_engine::pcb::model3d::viewer::board_adapter::RANGE_SCALE_3D;

use crate::model3d::camera::{ProjectionType, TrackBall, View3dType};
use crate::model3d::glm;
use crate::model3d::pbr::scene::model_arrays;
use crate::model3d::pbr::{instances, place_key, Backdrop, Instances, ModelArrays, Preset, StudioHeadless, StudioScene, View};
use crate::model3d::{create_scene, synth};

use super::{board3d, model_cache, sanitize, ExportError, Input};

const MARGIN: f32 = 0.03;
const HEIGHT_PASSES: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    pub width: u32,
    pub height: Option<u32>,
    pub tilt_degrees: f32,
    pub turn_degrees: f32,
    pub bottom: bool,
}

impl Default for Shot {
    fn default() -> Shot {
        Shot { width: 1200, height: Some(800), tilt_degrees: -42.0, turn_degrees: -24.0, bottom: false }
    }
}

pub fn studio_picture(input: &Input, shot: Shot, reporter: &mut Reporter) -> Result<((u32, u32), Vec<u8>), ExportError> {
    super::refuse_unread(input)?;
    let mut adapter = board3d::viewer_adapter(&sanitize::without_placeholder_drills(input.board), input.project, false, reporter)?;
    let mut cache = model_cache(input);
    if let Ok((display, _)) = synth::with_stand_ins(&adapter.board, &mut cache) {
        adapter.board = Arc::new(display);
    }
    let mut camera = TrackBall::new(2.0 * RANGE_SCALE_3D);
    camera.set_projection(ProjectionType::Perspective);
    camera.set_cur_window_size([shot.width as i32, shot.height.unwrap_or(shot.width) as i32]);
    let mut scene = create_scene::reload(&adapter, &mut camera);
    scene.models = create_scene::load_3d_models(&adapter, &mut cache);
    camera.view_command_t1(if shot.bottom { View3dType::Bottom } else { View3dType::Top });
    camera.rotate_x_t1(shot.tilt_degrees.to_radians());
    camera.rotate_z_t1(shot.turn_degrees.to_radians());
    camera.interpolate(1.0);
    camera.set_t0_and_t1_current_t();
    let studio = StudioScene::new(&adapter, &scene, None);
    let placed = instances(&adapter, &studio, &[]);
    let points = drawn_points(&studio, &placed);
    frame(&mut camera, &points);
    if shot.height.is_none() {
        for _ in 0..HEIGHT_PASSES {
            camera.set_cur_window_size([shot.width as i32, followed_height(&camera, &points) as i32]);
            frame(&mut camera, &points);
        }
    }
    let size = (shot.width, camera.window_size[1] as u32);
    camera.parameters_changed();
    let (vertices, indices) = model_arrays(&scene);
    let mut headless = StudioHeadless::new(&studio, ModelArrays { vertices: &vertices, indices: &indices }, size);
    let view = View { camera: &camera, preset: Preset::default(), key: place_key(&adapter, &studio, &[]), backdrop: Backdrop::Studio, selection: [0.0; 3] };
    headless.draw(&studio, &view, &|| placed.clone());
    Ok((size, headless.rgba()))
}

fn corners(low: [f32; 3], high: [f32; 3]) -> impl Iterator<Item = [f32; 4]> {
    (0..8).map(move |i| [if i & 1 == 0 { low[0] } else { high[0] }, if i & 2 == 0 { low[1] } else { high[1] }, if i & 4 == 0 { low[2] } else { high[2] }, 1.0])
}

fn drawn_points(studio: &StudioScene, placed: &Instances) -> Vec<[f32; 4]> {
    let mut points: Vec<[f32; 4]> = corners(studio.bounds_min, studio.bounds_max).collect();
    for draw in &placed.draws {
        let mesh = &studio.meshes[draw.mesh];
        if mesh.bbox_min[0] > mesh.bbox_max[0] {
            continue;
        }
        for instance in &placed.data[draw.instances.start as usize..draw.instances.end as usize] {
            points.extend(corners(mesh.bbox_min, mesh.bbox_max).map(|corner| glm::mul_vec4(&instance.world, corner)));
        }
    }
    points
}

fn followed_height(camera: &TrackBall, points: &[[f32; 4]]) -> u32 {
    let projection = glm::mul(&camera.projection_matrix, &camera.view_matrix);
    let (mut low, mut high) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
    for &point in points {
        let clip = glm::mul_vec4(&projection, point);
        for axis in 0..2 {
            low[axis] = low[axis].min(clip[axis] / clip[3]);
            high[axis] = high[axis].max(clip[axis] / clip[3]);
        }
    }
    let [width, height] = camera.window_size.map(|v| v as f32);
    let aspect = (high[1] - low[1]) * height / ((high[0] - low[0]) * width);
    let across = width * (1.0 - 2.0 * MARGIN);
    let followed = if aspect >= 1.0 { across * aspect + 2.0 * MARGIN * width } else { width * aspect / (1.0 - 2.0 * MARGIN + 2.0 * MARGIN * aspect) };
    (followed.round() as u32).clamp(camera.window_size[0] as u32 / 5, camera.window_size[0] as u32 * 4)
}

fn frame(camera: &mut TrackBall, points: &[[f32; 4]]) {
    let [width, height] = camera.window_size.map(|v| v as f32);
    let margin = MARGIN * width.min(height);
    let slopes = [camera.frustum.tang * camera.frustum.ratio * (1.0 - 2.0 * margin / width), camera.frustum.tang * (1.0 - 2.0 * margin / height)];
    let mut reach = [[f32::NEG_INFINITY; 2]; 2];
    for &point in points {
        let seen = glm::mul_vec4(&camera.view_matrix, point);
        let turned: [f32; 3] = std::array::from_fn(|i| seen[i] - camera.camera_pos[i]);
        for axis in 0..2 {
            reach[axis][0] = reach[axis][0].max(turned[axis] + slopes[axis] * turned[2]);
            reach[axis][1] = reach[axis][1].max(-turned[axis] + slopes[axis] * turned[2]);
        }
    }
    let distance = ((reach[0][0] + reach[0][1]) / (2.0 * slopes[0])).max((reach[1][0] + reach[1][1]) / (2.0 * slopes[1]));
    let wanted = [(reach[0][1] - reach[0][0]) / 2.0, (reach[1][1] - reach[1][0]) / 2.0, -distance];
    camera.pan(std::array::from_fn(|i| wanted[i] - camera.camera_pos[i]));
}
