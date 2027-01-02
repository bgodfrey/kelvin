// Port of KiCad 10.0.8 and 11.0.0-rc1 libs/kimath/src/geometry/shape_arc.cpp.

use super::box2::Box2I;
use super::circle::Circle;
use super::convert_basic_shapes_to_polygon::transform_arc_to_polygon;
use super::eda_angle::{ANGLE_0, ANGLE_90, ANGLE_360, EdaAngle};
use super::geometry_utils::{circle_to_end_segment_delta_radius, get_arc_to_segment_count};
use super::seg::Seg;
use super::shape::{ARC_HIGH_DEF, ErrorLoc, FlipDirection};
use super::shape_circle::ShapeCircle;
use super::shape_line_chain::ShapeLineChain;
use super::shape_nearest_points::keep_nearest;
use super::shape_poly_set::ShapePolySet;
use super::trigo::{calc_arc_center, calc_arc_center_angle, rotate_point_around, rotate_point_d_around};
use super::util::ki_round;
use super::vector2d::V2;

#[derive(Debug, Clone, Default)]
pub struct ShapeArc {
    start: V2,
    mid: V2,
    end: V2,
    width: i32,
    bbox: Box2I,
    center: V2,
    radius: f64,
    kicad11: bool,
}

impl PartialEq for ShapeArc {
    fn eq(&self, o: &ShapeArc) -> bool {
        o.start == self.start && o.end == self.end && o.mid == self.mid && o.width == self.width && o.kicad11 == self.kicad11
    }
}

const HALF_INT_MAX: f64 = i32::MAX as f64 / 2.0;

impl ShapeArc {
    pub fn from_center(arc_center: V2, arc_start_point: V2, center_angle: EdaAngle, width: i32) -> ShapeArc {
        let mut mid = arc_start_point.to_v2d();
        let mut end = arc_start_point.to_v2d();
        let center = arc_center.to_v2d();
        rotate_point_d_around(&mut mid, center, -center_angle / 2.0);
        rotate_point_d_around(&mut end, center, -center_angle);
        let mut a = ShapeArc {
            start: arc_start_point,
            mid: mid.round(),
            end: end.round(),
            width,
            ..ShapeArc::default()
        };
        a.update_values();
        a
    }

    pub fn new(start: V2, mid: V2, end: V2, width: i32) -> ShapeArc {
        Self::from_points(start, mid, end, width, false)
    }

    pub(crate) fn from_points(start: V2, mid: V2, end: V2, width: i32, kicad11: bool) -> ShapeArc {
        let mut a = ShapeArc { start, mid, end, width, kicad11, ..ShapeArc::default() };
        a.update_values();
        a
    }

    pub fn from_segments(segment_a: &Seg, segment_b: &Seg, radius: i32, width: i32) -> ShapeArc {
        let mut a = ShapeArc { width, ..ShapeArc::default() };
        let p = segment_a.intersect(segment_b, true, true);
        match p {
            Some(p) if segment_a.length() != 0 && segment_b.length() != 0 => {
                let mut p_to_a = segment_a.b - p;
                let mut p_to_b = segment_b.b - p;
                if p_to_a.euclidean_norm() == 0 {
                    p_to_a = segment_a.a - p;
                }
                if p_to_b.euclidean_norm() == 0 {
                    p_to_b = segment_b.a - p;
                }
                let p_to_a_angle = EdaAngle::from_vector(p_to_a);
                let p_to_b_angle = EdaAngle::from_vector(p_to_b);
                let alpha = (p_to_a_angle - p_to_b_angle).normalized180();
                let dist_pc = f64::from(radius) / (alpha.as_radians() / 2.0).sin().abs();
                let ang_pc = p_to_a_angle - alpha / 2.0;
                let arc_center = V2::new(
                    p.x.wrapping_add(ki_round(dist_pc * ang_pc.cos())),
                    p.y.wrapping_add(ki_round(dist_pc * ang_pc.sin())),
                );
                a.start = segment_a.line_project(arc_center);
                a.end = segment_b.line_project(arc_center);
                let start_angle = EdaAngle::from_vector(a.start - arc_center);
                let end_angle = EdaAngle::from_vector(a.end - arc_center);
                let mid_point_rot_angle = (start_angle - end_angle).normalized180() / 2.0;
                a.mid = a.start;
                rotate_point_around(&mut a.mid, arc_center, mid_point_rot_angle);
            }
            _ => {
                a.start = segment_a.a;
                a.end = segment_a.b;
                a.mid = a.start;
                rotate_point_around(&mut a.mid, segment_a.center(), ANGLE_90);
            }
        }
        a.update_values();
        a
    }

    pub fn with_width(other: &ShapeArc, width: i32) -> ShapeArc {
        ShapeArc { width, ..other.clone() }
    }

    pub fn construct_from_start_end_angle(&mut self, start: V2, end: V2, angle: EdaAngle, width: f64) -> &mut ShapeArc {
        self.start = start;
        self.mid = start;
        self.end = end;
        self.width = width as i32;
        let center = calc_arc_center_angle(start.to_v2d(), end.to_v2d(), angle).to_v2();
        rotate_point_around(&mut self.mid, center, -angle / 2.0);
        self.update_values();
        self
    }

    pub fn construct_from_start_end_center(
        &mut self,
        start: V2,
        end: V2,
        center: V2,
        clockwise: bool,
        _width: f64,
    ) -> &mut ShapeArc {
        let start_angle = EdaAngle::from_vector(start - center).normalized();
        let end_angle = EdaAngle::from_vector(end - center).normalized();
        let angle = end_angle - start_angle;
        let angle = if clockwise { angle.normalized() - ANGLE_360 } else { angle.normalized() };
        self.start = start;
        self.end = end;
        self.mid = start;
        rotate_point_around(&mut self.mid, center, -angle / 2.0);
        self.update_values();
        self
    }

    pub fn p0(&self) -> V2 {
        self.start
    }

    pub fn p1(&self) -> V2 {
        self.end
    }

    pub fn arc_mid(&self) -> V2 {
        self.mid
    }

    pub fn center(&self) -> V2 {
        self.center
    }

    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn set_width(&mut self, width: i32) {
        self.width = width;
    }

    pub fn radius(&self) -> f64 {
        self.radius
    }

    pub fn chord(&self) -> Seg {
        Seg::new(self.start, self.end)
    }

    pub fn is_ccw(&self) -> bool {
        let mid = self.mid.to_v2l();
        let v1 = self.end.to_v2l() - mid;
        let v2 = self.start.to_v2l() - mid;
        v1.cross(v2) > 0
    }

    pub fn is_clockwise(&self) -> bool {
        !self.is_ccw()
    }

    pub fn is_effective_line(&self) -> bool {
        let v1 = Seg::new(self.start, self.mid);
        let v2 = Seg::new(self.mid, self.end);
        v1.approx_collinear(&v2, 1) && (v1.b - v1.a).dot(v2.b - v2.a) > 0
    }

    pub fn collide_seg(&self, seg: &Seg, clearance: i32, actual: Option<&mut i32>, location: Option<&mut V2>) -> bool {
        let mut actual = actual;
        let mut location = location;
        let center = self.center();
        let radius = (center - self.start).to_v2d().euclidean_norm();
        if radius >= HALF_INT_MAX {
            let arc_seg1 = Seg::new(self.start, self.mid);
            let arc_seg2 = Seg::new(self.mid, self.end);
            let candidate_pts = [
                seg.nearest_point(self.start),
                seg.nearest_point(self.mid),
                seg.nearest_point(self.end),
                arc_seg1.nearest_point(seg.a),
                arc_seg1.nearest_point(seg.b),
                arc_seg2.nearest_point(seg.a),
                arc_seg2.nearest_point(seg.b),
                seg.a,
                seg.b,
            ];
            return self.collide_candidates(&candidate_pts, clearance, &mut actual, &mut location);
        }
        let circle = ShapeCircle::new(center, radius as i32);
        let clearance_sq = Seg::square(clearance);
        if (!self.kicad11 || self.width == 0) && self.central_angle().as_degrees() > 180.0
            && (self.start - self.end).squared_euclidean_norm() < clearance_sq
        {
            let a_dist_sq = (seg.a - center).squared_euclidean_norm();
            let b_dist_sq = (seg.b - center).squared_euclidean_norm();
            let radius_sq = Seg::square((radius - f64::from(clearance)) as i32);
            if a_dist_sq < radius_sq && b_dist_sq < radius_sq {
                return false;
            }
            return circle.collide_seg(seg, clearance, actual, location);
        }
        let mut candidate_pts = circle.circle().intersect_seg(seg);
        candidate_pts.push(seg.nearest_point(center));
        candidate_pts.push(seg.nearest_point(self.start));
        candidate_pts.push(seg.nearest_point(self.end));
        candidate_pts.push(seg.a);
        candidate_pts.push(seg.b);
        self.collide_candidates(&candidate_pts, clearance, &mut actual, &mut location)
    }

    fn collide_candidates(
        &self,
        candidates: &[V2],
        clearance: i32,
        actual: &mut Option<&mut i32>,
        location: &mut Option<&mut V2>,
    ) -> bool {
        if self.kicad11 {
            let mut closest = i32::MAX;
            let mut nearest = V2::ZERO;
            for &candidate in candidates {
                let mut distance = 0;
                let mut at = V2::ZERO;
                if self.collide_point(candidate, clearance, Some(&mut distance), Some(&mut at)) && distance < closest {
                    closest = distance;
                    nearest = at;
                    if closest == 0 || actual.is_none() { break; }
                }
            }
            if closest == i32::MAX { return false; }
            if let Some(out) = actual { **out = closest; }
            if let Some(out) = location { **out = nearest; }
            return true;
        }
        let mut any_collides = false;
        for &candidate in candidates {
            let collides =
                self.collide_point(candidate, clearance, actual.as_deref_mut(), location.as_deref_mut());
            any_collides |= collides;
            if collides && actual.as_deref().is_none_or(|a| *a == 0) {
                return true;
            }
        }
        any_collides
    }

    pub fn intersect_line(&self, seg: &Seg, ips: &mut Vec<V2>) -> usize {
        if seg.a == seg.b {
            return 0;
        }
        if self.radius() >= HALF_INT_MAX {
            return 0;
        }
        let circ = Circle::new(self.center(), self.radius() as i32);
        let original_size = ips.len();
        for intersection in circ.intersect_line(seg) {
            if self.slice_contains_point(intersection) {
                ips.push(intersection);
            }
        }
        ips.len() - original_size
    }

    pub fn intersect_circle(&self, circle: &Circle, ips: &mut Vec<V2>) -> usize {
        if self.radius() >= HALF_INT_MAX {
            return 0;
        }
        let thiscirc = Circle::new(self.center(), self.radius() as i32);
        let original_size = ips.len();
        for intersection in thiscirc.intersect(circle) {
            if self.slice_contains_point(intersection) {
                ips.push(intersection);
            }
        }
        ips.len() - original_size
    }

    pub fn intersect_arc(&self, arc: &ShapeArc, ips: &mut Vec<V2>) -> usize {
        if self.radius() >= HALF_INT_MAX || arc.radius() >= HALF_INT_MAX {
            return 0;
        }
        let thiscirc = Circle::new(self.center(), self.radius() as i32);
        let othercirc = Circle::new(arc.center(), arc.radius() as i32);
        let original_size = ips.len();
        for intersection in thiscirc.intersect(&othercirc) {
            if self.slice_contains_point(intersection) && arc.slice_contains_point(intersection) {
                ips.push(intersection);
            }
        }
        ips.len() - original_size
    }

    fn update_values(&mut self) {
        self.center = if self.kicad11 {
            super::trigo::arc_center_11(self.start, self.mid, self.end)
        } else {
            calc_arc_center(self.start, self.mid, self.end)
        };
        self.radius = (self.start.to_v2d() - self.center.to_v2d()).squared_euclidean_norm().sqrt();
        let mut points = vec![self.start, self.mid, self.end];
        let mut start_angle = self.start_angle();
        let mut end_angle = start_angle + self.central_angle();
        if start_angle > end_angle {
            std::mem::swap(&mut start_angle, &mut end_angle);
        }
        let quad_angle_start = (start_angle.as_degrees() / 90.0).ceil() as i32;
        let quad_angle_end = (end_angle.as_degrees() / 90.0).floor() as i32;
        if self.radius < HALF_INT_MAX {
            let radius = ki_round(self.radius);
            for quad_angle in quad_angle_start..=quad_angle_end {
                let offset = match quad_angle % 4 {
                    0 => V2::new(radius, 0),
                    1 | -3 => V2::new(0, radius),
                    2 | -2 => V2::new(-radius, 0),
                    3 | -1 => V2::new(0, -radius),
                    _ => unreachable!(),
                };
                points.push(self.center + offset);
            }
        }
        self.bbox.compute(&points);
    }

    pub fn bbox(&self, clearance: i32) -> Box2I {
        let mut bbox = self.bbox;
        if self.width != 0 {
            bbox.inflate_by(ki_round(f64::from(self.width) / 2.0) + 1);
        }
        if clearance != 0 {
            bbox.inflate_by(clearance);
        }
        bbox
    }

    pub fn nearest_point(&self, p: V2) -> V2 {
        const EPSILON: i64 = 8;
        let full_circle = Circle::new(self.center(), self.radius() as i32);
        let nearest_pt = full_circle.nearest_point(p);
        if (nearest_pt - self.start).squared_euclidean_norm() <= EPSILON {
            return self.start;
        }
        if (nearest_pt - self.end).squared_euclidean_norm() <= EPSILON {
            return self.end;
        }
        if self.slice_contains_point(nearest_pt) {
            return nearest_pt;
        }
        if (p - self.start).squared_euclidean_norm() <= (p - self.end).squared_euclidean_norm() {
            self.start
        } else {
            self.end
        }
    }

    fn nearest_from_stroke(&self, mut pt_a: V2, pt_b: V2, dist_sq: i64) -> (V2, V2, i64) {
        pt_a += (pt_b - pt_a).resize(self.width() / 2);
        let within = dist_sq < Seg::square(self.width() / 2);
        (pt_a, pt_b, if within { 0 } else { pt_a.squared_distance(pt_b) })
    }

    pub fn nearest_points_circle(&self, circle: &ShapeCircle) -> (V2, V2, i64) {
        if self.center() == circle.center() && self.radius() == f64::from(circle.radius()) {
            return (self.p0(), self.p0(), 0);
        }
        let mut dist_sq = i64::MAX;
        let (mut pt_a, mut pt_b) = (V2::ZERO, V2::ZERO);
        let circle1 = Circle::new(self.center(), self.radius() as i32);
        let circle2 = circle.circle();
        for pt in circle1.intersect(&circle2) {
            if self.slice_contains_point(pt) {
                return (pt, pt, 0);
            }
        }
        for pt in [self.start, self.end, circle1.nearest_point(circle.center())] {
            if self.slice_contains_point(pt) {
                let nearest_pt2 = circle2.nearest_point(pt);
                keep_nearest(&mut dist_sq, pt, nearest_pt2, pt.squared_distance(nearest_pt2), &mut pt_a, &mut pt_b);
            }
        }
        self.nearest_from_stroke(pt_a, pt_b, dist_sq)
    }

    pub fn nearest_points_seg(&self, seg: &Seg) -> (V2, V2, i64) {
        let mut dist_sq = i64::MAX;
        let (mut pt_a, mut pt_b) = (V2::ZERO, V2::ZERO);
        let circle = Circle::new(self.center(), self.radius() as i32);
        for pt in circle.intersect_seg(seg) {
            if self.slice_contains_point(pt) {
                return (pt, pt, 0);
            }
        }
        for pt in [seg.a, seg.b] {
            if self.slice_contains_point(pt) {
                let nearest_pt = circle.nearest_point(pt);
                keep_nearest(&mut dist_sq, nearest_pt, pt, pt.squared_distance(nearest_pt), &mut pt_a, &mut pt_b);
            }
        }
        for pt in [self.start, self.end] {
            let nearest_pt = seg.nearest_point(pt);
            keep_nearest(&mut dist_sq, pt, nearest_pt, pt.squared_distance(nearest_pt), &mut pt_a, &mut pt_b);
        }
        let seg_nearest_pt = seg.nearest_point(self.center());
        if self.slice_contains_point(seg_nearest_pt) {
            let circle_nearest_pt = circle.nearest_point(seg_nearest_pt);
            let (a, b) = if self.kicad11 { (circle_nearest_pt, seg_nearest_pt) } else { (seg_nearest_pt, circle_nearest_pt) };
            keep_nearest(&mut dist_sq, a, b, a.squared_distance(b), &mut pt_a, &mut pt_b);
        }
        if self.kicad11 && dist_sq < Seg::square(self.width() / 2) {
            return (pt_b, pt_b, 0);
        }
        self.nearest_from_stroke(pt_a, pt_b, dist_sq)
    }

    pub fn nearest_points_arc(&self, arc: &ShapeArc) -> (V2, V2, i64) {
        let mut pt_a = V2::ZERO;
        let mut pt_b = V2::ZERO;
        let mut dist_sq = i64::MAX;
        let adjust_for_arc_widths = |pt_a: &mut V2, pt_b: &mut V2, dist_sq: &mut i64| {
            *pt_a += (*pt_b - *pt_a).resize(self.width() / 2);
            *pt_b += (*pt_a - *pt_b).resize(arc.width() / 2);
            if *dist_sq < Seg::square(self.width() / 2 + arc.width() / 2) {
                *dist_sq = 0;
            } else {
                *dist_sq = pt_a.squared_distance(*pt_b);
            }
        };
        let center1 = self.center();
        let center2 = arc.center();
        let center_dist_sq = center1.squared_distance(center2);
        let center_epsilon = i64::from(ki_round(self.radius.min(arc.radius()) / 1000.0));
        let colocated = center_dist_sq < center_epsilon * center_epsilon;
        let pts1 = [self.start, self.end];
        let pts2 = [arc.p0(), arc.p1()];
        for &pt1 in &pts1 {
            for &pt2 in &pts2 {
                keep_nearest(&mut dist_sq, pt1, pt2, pt1.squared_distance(pt2), &mut pt_a, &mut pt_b);
                if dist_sq == 0 {
                    return (pt_a, pt_b, dist_sq);
                }
            }
        }
        for &pt in &pts1 {
            if arc.slice_contains_point(pt) {
                let circle = Circle::new(center2, arc.radius() as i32);
                pt_a = pt;
                pt_b = circle.nearest_point(pt);
                dist_sq = pt_a.squared_distance(pt_b);
                if colocated || dist_sq == 0 {
                    if dist_sq != 0 {
                        adjust_for_arc_widths(&mut pt_a, &mut pt_b, &mut dist_sq);
                    }
                    return (pt_a, pt_b, dist_sq);
                }
            }
        }
        for &pt in &pts2 {
            if self.slice_contains_point(pt) {
                let circle = Circle::new(center1, self.radius() as i32);
                pt_a = circle.nearest_point(pt);
                pt_b = pt;
                dist_sq = pt_a.squared_distance(pt_b);
                if colocated || dist_sq == 0 {
                    if dist_sq != 0 {
                        adjust_for_arc_widths(&mut pt_a, &mut pt_b, &mut dist_sq);
                    }
                    return (pt_a, pt_b, dist_sq);
                }
            }
        }
        if colocated {
            return (pt_a, pt_b, dist_sq);
        }
        let circle1 = Circle::new(center1, self.radius() as i32);
        let circle2 = Circle::new(center2, arc.radius() as i32);
        for pt in circle1.intersect(&circle2) {
            if self.slice_contains_point(pt) && arc.slice_contains_point(pt) {
                return (pt, pt, 0);
            }
        }
        let r1 = self.radius();
        let r2 = arc.radius();
        let contained = (center_dist_sq as f64) < (r1 - r2) * (r1 - r2);
        let (pt1, pt2) = if contained && r1 > r2 {
            (circle1.nearest_point(center2), circle2.furthest_point(center1))
        } else if contained {
            (circle1.furthest_point(center2), circle2.nearest_point(center1))
        } else {
            (circle1.nearest_point(center2), circle2.nearest_point(center1))
        };
        let pt1_in_slice = self.slice_contains_point(pt1);
        let pt2_in_slice = arc.slice_contains_point(pt2);
        if pt1_in_slice && pt2_in_slice {
            keep_nearest(&mut dist_sq, pt1, pt2, pt1.squared_distance(pt2), &mut pt_a, &mut pt_b);
            adjust_for_arc_widths(&mut pt_a, &mut pt_b, &mut dist_sq);
            return (pt_a, pt_b, dist_sq);
        }
        if pt2_in_slice {
            for &pt in &pts1 {
                keep_nearest(&mut dist_sq, pt, pt2, pt.squared_distance(pt2), &mut pt_a, &mut pt_b);
            }
        }
        if pt1_in_slice {
            for &pt in &pts2 {
                keep_nearest(&mut dist_sq, pt1, pt, pt.squared_distance(pt1), &mut pt_a, &mut pt_b);
            }
        }
        adjust_for_arc_widths(&mut pt_a, &mut pt_b, &mut dist_sq);
        (pt_a, pt_b, dist_sq)
    }

    pub fn collide_point(&self, p: V2, clearance: i32, actual: Option<&mut i32>, location: Option<&mut V2>) -> bool {
        let min_dist = clearance.wrapping_add(self.width / 2);
        let bbox = self.bbox(min_dist);
        if !bbox.contains(p) {
            return false;
        }
        let center = self.center().to_v2l();
        let radius = (center - self.start.to_v2l()).to_v2d().euclidean_norm();
        if radius >= HALF_INT_MAX {
            let seg1 = Seg::new(self.start, self.mid);
            let seg2 = Seg::new(self.mid, self.end);
            let dist1 = seg1.distance(p);
            let dist2 = seg2.distance(p);
            let dist = dist1.min(dist2);
            if dist <= min_dist {
                if let Some(a) = actual {
                    *a = 0.max(dist - self.width / 2);
                }
                if let Some(l) = location {
                    *l = if dist1 <= dist2 { seg1.nearest_point(p) } else { seg2.nearest_point(p) };
                }
                return true;
            }
            return false;
        }
        let full_circle = Circle::new(center.to_v2(), radius as i32);
        let mut nearest_pt = full_circle.nearest_point_d(p.to_v2d());
        let mut dist = ki_round(nearest_pt.distance(p.to_v2d()));
        let mut angle_to_pt = EdaAngle::from_vector(p - full_circle.center);
        if dist == 0 {
            dist = ki_round(radius - ((p.to_v2l() - center).squared_euclidean_norm() as f64).sqrt());
            nearest_pt = (center + V2::new(radius as i32, 0).to_v2l()).to_v2d();
            rotate_point_d_around(&mut nearest_pt, center.to_v2d(), -angle_to_pt);
        }
        if self.start != self.end {
            let ccw = self.central_angle() > ANGLE_0;
            let rotated_pt_angle = (angle_to_pt.normalize() - self.start_angle()).normalized();
            let rotated_end_angle = (self.end_angle() - self.start_angle()).normalized();
            if (ccw && rotated_pt_angle > rotated_end_angle) || (!ccw && rotated_pt_angle < rotated_end_angle) {
                let dist_startpt = (p - self.start).euclidean_norm();
                let dist_endpt = (p - self.end).euclidean_norm();
                if dist_startpt < dist_endpt {
                    dist = dist_startpt;
                    nearest_pt = self.start.to_v2d();
                } else {
                    dist = dist_endpt;
                    nearest_pt = self.end.to_v2d();
                }
            }
        }
        if dist <= min_dist {
            if let Some(l) = location {
                *l = nearest_pt.to_v2();
            }
            if let Some(a) = actual {
                *a = 0.max(dist - self.width / 2);
            }
            return true;
        }
        false
    }

    pub fn start_angle(&self) -> EdaAngle {
        let center = self.center().to_v2l();
        EdaAngle::from_vector_d((self.start.to_v2l() - center).to_v2d()).normalized()
    }

    pub fn end_angle(&self) -> EdaAngle {
        let center = self.center().to_v2l();
        EdaAngle::from_vector_d((self.end.to_v2l() - center).to_v2d()).normalized()
    }

    pub fn length(&self) -> f64 {
        let angle = self.central_angle();
        if self.kicad11 && angle == ANGLE_0 {
            return f64::from(self.chord().length());
        }
        (self.radius() * angle.as_radians()).abs()
    }

    pub fn central_angle(&self) -> EdaAngle {
        if self.start == self.end {
            return ANGLE_360;
        }
        if self.kicad11 && self.is_effective_line() {
            return ANGLE_0;
        }
        let center = self.center().to_v2l();
        let mut angle = EdaAngle::from_vector_d((self.end.to_v2l() - center).to_v2d())
            - EdaAngle::from_vector_d((self.start.to_v2l() - center).to_v2d());
        if self.is_ccw() {
            if angle < ANGLE_0 {
                angle += ANGLE_360;
            }
        } else if angle > ANGLE_0 {
            angle -= ANGLE_360;
        }
        angle
    }

    pub fn default_accuracy_for_pcb() -> i32 {
        ARC_HIGH_DEF
    }

    pub fn convert_to_polyline(&self, max_error: i32, actual_error: Option<&mut i32>) -> ShapeLineChain {
        let mut rv = ShapeLineChain::new();
        let mut r = self.radius();
        let sa = self.start_angle();
        let c = self.center();
        let ca = self.central_angle();
        let start_to_end = Seg::new(self.p0(), self.p1());
        let half_max_error = 1.0_f64.max(f64::from(max_error) / 2.0);
        let mut n;
        let external_radius = r + (f64::from(self.width) / 2.0);
        let effective_error;
        if external_radius < half_max_error || f64::from(start_to_end.distance(self.arc_mid())) < half_max_error {
            n = 0;
            effective_error = external_radius;
        } else {
            n = get_arc_to_segment_count(external_radius as i32, max_error, ca);
            let seg360 = (f64::from(n) * 360.0 / ca.as_degrees().abs()) as i32;
            effective_error = f64::from(circle_to_end_segment_delta_radius(external_radius as i32, seg360));
        }
        r += effective_error / 2.0;
        n *= 2;
        rv.append(self.start, false);
        let mut i = 1;
        while i < n {
            let mut a = sa;
            if n != 0 {
                a += (ca * f64::from(i)) / f64::from(n);
            }
            let x = f64::from(c.x) + r * a.cos();
            let y = f64::from(c.y) + r * a.sin();
            rv.append(V2::new(ki_round(x), ki_round(y)), false);
            i += 2;
        }
        rv.append(self.end, false);
        if let Some(e) = actual_error {
            *e = ki_round(effective_error);
        }
        rv
    }

    pub fn move_by(&mut self, v: V2) {
        self.start += v;
        self.end += v;
        self.mid += v;
        self.update_values();
    }

    pub fn rotate(&mut self, angle: EdaAngle, center: V2) {
        rotate_point_around(&mut self.start, center, angle);
        rotate_point_around(&mut self.end, center, angle);
        rotate_point_around(&mut self.mid, center, angle);
        self.update_values();
    }

    pub fn mirror(&mut self, v: V2, flip_direction: FlipDirection) {
        let m = |c: i32, r: i32| c.wrapping_neg().wrapping_add(r.wrapping_mul(2));
        match flip_direction {
            FlipDirection::LeftRight => {
                self.start.x = m(self.start.x, v.x);
                self.end.x = m(self.end.x, v.x);
                self.mid.x = m(self.mid.x, v.x);
            }
            FlipDirection::TopBottom => {
                self.start.y = m(self.start.y, v.y);
                self.end.y = m(self.end.y, v.y);
                self.mid.y = m(self.mid.y, v.y);
            }
        }
        self.update_values();
    }

    pub fn mirror_seg(&mut self, axis: &Seg) {
        self.start = axis.reflect_point(self.start);
        self.end = axis.reflect_point(self.end);
        self.mid = axis.reflect_point(self.mid);
        self.update_values();
    }

    pub fn reverse(&mut self) {
        std::mem::swap(&mut self.start, &mut self.end);
    }

    pub fn reversed(&self) -> ShapeArc {
        ShapeArc::new(self.end, self.mid, self.start, self.width)
    }

    pub(crate) fn slice_contains_point(&self, p: V2) -> bool {
        let sa = self.start_angle().normalized();
        let ca = self.central_angle();
        let ea = sa + ca;
        let mut phi = EdaAngle::from_vector(p - self.center()).normalized();
        if ca >= ANGLE_0 {
            while phi < sa {
                phi += ANGLE_360;
            }
            phi >= sa && phi <= ea
        } else {
            while phi > sa {
                phi -= ANGLE_360;
            }
            phi <= sa && phi >= ea
        }
    }

    pub fn transform_to_polygon(&self, buffer: &mut ShapePolySet, error: i32, error_loc: ErrorLoc) {
        transform_arc_to_polygon(buffer, self.start, self.mid, self.end, self.width, error, error_loc);
    }

    pub fn format(&self) -> String {
        format!(
            "Arc( P0=[ {} | {} ] P1=[ {} | {} ] Mid=[ {} | {} ] Width={} )",
            self.start.x, self.start.y, self.end.x, self.end.y, self.mid.x, self.mid.y, self.width
        )
    }
}
