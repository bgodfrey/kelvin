// Port of KiCad 10.0.8 libs/kimath/include/geometry/shape_rect.h and src/geometry/shape_rect.cpp.

use super::box2::Box2I;
use super::eda_angle::EdaAngle;
use super::roundrect::RoundRect;
use super::seg::Seg;
use super::shape::{ErrorLoc, ARC_HIGH_DEF};
use super::shape_line_chain::ShapeLineChain;
use super::shape_poly_set::ShapePolySet;
use super::trigo::rotate_point_around;
use super::vector2d::{ECOORD_MAX, V2};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShapeRect {
    p0: V2,
    w: i32,
    h: i32,
    radius: i32,
}

impl ShapeRect {
    pub fn new(x0: i32, y0: i32, w: i32, h: i32) -> ShapeRect {
        ShapeRect { p0: V2::new(x0, y0), w, h, radius: 0 }
    }

    pub fn from_pos_size(p0: V2, w: i32, h: i32) -> ShapeRect {
        ShapeRect { p0, w, h, radius: 0 }
    }

    pub fn from_corners(p0: V2, p1: V2) -> ShapeRect {
        ShapeRect { p0, w: p1.x.wrapping_sub(p0.x), h: p1.y.wrapping_sub(p0.y), radius: 0 }
    }

    pub fn from_box(b: &Box2I) -> ShapeRect {
        ShapeRect { p0: b.position(), w: b.width() as i32, h: b.height() as i32, radius: 0 }
    }

    pub fn bbox(&self, clearance: i32) -> Box2I {
        Box2I::from_size(
            V2::new(self.p0.x - clearance, self.p0.y - clearance),
            V2::new(self.w + 2 * clearance, self.h + 2 * clearance),
        )
    }

    pub fn diagonal(&self) -> i32 {
        V2::new(self.w, self.h).euclidean_norm()
    }

    pub fn minor_dimension(&self) -> i32 {
        self.w.min(self.h)
    }

    pub fn centre(&self) -> V2 {
        self.bbox(0).centre()
    }

    pub fn collide_seg(&self, seg: &Seg, clearance: i32, actual: Option<&mut i32>, location: Option<&mut V2>) -> bool {
        if self.radius > 0 {
            return self.outline().collide_seg(seg, clearance, actual, location);
        }
        let bbox = self.bbox(0);
        for end in [seg.a, seg.b] {
            if bbox.contains(end) {
                if let Some(l) = location {
                    *l = end;
                }
                if let Some(a) = actual {
                    *a = 0;
                }
                return true;
            }
        }
        let p0 = self.p0;
        let corners = [
            V2::new(p0.x, p0.y),
            V2::new(p0.x, p0.y + self.h),
            V2::new(p0.x + self.w, p0.y + self.h),
            V2::new(p0.x + self.w, p0.y),
            V2::new(p0.x, p0.y),
        ];
        let mut closest_dist_sq = ECOORD_MAX;
        let mut nearest = V2::ZERO;
        let want_location = location.is_some();
        for i in 0..4 {
            let side = Seg::new(corners[i], corners[i + 1]);
            let dist_sq = side.squared_distance_seg(seg);
            if dist_sq < closest_dist_sq {
                if want_location {
                    nearest = side.nearest_point_seg(seg);
                }
                closest_dist_sq = dist_sq;
            } else if want_location && dist_sq == closest_dist_sq {
                let near = side.nearest_point_seg(seg);
                if (near - seg.a).squared_euclidean_norm() < (nearest - seg.a).squared_euclidean_norm() {
                    nearest = near;
                }
            }
        }
        if closest_dist_sq == 0 || closest_dist_sq < Seg::square(clearance) {
            if let Some(a) = actual {
                *a = (closest_dist_sq as f64).sqrt() as i32;
            }
            if let Some(l) = location {
                *l = nearest;
            }
            return true;
        }
        false
    }

    pub fn collide_point(&self, p: V2, clearance: i32, actual: Option<&mut i32>, location: Option<&mut V2>) -> bool {
        self.collide_seg(&Seg::new(p, p), clearance, actual, location)
    }

    pub fn get_position(&self) -> V2 {
        self.p0
    }

    pub fn get_size(&self) -> V2 {
        V2::new(self.w, self.h)
    }

    pub fn width(&self) -> i32 {
        self.w
    }

    pub fn height(&self) -> i32 {
        self.h
    }

    pub fn radius(&self) -> i32 {
        self.radius
    }

    pub fn set_radius(&mut self, radius: i32) {
        self.radius = radius;
    }

    pub fn move_by(&mut self, v: V2) {
        self.p0 += v;
    }

    pub fn rotate(&mut self, angle: EdaAngle, center: V2) {
        let mut c1 = self.p0;
        let mut c2 = self.p0 + V2::new(self.w, self.h);
        rotate_point_around(&mut c1, center, angle);
        rotate_point_around(&mut c2, center, angle);
        self.p0 = V2::new(c1.x.min(c2.x), c1.y.min(c2.y));
        self.w = c2.x.wrapping_sub(c1.x).wrapping_abs();
        self.h = c2.y.wrapping_sub(c1.y).wrapping_abs();
    }

    pub fn outline(&self) -> ShapeLineChain {
        let mut buffer = ShapePolySet::new();
        self.transform_to_polygon(&mut buffer, ARC_HIGH_DEF, ErrorLoc::Inside);
        buffer.coutline(0).clone()
    }

    pub fn format(&self) -> String {
        format!("SHAPE_RECT( {}, {}, {}, {}, {});", self.p0.x, self.p0.y, self.w, self.h, self.radius)
    }

    pub fn transform_to_polygon(&self, buffer: &mut ShapePolySet, error: i32, _error_loc: ErrorLoc) {
        if self.radius > 0 {
            let rr = RoundRect::new(*self, self.radius, false);
            rr.transform_to_polygon(buffer, error);
            return;
        }
        let idx = buffer.new_outline();
        let outline = buffer.outline_mut(idx);
        let p0 = self.p0;
        outline.append(p0, false);
        outline.append(V2::new(p0.x + self.w, p0.y), false);
        outline.append(V2::new(p0.x + self.w, p0.y + self.h), false);
        outline.append(V2::new(p0.x, p0.y + self.h), false);
        outline.set_closed(true);
    }

    pub fn normalize(&mut self) {
        if self.w < 0 {
            self.w = -self.w;
            self.p0.x -= self.w;
        }
        if self.h < 0 {
            self.h = -self.h;
            self.p0.y -= self.h;
        }
    }
}
