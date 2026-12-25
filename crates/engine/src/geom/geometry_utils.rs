// Port of KiCad 10.0.8 libs/kimath/src/geometry/geometry_utils.cpp and include/geometry/geometry_utils.h.

use std::cell::Cell;
use std::f64::consts::PI;

use super::box2::Box2I;
use super::eda_angle::EdaAngle;
use super::shape::ShapeRef;
use super::shape_line_chain::ShapeLineChain;
use super::shape_rect::ShapeRect;
use super::shape_simple::ShapeSimple;
use super::util::ki_round;
use super::vector2d::{V2, V2L};

const MIN_SEGCOUNT_FOR_CIRCLE: i32 = 8;

pub fn get_arc_to_segment_count(radius: i32, error_max: i32, arc_angle: EdaAngle) -> i32 {
    let radius = 1.max(radius);
    let error_max = 1.max(error_max);
    let rel_error = f64::from(error_max) / f64::from(radius);
    let mut arc_increment = 180.0 / PI * (1.0 - rel_error).acos() * 2.0;
    arc_increment = (360.0 / f64::from(MIN_SEGCOUNT_FOR_CIRCLE)).min(arc_increment);
    let seg_count = ki_round(arc_angle.as_degrees().abs() / arc_increment);
    seg_count.max(2)
}

pub fn circle_to_end_segment_delta_radius(radius: i32, seg_count: i32) -> i32 {
    let seg_count = if seg_count <= 2 { 3 } else { seg_count };
    let alpha = PI / f64::from(seg_count);
    ki_round((f64::from(radius) * (1.0 - 1.0 / alpha.cos())).abs())
}

thread_local! {
    static DISABLE_ARC_CORRECTION: Cell<bool> = const { Cell::new(false) };
}

pub struct DisableArcRadiusCorrection;

impl DisableArcRadiusCorrection {
    pub fn new() -> DisableArcRadiusCorrection {
        DISABLE_ARC_CORRECTION.with(|flag| flag.set(true));
        DisableArcRadiusCorrection
    }
}

impl Drop for DisableArcRadiusCorrection {
    fn drop(&mut self) {
        DISABLE_ARC_CORRECTION.with(|flag| flag.set(false));
    }
}

pub fn get_circle_to_poly_correction(max_error: i32) -> i32 {
    if DISABLE_ARC_CORRECTION.with(Cell::get) { 0 } else { max_error }
}

pub fn get_vector_snapped45(v: V2, only45: bool) -> V2 {
    let mut new_vec = v;
    let abs_vec = V2::new(v.x.wrapping_abs(), v.y.wrapping_abs());
    if !only45 && i64::from(abs_vec.x) > i64::from(abs_vec.y) * 2 {
        new_vec.y = 0;
    } else if !only45 && i64::from(abs_vec.y) > i64::from(abs_vec.x) * 2 {
        new_vec.x = 0;
    } else if abs_vec.x > abs_vec.y {
        new_vec.y = f64::from(v.x).copysign(f64::from(v.y)) as i32;
    } else {
        new_vec.x = f64::from(v.y).copysign(f64::from(v.x)) as i32;
    }
    new_vec
}

pub fn get_vector_snapped90(v: V2) -> V2 {
    let mut new_vec = v;
    if v.x.wrapping_abs() >= v.y.wrapping_abs() {
        new_vec.y = 0;
    } else {
        new_vec.x = 0;
    }
    new_vec
}

pub fn get_clamped_coords_l(coords: V2L, padding: u32) -> V2 {
    let max = i64::from(i32::MAX) - i64::from(padding);
    let min = -max;
    V2::new(coords.x.clamp(min, max) as i32, coords.y.clamp(min, max) as i32)
}

fn clip_out_code(clip_box: &Box2I, x: i32, y: i32) -> i32 {
    let mut code = if y < clip_box.y() {
        2
    } else if y > clip_box.bottom() {
        1
    } else {
        0
    };
    if x < clip_box.x() {
        code |= 4;
    } else if x > clip_box.right() {
        code |= 8;
    }
    code
}

pub fn clip_line(clip_box: &Box2I, x1: &mut i32, y1: &mut i32, x2: &mut i32, y2: &mut i32) -> bool {
    let mut outcode1 = clip_out_code(clip_box, *x1, *y1);
    let mut outcode2 = clip_out_code(clip_box, *x2, *y2);
    while outcode1 != 0 || outcode2 != 0 {
        if outcode1 & outcode2 != 0 {
            return true;
        }
        let thisoutcode = if outcode1 != 0 { outcode1 } else { outcode2 };
        let (x, y);
        let (lx1, ly1, lx2, ly2) = (i64::from(*x1), i64::from(*y1), i64::from(*x2), i64::from(*y2));
        if thisoutcode & 1 != 0 {
            y = clip_box.bottom();
            x = (lx1 + (lx2 - lx1) * (i64::from(y) - ly1) / (ly2 - ly1)) as i32;
        } else if thisoutcode & 2 != 0 {
            y = clip_box.y();
            x = (lx1 + (lx2 - lx1) * (i64::from(y) - ly1) / (ly2 - ly1)) as i32;
        } else if thisoutcode & 8 != 0 {
            x = clip_box.right();
            y = (ly1 + (ly2 - ly1) * (i64::from(x) - lx1) / (lx2 - lx1)) as i32;
        } else {
            x = clip_box.x();
            y = (ly1 + (ly2 - ly1) * (i64::from(x) - lx1) / (lx2 - lx1)) as i32;
        }
        if thisoutcode == outcode1 {
            *x1 = x;
            *y1 = y;
            outcode1 = clip_out_code(clip_box, *x1, *y1);
        } else {
            *x2 = x;
            *y2 = y;
            outcode2 = clip_out_code(clip_box, *x2, *y2);
        }
    }
    false
}

pub fn box_hit_test_poly(hitter: &ShapeLineChain, hittee: &Box2I, hittee_contained: bool) -> bool {
    let rect = ShapeRect::from_box(hittee);
    shape_hit_test(hitter, ShapeRef::Rect(&rect), hittee_contained)
}

pub fn box_hit_test_poly_rotated(hitter: &ShapeLineChain, hittee: &Box2I, rotation: EdaAngle, rotation_centre: V2, hittee_contained: bool) -> bool {
    if rotation.is_zero() {
        return box_hit_test_poly(hitter, hittee, hittee_contained);
    }
    if rotation.is_cardinal() {
        return box_hit_test_poly(hitter, &hittee.bounding_box_rotated(rotation_centre, rotation), hittee_contained);
    }
    let mut shape = ShapeSimple::new();
    shape.append(hittee.origin());
    shape.append(V2::new(hittee.right(), hittee.top()));
    shape.append(hittee.end());
    shape.append(V2::new(hittee.left(), hittee.bottom()));
    shape.rotate(rotation, rotation_centre);
    shape_hit_test(hitter, ShapeRef::Simple(&shape), hittee_contained)
}

pub fn shape_hit_test(hitter: &ShapeLineChain, hittee: ShapeRef<'_>, hittee_contained: bool) -> bool {
    let area = ShapeRef::LineChain(hitter);
    let intersects_any = || (0..hitter.segment_count()).any(|i| hittee.collide_seg(&hitter.csegment(i), 0, None, None));
    if !hitter.is_closed() {
        return intersects_any();
    }
    if !hittee_contained {
        return hittee.collide(&area, 0, None, None);
    }
    let collides_all = match hittee {
        ShapeRef::Compound(compound) => compound.shapes().iter().all(|subshape| subshape.as_ref().collide(&area, 0, None, None)),
        _ => hittee.collide(&area, 0, None, None),
    };
    collides_all && !intersects_any()
}
