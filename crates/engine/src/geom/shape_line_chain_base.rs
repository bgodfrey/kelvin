// Port of KiCad 10.0.8 libs/kimath/include/geometry/shape.h (SHAPE_LINE_CHAIN_BASE)
// and its methods in libs/kimath/src/geometry/shape_line_chain.cpp.

use super::box2::Box2I;
use super::seg::{Ecoord, Seg};
use super::shape_line_chain::ShapeLineChain;
use super::util::rescale;
use super::vector2d::{ECOORD_MAX, V2};

pub(super) fn nearest_to_point(segments: impl Iterator<Item = Seg>, p: V2, clearance_sq: Ecoord, any_hit: bool) -> (Ecoord, V2) {
    let (mut closest_dist_sq, mut nearest) = (ECOORD_MAX, V2::ZERO);
    for s in segments {
        let pn = s.nearest_point(p);
        let dist_sq = (pn - p).squared_euclidean_norm();
        if dist_sq < closest_dist_sq {
            nearest = pn;
            closest_dist_sq = dist_sq;
            if closest_dist_sq == 0 || (closest_dist_sq < clearance_sq && any_hit) {
                break;
            }
        }
    }
    (closest_dist_sq, nearest)
}

pub(super) fn nearest_to_seg(
    segments: impl Iterator<Item = Seg>,
    seg: &Seg,
    clearance_sq: Ecoord,
    any_hit: bool,
    want_location: bool,
) -> (Ecoord, V2) {
    let (mut closest_dist_sq, mut nearest) = (ECOORD_MAX, V2::ZERO);
    for s in segments {
        let dist_sq = s.squared_distance_seg(seg);
        if dist_sq < closest_dist_sq {
            if want_location {
                nearest = s.nearest_point_seg(seg);
            }
            closest_dist_sq = dist_sq;
            if closest_dist_sq == 0 || (closest_dist_sq < clearance_sq && any_hit) {
                break;
            }
        }
    }
    (closest_dist_sq, nearest)
}

pub(super) fn report_hit(dist_sq: Ecoord, clearance_sq: Ecoord, at: V2, actual: Option<&mut i32>, location: Option<&mut V2>) -> bool {
    if dist_sq != 0 && dist_sq >= clearance_sq {
        return false;
    }
    if let Some(l) = location {
        *l = at;
    }
    if let Some(a) = actual {
        *a = (dist_sq as f64).sqrt() as i32;
    }
    true
}

pub trait LineChainBase {
    fn get_point(&self, index: i32) -> V2;
    fn get_segment(&self, index: i32) -> Seg;
    fn get_point_count(&self) -> usize;
    fn get_segment_count(&self) -> usize;
    fn is_closed_base(&self) -> bool;

    fn get_cached_bbox(&self) -> Option<&Box2I> {
        None
    }

    fn as_line_chain(&self) -> Option<&ShapeLineChain> {
        None
    }

    fn collide_point(&self, p: V2, clearance: i32, actual: Option<&mut i32>, location: Option<&mut V2>) -> bool {
        if self.is_closed_base() && self.point_inside(p, clearance, false) {
            return report_hit(0, 0, p, actual, location);
        }
        let clearance_sq = Seg::square(clearance);
        let segments = (0..self.get_segment_count()).map(|i| self.get_segment(i as i32));
        let (closest_dist_sq, nearest) = nearest_to_point(segments, p, clearance_sq, actual.is_none());
        report_hit(closest_dist_sq, clearance_sq, nearest, actual, location)
    }

    fn collide_seg(&self, seg: &Seg, clearance: i32, actual: Option<&mut i32>, location: Option<&mut V2>) -> bool {
        if self.is_closed_base() && self.point_inside(seg.a, 0, false) {
            return report_hit(0, 0, seg.a, actual, location);
        }
        let clearance_sq = Seg::square(clearance);
        let segments = (0..self.get_segment_count()).map(|i| self.get_segment(i as i32));
        let (closest_dist_sq, nearest) = nearest_to_seg(segments, seg, clearance_sq, actual.is_none(), location.is_some());
        report_hit(closest_dist_sq, clearance_sq, nearest, actual, location)
    }

    fn squared_distance(&self, p: V2, outline_only: bool) -> Ecoord {
        let mut d = ECOORD_MAX;
        if self.is_closed_base() && self.point_inside(p, 0, false) && !outline_only {
            return 0;
        }
        for s in 0..self.get_segment_count() {
            d = d.min(self.get_segment(s as i32).squared_distance(p));
        }
        d
    }

    fn point_inside(&self, pt: V2, accuracy: i32, use_bbox_cache: bool) -> bool {
        if use_bbox_cache {
            if let Some(b) = self.get_cached_bbox() {
                if !b.contains(pt) {
                    return false;
                }
            }
        }
        if !self.is_closed_base() || self.get_point_count() < 3 {
            return false;
        }
        let point_count = self.get_point_count() as i32;
        let mut inside = false;
        let mut i = 0;
        while i < point_count {
            let p1 = self.get_point(i);
            i += 1;
            let p2 = self.get_point(if i == point_count { 0 } else { i });
            if (p1.y >= pt.y) == (p2.y >= pt.y) {
                continue;
            }
            let diff = p2 - p1;
            if pt.x.wrapping_sub(p1.x) < rescale(diff.x, pt.y.wrapping_sub(p1.y), diff.y) {
                inside = !inside;
            }
        }
        if accuracy <= 1 { inside } else { inside || self.point_on_edge(pt, accuracy) }
    }

    fn point_on_edge(&self, pt: V2, accuracy: i32) -> bool {
        self.edge_containing_point(pt, accuracy) >= 0
    }

    fn edge_containing_point(&self, pt: V2, accuracy: i32) -> i32 {
        let threshold = accuracy + 1;
        let threshold_sq = i64::from(threshold) * i64::from(threshold);
        let point_count = self.get_point_count();
        if point_count == 0 {
            return -1;
        } else if point_count == 1 {
            let dist_sq = self.get_point(0).squared_distance(pt);
            return if dist_sq <= threshold_sq { 0 } else { -1 };
        }
        let away = |p: i32, a: i32, b: i32| i64::from(p) + i64::from(threshold) + 1 < i64::from(a.min(b)) || i64::from(p) - i64::from(threshold) - 1 > i64::from(a.max(b));
        for i in 0..self.get_segment_count() {
            let s = self.get_segment(i as i32);
            if away(pt.x, s.a.x, s.b.x) || away(pt.y, s.a.y, s.b.y) {
                continue;
            }
            if s.a == pt || s.b == pt {
                return i as i32;
            }
            if s.squared_distance(pt) <= threshold_sq {
                return i as i32;
            }
        }
        -1
    }
}
