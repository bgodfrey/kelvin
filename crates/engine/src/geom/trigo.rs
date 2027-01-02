// Port of KiCad 10.0.8 libs/kimath/src/trigo.cpp.

use std::f64::consts::{FRAC_1_SQRT_2, PI};

use super::eda_angle::{ANGLE_0, ANGLE_90, ANGLE_180, ANGLE_270, ANGLE_360, EdaAngle};
use super::seg::Seg;
use super::util::ki_round;
use super::vector2d::{V2, V2D};

pub fn is_point_on_segment(seg_start: V2, seg_end: V2, test_point: V2) -> bool {
    let vect_seg = seg_end - seg_start;
    let vect_point = test_point - seg_start;
    if i64::from(vect_seg.x) * i64::from(vect_point.y) - i64::from(vect_seg.y) * i64::from(vect_point.x) != 0 {
        return false;
    }
    if (i64::from(vect_seg.x) * i64::from(vect_point.x) + i64::from(vect_seg.y) * i64::from(vect_point.y))
        < (i64::from(vect_point.x) * i64::from(vect_point.x) + i64::from(vect_point.y) * i64::from(vect_point.y))
    {
        return false;
    }
    true
}

pub fn segment_intersects_segment(
    p1_l1: V2,
    p2_l1: V2,
    p1_l2: V2,
    p2_l2: V2,
    intersection_point: Option<&mut V2>,
) -> bool {
    let dx_a = i64::from(p2_l1.x) - i64::from(p1_l1.x);
    let dy_a = i64::from(p2_l1.y) - i64::from(p1_l1.y);
    let dx_b = i64::from(p2_l2.x) - i64::from(p1_l2.x);
    let dy_b = i64::from(p2_l2.y) - i64::from(p1_l2.y);
    let dx_ab = i64::from(p1_l2.x) - i64::from(p1_l1.x);
    let dy_ab = i64::from(p1_l2.y) - i64::from(p1_l1.y);
    let mut den = dy_a * dx_b - dy_b * dx_a;
    if den == 0 {
        return false;
    }
    let mut num_a = dy_ab * dx_b - dy_b * dx_ab;
    let mut num_b = dy_ab * dx_a - dy_a * dx_ab;
    if let Some(p) = intersection_point {
        *p = p1_l1;
        p.x = p.x.wrapping_add(ki_round(dx_a as f64 * num_a as f64 / den as f64));
        p.y = p.y.wrapping_add(ki_round(dy_a as f64 * num_b as f64 / den as f64));
    }
    if den < 0 {
        den = -den;
        num_a = -num_a;
        num_b = -num_b;
    }
    !(num_a < 0 || num_b < 0 || num_a > den || num_b > den)
}

pub fn test_segment_hit(ref_point: V2, start: V2, end: V2, dist: i32) -> bool {
    let mut xmin = start.x;
    let mut xmax = end.x;
    let mut ymin = start.y;
    let mut ymax = end.y;
    let delta = start - ref_point;
    if xmax < xmin {
        std::mem::swap(&mut xmax, &mut xmin);
    }
    if ymax < ymin {
        std::mem::swap(&mut ymax, &mut ymin);
    }
    if ymin.wrapping_sub(ref_point.y) > dist || ref_point.y.wrapping_sub(ymax) > dist {
        return false;
    }
    if xmin.wrapping_sub(ref_point.x) > dist || ref_point.x.wrapping_sub(xmax) > dist {
        return false;
    }
    if start.x == end.x && ref_point.y > ymin && ref_point.y < ymax {
        return delta.x.wrapping_abs() <= dist;
    }
    if start.y == end.y && ref_point.x > xmin && ref_point.x < xmax {
        return delta.y.wrapping_abs() <= dist;
    }
    Seg::new(start, end).squared_distance(ref_point) < Seg::square(dist + 1)
}

pub fn calc_arc_mid(start: V2, end: V2, center: V2, min_arc_angle: bool) -> V2 {
    let start_angle = EdaAngle::from_vector(start - center);
    let end_angle = EdaAngle::from_vector(end - center);
    let mut mid_point_rot_angle = (start_angle - end_angle).normalized180() / 2.0;
    if !min_arc_angle {
        mid_point_rot_angle += ANGLE_180;
    }
    get_rotated_around(start, center, mid_point_rot_angle)
}

pub fn rotate_point(p: &mut V2, angle: EdaAngle) {
    let angle = angle.normalized();
    let pt = if angle == ANGLE_0 {
        *p
    } else if angle == ANGLE_90 {
        V2::new(p.y, p.x.wrapping_neg())
    } else if angle == ANGLE_180 {
        V2::new(p.x.wrapping_neg(), p.y.wrapping_neg())
    } else if angle == ANGLE_270 {
        V2::new(p.y.wrapping_neg(), p.x)
    } else {
        let sinus = angle.sin();
        let cosinus = angle.cos();
        V2::new(
            ki_round((f64::from(p.y) * sinus) + (f64::from(p.x) * cosinus)),
            ki_round((f64::from(p.y) * cosinus) - (f64::from(p.x) * sinus)),
        )
    };
    *p = pt;
}

pub fn rotate_point_around(p: &mut V2, centre: V2, angle: EdaAngle) {
    let mut o = *p - centre;
    rotate_point(&mut o, angle);
    *p = o + centre;
}

pub fn get_rotated(v: V2, angle: EdaAngle) -> V2 {
    let mut r = v;
    rotate_point(&mut r, angle);
    r
}

pub fn get_rotated_around(v: V2, centre: V2, angle: EdaAngle) -> V2 {
    let mut r = v;
    rotate_point_around(&mut r, centre, angle);
    r
}

pub fn rotate_point_d(p: &mut V2D, angle: EdaAngle) {
    let angle = angle.normalized();
    let pt = if angle == ANGLE_0 {
        *p
    } else if angle == ANGLE_90 {
        V2D::new(p.y, -p.x)
    } else if angle == ANGLE_180 {
        V2D::new(-p.x, -p.y)
    } else if angle == ANGLE_270 {
        V2D::new(-p.y, p.x)
    } else {
        let sinus = angle.sin();
        let cosinus = angle.cos();
        V2D::new((p.y * sinus) + (p.x * cosinus), (p.y * cosinus) - (p.x * sinus))
    };
    *p = pt;
}

pub fn rotate_point_d_around(p: &mut V2D, centre: V2D, angle: EdaAngle) {
    let mut o = *p - centre;
    rotate_point_d(&mut o, angle);
    *p = o + centre;
}

pub fn calc_arc_center_angle(start: V2D, end: V2D, angle: EdaAngle) -> V2D {
    let mut angle = angle;
    let mut start = start;
    let mut end = end;
    if angle < ANGLE_0 {
        std::mem::swap(&mut start, &mut end);
        angle = -angle;
    }
    if angle > ANGLE_180 {
        std::mem::swap(&mut start, &mut end);
        angle = ANGLE_360 - angle;
    }
    let chord = (start - end).euclidean_norm();
    let r = (chord / 2.0) / (angle / 2.0).sin();
    let d_squared = r * r - chord * chord / 4.0;
    let mut d = 0.0;
    if d_squared > 0.0 {
        d = d_squared.sqrt();
    }
    let mut vec2 = (end - start).resize(d);
    let vc = (end - start).resize(chord / 2.0);
    rotate_point_d(&mut vec2, -ANGLE_90);
    start + vc + vec2
}

pub fn calc_arc_center_d(start: V2D, mid: V2D, end: V2D) -> V2D {
    const COINCIDENT_RADIUS: f64 = 5.0;
    let min_x = start.x.min(mid.x).min(end.x);
    let max_x = start.x.max(mid.x).max(end.x);
    let min_y = start.y.min(mid.y).min(end.y);
    let max_y = start.y.max(mid.y).max(end.y);
    if max_x - min_x < COINCIDENT_RADIUS && max_y - min_y < COINCIDENT_RADIUS {
        return V2D::new((start.x + mid.x + end.x) / 3.0, (start.y + mid.y + end.y) / 3.0);
    }
    let y_delta_21 = mid.y - start.y;
    let mut x_delta_21 = mid.x - start.x;
    let y_delta_32 = end.y - mid.y;
    let mut x_delta_32 = end.x - mid.x;
    if (x_delta_21 == 0.0 && y_delta_32 == 0.0) || (y_delta_21 == 0.0 && x_delta_32 == 0.0) {
        return V2D::new((start.x + end.x) / 2.0, (start.y + end.y) / 2.0);
    }
    if x_delta_21 == 0.0 {
        x_delta_21 = f64::EPSILON;
    }
    if x_delta_32 == 0.0 {
        x_delta_32 = -f64::EPSILON;
    }
    let mut a_slope = y_delta_21 / x_delta_21;
    let mut b_slope = y_delta_32 / x_delta_32;
    let da_slope = a_slope * V2D::new(0.5 / y_delta_21, 0.5 / x_delta_21).euclidean_norm();
    let db_slope = b_slope * V2D::new(0.5 / y_delta_32, 0.5 / x_delta_32).euclidean_norm();
    if a_slope == b_slope {
        if start == end {
            return V2D::new((start.x + mid.x) / 2.0, (start.y + mid.y) / 2.0);
        }
        a_slope += f64::EPSILON;
        b_slope -= f64::EPSILON;
    }
    if a_slope == 0.0 {
        a_slope = 1e-10;
    }
    if b_slope == 0.0 {
        b_slope = 1e-10;
    }
    let ab_slope_start_end_y = a_slope * b_slope * (start.y - end.y);
    let dab_slope_start_end_y = ab_slope_start_end_y
        * ((da_slope / a_slope * da_slope / a_slope)
            + (db_slope / b_slope * db_slope / b_slope)
            + (FRAC_1_SQRT_2 / (start.y - end.y) * FRAC_1_SQRT_2 / (start.y - end.y)))
            .sqrt();
    let b_slope_start_mid_x = b_slope * (start.x + mid.x);
    let db_slope_start_mid_x = b_slope_start_mid_x
        * ((db_slope / b_slope * db_slope / b_slope)
            + (FRAC_1_SQRT_2 / (start.x + mid.x) * FRAC_1_SQRT_2 / (start.x + mid.x)))
            .sqrt();
    let a_slope_mid_end_x = a_slope * (mid.x + end.x);
    let da_slope_mid_end_x = a_slope_mid_end_x
        * ((da_slope / a_slope * da_slope / a_slope)
            + (FRAC_1_SQRT_2 / (mid.x + end.x) * FRAC_1_SQRT_2 / (mid.x + end.x)))
            .sqrt();
    let twice_ba_slope_diff = 2.0 * (b_slope - a_slope);
    let dtwice_ba_slope_diff = 2.0 * (db_slope * db_slope + da_slope * da_slope).sqrt();
    let center_numerator_x = ab_slope_start_end_y + b_slope_start_mid_x - a_slope_mid_end_x;
    let d_center_numerator_x = (dab_slope_start_end_y * dab_slope_start_end_y
        + db_slope_start_mid_x * db_slope_start_mid_x
        + da_slope_mid_end_x * da_slope_mid_end_x)
        .sqrt();
    let center_x =
        (ab_slope_start_end_y + b_slope_start_mid_x - a_slope_mid_end_x) / twice_ba_slope_diff;
    let d_center_x = center_x
        * ((d_center_numerator_x / center_numerator_x * d_center_numerator_x
            / center_numerator_x)
            + (dtwice_ba_slope_diff / twice_ba_slope_diff * dtwice_ba_slope_diff
                / twice_ba_slope_diff))
            .sqrt();
    let center_numerator_y = (start.x + mid.x) / 2.0 - center_x;
    let d_center_numerator_y = (1.0 / 8.0 + d_center_x * d_center_x).sqrt();
    let center_first_term = center_numerator_y / a_slope;
    let dcenter_first_term_y = center_first_term
        * ((d_center_numerator_y / center_numerator_y * d_center_numerator_y
            / center_numerator_y)
            + (da_slope / a_slope * da_slope / a_slope))
            .sqrt();
    let center_y = center_first_term + (start.y + mid.y) / 2.0;
    let d_center_y = (dcenter_first_term_y * dcenter_first_term_y + 1.0 / 8.0).sqrt();
    let rounded100_center_x = ((center_x + 50.0) / 100.0).floor() * 100.0;
    let rounded100_center_y = ((center_y + 50.0) / 100.0).floor() * 100.0;
    let rounded10_center_x = ((center_x + 5.0) / 10.0).floor() * 10.0;
    let rounded10_center_y = ((center_y + 5.0) / 10.0).floor() * 10.0;
    if (rounded100_center_x - center_x).abs() < d_center_x
        && (rounded100_center_y - center_y).abs() < d_center_y
    {
        V2D::new(rounded100_center_x, rounded100_center_y)
    } else if (rounded10_center_x - center_x).abs() < d_center_x
        && (rounded10_center_y - center_y).abs() < d_center_y
    {
        V2D::new(rounded10_center_x, rounded10_center_y)
    } else {
        V2D::new(center_x, center_y)
    }
}

pub fn calc_arc_center(start: V2, mid: V2, end: V2) -> V2 {
    let c = calc_arc_center_d(start.to_v2d(), mid.to_v2d(), end.to_v2d());
    let lo = f64::from(i32::MIN + 100);
    let hi = f64::from(i32::MAX - 100);
    V2::new(ki_round(c.x.clamp(lo, hi)), ki_round(c.y.clamp(lo, hi)))
}

pub fn deg2rad(deg: f64) -> f64 {
    deg * PI / 180.0
}

pub fn intercepts_positive_x(start_angle: f64, end_angle: f64) -> bool {
    let mut end = end_angle;
    if start_angle > end_angle {
        end += 360.0;
    }
    start_angle < 360.0 && end > 360.0
}

pub fn intercepts_negative_x(start_angle: f64, end_angle: f64) -> bool {
    let mut end = end_angle;
    if start_angle > end_angle {
        end += 360.0;
    }
    start_angle < 180.0 && end > 180.0
}

pub(crate) fn arc_center_11(start: V2, mid: V2, end: V2) -> V2 {
    let point = |p: V2| (f64::from(p.x), f64::from(p.y));
    let ((ax, ay), (bx, by), (cx, cy)) = (point(start), point(mid), point(end));
    let coincident = |x: f64, y: f64| x * x + y * y < 4.0;
    let center = if ax.max(bx).max(cx) - ax.min(bx).min(cx) < 5.0 && ay.max(by).max(cy) - ay.min(by).min(cy) < 5.0 {
        ((ax + bx + cx) / 3.0, (ay + by + cy) / 3.0)
    } else if coincident(ax - bx, ay - by) || coincident(bx - cx, by - cy) {
        ((ax + cx) / 2.0, (ay + cy) / 2.0)
    } else if coincident(ax - cx, ay - cy) {
        ((ax + bx) / 2.0, (ay + by) / 2.0)
    } else {
        let relative = |p: V2| (i128::from(p.x) - i128::from(start.x), i128::from(p.y) - i128::from(start.y));
        let ((ux, uy), (vx, vy)) = (relative(mid), relative(end));
        let d = 2 * (ux * vy - vx * uy);
        if d == 0 {
            let scale = 1e17 / (cx - ax).hypot(cy - ay);
            ((ax + cx) / 2.0 + (cy - ay) * scale, (ay + cy) / 2.0 - (cx - ax) * scale)
        } else {
            let b2 = ux * ux + uy * uy;
            let c2 = vx * vx + vy * vy;
            let x = (i128::from(start.x) * d + b2 * vy - c2 * uy) as f64 / d as f64;
            let y = (i128::from(start.y) * d + c2 * ux - b2 * vx) as f64 / d as f64;
            let mut center = (x, y);
            if x.abs().max(y.abs()) < 9_007_199_254_740_992.0 {
                for grid in [100.0, 10.0] {
                    let snap = |v: f64| (v / grid + 0.5).floor() * grid;
                    let (sx, sy) = (snap(x), snap(y));
                    let radius = |x, y| V2D::new(sx - x, sy - y).euclidean_norm();
                    let (a, b, c) = (radius(ax, ay), radius(bx, by), radius(cx, cy));
                    if a.max(b).max(c) - a.min(b).min(c) <= 1.0 {
                        center = (sx, sy);
                        break;
                    }
                }
            }
            center
        }
    };
    let round = |v: f64| ki_round(v.clamp(f64::from(i32::MIN + 100), f64::from(i32::MAX - 100)));
    V2::new(round(center.0), round(center.1))
}
