// Port of KiCad 10.0.8 libs/kimath/src/geometry/shape_line_chain.cpp (simplification and point tracking).

use super::{SHAPE_IS_PT, SHAPES_ARE_PT, ShapeLineChain};
use crate::geom::seg::Seg;
use crate::geom::point_shapes::PointShapes;
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::trigo::test_segment_hit;
use crate::geom::vector2d::V2;

impl ShapeLineChain {
    fn unique_points(&self) -> (Vec<V2>, PointShapes) {
        let mut pts_unique = Vec::new();
        let mut shapes_unique = PointShapes::default();
        let np = self.points.len();
        let mut i = 0;
        while i < np {
            let mut j = i + 1;
            while j < np
                && self.points[i] == self.points[j]
                && (self.shapes[i] == self.shapes[j]
                    || self.shapes[i] == SHAPES_ARE_PT
                    || self.shapes[j] == SHAPES_ARE_PT)
            {
                j += 1;
            }
            let mut shape_to_keep = self.shapes[i];
            if shape_to_keep == SHAPES_ARE_PT {
                shape_to_keep = self.shapes[j - 1];
            }
            pts_unique.push(self.points[i]);
            shapes_unique.push(shape_to_keep);
            i = j;
        }
        (pts_unique, shapes_unique)
    }

    pub fn remove_duplicate_points(&mut self) {
        if self.point_count() < 3 {
            return;
        } else if self.point_count() == 3 {
            if self.points[0] == self.points[1] {
                self.remove_one(1);
            }
            return;
        }
        let (pts, shapes) = self.unique_points();
        self.points = pts;
        self.shapes = shapes;
    }

    pub fn simplify(&mut self, tolerance: i32) {
        if self.point_count() >= 3 {
            (self.points, self.shapes) = simplify_points(&self.points, &self.shapes, self.closed, tolerance);
        }
    }

    pub fn split3(&self, start: V2, end: V2) -> (ShapeLineChain, ShapeLineChain, ShapeLineChain) {
        let n = self.nearest_point(end, false);
        let m = self.nearest_point(start, false);
        let mut l = self.clone();
        l.split_at(n, true);
        l.split_at(m, true);
        let mut i_start = l.find(m, 0);
        let mut i_end = l.find(n, 0);
        if i_start > i_end {
            l = l.reverse();
            i_start = l.find(m, 0);
            i_end = l.find(n, 0);
        }
        let pre = l.slice(0, i_start);
        let post = l.slice(i_end, -1);
        let mid = l.slice(i_start, i_end);
        (pre, mid, post)
    }

    pub fn simplify2(&mut self, remove_colinear: bool) -> &mut ShapeLineChain {
        if self.point_count() < 3 {
            return self;
        } else if self.point_count() == 3 {
            if self.points[0] == self.points[1] {
                self.remove_one(1);
            }
            return self;
        }
        let (pts_unique, shapes_unique) = self.unique_points();
        self.points.clear();
        self.shapes.clear();
        let np = pts_unique.len() as i32;
        let mut i = 0;
        while i < np - 2 {
            let p0 = pts_unique[i as usize];
            let mut n = i;
            if remove_colinear
                && shapes_unique[i as usize] == SHAPES_ARE_PT
                && shapes_unique[i as usize + 1] == SHAPES_ARE_PT
            {
                while n < np - 2 && {
                    let s = Seg::new(p0, pts_unique[n as usize + 2]);
                    s.line_distance(pts_unique[n as usize + 1], false) <= 1
                        || s.collinear(&Seg::new(p0, pts_unique[n as usize + 1]))
                } {
                    n += 1;
                }
            }
            self.points.push(p0);
            self.shapes.push(shapes_unique[i as usize]);
            if n > i {
                i = n;
            }
            if n == np - 2 {
                self.points.push(pts_unique[np as usize - 1]);
                self.shapes.push(shapes_unique[np as usize - 1]);
                return self;
            }
            i += 1;
        }
        if np > 1 {
            self.points.push(pts_unique[np as usize - 2]);
            self.shapes.push(shapes_unique[np as usize - 2]);
        }
        self.points.push(pts_unique[np as usize - 1]);
        self.shapes.push(shapes_unique[np as usize - 1]);
        self
    }

    pub fn transform_to_polygon(&self, buffer: &mut ShapePolySet, _error: i32, _error_loc: ErrorLoc) {
        buffer.add_outline(self);
    }
}

pub struct PointInsideTracker {
    point: V2,
    last_point: V2,
    first_point: V2,
    state: i32,
    count: i32,
}

impl PointInsideTracker {
    pub fn new(point: V2) -> PointInsideTracker {
        PointInsideTracker {
            point,
            last_point: V2::ZERO,
            first_point: V2::ZERO,
            state: 0,
            count: 0,
        }
    }

    fn cross_state(&mut self, ip: V2, ip_next: V2) -> bool {
        let m = self.point;
        let d = f64::from(ip.x.wrapping_sub(m.x)) * f64::from(ip_next.y.wrapping_sub(m.y))
            - f64::from(ip_next.x.wrapping_sub(m.x)) * f64::from(ip.y.wrapping_sub(m.y));
        if d == 0.0 {
            self.state = -1;
            return false;
        }
        if (d > 0.0) == (ip_next.y > ip.y) {
            self.state = 1 - self.state;
        }
        true
    }

    fn process_vertex(&mut self, ip: V2, ip_next: V2) -> bool {
        let m = self.point;
        if ip_next.y == m.y && (ip_next.x == m.x || (ip.y == m.y && ((ip_next.x > m.x) == (ip.x < m.x)))) {
            self.state = -1;
            return false;
        }
        if (ip.y < m.y) != (ip_next.y < m.y) {
            if ip.x >= m.x {
                if ip_next.x > m.x {
                    self.state = 1 - self.state;
                } else if !self.cross_state(ip, ip_next) {
                    return false;
                }
            } else if ip_next.x > m.x && !self.cross_state(ip, ip_next) {
                return false;
            }
        }
        true
    }

    pub fn add_polyline(&mut self, polyline: &ShapeLineChain) {
        if self.count == 0 {
            self.last_point = polyline.cpoint(0);
            self.first_point = polyline.cpoint(0);
        }
        self.count += polyline.point_count();
        for i in 1..polyline.point_count() {
            let p = polyline.cpoint(i);
            if !self.process_vertex(self.last_point, p) {
                return;
            }
            self.last_point = p;
        }
    }

    pub fn is_inside(&mut self) -> bool {
        self.process_vertex(self.last_point, self.first_point);
        self.state > 0
    }
}

pub fn simplify_points(points: &[V2], shapes: &PointShapes, closed: bool, tolerance: i32) -> (Vec<V2>, PointShapes) {
    let n = points.len();
    let mut new_points = Vec::with_capacity(n);
    let mut new_shapes = PointShapes::default();
    let mut start_idx = 0;
    while start_idx < n {
        new_points.push(points[start_idx]);
        new_shapes.push(shapes[start_idx]);
        if !closed && start_idx == n - 2 {
            break;
        }
        let mut end_idx = (start_idx + 2) % n;
        let mut can_simplify = true;
        while can_simplify && end_idx != start_idx && (end_idx > start_idx || closed) {
            let mut test_idx = (start_idx + 1) % n;
            while test_idx != end_idx {
                if shapes[start_idx].0 != SHAPE_IS_PT || shapes[test_idx].0 != SHAPE_IS_PT || shapes[end_idx].0 != SHAPE_IS_PT {
                    can_simplify = false;
                    break;
                }
                if !test_segment_hit(points[test_idx], points[start_idx], points[end_idx], tolerance) {
                    can_simplify = false;
                    break;
                }
                test_idx = (test_idx + 1) % n;
            }
            if can_simplify {
                end_idx = (end_idx + 1) % n;
            }
        }
        if end_idx == (start_idx + 2) % n {
            start_idx += 1;
        } else {
            let new_start_idx = (end_idx + n - 1) % n;
            if new_start_idx <= start_idx {
                break;
            }
            start_idx = new_start_idx;
        }
    }
    if new_points.len() == 1 {
        new_points.push(*points.last().unwrap());
        new_shapes.push(shapes[shapes.len() - 1]);
    }
    if !closed && points.last() != new_points.last() {
        new_points.push(*points.last().unwrap());
        new_shapes.push(shapes[shapes.len() - 1]);
    }
    (new_points, new_shapes)
}
