// Port of KiCad 10.0.8 3d-viewer/3d_cache/sg/ifsg_api.cpp (S3D::GetModel, formatMaterial), scenegraph.cpp
// (SCENEGRAPH::Prepare), sg_shape.cpp (SGSHAPE::Prepare), sg_faceset.cpp (SGFACESET::validate) and sg_node.cpp
// (S3D::GetMatIndex), with the glm functions that they call.

use std::collections::HashMap;

use super::sg::{owned_then_referenced, Appearance, Link, Scene};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SMaterial {
    pub ambient: [f32; 3],
    pub diffuse: [f32; 3],
    pub emissive: [f32; 3],
    pub specular: [f32; 3],
    pub shininess: f32,
    pub transparency: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub colors: Option<Vec<[f32; 3]>>,
    pub face_idx: Vec<u32>,
    pub material_idx: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct S3dModel {
    pub materials: Vec<SMaterial>,
    pub meshes: Vec<SMesh>,
}

type DMat4 = [[f64; 4]; 4];

const IDENTITY: DMat4 = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];

fn mul(a: &DMat4, b: &DMat4) -> DMat4 {
    let mut out = [[0.0; 4]; 4];
    for (column, b) in out.iter_mut().zip(b) {
        for (row, value) in column.iter_mut().enumerate() {
            *value = a[0][row] * b[0] + a[1][row] * b[1] + a[2][row] * b[2] + a[3][row] * b[3];
        }
    }
    out
}

fn mul_vec4(m: &DMat4, v: [f64; 4]) -> [f64; 4] {
    std::array::from_fn(|row| (m[0][row] * v[0] + m[1][row] * v[1]) + (m[2][row] * v[2] + m[3][row] * v[3]))
}

fn translate([x, y, z]: [f64; 3]) -> DMat4 {
    let mut m = IDENTITY;
    m[3] = [x, y, z, 1.0];
    m
}

fn scale(v: [f64; 3]) -> DMat4 {
    let mut m = IDENTITY;
    for (axis, factor) in v.into_iter().enumerate() {
        m[axis][axis] = factor;
    }
    m
}

fn rotate(angle: f64, v: [f64; 3]) -> DMat4 {
    let (c, s) = (angle.cos(), angle.sin());
    let length = crate::geom::xyz::length(v);
    let axis = v.map(|x| x / length);
    let temp = axis.map(|x| (1.0 - c) * x);
    [
        [c + temp[0] * axis[0], temp[0] * axis[1] + s * axis[2], temp[0] * axis[2] - s * axis[1], 0.0],
        [temp[1] * axis[0] - s * axis[2], c + temp[1] * axis[1], temp[1] * axis[2] + s * axis[0], 0.0],
        [temp[2] * axis[0] + s * axis[1], temp[2] * axis[1] - s * axis[0], c + temp[2] * axis[2], 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

struct MatList {
    order: Vec<Option<usize>>,
    map: HashMap<usize, u32>,
}

impl MatList {
    fn get_mat_index(&mut self, appearance: usize) -> u32 {
        *self.map.entry(appearance).or_insert_with(|| {
            self.order.push(Some(appearance));
            self.order.len() as u32 - 1
        })
    }
}

fn format_material(app: &Appearance) -> SMaterial {
    SMaterial {
        ambient: std::array::from_fn(|i| app.ambient[i] * app.diffuse[i]),
        diffuse: app.diffuse,
        emissive: app.emissive,
        specular: app.specular,
        shininess: app.shininess,
        transparency: app.transparency,
    }
}

const DEFAULT_APPEARANCE: Appearance = Appearance {
    ambient: [0.6; 3],
    diffuse: [0.6; 3],
    emissive: [0.0; 3],
    specular: [0.6; 3],
    shininess: 0.05,
    transparency: 0.0,
};

struct Preparer<'a> {
    scene: &'a Scene,
    materials: MatList,
    meshes: Vec<SMesh>,
}

impl Preparer<'_> {
    fn transform(&mut self, t: usize, parent: Option<&DMat4>) {
        let node = &self.scene.transforms[t];
        let rm = rotate(node.rotation_angle, node.rotation_axis);
        let tm = translate(node.translation);
        let cm = translate(node.center);
        let ncm = translate(node.center.map(|x| -x));
        let sm = scale(node.scale);
        let srm = rotate(node.scale_angle, node.scale_axis);
        let nsrm = rotate(-node.scale_angle, node.scale_axis);
        let mut tx0 = match parent {
            Some(parent) => mul(parent, &tm),
            None => tm,
        };
        for m in [&cm, &rm, &srm, &sm, &nsrm, &ncm] {
            tx0 = mul(&tx0, m);
        }
        for s in owned_then_referenced(&node.shapes) {
            self.shape(s, &tx0);
        }
        for child in owned_then_referenced(&node.transforms) {
            self.transform(child, Some(&tx0));
        }
    }

    fn shape(&mut self, s: usize, transform: &DMat4) {
        let scene = self.scene;
        let shape = &scene.shapes[s];
        let Some(f) = shape.face_set.map(Link::index) else { return };
        if !validate(scene, f) {
            return;
        }
        let material_idx = shape.appearance.map_or(0, |a| self.materials.get_mat_index(a.index()));
        let face_set = &scene.face_sets[f];
        let coords = &scene.coords[face_set.coords.expect("a validated face set has coordinates").index()];
        let normals = &scene.normals[face_set.normals.expect("a validated face set has normals").index()];
        let indices = &scene.coord_indices[face_set.coord_index.expect("a validated face set has indices")];
        let colors = face_set.colors.map(|c| &scene.colors[c.index()]);
        if colors.is_some_and(|colors| colors.len() < coords.len()) {
            return;
        }
        let mut vertices: Vec<usize> = Vec::new();
        let mut index_map: HashMap<i32, u32> = HashMap::new();
        for &index in indices {
            index_map.entry(index).or_insert_with(|| {
                vertices.push(index as usize);
                vertices.len() as u32 - 1
            });
        }
        if vertices.len() < 3 {
            return;
        }
        let position = |[x, y, z]: [f64; 3]| {
            let [x, y, z, _] = mul_vec4(transform, [x, y, z, 1.0]);
            [x, y, z].map(|value| value as f32)
        };
        let normal = |[x, y, z]: [f64; 3]| {
            let [x, y, z, _] = mul_vec4(transform, [x, y, z, 0.0]);
            [x, y, z].map(|value| value as f32)
        };
        self.meshes.push(SMesh {
            positions: vertices.iter().map(|&v| position(coords[v])).collect(),
            normals: vertices.iter().map(|&v| normal(normals[v])).collect(),
            colors: colors.map(|colors| vertices.iter().map(|&v| colors[v]).collect()),
            face_idx: indices.iter().map(|index| index_map[index]).collect(),
            material_idx,
        });
    }
}

fn validate(scene: &Scene, f: usize) -> bool {
    let face_set = &scene.face_sets[f];
    let (Some(coords), Some(normals), Some(indices)) = (face_set.coords, face_set.normals, face_set.coord_index) else {
        return false;
    };
    let coords = scene.coords[coords.index()].len();
    let indices = &scene.coord_indices[indices];
    if coords < 3 || indices.len() < 3 || indices.len() % 3 > 0 {
        return false;
    }
    if indices.iter().any(|&index| index < 0 || index as usize >= coords) {
        return false;
    }
    scene.normals[normals.index()].len() == coords
}

impl Scene {
    pub fn get_model(&self) -> Option<S3dModel> {
        if self.transforms.is_empty() {
            return None;
        }
        let mut preparer = Preparer { scene: self, materials: MatList { order: vec![None], map: HashMap::new() }, meshes: Vec::new() };
        preparer.transform(0, None);
        if preparer.meshes.is_empty() {
            return None;
        }
        let materials = preparer.materials.order.iter().map(|a| format_material(a.map_or(&DEFAULT_APPEARANCE, |a| &self.appearances[a]))).collect();
        Some(S3dModel { materials, meshes: preparer.meshes })
    }
}
