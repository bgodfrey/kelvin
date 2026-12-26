use std::ops::Range;

use bytemuck::{Pod, Zeroable};
use kelvin_engine::pcb::footprint::{Footprint, Model3d};
use kelvin_engine::pcb::model3d::resolver::model_key;
use kelvin_engine::pcb::model3d::viewer::board_adapter::BoardAdapter;

use super::super::extruded::extruded_key;
use super::super::glm::{self, Mat4};
use super::super::render_3d_opengl::radians;
use super::scene::StudioScene;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct Instance {
    pub world: Mat4,
    pub normal: [[f32; 4]; 3],
    pub params: [f32; 4],
}

#[derive(Debug, Clone)]
pub struct MeshDraw {
    pub mesh: usize,
    pub instances: Range<u32>,
    pub see_through: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Instances {
    pub data: Vec<Instance>,
    pub draws: Vec<MeshDraw>,
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
}

fn footprint_matrix(adapter: &BoardAdapter, footprint: &Footprint) -> Mat4 {
    let biu = adapter.biu_to_3d_units;
    let zpos = adapter.footprint_z_pos(footprint.is_flipped());
    let mut matrix = glm::translation([(f64::from(footprint.pos.x) * biu) as f32, (f64::from(-footprint.pos.y) * biu) as f32, zpos]);
    if !footprint.orient.is_zero() {
        matrix = glm::rotate(&matrix, footprint.orient.as_radians() as f32, [0.0, 0.0, 1.0]);
    }
    if footprint.is_flipped() {
        matrix = glm::rotate(&matrix, std::f32::consts::PI, [0.0, 1.0, 0.0]);
        matrix = glm::rotate(&matrix, std::f32::consts::PI, [0.0, 0.0, 1.0]);
    }
    let unit = (biu * 1e6) as f32;
    glm::scale_matrix(&matrix, [unit; 3])
}

fn grow(min: &mut [f32; 3], max: &mut [f32; 3], world: &Mat4, [low_x, low_y, low_z]: [f32; 3], [high_x, high_y, high_z]: [f32; 3]) {
    for corner in 0..8 {
        let [px, py, pz] = [if corner & 1 == 0 { low_x } else { high_x }, if corner & 2 == 0 { low_y } else { high_y }, if corner & 4 == 0 { low_z } else { high_z }];
        let w = glm::mul_vec4(world, [px, py, pz, 1.0]);
        for axis in 0..3 {
            min[axis] = min[axis].min(w[axis]);
            max[axis] = max[axis].max(w[axis]);
        }
    }
}

fn model_world(fp_matrix: &Mat4, model: &Model3d) -> Mat4 {
    let [offset, rotation, scale] = [model.offset, model.rotation, model.scale].map(|v| v.map(|x| x as f32));
    let mut mtx = glm::translation(offset);
    mtx = glm::rotate(&mtx, radians(-rotation[2]), [0.0, 0.0, 1.0]);
    mtx = glm::rotate(&mtx, radians(-rotation[1]), [0.0, 1.0, 0.0]);
    mtx = glm::rotate(&mtx, radians(-rotation[0]), [1.0, 0.0, 0.0]);
    mtx = glm::scale_matrix(&mtx, scale);
    glm::mul(fp_matrix, &mtx)
}

pub fn model_bounds(adapter: &BoardAdapter, scene: &StudioScene) -> Option<([f32; 3], [f32; 3])> {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    let mut any = false;
    for footprint in &adapter.board.footprints {
        if (footprint.models.is_empty() && footprint.extruded.is_none()) || !adapter.is_footprint_shown(footprint) {
            continue;
        }
        let fp_matrix = footprint_matrix(adapter, footprint);
        for model in footprint.models.iter().filter(|model| model.show && !model.filename.is_empty()) {
            let Some(&mesh) = scene.mesh_of.get(model_key(&adapter.board, footprint, &model.filename)) else { continue };
            if model.opacity <= f64::from(f32::EPSILON) {
                continue;
            }
            let info = &scene.meshes[mesh];
            if info.bbox_min[0] <= info.bbox_max[0] {
                any = true;
                grow(&mut min, &mut max, &model_world(&fp_matrix, model), info.bbox_min, info.bbox_max);
            }
        }
        if let Some(&mesh) = scene.mesh_of.get(&extruded_key(footprint)) {
            let info = &scene.meshes[mesh];
            any = true;
            grow(&mut min, &mut max, &glm::translation([0.0; 3]), info.bbox_min, info.bbox_max);
        }
    }
    any.then_some((min, max))
}

pub fn instances(adapter: &BoardAdapter, scene: &StudioScene, highlighted: &[usize]) -> Instances {
    let mut per_mesh: Vec<[Vec<Instance>; 2]> = vec![[Vec::new(), Vec::new()]; scene.meshes.len()];
    let mut bounds_min = scene.bounds_min;
    let mut bounds_max = scene.bounds_max;
    for (index, footprint) in adapter.board.footprints.iter().enumerate() {
        if (footprint.models.is_empty() && footprint.extruded.is_none()) || !adapter.is_footprint_shown(footprint) {
            continue;
        }
        let fp_matrix = footprint_matrix(adapter, footprint);
        let selected = adapter.is_board_view && highlighted.contains(&index);
        for model in footprint.models.iter().filter(|model| model.show && !model.filename.is_empty()) {
            let Some(&mesh) = scene.mesh_of.get(model_key(&adapter.board, footprint, &model.filename)) else { continue };
            if model.opacity <= f64::from(f32::EPSILON) {
                continue;
            }
            let world = model_world(&fp_matrix, model);
            let info = &scene.meshes[mesh];
            if info.bbox_min[0] <= info.bbox_max[0] {
                grow(&mut bounds_min, &mut bounds_max, &world, info.bbox_min, info.bbox_max);
            }
            let opacity = model.opacity.min(1.0) as f32;
            let instance = Instance { world, normal: glm::inverse_transpose3(&world), params: [if selected { 1.0 } else { 0.0 }, opacity, index as f32, 0.0] };
            per_mesh[mesh][usize::from(opacity < 1.0)].push(instance);
        }
        if let Some(&mesh) = scene.mesh_of.get(&extruded_key(footprint)) {
            let world = glm::translation([0.0; 3]);
            let info = &scene.meshes[mesh];
            grow(&mut bounds_min, &mut bounds_max, &world, info.bbox_min, info.bbox_max);
            let see_through = footprint.extruded.as_ref().is_some_and(|body| body.rgba()[3] < 1.0);
            let instance = Instance { world, normal: glm::inverse_transpose3(&world), params: [if selected { 1.0 } else { 0.0 }, 1.0, index as f32, 0.0] };
            per_mesh[mesh][usize::from(see_through)].push(instance);
        }
    }
    let mut result = Instances { bounds_min, bounds_max, ..Instances::default() };
    for (mesh, groups) in per_mesh.into_iter().enumerate() {
        for (see_through, group) in groups.into_iter().enumerate() {
            if group.is_empty() {
                continue;
            }
            let start = result.data.len() as u32;
            result.data.extend(group);
            result.draws.push(MeshDraw { mesh, instances: start..result.data.len() as u32, see_through: see_through == 1 });
        }
    }
    result
}
