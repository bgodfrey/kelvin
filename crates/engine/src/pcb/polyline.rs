// Port of KiCad 10.0.8 libs/kimath/src/geometry/shape_line_chain.cpp and shape_arc.cpp (the parts the file format uses).

use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::geom::point_shapes::PointShapes;

use super::shape::PolySet;
use super::trigo::{calc_arc_center, rotate_point_about, EdaAngle, ANGLE_0, ANGLE_360};
use super::units::ki_round;

pub const SHAPE_IS_PT: isize = -1;
const SHAPES_ARE_PT: (isize, isize) = (SHAPE_IS_PT, SHAPE_IS_PT);
const ARC_HIGH_DEF: i32 = 5000;
const MIN_SEGCOUNT_FOR_CIRCLE: f64 = 8.0;

#[derive(Debug, Clone, PartialEq)]
pub struct ShapeArc {
    pub start: V2,
    pub mid: V2,
    pub end: V2,
    pub center: V2,
    pub radius: f64,
}

impl ShapeArc {
    pub fn new(start: V2, mid: V2, end: V2) -> ShapeArc {
        let center = calc_arc_center(start, mid, end);
        let dx = f64::from(start.x) - f64::from(center.x);
        let dy = f64::from(start.y) - f64::from(center.y);
        ShapeArc { start, mid, end, center, radius: (dx * dx + dy * dy).sqrt() }
    }

    pub fn is_ccw(&self) -> bool {
        let v1 = (i64::from(self.end.x) - i64::from(self.mid.x), i64::from(self.end.y) - i64::from(self.mid.y));
        let v2 = (i64::from(self.start.x) - i64::from(self.mid.x), i64::from(self.start.y) - i64::from(self.mid.y));
        v1.0 * v2.1 - v1.1 * v2.0 > 0
    }

    fn angle_to(&self, p: V2) -> EdaAngle {
        EdaAngle::from_vector(f64::from(p.x) - f64::from(self.center.x), f64::from(p.y) - f64::from(self.center.y))
    }

    pub fn start_angle(&self) -> EdaAngle {
        self.angle_to(self.start).normalize()
    }

    pub fn central_angle(&self) -> EdaAngle {
        if self.start == self.end {
            return ANGLE_360;
        }
        let mut angle = self.angle_to(self.end) - self.angle_to(self.start);
        if self.is_ccw() {
            if angle < ANGLE_0 {
                angle = angle + ANGLE_360;
            }
        } else if angle > ANGLE_0 {
            angle = angle - ANGLE_360;
        }
        angle
    }

    fn update_values(&mut self) {
        let fresh = ShapeArc::new(self.start, self.mid, self.end);
        self.center = fresh.center;
        self.radius = fresh.radius;
    }

    pub fn rotate(&mut self, angle: EdaAngle, centre: V2) {
        self.start = rotate_point_about(self.start, centre, angle);
        self.end = rotate_point_about(self.end, centre, angle);
        self.mid = rotate_point_about(self.mid, centre, angle);
        self.update_values();
    }

    pub fn translate(&mut self, offset: V2) {
        self.start = self.start + offset;
        self.end = self.end + offset;
        self.mid = self.mid + offset;
        self.update_values();
    }

    pub fn convert_to_polyline(&self, max_error: i32) -> Vec<V2> {
        let mut r = self.radius;
        let sa = self.start_angle();
        let c = self.center;
        let ca = self.central_angle();
        let half_max_error = (f64::from(max_error) / 2.0).max(1.0);
        let external_radius = r;
        let (mut n, effective_error);
        if external_radius < half_max_error || seg_distance(self.start, self.end, self.mid) < half_max_error as i64 {
            n = 0;
            effective_error = external_radius;
        } else {
            n = arc_to_segment_count(external_radius as i32, max_error, ca);
            let seg360 = (f64::from(n) * 360.0 / ca.degrees().abs()) as i32;
            effective_error = f64::from(circle_to_end_segment_delta_radius(external_radius as i32, seg360));
        }
        r += effective_error / 2.0;
        n *= 2;
        let mut points = vec![self.start];
        let mut push = |p: V2| {
            if points.last() != Some(&p) {
                points.push(p);
            }
        };
        let mut i = 1;
        while i < n {
            let a = EdaAngle(sa.0 + ca.0 * f64::from(i) / f64::from(n));
            push(V2 { x: ki_round(f64::from(c.x) + r * a.cos()), y: ki_round(f64::from(c.y) + r * a.sin()) });
            i += 2;
        }
        push(self.end);
        points
    }
}

fn isqrt(x: i64) -> i64 {
    const SQRT_MAX: i64 = 3_037_000_499;
    if x < 0 {
        return SQRT_MAX;
    }
    let mut r = (x as f64).sqrt() as i64;
    while r < SQRT_MAX && r * r < x {
        r += 1;
    }
    while r > SQRT_MAX || r * r > x {
        r -= 1;
    }
    r
}

pub(crate) fn seg_distance(a: V2, b: V2, p: V2) -> i64 {
    let ab = (i64::from(b.x) - i64::from(a.x), i64::from(b.y) - i64::from(a.y));
    let ap = (i64::from(p.x) - i64::from(a.x), i64::from(p.y) - i64::from(a.y));
    let e = ap.0 * ab.0 + ap.1 * ab.1;
    let squared = if e <= 0 {
        ap.0 * ap.0 + ap.1 * ap.1
    } else {
        let f = ab.0 * ab.0 + ab.1 * ab.1;
        if e >= f {
            let bp = (i64::from(p.x) - i64::from(b.x), i64::from(p.y) - i64::from(b.y));
            bp.0 * bp.0 + bp.1 * bp.1
        } else {
            let g = (ap.0 * ap.0 + ap.1 * ap.1) as f64 - (e as f64 * e as f64) / f as f64;
            if g < 0.0 || g > i64::MAX as f64 { 0 } else { g.round() as i64 }
        }
    };
    isqrt(squared)
}

pub fn arc_to_segment_count(radius: i32, error_max: i32, arc_angle: EdaAngle) -> i32 {
    let radius = radius.max(1);
    let error_max = error_max.max(1);
    let rel_error = f64::from(error_max) / f64::from(radius);
    let arc_increment = (180.0 / std::f64::consts::PI * (1.0 - rel_error).acos() * 2.0).min(360.0 / MIN_SEGCOUNT_FOR_CIRCLE);
    let seg_count = ki_round(arc_angle.degrees().abs() / arc_increment);
    seg_count.max(2)
}

pub fn circle_to_end_segment_delta_radius(radius: i32, seg_count: i32) -> i32 {
    let seg_count = if seg_count <= 2 { 3 } else { seg_count };
    let alpha = std::f64::consts::PI / f64::from(seg_count);
    ki_round((f64::from(radius) * (1.0 - 1.0 / alpha.cos())).abs())
}

pub fn file_poly(set: &ShapePolySet) -> PolySet {
    set.cpolygons()
        .iter()
        .map(|polygon| {
            polygon
                .iter()
                .map(|chain| {
                    let points = chain.cpoints().to_vec();
                    let mut chain = LineChain { shapes: PointShapes::plain(points.len()), points, ..LineChain::default() };
                    chain.set_closed(true);
                    chain
                })
                .collect()
        })
        .collect()
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct LineChain {
    pub points: Vec<V2>,
    pub shapes: PointShapes,
    pub arcs: Vec<ShapeArc>,
    pub closed: bool,
}

impl LineChain {
    pub fn point_count(&self) -> usize {
        self.points.len()
    }

    pub fn is_shared_pt(&self, index: usize) -> bool {
        index < self.shapes.len() && self.shapes[index].0 != SHAPE_IS_PT && self.shapes[index].1 != SHAPE_IS_PT
    }

    pub fn arc_index(&self, index: usize) -> isize {
        if self.is_shared_pt(index) { self.shapes[index].1 } else { self.shapes[index].0 }
    }

    pub fn is_arc_segment(&self, index: usize) -> bool {
        index < self.shapes.len() && self.arc_index(index) != SHAPE_IS_PT
    }

    pub fn is_arc_start(&self, index: usize) -> bool {
        if !self.is_arc_segment(index) {
            return false;
        }
        if self.is_shared_pt(index) {
            return true;
        }
        self.arcs[self.arc_index(index) as usize].start == self.points[index]
    }

    pub fn set_point(&mut self, index: i32, pos: V2) {
        let count = self.point_count() as i32;
        let index = if index < 0 { index + count } else if index >= count { index - count } else { index } as usize;
        self.points[index] = pos;
        if self.shapes[index].0 != SHAPE_IS_PT {
            self.convert_arc(self.shapes[index].0);
        }
        if self.shapes[index].1 != SHAPE_IS_PT {
            self.convert_arc(self.shapes[index].1);
        }
    }

    fn convert_arc(&mut self, arc_index: isize) {
        let arc_index = if arc_index < 0 { arc_index + self.arcs.len() as isize } else { arc_index };
        if arc_index >= self.arcs.len() as isize {
            return;
        }
        for shape in self.shapes.arc_entries_mut() {
            for slot in [&mut shape.0, &mut shape.1] {
                if *slot == arc_index {
                    *slot = SHAPE_IS_PT;
                }
                if *slot > arc_index {
                    *slot -= 1;
                }
            }
            if shape.1 != SHAPE_IS_PT && shape.0 == SHAPE_IS_PT {
                std::mem::swap(&mut shape.0, &mut shape.1);
            }
        }
        self.arcs.remove(arc_index as usize);
        if self.arcs.is_empty() {
            self.shapes.compact();
        }
    }

    pub fn append(&mut self, point: V2) {
        if self.points.last() != Some(&point) {
            self.points.push(point);
            self.shapes.push(SHAPES_ARE_PT);
        }
    }

    pub fn append_arc(&mut self, arc: ShapeArc) {
        let points = arc.convert_to_polyline(ARC_HIGH_DEF / 5);
        let mut chain = LineChain { shapes: PointShapes::plain(points.len()), points, ..LineChain::default() };
        if chain.points.len() > 2 {
            chain.arcs.push(arc);
            for shape in chain.shapes.all_mut() {
                shape.0 = 0;
            }
        }
        self.append_chain(&chain);
    }

    pub fn append_chain(&mut self, other: &LineChain) {
        if other.points.is_empty() {
            return;
        }
        let num_arcs = self.arcs.len() as isize;
        self.arcs.extend(other.arcs.iter().cloned());
        let fix = |shape: (isize, isize)| {
            let f = |i: isize| if i != SHAPE_IS_PT { i + num_arcs } else { i };
            (f(shape.0), f(shape.1))
        };
        if self.points.is_empty() || other.points[0] != *self.points.last().expect("not empty") {
            self.points.push(other.points[0]);
            self.shapes.push(fix(other.shapes[0]));
        } else if other.is_arc_segment(0) {
            let at = self.shapes.len().checked_sub(1).expect("not empty");
            let last = &mut self.shapes[at];
            if *last == SHAPES_ARE_PT {
                last.0 = other.shapes[0].0 + num_arcs;
            } else {
                last.1 = other.shapes[0].0 + num_arcs;
            }
        }
        for i in 1..other.points.len() {
            self.points.push(other.points[i]);
            if other.arc_index(i) != SHAPE_IS_PT {
                self.shapes.push(fix(other.shapes[i]));
            } else {
                self.shapes.push(SHAPES_ARE_PT);
            }
        }
        self.merge_first_last_point_if_needed();
    }

    pub fn rotate(&mut self, angle: EdaAngle, centre: V2) {
        for point in &mut self.points {
            *point = rotate_point_about(*point, centre, angle);
        }
        for arc in &mut self.arcs {
            arc.rotate(angle, centre);
        }
    }

    pub fn translate(&mut self, offset: V2) {
        for point in &mut self.points {
            *point = *point + offset;
        }
        for arc in &mut self.arcs {
            arc.translate(offset);
        }
    }

    pub fn set_closed(&mut self, closed: bool) {
        self.closed = closed;
        self.merge_first_last_point_if_needed();
    }

    fn merge_first_last_point_if_needed(&mut self) {
        if self.closed {
            if self.points.len() > 1 && self.points.first() == self.points.last() {
                let last_arc = self.arc_index(self.shapes.len() - 1);
                if last_arc != SHAPE_IS_PT {
                    self.shapes[0].1 = self.shapes[0].0;
                    self.shapes[0].0 = last_arc;
                }
                self.points.pop();
                self.shapes.pop();
                self.fix_indices_rotation();
            }
        } else if self.points.len() > 1 && self.is_shared_pt(0) {
            self.points.push(self.points[0]);
            self.shapes.push((self.shapes[0].0, SHAPE_IS_PT));
            self.shapes[0].0 = self.shapes[0].1;
            self.shapes[0].1 = SHAPE_IS_PT;
        }
    }

    fn fix_indices_rotation(&mut self) {
        if self.shapes.len() <= 1 {
            return;
        }
        let mut rotations = 0;
        while self.arc_index(0) != SHAPE_IS_PT && !self.is_arc_start(0) {
            self.points.rotate_right(1);
            self.shapes.rotate_right(1);
            rotations += 1;
            if rotations > self.shapes.len() {
                return;
            }
        }
    }

    pub fn segments(&self) -> Vec<PolySegment<'_>> {
        let mut out = Vec::new();
        let mut ii = 0;
        while ii < self.points.len() {
            let ind = self.arc_index(ii);
            if ind < 0 {
                out.push(PolySegment::Point(self.points[ii]));
            } else {
                out.push(PolySegment::Arc(&self.arcs[ind as usize]));
                loop {
                    ii += 1;
                    if !(ii < self.points.len() && self.arc_index(ii) == ind) {
                        break;
                    }
                }
                ii -= 1;
            }
            ii += 1;
        }
        out
    }
}

pub enum PolySegment<'a> {
    Point(V2),
    Arc(&'a ShapeArc),
}
