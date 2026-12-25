// Port of KiCad 10.0.8 plugins/3d/vrml/wrlfacet.cpp.

use crate::geom::xyz::{add, cross, dot, sub};

const LOWER_LIMIT: f64 = 1e-12;

type Vec3 = [f32; 3];

fn degenerate([a, b, c]: [Vec3; 3]) -> bool {
    let d2 = |a: Vec3, b: Vec3| {
        let d = sub(b.map(f64::from), a.map(f64::from));
        dot(d, d)
    };
    d2(a, b) < LOWER_LIMIT || d2(a, c) < LOWER_LIMIT || d2(b, c) < LOWER_LIMIT
}

fn calc_tri_norm(p1: Vec3, p2: Vec3, p3: Vec3) -> Vec3 {
    if degenerate([p1, p2, p3]) {
        return [0.0; 3];
    }
    let mut tri = cross(sub(p3, p1), sub(p2, p1));
    let dn = dot(tri, tri).sqrt();
    if f64::from(dn) > LOWER_LIMIT {
        tri = tri.map(|c| c / dn);
    }
    tri
}

fn calc_cos_angle(p1: Vec3, p2: Vec3, p3: Vec3) -> f32 {
    let d = sub(p2, p1);
    let p12 = dot(d, d);
    let l12 = p12.sqrt();
    let d = sub(p3, p2);
    let p23 = dot(d, d);
    let d = sub(p3, p1);
    let p13 = dot(d, d);
    let l13 = p13.sqrt();
    let dn = 2.0 * l12 * l13;
    if f64::from(dn) < LOWER_LIMIT {
        if p12 + p13 - p23 < f32::EPSILON {
            return -1.0;
        }
        if p12 + p13 - p23 > f32::EPSILON {
            return 1.0;
        }
        return 0.0;
    }
    let cos_angle = (p12 + p13 - p23) / dn;
    if cos_angle > 1.0 {
        1.0
    } else if cos_angle < -1.0 {
        -1.0
    } else {
        cos_angle
    }
}

#[derive(Debug, Clone, Default)]
pub struct Facet {
    vertices: Vec<Vec3>,
    colors: Vec<Vec3>,
    indices: Vec<i32>,
    norms: Vec<Vec3>,
    vnweight: Vec<Vec3>,
    face_normal: Vec3,
    max_idx: i32,
}

impl Facet {
    pub fn init(&mut self) {
        *self = Facet::default();
    }

    pub fn has_min_points(&self) -> bool {
        self.vertices.len() >= 3
    }

    pub fn add_vertex(&mut self, vertex: Vec3, index: i32) {
        if index < 0 {
            return;
        }
        self.vertices.push(vertex);
        self.indices.push(index);
        if index > self.max_idx {
            self.max_idx = index;
        }
    }

    pub fn add_color(&mut self, color: Vec3) {
        self.colors.push(color);
    }

    fn push_weight(&mut self, a1: f32, p: [Vec3; 3], max_v: &mut f32) {
        let a2 = calc_cos_angle(p[1], p[0], p[2]).acos();
        let wnorm = self.face_normal.map(|c| c * (a1 * a2));
        self.vnweight.push(wnorm);
        for c in wnorm {
            if c.abs() > *max_v {
                *max_v = c.abs();
            }
        }
    }

    fn calc_face_normal(&mut self) -> f32 {
        if self.vertices.len() < 3 || self.vertices.len() == self.vnweight.len() {
            return 0.0;
        }
        let nv = self.vertices.len();
        let mut p = [self.vertices[nv - 1], self.vertices[0], self.vertices[1]];
        self.face_normal = calc_tri_norm(p[1], p[0], p[2]);
        self.vnweight.clear();
        let mut sum = [0.0_f32; 3];
        for (&a, &b) in self.vertices.iter().zip(&self.vertices[1..]) {
            sum = add(sum, cross(a, b));
        }
        let a1 = dot(self.face_normal, sum).abs();
        let a2 = calc_cos_angle(p[1], p[0], p[2]).acos();
        let wnorm = self.face_normal.map(|c| c * (a1 * a2));
        self.vnweight.push(wnorm);
        let mut max_v = wnorm[0].abs();
        for c in [wnorm[1], wnorm[2]] {
            if c.abs() > max_v {
                max_v = c.abs();
            }
        }
        for i in 2..nv {
            p = [p[1], p[2], self.vertices[i]];
            self.push_weight(a1, p, &mut max_v);
        }
        p = [p[1], p[2], self.vertices[0]];
        self.push_weight(a1, p, &mut max_v);
        max_v
    }

    fn calc_vertex_normal(&mut self, index: i32, others: &[Facet], list: &[usize], this: usize, crease_limit: f32) {
        if self.vertices.len() < 3 || self.vnweight.len() != self.vertices.len() {
            return;
        }
        if self.norms.len() != self.vertices.len() {
            self.norms.resize(self.vertices.len(), [0.0; 3]);
        }
        let Some(idx) = self.indices.iter().position(|&i| i == index) else {
            return;
        };
        let mut norm = self.vnweight[idx];
        for &other in list {
            if other == this {
                continue;
            }
            let facet = &others[other];
            let fp1 = facet.face_normal_or_zero();
            let thrs = calc_cos_angle([0.0; 3], self.face_normal, fp1);
            if crease_limit <= thrs {
                if let Some(weighted) = facet.weighted_normal(index) {
                    norm = add(norm, weighted);
                }
            }
        }
        let dn = dot(norm, norm).sqrt();
        if f64::from(dn) > LOWER_LIMIT {
            norm = norm.map(|c| c / dn);
        }
        if norm.iter().all(|c| c.abs() < 0.5) {
            norm = self.face_normal;
        }
        self.norms[idx] = norm;
    }

    fn weighted_normal(&self, index: i32) -> Option<Vec3> {
        if self.vertices.len() < 3 || self.vnweight.len() != self.vertices.len() {
            return None;
        }
        self.indices.iter().position(|&i| i == index).map(|idx| self.vnweight[idx])
    }

    fn face_normal_or_zero(&self) -> Vec3 {
        if self.vertices.len() < 3 || self.vnweight.len() != self.vertices.len() {
            return [0.0; 3];
        }
        self.face_normal
    }

    fn renormalize(&mut self, max_value: f32) {
        if self.vnweight.is_empty() || f64::from(max_value) < LOWER_LIMIT {
            return;
        }
        for w in &mut self.vnweight {
            *w = w.map(|c| c / max_value);
        }
    }

    fn get_data(&self, out: &mut ShapeData, ccw: bool) {
        if self.norms.is_empty() {
            return;
        }
        let per_vertex_colors = self.colors.len() >= self.vertices.len();
        let color = |i: usize| if per_vertex_colors { self.colors[i] } else { self.colors[0] };
        let mut emit = |a: usize, b: usize, c: usize| {
            let (b, c) = if ccw { (b, c) } else { (c, b) };
            out.vertices.extend([self.vertices[a], self.vertices[b], self.vertices[c]]);
            if ccw {
                out.normals.extend([self.norms[a], self.norms[b], self.norms[c]]);
            } else {
                out.normals.extend([self.norms[a], self.norms[b], self.norms[c]].map(|norm| norm.map(|c| -c)));
            }
            if !self.colors.is_empty() {
                out.colors.extend([color(a), color(b), color(c)]);
            }
        };
        emit(0, 1, 2);
        for i in 3..self.vertices.len() {
            emit(0, i - 1, i);
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ShapeData {
    pub vertices: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub colors: Vec<Vec3>,
}

pub fn calc_shape(facets: &mut [Facet], ccw: bool, crease_limit: f32) -> Option<ShapeData> {
    if facets.first().is_none_or(|f| !f.has_min_points()) {
        return None;
    }
    let mut max_idx = 0;
    let mut t_v = 0.0;
    for facet in facets.iter_mut() {
        t_v = facet.calc_face_normal();
        max_idx = max_idx.max(facet.max_idx);
    }
    max_idx += 1;
    if max_idx < 3 {
        return None;
    }
    let mut flist: Vec<Vec<usize>> = vec![Vec::new(); max_idx as usize];
    for (f, facet) in facets.iter_mut().enumerate() {
        facet.renormalize(t_v);
        if facet.vertices.len() >= 3 {
            for &index in &facet.indices {
                flist[index as usize].push(f);
            }
        }
    }
    for (index, list) in (0..).zip(flist.iter()) {
        for &f in list {
            let mut facet = std::mem::take(&mut facets[f]);
            facet.calc_vertex_normal(index, facets, list, f, crease_limit);
            facets[f] = facet;
        }
    }
    let mut data = ShapeData::default();
    for facet in facets.iter() {
        facet.get_data(&mut data, ccw);
    }
    (data.vertices.len() >= 3).then_some(data)
}
