// Port of KiCad 10.0.8 libs/kimath/src/geometry/corner_operations.cpp and include/geometry/corner_operations.h.

use super::circle::Circle;
use super::eda_angle::{ANGLE_90, ANGLE_180, EdaAngle};
use super::geometry_utils::get_arc_to_segment_count;
use super::half_line::HalfLine;
use super::seg::Seg;
use super::shape_arc::ShapeArc;
use super::shape_line_chain::ShapeLineChain;
use super::shape_poly_set::{Polygon, ShapePolySet};
use super::shape_utils::{get_other_end, get_shared_endpoint};
use super::trigo::get_rotated_around;
use super::util::ki_round;
use super::vector2d::V2;
use super::vector_utils::points_are_in_same_direction;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChamferParams {
    pub chamfer_setback_a: i32,
    pub chamfer_setback_b: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChamferResult {
    pub chamfer: Seg,
    pub updated_seg_a: Option<Seg>,
    pub updated_seg_b: Option<Seg>,
}

#[derive(Debug, Clone)]
pub struct DogboneResult {
    pub arc: ShapeArc,
    pub updated_seg_a: Option<Seg>,
    pub updated_seg_b: Option<Seg>,
    pub small_arc_mouth: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CornerMode {
    Chamfered,
    Filleted,
}

fn get_bisector_of_corner_segments(seg_a: &Seg, seg_b: &Seg, length: i32) -> Seg {
    let corner = get_shared_endpoint(seg_a, seg_b).expect("segments share an endpoint");
    let get_seg_vector_pointing_away_from = |seg: &Seg, point: V2| {
        let dist_a = (seg.a - point).euclidean_norm();
        let dist_b = (seg.b - point).euclidean_norm();
        if dist_a < dist_b { seg.b - seg.a } else { seg.a - seg.b }
    };
    let max_len = seg_a.length().max(seg_b.length());
    let a_vec_outward = get_seg_vector_pointing_away_from(seg_a, corner).resize(max_len);
    let b_vec_outward = get_seg_vector_pointing_away_from(seg_b, corner).resize(max_len);
    let bisector_outward = a_vec_outward + b_vec_outward;
    Seg::new(corner, corner + bisector_outward.resize(length))
}

pub fn compute_chamfer_points(seg_a: &Seg, seg_b: &Seg, chamfer_params: &ChamferParams) -> Option<ChamferResult> {
    let line_a_setback = chamfer_params.chamfer_setback_a;
    let line_b_setback = chamfer_params.chamfer_setback_b;
    if line_a_setback == 0 && line_b_setback == 0 {
        return None;
    }
    if seg_a.length() < line_a_setback || seg_b.length() < line_b_setback {
        return None;
    }
    let corner = get_shared_endpoint(seg_a, seg_b)?;
    let a_end_pt = get_other_end(seg_a, corner);
    let b_end_pt = get_other_end(seg_b, corner);
    let setback_a = Seg::new(corner, corner + (a_end_pt - corner).resize(line_a_setback));
    let setback_b = Seg::new(corner, corner + (b_end_pt - corner).resize(line_b_setback));
    let chamfer = Seg::new(setback_a.b, setback_b.b);
    let new_a = (a_end_pt != chamfer.a).then(|| Seg::new(a_end_pt, chamfer.a));
    let new_b = (b_end_pt != chamfer.b).then(|| Seg::new(b_end_pt, chamfer.b));
    Some(ChamferResult { chamfer, updated_seg_a: new_a, updated_seg_b: new_b })
}

const S_EPSILON: f64 = 8.0;

pub fn compute_dogbone(seg_a: &Seg, seg_b: &Seg, dogbone_radius: i32, add_slots: bool) -> Option<DogboneResult> {
    let corner = get_shared_endpoint(seg_a, seg_b)?;
    if seg_a.angle(seg_b).is_horizontal() {
        return None;
    }
    let bisector = get_bisector_of_corner_segments(seg_a, seg_b, dogbone_radius);
    let dogbone_center = bisector.b;
    let circle = Circle::new(dogbone_center, dogbone_radius);
    let seg_a_intersections = circle.intersect_seg(seg_a);
    let seg_b_intersections = circle.intersect_seg(seg_b);
    let get_point_not_on_corner = |intersections: &[V2]| intersections.iter().copied().find(|&pt| corner.distance(pt) > S_EPSILON);
    let pt_on_seg_a = get_point_not_on_corner(&seg_a_intersections)?;
    let pt_on_seg_b = get_point_not_on_corner(&seg_b_intersections)?;
    let arc = ShapeArc::new(pt_on_seg_a, corner, pt_on_seg_b, 0);
    let other_pt_a = get_other_end(seg_a, corner);
    let other_pt_b = get_other_end(seg_b, corner);
    let angle_epsilon = EdaAngle::degrees(1e-3);
    let small_arc_mouth = arc.central_angle().abs() > ANGLE_180 + angle_epsilon;
    if !small_arc_mouth || !add_slots {
        return Some(DogboneResult {
            arc,
            updated_seg_a: (other_pt_a != pt_on_seg_a).then(|| Seg::new(other_pt_a, pt_on_seg_a)),
            updated_seg_b: (other_pt_b != pt_on_seg_b).then(|| Seg::new(other_pt_b, pt_on_seg_b)),
            small_arc_mouth,
        });
    }
    let mut slot_arc = ShapeArc::new(
        get_rotated_around(corner, dogbone_center, ANGLE_90),
        corner,
        get_rotated_around(corner, dogbone_center, -ANGLE_90),
        0,
    );
    if !points_are_in_same_direction(slot_arc.p0(), arc.p0(), dogbone_center) {
        slot_arc.reverse();
    }
    let arc_extension_a = HalfLine::new(slot_arc.p0(), slot_arc.p0() + (dogbone_center - corner));
    let arc_extension_b = HalfLine::new(slot_arc.p1(), slot_arc.p1() + (dogbone_center - corner));
    let ext_a_intersect = arc_extension_a.intersect_seg(seg_a)?;
    let ext_b_intersect = arc_extension_b.intersect_seg(seg_b)?;
    Some(DogboneResult {
        arc: slot_arc,
        updated_seg_a: (other_pt_a != ext_a_intersect).then(|| Seg::new(other_pt_a, ext_a_intersect)),
        updated_seg_b: (other_pt_b != ext_b_intersect).then(|| Seg::new(other_pt_b, ext_b_intersect)),
        small_arc_mouth,
    })
}

fn fillet_corner(new_contour: &mut ShapeLineChain, x1: i32, y1: i32, a: (f64, f64), b: (f64, f64), distance: u32, error_max: i32) {
    let (xa, ya) = a;
    let (xb, yb) = b;
    let lena = xa.hypot(ya);
    let lenb = xb.hypot(yb);
    let cosine = (xa * xb + ya * yb) / (lena * lenb);
    let mut radius = f64::from(distance);
    let denom = (2.0 / (1.0 + cosine) - 1.0).sqrt();
    if denom.is_infinite() {
        return;
    }
    if 0.5 * lena * denom < radius {
        radius = 0.5 * lena * denom;
    }
    if 0.5 * lenb * denom < radius {
        radius = 0.5 * lenb * denom;
    }
    let mut k = radius / (0.5 * (1.0 - cosine)).sqrt();
    let lenab = ((xa / lena + xb / lenb) * (xa / lena + xb / lenb) + (ya / lena + yb / lenb) * (ya / lena + yb / lenb)).sqrt();
    let xc = f64::from(x1) + k * (xa / lena + xb / lenb) / lenab;
    let yc = f64::from(y1) + k * (ya / lena + yb / lenb) / lenab;
    k = radius / (2.0 / (1.0 + cosine) - 1.0).sqrt();
    let xs = f64::from(x1) + k * xa / lena - xc;
    let ys = f64::from(y1) + k * ya / lena - yc;
    let xe = f64::from(x1) + k * xb / lenb - xc;
    let ye = f64::from(y1) + k * yb / lenb - yc;
    let argument = ((xs * xe + ys * ye) / (radius * radius)).clamp(-1.0, 1.0);
    let arc_angle = argument.acos();
    let segments = get_arc_to_segment_count(radius as i32, error_max, EdaAngle::radians(arc_angle));
    let mut delta_angle = arc_angle / f64::from(segments);
    let start_angle = (-ys).atan2(xs);
    if xa * yb - ya * xb <= 0.0 {
        delta_angle *= -1.0;
    }
    let mut nx = xc + xs;
    let mut ny = yc + ys;
    if nx.is_nan() || ny.is_nan() {
        return;
    }
    new_contour.append(V2::new(ki_round(nx), ki_round(ny)), false);
    let mut prev_x = ki_round(nx);
    let mut prev_y = ki_round(ny);
    for j in 0..segments {
        nx = xc + (start_angle + f64::from(j + 1) * delta_angle).cos() * radius;
        ny = yc - (start_angle + f64::from(j + 1) * delta_angle).sin() * radius;
        if nx.is_nan() || ny.is_nan() {
            continue;
        }
        if ki_round(nx) != prev_x || ki_round(ny) != prev_y {
            new_contour.append(V2::new(ki_round(nx), ki_round(ny)), false);
            prev_x = ki_round(nx);
            prev_y = ki_round(ny);
        }
    }
}

impl ShapePolySet {
    fn chamfer_fillet_polygon(&mut self, mode: CornerMode, distance: u32, index: i32, error_max: i32) -> Polygon {
        self.remove_null_segments();
        let current_poly = self.cpolygon(index).clone();
        if distance == 0 {
            return current_poly;
        }
        let mut new_poly = Polygon::new();
        for curr_contour in &current_poly {
            let mut new_contour = ShapeLineChain::new();
            let count = curr_contour.point_count();
            for curr_vertex in 0..count {
                let x1 = curr_contour.cpoint(curr_vertex).x;
                let y1 = curr_contour.cpoint(curr_vertex).y;
                let prev_vertex = if curr_vertex == 0 { count - 1 } else { curr_vertex - 1 };
                let next_vertex = if curr_vertex == count - 1 { 0 } else { curr_vertex + 1 };
                let xa = f64::from(curr_contour.cpoint(prev_vertex).x.wrapping_sub(x1));
                let ya = f64::from(curr_contour.cpoint(prev_vertex).y.wrapping_sub(y1));
                let xb = f64::from(curr_contour.cpoint(next_vertex).x.wrapping_sub(x1));
                let yb = f64::from(curr_contour.cpoint(next_vertex).y.wrapping_sub(y1));
                if (xa + xb).abs() < f64::EPSILON && (ya + yb).abs() < f64::EPSILON {
                    continue;
                }
                if mode == CornerMode::Chamfered {
                    let lena = xa.hypot(ya);
                    let lenb = xb.hypot(yb);
                    let mut d = f64::from(distance);
                    if 0.5 * lena < d {
                        d = 0.5 * lena;
                    }
                    if 0.5 * lenb < d {
                        d = 0.5 * lenb;
                    }
                    let nx1 = ki_round(d * xa / lena);
                    let ny1 = ki_round(d * ya / lena);
                    new_contour.append(V2::new(x1 + nx1, y1 + ny1), false);
                    let nx2 = ki_round(d * xb / lenb);
                    let ny2 = ki_round(d * yb / lenb);
                    new_contour.append(V2::new(x1 + nx2, y1 + ny2), false);
                } else {
                    fillet_corner(&mut new_contour, x1, y1, (xa, ya), (xb, yb), distance, error_max);
                }
            }
            new_contour.set_closed(true);
            new_poly.push(new_contour);
        }
        new_poly
    }

    pub fn chamfer_polygon(&mut self, distance: u32, index: i32) -> Polygon {
        self.chamfer_fillet_polygon(CornerMode::Chamfered, distance, index, 0)
    }

    pub fn fillet_polygon(&mut self, radius: u32, error_max: i32, index: i32) -> Polygon {
        self.chamfer_fillet_polygon(CornerMode::Filleted, radius, index, error_max)
    }

    pub fn chamfer(&mut self, distance: i32) -> ShapePolySet {
        let mut chamfered = ShapePolySet::new();
        for idx in 0..self.outline_count() {
            let poly = self.chamfer_polygon(distance as u32, idx);
            chamfered.add_polygon(&poly);
        }
        chamfered
    }

    pub fn fillet(&mut self, radius: i32, error_max: i32) -> ShapePolySet {
        let mut filleted = ShapePolySet::new();
        for idx in 0..self.outline_count() {
            let poly = self.fillet_polygon(radius as u32, error_max, idx);
            filleted.add_polygon(&poly);
        }
        filleted
    }
}
