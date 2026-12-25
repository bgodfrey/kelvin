// Port of KiCad 10.0.8 libs/kimath/include/geometry/shape_circle.h.

use super::box2::Box2I;
use super::circle::Circle;
use super::convert_basic_shapes_to_polygon::transform_circle_to_polygon;
use super::eda_angle::EdaAngle;
use super::seg::Seg;
use super::shape::ErrorLoc;
use super::shape_poly_set::ShapePolySet;
use super::trigo::rotate_point_around;
use super::vector2d::V2;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ShapeCircle {
    circle: Circle,
}

impl ShapeCircle {
    pub const fn new(center: V2, radius: i32) -> ShapeCircle {
        ShapeCircle { circle: Circle::new(center, radius) }
    }

    pub fn bbox(&self, clearance: i32) -> Box2I {
        let rc = V2::new(self.circle.radius + clearance, self.circle.radius + clearance);
        Box2I::from_size(self.circle.center - rc, rc * 2)
    }

    pub fn collide_seg(&self, seg: &Seg, clearance: i32, actual: Option<&mut i32>, location: Option<&mut V2>) -> bool {
        let min_dist = clearance.wrapping_add(self.circle.radius);
        let pn = seg.nearest_point(self.circle.center);
        let dist_sq = (pn - self.circle.center).squared_euclidean_norm();
        if dist_sq == 0 || dist_sq < Seg::square(min_dist) {
            if let Some(l) = location {
                let pts = self.circle.intersect_seg(seg);
                *l = if !pts.is_empty() && dist_sq == 0 { pts[0] } else { pn };
            }
            if let Some(a) = actual {
                *a = 0.max((dist_sq as f64).sqrt() as i32 - self.circle.radius);
            }
            return true;
        }
        false
    }

    pub fn collide_point(&self, p: V2, clearance: i32, actual: Option<&mut i32>, location: Option<&mut V2>) -> bool {
        self.collide_seg(&Seg::new(p, p), clearance, actual, location)
    }

    pub fn set_radius(&mut self, radius: i32) {
        self.circle.radius = radius;
    }

    pub fn set_center(&mut self, center: V2) {
        self.circle.center = center;
    }

    pub fn radius(&self) -> i32 {
        self.circle.radius
    }

    pub fn center(&self) -> V2 {
        self.circle.center
    }

    pub fn circle(&self) -> Circle {
        self.circle
    }

    pub fn move_by(&mut self, v: V2) {
        self.circle.center += v;
    }

    pub fn rotate(&mut self, angle: EdaAngle, center: V2) {
        rotate_point_around(&mut self.circle.center, center, angle);
    }

    pub fn format(&self, cplusplus: bool) -> String {
        if cplusplus {
            format!(
                "SHAPE_CIRCLE( VECTOR2I( {}, {}), {}); ",
                self.circle.center.x, self.circle.center.y, self.circle.radius
            )
        } else {
            format!("shape 3 {} {} {}", self.circle.center.x, self.circle.center.y, self.circle.radius)
        }
    }

    pub fn transform_to_polygon(&self, buffer: &mut ShapePolySet, error: i32, error_loc: ErrorLoc) {
        transform_circle_to_polygon(buffer, self.circle.center, self.circle.radius, error, error_loc);
    }
}
