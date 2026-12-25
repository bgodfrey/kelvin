// Port of KiCad 10.0.8 3d-viewer/3d_rendering/raytracing/shapes2D (filled_circle_2d, ring_2d, round_segment_2d,
// 4pt_polygon_2d, triangle_2d: the ray, point and box tests) and of RAYSEG2D::IntersectSegment and IntersectCircle of
// raytracing/ray.cpp. The shapes are the objects of the viewer layers (`Object2d` of the engine).

use kelvin_engine::pcb::model3d::viewer::board_item_ref::BoardItemRef;
use kelvin_engine::pcb::model3d::viewer::object_2d::{Object2d, RaySeg2d, RoundSegment2d};

use super::bbox_2d::BoundingBox2d;
use super::polygon_2d::PolygonShape;
use super::ray::intersect_segment;

type Vec2 = [f32; 2];

fn sub([ax, ay]: Vec2, [bx, by]: Vec2) -> Vec2 {
    [ax - bx, ay - by]
}

fn dot([ax, ay]: Vec2, [bx, by]: Vec2) -> f32 {
    ax * bx + ay * by
}

fn normalize(v: Vec2) -> Vec2 {
    let inverse_length = 1.0 / dot(v, v).sqrt();
    [v[0] * inverse_length, v[1] * inverse_length]
}

fn at(seg: &RaySeg2d, t: f32) -> Vec2 {
    [seg.start[0] + seg.dir[0] * t, seg.start[1] + seg.dir[1] * t]
}

pub fn ray_seg_intersect_segment(seg: &RaySeg2d, start: Vec2, [end_minus_start_x, end_minus_start_y]: Vec2) -> Option<f32> {
    let rxs = seg.end_minus_start[0] * end_minus_start_y - seg.end_minus_start[1] * end_minus_start_x;
    if rxs.abs() > f32::EPSILON {
        let inv_rxs = 1.0 / rxs;
        let [pq_x, pq_y] = sub(start, seg.start);
        let t = (pq_x * end_minus_start_y - pq_y * end_minus_start_x) * inv_rxs;
        if !(0.0..=1.0).contains(&t) {
            return None;
        }
        let u = (pq_x * seg.end_minus_start[1] - pq_y * seg.end_minus_start[0]) * inv_rxs;
        if !(0.0..=1.0).contains(&u) {
            return None;
        }
        return Some(t);
    }
    None
}

pub struct CircleHits {
    pub t0: f32,
    pub t1: f32,
    pub normal0: Vec2,
    pub normal1: Vec2,
}

pub fn ray_seg_intersect_circle(seg: &RaySeg2d, [center_x, center_y]: Vec2, radius: f32) -> Option<CircleHits> {
    if seg.length == 0.0 {
        return None;
    }
    let qx = seg.start[0] - center_x;
    let qy = seg.start[1] - center_y;
    let qd = qx * seg.dir[0] + qy * seg.dir[1];
    let qq = qx * qx + qy * qy;
    let discriminantsqr = qd * qd - (qq - radius * radius);
    if discriminantsqr < f32::EPSILON {
        return None;
    }
    let discriminant = discriminantsqr.sqrt();
    let t1 = -qd - discriminant;
    let t2 = -qd + discriminant;
    if (t1 < 0.0 || t1 > seg.length) && (t2 < 0.0 || t2 > seg.length) {
        return None;
    }
    let [hit_point_t1_x, hit_point_t1_y] = at(seg, t1);
    let [hit_point_t2_x, hit_point_t2_y] = at(seg, t2);
    Some(CircleHits {
        t0: t1 / seg.length,
        t1: t2 / seg.length,
        normal0: [(hit_point_t1_x - center_x) / radius, (hit_point_t1_y - center_y) / radius],
        normal1: [(hit_point_t2_x - center_x) / radius, (hit_point_t2_y - center_y) / radius],
    })
}

#[derive(Debug, Clone)]
pub enum Shape2d {
    FilledCircle { center: Vec2, radius: f32, radius_squared: f32 },
    Ring { center: Vec2, inner_radius: f32, outer_radius: f32, inner_radius_squared: f32, outer_radius_squared: f32 },
    RoundSegment(Box<RoundSegmentShape>),
    Polygon4pt { segments: [Vec2; 4], precalc_slope: [Vec2; 4], seg_normal: [Vec2; 4] },
    Triangle { p1: Vec2, p2: Vec2, p3: Vec2, inv_denominator: f32, p2y_minus_p3y: f32, p3x_minus_p2x: f32, p3y_minus_p1y: f32, p1x_minus_p3x: f32 },
    Polygon(Box<PolygonShape>),
    DummyBlock,
}

#[derive(Debug, Clone)]
pub struct RoundSegmentShape {
    pub segment: RaySeg2d,
    pub radius: f32,
    pub radius_squared: f32,
    pub left_start: Vec2,
    pub left_end_minus_start: Vec2,
    pub left_dir: Vec2,
    pub right_start: Vec2,
    pub right_end_minus_start: Vec2,
    pub right_dir: Vec2,
}

#[derive(Debug, Clone)]
pub struct Object2dTraced {
    pub shape: Shape2d,
    pub bbox: BoundingBox2d,
    pub centroid: Vec2,
    pub board_item: Option<BoardItemRef>,
}

impl Object2dTraced {
    pub fn from_object(object: &Object2d) -> Object2dTraced {
        match object {
            Object2d::FilledCircle { center, radius } => {
                let mut bbox = BoundingBox2d::new([center[0] - radius, center[1] - radius], [center[0] + radius, center[1] + radius]);
                bbox.scale_next_up();
                let centroid = bbox.center();
                Object2dTraced { shape: Shape2d::FilledCircle { center: *center, radius: *radius, radius_squared: radius * radius }, bbox, centroid, board_item: None }
            }
            Object2d::Ring { center, inner_radius, outer_radius } => {
                let mut bbox = BoundingBox2d::new([center[0] - outer_radius, center[1] - outer_radius], [center[0] + outer_radius, center[1] + outer_radius]);
                bbox.scale_next_up();
                let centroid = bbox.center();
                let shape = Shape2d::Ring {
                    center: *center,
                    inner_radius: *inner_radius,
                    outer_radius: *outer_radius,
                    inner_radius_squared: inner_radius * inner_radius,
                    outer_radius_squared: outer_radius * outer_radius,
                };
                Object2dTraced { shape, bbox, centroid, board_item: None }
            }
            Object2d::RoundSegment(segment) => Object2dTraced::from_round_segment(segment),
            Object2d::Polygon4pt([v1, v2, v3, v4]) => {
                let segments = [*v1, *v4, *v3, *v2];
                let mut precalc_slope = [[0.0; 2]; 4];
                let mut seg_normal = [[0.0; 2]; 4];
                let mut j = 3;
                for i in 0..4 {
                    let slope = sub(segments[j], segments[i]);
                    precalc_slope[i] = slope;
                    seg_normal[i] = normalize([-slope[1], slope[0]]);
                    j = i;
                }
                let mut bbox = BoundingBox2d::reset();
                for vertex in [v1, v2, v3, v4] {
                    bbox.union_point(*vertex);
                }
                for _ in 0..5 {
                    bbox.scale_next_up();
                }
                let centroid = bbox.center();
                Object2dTraced { shape: Shape2d::Polygon4pt { segments, precalc_slope, seg_normal }, bbox, centroid, board_item: None }
            }
            Object2d::Triangle([p1, p2, p3]) => {
                let inv_denominator = 1.0 / ((p2[1] - p3[1]) * (p1[0] - p3[0]) + (p3[0] - p2[0]) * (p1[1] - p3[1]));
                let mut bbox = BoundingBox2d::reset();
                for vertex in [p1, p2, p3] {
                    bbox.union_point(*vertex);
                }
                bbox.scale_next_up();
                let centroid = bbox.center();
                let shape = Shape2d::Triangle {
                    p1: *p1,
                    p2: *p2,
                    p3: *p3,
                    inv_denominator,
                    p2y_minus_p3y: p2[1] - p3[1],
                    p3x_minus_p2x: p3[0] - p2[0],
                    p3y_minus_p1y: p3[1] - p1[1],
                    p1x_minus_p3x: p1[0] - p3[0],
                };
                Object2dTraced { shape, bbox, centroid, board_item: None }
            }
        }
    }

    pub fn from_round_segment(segment: &RoundSegment2d) -> Object2dTraced {
        let ray_seg = RaySeg2d::new(segment.start, segment.end);
        let radius = segment.width / 2.0;
        let [left_radius_offset_x, left_radius_offset_y] = [-ray_seg.dir[1] * radius, ray_seg.dir[0] * radius];
        let left_start = [segment.start[0] + left_radius_offset_x, segment.start[1] + left_radius_offset_y];
        let left_end = [segment.end[0] + left_radius_offset_x, segment.end[1] + left_radius_offset_y];
        let left_end_minus_start = sub(left_end, left_start);
        let [right_radius_offset_x, right_radius_offset_y] = [-left_radius_offset_x, -left_radius_offset_y];
        let right_start = [segment.end[0] + right_radius_offset_x, segment.end[1] + right_radius_offset_y];
        let right_end = [segment.start[0] + right_radius_offset_x, segment.start[1] + right_radius_offset_y];
        let right_end_minus_start = sub(right_end, right_start);
        let mut bbox = BoundingBox2d::new(segment.start, segment.end);
        bbox = BoundingBox2d::new([bbox.min[0] - radius, bbox.min[1] - radius], [bbox.max[0] + radius, bbox.max[1] + radius]);
        bbox.scale_next_up();
        let centroid = bbox.center();
        let shape = RoundSegmentShape {
            segment: ray_seg,
            radius,
            radius_squared: radius * radius,
            left_start,
            left_end_minus_start,
            left_dir: normalize(left_end_minus_start),
            right_start,
            right_end_minus_start,
            right_dir: normalize(right_end_minus_start),
        };
        Object2dTraced { shape: Shape2d::RoundSegment(Box::new(shape)), bbox, centroid, board_item: None }
    }

    pub fn intersects(&self, bbox: &BoundingBox2d) -> bool {
        match &self.shape {
            Shape2d::FilledCircle { center, radius_squared, .. } => bbox.intersects_circle(*center, *radius_squared),
            Shape2d::Ring { center, outer_radius_squared, .. } => bbox.intersects_circle(*center, *outer_radius_squared),
            Shape2d::Polygon4pt { .. } | Shape2d::Triangle { .. } | Shape2d::Polygon(_) | Shape2d::DummyBlock => self.bbox.intersects(bbox),
            Shape2d::RoundSegment(round) => self.round_segment_intersects(round, bbox),
        }
    }

    fn round_segment_intersects(&self, round: &RoundSegmentShape, bbox: &BoundingBox2d) -> bool {
        if !self.bbox.intersects(bbox) {
            return false;
        }
        if bbox.max[0] > self.bbox.max[0] && bbox.max[1] > self.bbox.max[1] && bbox.min[0] < self.bbox.min[0] && bbox.min[1] < self.bbox.min[1] {
            return true;
        }
        let v = [bbox.min, [bbox.min[0], bbox.max[1]], bbox.max, [bbox.max[0], bbox.min[1]]];
        for (start, end_minus_start) in [(round.left_start, round.left_end_minus_start), (round.right_start, round.right_end_minus_start)] {
            for index in 0..4 {
                let next = (index + 1) % 4;
                if intersect_segment(start, end_minus_start, v[index], sub(v[next], v[index])) {
                    return true;
                }
            }
        }
        bbox.intersects_circle(round.segment.start, round.radius_squared) || bbox.intersects_circle(round.segment.end, round.radius_squared)
    }

    pub fn is_point_inside(&self, point: Vec2) -> bool {
        match &self.shape {
            Shape2d::FilledCircle { center, radius_squared, .. } => {
                let [vx, vy] = sub(*center, point);
                vx * vx + vy * vy <= *radius_squared
            }
            Shape2d::Ring { center, inner_radius_squared, outer_radius_squared, .. } => {
                let [vx, vy] = sub(*center, point);
                let dot = vx * vx + vy * vy;
                dot <= *outer_radius_squared && dot >= *inner_radius_squared
            }
            Shape2d::RoundSegment(round) => round.segment.distance_to_point_squared(point) <= round.radius_squared,
            Shape2d::Polygon4pt { segments, .. } => {
                let mut odd_nodes = false;
                let mut j = 3;
                for i in 0..4 {
                    let poly_jy = segments[j][1];
                    let poly_iy = segments[i][1];
                    if (poly_iy <= point[1] && poly_jy >= point[1]) || (poly_jy <= point[1] && poly_iy >= point[1]) {
                        let poly_jx = segments[j][0];
                        let poly_ix = segments[i][0];
                        if poly_ix <= point[0] || poly_jx <= point[0] {
                            odd_nodes ^= (poly_ix + ((point[1] - poly_iy) / (poly_jy - poly_iy)) * (poly_jx - poly_ix)) < point[0];
                        }
                    }
                    j = i;
                }
                odd_nodes
            }
            Shape2d::Polygon(polygon) => polygon.is_point_inside(point),
            Shape2d::DummyBlock => self.bbox.inside_point(point),
            Shape2d::Triangle { p3, inv_denominator, p2y_minus_p3y, p3x_minus_p2x, p3y_minus_p1y, p1x_minus_p3x, .. } => {
                let [point_minus_p3_x, point_minus_p3_y] = sub(point, *p3);
                let a = (p2y_minus_p3y * point_minus_p3_x + p3x_minus_p2x * point_minus_p3_y) * inv_denominator;
                if 0.0 > a || a > 1.0 {
                    return false;
                }
                let b = (p3y_minus_p1y * point_minus_p3_x + p1x_minus_p3x * point_minus_p3_y) * inv_denominator;
                if 0.0 > b || b > 1.0 {
                    return false;
                }
                let c = 1.0 - a - b;
                0.0 <= c && c <= 1.0
            }
        }
    }

    pub fn intersect(&self, seg: &RaySeg2d) -> Option<(f32, Vec2)> {
        match &self.shape {
            Shape2d::FilledCircle { center, radius, radius_squared } => {
                let qx = seg.start[0] - center[0];
                let qy = seg.start[1] - center[1];
                let qd = qx * seg.dir[0] + qy * seg.dir[1];
                let qq = qx * qx + qy * qy;
                let discriminantsqr = qd * qd - (qq - radius_squared);
                if discriminantsqr < f32::EPSILON {
                    return None;
                }
                let discriminant = discriminantsqr.sqrt();
                let t1 = -qd - discriminant;
                let t2 = -qd + discriminant;
                let t = if t1 > 0.0 && t1 < seg.length {
                    t1
                } else if t2 > 0.0 && t2 < seg.length {
                    t2
                } else {
                    return None;
                };
                let [hit_point_x, hit_point_y] = at(seg, t);
                Some((t / seg.length, [(hit_point_x - center[0]) / radius, (hit_point_y - center[1]) / radius]))
            }
            Shape2d::Ring { center, inner_radius, outer_radius, inner_radius_squared, outer_radius_squared } => {
                let qx = seg.start[0] - center[0];
                let qy = seg.start[1] - center[1];
                let qd = qx * seg.dir[0] + qy * seg.dir[1];
                let qq = qx * qx + qy * qy;
                let discriminantsqr = qd * qd - qq;
                let discriminantsqr_outer = discriminantsqr + outer_radius_squared;
                if discriminantsqr_outer < f32::EPSILON {
                    return None;
                }
                let discriminant = discriminantsqr_outer.sqrt();
                let mut t = -qd - discriminant;
                let normal;
                if t > f32::EPSILON && t < seg.length {
                    let [hit_point_x, hit_point_y] = at(seg, t);
                    normal = [(hit_point_x - center[0]) / outer_radius, (hit_point_y - center[1]) / outer_radius];
                } else {
                    let discriminantsqr_inter = discriminantsqr + inner_radius_squared;
                    if discriminantsqr_inter > f32::EPSILON {
                        let discriminant_inner = discriminantsqr_inter.sqrt();
                        let t2_inner = -qd + discriminant_inner;
                        if t2_inner > f32::EPSILON && t2_inner < seg.length {
                            t = t2_inner;
                            let [hit_point_x, hit_point_y] = at(seg, t2_inner);
                            normal = [(center[0] - hit_point_x) / inner_radius, (center[1] - hit_point_y) / inner_radius];
                        } else {
                            return None;
                        }
                    } else {
                        return None;
                    }
                }
                Some((t / seg.length, normal))
            }
            Shape2d::Polygon4pt { segments, precalc_slope, seg_normal } => {
                let mut best: Option<(usize, f32)> = None;
                for index in 0..4 {
                    if let Some(t) = ray_seg_intersect_segment(seg, segments[index], precalc_slope[index]) {
                        if best.is_none_or(|(_, best_t)| t < best_t) {
                            best = Some((index, t));
                        }
                    }
                }
                best.map(|(index, t)| (t, seg_normal[index]))
            }
            Shape2d::Triangle { .. } | Shape2d::DummyBlock => None,
            Shape2d::Polygon(polygon) => polygon.intersect(seg),
            Shape2d::RoundSegment(round) => self.round_segment_intersect(round, seg),
        }
    }

    fn round_segment_intersect(&self, round: &RoundSegmentShape, seg: &RaySeg2d) -> Option<(f32, Vec2)> {
        let start_is_inside = self.is_point_inside(seg.start);
        let end_is_inside = self.is_point_inside(seg.end);
        if start_is_inside && end_is_inside {
            return None;
        }
        let mut hitted = false;
        let mut closer_hit_t = f32::MAX;
        let mut far_hit_t = f32::MAX;
        let mut closer_hit_normal = [0.0, 0.0];
        let mut far_hit_normal = [0.0, 0.0];
        if let Some(left_seg_t) = ray_seg_intersect_segment(seg, round.left_start, round.left_end_minus_start) {
            hitted = true;
            closer_hit_t = left_seg_t;
            far_hit_t = left_seg_t;
            closer_hit_normal = [-round.left_dir[1], round.left_dir[0]];
            far_hit_normal = closer_hit_normal;
        }
        if let Some(right_seg_t) = ray_seg_intersect_segment(seg, round.right_start, round.right_end_minus_start) {
            let normal = [-round.right_dir[1], round.right_dir[0]];
            if !start_is_inside {
                if !hitted || right_seg_t < closer_hit_t {
                    closer_hit_t = right_seg_t;
                    closer_hit_normal = normal;
                }
            } else if !hitted || right_seg_t > far_hit_t {
                far_hit_t = right_seg_t;
                far_hit_normal = normal;
            }
            hitted = true;
        }
        for center in [round.segment.start, round.segment.end] {
            if let Some(circle) = ray_seg_intersect_circle(seg, center, round.radius) {
                if circle.t0 > 0.0 {
                    if !start_is_inside {
                        if !hitted || circle.t0 < closer_hit_t {
                            closer_hit_t = circle.t0;
                            closer_hit_normal = circle.normal0;
                        }
                    } else if !hitted || circle.t1 > far_hit_t {
                        far_hit_t = circle.t1;
                        far_hit_normal = circle.normal1;
                    }
                } else if !hitted || circle.t1 > far_hit_t {
                    far_hit_t = circle.t1;
                    far_hit_normal = circle.normal1;
                }
                hitted = true;
            }
        }
        if !hitted {
            return None;
        }
        Some(if !start_is_inside { (closer_hit_t, closer_hit_normal) } else { (far_hit_t, [-far_hit_normal[0], -far_hit_normal[1]]) })
    }
}
