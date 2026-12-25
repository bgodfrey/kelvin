// Port of KiCad 10.0.8 3d-viewer/3d_rendering/opengl/layer_triangles.cpp, with the IntersectAny query of
// 3d-viewer/3d_rendering/raytracing/accelerators/container_2d.cpp on a grid in place of the BVH.

use crate::model3d::glm::at_height;
use bytemuck::{Pod, Zeroable};
use kelvin_engine::geom::shape_line_chain::ShapeLineChain;
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::pcb::model3d::viewer::object_2d::{Object2d, RaySeg2d, Sfvec2f};

pub type Sfvec3f = [f32; 3];

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}

#[derive(Debug, Clone, Default)]
pub struct TriangleList {
    pub vertexs: Vec<Sfvec3f>,
    pub normals: Vec<Sfvec3f>,
}

impl TriangleList {
    pub fn add_quad(&mut self, v1: Sfvec3f, v2: Sfvec3f, v3: Sfvec3f, v4: Sfvec3f) {
        self.vertexs.extend([v1, v2, v3, v3, v4, v1]);
    }

    pub fn add_triangle(&mut self, v1: Sfvec3f, v2: Sfvec3f, v3: Sfvec3f) {
        self.vertexs.extend([v1, v2, v3]);
    }

    fn add_normal_quad(&mut self, n1: Sfvec3f, n2: Sfvec3f, n3: Sfvec3f, n4: Sfvec3f) {
        self.normals.extend([n1, n2, n3, n3, n4, n1]);
    }
}

pub struct HoleIndex<'a> {
    objects: &'a [Object2d],
    origin: Sfvec2f,
    cell: f32,
    columns: usize,
    rows: usize,
    cells: Vec<Vec<u32>>,
}

impl<'a> HoleIndex<'a> {
    pub fn new(objects: &'a [Object2d]) -> HoleIndex<'a> {
        let boxes: Vec<(Sfvec2f, Sfvec2f)> = objects.iter().map(Object2d::bbox).collect();
        let mut min = [f32::MAX, f32::MAX];
        let mut max = [f32::MIN, f32::MIN];
        for (lo, hi) in &boxes {
            min = [min[0].min(lo[0]), min[1].min(lo[1])];
            max = [max[0].max(hi[0]), max[1].max(hi[1])];
        }
        let side = (objects.len() as f32).sqrt().ceil().clamp(1.0, 512.0) as usize;
        let extent = (max[0] - min[0]).max(max[1] - min[1]).max(f32::MIN_POSITIVE);
        let cell = extent / side as f32 * (1.0 + 1e-5);
        let mut index = HoleIndex { objects, origin: min, cell, columns: side, rows: side, cells: vec![Vec::new(); side * side] };
        for (i, (lo, hi)) in boxes.iter().enumerate() {
            let (c0, r0) = index.cell_of(*lo);
            let (c1, r1) = index.cell_of(*hi);
            for r in r0..=r1 {
                for c in c0..=c1 {
                    index.cells[r * index.columns + c].push(i as u32);
                }
            }
        }
        index
    }

    fn cell_of(&self, p: Sfvec2f) -> (usize, usize) {
        let column = ((p[0] - self.origin[0]) / self.cell).floor().clamp(0.0, (self.columns - 1) as f32) as usize;
        let row = ((p[1] - self.origin[1]) / self.cell).floor().clamp(0.0, (self.rows - 1) as f32) as usize;
        (column, row)
    }

    pub fn intersect_any(&self, seg: &RaySeg2d) -> bool {
        if self.objects.is_empty() {
            return false;
        }
        let lo = [seg.start[0].min(seg.end[0]), seg.start[1].min(seg.end[1])];
        let hi = [seg.start[0].max(seg.end[0]), seg.start[1].max(seg.end[1])];
        let (c0, r0) = self.cell_of(lo);
        let (c1, r1) = self.cell_of(hi);
        for r in r0..=r1 {
            for c in c0..=c1 {
                for &i in &self.cells[r * self.columns + c] {
                    let object = &self.objects[i as usize];
                    if object.is_point_inside(seg.start) || object.is_point_inside(seg.end) || object.intersects(seg) {
                        return true;
                    }
                }
            }
        }
        false
    }
}

#[derive(Debug, Clone, Default)]
pub struct TriangleDisplayList {
    pub layer_top_segment_ends: TriangleList,
    pub layer_top_triangles: TriangleList,
    pub layer_middle_contours_quads: TriangleList,
    pub layer_bot_triangles: TriangleList,
    pub layer_bot_segment_ends: TriangleList,
}

fn normalize2(v: Sfvec2f) -> Sfvec2f {
    let inverse = 1.0 / (v[0] * v[0] + v[1] * v[1]).sqrt();
    [v[0] * inverse, v[1] * inverse]
}

impl TriangleDisplayList {
    pub fn add_to_middle_contours_points(
        &mut self,
        contour_points: &[Sfvec2f],
        mut z_bot: f32,
        mut z_top: f32,
        invert_face_direction: bool,
        through_holes: Option<&HoleIndex>,
    ) {
        if contour_points.len() < 4 {
            return;
        }
        let contour_normals: Vec<Sfvec2f> = contour_points
            .windows(2)
            .map(|pair| {
                let [nx, ny] = normalize2([pair[1][0] - pair[0][0], pair[1][1] - pair[0][1]]);
                if invert_face_direction { [ny, -nx] } else { [-ny, nx] }
            })
            .collect();
        if invert_face_direction {
            std::mem::swap(&mut z_bot, &mut z_top);
        }
        let n_contours = contour_points.len() - 1;
        let dot = |a: Sfvec2f, b: Sfvec2f| a[0] * b[0] + a[1] * b[1];
        for i in 0..n_contours {
            let last_normal = if i > 0 { contour_normals[i - 1] } else { contour_normals[n_contours - 1] };
            let mut n0 = contour_normals[i];
            if dot(n0, last_normal) > 0.5 {
                n0 = normalize2([n0[0] + last_normal[0], n0[1] + last_normal[1]]);
            }
            let next_normal = if i < n_contours - 1 { contour_normals[i + 1] } else { contour_normals[0] };
            let mut n1 = contour_normals[i];
            if dot(n1, next_normal) > 0.5 {
                n1 = normalize2([n1[0] + next_normal[0], n1[1] + next_normal[1]]);
            }
            let n3d0 = at_height(n0, 0.0);
            let n3d1 = at_height(n1, 0.0);
            let v0 = contour_points[i];
            let v1 = contour_points[i + 1];
            if through_holes.is_some_and(|holes| holes.intersect_any(&RaySeg2d::new(v0, v1))) {
                continue;
            }
            self.layer_middle_contours_quads.add_quad(
                at_height(v0, z_top),
                at_height(v1, z_top),
                at_height(v1, z_bot),
                at_height(v0, z_bot),
            );
            self.layer_middle_contours_quads.add_normal_quad(n3d0, n3d1, n3d1, n3d0);
        }
    }

    pub fn add_to_middle_contours_chain(
        &mut self,
        outline_path: &ShapeLineChain,
        z_bot: f32,
        z_top: f32,
        biu_to_3du: f64,
        invert_face_direction: bool,
        through_holes: Option<&HoleIndex>,
    ) {
        let point = |i: i32| {
            let v = outline_path.cpoint(i);
            [(f64::from(v.x) * biu_to_3du) as f32, (f64::from(-v.y) * biu_to_3du) as f32]
        };
        let mut contour_points: Vec<Sfvec2f> = Vec::with_capacity(outline_path.point_count() as usize + 2);
        let mut last_v = point(0);
        contour_points.push(last_v);
        for i in 1..outline_path.point_count() {
            let vf = point(i);
            if vf != last_v {
                last_v = vf;
                contour_points.push(vf);
            }
        }
        if last_v != contour_points[0] {
            contour_points.push(contour_points[0]);
        }
        self.add_to_middle_contours_points(&contour_points, z_bot, z_top, invert_face_direction, through_holes);
    }

    pub fn add_to_middle_contours(
        &mut self,
        poly_set: &ShapePolySet,
        z_bot: f32,
        z_top: f32,
        biu_to_3du: f64,
        invert_face_direction: bool,
        through_holes: Option<&HoleIndex>,
    ) {
        for i in 0..poly_set.outline_count() {
            self.add_to_middle_contours_chain(poly_set.coutline(i), z_bot, z_top, biu_to_3du, invert_face_direction, through_holes);
            for h in 0..poly_set.hole_count(i) {
                self.add_to_middle_contours_chain(poly_set.chole(i, h), z_bot, z_top, biu_to_3du, invert_face_direction, through_holes);
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct RenderList {
    pub top_segment_ends: Vec<Vertex>,
    pub top_triangles: Vec<Vertex>,
    pub middle_contours_quads: Vec<Vertex>,
    pub bot_triangles: Vec<Vertex>,
    pub bot_segment_ends: Vec<Vertex>,
    pub z_bot: f32,
    pub z_top: f32,
}

fn flat(list: &TriangleList, normal_z: f32) -> Vec<Vertex> {
    list.vertexs.iter().map(|&position| Vertex { position, normal: [0.0, 0.0, normal_z], uv: [0.0; 2] }).collect()
}

fn seg_ends(list: &TriangleList, normal_z: f32) -> Vec<Vertex> {
    const UV: [[f32; 2]; 3] = [[1.0, 0.0], [0.0, 1.0], [0.0, 0.0]];
    list.vertexs
        .iter()
        .enumerate()
        .map(|(i, &position)| Vertex { position, normal: [0.0, 0.0, normal_z], uv: UV[i % 3] })
        .collect()
}

impl RenderList {
    pub fn new(triangles: &TriangleDisplayList, with_seg_ends: bool, z_bot: f32, z_top: f32) -> RenderList {
        let middle = &triangles.layer_middle_contours_quads;
        RenderList {
            top_segment_ends: if with_seg_ends { seg_ends(&triangles.layer_top_segment_ends, 1.0) } else { Vec::new() },
            top_triangles: flat(&triangles.layer_top_triangles, 1.0),
            middle_contours_quads: middle
                .vertexs
                .iter()
                .zip(&middle.normals)
                .map(|(&position, &normal)| Vertex { position, normal, uv: [0.0; 2] })
                .collect(),
            bot_triangles: flat(&triangles.layer_bot_triangles, -1.0),
            bot_segment_ends: if with_seg_ends { seg_ends(&triangles.layer_bot_segment_ends, -1.0) } else { Vec::new() },
            z_bot,
            z_top,
        }
    }
}
