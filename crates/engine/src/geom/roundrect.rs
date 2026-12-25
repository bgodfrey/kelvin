// Port of KiCad 10.0.8 libs/kimath/include/geometry/roundrect.h and src/geometry/roundrect.cpp.

use super::box2::Box2I;
use super::direction45::Directions;
use super::eda_angle::ANGLE_360;
use super::shape_arc::ShapeArc;
use super::shape_poly_set::ShapePolySet;
use super::shape_rect::ShapeRect;
use super::shape_utils::{get_point, make_arc_cw180, make_arc_cw90};
use super::vector2d::V2;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RoundRect {
    rect: ShapeRect,
    radius: i32,
}

fn make_corner_arc_cw90(rect: &ShapeRect, radius: i32, dir: Directions) -> ShapeArc {
    make_arc_cw90(get_point(rect, dir, 0), radius, dir)
}

fn make_side_arc_cw180(rect: &ShapeRect, radius: i32, dir: Directions) -> ShapeArc {
    make_arc_cw180(get_point(rect, dir, 0), radius, dir)
}

impl RoundRect {
    pub fn new(rect: ShapeRect, radius: i32, normalize_on_create: bool) -> RoundRect {
        let mut rr = RoundRect { rect, radius };
        if normalize_on_create {
            rr.rect.normalize();
        }
        let min_radius = rr.rect.minor_dimension().wrapping_abs() / 2;
        if rr.radius > min_radius {
            rr.radius = min_radius;
        }
        if rr.radius < 0 {
            rr.radius = 0;
        }
        rr
    }

    pub fn width(&self) -> i32 {
        self.rect.width()
    }

    pub fn height(&self) -> i32 {
        self.rect.height()
    }

    pub fn get_position(&self) -> V2 {
        self.rect.get_position()
    }

    pub fn bbox(&self) -> Box2I {
        self.rect.bbox(0)
    }

    pub fn transform_to_polygon(&self, buffer: &mut ShapePolySet, max_error_in: i32) {
        let max_error = max_error_in / 5;
        let mut tmp = ShapePolySet::new();
        let idx = tmp.new_outline();
        let w = self.rect.width();
        let h = self.rect.height();
        if w < 0 || h < 0 {
            let norm_rr = RoundRect::new(self.rect, self.radius, true);
            norm_rr.transform_to_polygon(buffer, max_error_in);
            return;
        }
        let r = self.radius;
        let x_edge = w - 2 * r;
        let y_edge = h - 2 * r;
        if x_edge < 0 || y_edge < 0 || r < 0 || w <= 0 || h <= 0 {
            return;
        }
        let p0 = self.rect.get_position();
        let outline = tmp.outline_mut(idx);
        if r == 0 {
            outline.append(p0, false);
            outline.append(p0 + V2::new(w, 0), false);
            outline.append(p0 + V2::new(w, h), false);
            outline.append(p0 + V2::new(0, h), false);
        } else if x_edge == 0 && y_edge == 0 {
            outline.append_arc_with_error(&ShapeArc::from_center(p0 + V2::new(r, r), p0 + V2::new(0, r), ANGLE_360, 0), max_error);
        } else {
            let inner_rect = ShapeRect::from_pos_size(p0 + V2::new(r, r), x_edge, y_edge);
            if x_edge > 0 {
                outline.append(p0 + V2::new(r, 0), false);
                outline.append(p0 + V2::new(r + x_edge, 0), false);
                if y_edge > 0 {
                    outline.append_arc_with_error(&make_corner_arc_cw90(&inner_rect, r, Directions::NE), max_error);
                    outline.append(p0 + V2::new(w, r + y_edge), false);
                    outline.append_arc_with_error(&make_corner_arc_cw90(&inner_rect, r, Directions::SE), max_error);
                } else {
                    outline.append_arc_with_error(&make_side_arc_cw180(&inner_rect, r, Directions::E), max_error);
                }
                outline.append(p0 + V2::new(r, h), false);
                if y_edge > 0 {
                    outline.append_arc_with_error(&make_corner_arc_cw90(&inner_rect, r, Directions::SW), max_error);
                    outline.append(p0 + V2::new(0, r), false);
                    outline.append_arc_with_error(&make_corner_arc_cw90(&inner_rect, r, Directions::NW), max_error);
                } else {
                    outline.append_arc_with_error(&make_side_arc_cw180(&inner_rect, r, Directions::W), max_error);
                }
            } else {
                outline.append(p0 + V2::new(0, r), false);
                outline.append_arc_with_error(&make_side_arc_cw180(&inner_rect, r, Directions::N), max_error);
                outline.append(p0 + V2::new(w, r + y_edge), false);
                outline.append_arc_with_error(&make_side_arc_cw180(&inner_rect, r, Directions::S), max_error);
            }
        }
        outline.set_closed(true);
        *buffer = tmp;
    }
}
