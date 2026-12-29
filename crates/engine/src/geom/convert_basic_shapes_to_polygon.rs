// Port of KiCad 10.0.8 libs/kimath/src/convert_basic_shapes_to_polygon.cpp.

use std::f64::consts::{PI, SQRT_2};

use super::arc_chord_params::ArcChordParams;
use super::eda_angle::{ANGLE_0, ANGLE_90, ANGLE_180, ANGLE_360, EdaAngle, FULL_CIRCLE};
use super::geometry_utils::{circle_to_end_segment_delta_radius, get_arc_to_segment_count, get_circle_to_poly_correction};
use super::seg::Seg;
use super::shape::ErrorLoc;
use super::shape_line_chain::ShapeLineChain;
use super::shape_poly_set::ShapePolySet;
use super::trigo::rotate_point;
use super::util::ki_round;
use super::vector2d::V2;

pub const RECT_NO_CHAMFER: i32 = 0;
pub const RECT_CHAMFER_TOP_LEFT: i32 = 1;
pub const RECT_CHAMFER_TOP_RIGHT: i32 = 2;
pub const RECT_CHAMFER_BOTTOM_LEFT: i32 = 4;
pub const RECT_CHAMFER_BOTTOM_RIGHT: i32 = 8;
pub const RECT_CHAMFER_ALL: i32 =
    RECT_CHAMFER_BOTTOM_RIGHT | RECT_CHAMFER_BOTTOM_LEFT | RECT_CHAMFER_TOP_RIGHT | RECT_CHAMFER_TOP_LEFT;

fn circle_seg_count(radius: i32, error: i32, min_seg_count: i32) -> i32 {
    let num_segs = get_arc_to_segment_count(radius, error, FULL_CIRCLE).max(min_seg_count);
    (num_segs + 7) / 8 * 8
}

fn corrected_radius(radius: i32, num_segs: i32, error_loc: ErrorLoc) -> i32 {
    if error_loc == ErrorLoc::Outside {
        let actual_delta_radius = circle_to_end_segment_delta_radius(radius, num_segs);
        return radius + get_circle_to_poly_correction(actual_delta_radius);
    }
    radius
}

pub fn transform_circle_to_line_chain(
    buffer: &mut ShapeLineChain,
    center: V2,
    radius: i32,
    error: i32,
    error_loc: ErrorLoc,
    min_seg_count: i32,
) {
    let num_segs = circle_seg_count(radius, error, min_seg_count);
    let delta = ANGLE_360 / f64::from(num_segs);
    let radius = corrected_radius(radius, num_segs, error_loc);
    let mut angle = delta / 2.0;
    while angle < ANGLE_360 {
        let mut corner_position = V2::new(radius, 0);
        rotate_point(&mut corner_position, angle);
        corner_position += center;
        buffer.append_xy(corner_position.x, corner_position.y);
        angle += delta;
    }
    buffer.set_closed(true);
}

pub fn transform_circle_to_polygon(buffer: &mut ShapePolySet, center: V2, radius: i32, error: i32, error_loc: ErrorLoc) {
    transform_circle_to_polygon_min_segs(buffer, center, radius, error, error_loc, 0);
}

pub fn transform_circle_to_polygon_min_segs(
    buffer: &mut ShapePolySet,
    center: V2,
    radius: i32,
    error: i32,
    error_loc: ErrorLoc,
    min_seg_count: i32,
) {
    let num_segs = circle_seg_count(radius, error, min_seg_count);
    let delta = ANGLE_360 / f64::from(num_segs);
    let radius = corrected_radius(radius, num_segs, error_loc);
    buffer.new_outline();
    let mut angle = delta / 2.0;
    while angle < ANGLE_360 {
        let mut corner_position = V2::new(radius, 0);
        rotate_point(&mut corner_position, angle);
        corner_position += center;
        buffer.append_xy(corner_position.x, corner_position.y, -1, -1, false);
        angle += delta;
    }
    let mut corner_position = V2::new(radius, 0);
    rotate_point(&mut corner_position, delta / 2.0);
    corner_position += center;
    buffer.append_xy(corner_position.x, corner_position.y, -1, -1, false);
}

pub fn transform_oval_to_polygon(
    buffer: &mut ShapePolySet,
    start: V2,
    end: V2,
    width: i32,
    error: i32,
    error_loc: ErrorLoc,
    min_seg_count: i32,
) {
    let radius = width / 2;
    let num_segs = circle_seg_count(radius, error, min_seg_count);
    let delta = ANGLE_360 / f64::from(num_segs);
    let radius = corrected_radius(radius, num_segs, error_loc);
    let mut endp = end - start;
    let mut startp = start;
    let mut polyshape = ShapePolySet::new();
    polyshape.new_outline();
    if endp.x < 0 {
        endp = start - end;
        startp = end;
    }
    let delta_angle = EdaAngle::from_vector(endp);
    let seg_len = endp.euclidean_norm();
    if error_loc == ErrorLoc::Inside && radius >= 100 {
        let mut arc_points = Vec::with_capacity(num_segs as usize);
        let mut angle = delta / 2.0;
        while angle < ANGLE_180 {
            let mut corner = V2::new(0, radius);
            rotate_point(&mut corner, angle);
            corner.x = corner.x.wrapping_add(seg_len);
            arc_points.push(corner);
            angle += delta;
        }
        let upper_len = arc_points.len();
        let mut angle = delta / 2.0;
        while angle < ANGLE_180 {
            let mut corner = V2::new(0, -radius);
            rotate_point(&mut corner, angle);
            arc_points.push(corner);
            angle += delta;
        }
        let mut polyshape = ShapePolySet::new();
        polyshape.new_outline();
        let chain = polyshape.outline_mut(0);
        chain.reserve_points((num_segs + 4) as usize);
        for p in arc_points[..upper_len].iter().rev() {
            chain.append_xy(p.x, p.y);
        }
        chain.append_xy(seg_len, radius);
        chain.append_xy(0, radius);
        for p in arc_points[upper_len..].iter().rev() {
            chain.append_xy(p.x, p.y);
        }
        chain.append_xy(0, -radius);
        chain.append_xy(seg_len, -radius);
        chain.rotate(-delta_angle, V2::ZERO);
        chain.move_by(startp);
        buffer.append_set(&polyshape);
        return;
    }
    polyshape.append_xy(seg_len, radius, -1, -1, false);
    let mut angle = delta / 2.0;
    while angle < ANGLE_180 {
        let mut corner = V2::new(0, radius);
        rotate_point(&mut corner, angle);
        corner.x = corner.x.wrapping_add(seg_len);
        polyshape.append_xy(corner.x, corner.y, -1, -1, false);
        angle += delta;
    }
    polyshape.append_xy(seg_len, -radius, -1, -1, false);
    polyshape.append_xy(0, -radius, -1, -1, false);
    let mut angle = delta / 2.0;
    while angle < ANGLE_180 {
        let mut corner = V2::new(0, -radius);
        rotate_point(&mut corner, angle);
        polyshape.append_xy(corner.x, corner.y, -1, -1, false);
        angle += delta;
    }
    polyshape.append_xy(0, radius, -1, -1, false);
    let mut bbox = ShapePolySet::new();
    bbox.new_outline();
    let halfwidth = width / 2;
    bbox.append_xy((-radius).wrapping_sub(2), halfwidth, -1, -1, false);
    bbox.append_xy((-radius).wrapping_sub(2), -halfwidth, -1, -1, false);
    bbox.append_xy(radius.wrapping_add(seg_len).wrapping_add(2), -halfwidth, -1, -1, false);
    bbox.append_xy(radius.wrapping_add(seg_len).wrapping_add(2), halfwidth, -1, -1, false);
    polyshape.boolean_intersection(&bbox);
    polyshape.rotate(-delta_angle, V2::ZERO);
    polyshape.move_by(startp);
    buffer.append_set(&polyshape);
}

#[derive(Clone, Copy, Debug)]
pub struct RoundedCorner {
    pub position: V2,
    pub radius: i32,
}

impl RoundedCorner {
    pub fn new(x: i32, y: i32) -> RoundedCorner {
        RoundedCorner { position: V2::new(x, y), radius: 0 }
    }

    pub fn with_radius(x: i32, y: i32, radius: i32) -> RoundedCorner {
        RoundedCorner { position: V2::new(x, y), radius }
    }
}

pub fn corner_list_to_polygon(
    outline: &mut ShapePolySet,
    corners: &[RoundedCorner],
    inflate: i32,
    error: i32,
    error_loc: ErrorLoc,
) {
    outline.new_outline();
    let mut incoming = corners[0].position - corners[corners.len() - 1].position;
    let count = corners.len();
    for n in 0..count {
        let cur = corners[n];
        let next = corners[(n + 1) % count];
        let outgoing = next.position - cur.position;
        if inflate == 0 && cur.radius == 0 {
            outline.append(cur.position, -1, -1);
        } else {
            let mut corner_position = cur.position;
            let mut radius = cur.radius;
            let mut end_angle;
            let tan_angle2;
            if (incoming.x == 0 && outgoing.y == 0) || (incoming.y == 0 && outgoing.x == 0) {
                end_angle = ANGLE_90;
                tan_angle2 = 1.0;
            } else {
                let cos_num = f64::from(incoming.x) * f64::from(outgoing.x) + f64::from(incoming.y) * f64::from(outgoing.y);
                let cos_den = f64::from(incoming.euclidean_norm()) * f64::from(outgoing.euclidean_norm());
                let angle = (cos_num / cos_den).acos();
                tan_angle2 = ((PI - angle) / 2.0).tan();
                end_angle = EdaAngle::radians(angle);
            }
            if inflate != 0 && tan_angle2 != 0.0 {
                radius += inflate;
                corner_position += incoming.resize((f64::from(inflate) / tan_angle2) as i32)
                    + incoming.perpendicular().resize(-inflate);
            }
            let num_segs = 16.max(get_arc_to_segment_count(radius, error, FULL_CIRCLE));
            let ang_delta = ANGLE_360 / f64::from(num_segs);
            let mut last_seg = end_angle;
            if last_seg > ANGLE_0 {
                while last_seg > ang_delta {
                    last_seg -= ang_delta;
                }
            } else {
                while last_seg < -ang_delta {
                    last_seg += ang_delta;
                }
            }
            let mut ang_pos = if last_seg.is_zero() { ang_delta } else { (ang_delta + last_seg) / 2.0 };
            let arc_transition_distance = if tan_angle2 > 0.0 { f64::from(radius) / tan_angle2 } else { 0.0 };
            let mut arc_start = corner_position - incoming.resize(arc_transition_distance as i32);
            let arc_center = arc_start + incoming.perpendicular().resize(radius);
            let arc_end;
            let arc_start_origin;
            if error_loc == ErrorLoc::Inside {
                arc_end = Seg::new(corner_position, arc_center).reflect_point(arc_start);
                arc_start_origin = arc_start - arc_center;
                outline.append(arc_start, -1, -1);
            } else {
                let actual_delta_radius = circle_to_end_segment_delta_radius(radius, num_segs);
                let radius_extend = get_circle_to_poly_correction(actual_delta_radius);
                arc_start += incoming.perpendicular().resize(-radius_extend);
                arc_start_origin = arc_start - arc_center;
                let outline_in = Seg::new(corner_position - incoming, corner_position);
                let mut prev_pt = arc_start;
                let mut end = corner_position;
                while ang_pos < end_angle {
                    let mut pt = arc_start_origin;
                    rotate_point(&mut pt, -ang_pos);
                    pt += arc_center;
                    ang_pos += ang_delta;
                    if outline_in.side(pt) > 0 {
                        let Some(intersect) = outline_in.intersect_lines(&Seg::new(prev_pt, pt)) else {
                            return;
                        };
                        outline.append(intersect, -1, -1);
                        outline.append(pt, -1, -1);
                        end = Seg::new(corner_position, arc_center).reflect_point(intersect);
                        break;
                    }
                    end_angle -= ang_delta;
                    prev_pt = pt;
                }
                arc_end = end;
            }
            while ang_pos < end_angle {
                let mut pt = arc_start_origin;
                rotate_point(&mut pt, -ang_pos);
                outline.append(pt + arc_center, -1, -1);
                ang_pos += ang_delta;
            }
            outline.append(arc_end, -1, -1);
        }
        incoming = outgoing;
    }
}

pub fn corner_list_remove_duplicates(corners: &mut Vec<RoundedCorner>) {
    let mut prev = corners[0].position;
    for pos in (0..corners.len()).rev() {
        if corners[pos].position == prev {
            corners.remove(pos);
        } else {
            prev = corners[pos].position;
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn transform_trapezoid_to_polygon(
    buffer: &mut ShapePolySet,
    position: V2,
    size: V2,
    rotation: EdaAngle,
    delta_x: i32,
    delta_y: i32,
    inflate: i32,
    error: i32,
    error_loc: ErrorLoc,
) {
    let mut outline = ShapePolySet::new();
    let mut size = size / 2.0;
    let mut corners: Vec<RoundedCorner> = Vec::new();
    let mut delta_x = delta_x;
    let mut delta_y = delta_y;
    let mut inflate = inflate;
    if inflate < 0 {
        if delta_x == 0 && delta_y == 0 {
            size.x = 1.max(size.x + inflate);
            size.y = 1.max(size.y + inflate);
        } else if delta_x != 0 {
            let slope = f64::from(delta_x) / f64::from(size.x);
            let y_shrink = ki_round((f64::from(size.x).hypot(f64::from(delta_x)) * f64::from(inflate)) / f64::from(size.x));
            size.y = 1.max(size.y + y_shrink);
            size.x = 1.max(size.x + inflate);
            delta_x = ki_round(f64::from(size.x) * slope);
            if delta_x > size.y {
                corners.push(RoundedCorner::new(-size.x, -size.y - delta_x));
                corners.push(RoundedCorner::new(ki_round(f64::from(size.y) / slope), 0));
                corners.push(RoundedCorner::new(-size.x, size.y + delta_x));
            }
        } else {
            let slope = f64::from(delta_y) / f64::from(size.y);
            let x_shrink = ki_round((f64::from(size.y).hypot(f64::from(delta_y)) * f64::from(inflate)) / f64::from(size.y));
            size.x = 1.max(size.x + x_shrink);
            size.y = 1.max(size.y + inflate);
            delta_y = ki_round(f64::from(size.y) * slope);
            if delta_y > size.x {
                corners.push(RoundedCorner::new(0, -ki_round(f64::from(size.x) / slope)));
                corners.push(RoundedCorner::new(size.x + delta_y, size.y));
                corners.push(RoundedCorner::new(-size.x - delta_y, size.y));
            }
        }
        inflate = 0;
    }
    if corners.is_empty() {
        corners.push(RoundedCorner::new(-size.x + delta_y, -size.y - delta_x));
        corners.push(RoundedCorner::new(size.x - delta_y, -size.y + delta_x));
        corners.push(RoundedCorner::new(size.x + delta_y, size.y - delta_x));
        corners.push(RoundedCorner::new(-size.x - delta_y, size.y + delta_x));
        if delta_y.abs() == size.x.abs() || delta_x.abs() == size.y.abs() {
            corner_list_remove_duplicates(&mut corners);
        }
    }
    corner_list_to_polygon(&mut outline, &corners, inflate, error, error_loc);
    if !rotation.is_zero() {
        outline.rotate(rotation, V2::ZERO);
    }
    outline.move_by(position);
    buffer.append_set(&outline);
}

#[allow(clippy::too_many_arguments)]
pub fn transform_round_chamfered_rect_to_polygon(
    buffer: &mut ShapePolySet,
    position: V2,
    size_full: V2,
    rotation: EdaAngle,
    corner_radius: i32,
    chamfer_ratio: f64,
    chamfer_corners: i32,
    inflate: i32,
    error: i32,
    error_loc: ErrorLoc,
) {
    let mut outline = ShapePolySet::new();
    let mut size = size_full / 2.0;
    let chamfer_cnt = (chamfer_corners as u8).count_ones();
    let mut chamfer_deduct = 0.0;
    let mut corner_radius = corner_radius;
    let mut inflate = inflate;
    if inflate < 0 {
        size.x = 1.max(size.x + inflate);
        size.y = 1.max(size.y + inflate);
        chamfer_deduct = f64::from(inflate) * (2.0 - SQRT_2);
        corner_radius = 0.max(corner_radius + inflate);
        inflate = 0;
    }
    let mut corners = vec![
        RoundedCorner::with_radius(-size.x, -size.y, corner_radius),
        RoundedCorner::with_radius(size.x, -size.y, corner_radius),
        RoundedCorner::with_radius(size.x, size.y, corner_radius),
        RoundedCorner::with_radius(-size.x, size.y, corner_radius),
    ];
    if chamfer_corners != 0 {
        let shorter_side = size_full.x.min(size_full.y);
        let chamfer = 0.max(ki_round(chamfer_ratio * f64::from(shorter_side) + chamfer_deduct));
        let cham_id = [RECT_CHAMFER_TOP_LEFT, RECT_CHAMFER_TOP_RIGHT, RECT_CHAMFER_BOTTOM_RIGHT, RECT_CHAMFER_BOTTOM_LEFT];
        let sign = [0, 1, -1, 0, 0, -1, 1, 0];
        let mut pos = 0usize;
        for (cc, id) in cham_id.iter().enumerate() {
            let cc = cc as i32;
            if chamfer_corners & id != 0 {
                corners[pos].radius = 0;
                if chamfer != 0 {
                    corners.insert(pos + 1, corners[pos]);
                    corners[pos].position.x += sign[((2 * cc) & 7) as usize] * chamfer;
                    corners[pos].position.y += sign[((2 * cc - 2) & 7) as usize] * chamfer;
                    corners[pos + 1].position.x += sign[((2 * cc + 1) & 7) as usize] * chamfer;
                    corners[pos + 1].position.y += sign[((2 * cc - 1) & 7) as usize] * chamfer;
                    pos += 1;
                }
            }
            pos += 1;
        }
        if chamfer_cnt > 1 && 2 * chamfer >= shorter_side {
            corner_list_remove_duplicates(&mut corners);
        }
    }
    corner_list_to_polygon(&mut outline, &corners, inflate, error, error_loc);
    if !rotation.is_zero() {
        outline.rotate(rotation, V2::ZERO);
    }
    outline.move_by(position);
    buffer.append_set(&outline);
}

pub fn convert_arc_to_polyline(
    polyline: &mut ShapeLineChain,
    start: V2,
    mid: V2,
    end: V2,
    accuracy: f64,
    error_loc: ErrorLoc,
    radial_offset: f64,
) -> i32 {
    let mut params = ArcChordParams::default();
    if !params.compute(start, mid, end) {
        polyline.append(start, false);
        if end != start {
            polyline.append(end, false);
        }
        return 0;
    }
    let arc_angle = params.arc_angle();
    if arc_angle <= 0.0 {
        polyline.append(start, false);
        polyline.append(end, false);
        return 0;
    }
    let max_coord = f64::from(i32::MAX);
    let append_point = |polyline: &mut ShapeLineChain, alpha: f64, effective_radius: f64| -> bool {
        let u_offset = effective_radius * alpha.sin();
        let n_offset = params.center_offset() - effective_radius * alpha.cos();
        let x = params.mid_x() + params.ux() * u_offset + params.nx() * n_offset;
        let y = params.mid_y() + params.uy() * u_offset + params.ny() * n_offset;
        if !x.is_finite() || !y.is_finite() || x.abs() > max_coord || y.abs() > max_coord {
            polyline.clear();
            polyline.append(start, false);
            polyline.append(end, false);
            return false;
        }
        polyline.append_xy(ki_round(x), ki_round(y));
        true
    };
    let effective_radius = params.radius() + radial_offset;
    let arc_angle_eda = EdaAngle::radians(arc_angle);
    let mut n = 2;
    let radius_for_seg = ki_round(effective_radius.abs().min(max_coord));
    if f64::from(radius_for_seg) >= accuracy {
        n = get_arc_to_segment_count(radius_for_seg, accuracy as i32, arc_angle_eda) + 1;
    }
    let half_angle = arc_angle / 2.0;
    let delta = arc_angle / f64::from(n);
    if error_loc == ErrorLoc::Inside {
        for i in 0..=n {
            if !append_point(polyline, -half_angle + delta * f64::from(i), effective_radius) {
                return 0;
            }
        }
    } else {
        let seg360 = ki_round(f64::from(n) * 360.0 / arc_angle_eda.as_degrees()).wrapping_abs();
        if seg360 <= 0 {
            for i in 0..=n {
                if !append_point(polyline, -half_angle + delta * f64::from(i), effective_radius) {
                    return 0;
                }
            }
            return n;
        }
        let delta_radius = circle_to_end_segment_delta_radius(radius_for_seg, seg360);
        let error_radius = effective_radius + f64::from(delta_radius);
        if !append_point(polyline, -half_angle, effective_radius) {
            return 0;
        }
        for i in 0..n {
            if !append_point(polyline, -half_angle + delta * (f64::from(i) + 0.5), error_radius) {
                return 0;
            }
        }
        if !append_point(polyline, half_angle, effective_radius) {
            return 0;
        }
    }
    n
}

pub fn convert_arc_to_polyline_center(
    polyline: &mut ShapeLineChain,
    center: V2,
    radius: i32,
    start_angle: EdaAngle,
    arc_angle: EdaAngle,
    accuracy: f64,
    error_loc: ErrorLoc,
) -> i32 {
    let mut n = 2;
    if f64::from(radius) >= accuracy {
        n = get_arc_to_segment_count(radius, accuracy as i32, arc_angle) + 1;
    }
    let delta = arc_angle / f64::from(n);
    let at = |r: i32, a: EdaAngle| {
        (ki_round(f64::from(center.x) + f64::from(r) * a.cos()), ki_round(f64::from(center.y) + f64::from(r) * a.sin()))
    };
    if error_loc == ErrorLoc::Inside {
        let mut rot = start_angle;
        for _ in 0..=n {
            let (x, y) = at(radius, rot);
            polyline.append_xy(x, y);
            rot += delta;
        }
    } else {
        let seg360 = ki_round(f64::from(n) * 360.0 / arc_angle.as_degrees()).wrapping_abs();
        let actual_delta_radius = circle_to_end_segment_delta_radius(radius, seg360);
        let error_radius = radius + actual_delta_radius;
        let (x, y) = at(radius, start_angle);
        polyline.append_xy(x, y);
        let mut rot = start_angle + delta / 2.0;
        for _ in 0..n {
            let (x, y) = at(error_radius, rot);
            polyline.append_xy(x, y);
            rot += delta;
        }
        let (x, y) = at(radius, start_angle + arc_angle);
        polyline.append_xy(x, y);
    }
    n
}

pub fn transform_arc_to_polygon(
    buffer: &mut ShapePolySet,
    start: V2,
    mid: V2,
    end: V2,
    width: i32,
    error: i32,
    error_loc: ErrorLoc,
) {
    let start_to_end = Seg::new(start, end);
    let distance_to_mid = start_to_end.distance(mid);
    if distance_to_mid <= 1 {
        transform_oval_to_polygon(buffer, start, end, width + distance_to_mid, error, error_loc, 0);
        return;
    }
    let start_to_mid = mid - start;
    let start_to_end_vec = end - start;
    let cross = i64::from(start_to_mid.x) * i64::from(start_to_end_vec.y) - i64::from(start_to_mid.y) * i64::from(start_to_end_vec.x);
    let (mut p0, mut p1) = (start, end);
    if cross < 0 {
        std::mem::swap(&mut p0, &mut p1);
    }
    let mut params = ArcChordParams::default();
    if !params.compute(p0, mid, p1) {
        transform_oval_to_polygon(buffer, start, end, width, error, error_loc, 0);
        return;
    }
    let start_angle = params.start_angle();
    let end_angle = params.end_angle();
    let radial_offset = width / 2;
    let arc_inner_radius = params.radius() - f64::from(radial_offset);
    let error_loc_inner = if error_loc == ErrorLoc::Inside { ErrorLoc::Outside } else { ErrorLoc::Inside };
    let error_loc_outer = if error_loc == ErrorLoc::Inside { ErrorLoc::Inside } else { ErrorLoc::Outside };
    let mut polyshape = ShapePolySet::new();
    polyshape.new_outline();
    let outline = polyshape.outline_mut(0);
    let err = f64::from(error);
    convert_arc_to_polyline_center(outline, p0, radial_offset, start_angle - ANGLE_180, ANGLE_180, err, error_loc);
    convert_arc_to_polyline(outline, p0, mid, p1, err, error_loc_outer, f64::from(radial_offset));
    convert_arc_to_polyline_center(outline, p1, radial_offset, end_angle, ANGLE_180, err, error_loc);
    if arc_inner_radius > 0.0 {
        convert_arc_to_polyline(outline, p1, mid, p0, err, error_loc_inner, -f64::from(radial_offset));
    }
    buffer.append_set(&polyshape);
}

pub fn transform_ring_to_polygon(
    buffer: &mut ShapePolySet,
    centre: V2,
    radius: i32,
    width: i32,
    error: i32,
    error_loc: ErrorLoc,
) {
    let inner_radius = radius - (width / 2);
    let outer_radius = inner_radius + width;
    if inner_radius <= 0 {
        transform_circle_to_polygon(buffer, centre, radius + (width / 2), error, error_loc);
        return;
    }
    let mut ring = ShapePolySet::new();
    transform_circle_to_polygon(&mut ring, centre, outer_radius, error, error_loc);
    ring.new_hole(-1);
    let inner_err_loc = if error_loc == ErrorLoc::Outside { ErrorLoc::Inside } else { ErrorLoc::Outside };
    transform_circle_to_line_chain(ring.hole_mut(0, 0), centre, inner_radius, error, inner_err_loc, 0);
    ring.fracture(true);
    buffer.append_set(&ring);
}
