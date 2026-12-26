// Port of KiCad 10.0.8 libs/kimath/src/geometry/shape_line_chain.cpp (queries).

use super::{Intersection, SHAPE_IS_PT, ShapeLineChain};
use crate::geom::box2::Box2I;
use crate::geom::box2_minmax::Box2IMinMax;
use crate::geom::circle::Circle;
use crate::geom::eda_angle::EdaAngle;
use crate::geom::seg::Seg;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_line_chain_base::{LineChainBase, nearest_to_point, nearest_to_seg, report_hit};
use crate::geom::stl_sort::sort_by;
use crate::geom::vector2d::{ECOORD_MAX, V2};

#[derive(Clone, Copy)]
struct SegExtent {
    min_x: i32,
    max_x: i32,
    min_y: i32,
    max_y: i32,
    seg_idx: i32,
}

struct ShapeSpan {
    start: i32,
    arc: isize,
    bbox: Box2IMinMax,
}

impl LineChainBase for ShapeLineChain {
    fn get_point(&self, index: i32) -> V2 {
        self.cpoint(index)
    }

    fn get_segment(&self, index: i32) -> Seg {
        self.csegment(index)
    }

    fn get_point_count(&self) -> usize {
        self.point_count() as usize
    }

    fn get_segment_count(&self) -> usize {
        self.segment_count() as usize
    }

    fn is_closed_base(&self) -> bool {
        self.closed
    }

    fn get_cached_bbox(&self) -> Option<&Box2I> {
        Some(&self.bbox)
    }

    fn as_line_chain(&self) -> Option<&ShapeLineChain> {
        Some(self)
    }

    fn collide_point(&self, p: V2, clearance: i32, mut actual: Option<&mut i32>, mut location: Option<&mut V2>) -> bool {
        if self.closed && self.point_inside(p, clearance, false) {
            return report_hit(0, 0, p, actual, location);
        }
        let clearance_sq = Seg::square(clearance);
        let segments = (0..self.segment_count()).filter(|&i| !self.is_arc_segment(i as usize)).map(|i| self.segment(i));
        let (closest_dist_sq, nearest) = nearest_to_point(segments, p, clearance_sq, actual.is_none());
        if report_hit(closest_dist_sq, clearance_sq, nearest, actual.as_deref_mut(), location.as_deref_mut()) {
            return true;
        }
        for arc in &self.arcs {
            if arc.collide_point(p, clearance, actual.as_deref_mut(), location.as_deref_mut()) {
                return true;
            }
        }
        false
    }

    fn collide_seg(&self, seg: &Seg, clearance: i32, mut actual: Option<&mut i32>, mut location: Option<&mut V2>) -> bool {
        if self.closed && self.point_inside(seg.a, 0, false) {
            return report_hit(0, 0, seg.a, actual, location);
        }
        let clearance_sq = Seg::square(clearance);
        let segments = (0..self.segment_count()).filter(|&i| !self.is_arc_segment(i as usize)).map(|i| self.segment(i));
        let (closest_dist_sq, mut nearest) = nearest_to_seg(segments, seg, clearance_sq, actual.is_none(), location.is_some());
        if report_hit(closest_dist_sq, clearance_sq, nearest, actual.as_deref_mut(), location.as_deref_mut()) {
            return true;
        }
        let mut dist = i32::MAX;
        let mut closest_dist = (closest_dist_sq as f64).sqrt() as i64;
        let want_dist = actual.is_some() || location.is_some();
        for arc in &self.arcs {
            let mut pos = V2::ZERO;
            let hit = arc.collide_seg(
                seg,
                clearance,
                if want_dist { Some(&mut dist) } else { None },
                if location.is_some() { Some(&mut pos) } else { None },
            );
            if hit {
                if actual.is_none() {
                    return true;
                }
                if i64::from(dist) < closest_dist {
                    closest_dist = i64::from(dist);
                    nearest = pos;
                }
            }
        }
        if closest_dist == 0 || closest_dist < i64::from(clearance) {
            if let Some(l) = location {
                *l = nearest;
            }
            if let Some(a) = actual {
                *a = closest_dist as i32;
            }
            return true;
        }
        false
    }
}

impl ShapeLineChain {
    pub fn collide_point(&self, p: V2, clearance: i32, actual: Option<&mut i32>, location: Option<&mut V2>) -> bool {
        LineChainBase::collide_point(self, p, clearance, actual, location)
    }

    pub fn collide_seg(&self, seg: &Seg, clearance: i32, actual: Option<&mut i32>, location: Option<&mut V2>) -> bool {
        LineChainBase::collide_seg(self, seg, clearance, actual, location)
    }

    pub fn squared_distance(&self, p: V2, outline_only: bool) -> i64 {
        LineChainBase::squared_distance(self, p, outline_only)
    }

    pub fn point_inside(&self, p: V2, accuracy: i32, use_bbox_cache: bool) -> bool {
        LineChainBase::point_inside(self, p, accuracy, use_bbox_cache)
    }

    pub fn point_on_edge(&self, p: V2, accuracy: i32) -> bool {
        LineChainBase::point_on_edge(self, p, accuracy)
    }

    pub fn edge_containing_point(&self, p: V2, accuracy: i32) -> i32 {
        LineChainBase::edge_containing_point(self, p, accuracy)
    }

    pub fn distance(&self, p: V2, outline_only: bool) -> i32 {
        (self.squared_distance(p, outline_only) as f64).sqrt() as i32
    }

    pub fn closest_segments_fast(&self, other: &ShapeLineChain) -> Option<(V2, V2)> {
        let my_pts = &self.points;
        let other_pts = &other.points;
        const C_MAX_BOXES: usize = 100;
        const C_MIN_PTS_PER_BOX: usize = 20;
        let my_points_per_box = C_MIN_PTS_PER_BOX.max(my_pts.len() / C_MAX_BOXES + 1);
        let other_points_per_box = C_MIN_PTS_PER_BOX.max(other_pts.len() / C_MAX_BOXES + 1);
        let my_num_boxes = my_pts.len().div_ceil(my_points_per_box);
        let other_num_boxes = other_pts.len().div_ceil(other_points_per_box);

        #[derive(Clone, Copy, Default)]
        struct BoxInfo {
            bbox: Box2IMinMax,
            center: V2,
            radius: i32,
            valid: bool,
        }
        let build = |pts: &[V2], per_box: usize, num: usize| {
            let mut boxes = vec![BoxInfo::default(); num];
            for (i, &pt) in pts.iter().enumerate() {
                let b = &mut boxes[i / per_box];
                if b.valid {
                    b.bbox.merge(pt);
                } else {
                    b.bbox = Box2IMinMax::from_point(pt);
                    b.valid = true;
                }
            }
            for b in boxes.iter_mut() {
                b.center = b.bbox.center();
                b.radius = (b.bbox.diameter() / 2.0) as i32;
            }
            boxes
        };
        let my_boxes = build(my_pts, my_points_per_box, my_num_boxes);
        let other_boxes = build(other_pts, other_points_per_box, other_num_boxes);

        let mut pairs_to_test: Vec<(i64, usize, usize)> = Vec::new();
        for (ia, ca) in my_boxes.iter().enumerate() {
            for (ib, cb) in other_boxes.iter().enumerate() {
                if !ca.valid || !cb.valid {
                    continue;
                }
                let mut dist = (cb.center.to_v2l() - ca.center.to_v2l()).euclidean_norm();
                dist -= i64::from(ca.radius);
                dist -= i64::from(cb.radius);
                pairs_to_test.push((dist, ia, ib));
            }
        }
        sort_by(&mut pairs_to_test, |a, b| a.0 < b.0);
        const C_POLY_PAIRS_LIMIT: usize = 5;
        let mut total_closest_dist_sq = ECOORD_MAX;
        let mut result = (V2::ZERO, V2::ZERO);
        for pair in pairs_to_test.iter().take(C_POLY_PAIRS_LIMIT) {
            let my_start_id = pair.1 * my_points_per_box;
            let my_end_id = (my_start_id + my_points_per_box).min(my_pts.len());
            let my_prev_pt = my_pts[if my_start_id == 0 { my_pts.len() - 1 } else { my_start_id - 1 }];
            let other_start_id = pair.2 * other_points_per_box;
            let other_end_id = (other_start_id + other_points_per_box).min(other_pts.len());
            let other_prev_pt =
                other_pts[if other_start_id == 0 { other_pts.len() - 1 } else { other_start_id - 1 }];
            if let Some((pt_a, pt_b, dist_sq)) = ShapeLineChain::closest_segments(
                my_prev_pt,
                &my_pts[my_start_id..my_end_id],
                other_prev_pt,
                &other_pts[other_start_id..other_end_id],
            ) {
                if dist_sq < total_closest_dist_sq {
                    total_closest_dist_sq = dist_sq;
                    result = (pt_a, pt_b);
                }
            }
        }
        if total_closest_dist_sq != ECOORD_MAX { Some(result) } else { None }
    }

    pub fn closest_segments(
        my_prev_pt: V2,
        my_pts: &[V2],
        other_prev_pt: V2,
        other_pts: &[V2],
    ) -> Option<(V2, V2, i64)> {
        if my_pts.is_empty() || other_pts.is_empty() {
            return None;
        }
        let mut closest_dist_sq = ECOORD_MAX;
        let mut res = (V2::ZERO, V2::ZERO);
        let mut last_pt_a = my_prev_pt;
        for &pt_a in my_pts {
            let mut last_pt_b = other_prev_pt;
            for &pt_b in other_pts {
                let seg_a = Seg::new(last_pt_a, pt_a);
                let seg_b = Seg::new(last_pt_b, pt_b);
                let (nearest_a, nearest_b, dist_sq) = seg_a.nearest_points(&seg_b);
                if dist_sq < closest_dist_sq {
                    closest_dist_sq = dist_sq;
                    res = (nearest_a, nearest_b);
                }
                last_pt_b = pt_b;
            }
            last_pt_a = pt_a;
        }
        if closest_dist_sq != ECOORD_MAX { Some((res.0, res.1, closest_dist_sq)) } else { None }
    }

    pub fn split_at(&mut self, p: V2, exact: bool) -> i32 {
        let mut ii = -1;
        let mut min_dist = 2;
        let found_index = self.find(p, 0);
        if found_index >= 0 && exact {
            return found_index;
        }
        for s in 0..self.segment_count() {
            let seg = self.csegment(s);
            let dist = seg.distance(p);
            if dist < min_dist && seg.a != p && seg.b != p {
                min_dist = dist;
                if found_index < 0 || s < found_index {
                    ii = s;
                }
            }
        }
        if ii < 0 {
            ii = found_index;
        }
        if ii >= 0 {
            if self.get_point(ii) == p {
                return ii;
            }
            let new_index = ii as usize + 1;
            if self.is_arc_segment(ii as usize) {
                let ai = self.arc_index(ii as usize);
                self.points.insert(new_index, p);
                self.shapes.insert(new_index, (ai, SHAPE_IS_PT));
                self.split_arc(new_index as isize, true);
            } else {
                self.insert(new_index, p);
            }
            return new_index as i32;
        }
        -1
    }

    pub fn find(&self, p: V2, threshold: i32) -> i32 {
        for s in 0..self.point_count() {
            if threshold == 0 {
                if self.cpoint(s) == p {
                    return s;
                }
            } else if (self.cpoint(s) - p).euclidean_norm() <= threshold {
                return s;
            }
        }
        -1
    }

    pub fn find_segment(&self, p: V2, threshold: i32) -> i32 {
        for s in 0..self.segment_count() {
            if self.csegment(s).distance(p) <= threshold {
                return s;
            }
        }
        -1
    }

    fn segments_near<'s>(&'s self, seg: &Seg) -> impl Iterator<Item = Seg> + use<'s> {
        let pt_count = self.points.len() as i32;
        let (seg_min_x, seg_max_x) = (seg.a.x.min(seg.b.x), seg.a.x.max(seg.b.x));
        let (seg_min_y, seg_max_y) = (seg.a.y.min(seg.b.y), seg.a.y.max(seg.b.y));
        (0..self.segment_count()).filter_map(move |s| {
            let pt_a = self.points[s as usize];
            let pt_b = self.points[if s + 1 < pt_count { s as usize + 1 } else { 0 }];
            let apart = pt_a.x.max(pt_b.x) < seg_min_x
                || pt_a.x.min(pt_b.x) > seg_max_x
                || pt_a.y.max(pt_b.y) < seg_min_y
                || pt_a.y.min(pt_b.y) > seg_max_y;
            (!apart).then(|| Seg::with_index(pt_a, pt_b, s))
        })
    }

    pub fn intersect_seg(&self, seg: &Seg, ip: &mut Vec<Intersection>) -> usize {
        for near in self.segments_near(seg) {
            if let Some(p) = near.intersect(seg, false, false) {
                ip.push(Intersection {
                    p,
                    index_our: near.index,
                    index_their: -1,
                    is_corner_our: false,
                    is_corner_their: false,
                    valid: true,
                });
            }
        }
        let origin = seg.a.to_v2l();
        sort_by(ip, |a, b| {
            (origin - a.p.to_v2l()).squared_euclidean_norm() < (origin - b.p.to_v2l()).squared_euclidean_norm()
        });
        ip.len()
    }

    pub fn intersects_seg(&self, seg: &Seg) -> bool {
        self.segments_near(seg).any(|near| near.intersects(seg))
    }

    pub fn intersect_chain(
        &self,
        chain: &ShapeLineChain,
        ip: &mut Vec<Intersection>,
        exclude_colinear_and_touching: bool,
        chain_bbox: Option<&Box2I>,
    ) -> usize {
        let our_seg_count = self.segment_count();
        let their_seg_count = chain.segment_count();
        if our_seg_count == 0 || their_seg_count == 0 {
            return 0;
        }
        let bb_other = Box2IMinMax::from_box(&match chain_bbox {
            Some(b) => *b,
            None => chain.bbox(0),
        });
        let our_pt_count = self.points.len() as i32;
        let their_pt_count = chain.points.len() as i32;
        let their_pts = &chain.points;
        let mut their_segs = Vec::with_capacity(their_seg_count as usize);
        for i in 0..their_seg_count {
            let pa = their_pts[i as usize];
            let pb = their_pts[if i + 1 < their_pt_count { i as usize + 1 } else { 0 }];
            their_segs.push(Seg::with_index(pa, pb, i));
        }
        let extent = |(i, s): (usize, &Seg)| SegExtent {
            min_x: s.a.x.min(s.b.x),
            max_x: s.a.x.max(s.b.x),
            min_y: s.a.y.min(s.b.y),
            max_y: s.a.y.max(s.b.y),
            seg_idx: i as i32,
        };
        let ours = self.bbox(0);
        let near = |e: &SegExtent| e.max_x >= ours.left() && e.min_x <= ours.right() && e.max_y >= ours.top() && e.min_y <= ours.bottom();
        let mut sorted: Vec<SegExtent> = their_segs.iter().enumerate().map(extent).filter(near).collect();
        sorted.sort_unstable_by_key(|e| e.min_x);
        if sorted.windows(2).any(|pair| pair[0].min_x == pair[1].min_x) {
            sorted = their_segs.iter().enumerate().map(extent).collect();
            sort_by(&mut sorted, |a, b| a.min_x < b.min_x);
        }
        for s1 in 0..our_seg_count {
            let a1 = self.points[s1 as usize];
            let b1 = self.points[if s1 + 1 < our_pt_count { s1 as usize + 1 } else { 0 }];
            let our_min_x = a1.x.min(b1.x);
            let our_max_x = a1.x.max(b1.x);
            let our_min_y = a1.y.min(b1.y);
            let our_max_y = a1.y.max(b1.y);
            if our_max_x < bb_other.left
                || our_min_x > bb_other.right
                || our_max_y < bb_other.top
                || our_min_y > bb_other.bottom
            {
                continue;
            }
            let a = Seg::with_index(a1, b1, s1);
            let right_end = sorted.partition_point(|e| e.min_x <= our_max_x);
            for jt in &sorted[..right_end] {
                if jt.max_x < our_min_x || jt.max_y < our_min_y || jt.min_y > our_max_y {
                    continue;
                }
                let b = &their_segs[jt.seg_idx as usize];
                let mut is = Intersection {
                    p: V2::ZERO,
                    index_our: s1,
                    index_their: jt.seg_idx,
                    is_corner_our: false,
                    is_corner_their: false,
                    valid: true,
                };
                let p = a.intersect(b, false, false);
                if !exclude_colinear_and_touching && a.collinear(b) {
                    if a.contains(b.a) {
                        is.p = b.a;
                        is.is_corner_their = true;
                        ip.push(is);
                    }
                    if a.contains(b.b) {
                        is.p = b.b;
                        is.index_their += 1;
                        is.is_corner_their = true;
                        ip.push(is);
                    }
                    if b.contains(a.a) {
                        is.p = a.a;
                        is.is_corner_our = true;
                        ip.push(is);
                    }
                    if b.contains(a.b) {
                        is.p = a.b;
                        is.index_our += 1;
                        is.is_corner_our = true;
                        ip.push(is);
                    }
                } else if let Some(p) = p {
                    is.p = p;
                    is.is_corner_our = false;
                    is.is_corner_their = false;
                    if p == a.a {
                        is.is_corner_our = true;
                    }
                    if p == a.b {
                        is.is_corner_our = true;
                        is.index_our += 1;
                    }
                    if p == b.a {
                        is.is_corner_their = true;
                    }
                    if p == b.b {
                        is.is_corner_their = true;
                        is.index_their += 1;
                    }
                    ip.push(is);
                }
            }
        }
        ip.len()
    }

    pub fn intersects_chain(&self, chain: &ShapeLineChain) -> bool {
        let mut dummy = Vec::new();
        self.intersect_chain(chain, &mut dummy, false, None) != 0
    }

    pub fn path_length(&self, p: V2, index: i32) -> i32 {
        let mut sum: i32 = 0;
        for i in 0..self.segment_count() {
            let seg = self.csegment(i);
            let index_match = if index >= 0 {
                if index == self.segment_count() { i == self.segment_count() - 1 } else { i == index }
            } else {
                true
            };
            if index_match {
                sum = sum.wrapping_add((p - seg.a).euclidean_norm());
                return sum;
            }
            sum = sum.wrapping_add(seg.length());
        }
        -1
    }

    pub fn check_clearance(&self, p: V2, dist: i32) -> bool {
        if self.point_count() == 0 {
            return false;
        } else if self.point_count() == 1 {
            return self.points[0] == p;
        }
        for i in 0..self.segment_count() {
            let s = self.csegment(i);
            if s.a == p || s.b == p {
                return true;
            }
            if s.distance(p) <= dist {
                return true;
            }
        }
        false
    }

    pub fn self_intersecting(&self) -> Option<Intersection> {
        let seg_count = self.segment_count();
        let pt_count = self.points.len() as i32;
        let closed = self.closed;
        if seg_count < 2 {
            return None;
        }
        let end_idx = |i: i32| if i + 1 < pt_count { i + 1 } else { 0 };
        const RUN: usize = 8;
        let runs: Vec<Box2IMinMax> = (0..seg_count as usize)
            .step_by(RUN)
            .map(|first| {
                let mut run = Box2IMinMax::from_point(self.points[first]);
                (first..(first + RUN).min(seg_count as usize)).for_each(|i| run.merge(self.points[end_idx(i as i32) as usize]));
                run
            })
            .collect();
        for s1 in 0..seg_count {
            let a1 = self.points[s1 as usize];
            let b1 = self.points[end_idx(s1) as usize];
            let s1_min_x = a1.x.min(b1.x).wrapping_sub(2);
            let s1_max_x = a1.x.max(b1.x).wrapping_add(2);
            let s1_min_y = a1.y.min(b1.y).wrapping_sub(2);
            let s1_max_y = a1.y.max(b1.y).wrapping_add(2);
            let mut s2 = s1;
            while s2 + 1 < seg_count {
                s2 += 1;
                if s2 as usize % RUN == 0 {
                    let run = &runs[s2 as usize / RUN];
                    if s1_max_x < run.left || run.right < s1_min_x || s1_max_y < run.top || run.bottom < s1_min_y {
                        s2 += RUN as i32 - 1;
                        continue;
                    }
                }
                let a2 = self.points[s2 as usize];
                let b2 = self.points[end_idx(s2) as usize];
                let s2_min_x = a2.x.min(b2.x);
                let s2_max_x = a2.x.max(b2.x);
                if s1_max_x < s2_min_x || s2_max_x < s1_min_x {
                    continue;
                }
                let s2_min_y = a2.y.min(b2.y);
                let s2_max_y = a2.y.max(b2.y);
                if s1_max_y < s2_min_y || s2_max_y < s1_min_y {
                    continue;
                }
                let seg1 = Seg::with_index(a1, b1, s1);
                let mk = |p: V2| Intersection { index_our: s1, index_their: s2, p, ..Intersection::default() };
                if s1 + 1 != s2 && seg1.contains(a2) {
                    return Some(mk(a2));
                } else if seg1.contains(b2) && !(closed && s1 == 0 && s2 == seg_count - 1) {
                    return Some(mk(b2));
                } else if let Some(p) = seg1.intersect(&Seg::with_index(a2, b2, s2), true, false) {
                    return Some(mk(p));
                }
            }
        }
        None
    }

    fn intersect_shapes(&self, k1: &ShapeSpan, k2: &ShapeSpan) -> Option<Intersection> {
        if !k1.bbox.intersects(&k2.bbox) {
            return None;
        }
        let points_close = |p1: V2, p2: V2| (p1.to_v2d() - p2.to_v2d()).squared_euclidean_norm() <= 2.0;
        let collide_arc_seg = |arc: &ShapeArc, seg: &Seg, location: &mut V2| {
            let circle = Circle::new(arc.center(), arc.radius() as i32);
            for candidate in circle.intersect_seg(seg) {
                if arc.p1() == seg.a && points_close(candidate, seg.a) {
                    continue;
                }
                if seg.b == arc.p0() && points_close(candidate, seg.b) {
                    continue;
                }
                if arc.collide_point(candidate, 0, None, Some(location)) {
                    return true;
                }
            }
            false
        };
        let collide_arc_arc = |arc1: &ShapeArc, arc2: &ShapeArc, location: &mut V2| {
            let mut candidates = Vec::new();
            arc1.intersect_arc(arc2, &mut candidates);
            for candidate in candidates {
                if arc1.p1() == arc2.p0() && points_close(candidate, arc1.p1()) {
                    continue;
                }
                if arc2.p1() == arc1.p0() && points_close(candidate, arc2.p1()) {
                    continue;
                }
                *location = candidate;
                return true;
            }
            false
        };
        let collide_seg_seg = |s1: i32, s2: i32, location: &mut V2| {
            let seg1 = self.csegment(s1);
            let seg2 = self.csegment(s2);
            let (s2a, s2b) = (seg2.a, seg2.b);
            let hit = if s1 + 1 != s2 && seg1.contains(s2a) {
                Some(s2a)
            } else if seg1.contains(s2b) && !(self.closed && s1 == 0 && s2 == self.segment_count() - 1) {
                Some(s2b)
            } else {
                seg1.intersect(&seg2, true, false)
            };
            if let Some(p) = hit {
                *location = p;
            }
            hit.is_some()
        };
        let mut loc = V2::ZERO;
        let hit = match (k1.arc == -1, k2.arc == -1) {
            (true, true) => collide_seg_seg(k1.start, k2.start, &mut loc),
            (false, true) => collide_arc_seg(self.arc(k1.arc as usize), &self.csegment(k2.start), &mut loc),
            (true, false) => collide_arc_seg(self.arc(k2.arc as usize), &self.csegment(k1.start), &mut loc),
            (false, false) => collide_arc_arc(self.arc(k1.arc as usize), self.arc(k2.arc as usize), &mut loc),
        };
        hit.then(|| Intersection { index_our: k1.start, index_their: k2.start, p: loc, ..Intersection::default() })
    }

    fn shape_spans(&self) -> Vec<ShapeSpan> {
        let mut spans = Vec::new();
        let mut si = 0;
        while si != -1 {
            let arc = self.arc_index(si as usize);
            let bbox = if arc == -1 {
                Box2IMinMax::from_seg(&self.csegment(si))
            } else {
                Box2IMinMax::from_arc(self.arc(arc as usize))
            };
            spans.push(ShapeSpan { start: si, arc, bbox });
            si = self.next_shape(si);
        }
        spans
    }

    pub fn self_intersecting_with_arcs(&self) -> Option<Intersection> {
        const RUN: usize = 32;
        let spans = self.shape_spans();
        let runs: Vec<Box2IMinMax> = spans
            .chunks(RUN)
            .map(|run| {
                let mut bbox = run[0].bbox;
                for span in run {
                    bbox.merge(V2::new(span.bbox.left, span.bbox.top));
                    bbox.merge(V2::new(span.bbox.right, span.bbox.bottom));
                }
                bbox
            })
            .collect();
        spans.iter().enumerate().find_map(|(index, k1)| {
            let near = |k2: &ShapeSpan| self.intersect_shapes(k1, k2);
            let next_run = (index + 1).next_multiple_of(RUN).min(spans.len());
            spans[index + 1..next_run].iter().find_map(near).or_else(|| {
                (next_run / RUN..runs.len())
                    .filter(|&run| next_run < spans.len() && k1.bbox.intersects(&runs[run]))
                    .find_map(|run| spans[run * RUN..((run + 1) * RUN).min(spans.len())].iter().find_map(near))
            })
        })
    }

    pub fn arc_intersects_rest(&self, arc: usize) -> bool {
        let spans = self.shape_spans();
        let Some(own) = spans.iter().position(|span| span.arc == arc as isize) else { return self.self_intersecting_with_arcs().is_some() };
        spans[..own].iter().any(|span| self.intersect_shapes(span, &spans[own]).is_some())
            || spans[own + 1..].iter().any(|span| self.intersect_shapes(&spans[own], span).is_some())
    }

    pub fn nearest_point(&self, p: V2, allow_internal_shape_points: bool) -> V2 {
        if self.point_count() == 0 {
            return V2::ZERO;
        }
        let mut min_d = i32::MAX;
        let mut nearest = 0;
        for i in 0..self.segment_count() {
            let d = self.csegment(i).distance(p);
            if d < min_d {
                min_d = d;
                nearest = i;
            }
        }
        if !allow_internal_shape_points
            && nearest > 0
            && nearest < self.point_count()
            && self.is_arc_segment(nearest as usize)
        {
            let pt_to_seg_start = self.csegment(nearest).a - p;
            let pt_to_seg_end = self.csegment(nearest).b - p;
            if pt_to_seg_start.euclidean_norm() > pt_to_seg_end.euclidean_norm() {
                nearest += 1;
            }
            if self.is_arc_start(nearest as usize) || self.is_arc_end(nearest as usize) {
                return self.points[nearest as usize];
            }
            let nearest_arc = self.arc(self.arc_index(nearest as usize) as usize);
            let pt_to_arc_start = nearest_arc.p0() - p;
            let pt_to_arc_end = nearest_arc.p1() - p;
            if pt_to_arc_start.euclidean_norm() > pt_to_arc_end.euclidean_norm() {
                return nearest_arc.p1();
            }
            return nearest_arc.p0();
        }
        self.csegment(nearest).nearest_point(p)
    }

    pub fn nearest_point_seg(&self, seg: &Seg, dist: &mut i32) -> V2 {
        if self.point_count() == 0 {
            return V2::ZERO;
        }
        let mut nearest = 0;
        *dist = i32::MAX;
        for i in 0..self.point_count() {
            let d = seg.line_distance(self.cpoint(i), false);
            if d < *dist {
                *dist = d;
                nearest = i;
            }
        }
        self.cpoint(nearest)
    }

    pub fn nearest_segment(&self, p: V2) -> i32 {
        let mut min_d = i32::MAX;
        let mut nearest = 0;
        for i in 0..self.segment_count() {
            let d = self.csegment(i).distance(p);
            if d < min_d {
                min_d = d;
                nearest = i;
            }
        }
        nearest
    }

    pub fn format(&self) -> String {
        let pts: Vec<String> = self.points.iter().map(|p| format!("VECTOR2I( {}, {})", p.x, p.y)).collect();
        format!("SHAPE_LINE_CHAIN( {{ {}}}, {} );", pts.join(", "), if self.closed { "true" } else { "false" })
    }

    pub fn compare_geometry(&self, other: &ShapeLineChain, cyclical_compare: bool, epsilon: i32) -> bool {
        let mut a = self.clone();
        let mut b = other.clone();
        a.simplify(0);
        b.simplify(0);
        if a.points.len() != b.points.len() {
            return false;
        }
        let close = |p: V2, q: V2| (p.x - q.x).abs() <= epsilon && (p.y - q.y).abs() <= epsilon;
        if cyclical_compare {
            let centroid = |pts: &[V2]| {
                let (mut sx, mut sy) = (0.0, 0.0);
                for p in pts {
                    sx += f64::from(p.x);
                    sy += f64::from(p.y);
                }
                (sx / pts.len() as f64, sy / pts.len() as f64)
            };
            let mut a_verts = a.points.clone();
            let mut b_verts = b.points.clone();
            let a_c = centroid(&a_verts);
            let b_c = centroid(&b_verts);
            let angle = |c: (f64, f64), p: &V2| (f64::from(p.y) - c.1).atan2(f64::from(p.x) - c.0);
            sort_by(&mut a_verts, |p1, p2| angle(a_c, p1) < angle(a_c, p2));
            sort_by(&mut b_verts, |p1, p2| angle(b_c, p1) < angle(b_c, p2));
            return a_verts.iter().zip(&b_verts).all(|(p, q)| close(*p, *q));
        }
        (0..a.point_count()).all(|i| close(a.cpoint(i), b.cpoint(i)))
    }

    pub fn parse(&mut self, stream: &str) -> bool {
        let mut it = stream.split_whitespace();
        let size = stream.len();
        self.points.clear();
        let mut next = || it.next();
        let Some(n_pts) = next().and_then(|t| t.parse::<usize>().ok()) else {
            return false;
        };
        if n_pts > size {
            return false;
        }
        self.closed = next().and_then(|t| t.parse::<i32>().ok()).unwrap_or(0) != 0;
        let Some(n_arcs) = next().and_then(|t| t.parse::<usize>().ok()) else {
            return false;
        };
        if n_arcs > size {
            return false;
        }
        let num = |n: Option<&str>| n.and_then(|t| t.parse::<f64>().ok()).unwrap_or(0.0);
        for _ in 0..n_pts {
            let x = num(next()) as i32;
            let y = num(next()) as i32;
            let ind = num(next()) as isize;
            self.points.push(V2::new(x, y));
            self.shapes.push((ind, SHAPE_IS_PT));
        }
        for _ in 0..n_arcs {
            let pc = V2::new(num(next()) as i32, num(next()) as i32);
            let p0 = V2::new(num(next()) as i32, num(next()) as i32);
            let angle = num(next());
            self.arcs.push(ShapeArc::from_center(pc, p0, EdaAngle::degrees(angle), 0));
        }
        true
    }

    pub fn point_along(&self, path_length: i32) -> V2 {
        let mut total: i32 = 0;
        if path_length == 0 {
            return self.cpoint(0);
        }
        for i in 0..self.segment_count() {
            let s = self.csegment(i);
            let l = s.length();
            if total.wrapping_add(l) >= path_length {
                let d = s.b - s.a;
                return s.a + d.resize(path_length - total);
            }
            total = total.wrapping_add(l);
        }
        self.clast_point()
    }

    pub fn area(&self, absolute: bool) -> f64 {
        if !self.closed {
            return 0.0;
        }
        let mut area = 0.0;
        let size = self.points.len();
        let mut j = size.wrapping_sub(1);
        for i in 0..size {
            area += (f64::from(self.points[j].x) + f64::from(self.points[i].x))
                * (f64::from(self.points[j].y) - f64::from(self.points[i].y));
            j = i;
        }
        if absolute { (area * 0.5).abs() } else { -area * 0.5 }
    }
}
