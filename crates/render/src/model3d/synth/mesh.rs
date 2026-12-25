use std::collections::HashMap;

use kelvin_engine::pcb::model3d::s3d_model::{S3dModel, SMesh};

use super::palette::Finish;
pub use crate::model3d::glm::{add, at_height, cross, dot, length, scale, sub};

pub type V2f = [f32; 2];
pub type V3 = [f32; 3];

const CREASE_COSINE: f32 = 0.766;
const SHARP_CORNER: f32 = 1e-3;
const WELD_STEP: f32 = 1e-4;

pub fn normalized(a: V3) -> V3 {
    let l = length(a);
    if l > 0.0 { scale(a, 1.0 / l) } else { [0.0, 0.0, 1.0] }
}

#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub origin: V3,
    pub x: V3,
    pub y: V3,
    pub z: V3,
}

impl Frame {
    pub const IDENTITY: Frame = Frame { origin: [0.0; 3], x: [1.0, 0.0, 0.0], y: [0.0, 1.0, 0.0], z: [0.0, 0.0, 1.0] };

    pub fn at(origin: V3) -> Frame {
        Frame { origin, ..Frame::IDENTITY }
    }

    pub fn rotated(origin: V3, angle: f32) -> Frame {
        let (s, c) = angle.sin_cos();
        Frame { origin, x: [c, s, 0.0], y: [-s, c, 0.0], z: [0.0, 0.0, 1.0] }
    }

    pub fn side(origin: V3, [x, y]: V2f) -> Frame {
        let o = normalized([x, y, 0.0]);
        Frame { origin, x: o, y: [0.0, 0.0, 1.0], z: cross(o, [0.0, 0.0, 1.0]) }
    }

    pub fn point(&self, [x, y, z]: V3) -> V3 {
        add(self.origin, add(scale(self.x, x), add(scale(self.y, y), scale(self.z, z))))
    }

    fn handedness(&self) -> f32 {
        dot(cross(self.x, self.y), self.z).signum()
    }
}

#[derive(Default)]
pub struct Builder {
    groups: Vec<(Finish, Vec<[V3; 3]>)>,
    estimated: bool,
}

impl Builder {
    fn group(&mut self, finish: Finish) -> &mut Vec<[V3; 3]> {
        let index = match self.groups.iter().position(|(existing, _)| *existing == finish) {
            Some(index) => index,
            None => {
                self.groups.push((finish, Vec::new()));
                self.groups.len() - 1
            }
        };
        &mut self.groups[index].1
    }

    pub fn estimate(&mut self) {
        self.estimated = true;
    }

    pub fn estimated(&self) -> bool {
        self.estimated
    }

    pub fn triangle(&mut self, finish: Finish, a: V3, b: V3, c: V3) {
        if length(cross(sub(b, a), sub(c, a))) > 1e-9 {
            self.group(finish).push([a, b, c]);
        }
    }

    pub fn quad(&mut self, finish: Finish, a: V3, b: V3, c: V3, d: V3) {
        self.triangle(finish, a, b, c);
        self.triangle(finish, a, c, d);
    }

    pub fn flat(&mut self, finish: Finish, frame: &Frame, triangles: &[[V2f; 3]], z: f32) {
        let mirrored = frame.handedness() < 0.0;
        for &[a, b, c] in triangles {
            let ([ax, ay], [bx, by], [cx, cy]) = (a, b, c);
            let area = (bx - ax) * (cy - ay) - (by - ay) * (cx - ax);
            let [b, c] = if (area >= 0.0) != mirrored { [b, c] } else { [c, b] };
            self.triangle(finish, frame.point(at_height(a, z)), frame.point(at_height(b, z)), frame.point(at_height(c, z)));
        }
    }

    pub fn loft(&mut self, finish: Finish, frame: &Frame, rings: &[(Vec<V2f>, f32)], cap_low: bool, cap_high: bool) {
        let mirrored = frame.handedness() < 0.0;
        let emit = |builder: &mut Builder, a: V3, b: V3, c: V3| {
            let (a, b, c) = (frame.point(a), frame.point(b), frame.point(c));
            if mirrored { builder.triangle(finish, a, c, b) } else { builder.triangle(finish, a, b, c) }
        };
        for [(low, z0), (high, z1)] in rings.array_windows() {
            for ((&low_a, &low_b), (&high_a, &high_b)) in around(low).zip(around(high)) {
                let (a, b, c, d) = (at_height(low_a, *z0), at_height(low_b, *z0), at_height(high_b, *z1), at_height(high_a, *z1));
                emit(self, a, b, c);
                emit(self, a, c, d);
            }
        }
        if cap_low && let Some((ring, z)) = rings.first() {
            for [a, b, c] in triangulate(ring) {
                emit(self, at_height(a, *z), at_height(c, *z), at_height(b, *z));
            }
        }
        if cap_high && let Some((ring, z)) = rings.last() {
            for [a, b, c] in triangulate(ring) {
                emit(self, at_height(a, *z), at_height(b, *z), at_height(c, *z));
            }
        }
    }

    pub fn extrude(&mut self, finish: Finish, frame: &Frame, outline: &[V2f], z0: f32, z1: f32) {
        let ring = counter_clockwise(outline);
        self.loft(finish, frame, &[(ring.clone(), z0), (ring, z1)], true, true);
    }

    pub fn boxed(&mut self, finish: Finish, frame: &Frame, [x0, y0, z0]: V3, [x1, y1, z1]: V3) {
        if x1 > x0 && y1 > y0 && z1 > z0 {
            self.extrude(finish, frame, &rect(x0, y0, x1, y1), z0, z1);
        }
    }

    pub fn body(&mut self, finish: Finish, frame: &Frame, center: V2f, [width, height]: V2f, [z0, z1]: [f32; 2], corner: f32, bevel: f32) {
        if width <= 0.0 || height <= 0.0 || z1 <= z0 {
            return;
        }
        let bevel = bevel.min((z1 - z0) * 0.45).min(width * 0.2).min(height * 0.2).max(0.0);
        let corner = corner.min(width * 0.45).min(height * 0.45);
        let corner = if corner < SHARP_CORNER { 0.0 } else { corner };
        let ring = |inset: f32| shift(&rounded_rect(width - 2.0 * inset, height - 2.0 * inset, (corner - inset).max(corner * 0.3), 5), center);
        let rings = if bevel > 0.0 {
            vec![(ring(bevel), z0), (ring(0.0), z0 + bevel), (ring(0.0), z1 - bevel), (ring(bevel), z1)]
        } else {
            vec![(ring(0.0), z0), (ring(0.0), z1)]
        };
        self.loft(finish, frame, &rings, true, true);
    }

    pub fn revolve(&mut self, finish: Finish, frame: &Frame, profile: &[V2f], segments: u32) {
        let [low, high] = [profile.first(), profile.last()].map(|end| end.is_some_and(|&[radius, _]| radius > 0.0));
        self.turned(finish, frame, profile, segments, [low, high]);
    }

    pub fn revolve_open(&mut self, finish: Finish, frame: &Frame, profile: &[V2f], segments: u32) {
        self.turned(finish, frame, profile, segments, [false, false]);
    }

    fn turned(&mut self, finish: Finish, frame: &Frame, profile: &[V2f], segments: u32, [cap_low, cap_high]: [bool; 2]) {
        let rings: Vec<(Vec<V2f>, f32)> = profile.iter().map(|&[radius, z]| (circle(radius.max(0.0), segments), z)).collect();
        self.loft(finish, frame, &rings, cap_low, cap_high);
    }

    pub fn arc_shell(&mut self, finish: Finish, frame: &Frame, radius: f32, z0: f32, z1: f32, from: f32, to: f32, segments: u32) {
        let at = |i: u32| from + (to - from) * i as f32 / segments as f32;
        let p = |angle: f32, z: f32| frame.point([angle.cos() * radius, angle.sin() * radius, z]);
        for i in 0..segments {
            let (a, b) = (at(i), at(i + 1));
            self.quad(finish, p(a, z0), p(b, z0), p(b, z1), p(a, z1));
        }
    }

    pub fn tube(&mut self, finish: Finish, path: &[V3], radius: f32, segments: u32) {
        if path.len() < 2 {
            return;
        }
        let steps: Vec<V3> = path.array_windows().map(|&[from, to]| normalized(sub(to, from))).collect();
        let mut rings: Vec<Vec<V3>> = Vec::with_capacity(path.len());
        let mut side = [0.0f32; 3];
        for (&point, (incoming, outgoing)) in path.iter().zip(joints(&steps)) {
            let tangent = normalized(add(incoming, outgoing));
            if length(side) < 0.5 {
                let [_, _, rise] = tangent;
                let reference = if rise.abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
                side = normalized(cross(reference, tangent));
            } else {
                side = normalized(sub(side, scale(tangent, dot(side, tangent))));
            }
            let up = cross(tangent, side);
            let stretch = 1.0 / dot(tangent, incoming).max(0.5);
            rings.push(
                angles(segments)
                    .map(|angle| {
                        add(point, add(scale(side, angle.cos() * radius), scale(up, angle.sin() * radius * stretch)))
                    })
                    .collect(),
            );
        }
        for [low, high] in rings.array_windows() {
            for ((&a, &b), (&d, &c)) in around(low).zip(around(high)) {
                self.quad(finish, a, b, c, d);
            }
        }
        if let ([first, first_rest @ ..], [last, last_rest @ ..]) = (rings[0].as_slice(), rings[rings.len() - 1].as_slice()) {
            for (&[a, b], &[c, d]) in first_rest.array_windows().zip(last_rest.array_windows()) {
                self.triangle(finish, *first, b, a);
                self.triangle(finish, *last, c, d);
            }
        }
    }

    pub fn ribbon(&mut self, finish: Finish, frame: &Frame, path: &[V2f], thickness: f32, width: f32) {
        let half = thickness / 2.0;
        let unit = |[x, y]: V2f| {
            let l = (x * x + y * y).sqrt().max(1e-9);
            [x / l, y / l]
        };
        let steps: Vec<V2f> = path.array_windows().map(|&[[ax, ay], [bx, by]]| unit([bx - ax, by - ay])).collect();
        let sides: Vec<[V2f; 2]> = path
            .iter()
            .zip(joints(&steps))
            .map(|(&[x, y], ([in_x, in_y], [out_x, out_y]))| {
                let [tx, ty] = unit([in_x + out_x, in_y + out_y]);
                let (nx, ny) = (-ty, tx);
                let stretch = half / (tx * in_x + ty * in_y).max(0.5);
                [[x + nx * stretch, y + ny * stretch], [x - nx * stretch, y - ny * stretch]]
            })
            .collect();
        let mirrored = frame.handedness() < 0.0;
        let (w0, w1) = (-width / 2.0, width / 2.0);
        let emit = |builder: &mut Builder, a: V3, b: V3, c: V3, d: V3| {
            let (a, b, c, d) = (frame.point(a), frame.point(b), frame.point(c), frame.point(d));
            if mirrored { builder.quad(finish, a, d, c, b) } else { builder.quad(finish, a, b, c, d) }
        };
        for &[[left, right], [next_left, next_right]] in sides.array_windows() {
            emit(self, at_height(left, w0), at_height(next_left, w0), at_height(next_left, w1), at_height(left, w1));
            emit(self, at_height(right, w1), at_height(next_right, w1), at_height(next_right, w0), at_height(right, w0));
            emit(self, at_height(right, w1), at_height(left, w1), at_height(next_left, w1), at_height(next_right, w1));
            emit(self, at_height(left, w0), at_height(right, w0), at_height(next_right, w0), at_height(next_left, w0));
        }
        if let (Some(&[left, right]), Some(&[end_left, end_right])) = (sides.first(), sides.last()) {
            emit(self, at_height(right, w0), at_height(left, w0), at_height(left, w1), at_height(right, w1));
            emit(self, at_height(end_left, w0), at_height(end_right, w0), at_height(end_right, w1), at_height(end_left, w1));
        }
    }

    pub fn finish(self) -> S3dModel {
        let mut materials = Vec::new();
        let mut meshes = Vec::new();
        for (finish, triangles) in self.groups {
            if triangles.is_empty() {
                continue;
            }
            let mut mesh = smooth_mesh(&triangles);
            mesh.material_idx = materials.len() as u32;
            materials.push(finish.material());
            meshes.push(mesh);
        }
        S3dModel { materials, meshes }
    }
}

fn around<T>(ring: &[T]) -> impl Iterator<Item = (&T, &T)> {
    ring.iter().zip(ring.iter().cycle().skip(1))
}

fn joints<T: Copy>(steps: &[T]) -> impl Iterator<Item = (T, T)> {
    let incoming = steps.first().into_iter().chain(steps);
    let outgoing = steps.iter().chain(steps.last());
    incoming.zip(outgoing).map(|(a, b)| (*a, *b))
}

fn angles(segments: u32) -> impl Iterator<Item = f32> {
    (0..segments).map(move |i| i as f32 / segments as f32 * std::f32::consts::TAU)
}

fn weld_key(p: V3) -> [i64; 3] {
    p.map(|v| (v / WELD_STEP).round() as i64)
}

fn smooth_mesh(triangles: &[[V3; 3]]) -> SMesh {
    let areas: Vec<V3> = triangles.iter().map(|[a, b, c]| cross(sub(*b, *a), sub(*c, *a))).collect();
    let mut touching: HashMap<[i64; 3], Vec<V3>> = HashMap::new();
    for (triangle, &area) in triangles.iter().zip(&areas) {
        for &corner in triangle {
            touching.entry(weld_key(corner)).or_default().push(area);
        }
    }
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut indices = Vec::with_capacity(triangles.len() * 3);
    let mut seen: HashMap<([i64; 3], [i16; 3]), u32> = HashMap::new();
    for (triangle, &area) in triangles.iter().zip(&areas) {
        let face = normalized(area);
        for &corner in triangle {
            let key = weld_key(corner);
            let mut sum = [0.0; 3];
            for &other in &touching[&key] {
                if dot(face, normalized(other)) >= CREASE_COSINE {
                    sum = add(sum, other);
                }
            }
            let normal = if length(sum) > 0.0 { normalized(sum) } else { face };
            let quantised = normal.map(|v| (v * 1000.0).round() as i16);
            let vertex = *seen.entry((key, quantised)).or_insert_with(|| {
                positions.push(corner);
                normals.push(normal);
                positions.len() as u32 - 1
            });
            indices.push(vertex);
        }
    }
    SMesh { positions, normals, colors: None, face_idx: indices, material_idx: 0 }
}

pub fn signed_area(points: &[V2f]) -> f32 {
    let mut sum = 0.0;
    for (&[ax, ay], &[bx, by]) in around(points) {
        sum += ax * by - bx * ay;
    }
    sum / 2.0
}

pub fn counter_clockwise(points: &[V2f]) -> Vec<V2f> {
    let mut ring = points.to_vec();
    if signed_area(&ring) < 0.0 {
        ring.reverse();
    }
    ring
}

pub fn triangulate(ring: &[V2f]) -> Vec<[V2f; 3]> {
    if ring.len() < 3 || signed_area(ring).abs() < 1e-9 {
        return Vec::new();
    }
    let mut earcut = earcut::Earcut::new();
    let mut indices: Vec<u32> = Vec::new();
    earcut.earcut(ring.iter().copied(), &[], &mut indices);
    indices
        .as_chunks()
        .0
        .iter()
        .map(|corners| {
            let [a, b, c] = corners.map(|corner: u32| ring[corner as usize]);
            if signed_area(&[a, b, c]) >= 0.0 { [a, b, c] } else { [a, c, b] }
        })
        .collect()
}

pub fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<V2f> {
    vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
}

pub fn shift(points: &[V2f], [dx, dy]: V2f) -> Vec<V2f> {
    points.iter().map(|&[x, y]| [x + dx, y + dy]).collect()
}

pub fn rounded_rect(width: f32, height: f32, radius: f32, segments: u32) -> Vec<V2f> {
    let (hw, hh) = (width.max(0.0) / 2.0, height.max(0.0) / 2.0);
    let radius = radius.max(0.0).min(hw.min(hh));
    let corners = [(hw - radius, hh - radius, 0.0f32), (-hw + radius, hh - radius, 90.0), (-hw + radius, -hh + radius, 180.0), (hw - radius, -hh + radius, 270.0)];
    let segments = if radius > 1e-4 { segments.max(1) } else { 0 };
    let mut ring = Vec::new();
    for (x, y, start) in corners {
        if segments == 0 {
            ring.push([x, y]);
            continue;
        }
        for i in 0..=segments {
            let angle = (start + 90.0 * i as f32 / segments as f32).to_radians();
            ring.push([x + angle.cos() * radius, y + angle.sin() * radius]);
        }
    }
    ring
}

pub fn circle(radius: f32, segments: u32) -> Vec<V2f> {
    angles(segments).map(|angle| [angle.cos() * radius, angle.sin() * radius]).collect()
}
