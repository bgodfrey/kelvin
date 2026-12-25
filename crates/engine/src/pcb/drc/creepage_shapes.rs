// Port of KiCad 10.0.8 pcbnew/drc/drc_creepage_utils.cpp (the CREEP_SHAPE classes and their Paths overloads,
// GetPaths, closestPointOnSegment, segments_intersect, segmentIntersectsArc and segmentIntersectsCircle).

use std::f64::consts::PI;

use crate::geom::circle::Circle;
use crate::geom::eda_angle::{EdaAngle, ANGLE_360};
use crate::geom::intersection::{find_intersections, IntersectableGeom};
use crate::geom::seg::Seg;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::vector2d::{V2, V2D};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CreepType {
    Undefined,
    Point,
    Circle,
    Arc,
}

#[derive(Debug, Clone, Copy)]
pub struct PathConnection {
    pub a1: V2D,
    pub a2: V2D,
    pub weight: f64,
}

impl Default for PathConnection {
    fn default() -> PathConnection {
        PathConnection { a1: V2D::default(), a2: V2D::default(), weight: -1.0 }
    }
}

pub fn std_max(a: f64, b: f64) -> f64 {
    if a < b { b } else { a }
}

fn reverse_paths(paths: Vec<PathConnection>) -> Vec<PathConnection> {
    paths.into_iter().map(|pc| PathConnection { a1: pc.a2, a2: pc.a1, ..pc }).collect()
}

fn resize(v: V2, length: f64) -> V2 {
    v.resize(length as i32)
}

fn angle_between_start_and_end(pos: V2, start: EdaAngle, end: EdaAngle, point: V2) -> EdaAngle {
    let mut angle = EdaAngle::from_vector(point - pos);
    while angle < start {
        angle += ANGLE_360;
    }
    while angle > end + ANGLE_360 {
        angle -= ANGLE_360;
    }
    angle
}

#[derive(Debug, Clone, Copy)]
pub struct BePoint {
    pub pos: V2,
}

#[derive(Debug, Clone, Copy)]
pub struct BeCircle {
    pub pos: V2,
    pub radius: i32,
}

#[derive(Debug, Clone, Copy)]
pub struct BeArc {
    pub pos: V2,
    pub radius: i32,
    pub start_angle: EdaAngle,
    pub end_angle: EdaAngle,
    pub start_point: V2,
    pub end_point: V2,
}

#[derive(Debug, Clone, Copy)]
pub struct CuSegment {
    pub start: V2,
    pub end: V2,
    pub width: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct CuCircle {
    pub pos: V2,
    pub radius: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct CuArc {
    pub pos: V2,
    pub radius: f64,
    pub width: i32,
    pub start_angle: EdaAngle,
    pub end_angle: EdaAngle,
    pub start_point: V2,
    pub end_point: V2,
}

#[derive(Debug, Clone, Copy)]
pub enum CreepGeom {
    BePoint(BePoint),
    BeCircle(BeCircle),
    BeArc(BeArc),
    CuSegment(CuSegment),
    CuCircle(CuCircle),
    CuArc(CuArc),
}

impl CreepGeom {
    pub fn pos(&self) -> V2 {
        match self {
            CreepGeom::BePoint(s) => s.pos,
            CreepGeom::BeCircle(s) => s.pos,
            CreepGeom::BeArc(s) => s.pos,
            CreepGeom::CuSegment(s) => (s.start + s.end) / 2.0,
            CreepGeom::CuCircle(s) => s.pos,
            CreepGeom::CuArc(s) => s.pos,
        }
    }

    pub fn ty(&self) -> CreepType {
        match self {
            CreepGeom::BePoint(_) => CreepType::Point,
            CreepGeom::BeCircle(_) => CreepType::Circle,
            CreepGeom::BeArc(_) | CreepGeom::CuArc(_) => CreepType::Arc,
            CreepGeom::CuSegment(_) | CreepGeom::CuCircle(_) => CreepType::Undefined,
        }
    }

    pub fn radius(&self) -> i32 {
        match self {
            CreepGeom::BePoint(_) => 0,
            CreepGeom::BeCircle(s) => s.radius,
            CreepGeom::BeArc(s) => s.radius,
            CreepGeom::CuSegment(s) => (s.start - s.end).euclidean_norm() / 2 + (s.width / 2.0) as i32,
            CreepGeom::CuCircle(s) => s.radius as i32,
            CreepGeom::CuArc(s) => s.radius as i32,
        }
    }

    pub fn is_conductive(&self) -> bool {
        matches!(self, CreepGeom::CuSegment(_) | CreepGeom::CuCircle(_) | CreepGeom::CuArc(_))
    }
}

pub fn compare_key(shape: &CreepGeom) -> (CreepType, i64, V2, i32) {
    let radius = if shape.ty() == CreepType::Circle { shape.radius() } else { 0 };
    (shape.ty(), shape.pos().squared_euclidean_norm(), shape.pos(), radius)
}

pub fn are_equivalent(a: &CreepGeom, b: &CreepGeom) -> bool {
    if a.ty() != b.ty() {
        return false;
    }
    match a.ty() {
        CreepType::Point => a.pos() == b.pos(),
        CreepType::Circle => a.pos() == b.pos() && a.radius() == b.radius(),
        _ => false,
    }
}

pub fn segment_intersects_arc(p1: V2, p2: V2, center: V2, radius: f64, start_angle: EdaAngle, end_angle: EdaAngle) -> bool {
    let segment = Seg::new(p1, p2);
    let start_point = V2::new(
        (radius * start_angle.as_radians().cos()) as i32,
        (radius * start_angle.as_radians().sin()) as i32,
    );
    let arc = ShapeArc::from_center(center, start_point + center, end_angle - start_angle, 0);
    let mut raw_points = Vec::new();
    find_intersections(&IntersectableGeom::Seg(segment), &IntersectableGeom::Arc(arc), &mut raw_points);
    touching_filtered(&raw_points, p1, p2)
}

pub fn segment_intersects_circle(p1: V2, p2: V2, center: V2, radius: f64) -> bool {
    let segment = Seg::new(p1, p2);
    let circle = Circle::new(center, radius as i32);
    let mut points = Vec::new();
    find_intersections(&IntersectableGeom::Seg(segment), &IntersectableGeom::Circle(circle), &mut points);
    touching_filtered(&points, p1, p2)
}

fn touching_filtered(points: &[V2], p1: V2, p2: V2) -> bool {
    const TOLERANCE_SQ: i64 = 50 * 50;
    let coincident = |a: V2, b: V2| (a - b).squared_euclidean_norm() <= TOLERANCE_SQ;
    points.iter().any(|&ip| !coincident(ip, p1) && !coincident(ip, p2))
}

pub fn segments_intersect(p1: V2, q1: V2, p2: V2, q2: V2) -> bool {
    if p1 == p2 || p1 == q2 || q1 == p2 || q1 == q2 {
        return false;
    }
    let mut points = Vec::new();
    find_intersections(&IntersectableGeom::Seg(Seg::new(p1, q1)), &IntersectableGeom::Seg(Seg::new(p2, q2)), &mut points);
    !points.is_empty()
}

fn closest_point_on_segment(a: V2, b: V2, p: V2) -> V2 {
    if a == b || a == p {
        return a;
    }
    let ab = b - a;
    let ap = p - a;
    let t = f64::from(ab.dot(ap) as f32 / ab.squared_euclidean_norm() as f32);
    let t = if t < 1.0 { t } else { 1.0 };
    let t = if 0.0 < t { t } else { 0.0 };
    (a.to_v2d() + ab * t).to_v2()
}

impl BePoint {
    pub fn paths_be_point(&self, s2: &BePoint, _max_weight: f64, max_squared_weight: f64) -> Vec<PathConnection> {
        let weight = (self.pos - s2.pos).squared_euclidean_norm() as f64;
        if weight > max_squared_weight {
            return Vec::new();
        }
        vec![PathConnection { a1: self.pos.to_v2d(), a2: s2.pos.to_v2d(), weight: weight.sqrt(), ..PathConnection::default() }]
    }

    pub fn paths_be_circle(&self, s2: &BeCircle, _max_weight: f64, max_squared_weight: f64) -> Vec<PathConnection> {
        let radius = s2.radius;
        let point_pos = self.pos;
        let circle_center = s2.pos;
        if radius <= 0 {
            return Vec::new();
        }
        let point_to_center_distance_squared = (point_pos - circle_center).squared_euclidean_norm() as f64;
        let weight_squared = point_to_center_distance_squared - f64::from(radius as f32 * radius as f32);
        if weight_squared > max_squared_weight {
            return Vec::new();
        }
        let direction1 = V2D::new(f64::from(point_pos.x - circle_center.x), f64::from(point_pos.y - circle_center.y)).resize(1.0);
        let direction2 = direction1.perpendicular();
        let radius_squared = f64::from(radius) * f64::from(radius);
        let distance = point_to_center_distance_squared.sqrt();
        let value1 = radius_squared / distance;
        let value2 = (radius_squared - value1 * value1).sqrt();
        let mut pc = PathConnection { a1: point_pos.to_v2d(), weight: weight_squared.sqrt(), ..PathConnection::default() };
        let mut result = Vec::new();
        for sign in [1.0, -1.0] {
            let result_point = direction1 * value1 + direction2 * value2 * sign + circle_center.to_v2d();
            pc.a2 = V2D::new(f64::from(result_point.x as i32), f64::from(result_point.y as i32));
            result.push(pc);
        }
        result
    }

    pub fn paths_be_arc(&self, s2: &BeArc, max_weight: f64, max_squared_weight: f64) -> Vec<PathConnection> {
        let mut result = Vec::new();
        let circle = BeCircle { pos: s2.pos, radius: s2.radius };
        let behaves_like_circle = s2.is_there_a_tangent_passing_through_point(self);
        if behaves_like_circle.0 && behaves_like_circle.1 {
            return self.paths_be_circle(&circle, max_weight, max_squared_weight);
        }
        if behaves_like_circle.0 {
            let paths = self.paths_be_circle(&circle, max_weight, max_squared_weight);
            if paths.len() > 1 {
                result.push(paths[1]);
            }
        } else {
            result.extend(self.paths_be_point(&BePoint { pos: s2.start_point }, max_weight, max_squared_weight));
        }
        if behaves_like_circle.1 {
            let paths = self.paths_be_circle(&circle, max_weight, max_squared_weight);
            if paths.len() > 1 {
                result.push(paths[0]);
            }
        } else {
            result.extend(self.paths_be_point(&BePoint { pos: s2.end_point }, max_weight, max_squared_weight));
        }
        result
    }
}

impl BeCircle {
    pub fn paths_be_circle(&self, s2: &BeCircle, _max_weight: f64, max_squared_weight: f64) -> Vec<PathConnection> {
        let mut result = Vec::new();
        let p1 = self.pos;
        let p2 = s2.pos;
        let dist_squared = V2D::new(f64::from((p2 - p1).x), f64::from((p2 - p1).y));
        let weight_squared = dist_squared.squared_euclidean_norm();
        let r1 = f64::from(self.radius);
        let r2 = f64::from(s2.radius);
        let r_diff = (r1 - r2).abs();
        let r_sum = r1 + r2;
        let weight_squared1 = weight_squared - r_diff * r_diff;
        let weight_squared2 = weight_squared - r_sum * r_sum;
        let direction1 = || V2D::new(f64::from(p2.x - p1.x), f64::from(p2.y - p1.y)).resize(1.0);
        if weight_squared1 <= max_squared_weight {
            let d1 = direction1();
            let d2 = d1.perpendicular();
            let d = weight_squared.sqrt();
            let ratio1 = (r1 - r2) / d;
            let ratio2 = (1.0 - ratio1 * ratio1).sqrt();
            let mut pc = PathConnection { weight: weight_squared1.sqrt(), ..PathConnection::default() };
            pc.a1 = p1.to_v2d() + d1 * r1 * ratio1 + d2 * r1 * ratio2;
            pc.a2 = p2.to_v2d() + d1 * r2 * ratio1 + d2 * r2 * ratio2;
            result.push(pc);
            pc.a1 = p1.to_v2d() + d1 * r1 * ratio1 - d2 * r1 * ratio2;
            pc.a2 = p2.to_v2d() + d1 * r2 * ratio1 - d2 * r2 * ratio2;
            result.push(pc);
        }
        if weight_squared2 <= max_squared_weight {
            let d1 = direction1();
            let d2 = d1.perpendicular();
            let d = weight_squared.sqrt();
            let ratio1 = (r1 + r2) / d;
            let ratio2 = (1.0 - ratio1 * ratio1).sqrt();
            let mut pc = PathConnection { weight: weight_squared2.sqrt(), ..PathConnection::default() };
            pc.a1 = p1.to_v2d() + d1 * r1 * ratio1 + d2 * r1 * ratio2;
            pc.a2 = p2.to_v2d() - d1 * r2 * ratio1 - d2 * r2 * ratio2;
            result.push(pc);
            pc.a1 = p1.to_v2d() + d1 * r1 * ratio1 - d2 * r1 * ratio2;
            pc.a2 = p2.to_v2d() - d1 * r2 * ratio1 + d2 * r2 * ratio2;
            result.push(pc);
        }
        result
    }

    pub fn paths_be_arc(&self, s2: &BeArc, max_weight: f64, max_squared_weight: f64) -> Vec<PathConnection> {
        let mut result = Vec::new();
        let circle_center = self.pos;
        let circle_radius = f64::from(self.radius);
        let arc_center = s2.pos;
        let arc_radius = f64::from(s2.radius);
        let center_distance = f64::from((circle_center - arc_center).euclidean_norm());
        if center_distance + arc_radius < circle_radius {
            return result;
        }
        let csc = BeCircle { pos: arc_center, radius: arc_radius as i32 };
        for pc in self.paths_be_circle(&csc, max_weight, max_squared_weight) {
            if s2.angle_between_start_and_end(pc.a2.to_v2()) <= s2.end_angle {
                result.push(pc);
            }
        }
        if result.len() == 4 {
            return result;
        }
        for csp in [BePoint { pos: s2.start_point }, BePoint { pos: s2.end_point }] {
            for pc in reverse_paths(csp.paths_be_circle(self, max_weight, max_squared_weight)) {
                if !segment_intersects_arc(pc.a1.to_v2(), pc.a2.to_v2(), arc_center, arc_radius, s2.start_angle, s2.end_angle) {
                    result.push(pc);
                }
            }
        }
        result
    }
}

impl BeArc {
    pub fn angle_between_start_and_end(&self, point: V2) -> EdaAngle {
        angle_between_start_and_end(self.pos, self.start_angle, self.end_angle, point)
    }

    fn is_there_a_tangent_passing_through_point(&self, point: &BePoint) -> (bool, bool) {
        let r = f64::from(self.radius);
        let new_point = point.pos - self.pos;
        if new_point.squared_euclidean_norm() as f64 <= r * r {
            return (false, false);
        }
        let test_angle = self.angle_between_start_and_end(point.pos);
        let start_angle = self.start_angle.as_radians();
        let end_angle = self.end_angle.as_radians();
        let point_angle = test_angle.as_radians();
        let greater_than_180 = (self.end_angle - self.start_angle) > EdaAngle::degrees(180.0);
        let (nx, ny) = (f64::from(new_point.x), f64::from(new_point.y));
        let projection = |angle: f64| angle.cos() * nx + angle.sin() * ny;
        let outside_range = point_angle >= end_angle || point_angle <= start_angle;

        let mut connect_to_end_point = projection(start_angle) >= r;
        if greater_than_180 {
            connect_to_end_point &= projection(end_angle) <= r;
        }
        connect_to_end_point |= projection(end_angle) <= r && outside_range;
        let first = !connect_to_end_point;

        let mut connect_to_end_point = projection(end_angle) >= r;
        if greater_than_180 {
            connect_to_end_point &= projection(start_angle) <= r;
        }
        connect_to_end_point |= projection(start_angle) <= r && outside_range;
        (first, !connect_to_end_point)
    }

    pub fn paths_be_arc(&self, s2: &BeArc, max_weight: f64, max_squared_weight: f64) -> Vec<PathConnection> {
        let mut result = Vec::new();
        let circle_center = self.pos;
        let circle_radius = f64::from(self.radius);
        let arc_center = s2.pos;
        let arc_radius = f64::from(s2.radius);
        let center_distance = f64::from((circle_center - arc_center).euclidean_norm());
        if center_distance + arc_radius < circle_radius {
            return result;
        }
        let other_circle = BeCircle { pos: s2.pos, radius: s2.radius };
        for pc in reverse_paths(other_circle.paths_be_arc(self, max_weight, max_squared_weight)) {
            if s2.angle_between_start_and_end(pc.a2.to_v2()) <= s2.end_angle {
                result.push(pc);
            }
        }
        let own_circle = BeCircle { pos: self.pos, radius: self.radius };
        for pc in own_circle.paths_be_arc(s2, max_weight, max_squared_weight) {
            if self.angle_between_start_and_end(pc.a1.to_v2()) <= self.end_angle {
                result.push(pc);
            }
        }
        result
    }
}

impl CuSegment {
    fn half_width(&self) -> f64 {
        self.width / 2.0
    }

    fn projected_pos(&self, point: V2) -> f64 {
        let track_angle = EdaAngle::from_vector(self.end - self.start).as_radians();
        track_angle.cos() * f64::from(point.x - self.start.x) + track_angle.sin() * f64::from(point.y - self.start.y)
    }

    fn side_offset(&self, track_side: f64) -> V2 {
        ((self.end - self.start).perpendicular().resize(self.half_width() as i32) * track_side).to_v2()
    }

    pub fn paths_be_point(&self, s2: &BePoint, _max_weight: f64, max_squared_weight: f64) -> Vec<PathConnection> {
        let (start, end) = (self.start, self.end);
        let half_width = self.half_width();
        let point_pos = s2.pos;
        let length = f64::from((start - end).euclidean_norm());
        let projected_pos = self.projected_pos(point_pos);
        let new_point = if projected_pos <= 0.0 {
            start + resize(point_pos - start, half_width)
        } else if projected_pos >= length {
            end + resize(point_pos - end, half_width)
        } else {
            let mut pos_on_segment =
                ((start - point_pos).squared_euclidean_norm() - (end - point_pos).squared_euclidean_norm()) as f64;
            pos_on_segment = pos_on_segment / (2.0 * length) + length / 2.0;
            let on_axis = start + resize(end - start, pos_on_segment);
            on_axis + resize(point_pos - on_axis, half_width)
        };
        let weight_squared = (point_pos - new_point).squared_euclidean_norm() as f64;
        if weight_squared > max_squared_weight {
            return Vec::new();
        }
        vec![PathConnection { a1: new_point.to_v2d(), a2: point_pos.to_v2d(), weight: weight_squared.sqrt(), ..PathConnection::default() }]
    }

    pub fn paths_be_circle(&self, s2: &BeCircle, max_weight: f64, max_squared_weight: f64) -> Vec<PathConnection> {
        let mut result = Vec::new();
        let (start, end) = (self.start, self.end);
        let half_width = self.half_width();
        let circle_radius = f64::from(s2.radius);
        let circle_center = s2.pos;
        let length = f64::from((start - end).euclidean_norm());
        let centre_projection = self.projected_pos(circle_center);
        let projected_pos2 = centre_projection + circle_radius;
        let projected_pos1 = centre_projection - circle_radius;
        let track_side = if (end - start).cross(circle_center - start) > 0 { 1.0 } else { -1.0 };
        let point_on_track = |projected: f64| start + resize(end - start, projected) + self.side_offset(track_side);
        let in_track = |projected: f64| projected >= 0.0 && projected <= length;
        let straight = |point_on_track: V2, point_on_circle: V2| {
            let weight_squared = (point_on_circle - point_on_track).squared_euclidean_norm() as f64;
            (weight_squared < max_squared_weight).then(|| PathConnection {
                a1: point_on_track.to_v2d(),
                a2: point_on_circle.to_v2d(),
                weight: weight_squared.sqrt(),
                ..PathConnection::default()
            })
        };

        if projected_pos1 < 0.0 && projected_pos2 < 0.0 {
            let csc = CuCircle { pos: start, radius: half_width };
            result.extend(csc.paths_be_circle(s2, max_weight, max_squared_weight));
        } else if projected_pos1 > length && projected_pos2 > length {
            let csc = CuCircle { pos: end, radius: half_width };
            result.extend(csc.paths_be_circle(s2, max_weight, max_squared_weight));
        } else if in_track(projected_pos1) && in_track(projected_pos2) {
            let first = straight(point_on_track(projected_pos1), circle_center - resize(end - start, circle_radius));
            if let Some(mut pc) = first {
                result.push(pc);
                pc.a1 = point_on_track(projected_pos2).to_v2d();
                pc.a2 = (circle_center + resize(end - start, circle_radius)).to_v2d();
                result.push(pc);
            }
        } else if in_track(projected_pos1) && (projected_pos2 > length || projected_pos2 < 0.0) {
            let csc = CuCircle { pos: end, radius: half_width };
            let pcs = csc.paths_be_circle(s2, max_weight, max_squared_weight);
            if pcs.len() < 2 {
                return result;
            }
            result.push(pcs[if track_side == 1.0 { 1 } else { 0 }]);
            result.extend(straight(point_on_track(projected_pos1), circle_center - resize(end - start, circle_radius)));
        } else if in_track(projected_pos2) && (projected_pos1 > length || projected_pos1 < 0.0) {
            let csc = CuCircle { pos: start, radius: half_width };
            let pcs = csc.paths_be_circle(s2, max_weight, max_squared_weight);
            if pcs.len() < 2 {
                return result;
            }
            result.push(pcs[if track_side == 1.0 { 0 } else { 1 }]);
            result.extend(straight(point_on_track(projected_pos2), circle_center + resize(end - start, circle_radius)));
        }
        result
    }

    pub fn paths_be_arc(&self, s2: &BeArc, max_weight: f64, max_squared_weight: f64) -> Vec<PathConnection> {
        s2.paths_from(
            |circle| self.paths_be_circle(circle, max_weight, max_squared_weight),
            |point| self.paths_be_point(point, max_weight, max_squared_weight),
        )
    }

    pub fn paths_cu_circle(&self, s2: &CuCircle, max_weight: f64, max_squared_weight: f64) -> Vec<PathConnection> {
        let (s_start, s_end) = (self.start, self.end);
        let half_width = self.half_width();
        let point_pos = s2.pos;
        let length = f64::from((s_start - s_end).euclidean_norm());
        let projected_pos = self.projected_pos(point_pos);
        if projected_pos <= 0.0 || s_start == s_end {
            return CuCircle { pos: s_start, radius: half_width }.paths_cu_circle(s2, max_weight, max_squared_weight);
        }
        if projected_pos >= length {
            return CuCircle { pos: s_end, radius: half_width }.paths_cu_circle(s2, max_weight, max_squared_weight);
        }
        let radius = f64::from(s2.radius as i32);
        let track_side = if (s_end - s_start).cross(point_pos - s_start) > 0 { 1.0 } else { -1.0 };
        let a1 = (s_start + resize(s_end - s_start, projected_pos)).to_v2d()
            + (s_end - s_start).perpendicular().resize(half_width as i32) * track_side;
        let a2 = (a1 - point_pos.to_v2d()).resize(radius) + point_pos.to_v2d();
        let weight = (a2 - a1).squared_euclidean_norm();
        if weight <= max_squared_weight {
            return vec![PathConnection { a1, a2, weight: weight.sqrt(), ..PathConnection::default() }];
        }
        Vec::new()
    }

    pub fn paths_cu_arc(&self, s2: &CuArc, max_weight: f64, max_squared_weight: f64) -> Vec<PathConnection> {
        let half_width1 = self.half_width();
        let arc_radius = f64::from(s2.radius as i32);
        let half_width2 = f64::from(s2.width) / 2.0;
        let csc = CuCircle { pos: s2.pos, radius: arc_radius + half_width2 };
        let pcs = self.paths_cu_circle(&csc, max_weight, max_squared_weight);
        let Some(&first) = pcs.first() else { return Vec::new() };
        if s2.angle_between_start_and_end(first.a1.to_v2()) < s2.end_angle {
            return vec![first];
        }
        let mut best_path: Option<PathConnection> = None;
        let mut consider = |pcs: Vec<PathConnection>| {
            for pc in pcs {
                if best_path.is_none_or(|best| best.weight > pc.weight) {
                    best_path = Some(pc);
                }
            }
        };
        consider(self.paths_cu_circle(&CuCircle { pos: s2.start_point, radius: half_width2 }, max_weight, max_squared_weight));
        consider(self.paths_cu_circle(&CuCircle { pos: s2.end_point, radius: half_width2 }, max_weight, max_squared_weight));
        consider(CuCircle { pos: self.start, radius: half_width1 }.paths_cu_arc(s2, max_weight, max_squared_weight));
        consider(CuCircle { pos: self.end, radius: half_width1 }.paths_cu_arc(s2, max_weight, max_squared_weight));
        best_path.into_iter().collect()
    }

    pub fn paths_cu_segment(&self, s2: &CuSegment, max_weight: f64, _max_squared_weight: f64) -> Vec<PathConnection> {
        let (a, b) = (self.start, self.end);
        let half_width1 = self.half_width();
        let (c, d) = (s2.start, s2.end);
        let half_width2 = s2.half_width();
        let p1 = closest_point_on_segment(a, b, c);
        let p2 = closest_point_on_segment(a, b, d);
        let p3 = closest_point_on_segment(c, d, a);
        let p4 = closest_point_on_segment(c, d, b);
        let candidates = [(p1, c, p1 - c), (p2, d, p2 - d), (a, p3, p3 - a), (b, p4, p4 - b)];
        let (mut closest1, mut closest2, delta) = candidates[0];
        let mut min_dist = delta.squared_euclidean_norm() as f64;
        for &(c1, c2, delta) in &candidates[1..] {
            let dist = delta.squared_euclidean_norm() as f64;
            if dist < min_dist {
                min_dist = dist;
                closest1 = c1;
                closest2 = c2;
            }
        }
        let weight = std_max(min_dist.sqrt() - half_width1 - half_width2, 0.0);
        if weight > max_weight {
            return Vec::new();
        }
        vec![PathConnection {
            a1: (closest1 + resize(closest2 - closest1, half_width1)).to_v2d(),
            a2: (closest2 + resize(closest1 - closest2, half_width2)).to_v2d(),
            weight,
            ..PathConnection::default()
        }]
    }
}

impl CuCircle {
    fn radius_i(&self) -> f64 {
        f64::from(self.radius as i32)
    }

    pub fn paths_be_point(&self, s2: &BePoint, max_weight: f64, _max_squared_weight: f64) -> Vec<PathConnection> {
        let r = self.radius_i();
        let (center, point) = (self.pos, s2.pos);
        let weight = f64::from((center - point).euclidean_norm()) - r;
        if weight > max_weight {
            return Vec::new();
        }
        vec![PathConnection {
            weight: std_max(weight, 0.0),
            a2: point.to_v2d(),
            a1: (center + resize(point - center, r)).to_v2d(),
            ..PathConnection::default()
        }]
    }

    pub fn paths_be_circle(&self, s2: &BeCircle, max_weight: f64, _max_squared_weight: f64) -> Vec<PathConnection> {
        let r1 = self.radius_i();
        let r2 = f64::from(s2.radius);
        let (center1, center2) = (self.pos, s2.pos);
        let dist = f64::from((center1 - center2).euclidean_norm());
        if dist > max_weight || dist == 0.0 {
            return Vec::new();
        }
        let circle_angle = EdaAngle::from_vector(center2 - center1).as_radians();
        if dist <= r2 {
            let weight = std_max(r2 - dist - r1, 0.0);
            if weight > max_weight {
                return Vec::new();
            }
            let radial_angle = circle_angle + PI;
            let (cx, cy) = (radial_angle.cos(), radial_angle.sin());
            let p_end = center2 + V2::new((r2 * cx) as i32, (r2 * cy) as i32);
            let p_start = center1 + V2::new((r1 * cx) as i32, (r1 * cy) as i32);
            let pc = PathConnection { a1: p_start.to_v2d(), a2: p_end.to_v2d(), weight, ..PathConnection::default() };
            return vec![pc, pc];
        }
        let weight = (dist * dist - r2 * r2).sqrt() - r1;
        let theta = (r2 / dist).asin();
        let psi = (r2 / dist).acos();
        if weight > max_weight {
            return Vec::new();
        }
        let tangent = |theta: f64, psi: f64| {
            let p_start = V2::new((r1 * (theta + circle_angle).cos()) as i32, (r1 * (theta + circle_angle).sin()) as i32) + center1;
            let p_end = V2::new((-r2 * (psi - circle_angle).cos()) as i32, (r2 * (psi - circle_angle).sin()) as i32) + center2;
            PathConnection { a1: p_start.to_v2d(), a2: p_end.to_v2d(), weight: std_max(weight, 0.0), ..PathConnection::default() }
        };
        vec![tangent(theta, psi), tangent(-theta, -psi)]
    }

    pub fn paths_be_arc(&self, s2: &BeArc, max_weight: f64, max_squared_weight: f64) -> Vec<PathConnection> {
        s2.paths_from(
            |circle| self.paths_be_circle(circle, max_weight, max_squared_weight),
            |point| self.paths_be_point(point, max_weight, max_squared_weight),
        )
    }

    pub fn paths_cu_circle(&self, s2: &CuCircle, max_weight: f64, _max_squared_weight: f64) -> Vec<PathConnection> {
        let r1 = self.radius_i();
        let r2 = s2.radius_i();
        let (c1, c2) = (self.pos, s2.pos);
        if ((c1 - c2).squared_euclidean_norm() as f64) < (r1 - r2) * (r1 - r2) {
            return Vec::new();
        }
        let weight = f64::from((c1 - c2).euclidean_norm()) - r1 - r2;
        if weight > max_weight || weight < 0.0 {
            return Vec::new();
        }
        vec![PathConnection {
            weight: std_max(weight, 0.0),
            a1: (resize(c2 - c1, r1) + c1).to_v2d(),
            a2: (resize(c1 - c2, r2) + c2).to_v2d(),
            ..PathConnection::default()
        }]
    }

    pub fn paths_cu_arc(&self, s2: &CuArc, max_weight: f64, max_squared_weight: f64) -> Vec<PathConnection> {
        let circle_pos = self.pos;
        let arc_pos = s2.pos;
        let circle_radius = self.radius_i();
        let arc_radius = f64::from(s2.radius as i32);
        let half_width = f64::from(s2.width) / 2.0;
        let csc = CuCircle { pos: arc_pos, radius: arc_radius + half_width };
        if f64::from((circle_pos - arc_pos).euclidean_norm()) > arc_radius + circle_radius {
            let pcs = self.paths_cu_circle(&csc, max_weight, max_squared_weight);
            if pcs.len() == 1 && s2.angle_between_start_and_end(pcs[0].a2.to_v2()) < s2.end_angle {
                return pcs;
            }
        }
        let mut best_path: Option<PathConnection> = None;
        let mut consider = |pc: PathConnection| {
            if best_path.is_none_or(|best| best.weight > pc.weight && pc.weight > 0.0) {
                best_path = Some(pc);
            }
        };
        self.paths_cu_circle(&CuCircle { pos: s2.start_point, radius: half_width }, max_weight, max_squared_weight)
            .into_iter()
            .for_each(&mut consider);
        self.paths_cu_circle(&CuCircle { pos: s2.end_point, radius: half_width }, max_weight, max_squared_weight)
            .into_iter()
            .for_each(&mut consider);
        if ((circle_pos - arc_pos).squared_euclidean_norm() as f64) < arc_radius * arc_radius
            && circle_pos != arc_pos
            && s2.angle_between_start_and_end(circle_pos) < s2.end_angle
        {
            consider(PathConnection {
                weight: std_max(arc_radius - f64::from((circle_pos - arc_pos).euclidean_norm()) - circle_radius, 0.0),
                a1: (circle_pos + resize(circle_pos - arc_pos, circle_radius)).to_v2d(),
                a2: (arc_pos + resize(circle_pos - arc_pos, arc_radius - half_width)).to_v2d(),
                ..PathConnection::default()
            });
        }
        best_path.filter(|best| best.weight > 0.0).into_iter().collect()
    }
}

impl CuArc {
    pub fn angle_between_start_and_end(&self, point: V2) -> EdaAngle {
        angle_between_start_and_end(self.pos, self.start_angle, self.end_angle, point)
    }

    fn radius_i(&self) -> f64 {
        f64::from(self.radius as i32)
    }

    fn end_circle(&self, point: V2) -> CuCircle {
        CuCircle { pos: point, radius: f64::from(self.width) / 2.0 }
    }

    fn paths_cu_circle(&self, s2: &CuCircle, max_weight: f64, max_squared_weight: f64) -> Vec<PathConnection> {
        reverse_paths(s2.paths_cu_arc(self, max_weight, max_squared_weight))
    }

    pub fn paths_be_point(&self, s2: &BePoint, max_weight: f64, max_squared_weight: f64) -> Vec<PathConnection> {
        let point = s2.pos;
        let arc_center = self.pos;
        let radius = self.radius_i();
        let width = f64::from(self.width);
        if self.angle_between_start_and_end(point) < self.end_angle {
            if (point - arc_center).squared_euclidean_norm() as f64 > radius * radius {
                let circle = CuCircle { pos: arc_center, radius: radius + width / 2.0 };
                return circle.paths_be_point(s2, max_weight, max_squared_weight);
            }
            let pc = PathConnection {
                weight: std_max((radius - width / 2.0) - f64::from((point - arc_center).euclidean_norm()), 0.0),
                a1: (resize(point - arc_center, radius - width / 2.0) + arc_center).to_v2d(),
                a2: point.to_v2d(),
                ..PathConnection::default()
            };
            return if pc.weight > 0.0 && pc.weight < max_weight { vec![pc] } else { Vec::new() };
        }
        let nearest_point = if (point - self.start_point).squared_euclidean_norm() > (point - self.end_point).squared_euclidean_norm() {
            self.end_point
        } else {
            self.start_point
        };
        self.end_circle(nearest_point).paths_be_point(s2, max_weight, max_squared_weight)
    }

    pub fn paths_be_circle(&self, _s2: &BeCircle, max_weight: f64, max_squared_weight: f64) -> Vec<PathConnection> {
        let csc = CuCircle { pos: self.pos, radius: self.radius_i() + f64::from(self.width) / 2.0 };
        let mut result: Vec<PathConnection> = self
            .paths_cu_circle(&csc, max_weight, max_squared_weight)
            .into_iter()
            .filter(|pc| self.angle_between_start_and_end(pc.a2.to_v2()) < self.end_angle)
            .collect();
        if result.len() < 2 {
            result.extend(self.paths_cu_circle(&self.end_circle(self.start_point), max_weight, max_squared_weight));
            result.extend(self.paths_cu_circle(&self.end_circle(self.end_point), max_weight, max_squared_weight));
        }
        result
    }

    pub fn paths_be_arc(&self, s2: &BeArc, max_weight: f64, max_squared_weight: f64) -> Vec<PathConnection> {
        s2.paths_from(
            |circle| self.paths_be_circle(circle, max_weight, max_squared_weight),
            |point| self.paths_be_point(point, max_weight, max_squared_weight),
        )
    }

    pub fn paths_cu_arc(&self, s2: &CuArc, max_weight: f64, max_squared_weight: f64) -> Vec<PathConnection> {
        let r1 = self.radius_i();
        let r2 = s2.radius_i();
        let csc1 = CuCircle { pos: self.pos, radius: r1 + f64::from(self.width) / 2.0 };
        let csc2 = CuCircle { pos: s2.pos, radius: r2 + f64::from(s2.width) / 2.0 };
        let mut best_path = PathConnection { weight: f64::INFINITY, ..PathConnection::default() };
        for pcs in [
            csc1.paths_cu_circle(&csc2, max_weight, max_squared_weight),
            self.paths_cu_circle(&csc2, max_weight, max_squared_weight),
            csc1.paths_cu_arc(s2, max_weight, max_squared_weight),
        ] {
            for pc in pcs {
                let test_angle1 = self.angle_between_start_and_end(pc.a1.to_v2());
                let test_angle2 = s2.angle_between_start_and_end(pc.a2.to_v2());
                if test_angle1 < self.end_angle && test_angle2 < s2.end_angle && best_path.weight > pc.weight {
                    best_path = pc;
                }
            }
        }
        for pcs in [
            self.paths_cu_circle(&s2.end_circle(s2.start_point), max_weight, max_squared_weight),
            self.paths_cu_circle(&s2.end_circle(s2.end_point), max_weight, max_squared_weight),
            self.end_circle(self.start_point).paths_cu_arc(s2, max_weight, max_squared_weight),
            self.end_circle(self.end_point).paths_cu_arc(s2, max_weight, max_squared_weight),
        ] {
            for pc in pcs {
                if best_path.weight > pc.weight {
                    best_path = pc;
                }
            }
        }
        if best_path.weight == f64::INFINITY {
            return Vec::new();
        }
        vec![best_path]
    }
}

impl BeArc {
    fn paths_from(&self, to_circle: impl Fn(&BeCircle) -> Vec<PathConnection>, to_point: impl Fn(&BePoint) -> Vec<PathConnection>) -> Vec<PathConnection> {
        let mut result = to_circle(&BeCircle { pos: self.pos, radius: self.radius });
        result.retain(|pc| self.angle_between_start_and_end(pc.a2.to_v2()) < self.end_angle);
        if result.len() < 2 {
            for pos in [self.start_point, self.end_point] {
                result.extend(to_point(&BePoint { pos }).into_iter().filter(|pc| !self.cuts(pc)));
            }
        }
        result
    }

    fn cuts(&self, pc: &PathConnection) -> bool {
        segment_intersects_arc(pc.a1.to_v2(), pc.a2.to_v2(), self.pos, f64::from(self.radius), self.start_angle, self.end_angle)
    }
}

pub fn get_paths(s1: &CreepGeom, s2: &CreepGeom, max_weight: f64) -> Vec<PathConnection> {
    use CreepGeom::*;
    let max_squared_weight = max_weight * max_weight;
    let (w, sq) = (max_weight, max_squared_weight);
    match (s1, s2) {
        (CuArc(a), CuArc(b)) => a.paths_cu_arc(b, w, sq),
        (CuArc(a), CuCircle(b)) => a.paths_cu_circle(b, w, sq),
        (CuArc(a), CuSegment(b)) => reverse_paths(b.paths_cu_arc(a, w, sq)),
        (CuCircle(a), CuArc(b)) => a.paths_cu_arc(b, w, sq),
        (CuCircle(a), CuCircle(b)) => a.paths_cu_circle(b, w, sq),
        (CuCircle(a), CuSegment(b)) => reverse_paths(b.paths_cu_circle(a, w, sq)),
        (CuSegment(a), CuArc(b)) => a.paths_cu_arc(b, w, sq),
        (CuSegment(a), CuCircle(b)) => a.paths_cu_circle(b, w, sq),
        (CuSegment(a), CuSegment(b)) => a.paths_cu_segment(b, w, sq),

        (CuArc(a), BeArc(b)) => a.paths_be_arc(b, w, sq),
        (CuArc(a), BeCircle(b)) => a.paths_be_circle(b, w, sq),
        (CuArc(a), BePoint(b)) => a.paths_be_point(b, w, sq),
        (CuCircle(a), BeArc(b)) => a.paths_be_arc(b, w, sq),
        (CuCircle(a), BeCircle(b)) => a.paths_be_circle(b, w, sq),
        (CuCircle(a), BePoint(b)) => a.paths_be_point(b, w, sq),
        (CuSegment(a), BeArc(b)) => a.paths_be_arc(b, w, sq),
        (CuSegment(a), BeCircle(b)) => a.paths_be_circle(b, w, sq),
        (CuSegment(a), BePoint(b)) => a.paths_be_point(b, w, sq),

        (BePoint(_) | BeCircle(_) | BeArc(_), CuSegment(_) | CuCircle(_) | CuArc(_)) => reverse_paths(get_paths(s2, s1, max_weight)),

        (BeArc(a), BeArc(b)) => a.paths_be_arc(b, w, sq),
        (BeArc(a), BeCircle(b)) => reverse_paths(b.paths_be_arc(a, w, sq)),
        (BeArc(a), BePoint(b)) => reverse_paths(b.paths_be_arc(a, w, sq)),
        (BeCircle(a), BeArc(b)) => a.paths_be_arc(b, w, sq),
        (BeCircle(a), BeCircle(b)) => a.paths_be_circle(b, w, sq),
        (BeCircle(a), BePoint(b)) => reverse_paths(b.paths_be_circle(a, w, sq)),
        (BePoint(a), BeArc(b)) => a.paths_be_arc(b, w, sq),
        (BePoint(a), BeCircle(b)) => a.paths_be_circle(b, w, sq),
        (BePoint(a), BePoint(b)) => a.paths_be_point(b, w, sq),
    }
}
