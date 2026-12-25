// Port of KiCad 10.0.8 pcbnew/teardrop/teardrop_utils.cpp (computeCurvedForRoundShape, computeCurvedForRectShape,
// computeAnchorPoints, findAnchorPointsOnTrack and computeTeardropPolygon). Some calculations are derived from
// https://github.com/NilujePerchut/kicad_scripts/tree/master/teardrops.

use crate::font::bezier;
use crate::geom::convex_hull::build_convex_hull;
use crate::geom::eda_angle::{EdaAngle, ANGLE_0};
use crate::geom::seg::Seg;
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_line_chain::{Intersection, ShapeLineChain};
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::trigo::rotate_point;
use crate::geom::util::ki_round;
use crate::geom::{V2, V2D};

use super::super::board::Board;
use super::super::drc::describe::track_length;
use super::super::expr::item::ItemId;
use super::super::layer::PcbLayerId;
use super::super::padstack::{PadShape, Teardrop};
use super::super::shape_geom::geom_angle;
use super::super::units::mm_to_iu;
use super::utils::{anchor_polygon, get_width, hit_test, is_round, pad_of};
use super::{track_at, TdTrack, TeardropManager, STARTPOINT};

fn normalize_vector(vector: V2) -> V2D {
    let vect = V2D::from(vector);
    vect / vect.euclidean_norm()
}

fn truncated(x: f64, y: f64) -> V2 {
    V2::new(x as i32, y as i32)
}

fn std_max(a: f64, b: f64) -> f64 {
    if a < b { b } else { a }
}

fn std_min(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}

fn bezier_poly(start: V2, ctrl1: V2, ctrl2: V2, end: V2, max_error: i32) -> Vec<V2> {
    bezier::cubic_points([start, ctrl1, ctrl2, end], max_error)
}

fn compute_corner_tangent_control_point(anchor: V2, corner_center: V2, bias: f64, desired_dir: V2) -> V2 {
    let radial = anchor - corner_center;
    if radial.euclidean_norm() == 0 {
        return anchor;
    }
    let tangent1 = V2::new(radial.y, -radial.x);
    let tangent2 = V2::new(-radial.y, radial.x);
    let tangent = if tangent1.dot(desired_dir) > tangent2.dot(desired_dir) { tangent1 } else { tangent2 };
    anchor + tangent.resize(ki_round(bias))
}

fn is_point_on_oval_end(point: V2, pad_pos: V2, pad_size: V2, rotation: EdaAngle) -> Option<V2> {
    let mut local = point - pad_pos;
    rotate_point(&mut local, rotation);
    let (half_w, half_h) = (pad_size.x / 2, pad_size.y / 2);
    let radius = half_w.min(half_h);
    let mut arc_center = if half_w > half_h {
        let center_offset = half_w - radius;
        if local.x.abs() <= center_offset {
            return None;
        }
        V2::new(if local.x > 0 { center_offset } else { -center_offset }, 0)
    } else {
        let center_offset = half_h - radius;
        if local.y.abs() <= center_offset {
            return None;
        }
        V2::new(0, if local.y > 0 { center_offset } else { -center_offset })
    };
    rotate_point(&mut arc_center, -rotation);
    Some(arc_center + pad_pos)
}

fn is_point_on_rounded_corner(point: V2, pad_pos: V2, pad_size: V2, corner_radius: i32, rotation: EdaAngle) -> Option<V2> {
    let mut local = point - pad_pos;
    rotate_point(&mut local, rotation);
    let inner_half_w = pad_size.x / 2 - corner_radius;
    let inner_half_h = pad_size.y / 2 - corner_radius;
    if local.x.abs() <= inner_half_w || local.y.abs() <= inner_half_h {
        return None;
    }
    let mut corner_center =
        V2::new(if local.x > 0 { inner_half_w } else { -inner_half_w }, if local.y > 0 { inner_half_h } else { -inner_half_h });
    rotate_point(&mut corner_center, -rotation);
    Some(corner_center + pad_pos)
}

type Anchors = [V2; 5];

impl TeardropManager<'_> {
    #[allow(clippy::too_many_arguments)]
    fn compute_curved_for_round_shape(
        &self,
        board: &Board,
        params: &Teardrop,
        poly: &mut Vec<V2>,
        layer: PcbLayerId,
        track_half_width: i32,
        track_dir: V2D,
        other: ItemId,
        other_pos: V2,
        pts: &mut Anchors,
    ) {
        let max_error = self.max_error;
        let mut v_percent = params.best_width_ratio;
        let td_height = ki_round(f64::from(get_width(board, other, layer)) * v_percent);
        if params.max_width > 0 && params.max_width < td_height {
            v_percent *= f64::from(params.max_width) / f64::from(td_height);
        }
        let mut radius = get_width(board, other, layer) / 2;
        if radius == 0 {
            radius = 1;
        }
        let min_v_percent = f64::from(track_half_width) / f64::from(radius);
        let weaken = (v_percent - min_v_percent) / (1.0 - min_v_percent) / f64::from(radius);
        let mut on_circle = |index: usize| -> V2 {
            let vector = pts[index] - other_pos;
            let dist = f64::from(vector.euclidean_norm());
            if dist > 0.0 && (dist - f64::from(radius)).abs() > f64::from(max_error) {
                pts[index] = other_pos + vector.resize(radius);
                return pts[index] - other_pos;
            }
            vector
        };
        let vec_c = on_circle(2);
        let vec_e = on_circle(4);
        let bias_bc = 0.5 * f64::from(Seg::new(pts[1], pts[2]).length());
        let bias_ae = 0.5 * f64::from(Seg::new(pts[4], pts[0]).length());
        let tangent_c =
            truncated(f64::from(pts[2].x) - f64::from(vec_c.y) * bias_bc * weaken, f64::from(pts[2].y) + f64::from(vec_c.x) * bias_bc * weaken);
        let tangent_e =
            truncated(f64::from(pts[4].x) + f64::from(vec_e.y) * bias_ae * weaken, f64::from(pts[4].y) - f64::from(vec_e.x) * bias_ae * weaken);
        let tangent_b = truncated(f64::from(pts[1].x) - track_dir.x * bias_bc, f64::from(pts[1].y) - track_dir.y * bias_bc);
        let tangent_a = truncated(f64::from(pts[0].x) - track_dir.x * bias_ae, f64::from(pts[0].y) - track_dir.y * bias_ae);
        poly.extend(bezier_poly(pts[1], tangent_b, tangent_c, pts[2], max_error));
        poly.push(pts[3]);
        poly.extend(bezier_poly(pts[4], tangent_e, tangent_a, pts[0], max_error));
    }

    #[allow(clippy::too_many_arguments)]
    fn compute_curved_for_rect_shape(&self, board: &Board, poly: &mut Vec<V2>, pts: &Anchors, intersection: V2, other: ItemId, other_pos: V2, layer: PcbLayerId) {
        let side1 = pts[2] - pts[1];
        let side2 = pts[4] - pts[0];
        let track_dir = intersection - (pts[0] + pts[1]) / 2.0;
        let pad = pad_of(board, other);
        let shape = pad.map(|pad| pad.shape(layer));
        let is_round_rect = shape == Some(PadShape::RoundRect);
        let is_oval = shape == Some(PadShape::Oval);
        let corner_radius = if is_round_rect { pad.expect("a pad").padstack.round_rect_radius(layer) } else { 0 };
        let pad_size = pad.map_or(V2::ZERO, |pad| pad.size(layer));
        let rotation = pad.map_or(ANGLE_0, |pad| geom_angle(pad.padstack.orientation));
        let toward_track = -track_dir;
        let tangent_control = |anchor: V2, default: V2, side: V2| -> V2 {
            let center = if is_round_rect && corner_radius > 0 {
                is_point_on_rounded_corner(anchor, other_pos, pad_size, corner_radius, rotation)
            } else if is_oval {
                is_point_on_oval_end(anchor, other_pos, pad_size, rotation)
            } else {
                None
            };
            center.map_or(default, |center| compute_corner_tangent_control_point(anchor, center, 0.5 * f64::from(side.euclidean_norm()), toward_track))
        };
        let ctrl1 = pts[1] + track_dir.resize(side1.euclidean_norm() / 4);
        let ctrl2 = tangent_control(pts[2], (pts[2] + intersection) / 2.0, side1);
        poly.extend(bezier_poly(pts[1], ctrl1, ctrl2, pts[2], self.max_error));
        poly.push(pts[3]);
        let ctrl1 = tangent_control(pts[4], (pts[4] + intersection) / 2.0, side2);
        let ctrl2 = pts[0] + track_dir.resize(side2.euclidean_norm() / 4);
        poly.extend(bezier_poly(pts[4], ctrl1, ctrl2, pts[0], self.max_error));
    }

    fn compute_anchor_points(&self, board: &Board, params: &Teardrop, layer: PcbLayerId, item: ItemId, pos: V2, pts: &mut Anchors) -> bool {
        let preferred_width = ki_round(f64::from(get_width(board, item, layer)) * params.best_width_ratio);
        let force_clip = params.best_width_ratio < 1.0 || !is_round(board, item, layer);
        let mut c_buffer = anchor_polygon(board, item, pos, layer, self.max_error);
        if force_clip || (params.max_width > 0 && params.max_width < preferred_width) {
            let halfsize = (if params.max_width > 0 { params.max_width.min(preferred_width) } else { preferred_width }) / 2;
            let ref_on_track = (pts[0] + pts[1]) / 2.0;
            let teardrop_axis = pts[3] - ref_on_track;
            let orient = EdaAngle::from_vector(teardrop_axis);
            let len = teardrop_axis.euclidean_norm();
            let mut clipping_rect = ShapePolySet::new();
            clipping_rect.new_outline();
            for corner in [V2::new(0, -halfsize), V2::new(0, halfsize), V2::new(len, halfsize), V2::new(len, -halfsize)] {
                clipping_rect.append(corner, -1, -1);
            }
            clipping_rect.rotate(-orient, V2::ZERO);
            clipping_rect.move_by(ref_on_track);
            c_buffer.boolean_intersection(&clipping_rect);
        }
        if c_buffer.outline_count() == 0 {
            return false;
        }
        let mut initial_points = vec![pts[0], pts[1]];
        initial_points.extend_from_slice(c_buffer.coutline(0).cpoints());
        let mut hull = Vec::new();
        build_convex_hull(&mut hull, &initial_points);
        let count = hull.len();
        if count == 0 {
            return false;
        }
        let (start, pend) = (pts[0], pts[1]);
        let (mut point_c, mut point_e) = (V2::ZERO, V2::ZERO);
        let (mut found_start, mut found_end): (Option<usize>, Option<usize>) = (None, None);
        for ii in 0..count {
            let next = if ii + 1 >= count { 0 } else { ii + 1 };
            let prev = if ii == 0 { count - 1 } else { ii - 1 };
            if hull[ii] == start {
                point_e = if hull[next] != pend { hull[next] } else { hull[prev] };
                found_start = Some(ii);
            }
            if hull[ii] == pend {
                point_c = if hull[next] != start { hull[next] } else { hull[prev] };
                found_end = Some(ii);
            }
        }
        let before = |found: Option<usize>| match found {
            Some(ii) if ii > 0 => ii - 1,
            _ => count - 1,
        };
        if found_start.is_none() {
            point_e = hull[before(found_end)];
        }
        if found_end.is_none() {
            point_c = hull[before(found_start)];
        }
        pts[2] = point_c;
        pts[4] = point_e;
        let area1 = ShapeLineChain::from_points(&pts[..], true).area(true);
        pts.swap(2, 4);
        let area2 = ShapeLineChain::from_points(&pts[..], true).area(true);
        if area1 > area2 {
            pts.swap(2, 4);
        }
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn find_anchor_points_on_track(
        &self,
        board: &Board,
        params: &Teardrop,
        track: &TdTrack,
        source: u32,
        other: ItemId,
        other_pos: V2,
    ) -> Option<(V2, V2, V2, TdTrack, i32)> {
        let max_error = self.max_error;
        let mut track = track.clone();
        let (mut start, mut end) = (track.track.start, track.track.end);
        let layer = track.track.layer;
        let mut target_length = ki_round(f64::from(get_width(board, other, layer)) * params.best_length_ratio);
        if params.max_len > 0 {
            target_length = params.max_len.min(target_length);
        }
        let mut need_swap = false;
        if !hit_test(board, other, start, 0, max_error) {
            std::mem::swap(&mut start, &mut end);
            need_swap = true;
        }
        let mut shapebuffer = anchor_polygon(board, other, other_pos, layer, max_error);
        if shapebuffer.outline_count() == 0 {
            return None;
        }
        let outline = shapebuffer.outline_mut(0);
        outline.set_closed(true);
        let mut pts: Vec<Intersection> = Vec::new();
        let pt_count = match track.track.mid {
            Some(mid) => {
                let arc = ShapeArc::new(track.track.start, mid, track.track.end, track.track.width);
                outline.intersect_chain(&arc.convert_to_polyline(max_error, None), &mut pts, false, None)
            }
            None => outline.intersect_seg(&Seg::new(start, end), &mut pts),
        };
        if pt_count < 1 {
            return None;
        }
        let intersection = pts[0].p;
        start = intersection;
        let mut actual_td_len = target_length.min(Seg::new(start, end).length());
        let ref_length_point = start;
        if actual_td_len < target_length && params.allow_two_tracks {
            if let Some((connected, match_type)) = self.find_touching_track(board, &track, source, end) {
                let connected_track = track_at(board, connected);
                let first_dir = normalize_vector(end - ref_length_point);
                let second_dir = if match_type == STARTPOINT {
                    normalize_vector(connected_track.end - connected_track.start)
                } else {
                    normalize_vector(connected_track.start - connected_track.end)
                };
                let cos_angle = first_dir.x * second_dir.x + first_dir.y * second_dir.y;
                if cos_angle >= 0.5 || cos_angle.is_nan() {
                    let consumed = actual_td_len;
                    actual_td_len = (target_length - consumed).min(track_length(connected_track) as i32);
                    end = connected_track.end;
                    start = connected_track.start;
                    need_swap = false;
                    if match_type != STARTPOINT {
                        std::mem::swap(&mut start, &mut end);
                        need_swap = true;
                    }
                    track = TdTrack { index: Some(connected), track: connected_track.clone() };
                }
            }
        }
        if let Some(mid) = track.track.mid {
            let mut arc = ShapeArc::new(track.track.start, mid, track.track.end, track.track.width);
            if need_swap {
                arc.reverse();
            }
            let mut poly = arc.convert_to_polyline(max_error, None);
            for ii in 0..poly.point_count() {
                let nearest = arc.nearest_point(poly.cpoint(ii));
                poly.set_point(ii, nearest);
            }
            if poly.point_count() > 2 {
                for ii in (0..poly.point_count()).rev() {
                    let dist_from_start = (poly.cpoint(ii) - start).euclidean_norm();
                    if dist_from_start < actual_td_len || ii == 0 {
                        start = poly.cpoint(ii);
                        if ii < poly.point_count() - 1 {
                            end = poly.cpoint(ii + 1);
                        }
                        actual_td_len -= (start - ref_length_point).euclidean_norm();
                        actual_td_len = actual_td_len.max(0).min((end - start).euclidean_norm());
                        break;
                    }
                }
            }
        }
        Some((start, end, intersection, track, actual_td_len))
    }

    pub(super) fn compute_teardrop_polygon(
        &self,
        board: &Board,
        params: &Teardrop,
        track: &TdTrack,
        source: u32,
        other: ItemId,
        other_pos: V2,
    ) -> Option<Vec<V2>> {
        let (start, end, intersection, anchor_track, track_stub_len) =
            self.find_anchor_points_on_track(board, params, track, source, other, other_pos)?;
        if start == end {
            return None;
        }
        let vec_t = normalize_vector(end - start);
        let two_segments = anchor_track.index != track.index;
        let vec_via = if two_segments && start != intersection { normalize_vector(start - intersection) } else { vec_t };
        let t = &anchor_track.track;
        let track_halfwidth = if t.is_arc() { (t.width / 4).max(t.width / 2 - self.max_error) } else { t.width / 2 };
        let (stub, hw) = (f64::from(track_stub_len), f64::from(track_halfwidth));
        let point_b = start + truncated(vec_t.x * stub + vec_t.y * hw, vec_t.y * stub - vec_t.x * hw);
        let point_a = start + truncated(vec_t.x * stub - vec_t.y * hw, vec_t.y * stub + vec_t.x * hw);
        let layer = t.layer;
        let round = is_round(board, other, layer);
        if !round {
            let pad = pad_of(board, other).expect("only a pad is not round");
            if pad.hit_test_on_layer(point_a, 0, layer, self.max_error) || pad.hit_test_on_layer(point_b, 0, layer, self.max_error) {
                return None;
            }
        }
        let pad_radius = get_width(board, other, layer) / 2;
        let int_to_pad = V2D::from(other_pos - intersection);
        let proj_on_track = -(int_to_pad.x * vec_via.x + int_to_pad.y * vec_via.y);
        let offset = f64::from(mm_to_iu(0.001));
        let is_custom_pad = pad_of(board, other).is_some_and(|pad| pad.shape(layer) == PadShape::Custom);
        let mut effective_dist = if is_custom_pad { f64::from(pad_radius) } else { std_max(proj_on_track, f64::from(pad_radius)) };
        if let Some(pad) = pad_of(board, other).filter(|_| !round) {
            let mut pad_poly = ShapePolySet::new();
            pad.transform_shape_to_polygon(&mut pad_poly, layer, 0, self.max_error, ErrorLoc::Inside, self.max_error);
            let reach = effective_dist + 2.0 * f64::from(pad.bounding_radius(self.max_error)) + offset;
            let ray = Seg::new(intersection, intersection + V2::new(ki_round(-vec_via.x * reach), ki_round(-vec_via.y * reach)));
            let mut hits: Vec<Intersection> = Vec::new();
            for ii in 0..pad_poly.outline_count() {
                let outline = pad_poly.outline_mut(ii);
                outline.set_closed(true);
                outline.intersect_seg(&ray, &mut hits);
                for jj in 0..pad_poly.hole_count(ii) {
                    let hole = pad_poly.hole_mut(ii, jj);
                    hole.set_closed(true);
                    hole.intersect_seg(&ray, &mut hits);
                }
            }
            let mut crossings: Vec<f64> =
                hits.iter().map(|hit| f64::from((hit.p - intersection).euclidean_norm())).filter(|&d| d > offset).collect();
            crossings.sort_by(f64::total_cmp);
            let mut exit_edge = 0.0;
            for d in crossings {
                let probe = intersection + V2::new(ki_round(-vec_via.x * (d + offset)), ki_round(-vec_via.y * (d + offset)));
                if !pad_poly.contains(probe, -1, 0, false) {
                    exit_edge = d;
                    break;
                }
            }
            effective_dist = std_min(effective_dist, std_max(0.0, exit_edge - 2.0 * offset));
        } else {
            let r = f64::from(pad_radius);
            let dist_center_sq = int_to_pad.x * int_to_pad.x + int_to_pad.y * int_to_pad.y;
            let disc = proj_on_track * proj_on_track - (dist_center_sq - r * r);
            if disc >= 0.0 {
                let max_allowed = std_max(0.0, proj_on_track + disc.sqrt() - 2.0 * offset);
                if effective_dist > max_allowed {
                    effective_dist = max_allowed;
                }
            }
        }
        let point_d =
            intersection + V2::new(ki_round(-vec_via.x * (effective_dist + offset)), ki_round(-vec_via.y * (effective_dist + offset)));
        let side = |dir: V2D, sign: f64| start + V2::new(ki_round(sign * dir.y * hw), ki_round(-sign * dir.x * hw));
        let (junction_b_seg2, junction_a_seg2) = (side(vec_t, 1.0), side(vec_t, -1.0));
        let (junction_b_seg1, junction_a_seg1) = (side(vec_via, 1.0), side(vec_via, -1.0));
        let backtracks = |seg2: V2, seg1: V2, point: V2| {
            let (transition, anchor_dir) = (V2D::from(seg2 - seg1), V2D::from(point - seg1));
            transition.x * anchor_dir.x + transition.y * anchor_dir.y < 0.0
        };
        let skip_junction_a = two_segments && backtracks(junction_a_seg2, junction_a_seg1, point_a);
        let skip_junction_b = two_segments && backtracks(junction_b_seg2, junction_b_seg1, point_b);
        let anchor_a = if two_segments { junction_a_seg1 } else { point_a };
        let anchor_b = if two_segments { junction_b_seg1 } else { point_b };
        let mut pts: Anchors = [anchor_a, anchor_b, V2::ZERO, point_d, V2::ZERO];
        if !self.compute_anchor_points(board, params, t.layer, other, other_pos, &mut pts) {
            return None;
        }
        if round {
            self.make_anchors_symmetric(board, params, layer, other, other_pos, intersection, vec_via, track_halfwidth, &mut pts);
        }
        let mut corners = Vec::new();
        let around_curve = |corners: &mut Vec<V2>, curve: Vec<V2>| {
            corners.push(point_b);
            if !skip_junction_b {
                corners.push(junction_b_seg2);
            }
            corners.extend(curve);
            if !skip_junction_a {
                corners.push(junction_a_seg2);
            }
            corners.push(point_a);
        };
        if !params.curved_edges {
            if !two_segments {
                return Some(pts.to_vec());
            }
            corners.extend([point_a, point_b]);
            if !skip_junction_b {
                corners.push(junction_b_seg2);
            }
            corners.extend([pts[1], pts[2], pts[3], pts[4], pts[0]]);
            if !skip_junction_a {
                corners.push(junction_a_seg2);
            }
            return Some(corners);
        }
        if round {
            if two_segments {
                let mut curve = Vec::new();
                self.compute_curved_for_round_shape(board, params, &mut curve, layer, track_halfwidth, vec_via, other, other_pos, &mut pts);
                around_curve(&mut corners, curve);
            } else {
                self.compute_curved_for_round_shape(board, params, &mut corners, layer, track_halfwidth, vec_t, other, other_pos, &mut pts);
            }
        } else if two_segments {
            let mut curve = Vec::new();
            self.compute_curved_for_rect_shape(board, &mut curve, &pts, intersection, other, other_pos, layer);
            around_curve(&mut corners, curve);
        } else {
            self.compute_curved_for_rect_shape(board, &mut corners, &pts, intersection, other, other_pos, layer);
        }
        Some(corners)
    }

    #[allow(clippy::too_many_arguments)]
    fn make_anchors_symmetric(
        &self,
        board: &Board,
        params: &Teardrop,
        layer: PcbLayerId,
        other: ItemId,
        other_pos: V2,
        intersection: V2,
        vec_via: V2D,
        track_halfwidth: i32,
        pts: &mut Anchors,
    ) {
        let pad_radius = get_width(board, other, layer) / 2;
        let perp_via = V2D::new(-vec_via.y, vec_via.x);
        let pad_offset = V2D::from(other_pos - intersection);
        let perp_dist_to_center = pad_offset.x * perp_via.x + pad_offset.y * perp_via.y;
        if perp_dist_to_center.abs() <= f64::from(pad_radius) * 0.1 {
            return;
        }
        let d = perp_dist_to_center.abs();
        if d >= f64::from(pad_radius) {
            return;
        }
        let max_symmetric = f64::from(pad_radius) - d;
        let preferred_width = ki_round(f64::from(get_width(board, other, layer)) * params.best_width_ratio);
        let mut max_half_width = preferred_width / 2;
        if params.max_width > 0 {
            max_half_width = max_half_width.min(params.max_width / 2);
        }
        let sym_half_width = std_min(max_symmetric, f64::from(max_half_width));
        if sym_half_width <= f64::from(track_halfwidth) {
            return;
        }
        let center = V2D::from(other_pos);
        let r = f64::from(pad_radius);
        let find_circle_line_intersection = |perp_dist: f64| -> V2 {
            let proj_along_track = pad_offset.x * vec_via.x + pad_offset.y * vec_via.y;
            let line_origin = V2D::from(intersection) + vec_via * proj_along_track + perp_via * perp_dist;
            let oc = line_origin - center;
            let b_coeff = oc.x * vec_via.x + oc.y * vec_via.y;
            let c_coeff = oc.x * oc.x + oc.y * oc.y - r * r;
            let disc = b_coeff * b_coeff - c_coeff;
            if disc < 0.0 {
                return V2::new(ki_round(line_origin.x), ki_round(line_origin.y));
            }
            let sqrt_disc = disc.sqrt();
            let p1 = line_origin + vec_via * (-b_coeff - sqrt_disc);
            let p2 = line_origin + vec_via * (-b_coeff + sqrt_disc);
            let int_pt = V2D::from(intersection);
            let nearer = if (p1 - int_pt).euclidean_norm() < (p2 - int_pt).euclidean_norm() { p1 } else { p2 };
            V2::new(ki_round(nearer.x), ki_round(nearer.y))
        };
        pts[2] = find_circle_line_intersection(-sym_half_width);
        pts[4] = find_circle_line_intersection(sym_half_width);
    }
}
