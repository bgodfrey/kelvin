// Port of KiCad 10.0.8 3d-viewer/3d_rendering/opengl/3d_model.cpp (the MODEL_3D constructor and MakeBbox, the boxes
// as line segments) and 3d-viewer/3d_math.h (MaterialDiffuseToColorCAD, RGBtoGray).

use bytemuck::{Pod, Zeroable};
use kelvin_engine::pcb::model3d::s3d_model::{S3dModel, SMaterial};
use kelvin_engine::pcb::model3d::viewer::board_adapter::Bbox3d;

use super::grid::LineSegment;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaterialMode {
    Normal,
    DiffuseOnly,
    CadMode,
}

impl MaterialMode {
    pub fn from_setting(value: i32) -> MaterialMode {
        match value {
            1 => MaterialMode::DiffuseOnly,
            2 => MaterialMode::CadMode,
            _ => MaterialMode::Normal,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct ModelVertex {
    pub position: [f32; 3],
    pub normal: [i8; 4],
    pub color: [u8; 4],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelMaterial {
    pub material: SMaterial,
    pub render_idx_buffer_offset: u32,
    pub render_idx_count: u32,
    pub bbox: Bbox3d,
}

impl ModelMaterial {
    pub fn is_transparent(&self) -> bool {
        self.material.transparency > f32::EPSILON
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Model3d {
    pub materials: Vec<ModelMaterial>,
    pub vertices: Vec<ModelVertex>,
    pub indices: Vec<u32>,
    pub model_bbox: Bbox3d,
    pub mesh_bbox_lines: Vec<LineSegment>,
    pub have_opaque_meshes: bool,
    pub have_transparent_meshes: bool,
    pub material_mode: MaterialMode,
}

pub const EMPTY_BBOX: Bbox3d = Bbox3d { min: [f32::MAX; 3], max: [-f32::MAX; 3] };

pub fn bbox_is_initialized(bbox: &Bbox3d) -> bool {
    !(bbox.min.contains(&f32::MAX) || bbox.max.contains(&-f32::MAX))
}

pub fn bbox_union(bbox: &mut Bbox3d, other: &Bbox3d) {
    for axis in 0..3 {
        bbox.min[axis] = bbox.min[axis].min(other.min[axis]);
        bbox.max[axis] = bbox.max[axis].max(other.max[axis]);
    }
}

pub fn bbox_center(bbox: &Bbox3d) -> [f32; 3] {
    std::array::from_fn(|axis| (bbox.max[axis] + bbox.min[axis]) * 0.5)
}

pub fn bbox_inside(bbox: &Bbox3d, other: &Bbox3d) -> bool {
    let inside = |p: &[f32; 3]| (0..3).all(|axis| p[axis] >= bbox.min[axis] && p[axis] <= bbox.max[axis]);
    inside(&other.min) && inside(&other.max)
}

fn rgb_to_gray([r, g, b]: [f32; 3]) -> f32 {
    r * 0.2126 + g * 0.7152 + b * 0.0722
}

pub fn material_diffuse_to_color_cad(diffuse: [f32; 3]) -> [f32; 3] {
    let luminance = ((((4.0 * rgb_to_gray(diffuse)) as u32) as f32 + 0.5) / 4.0 * 1.0).min(1.0);
    let max_value = diffuse[0].max(diffuse[1]).max(diffuse[2]).max(f32::EPSILON);
    diffuse.map(|c| c / max_value * 0.125 + luminance * 0.875)
}

pub fn make_bbox(bbox: &Bbox3d, color: [f32; 4]) -> Vec<LineSegment> {
    let (min, max) = (bbox.min, bbox.max);
    let corners = [
        [min[0], min[1], min[2]],
        [max[0], min[1], min[2]],
        [max[0], max[1], min[2]],
        [min[0], max[1], min[2]],
        [min[0], min[1], max[2]],
        [max[0], min[1], max[2]],
        [max[0], max[1], max[2]],
        [min[0], max[1], max[2]],
    ];
    let color = color.map(|c| f32::from((c * 255.0).clamp(0.0, 255.0) as u8) / 255.0);
    [(0, 1), (1, 2), (2, 3), (3, 0), (4, 5), (5, 6), (6, 7), (7, 4), (0, 4), (1, 5), (2, 6), (3, 7)]
        .map(|(a, b)| LineSegment { start: corners[a], end: corners[b], color })
        .to_vec()
}

fn color_bytes(color: [f32; 3], alpha: f32) -> [u8; 4] {
    [color[0], color[1], color[2], alpha].map(|c| (c * 255.0).clamp(0.0, 255.0) as u8)
}

#[derive(Default)]
struct MeshGroup {
    vertices: Vec<ModelVertex>,
    indices: Vec<u32>,
}

impl Model3d {
    pub fn new(model: &S3dModel, material_mode: MaterialMode) -> Model3d {
        let mut materials: Vec<ModelMaterial> = model
            .materials
            .iter()
            .map(|&material| ModelMaterial { material, render_idx_buffer_offset: 0, render_idx_count: 0, bbox: EMPTY_BBOX })
            .collect();
        let mut groups: Vec<MeshGroup> = materials.iter().map(|_| MeshGroup::default()).collect();
        let (mut have_opaque_meshes, mut have_transparent_meshes) = (false, false);
        let mut model_bbox = EMPTY_BBOX;
        let mut mesh_bbox_lines = Vec::new();
        for mesh in &model.meshes {
            let index = mesh.material_idx as usize;
            if index >= materials.len() || mesh.face_idx.is_empty() || mesh.positions.is_empty() {
                continue;
            }
            let (group, material) = (&mut groups[index], &mut materials[index]);
            if material.is_transparent() && material_mode != MaterialMode::DiffuseOnly {
                have_transparent_meshes = true;
            } else {
                have_opaque_meshes = true;
            }
            let vtx_offset = group.vertices.len() as u32;
            let diffuse = material.material.diffuse;
            let alpha = 1.0 - material.material.transparency;
            let mut mesh_bbox = EMPTY_BBOX;
            let mut avg_color = diffuse;
            for (i, &position) in mesh.positions.iter().enumerate() {
                bbox_union(&mut mesh_bbox, &Bbox3d { min: position, max: position });
                let [normal_x, normal_y, normal_z] = mesh.normals[i];
                let color = mesh.colors.as_ref().map_or(diffuse, |colors| colors[i]);
                if mesh.colors.is_some() {
                    avg_color = std::array::from_fn(|c| (avg_color[c] + color[c]) * 0.5);
                }
                let color = match material_mode {
                    MaterialMode::CadMode => color_bytes(material_diffuse_to_color_cad(color), 1.0),
                    MaterialMode::Normal | MaterialMode::DiffuseOnly => color_bytes(color, alpha),
                };
                group.vertices.push(ModelVertex {
                    position,
                    normal: [normal_x, normal_y, normal_z, 1.0].map(|n| (n * 127.0).clamp(-127.0, 127.0) as i8),
                    color,
                });
            }
            if bbox_is_initialized(&mesh_bbox) {
                mesh_bbox_lines.extend(make_bbox(&mesh_bbox, [avg_color[0], avg_color[1], avg_color[2], 1.0]));
                bbox_union(&mut model_bbox, &mesh_bbox);
                bbox_union(&mut material.bbox, &mesh_bbox);
            }
            let vertex_count = mesh.positions.len() as u32;
            for triangle in mesh.face_idx.chunks_exact(3) {
                if triangle.iter().all(|&index| index < vertex_count) {
                    group.indices.extend(triangle.iter().map(|&index| index + vtx_offset));
                }
            }
        }
        let (mut vertices, mut indices) = (Vec::new(), Vec::new());
        for (group, material) in groups.into_iter().zip(&mut materials) {
            let prev_vtx_count = vertices.len() as u32;
            material.render_idx_buffer_offset = indices.len() as u32;
            material.render_idx_count = group.indices.len() as u32;
            indices.extend(group.indices.into_iter().map(|index| index + prev_vtx_count));
            vertices.extend(group.vertices);
        }
        Model3d { materials, vertices, indices, model_bbox, mesh_bbox_lines, have_opaque_meshes, have_transparent_meshes, material_mode }
    }
}
