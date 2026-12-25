// Port of KiCad 10.0.8 libs/kimath/include/geometry/polygon_triangulation.h.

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
        PolygonTriangulation { set: VertexSet::new(TRIANGULATESIMPLIFICATIONLEVEL), vertices_original_size: 0, result }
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
        self.set.update_list(first_vertex);
        if let Some(hint) = hint_data
            && hint.vertices().len() == self.set.vertices.len()
        {
            self.result.copy_triangles_from(hint);
            return true;
        }
        let retval = self.earcut_list(first_vertex);
        self.set.vertices.clear();
        retval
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

    fn earcut_list(&mut self, mut point: usize) -> bool {
        let mut stop = point;
        let mut internal_pass = 1;
        while self.v(point).prev != self.v(point).next {
            let prev = self.prev(point);
            let next = self.next(point);
            if self.set.is_ear(point) {
                if !self.is_too_small(point) {
                    self.result.add_triangle(self.v(prev).i, self.v(point).i, self.v(next).i);
                }
                self.set.remove(point);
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
                if !self.split_polygon(point) {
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

    fn split_polygon(&mut self, start: usize) -> bool {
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
            return self.earcut_list(o0) && self.earcut_list(o1);
        }
        loop {
            let mut marker = self.next(self.next(orig_poly));
            while marker != self.prev(orig_poly) {
                if self.v(orig_poly).next.is_some() && self.v(orig_poly).i != self.v(marker).i && self.good_split(orig_poly, marker) {
                    let new_poly = self.set.split(orig_poly, marker);
                    self.set.update_list(orig_poly);
                    self.set.update_list(new_poly);
                    return self.earcut_list(orig_poly) && self.earcut_list(new_poly);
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
