use std::path::{Path, PathBuf};
use std::sync::Arc;

use kelvin_engine::pcb::export::Reporter;
use kelvin_engine::pcb::footprint::{Footprint, Model3d};
use kelvin_engine::pcb::model3d::cache::ModelCache;
use kelvin_engine::pcb::model3d::resolver::model_key;
use kelvin_engine::pcb::model3d::viewer::board_adapter::{BoardAdapter, RANGE_SCALE_3D};

use crate::model3d::camera::{TrackBall, View3dType};
use crate::model3d::{create_scene, glm};
use crate::model3d::pbr::scene::{model_arrays, Made};
use crate::model3d::pbr::{instances, place_key, Backdrop, Effects, Instances, ModelArrays, Preset, StudioHeadless, StudioScene, View};

use super::picture::{drawn_points, frame};
use super::{board3d, sanitize, ExportError, Input};

const LENS_DEGREES: f32 = 24.0;
const MARGIN: f32 = 0.07;

pub struct CasePiece {
    pub file: PathBuf,
    pub lift: f64,
    pub made: Made,
}

pub struct CaseShot {
    pub tilt_degrees: f32,
    pub turn_degrees: f32,
    pub open: bool,
    pub size: (u32, u32),
}

pub fn add_case<'a>(adapter: &mut BoardAdapter, pieces: impl Iterator<Item = (&'a Path, f64)>, opacity: f64) {
    let z = -f64::from(adapter.footprint_z_pos(false)) / (adapter.biu_to_3d_units * 1e6);
    let models = pieces.map(|(file, lift)| Model3d {
        filename: file.to_string_lossy().into_owned(),
        offset: [0.0, 0.0, z + lift],
        scale: [1.0; 3],
        rotation: [0.0; 3],
        opacity,
        show: true,
    }).collect();
    Arc::make_mut(&mut adapter.board).footprints.push(Footprint { models, ..Footprint::default() }.into());
}

pub fn finish_case<'a>(studio: &mut StudioScene, adapter: &BoardAdapter, pieces: impl Iterator<Item = (&'a Path, Made)>) {
    let Some(case) = adapter.board.footprints.last() else { return };
    for (file, made) in pieces {
        studio.finish_mesh(model_key(&adapter.board, case, &file.to_string_lossy()), made);
    }
}

fn case_points(studio: &StudioScene, placed: &Instances, arrays: ModelArrays) -> Vec<[f32; 4]> {
    let mut points = Vec::new();
    for draw in &placed.draws {
        let mesh = &studio.meshes[draw.mesh];
        if mesh.made.is_none() {
            continue;
        }
        for part in &mesh.parts {
            let start = (mesh.first_index + part.first_index) as usize;
            for instance in &placed.data[draw.instances.start as usize..draw.instances.end as usize] {
                points.extend(arrays.indices[start..start + part.index_count as usize].iter().map(|&i| {
                    let [x, y, z] = arrays.vertices[i as usize].position;
                    glm::mul_vec4(&instance.world, [x, y, z, 1.0])
                }));
            }
        }
    }
    if points.is_empty() { drawn_points(studio, placed) } else { points }
}

pub fn case_photos(input: &Input, models: Option<&Path>, pieces: &[CasePiece], shots: &[CaseShot], preset: Preset, samples: u32, reporter: &mut Reporter) -> Result<Vec<Vec<u8>>, ExportError> {
    let folder = models.or(input.file.parent()).unwrap_or(Path::new("."));
    let mut cache = ModelCache::new(input.project, folder).substituting_missing_wrl().memory_only().with_installed_libraries();
    let mut adapter = board3d::viewer_adapter(&sanitize::without_placeholder_drills(input.board), input.project, false, reporter)?;
    add_case(&mut adapter, pieces.iter().map(|piece| (piece.file.as_path(), 0.0)), 1.0);
    let mut start = TrackBall::new(2.0 * RANGE_SCALE_3D);
    start.perspective_angle = LENS_DEGREES;
    start.max_zoom *= 4.0;
    let board = adapter.board.clone();
    let mut scene = std::thread::scope(|scope| {
        scope.spawn(|| cache.preload_footprints(&board));
        create_scene::reload(&adapter, &mut start)
    });
    scene.models = create_scene::load_3d_models(&adapter, &mut cache);
    let mut studio = StudioScene::new(&adapter, &scene, None);
    finish_case(&mut studio, &adapter, pieces.iter().map(|piece| (piece.file.as_path(), piece.made)));
    let (vertices, indices) = model_arrays(&scene);
    let arrays = || ModelArrays { vertices: &vertices, indices: &indices };
    let key = place_key(&adapter, &studio, &[]);
    let mut headless: Option<StudioHeadless> = None;
    let mut photos: Vec<Vec<u8>> = shots.iter().map(|_| Vec::new()).collect();
    for open in [false, true] {
        if !shots.iter().any(|shot| shot.open == open) {
            continue;
        }
        if open && let Some(case) = Arc::make_mut(&mut adapter.board).footprints.last_mut() {
            for (model, piece) in case.models.iter_mut().zip(pieces) {
                model.offset[2] += piece.lift;
            }
        }
        let placed = instances(&adapter, &studio, &[]);
        let points = case_points(&studio, &placed, arrays());
        let headless = headless.get_or_insert_with(|| StudioHeadless::new(&studio, arrays(), (16, 16)));
        let mut photographer = headless.photographer(&studio, arrays(), &placed, key.layers, true).map_err(ExportError::Board)?;
        for (shot, photo) in shots.iter().zip(&mut photos).filter(|(shot, _)| shot.open == open) {
            let mut camera = start.clone();
            camera.set_cur_window_size([shot.size.0 as i32, shot.size.1 as i32]);
            camera.view_command_t1(View3dType::Top);
            camera.rotate_x_t1(shot.tilt_degrees.to_radians());
            camera.rotate_z_t1(shot.turn_degrees.to_radians());
            camera.interpolate(1.0);
            camera.set_t0_and_t1_current_t();
            for _ in 0..2 {
                frame(&mut camera, &points, MARGIN);
            }
            camera.parameters_changed();
            photographer.resize(shot.size);
            let view = View { camera: &camera, effects: Effects::default(), preset, key: key.clone(), backdrop: Backdrop::Studio, selection: [0.0; 3] };
            *photo = photographer.picture(&view, None, samples, |_| true).expect("uninterrupted exposure");
        }
    }
    Ok(photos)
}
