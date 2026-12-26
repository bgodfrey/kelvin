// Port of KiCad 10.0.8 common/eda_shape.cpp (the schematic subset) and libs/kimath/src/trigo.cpp (CalcArcCenter, RotatePoint).

use std::cmp::Ordering;
use std::f64::consts::FRAC_1_SQRT_2;

use crate::geom::eda_angle::EdaAngle;
use crate::geom::ellipse_shape::EllipseShape;
use crate::geom::{trigo, V2, V2D};
use crate::kiid::Kiid;

use super::common::{Fill, LineStyle, Stroke};
use super::line_ending::{NO_ENDINGS, LineEndings};
use super::format::ki_round;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ShapeKind {
    Rectangle = 1,
    Arc,
    Circle,
    Poly,
    Bezier,
    Ellipse,
    EllipseArc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArcMidCache {
    pub start: V2,
    pub end: V2,
    pub center: V2,
    pub mid: V2,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    pub kind: ShapeKind,
    pub start: V2,
    pub end: V2,
    pub arc_center: V2,
    pub arc_mid: Option<ArcMidCache>,
    pub bezier_c1: V2,
    pub bezier_c2: V2,
    pub points: Vec<V2>,
    pub corner_radius: i32,
    pub stroke: Stroke,
    pub fill: Fill,
    pub uuid: Kiid,
    pub private: bool,
    pub unit: i32,
    pub body_style: i32,
    pub ellipse: EllipseShape,
    pub endings: LineEndings,
}

impl Shape {
    pub fn new(kind: ShapeKind, uuid: Kiid) -> Shape {
        Shape {
            endings: NO_ENDINGS,
            kind,
            start: V2::ZERO,
            end: V2::ZERO,
            arc_center: V2::ZERO,
            arc_mid: None,
            bezier_c1: V2::ZERO,
            bezier_c2: V2::ZERO,
            points: Vec::new(),
            corner_radius: 0,
            stroke: Stroke::new(0, LineStyle::Default),
            fill: Fill::default(),
            uuid,
            private: false,
            unit: 0,
            body_style: 0,
            ellipse: EllipseShape::default(),
        }
    }

    pub fn position(&self) -> V2 {
        match self.kind {
            ShapeKind::Arc | ShapeKind::EllipseArc => self.arc_center,
            ShapeKind::Poly => self.points.first().copied().unwrap_or(V2::ZERO),
            _ => self.start,
        }
    }

    pub fn is_ellipse(&self) -> bool {
        matches!(self.kind, ShapeKind::Ellipse | ShapeKind::EllipseArc)
    }

    pub fn update_ellipse_ends(&mut self) {
        let ellipse = self.ellipse;
        match self.kind {
            ShapeKind::Ellipse => (self.start, self.end) = (ellipse.center, ellipse.major_end()),
            ShapeKind::EllipseArc => {
                self.arc_center = ellipse.center;
                (self.start, self.end) = (ellipse.point_at(ellipse.start), ellipse.point_at(ellipse.end));
            }
            _ => {}
        }
    }

    pub fn set_corner_radius(&mut self, radius: i32) {
        self.corner_radius = if self.kind == ShapeKind::Rectangle {
            let width = (self.end.x - self.start.x).abs();
            let height = (self.end.y - self.start.y).abs();
            radius.clamp(0, width.min(height) / 2)
        } else {
            radius
        };
    }

    pub fn radius(&self) -> i32 {
        let radius = match self.kind {
            ShapeKind::Arc => distance(self.arc_center, self.start),
            _ => distance(self.start, self.end),
        };
        ki_round(radius.min(f64::from(i32::MAX) / 2.0)).max(1)
    }

    pub fn arc_mid(&self) -> V2 {
        if let Some(cache) = self.arc_mid
            && cache.start == self.start
            && cache.end == self.end
            && cache.center == self.arc_center
        {
            return cache.mid;
        }
        rotate_point(self.start, self.arc_center, -self.arc_angle() / 2.0)
    }

    pub fn calc_arc_angles(&self) -> (f64, f64) {
        let start = angle_of(to_f(self.start - self.arc_center));
        let mut end = angle_of(to_f(self.end - self.arc_center));
        if end == start {
            end = start + 360.0;
        }
        while end < start {
            end += 360.0;
        }
        (start, end)
    }

    pub fn arc_angle(&self) -> f64 {
        let (start, end) = self.calc_arc_angles();
        end - start
    }

    pub fn set_arc_geometry(&mut self, start: V2, mid: V2, end: V2) {
        self.arc_mid = None;
        self.start = start;
        self.end = end;
        self.arc_center = calc_arc_center_3(start, mid, end);
        let new_mid = self.arc_mid();
        self.arc_mid = Some(ArcMidCache { start, end, center: self.arc_center, mid });
        let dist = to_f(new_mid - mid);
        let dist2 = to_f(new_mid - self.arc_center);
        if dist.0 * dist.0 + dist.1 * dist.1 > dist2.0 * dist2.0 + dist2.1 * dist2.1 {
            std::mem::swap(&mut self.start, &mut self.end);
        }
    }

    pub fn compare_geometry(&self, other: &Shape) -> Ordering {
        fn test(a: i64, b: i64) -> Option<Ordering> {
            (a != b).then(|| a.cmp(&b))
        }
        fn test_e(a: i32, b: i32) -> Option<Ordering> {
            ((i64::from(a) - i64::from(b)).abs() > 2).then(|| a.cmp(&b))
        }
        fn test_pt(a: V2, b: V2) -> Option<Ordering> {
            test_e(a.x, b.x).or_else(|| test_e(a.y, b.y))
        }
        let result = test_pt(self.start, other.start)
            .or_else(|| test_pt(self.end, other.end))
            .or_else(|| test(self.kind as i64, other.kind as i64))
            .or_else(|| match self.kind {
                ShapeKind::Rectangle => test(i64::from(self.corner_radius), i64::from(other.corner_radius)),
                ShapeKind::Arc => test_pt(self.arc_mid(), other.arc_mid()),
                ShapeKind::Bezier => test_pt(self.bezier_c1, other.bezier_c1).or_else(|| test_pt(self.bezier_c2, other.bezier_c2)),
                ShapeKind::Poly => test(self.points.len() as i64, other.points.len() as i64),
                ShapeKind::Circle => None,
                ShapeKind::Ellipse | ShapeKind::EllipseArc => {
                    let (a, b) = (self.ellipse, other.ellipse);
                    test_e(a.major, b.major)
                        .or_else(|| test_e(a.minor, b.minor))
                        .or_else(|| [(a.rotation, b.rotation), (a.start, b.start), (a.end, b.end)].into_iter().find_map(|(a, b)| test((a * 10.0).round() as i64, (b * 10.0).round() as i64)))
                }
            })
            .or_else(|| {
                let count = if self.kind == ShapeKind::Poly { self.points.len() } else { 0 };
                (0..count).find_map(|i| test_pt(self.points[i], other.points[i]))
            })
            .or_else(|| test_e(self.stroke.width, other.stroke.width))
            .or_else(|| test(self.stroke.style as i64, other.stroke.style as i64))
            .or_else(|| test(self.fill.kind as i64, other.fill.kind as i64));
        result.unwrap_or(Ordering::Equal)
    }
}

pub fn distance(a: V2, b: V2) -> f64 {
    let (dx, dy) = to_f(a - b);
    dx.hypot(dy)
}

pub fn to_f(v: V2) -> (f64, f64) {
    (f64::from(v.x), f64::from(v.y))
}

pub fn normalize_degrees(degrees: f64) -> f64 {
    EdaAngle::degrees(degrees).normalized().as_degrees()
}

pub fn angle_of((x, y): (f64, f64)) -> f64 {
    EdaAngle::from_vector_d(V2D::new(x, y)).as_degrees()
}

pub fn sin_degrees(degrees: f64) -> f64 {
    EdaAngle::degrees(degrees).sin()
}

pub fn cos_degrees(degrees: f64) -> f64 {
    EdaAngle::degrees(degrees).cos()
}

pub fn rotate_point(point: V2, center: V2, degrees: f64) -> V2 {
    trigo::get_rotated_around(point, center, EdaAngle::degrees(degrees))
}

fn rotate_f((x, y): (f64, f64), degrees: f64) -> (f64, f64) {
    let mut point = V2D::new(x, y);
    trigo::rotate_point_d(&mut point, EdaAngle::degrees(degrees));
    (point.x, point.y)
}

fn resize_f((x, y): (f64, f64), length: f64) -> (f64, f64) {
    if x == 0.0 && y == 0.0 {
        return (0.0, 0.0);
    }
    let (new_x, new_y) = if x.abs() == y.abs() {
        (length.abs() * FRAC_1_SQRT_2, length.abs() * FRAC_1_SQRT_2)
    } else {
        let (x_sq, y_sq) = (x * x, y * y);
        let l_sq = x_sq + y_sq;
        let new_sq = length * length;
        ((new_sq * x_sq / l_sq).sqrt(), (new_sq * y_sq / l_sq).sqrt())
    };
    let sign = if length < 0.0 { -1.0 } else { 1.0 };
    (if x < 0.0 { -new_x } else { new_x } * sign, if y < 0.0 { -new_y } else { new_y } * sign)
}

pub fn to_i((x, y): (f64, f64)) -> V2 {
    V2D::new(x.clamp(f64::from(i32::MIN), f64::from(i32::MAX)), y.clamp(f64::from(i32::MIN), f64::from(i32::MAX))).to_v2()
}

pub fn calc_arc_center_angle(start: V2, end: V2, degrees: f64) -> (f64, f64) {
    let (mut start, mut end, mut angle) = (to_f(start), to_f(end), degrees);
    if angle < 0.0 {
        std::mem::swap(&mut start, &mut end);
        angle = -angle;
    }
    if angle > 180.0 {
        std::mem::swap(&mut start, &mut end);
        angle = 360.0 - angle;
    }
    let chord = (start.0 - end.0).hypot(start.1 - end.1);
    let r = (chord / 2.0) / sin_degrees(angle / 2.0);
    let d_squared = r * r - chord * chord / 4.0;
    let d = if d_squared > 0.0 { d_squared.sqrt() } else { 0.0 };
    let delta = (end.0 - start.0, end.1 - start.1);
    let vec2 = rotate_f(resize_f(delta, d), -90.0);
    let vc = resize_f(delta, chord / 2.0);
    (start.0 + vc.0 + vec2.0, start.1 + vc.1 + vec2.1)
}

pub(super) fn calc_arc_center_3(start: V2, mid: V2, end: V2) -> V2 {
    crate::pcb::trigo::calc_arc_center(start, mid, end)
}
