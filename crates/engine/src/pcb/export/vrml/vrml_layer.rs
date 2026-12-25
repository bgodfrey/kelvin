// Port of KiCad 10.0.8 utils/idftools/vrml_layer.cpp.

use std::f64::consts::PI;
use std::fmt::Write;

use super::libtess::{Data, PrimitiveKind, Tesselator, TessOutput, WindingRule};
use crate::plot::fmt::fixed;

const MIN_NSIDES: i32 = 6;
const PI2: f64 = PI / 2.0;

#[derive(Debug, Clone, Copy)]
struct Vertex3d {
    x: f64,
    y: f64,
    i: i32,
    o: i32,
    pth: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VertexRef {
    Own(usize),
    Hole(usize),
    Extra(usize),
}

#[derive(Debug, Clone)]
pub struct VrmlLayer {
    max_arc_seg: i32,
    min_seg_length: f64,
    max_seg_length: f64,
    offset_x: f64,
    offset_y: f64,
    fix: bool,
    idx: i32,
    ord: i32,
    vertices: Vec<Vertex3d>,
    contours: Vec<Vec<i32>>,
    pth: Vec<bool>,
    solid: Vec<bool>,
    areas: Vec<f64>,
    triplets: Vec<[i32; 3]>,
    outline: Vec<Vec<i32>>,
    ordmap: Vec<i32>,
    hidx: i32,
    eidx: i32,
    extra_verts: Vec<Vertex3d>,
    tess: Tesselator,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Triangles3d {
    pub vertices: Vec<f64>,
    pub plane: Vec<i32>,
    pub side: Vec<i32>,
}

impl Default for VrmlLayer {
    fn default() -> Self {
        VrmlLayer::new()
    }
}

impl VrmlLayer {
    pub fn new() -> VrmlLayer {
        let mut tess = Tesselator::new();
        tess.winding_rule = WindingRule::Positive;
        tess.normal = [0.0, 0.0, 1.0];
        let mut layer = VrmlLayer {
            max_arc_seg: 0,
            min_seg_length: 0.0,
            max_seg_length: 0.0,
            offset_x: 0.0,
            offset_y: 0.0,
            fix: false,
            idx: 0,
            ord: 0,
            vertices: Vec::new(),
            contours: Vec::new(),
            pth: Vec::new(),
            solid: Vec::new(),
            areas: Vec::new(),
            triplets: Vec::new(),
            outline: Vec::new(),
            ordmap: Vec::new(),
            hidx: 0,
            eidx: 0,
            extra_verts: Vec::new(),
            tess,
        };
        layer.reset_arc_params();
        layer
    }

    fn calc_n_sides(&self, radius: f64, angle: f64) -> i32 {
        let mut max_seg = (f64::from(self.max_arc_seg) * angle / PI) as i32;
        if max_seg < 3 {
            max_seg = 3;
        }
        let mut csides = (radius * PI / self.min_seg_length) as i32;
        if csides < 0 {
            csides = -csides;
        }
        if csides > max_seg {
            if csides < 2 * max_seg {
                csides /= 2;
            } else {
                csides = (f64::from(csides) * self.min_seg_length / self.max_seg_length) as i32;
            }
        }
        if csides < 3 {
            csides = 3;
        }
        if csides & 1 == 0 {
            csides += 1;
        }
        csides
    }

    pub fn reset_arc_params(&mut self) {
        self.max_arc_seg = 48;
        self.min_seg_length = 0.1;
        self.max_seg_length = 0.5;
    }

    pub fn set_arc_params(&mut self, max_seg: i32, min_length: f64, max_length: f64) {
        if min_length <= 0.0 || max_length <= min_length {
            return;
        }
        self.max_arc_seg = max_seg.max(8);
        self.min_seg_length = min_length;
        self.max_seg_length = max_length;
    }

    fn clear_tmp(&mut self) {
        self.hidx = 0;
        self.eidx = 0;
        self.ord = 0;
        self.triplets.clear();
        self.solid.clear();
        self.outline.clear();
        self.ordmap.clear();
        self.extra_verts.clear();
        for vertex in &mut self.vertices {
            vertex.o = -1;
        }
    }

    pub fn new_contour(&mut self, plated_hole: bool) -> usize {
        assert!(!self.fix, "no contour is added after tessellation");
        self.contours.push(Vec::new());
        self.areas.push(0.0);
        self.pth.push(plated_hole);
        self.contours.len() - 1
    }

    pub fn add_vertex(&mut self, contour: usize, x: f64, y: f64) {
        assert!(!self.fix, "no vertex is added after tessellation");
        let vertex = Vertex3d { x, y, i: self.idx, o: -1, pth: self.pth[contour] };
        self.idx += 1;
        let previous = self.contours[contour].last().map(|&i| self.vertices[i as usize]);
        self.vertices.push(vertex);
        self.contours[contour].push(vertex.i);
        if let Some(v2) = previous {
            self.areas[contour] += (x - v2.x) * (y + v2.y);
        }
    }

    pub fn ensure_winding(&mut self, contour: usize, hole: bool) {
        let cp = &self.contours[contour];
        let [first, _, .., last] = cp.as_slice() else { return };
        let vp0 = self.vertices[*last as usize];
        let vp1 = self.vertices[*first as usize];
        let dir = self.areas[contour] + (vp1.x - vp0.x) * (vp1.y + vp0.y);
        if (hole && dir < 0.0) || (!hole && dir > 0.0) {
            self.contours[contour].reverse();
            self.areas[contour] = -self.areas[contour];
        }
    }

    pub fn append_circle(&mut self, x: f64, y: f64, radius: f64, contour: usize, hole: bool) {
        let mut nsides = (PI * 2.0 * radius / self.min_seg_length) as i32;
        if nsides > self.max_arc_seg {
            if nsides > 2 * self.max_arc_seg {
                nsides = (PI * 2.0 * radius / self.max_seg_length) as i32;
            } else {
                nsides /= 2;
            }
        }
        if nsides < MIN_NSIDES {
            nsides = MIN_NSIDES;
        }
        if nsides & 1 != 0 {
            nsides += 1;
        }
        let da = PI * 2.0 / f64::from(nsides);
        self.add_vertex(contour, x + radius, y);
        let mut angle = da;
        while angle < PI * 2.0 {
            let dy = radius * angle.sin();
            self.add_vertex(contour, x + radius * angle.cos(), if hole { y - dy } else { y + dy });
            angle += da;
        }
    }

    pub fn add_circle(&mut self, x: f64, y: f64, radius: f64, hole: bool, plated_hole: bool) {
        let pad = self.new_contour(hole && plated_hole);
        self.append_circle(x, y, radius, pad, hole);
    }

    pub fn add_slot(&mut self, center_x: f64, center_y: f64, mut slot_length: f64, mut slot_width: f64, angle: f64, hole: bool, plated_hole: bool) {
        let mut angle = angle * (PI / 180.0);
        if slot_width > slot_length {
            angle += PI2;
            std::mem::swap(&mut slot_length, &mut slot_width);
        }
        slot_width /= 2.0;
        slot_length = slot_length / 2.0 - slot_width;
        let csides = self.calc_n_sides(slot_width, PI);
        let mut capx = center_x + angle.cos() * slot_length;
        let mut capy = center_y + angle.sin() * slot_length;
        let pad = self.new_contour(hole && plated_hole);
        let da = PI / f64::from(csides);
        let (first, last, step) = if hole { (PI2, -PI2, -da) } else { (-PI2, PI2, da) };
        let mut ang = angle + first;
        for _ in 0..csides {
            self.add_vertex(pad, capx + slot_width * ang.cos(), capy + slot_width * ang.sin());
            ang += step;
        }
        let ang = angle + last;
        self.add_vertex(pad, capx + slot_width * ang.cos(), capy + slot_width * ang.sin());
        capx = center_x - angle.cos() * slot_length;
        capy = center_y - angle.sin() * slot_length;
        let mut ang = angle + last;
        for _ in 0..csides {
            self.add_vertex(pad, capx + slot_width * ang.cos(), capy + slot_width * ang.sin());
            ang += step;
        }
        let ang = angle + first;
        self.add_vertex(pad, capx + slot_width * ang.cos(), capy + slot_width * ang.sin());
    }

    pub fn append_arc(&mut self, center_x: f64, center_y: f64, radius: f64, start_angle: f64, angle: f64, contour: usize) {
        let angle = angle / 180.0 * PI;
        let start_angle = start_angle / 180.0 * PI;
        let nsides = self.calc_n_sides(radius, angle);
        let da = angle / f64::from(nsides);
        let end = angle + start_angle;
        let mut ang = start_angle;
        if angle > 0.0 {
            while ang < end {
                self.add_vertex(contour, center_x + radius * ang.cos(), center_y + radius * ang.sin());
                ang += da;
            }
        } else {
            while ang > end {
                self.add_vertex(contour, center_x + radius * ang.cos(), center_y + radius * ang.sin());
                ang += da;
            }
        }
    }

    pub fn set_vertex_offsets(&mut self, x: f64, y: f64) {
        self.offset_x = x;
        self.offset_y = y;
    }

    fn is_pushed(&self, contour: usize, holes: bool) -> bool {
        self.contours[contour].len() >= 3 && !((holes && self.areas[contour] <= 0.0) || (!holes && self.areas[contour] > 0.0))
    }

    fn check_n_contours(&self, holes: bool) -> usize {
        (0..self.contours.len()).filter(|&i| self.is_pushed(i, holes)).count()
    }

    fn push(&mut self, pushed: &mut Vec<VertexRef>, x: f64, y: f64, vertex: VertexRef) {
        self.tess.vertex([x, y, 0.0], pushed.len());
        pushed.push(vertex);
    }

    fn push_vertices(&mut self, holes: bool, pushed: &mut Vec<VertexRef>) {
        for i in 0..self.contours.len() {
            if !self.is_pushed(i, holes) {
                continue;
            }
            self.tess.begin_contour();
            for k in 0..self.contours[i].len() {
                let index = self.contours[i][k] as usize;
                let vertex = self.vertices[index];
                self.push(pushed, vertex.x, vertex.y, VertexRef::Own(index));
            }
            self.tess.end_contour();
        }
    }

    fn import(&mut self, start: i32, tess: &mut Tesselator, pushed: &mut Vec<VertexRef>) {
        for (k, vertex) in self.vertices.iter_mut().enumerate() {
            vertex.i = start + k as i32;
            vertex.o = -1;
        }
        for contour in &self.contours {
            if contour.len() < 3 {
                continue;
            }
            tess.begin_contour();
            for &index in contour {
                let vertex = self.vertices[index as usize];
                tess.vertex([vertex.x, vertex.y, 0.0], pushed.len());
                pushed.push(VertexRef::Hole(index as usize));
            }
            tess.end_contour();
        }
    }

    fn vertex_by_index(&self, index: i32, holes: Option<&VrmlLayer>) -> VertexRef {
        assert!(index >= 0 && (index as usize) < (self.idx + self.hidx) as usize + self.extra_verts.len(), "a valid vertex index");
        if index < self.idx {
            VertexRef::Own(index as usize)
        } else if index >= self.idx + self.hidx {
            VertexRef::Extra((index - self.idx - self.hidx) as usize)
        } else {
            let holes = holes.expect("a holes layer");
            VertexRef::Hole((index - holes.vertices[0].i) as usize)
        }
    }

    fn vertex<'a>(&'a self, holes: Option<&'a VrmlLayer>, vertex: VertexRef) -> &'a Vertex3d {
        match vertex {
            VertexRef::Own(i) => &self.vertices[i],
            VertexRef::Hole(i) => &holes.expect("a holes layer").vertices[i],
            VertexRef::Extra(i) => &self.extra_verts[i],
        }
    }

    fn vertex_mut<'a>(&'a mut self, holes: Option<&'a mut VrmlLayer>, vertex: VertexRef) -> &'a mut Vertex3d {
        match vertex {
            VertexRef::Own(i) => &mut self.vertices[i],
            VertexRef::Hole(i) => &mut holes.expect("a holes layer").vertices[i],
            VertexRef::Extra(i) => &mut self.extra_verts[i],
        }
    }

    fn push_outline(&mut self, holes: Option<&VrmlLayer>, pushed: &mut Vec<VertexRef>) -> bool {
        let mut nc = 0;
        for k in 0..self.outline.len() {
            if self.outline[k].len() < 3 {
                continue;
            }
            self.tess.begin_contour();
            for n in 0..self.outline[k].len() {
                let vertex = self.vertex_by_index(self.ordmap[self.outline[k][n] as usize], holes);
                let Vertex3d { x, y, .. } = *self.vertex(holes, vertex);
                self.push(pushed, x, y, vertex);
            }
            self.tess.end_contour();
            nc += 1;
        }
        nc > 0
    }

    fn add_extra_vertex(&mut self, x: f64, y: f64, plated: bool) -> VertexRef {
        if self.eidx == 0 {
            self.eidx = self.idx + self.hidx;
        }
        self.extra_verts.push(Vertex3d { x, y, i: self.eidx, o: -1, pth: plated });
        self.eidx += 1;
        VertexRef::Extra(self.extra_verts.len() - 1)
    }

    fn end_polygon(&mut self, pushed: &[VertexRef], mut holes: Option<&mut VrmlLayer>) {
        let TessOutput { combined, primitives } = self.tess.end_polygon();
        let mut extra: Vec<VertexRef> = Vec::with_capacity(combined.len());
        let resolve = |extra: &[VertexRef], data: Data| match data {
            Data::Client(k) => pushed[k],
            Data::Combined(j) => extra[j],
        };
        for request in &combined {
            let plated = request.data.iter().flatten().all(|&data| self.vertex(holes.as_deref(), resolve(&extra, data)).pth);
            extra.push(self.add_extra_vertex(request.coords[0], request.coords[1], plated));
        }
        for primitive in primitives {
            let vlist: Vec<VertexRef> = primitive.vertices.iter().map(|&data| resolve(&extra, data)).collect();
            for &vertex in &vlist {
                let ord = self.ord;
                let v = self.vertex_mut(holes.as_deref_mut(), vertex);
                if v.o < 0 {
                    v.o = ord;
                    let i = v.i;
                    self.ord += 1;
                    self.ordmap.push(i);
                }
            }
            let points: Vec<Vertex3d> = vlist.iter().map(|&v| *self.vertex(holes.as_deref(), v)).collect();
            self.gl_end(primitive.kind, &points);
        }
    }

    fn gl_end(&mut self, kind: PrimitiveKind, vlist: &[Vertex3d]) {
        match kind {
            PrimitiveKind::LineLoop => {
                let (mut first_x, mut first_y, mut last_x, mut last_y) = (0.0, 0.0, 0.0, 0.0);
                let mut area = 0.0;
                let mut lp = Vec::with_capacity(vlist.len());
                if let Some(v) = vlist.first() {
                    lp.push(v.o);
                    (first_x, first_y) = (v.x, v.y);
                    (last_x, last_y) = (first_x, first_y);
                }
                for v in vlist.iter().skip(1) {
                    lp.push(v.o);
                    area += (v.x - last_x) * (v.y + last_y);
                    (last_x, last_y) = (v.x, v.y);
                }
                area += (first_x - last_x) * (first_y + last_y);
                self.outline.push(lp);
                self.solid.push(area <= 0.0);
            }
            PrimitiveKind::TriangleFan => {
                if let [centre, rim @ ..] = vlist {
                    for [a, b] in rim.array_windows() {
                        self.add_triplet(centre, a, b);
                    }
                }
            }
            PrimitiveKind::TriangleStrip => {
                let mut flip = false;
                for [a, b, c] in vlist.array_windows() {
                    if flip {
                        self.add_triplet(b, a, c);
                    } else {
                        self.add_triplet(a, b, c);
                    }
                    flip = !flip;
                }
            }
            PrimitiveKind::Triangles => {
                for [a, b, c] in vlist.as_chunks().0 {
                    self.add_triplet(a, b, c);
                }
            }
        }
    }

    fn add_triplet(&mut self, p0: &Vertex3d, p1: &Vertex3d, p2: &Vertex3d) {
        let err = 0.000000001;
        let d = |a: &Vertex3d, b: &Vertex3d| {
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            dx * dx + dy * dy
        };
        if d(p0, p1) < err || d(p0, p2) < err || d(p1, p2) < err {
            return;
        }
        self.triplets.push([p0.o, p1.o, p2.o]);
    }

    pub fn tesselate(&mut self, mut holes: Option<&mut VrmlLayer>, holes_only: bool) {
        self.tess.winding_rule = if holes_only { WindingRule::Negative } else { WindingRule::Positive };
        if self.contours.is_empty() || self.vertices.len() < 3 {
            return;
        }
        if !self.fix {
            for i in 0..self.contours.len() {
                let contour = &self.contours[i];
                let [first, _, .., last] = contour.as_slice() else { continue };
                let vp0 = self.vertices[*last as usize];
                let vp1 = self.vertices[*first as usize];
                self.areas[i] += (vp1.x - vp0.x) * (vp1.y + vp0.y);
            }
        }
        self.fix = true;
        self.clear_tmp();
        self.tess.boundary_only = true;
        self.hidx = holes.as_ref().map_or(0, |h| h.vertices.len() as i32);
        self.eidx = self.idx + self.hidx;
        if self.check_n_contours(holes_only) == 0 {
            return;
        }
        let mut pushed = Vec::new();
        self.tess.begin_polygon();
        if holes_only {
            self.hidx = 0;
            self.eidx = self.idx;
            self.push_vertices(true, &mut pushed);
            self.end_polygon(&pushed, None);
            return;
        }
        self.push_vertices(false, &mut pushed);
        self.end_polygon(&pushed, None);
        if self.outline.is_empty() {
            return;
        }

        pushed.clear();
        self.tess.begin_polygon();
        if !self.push_outline(None, &mut pushed) {
            return;
        }
        self.push_vertices(true, &mut pushed);
        if self.hidx != 0 {
            let holes = holes.as_deref_mut().expect("a holes layer");
            holes.import(self.idx, &mut self.tess, &mut pushed);
        }
        self.outline.clear();
        self.ordmap.clear();
        self.ord = 0;
        for vertex in self.vertices.iter_mut().chain(self.extra_verts.iter_mut()) {
            vertex.o = -1;
        }
        self.solid.clear();
        self.end_polygon(&pushed, holes.as_deref_mut());

        self.tess.boundary_only = false;
        pushed.clear();
        self.tess.begin_polygon();
        if !self.push_outline(holes.as_deref(), &mut pushed) {
            return;
        }
        self.end_polygon(&pushed, holes);
    }

    fn ordered_vertices(&self, holes: Option<&VrmlLayer>, z: f64, out: &mut Vec<f64>) {
        for &index in &self.ordmap {
            let v = self.vertex(holes, self.vertex_by_index(index, holes));
            out.extend([v.x + self.offset_x, v.y + self.offset_y, z]);
        }
    }

    pub fn get_3d_triangles(&self, holes: Option<&VrmlLayer>, top_z: f64, bot_z: f64) -> Option<Triangles3d> {
        if self.ordmap.len() < 3 || self.outline.is_empty() {
            return None;
        }
        let (top_z, bot_z) = if top_z <= bot_z { (bot_z, top_z) } else { (top_z, bot_z) };
        let mut result = Triangles3d::default();
        self.ordered_vertices(holes, top_z, &mut result.vertices);
        self.ordered_vertices(holes, bot_z, &mut result.vertices);
        let vsize = self.ordmap.len() as i32;
        let holes_only = self.triplets.is_empty();
        if !holes_only {
            result.plane.extend(self.triplets.iter().flatten());
            result.plane.extend(self.triplets.iter().flat_map(|[a, b, c]| [b + vsize, a + vsize, c + vsize]));
        }
        let mut wall = |cur: i32, last: i32| {
            if holes_only {
                result.side.extend([cur, cur + vsize, last, cur + vsize, last + vsize, last]);
            } else {
                result.side.extend([cur, last, cur + vsize, cur + vsize, last, last + vsize]);
            }
        };
        for contour in &self.outline {
            let [first, _, .., last] = contour.as_slice() else { continue };
            for &[a, b] in contour.array_windows() {
                wall(b, a);
            }
            wall(*first, *last);
        }
        Some(result)
    }

    pub fn get_2d_triangles(&self, holes: Option<&VrmlLayer>, height: f64, top_plane: bool) -> Option<(Vec<f64>, Vec<i32>)> {
        if self.ordmap.len() < 3 || self.outline.is_empty() {
            return None;
        }
        let mut vertices = Vec::with_capacity(self.ordmap.len() * 3);
        self.ordered_vertices(holes, height, &mut vertices);
        if self.triplets.is_empty() {
            return None;
        }
        let plane = if top_plane {
            self.triplets.iter().flatten().copied().collect()
        } else {
            self.triplets.iter().flat_map(|&[a, b, c]| [b, a, c]).collect()
        };
        Some((vertices, plane))
    }

    fn ordered_xy(&self, holes: Option<&VrmlLayer>, precision: usize) -> Vec<(String, String)> {
        self.ordmap
            .iter()
            .map(|&index| {
                let v = self.vertex(holes, self.vertex_by_index(index, holes));
                (format_singlet(v.x + self.offset_x, precision), format_singlet(v.y + self.offset_y, precision))
            })
            .collect()
    }

    fn write_points(&self, holes: Option<&VrmlLayer>, heights: &[f64], out: &mut String, precision: usize) {
        let precision = precision.max(4);
        let xy = self.ordered_xy(holes, precision);
        for (h, &z) in heights.iter().enumerate() {
            let z = format_singlet(z, precision);
            for (i, (x, y)) in xy.iter().enumerate() {
                let separator = match h * xy.len() + i {
                    0 => "",
                    m if m & 1 == 1 => ", ",
                    _ => ",\n",
                };
                let _ = write!(out, "{separator}{x} {y} {z}");
            }
        }
    }

    pub fn write_vertices(&self, holes: Option<&VrmlLayer>, z: f64, out: &mut String, precision: usize) {
        if self.ordmap.len() >= 3 {
            self.write_points(holes, &[z], out, precision);
        }
    }

    pub fn write_3d_vertices(&self, holes: Option<&VrmlLayer>, top_z: f64, bottom_z: f64, out: &mut String, precision: usize) {
        if self.ordmap.len() >= 3 && top_z > bottom_z {
            self.write_points(holes, &[top_z, bottom_z], out, precision);
        }
    }

    pub fn write_indices(&self, top: bool, out: &mut String) {
        let mut i = 1;
        for (k, &[a, b, c]) in self.triplets.iter().enumerate() {
            let (a, b) = if top { (a, b) } else { (b, a) };
            let separator = if k == 0 { "" } else if wraps(&mut i, 7, 4) { ",\n" } else { ", " };
            let _ = write!(out, "{separator}{a}, {b}, {c}, -1");
        }
    }

    pub fn write_3d_indices(&self, holes: Option<&VrmlLayer>, out: &mut String) {
        if self.outline.is_empty() {
            return;
        }
        let holes_only = self.triplets.is_empty();
        let idx2 = self.ordmap.len() as i32;
        let mut i = 1;
        let mut mark = ' ';
        if !holes_only {
            mark = ',';
            let top = self.triplets.iter().copied();
            let bottom = self.triplets.iter().map(|[a, b, c]| [b + idx2, a + idx2, c + idx2]);
            for (k, [a, b, c]) in top.chain(bottom).enumerate() {
                let separator = if k == 0 { "" } else if wraps(&mut i, 7, 4) { ",\n" } else { ", " };
                let _ = write!(out, "{separator}{a}, {b}, {c}, -1");
            }
        }
        let wall = |out: &mut String, separator: &str, cur: i32, last: i32| {
            let _ = if holes_only {
                write!(out, "{separator}{cur}, {}, {last}, -1, {}, {}, {last}, -1", cur + idx2, cur + idx2, last + idx2)
            } else {
                write!(out, "{separator}{cur}, {last}, {}, -1, {}, {last}, {}, -1", cur + idx2, cur + idx2, last + idx2)
            };
        };
        i = 2;
        for (contour, points) in self.outline.iter().enumerate() {
            let [first, _, .., last] = points.as_slice() else { continue };
            if !self.solid[contour] && self.vertex(holes, self.vertex_by_index(self.ordmap[*first as usize], holes)).pth {
                continue;
            }
            for &[a, b] in points.array_windows() {
                let separator = if wraps(&mut i, 3, 2) { format!("{mark}\n") } else { format!("{mark} ") };
                wall(out, &separator, b, a);
                mark = ',';
            }
            let separator = if i & 3 == 2 { ",\n" } else { ", " };
            i += 1;
            wall(out, separator, *first, *last);
        }
    }
}

fn wraps(i: &mut i32, mask: i32, at: i32) -> bool {
    let wrap = *i & mask == at;
    *i = if wrap { 1 } else { *i + 1 };
    wrap
}

fn format_singlet(value: f64, precision: usize) -> String {
    let mut text = fixed(value, precision);
    while text.ends_with('0') {
        text.pop();
    }
    text
}
