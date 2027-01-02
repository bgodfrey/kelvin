// Port of KiCad 10.0.8 and 11.0.0-rc1 libs/kimath/include/geometry/polygon_triangulation.h.

use std::collections::BTreeMap;

use super::shape_line_chain::ShapeLineChain;
use super::shape_poly_set::TriangulatedPolygon;
use super::vector2d::V2;
use super::vertex_set::{Vertex, VertexSet, area_of};

pub const TRIANGULATESIMPLIFICATIONLEVEL: i32 = 50;
pub const TRIANGULATEMINIMUMAREA: i32 = 1000;

pub struct PolygonTriangulation<'a> {
    set: VertexSet,
    vertices_original_size: usize,
    kicad11: bool,
    result: &'a mut TriangulatedPolygon,
}

fn sign(val: f64) -> i32 {
    i32::from(val > 0.0) - i32::from(val < 0.0)
}

fn overlapping(p: &Vertex, q: &Vertex, r: &Vertex) -> bool {
    q.x <= p.x.max(r.x) && q.x >= p.x.min(r.x) && q.y <= p.y.max(r.y) && q.y >= p.y.min(r.y)
}

fn intersects(p1: &Vertex, q1: &Vertex, p2: &Vertex, q2: &Vertex) -> bool {
    let sign1 = sign(area_of(p1, q1, p2));
    let sign2 = sign(area_of(p1, q1, q2));
    let sign3 = sign(area_of(p2, q2, p1));
    let sign4 = sign(area_of(p2, q2, q1));
    (sign1 != sign2 && sign3 != sign4)
        || (sign1 == 0 && overlapping(p1, p2, q1))
        || (sign2 == 0 && overlapping(p1, q2, q1))
        || (sign3 == 0 && overlapping(p2, p1, q2))
        || (sign4 == 0 && overlapping(p2, q1, q2))
}

impl<'a> PolygonTriangulation<'a> {
    pub fn new(result: &'a mut TriangulatedPolygon) -> PolygonTriangulation<'a> {
        PolygonTriangulation { set: VertexSet::new(TRIANGULATESIMPLIFICATIONLEVEL), vertices_original_size: 0, kicad11: false, result }
    }

    pub(super) fn for_11(result: &'a mut TriangulatedPolygon) -> Self {
        Self { kicad11: true, ..Self::new(result) }
    }

    fn v(&self, p: usize) -> &Vertex {
        self.set.v(p)
    }

    fn next(&self, p: usize) -> usize {
        self.set.next(p)
    }

    fn prev(&self, p: usize) -> usize {
        self.set.prev(p)
    }

    fn area(&self, p: usize, q: usize, r: usize) -> f64 {
        self.set.area(p, q, r)
    }

    fn mid_vertex(&self, p: usize) -> Vertex {
        let (pp, pn) = (self.v(self.prev(p)), self.v(self.next(p)));
        Vertex::new(0, 0.5 * (pp.x + pn.x), 0.5 * (pp.y + pn.y))
    }

    fn null_area(&self, p: usize) -> f64 {
        let tmp = self.mid_vertex(p);
        4.0 * area_of(self.v(self.prev(p)), &tmp, self.v(self.next(p))).abs()
    }

    pub fn tesselate_polygon(&mut self, poly: &ShapeLineChain, hint_data: Option<&TriangulatedPolygon>) -> bool {
        self.set.bbox = poly.bbox(0);
        self.result.clear();
        if self.set.bbox.width() == 0 || self.set.bbox.height() == 0 {
            return true;
        }
        let first_vertex = self.set.create_list(poly);
        for &pt in poly.cpoints() {
            self.result.add_vertex(pt);
        }
        let Some(first_vertex) = first_vertex else {
            return true;
        };
        if self.v(first_vertex).prev == self.v(first_vertex).next {
            return true;
        }
        self.vertices_original_size = self.set.vertices.len();
        let mut first_vertex = first_vertex;
        if self.kicad11 {
            first_vertex = self.simplify_list(first_vertex).unwrap_or(first_vertex);
            first_vertex = self.remove_spikes(first_vertex);
        }
        self.set.update_list(first_vertex);
        if let Some(hint) = hint_data
            && hint.vertices().len() == self.set.vertices.len()
        {
            self.result.copy_triangles_from(hint);
            return true;
        }
        if self.kicad11 {
            first_vertex = self.decimate_list(first_vertex);
        }
        let retval = self.earcut_list(first_vertex, 0);
        self.set.vertices.clear();
        retval
    }

    fn remove_spikes(&mut self, mut head: usize) -> usize {
        let mut p = head;
        for _ in 0..2 * self.set.vertices.len() {
            let (a, b) = (self.prev(p), self.next(p));
            if a == b {
                break;
            }
            if self.set.same(a, b) {
                self.set.remove(b);
                self.set.remove(p);
                head = a;
                p = a;
            } else {
                p = b;
            }
        }
        head
    }

    fn decimate_list(&mut self, head: usize) -> usize {
        let mut count = 0;
        let mut start = head;
        let mut p = head;
        loop {
            let a = self.v(p);
            if (a.x, a.y) > (self.v(start).x, self.v(start).y) {
                start = p;
            }
            count += 1;
            p = self.next(p);
            if p == head { break; }
        }
        if count < 8 { return head; }
        let budget = (self.set.vertex_area(start, None).abs() * 2e-4).min(2.5e8);
        let mut used = 0.0;
        let mut anchor = start;
        let mut absorbed = Vec::new();
        let mut removed = false;
        loop {
            let mut end = self.next(anchor);
            absorbed.clear();
            while end != start && absorbed.len() < 256 && count >= 4 {
                let next = self.next(end);
                let delta = self.area(anchor, end, next) * 0.5;
                if self.set.same(anchor, next) || (used + delta).abs() > budget {
                    break;
                }
                let (a, c) = (self.v(anchor), self.v(next));
                let (dx, dy) = (c.x - a.x, c.y - a.y);
                let length = dx * dx + dy * dy;
                let in_band = |i| {
                    let p = self.v(i);
                    let (x, y) = (p.x - a.x, p.y - a.y);
                    let dot = x * dx + y * dy;
                    let cross = dx * y - dy * x;
                    dot >= 0.0 && dot <= length && cross * cross <= f64::from(TRIANGULATESIMPLIFICATIONLEVEL).powi(2) * length
                };
                if !in_band(end) || !absorbed.iter().copied().all(in_band) || !self.empty_triangle(anchor, end, next) {
                    break;
                }
                used += delta;
                count -= 1;
                absorbed.push(end);
                self.set.remove(end);
                removed = true;
                end = next;
            }
            anchor = end;
            if anchor == start { break; }
        }
        if removed { start } else { head }
    }

    fn empty_triangle(&self, a: usize, b: usize, c: usize) -> bool {
        let (p, q, r) = (self.v(a), self.v(b), self.v(c));
        let (p, r) = if self.area(a, b, c) > 0.0 { (r, p) } else { (p, r) };
        let min = self.set.z_order(p.x.min(q.x).min(r.x), p.y.min(q.y).min(r.y));
        let max = self.set.z_order(p.x.max(q.x).max(r.x), p.y.max(q.y).max(r.y));
        for forward in [true, false] {
            let mut v = q;
            while let Some(i) = if forward { v.next_z } else { v.prev_z } {
                v = self.v(i);
                if v.z < min || v.z > max { break; }
                if i != a && i != c && v.in_triangle(p, q, r) {
                    return false;
                }
            }
        }
        true
    }

    fn ear_score(&self, point: usize) -> f64 {
        let (prev, next) = (self.prev(point), self.next(point));
        let (a, b, c) = (self.v(prev), self.v(point), self.v(next));
        let length = |p: &Vertex, q: &Vertex| (p.x - q.x).powi(2) + (p.y - q.y).powi(2);
        let norm = length(a, b) + length(b, c) + length(c, a);
        if norm <= 0.0 { 0.0 } else { self.area(prev, point, next).abs() / norm }
    }

    fn simplify_list(&mut self, start: usize) -> Option<usize> {
        if self.v(start).next == self.v(start).prev {
            return Some(start);
        }
        let mut p = start;
        let mut next = self.next(p);
        let mut retval = start;
        let mut count = 0;
        let sq_dist = f64::from(TRIANGULATESIMPLIFICATIONLEVEL) * f64::from(TRIANGULATESIMPLIFICATIONLEVEL);
        loop {
            let dx = self.v(next).x - self.v(p).x;
            let dy = self.v(next).y - self.v(p).y;
            if dx * dx + dy * dy < sq_dist {
                if next == start {
                    retval = p;
                    self.set.remove(start);
                    count += 1;
                    break;
                }
                next = self.next(next);
                let pn = self.next(p);
                self.set.remove(pn);
                count += 1;
                retval = p;
            } else {
                p = next;
                next = self.next(next);
            }
            if p == start {
                break;
            }
        }
        if count > 0 { Some(retval) } else { None }
    }

    fn remove_null_triangles(&mut self, mut start: usize) -> Option<usize> {
        let mut retval = self.simplify_list(start);
        if let Some(r) = retval {
            start = r;
        }
        let mut p = self.next(start);
        while p != start && self.v(p).next.is_some() && self.v(p).prev.is_some() {
            let null_area = self.null_area(p);
            if self.set.same(p, self.next(p)) || self.area(self.prev(p), p, self.next(p)).abs() <= null_area {
                if self.set.same(self.next(p), self.prev(p)) {
                    let pn = self.next(p);
                    self.set.remove(pn);
                }
                p = self.prev(p);
                let pn = self.next(p);
                self.set.remove(pn);
                retval = Some(p);
                if self.v(p).next == Some(p) {
                    break;
                }
                if self.v(start).next.is_none() {
                    let Some(prev) = self.v(p).prev else { break };
                    start = prev;
                }
                continue;
            }
            p = self.next(p);
        }
        if self.v(p).next.is_none() || self.v(p).next == Some(p) || self.v(p).next == self.v(p).prev {
            return Some(p);
        }
        let null_area = self.null_area(p);
        if self.area(self.prev(p), p, self.next(p)).abs() <= null_area {
            retval = Some(self.next(p));
            self.set.remove(p);
        }
        retval
    }

    fn earcut_list(&mut self, mut point: usize, depth: usize) -> bool {
        if self.kicad11 && depth >= 64 {
            return false;
        }
        let mut stop = point;
        let mut internal_pass = 1;
        while self.v(point).prev != self.v(point).next {
            let prev = self.prev(point);
            let next = self.next(point);
            let mut ear = self.set.is_ear(point).then_some(point);
            if self.kicad11 {
                ear = ear.filter(|&i| !self.is_too_small(i));
                if self.set.is_ear(next) && !self.is_too_small(next)
                    && ear.is_none_or(|i| self.ear_score(next) > self.ear_score(i))
                {
                    ear = Some(next);
                }
            }
            if let Some(i) = ear {
                let (prev, next) = (self.prev(i), self.next(i));
                if self.kicad11 || !self.is_too_small(i) {
                    self.result.add_triangle(self.v(prev).i, self.v(i).i, self.v(next).i);
                }
                self.set.remove(i);
                point = self.next(next);
                stop = point;
                continue;
            }
            let next_next = self.next(next);
            if !self.set.same(prev, next_next)
                && intersects(self.v(prev), self.v(point), self.v(next), self.v(next_next))
                && self.set.locally_inside(prev, next_next)
                && self.set.locally_inside(next_next, prev)
            {
                self.result.add_triangle(self.v(prev).i, self.v(point).i, self.v(next_next).i);
                self.set.remove(next);
                self.set.remove(point);
                point = next_next;
                stop = next_next;
                continue;
            }
            point = next;
            if point == stop && self.v(point).prev != self.v(point).next {
                if internal_pass == 2
                    && let Some(new_point) = self.remove_null_triangles(point)
                {
                    if self.v(new_point).next == self.v(new_point).prev {
                        break;
                    }
                    point = new_point;
                    stop = new_point;
                    continue;
                }
                internal_pass += 1;
                if internal_pass < 4 {
                    self.subdivide_polygon(point, internal_pass);
                    continue;
                }
                if !self.split_polygon(point, depth + 1) {
                    return false;
                }
                break;
            }
        }
        if let Some(n) = self.v(point).next
            && self.v(point).prev == self.v(n).next
            && self.area(self.prev(point), point, n) >= 0.0
        {
            return true;
        }
        if self.v(point).prev != self.v(point).next {
            return self.set.vertex_area(point, None).abs() > f64::from(TRIANGULATEMINIMUMAREA);
        }
        true
    }

    fn is_too_small(&self, point: usize) -> bool {
        let min_area = f64::from(TRIANGULATEMINIMUMAREA);
        let (p, pp, pn) = (self.v(point), self.v(self.prev(point)), self.v(self.next(point)));
        let prev_sq_len = (pp.x - p.x) * (pp.x - p.x) + (pp.y - p.y) * (pp.y - p.y);
        let next_sq_len = (pn.x - p.x) * (pn.x - p.x) + (pn.y - p.y) * (pn.y - p.y);
        let opp_sq_len = (pn.x - pp.x) * (pn.x - pp.x) + (pn.y - pp.y) * (pn.y - pp.y);
        prev_sq_len < min_area || next_sq_len < min_area || opp_sq_len < min_area
    }

    fn subdivide_polygon(&mut self, start: usize, pass: i32) {
        let mut p = start;
        let mut longest: BTreeMap<u64, usize> = BTreeMap::new();
        let mut avg = 0.0;
        loop {
            let (vp, vn) = (self.v(p), self.v(self.next(p)));
            let len = (vp.x - vn.x) * (vp.x - vn.x) + (vp.y - vn.y) * (vp.y - vn.y);
            longest.entry(len.to_bits()).or_insert(p);
            avg += len;
            p = self.next(p);
            if p == start {
                break;
            }
        }
        avg /= longest.len() as f64;
        for (&len_bits, &a) in longest.iter().rev() {
            let len = f64::from_bits(len_bits);
            if len <= avg {
                break;
            }
            let b = self.next(a);
            let (ax, ay, bx, by) = (self.v(a).x, self.v(a).y, self.v(b).x, self.v(b).y);
            let divisions = (avg / len + 2.0 + f64::from(pass)) as i32;
            let step = 1.0 / f64::from(divisions);
            for i in 1..divisions {
                let x = ax * (1.0 - step * f64::from(i)) + bx * (step * f64::from(i));
                let y = ay * (1.0 - step * f64::from(i)) + by * (step * f64::from(i));
                self.insert_tri_vertex(V2::new(x as i32, y as i32));
            }
        }
        self.set.update_list(start);
    }

    fn split_polygon(&mut self, start: usize, depth: usize) -> bool {
        let mut orig_poly = start;
        let sn = self.v(start).next;
        if sn.is_none() || sn == self.v(start).prev || self.v(self.next(start)).next == self.v(start).prev {
            return true;
        }
        loop {
            let mut overlap_points = Vec::new();
            let mut z_pt = orig_poly;
            while let Some(pz) = self.v(z_pt).prev_z
                && self.set.same(pz, orig_poly)
            {
                z_pt = pz;
            }
            overlap_points.push(z_pt);
            while let Some(nz) = self.v(z_pt).next_z
                && self.set.same(nz, orig_poly)
            {
                z_pt = nz;
                overlap_points.push(z_pt);
            }
            if overlap_points.len() != 2
                || self.v(overlap_points[0]).next == Some(overlap_points[1])
                || self.v(overlap_points[0]).prev == Some(overlap_points[1])
            {
                orig_poly = self.next(orig_poly);
                if orig_poly == start {
                    break;
                }
                continue;
            }
            let (o0, o1) = (overlap_points[0], overlap_points[1]);
            if self.set.vertex_area(o0, Some(o1)) < 0.0 || self.set.vertex_area(o1, Some(o0)) < 0.0 {
                orig_poly = self.next(orig_poly);
                if orig_poly == start {
                    break;
                }
                continue;
            }
            let n0 = self.v(o0).next;
            let n1 = self.v(o1).next;
            self.set.vertices[o0].next = n1;
            self.set.vertices[o1].next = n0;
            let n0 = self.next(o0);
            self.set.vertices[n0].prev = Some(o0);
            let n1 = self.next(o1);
            self.set.vertices[n1].prev = Some(o1);
            self.set.update_list(o0);
            self.set.update_list(o1);
            return self.earcut_list(o0, depth) && self.earcut_list(o1, depth);
        }
        loop {
            let mut marker = self.next(self.next(orig_poly));
            while marker != self.prev(orig_poly) {
                if self.v(orig_poly).next.is_some() && self.v(orig_poly).i != self.v(marker).i && self.good_split(orig_poly, marker) {
                    let new_poly = self.set.split(orig_poly, marker);
                    self.set.update_list(orig_poly);
                    self.set.update_list(new_poly);
                    return self.earcut_list(orig_poly, depth) && self.earcut_list(new_poly, depth);
                }
                marker = self.next(marker);
            }
            orig_poly = self.next(orig_poly);
            if orig_poly == start {
                break;
            }
        }
        false
    }

    fn good_split(&self, a: usize, b: usize) -> bool {
        let on_edge = |p: usize| {
            self.v(p).next_z.is_some_and(|nz| self.set.same(p, nz)) || self.v(p).prev_z.is_some_and(|pz| self.set.same(p, pz))
        };
        let a_on_edge = on_edge(a);
        let b_on_edge = on_edge(b);
        let no_intersect =
            self.v(self.next(a)).i != self.v(b).i && self.v(self.prev(a)).i != self.v(b).i && !self.intersects_polygon(a, b);
        let local_split = self.set.locally_inside(a, b) && self.set.locally_inside(b, a) && self.set.middle_inside(a, b);
        let same_dir = self.area(self.prev(a), a, self.prev(b)) != 0.0 || self.area(a, self.prev(b), b) != 0.0;
        let has_len =
            self.set.same(a, b) && self.area(self.prev(a), a, self.next(a)) > 0.0 && self.area(self.prev(b), b, self.next(b)) > 0.0;
        let pos_area = self.set.vertex_area(a, Some(b)) > 0.0 && self.set.vertex_area(b, Some(a)) > 0.0;
        no_intersect && local_split && (same_dir || has_len) && !a_on_edge && !b_on_edge && pos_area
    }

    fn intersects_polygon(&self, a: usize, b: usize) -> bool {
        let (va, vb) = (self.v(a), self.v(b));
        for ii in 0..self.vertices_original_size {
            let p = self.v(ii);
            let q = self.v((ii + 1) % self.vertices_original_size);
            if p.i == va.i || p.i == vb.i || q.i == va.i || q.i == vb.i {
                continue;
            }
            if intersects(p, q, va, vb) {
                return true;
            }
        }
        false
    }

    fn insert_tri_vertex(&mut self, pt: V2) -> usize {
        self.result.add_vertex(pt);
        self.set.insert_vertex(self.result.get_vertex_count() as i32 - 1, pt, None)
    }
}
