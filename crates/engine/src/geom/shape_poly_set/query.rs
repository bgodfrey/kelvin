// Port of KiCad 10.0.8 libs/kimath/src/geometry/shape_poly_set.cpp (queries).

use std::collections::HashSet;
use std::ops::Range;

use super::{Polygon, SegmentIterator, ShapePolySet, VertexIndex};
use crate::geom::box2::Box2I;
use crate::geom::seg::{Ecoord, Seg};
use crate::geom::shape::ShapeRef;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_line_chain_base::report_hit;
use crate::geom::stl_sort::sort_by;
use crate::geom::util::ki_round_l;
use crate::geom::vector2d::{ECOORD_MAX, V2, V2D};

impl ShapePolySet {
    pub(crate) fn collect_segments(&self, it: SegmentIterator) -> Vec<Seg> {
        let mut out = Vec::new();
        let mut it = it;
        while it.valid() {
            out.push(it.get(self));
            it.advance(self);
        }
        out
    }

    pub fn is_polygon_self_intersecting(&self, polygon_index: i32) -> bool {
        let mut segments = self.collect_segments(self.citerate_segments_with_holes_outline(polygon_index));
        let count = segments.len() as i32;
        segments.sort_unstable_by_key(|s| s.a.y.min(s.b.y));
        for (i, first_segment) in segments.iter().enumerate() {
            let min_x = first_segment.a.x.min(first_segment.b.x);
            let max_x = first_segment.a.x.max(first_segment.b.x);
            let max_y = first_segment.a.y.max(first_segment.b.y);
            for second_segment in &segments[i + 1..] {
                if second_segment.a.y.min(second_segment.b.y) > max_y {
                    break;
                }
                if second_segment.a.x.max(second_segment.b.x) < min_x || second_segment.a.x.min(second_segment.b.x) > max_x {
                    continue;
                }
                let index_diff = (first_segment.index - second_segment.index).abs();
                let adjacent = index_diff == 1 || index_diff == count - 1;
                if !adjacent && first_segment.collide(second_segment, 0, None) {
                    return true;
                }
            }
        }
        false
    }

    pub fn is_self_intersecting(&self) -> bool {
        (0..self.outline_count()).any(|p| self.is_polygon_self_intersecting(p))
    }

    pub fn bbox(&self, clearance: i32) -> Box2I {
        let mut bb = Box2I::default();
        for (i, poly) in self.polys.iter().enumerate() {
            if i == 0 {
                bb = poly[0].bbox(0);
            } else {
                bb.merge(&poly[0].bbox(0));
            }
        }
        bb.inflate_by(clearance);
        bb
    }

    pub fn build_bbox_caches(&mut self) {
        for poly in &mut self.polys {
            for chain in poly.iter_mut() {
                chain.generate_bbox_cache();
            }
        }
    }

    pub fn bbox_from_caches(&self) -> Box2I {
        let mut bb = Box2I::default();
        for (i, poly) in self.polys.iter().enumerate() {
            if i == 0 {
                bb = *poly[0].cached_bbox();
            } else {
                bb.merge(poly[0].cached_bbox());
            }
        }
        bb
    }

    pub fn point_on_edge(&self, p: V2, accuracy: i32) -> bool {
        self.polys.iter().flatten().any(|c| c.point_on_edge(p, accuracy))
    }

    pub fn collide_seg(&self, seg: &Seg, clearance: i32, actual: Option<&mut i32>, location: Option<&mut V2>) -> bool {
        let mut nearest = V2::ZERO;
        let dist_sq = self.squared_distance_to_seg(seg, if location.is_some() { Some(&mut nearest) } else { None });
        report_hit(dist_sq, Seg::square(clearance), nearest, actual, location)
    }

    pub fn collide_point(&self, p: V2, clearance: i32, actual: Option<&mut i32>, location: Option<&mut V2>) -> bool {
        if self.is_empty() || self.vertex_count(-1, -1) == 0 {
            return false;
        }
        let mut nearest = V2::ZERO;
        let dist_sq = self.squared_distance_nearest(p, false, if location.is_some() { Some(&mut nearest) } else { None });
        report_hit(dist_sq, Seg::square(clearance), nearest, actual, location)
    }

    pub fn collide_shape(
        &self,
        shape: ShapeRef<'_>,
        clearance: i32,
        mut actual: Option<&mut i32>,
        location: Option<&mut V2>,
    ) -> bool {
        if let ShapeRef::Segment(segment) = shape {
            let extra = segment.width() / 2;
            if self.collide_seg(segment.get_seg(), clearance + extra, actual.as_deref_mut(), location) {
                if let Some(a) = actual {
                    *a = 0.max(*a - extra);
                }
                return true;
            }
            return false;
        }
        if let ShapeRef::Circle(circle) = shape {
            let extra = circle.radius();
            if self.collide_point(circle.center(), clearance + extra, actual.as_deref_mut(), location) {
                if let Some(a) = actual {
                    *a = 0.max(*a - extra);
                }
                return true;
            }
            return false;
        }
        let triangulated;
        let set = if self.is_triangulation_up_to_date() {
            self
        } else {
            let mut copy = self.clone();
            copy.cache_triangulation_with(false, false, super::Threads::Caller);
            triangulated = copy;
            &triangulated
        };
        let mut best_actual = i32::MAX;
        let mut best_location = V2::ZERO;
        for tpoly in &set.triangulated_polys {
            for tri in tpoly.tri_refs() {
                let tri = ShapeRef::Tri(tri);
                if actual.is_some() || location.is_some() {
                    let mut tri_actual = 0;
                    let mut tri_location = V2::ZERO;
                    if shape.collide(&tri, clearance, Some(&mut tri_actual), Some(&mut tri_location))
                        && tri_actual < best_actual
                    {
                        best_actual = tri_actual;
                        best_location = tri_location;
                    }
                } else if shape.collide(&tri, clearance, None, None) {
                    return true;
                }
            }
        }
        if best_actual < i32::MAX {
            if let Some(a) = actual {
                *a = 0.max(best_actual);
            }
            if let Some(l) = location {
                *l = best_location;
            }
            return true;
        }
        false
    }

    pub fn collide_vertex(&self, point: V2, closest_vertex: Option<&mut VertexIndex>, clearance: i32) -> bool {
        let mut collision = false;
        let mut clearance_squared = Seg::square(clearance);
        let mut closest = closest_vertex;
        let mut it = self.citerate_with_holes();
        while it.valid(self) {
            let delta = V2D::from(it.get(self) - point);
            let distance_squared = delta.squared_euclidean_norm() as Ecoord;
            if distance_squared <= clearance_squared {
                let Some(c) = closest.as_deref_mut() else {
                    return true;
                };
                collision = true;
                clearance_squared = distance_squared;
                *c = it.get_index();
            }
            it.advance(self);
        }
        collision
    }

    pub fn collide_edge(&self, point: V2, closest_vertex: Option<&mut VertexIndex>, clearance: i32) -> bool {
        let mut collision = false;
        let mut clearance_squared = Seg::square(clearance);
        let mut closest = closest_vertex;
        let mut it = self.citerate_segments_with_holes();
        while it.valid() {
            let distance_squared = it.get(self).squared_distance(point);
            if distance_squared <= clearance_squared {
                let Some(c) = closest.as_deref_mut() else {
                    return true;
                };
                collision = true;
                clearance_squared = distance_squared;
                *c = it.get_index();
            }
            it.advance(self);
        }
        collision
    }

    pub fn contains(&self, p: V2, subpoly_index: i32, accuracy: i32, use_bbox_caches: bool) -> bool {
        if self.polys.is_empty() {
            return false;
        }
        if subpoly_index >= 0 {
            return self.contains_single(p, subpoly_index, accuracy, use_bbox_caches);
        }
        (0..self.outline_count()).any(|i| self.contains_single(p, i, accuracy, use_bbox_caches))
    }

    fn contains_single(&self, p: V2, subpoly_index: i32, accuracy: i32, use_bbox_caches: bool) -> bool {
        if self.polys[subpoly_index as usize][0].point_inside(p, accuracy, false) {
            for hole_idx in 0..self.hole_count(subpoly_index) {
                if self.chole(subpoly_index, hole_idx).point_inside(p, 1, use_bbox_caches) {
                    return false;
                }
            }
            return true;
        }
        false
    }

    fn nearest_segment(
        &self,
        polygon_index: i32,
        mut nearest: Option<&mut V2>,
        distance: impl Fn(&Seg) -> Ecoord,
        nearest_point: impl Fn(&Seg) -> V2,
    ) -> Ecoord {
        let mut it = self.citerate_segments_with_holes_outline(polygon_index);
        let mut min_distance = distance(&it.get(self));
        if let Some(n) = nearest.as_deref_mut() {
            *n = nearest_point(&it.get(self));
        }
        it.advance(self);
        while it.valid() && min_distance > 0 {
            let s = it.get(self);
            let current_distance = distance(&s);
            if current_distance < min_distance {
                if let Some(n) = nearest.as_deref_mut() {
                    *n = nearest_point(&s);
                }
                min_distance = current_distance;
            }
            it.advance(self);
        }
        min_distance
    }

    pub fn squared_distance_to_polygon(&self, point: V2, polygon_index: i32, nearest: Option<&mut V2>) -> Ecoord {
        if self.contains_single(point, polygon_index, 1, false) {
            if let Some(n) = nearest {
                *n = point;
            }
            return 0;
        }
        self.nearest_segment(polygon_index, nearest, |s| s.squared_distance(point), |s| s.nearest_point(point))
    }

    pub fn squared_distance_to_polygon_seg(&self, segment: &Seg, polygon_index: i32, nearest: Option<&mut V2>) -> Ecoord {
        if self.contains_single(segment.a, polygon_index, 1, false)
            && self.contains_single(segment.b, polygon_index, 1, false)
        {
            if let Some(n) = nearest {
                *n = (segment.a + segment.b) / 2.0;
            }
            return 0;
        }
        let contours = self.cpolygon(polygon_index);
        if contours.iter().map(|chain| chain.segment_count().max(1)).sum::<i32>() >= PRUNED_FROM_SEGMENTS {
            return squared_distance_pruned(contours, segment, nearest);
        }
        self.nearest_segment(polygon_index, nearest, |s| s.squared_distance_seg(segment), |s| s.nearest_point_seg(segment)).max(0)
    }

    pub fn squared_distance_nearest(&self, point: V2, _outline_only: bool, nearest: Option<&mut V2>) -> Ecoord {
        let mut min_distance_sq = ECOORD_MAX;
        let mut nearest = nearest;
        let mut n = V2::ZERO;
        for polygon_idx in 0..self.outline_count() {
            let want = nearest.is_some();
            let current_distance_sq =
                self.squared_distance_to_polygon(point, polygon_idx, if want { Some(&mut n) } else { None });
            if current_distance_sq < min_distance_sq {
                if let Some(out) = nearest.as_deref_mut() {
                    *out = n;
                }
                min_distance_sq = current_distance_sq;
            }
        }
        min_distance_sq
    }

    pub fn squared_distance(&self, point: V2, outline_only: bool) -> Ecoord {
        self.squared_distance_nearest(point, outline_only, None)
    }

    pub fn squared_distance_to_seg(&self, segment: &Seg, nearest: Option<&mut V2>) -> Ecoord {
        let mut min_distance_sq = ECOORD_MAX;
        let mut nearest = nearest;
        let mut n = V2::ZERO;
        for polygon_idx in 0..self.outline_count() {
            let want = nearest.is_some();
            let current_distance_sq =
                self.squared_distance_to_polygon_seg(segment, polygon_idx, if want { Some(&mut n) } else { None });
            if current_distance_sq < min_distance_sq {
                if let Some(out) = nearest.as_deref_mut() {
                    *out = n;
                }
                min_distance_sq = current_distance_sq;
            }
        }
        min_distance_sq
    }

    pub fn distance(&self, p: V2) -> i32 {
        (self.squared_distance(p, false) as f64).sqrt() as i32
    }

    pub fn point_inside(&self, pt: V2, accuracy: i32, use_bbox_cache: bool) -> bool {
        (0..self.outline_count()).any(|idx| self.coutline(idx).point_inside(pt, accuracy, use_bbox_cache))
    }

    pub fn has_touching_holes(&self) -> bool {
        self.polys.iter().any(has_touching_holes_poly)
    }

    pub fn generate_hatch_lines(&self, slopes: &[f64], spacing: i32, line_length: i32) -> Vec<Seg> {
        let mut hatch_lines = Vec::new();
        if self.outline_count() == 0 || self.total_vertices() == 0 {
            return hatch_lines;
        }
        let first = self.cvertex_global(0).unwrap_or(V2::ZERO);
        let (mut min_x, mut max_x, mut min_y, mut max_y) = (first.x, first.x, first.y, first.y);
        let mut it = self.citerate_with_holes();
        while it.valid(self) {
            let p = it.get(self);
            min_x = min_x.min(p.x);
            max_x = max_x.max(p.x);
            min_y = min_y.min(p.y);
            max_y = max_y.max(p.y);
            it.advance(self);
        }
        let segments = self.collect_segments(self.citerate_segments_with_holes());
        for &slope_in in slopes {
            let mut slope = slope_in;
            let (max_a, mut min_a);
            if slope > 0.0 {
                max_a = ki_round_l(f64::from(max_y) - slope * f64::from(min_x));
                min_a = ki_round_l(f64::from(min_y) - slope * f64::from(max_x));
            } else {
                max_a = ki_round_l(f64::from(max_y) - slope * f64::from(max_x));
                min_a = ki_round_l(f64::from(min_y) - slope * f64::from(min_x));
            }
            min_a = (min_a / i64::from(spacing)) * i64::from(spacing);
            let mut pointbuffer: Vec<V2> = Vec::with_capacity(256);
            let mut a = min_a;
            while a < max_a {
                pointbuffer.clear();
                for seg in &segments {
                    if let Some(pt) = seg.intersects_line(slope, a as f64) {
                        if pt.x < min_x || pt.x > max_x || pt.y < min_y || pt.y > max_y {
                            continue;
                        }
                        pointbuffer.push(pt);
                    }
                }
                if pointbuffer.len() > 2 {
                    sort_by(&mut pointbuffer, |r, t| t.x < r.x);
                }
                for ip in 0..pointbuffer.len().saturating_sub(1) {
                    let p1 = pointbuffer[ip];
                    let p2 = pointbuffer[ip + 1];
                    if p1 == p2 {
                        continue;
                    }
                    let candidate = Seg::new(p1, p2);
                    let mid = V2::new(
                        candidate.a.x.wrapping_add(candidate.b.x) / 2,
                        candidate.a.y.wrapping_add(candidate.b.y) / 2,
                    );
                    if self.contains(mid, -1, 1, true) {
                        let mut dx = p2.x.wrapping_sub(p1.x);
                        if line_length == -1 || dx.wrapping_abs() < 2 * line_length {
                            hatch_lines.push(candidate);
                        } else {
                            let dy = f64::from(p2.y.wrapping_sub(p1.y));
                            slope = dy / f64::from(dx);
                            dx = if dx > 0 { line_length } else { -line_length };
                            let x1 = p1.x.wrapping_add(dx);
                            let x2 = p2.x.wrapping_sub(dx);
                            let y1 = crate::geom::util::ki_round(f64::from(p1.y) + f64::from(dx) * slope);
                            let y2 = crate::geom::util::ki_round(f64::from(p2.y) - f64::from(dx) * slope);
                            hatch_lines.push(Seg::from_coords(p1.x, p1.y, x1, y1));
                            hatch_lines.push(Seg::from_coords(p2.x, p2.y, x2, y2));
                        }
                    }
                }
                a += i64::from(spacing);
            }
        }
        hatch_lines
    }
}

fn has_touching_holes_poly(poly: &Polygon) -> bool {
    let mut pt_hashes = HashSet::new();
    for lc in poly {
        for pt in lc.cpoints() {
            let pt_hash = (i64::from(pt.x) << 32) | i64::from(pt.y);
            if !pt_hashes.insert(pt_hash) {
                return true;
            }
        }
    }
    false
}

const PRUNED_FROM_SEGMENTS: i32 = 64;
const CHUNK_SEGMENTS: i32 = 32;

fn squared_distance_pruned(contours: &[ShapeLineChain], segment: &Seg, nearest: Option<&mut V2>) -> Ecoord {
    let chunks = || {
        contours.iter().flat_map(|chain| {
            let count = chain.segment_count().max(1);
            (0..count).step_by(CHUNK_SEGMENTS as usize).map(move |start| (chain, start..(start + CHUNK_SEGMENTS).min(count)))
        })
    };
    let query = [segment.a.x.min(segment.b.x), segment.a.y.min(segment.b.y), segment.a.x.max(segment.b.x), segment.a.y.max(segment.b.y)];
    let gap = |chain: &ShapeLineChain, range: Range<i32>| -> Ecoord {
        let mut bounds = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
        for index in range {
            let s = chain.segment(index);
            bounds = [bounds[0].min(s.a.x).min(s.b.x), bounds[1].min(s.a.y).min(s.b.y), bounds[2].max(s.a.x).max(s.b.x), bounds[3].max(s.a.y).max(s.b.y)];
        }
        let axis = |axis: usize| (i128::from(query[axis]) - i128::from(bounds[axis + 2])).max(i128::from(bounds[axis]) - i128::from(query[axis + 2])).max(0);
        let (dx, dy) = (axis(0), axis(1));
        (dx * dx + dy * dy).min(i128::from(Ecoord::MAX)) as Ecoord
    };
    let mut min_distance = ECOORD_MAX;
    for (chain, range) in chunks() {
        if min_distance == 0 {
            break;
        }
        if gap(chain, range.clone()) > min_distance {
            continue;
        }
        for index in range {
            min_distance = min_distance.min(chain.segment(index).squared_distance_seg(segment));
        }
    }
    if let Some(n) = nearest {
        'first: for (chain, range) in chunks() {
            if gap(chain, range.clone()) > min_distance {
                continue;
            }
            for index in range {
                let s = chain.segment(index);
                if s.squared_distance_seg(segment) == min_distance {
                    *n = s.nearest_point_seg(segment);
                    break 'first;
                }
            }
        }
    }
    if min_distance < 0 { 0 } else { min_distance }
}
