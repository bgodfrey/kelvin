// Port of KiCad 10.0.8 3d-viewer/3d_cache/sg/scenegraph.cpp, sg_shape.cpp, sg_appearance.cpp, sg_faceset.cpp,
// sg_coords.cpp, sg_normals.cpp, sg_index.cpp, sg_node.cpp (node names), sg_base.cpp (SGVECTOR), sg_helpers.cpp
// (FormatFloat, FormatPoint, FormatOrientation, degenerate), sg_colors.cpp and ifsg_api.cpp (WriteVRML, CalcTriNorm).

use std::fmt::Write;

use rayon::prelude::*;
use serde::Serialize;

use crate::geom::xyz::{cross, dot, sub};
use crate::plot::fmt::general;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Link {
    Child(usize),
    Ref(usize),
}

impl Link {
    pub fn index(self) -> usize {
        match self {
            Link::Child(i) | Link::Ref(i) => i,
        }
    }

    fn child(self) -> Option<usize> {
        match self {
            Link::Child(i) => Some(i),
            Link::Ref(_) => None,
        }
    }

    fn shifted(self, base: usize) -> Link {
        match self {
            Link::Child(i) => Link::Child(i + base),
            Link::Ref(i) => Link::Ref(i + base),
        }
    }
}

fn children(links: &[Link]) -> impl Iterator<Item = usize> + '_ {
    links.iter().filter_map(|l| l.child())
}

pub(super) fn owned_then_referenced(links: &[Link]) -> impl Iterator<Item = usize> + '_ {
    let referenced = links.iter().filter_map(|l| match l {
        Link::Ref(i) => Some(*i),
        Link::Child(_) => None,
    });
    children(links).chain(referenced)
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Transform {
    pub center: [f64; 3],
    pub rotation_axis: [f64; 3],
    pub rotation_angle: f64,
    pub scale: [f64; 3],
    pub scale_axis: [f64; 3],
    pub scale_angle: f64,
    pub translation: [f64; 3],
    pub transforms: Vec<Link>,
    pub shapes: Vec<Link>,
}

impl Default for Transform {
    fn default() -> Self {
        Transform {
            center: [0.0; 3],
            rotation_axis: [0.0, 0.0, 1.0],
            rotation_angle: 0.0,
            scale: [1.0; 3],
            scale_axis: [0.0, 0.0, 1.0],
            scale_angle: 0.0,
            translation: [0.0; 3],
            transforms: Vec::new(),
            shapes: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Shape {
    pub appearance: Option<Link>,
    pub face_set: Option<Link>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Appearance {
    pub ambient: [f32; 3],
    pub diffuse: [f32; 3],
    pub emissive: [f32; 3],
    pub specular: [f32; 3],
    pub shininess: f32,
    pub transparency: f32,
}

impl Default for Appearance {
    fn default() -> Self {
        Appearance {
            ambient: [0.05317, 0.17879, 0.01804],
            diffuse: [0.8, 0.8, 0.8],
            emissive: [0.0; 3],
            specular: [0.0; 3],
            shininess: 0.2,
            transparency: 0.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FaceSet {
    pub coords: Option<Link>,
    pub coord_index: Option<usize>,
    pub normals: Option<Link>,
    pub colors: Option<Link>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Scene {
    pub transforms: Vec<Transform>,
    pub shapes: Vec<Shape>,
    pub appearances: Vec<Appearance>,
    pub face_sets: Vec<FaceSet>,
    pub coords: Vec<Vec<[f64; 3]>>,
    pub coord_indices: Vec<Vec<i32>>,
    pub normals: Vec<Vec<[f64; 3]>>,
    pub colors: Vec<Vec<[f32; 3]>>,
}

pub fn sg_vector(x: f64, y: f64, z: f64) -> [f64; 3] {
    let (dx, dy, dz) = (x * x, y * y, z * z);
    let dv2 = (dx + dy + dz).sqrt();
    if dx + dy + dz < 1e-8 {
        return [0.0, 0.0, 1.0];
    }
    [x / dv2, y / dv2, z / dv2]
}

fn degenerate([a, b, c]: [[f64; 3]; 3]) -> bool {
    let d2 = |a: [f64; 3], b: [f64; 3]| {
        let d = sub(b, a);
        dot(d, d)
    };
    d2(a, b) < 1e-15 || d2(a, c) < 1e-15 || d2(b, c) < 1e-15
}

pub fn calc_tri_norm(p1: [f64; 3], p2: [f64; 3], p3: [f64; 3]) -> [f64; 3] {
    if degenerate([p1, p2, p3]) {
        return sg_vector(0.0, 0.0, 1.0);
    }
    let [x, y, z] = cross(sub(p2, p1), sub(p3, p1));
    sg_vector(x, y, z)
}

pub fn calc_triangle_normals(coords: &[[f64; 3]], index: &[i32]) -> Option<Vec<[f64; 3]>> {
    if coords.len() < 3 || index.is_empty() || index.len() % 3 != 0 {
        return None;
    }
    let mut sums = vec![[0.0; 3]; coords.len()];
    for triangle in index.chunks_exact(3) {
        let mut points = [[0.0; 3]; 3];
        for (point, &i) in points.iter_mut().zip(triangle) {
            *point = *coords.get(usize::try_from(i).ok()?)?;
        }
        let triad = if degenerate(points) {
            [0.0; 3]
        } else {
            let [a, b, c] = points;
            cross(sub(b, a), sub(c, a))
        };
        for &i in triangle {
            for (sum, component) in sums[i as usize].iter_mut().zip(triad) {
                *sum += component;
            }
        }
    }
    Some(sums.into_iter().map(|[x, y, z]| sg_vector(x, y, z)).collect())
}

pub fn format_float(value: f64) -> String {
    if value < 1e-8 && value > -1e-8 {
        return "0".to_string();
    }
    let result = general(value, 8);
    if !result.contains('.') {
        return result;
    }
    match result.find(['e', 'E']) {
        None => result.trim_end_matches('0').to_string(),
        Some(p) if result.as_bytes()[p - 1] == b'0' => format!("{}{}", result[..p].trim_end_matches('0'), &result[p..]),
        Some(_) => result,
    }
}

fn format_triplet(v: [f64; 3]) -> String {
    v.map(format_float).join(" ")
}

fn format_orientation(axis: [f64; 3], rotation: f64) -> String {
    format!("{} {}", format_triplet(axis), format_float(rotation))
}

fn to_vrml_units(p: [f64; 3]) -> [f64; 3] {
    p.map(|value| value / 2.54)
}

const FORMAT_RUN: usize = 1024;
const TXFM: usize = 0;
const SHAPE: usize = 1;
const APP: usize = 2;
const FACE: usize = 3;
const COORD: usize = 4;
const NORM: usize = 5;
const COL: usize = 6;
const PREFIXES: [&str; 7] = ["TXFM", "SHAPE", "APP", "FACE", "COORD", "NORM", "COL"];

struct Names {
    names: [Vec<String>; 7],
    counts: [usize; 7],
}

impl Names {
    fn rename(&mut self, kind: usize, index: usize) {
        self.counts[kind] += 1;
        self.names[kind][index] = format!("{}_{}", PREFIXES[kind], self.counts[kind]);
    }

    fn get(&mut self, kind: usize, index: usize) -> String {
        if self.names[kind][index].is_empty() {
            self.rename(kind, index);
        }
        self.names[kind][index].clone()
    }
}

struct Writer<'a> {
    scene: &'a Scene,
    names: Names,
    written: [Vec<bool>; 7],
    out: String,
}

impl Writer<'_> {
    fn rename_transform(&mut self, t: usize) {
        self.names.rename(TXFM, t);
        let transform = &self.scene.transforms[t];
        for s in children(&transform.shapes) {
            self.rename_shape(s);
        }
        for child in children(&transform.transforms) {
            self.rename_transform(child);
        }
    }

    fn rename_shape(&mut self, s: usize) {
        self.names.rename(SHAPE, s);
        let shape = &self.scene.shapes[s];
        if let Some(a) = shape.appearance.and_then(Link::child) {
            self.names.rename(APP, a);
        }
        if let Some(f) = shape.face_set.and_then(Link::child) {
            self.names.rename(FACE, f);
            let face_set = &self.scene.face_sets[f];
            if let Some(c) = face_set.colors.and_then(Link::child) {
                self.names.rename(COL, c);
            }
            if let Some(c) = face_set.coords.and_then(Link::child) {
                self.names.rename(COORD, c);
            }
            if let Some(n) = face_set.normals.and_then(Link::child) {
                self.names.rename(NORM, n);
            }
        }
    }

    fn first_write(&mut self, kind: usize, index: usize) -> bool {
        !std::mem::replace(&mut self.written[kind][index], true)
    }

    fn write_transform(&mut self, t: usize) {
        let transform = &self.scene.transforms[t];
        if transform.transforms.is_empty() && transform.shapes.is_empty() {
            return;
        }
        let name = self.names.get(TXFM, t);
        if !self.first_write(TXFM, t) {
            let _ = writeln!(self.out, "USE {name}");
            return;
        }
        let _ = writeln!(self.out, "DEF {name} Transform {{");
        let _ = writeln!(self.out, "  center {}", format_triplet(to_vrml_units(transform.center)));
        let _ = writeln!(self.out, "  rotation {}", format_orientation(transform.rotation_axis, transform.rotation_angle));
        let _ = writeln!(self.out, "  scale {}", format_triplet(transform.scale));
        let _ = writeln!(self.out, "  scaleOrientation {}", format_orientation(transform.scale_axis, transform.scale_angle));
        let _ = writeln!(self.out, "  translation {}", format_triplet(to_vrml_units(transform.translation)));
        self.out.push_str(" children [\n");
        for child in owned_then_referenced(&transform.transforms) {
            self.write_transform(child);
        }
        for s in owned_then_referenced(&transform.shapes) {
            self.write_shape(s);
        }
        self.out.push_str("] }\n");
    }

    fn write_shape(&mut self, s: usize) {
        let shape = &self.scene.shapes[s];
        if shape.appearance.is_none() && shape.face_set.is_none() {
            return;
        }
        let name = self.names.get(SHAPE, s);
        if !self.first_write(SHAPE, s) {
            let _ = writeln!(self.out, " USE {name}");
            return;
        }
        let _ = writeln!(self.out, "DEF {name} Shape {{");
        if let Some(a) = shape.appearance {
            self.write_appearance(a.index());
        }
        if let Some(f) = shape.face_set {
            self.write_face_set(f.index());
        }
        self.out.push_str("}\n");
    }

    fn write_appearance(&mut self, a: usize) {
        let name = self.names.get(APP, a);
        if !self.first_write(APP, a) {
            let _ = writeln!(self.out, " appearance USE {name}");
            return;
        }
        let _ = writeln!(self.out, " appearance DEF {name} Appearance {{");
        self.out.push_str("  material Material {\n");
        let app = &self.scene.appearances[a];
        let luminance = |c: [f32; 3]| dot([0.212671, 0.71516, 0.072169], c.map(f64::from)) as f32;
        let mut amb = luminance(app.ambient);
        let mut den = luminance(app.diffuse);
        if den < 0.004 {
            den = 0.004;
        }
        amb /= den;
        if amb > 1.0 {
            amb = 1.0;
        }
        let color = |c: [f32; 3]| format_triplet(c.map(f64::from));
        let _ = writeln!(self.out, "   ambientIntensity {}", format_float(f64::from(amb)));
        let _ = writeln!(self.out, "   diffuseColor {}", color(app.diffuse));
        let _ = writeln!(self.out, "   emissiveColor {}", color(app.emissive));
        let _ = writeln!(self.out, "   shininess {}", format_float(f64::from(app.shininess)));
        let _ = writeln!(self.out, "   specularColor {}", color(app.specular));
        let _ = writeln!(self.out, "   transparency {}", format_float(f64::from(app.transparency)));
        self.out.push_str("} }\n");
    }

    fn write_face_set(&mut self, f: usize) {
        let face_set = &self.scene.face_sets[f];
        let (Some(coords), Some(coord_index)) = (face_set.coords, face_set.coord_index) else {
            return;
        };
        let name = self.names.get(FACE, f);
        if !self.first_write(FACE, f) {
            let _ = writeln!(self.out, "USE {name}");
            return;
        }
        let _ = writeln!(self.out, " geometry DEF {name} IndexedFaceSet {{");
        let points: Vec<String> = self.scene.coords[coords.index()].par_iter().with_min_len(FORMAT_RUN).map(|&p| format_triplet(to_vrml_units(p))).collect();
        self.write_list(COORD, coords.index(), &points, "  coord", "Coordinate { point");
        self.write_coord_index(coord_index);
        if let Some(normals) = face_set.normals {
            self.out.push_str("  normalPerVertex TRUE\n");
            let vectors: Vec<String> = self.scene.normals[normals.index()].par_iter().with_min_len(FORMAT_RUN).map(|&n| format_triplet(n)).collect();
            self.write_list(NORM, normals.index(), &vectors, "  normal", "Normal { vector");
        }
        if let Some(colors) = face_set.colors {
            let color = |c: &[f32; 3]| format_triplet(c.map(f64::from));
            let values: Vec<String> = self.scene.colors[colors.index()].par_iter().with_min_len(FORMAT_RUN).map(color).collect();
            self.write_list(COL, colors.index(), &values, "color", "Color { color");
        }
        self.out.push_str("}\n");
    }

    fn write_list(&mut self, kind: usize, index: usize, values: &[String], field: &str, node: &str) {
        if values.is_empty() {
            return;
        }
        let name = self.names.get(kind, index);
        if !self.first_write(kind, index) {
            let _ = writeln!(self.out, "{field} USE {name}");
            return;
        }
        let _ = write!(self.out, "{field} DEF {name} {node} [\n  ");
        let mut nline = false;
        for (i, value) in values.iter().enumerate() {
            self.out.push_str(value);
            if i + 1 < values.len() {
                self.out.push(',');
                if nline {
                    self.out.push_str("\n  ");
                }
                nline = !nline;
            }
        }
        self.out.push_str("] }\n");
    }

    fn write_coord_index(&mut self, index: usize) {
        let indices = &self.scene.coord_indices[index];
        if indices.is_empty() {
            return;
        }
        assert!(indices.len() % 3 == 0, "a coordinate index of triangles");
        self.out.push_str(" coordIndex [\n  ");
        let (mut nv0, mut nv1) = (0, 0);
        for (i, value) in indices.iter().enumerate() {
            let _ = write!(self.out, "{value}");
            nv0 += 1;
            if nv0 == 3 {
                self.out.push_str(",-1");
                nv1 += 1;
                nv0 = 0;
            }
            if i + 1 < indices.len() {
                self.out.push(',');
                if nv1 == 8 {
                    nv1 = 0;
                    self.out.push_str("\n  ");
                }
            }
        }
        self.out.push_str("]\n");
    }
}

impl Scene {
    pub fn write_vrml(&self) -> String {
        let sizes = [
            self.transforms.len(),
            self.shapes.len(),
            self.appearances.len(),
            self.face_sets.len(),
            self.coords.len(),
            self.normals.len(),
            self.colors.len(),
        ];
        let names = Names { names: sizes.map(|n| vec![String::new(); n]), counts: [0; 7] };
        let written = sizes.map(|n| vec![false; n]);
        let mut writer = Writer { scene: self, names, written, out: String::from("#VRML V2.0 utf8\n") };
        writer.rename_transform(0);
        writer.write_transform(0);
        writer.out
    }

    pub fn graft(&mut self, other: Scene) -> usize {
        let top = self.transforms.len();
        let (shapes, appearances, face_sets) = (self.shapes.len(), self.appearances.len(), self.face_sets.len());
        let (coords, coord_indices, normals, colors) = (self.coords.len(), self.coord_indices.len(), self.normals.len(), self.colors.len());
        self.transforms.extend(other.transforms.into_iter().map(|t| Transform {
            transforms: t.transforms.iter().map(|l| l.shifted(top)).collect(),
            shapes: t.shapes.iter().map(|l| l.shifted(shapes)).collect(),
            ..t
        }));
        self.shapes.extend(other.shapes.into_iter().map(|s| Shape {
            appearance: s.appearance.map(|l| l.shifted(appearances)),
            face_set: s.face_set.map(|l| l.shifted(face_sets)),
        }));
        self.appearances.extend(other.appearances);
        self.face_sets.extend(other.face_sets.into_iter().map(|f| FaceSet {
            coords: f.coords.map(|l| l.shifted(coords)),
            coord_index: f.coord_index.map(|i| i + coord_indices),
            normals: f.normals.map(|l| l.shifted(normals)),
            colors: f.colors.map(|l| l.shifted(colors)),
        }));
        self.coords.extend(other.coords);
        self.coord_indices.extend(other.coord_indices);
        self.normals.extend(other.normals);
        self.colors.extend(other.colors);
        top
    }
}
