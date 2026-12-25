// Port of KiCad 10.0.8 pcbnew/router/pns_line.cpp (dragging and snapping).

use crate::geom::circle::Circle;
use crate::geom::direction45::{AngleType, CornerMode, Direction45, Directions};
use crate::geom::seg::Seg;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::trigo::calc_arc_mid;
use crate::geom::util::ki_round;
use crate::geom::V2;

use super::Line;

pub(in crate::router) const MAX_TANGENT_ANGLE_DEVIATION: f64 = 1.0;
pub(in crate::router) const MAX_TRACK_LENGTH_TO_KEEP: f64 = 0.0005;
pub(in crate::router) const PCB_IU_PER_MM: f64 = 1e6;

fn initial_trace(p0: V2, p1: V2, start_diagonal: bool) -> ShapeLineChain {
    Direction45::default().build_initial_trace(p0, p1, start_diagonal, CornerMode::Mitered45)
}

fn drag_corner_internal(origin: &ShapeLineChain, p: V2, preferred_ending_direction: Direction45) -> ShapeLineChain {
    let mut picked: Option<ShapeLineChain> = None;

    if origin.point_count() == 1 {
        return initial_trace(origin.cpoint(0), p, false);
    } else if origin.segment_count() == 1 {
        let dir = Direction45::from_vector(origin.cpoint(0) - origin.cpoint(1), false);
        return initial_trace(origin.cpoint(0), p, dir.is_diagonal());
    }

    let d = 1;
    let mut i = origin.segment_count() - d;
    while i >= 0 {
        let d_start = Direction45::from_seg(&origin.csegment(i), false);
        let p_start = origin.cpoint(i);
        let mut paths = [ShapeLineChain::new(), ShapeLineChain::new()];
        let mut dirs = [Direction45::default(), Direction45::default()];
        let d_prev = if i > 0 { Direction45::from_seg(&origin.csegment(i - 1), false) } else { Direction45::default() };
        let mut dir_count = 0;

        for j in 0..2 {
            paths[j] = d_start.build_initial_trace(p_start, p, j == 1, CornerMode::Mitered45);
            if paths[j].segment_count() < 1 {
                continue;
            }
            dirs[dir_count] = Direction45::from_seg(&paths[j].csegment(0), false);
            dir_count += 1;
        }

        if preferred_ending_direction.dir() != Directions::Undefined {
            for j in 0..dir_count {
                let ending_dir = Direction45::from_seg(&paths[j].csegment(-1), false);
                if ending_dir == preferred_ending_direction {
                    picked = Some(paths[j].clone());
                    break;
                }
            }
        }

        if picked.is_none() {
            for j in 0..dir_count {
                if dirs[j] == d_start {
                    picked = Some(paths[j].clone());
                    break;
                }
            }
        }

        if picked.is_some() {
            break;
        }

        for j in 0..dir_count {
            if dirs[j].is_obtuse(&d_prev) {
                picked = Some(paths[j].clone());
                break;
            }
        }

        if picked.is_some() {
            break;
        }
        i -= 1;
    }

    if let Some(picked) = picked {
        let mut path = origin.slice(0, i);
        path.append_chain(&picked);
        return path;
    }

    let pts = origin.cpoints();
    let dir = Direction45::from_vector(origin.clast_point() - pts[pts.len() - 2], false);
    initial_trace(origin.cpoint(0), p, dir.is_diagonal())
}

fn angle_in(angle: AngleType, mask: i32) -> bool {
    angle as i32 & mask != 0
}

impl Line {
    fn drag_corner45(&mut self, p: V2, index: i32, preferred_ending_direction: Direction45) {
        let width = self.line.width();
        let snapped = self.snap_dragged_corner(&self.line, p, index);

        let mut path = if index == 0 {
            drag_corner_internal(&self.line.reverse(), snapped, preferred_ending_direction).reverse()
        } else if index == self.line.segment_count() {
            drag_corner_internal(&self.line, snapped, preferred_ending_direction)
        } else {
            if self.line.is_pt_on_arc((index + 1) as usize) {
                let pt = self.line.cpoint(index + 1);
                self.line.insert((index + 1) as usize, pt);
            }
            let mut path = drag_corner_internal(&self.line.slice(0, index), snapped, preferred_ending_direction);
            let path_rev =
                drag_corner_internal(&self.line.slice(index, -1).reverse(), snapped, preferred_ending_direction).reverse();
            path.append_chain(&path_rev);
            path
        };

        path.simplify(0);
        path.set_width(width);
        self.line = path;
    }

    fn drag_corner_free(&mut self, p: V2, index: i32) {
        let mut idx = index as isize;
        let numpts = self.line.point_count() as isize;

        if self.line.is_pt_on_arc(idx as usize) {
            if idx == 0 || (idx > 0 && !self.line.is_pt_on_arc((idx - 1) as usize)) {
                let pt = self.line.cpoint(idx as i32);
                self.line.insert(idx as usize, pt);
            } else if idx == numpts - 1 || (idx < numpts - 1 && !self.line.is_arc_segment(idx as usize)) {
                idx += 1;
                let pt = self.line.cpoint(idx as i32);
                self.line.insert(idx as usize, pt);
            }
        }

        self.line.set_point(idx as i32, p);
        self.line.simplify(0);
    }

    pub fn drag_corner(&mut self, p: V2, index: i32, free_angle: bool, preferred_ending_direction: Direction45) {
        if index < 0 {
            return;
        }
        if free_angle {
            self.drag_corner_free(p, index);
        } else {
            self.drag_corner45(p, index, preferred_ending_direction);
        }
    }

    pub fn drag_segment(&mut self, p: V2, index: i32, free_angle: bool, loose_start: bool, loose_end: bool) {
        if !free_angle {
            self.drag_segment45(p, index, loose_start, loose_end);
        }
    }

    pub fn drag_arc(&mut self, p: V2, index: i32) {
        if index < 0 || index >= self.line.point_count() {
            return;
        }
        let arc_idx = self.line.arc_index(index as usize);
        if arc_idx < 0 {
            return;
        }

        let mut first_arc_pt = -1;
        let mut last_arc_pt = -1;
        for i in 0..self.line.point_count() {
            if self.line.arc_index(i as usize) == arc_idx {
                if first_arc_pt < 0 {
                    first_arc_pt = i;
                }
                last_arc_pt = i;
            }
        }
        if first_arc_pt < 0 || last_arc_pt < 0 {
            return;
        }

        let old_arc = self.line.carcs()[arc_idx as usize].clone();
        let width = old_arc.width();

        let tangent_line_at_arc_endpoint = |endpoint: V2| {
            let radial = endpoint - old_arc.center();
            let perp = V2::new(-radial.y, radial.x);
            Seg::new(endpoint - perp, endpoint + perp)
        };

        let is_collinear_to = |a: &Seg, b: &Seg, max_deviation_deg: f64| {
            let dir_a = (a.b - a.a).to_v2d();
            let dir_b = (b.b - b.a).to_v2d();
            let mag_a = dir_a.euclidean_norm();
            let mag_b = dir_b.euclidean_norm();
            if mag_a <= 0.0 || mag_b <= 0.0 {
                return false;
            }
            let cross_mag = (dir_a.x * dir_b.y - dir_a.y * dir_b.x).abs();
            let sin_angle = cross_mag / (mag_a * mag_b);
            let angle_deg = sin_angle.clamp(0.0, 1.0).asin() * 180.0 / std::f64::consts::PI;
            angle_deg <= max_deviation_deg
        };

        let max_deviation = MAX_TANGENT_ANGLE_DEVIATION;
        let arc_line_start = tangent_line_at_arc_endpoint(old_arc.p0());
        let arc_line_end = tangent_line_at_arc_endpoint(old_arc.p1());

        let mut use_chain_start = false;
        let mut use_chain_end = false;

        if first_arc_pt > 0 {
            let candidate = Seg::new(self.line.cpoint(first_arc_pt - 1), self.line.cpoint(first_arc_pt));
            if is_collinear_to(&candidate, &arc_line_start, max_deviation) {
                use_chain_start = true;
            }
        }
        if last_arc_pt < self.line.point_count() - 1 {
            let candidate = Seg::new(self.line.cpoint(last_arc_pt), self.line.cpoint(last_arc_pt + 1));
            if is_collinear_to(&candidate, &arc_line_end, max_deviation) {
                use_chain_end = true;
            }
        }

        let arc_own_tan_intersect = arc_line_start.intersect_lines(&arc_line_end);

        let tan_start_seg = if use_chain_start {
            Seg::new(self.line.cpoint(first_arc_pt - 1), self.line.cpoint(first_arc_pt))
        } else {
            let Some(ip) = arc_own_tan_intersect else { return };
            Seg::new(ip, old_arc.p0())
        };
        let tan_end_seg = if use_chain_end {
            Seg::new(self.line.cpoint(last_arc_pt), self.line.cpoint(last_arc_pt + 1))
        } else {
            let Some(ip) = arc_own_tan_intersect else { return };
            Seg::new(ip, old_arc.p1())
        };

        let Some(tan_intersect) = tan_start_seg.intersect_lines(&tan_end_seg) else { return };

        let tan_start_from_intersect = Seg::new(tan_intersect, old_arc.p0());
        let tan_end_from_intersect = Seg::new(tan_intersect, old_arc.p1());

        let furthest_from_intersect = |a: V2, b: V2| {
            if (a - tan_intersect).euclidean_norm() > (b - tan_intersect).euclidean_norm() { a } else { b }
        };

        let tan_start_far = furthest_from_intersect(tan_start_seg.a, tan_start_seg.b);
        let tan_end_far = furthest_from_intersect(tan_end_seg.a, tan_end_seg.b);
        let temp_tangent_point =
            if furthest_from_intersect(tan_start_far, tan_end_far) == tan_end_far { tan_start_far } else { tan_end_far };

        let mut max_tan_circle = Circle::default();
        max_tan_circle.construct_from_tan_tan_pt(&tan_start_from_intersect, &tan_end_from_intersect, temp_tangent_point);

        let max_tan_pt_start = tan_start_from_intersect.line_project(max_tan_circle.center);
        let max_tan_pt_end = tan_end_from_intersect.line_project(max_tan_circle.center);

        let c_seg_tan_start = Seg::new(max_tan_pt_start, tan_intersect);
        let c_seg_tan_end = Seg::new(max_tan_pt_end, tan_intersect);
        let c_seg_chord = Seg::new(max_tan_pt_start, max_tan_pt_end);

        let old_mid = old_arc.arc_mid();
        let c_seg_tan_start_side = c_seg_tan_start.side(old_mid);
        let c_seg_tan_end_side = c_seg_tan_end.side(old_mid);
        let c_seg_chord_side = c_seg_chord.side(old_mid);

        let mut cursor = p;

        if c_seg_tan_start_side != c_seg_tan_start.side(cursor)
            || c_seg_tan_end_side != c_seg_tan_end.side(cursor)
            || c_seg_chord_side != c_seg_chord.side(cursor)
        {
            let mut best = c_seg_tan_start.nearest_point(cursor);
            for candidate in [c_seg_tan_end.nearest_point(cursor), c_seg_chord.nearest_point(cursor)] {
                if (candidate - cursor).squared_euclidean_norm() < (best - cursor).squared_euclidean_norm() {
                    best = candidate;
                }
            }
            cursor = best;
        }

        if (cursor - max_tan_circle.center).euclidean_norm() < max_tan_circle.radius {
            cursor = max_tan_circle.nearest_point(cursor);
        }

        let mut c = Circle::default();
        c.construct_from_tan_tan_pt(&tan_start_seg, &tan_end_seg, cursor);
        if c.radius <= 0 {
            return;
        }

        let new_center = c.center;
        let mut new_start = tan_start_seg.line_project(new_center);
        let mut new_end = tan_end_seg.line_project(new_center);

        let max_stub_iu = ki_round(MAX_TRACK_LENGTH_TO_KEEP * PCB_IU_PER_MM);
        let mut prefix_cutoff = if use_chain_start { first_arc_pt - 1 } else { first_arc_pt };
        let mut suffix_cutoff = if use_chain_end { last_arc_pt + 1 } else { last_arc_pt };

        if (new_end - new_start).euclidean_norm() <= max_stub_iu {
            self.replace_middle(prefix_cutoff, None, suffix_cutoff);
            return;
        }

        if first_arc_pt > 0 {
            let anchor =
                if use_chain_start { self.line.cpoint(first_arc_pt - 1) } else { self.line.cpoint(first_arc_pt) };
            if (anchor - new_start).euclidean_norm() <= max_stub_iu {
                new_start = anchor;
                prefix_cutoff = if use_chain_start { first_arc_pt - 2 } else { first_arc_pt - 1 };
            }
        }

        if last_arc_pt < self.line.point_count() - 1 {
            let anchor = if use_chain_end { self.line.cpoint(last_arc_pt + 1) } else { self.line.cpoint(last_arc_pt) };
            if (anchor - new_end).euclidean_norm() <= max_stub_iu {
                new_end = anchor;
                suffix_cutoff = if use_chain_end { last_arc_pt + 2 } else { last_arc_pt + 1 };
            }
        }

        let new_mid = calc_arc_mid(new_start, new_end, new_center, true);
        let new_arc = ShapeArc::new(new_start, new_mid, new_end, width);

        self.replace_middle(prefix_cutoff, Some(&new_arc), suffix_cutoff);
    }

    fn replace_middle(&mut self, prefix_cutoff: i32, arc: Option<&ShapeArc>, suffix_cutoff: i32) {
        let mut rebuilt = ShapeLineChain::new();
        rebuilt.set_width(self.line.width());
        if prefix_cutoff >= 0 {
            rebuilt.append_chain(&self.line.slice(0, prefix_cutoff));
        }
        if let Some(arc) = arc {
            rebuilt.append_arc(arc);
        }
        if suffix_cutoff <= self.line.point_count() - 1 {
            rebuilt.append_chain(&self.line.slice(suffix_cutoff, self.line.point_count() - 1));
        }
        self.line = rebuilt;
    }

    pub(super) fn snap_dragged_corner(&self, path: &ShapeLineChain, p: V2, index: i32) -> V2 {
        let s_start = (index - 2).max(0);
        let s_end = (index + 2).min(path.segment_count() - 1);
        let mut best_dist = i32::MAX;
        let mut best_snap = p;

        if self.snap_threshhold <= 0 {
            return p;
        }

        for i in s_start..=s_end {
            let a = path.csegment(i);
            for j in s_start..i {
                let b = path.csegment(j);
                if !Direction45::from_seg(&a, false).is_obtuse(&Direction45::from_seg(&b, false)) {
                    continue;
                }
                if let Some(ip) = a.intersect_lines(&b) {
                    let dist = (ip - p).euclidean_norm();
                    if dist < self.snap_threshhold && dist < best_dist {
                        best_dist = dist;
                        best_snap = ip;
                    }
                }
            }
        }
        best_snap
    }

    fn snap_to_neighbour_segments(&self, path: &ShapeLineChain, p: V2, index: i32) -> V2 {
        let mut snap_p = [V2::ZERO; 2];
        let drag_dir = Direction45::from_seg(&path.csegment(index), false);
        let mut snap_d = [-1; 2];

        if self.snap_threshhold == 0 {
            return p;
        }

        if index >= 2 {
            let s = path.csegment(index - 2);
            if Direction45::from_seg(&s, false) == drag_dir {
                snap_d[0] = s.line_distance(p, false);
            }
            snap_p[0] = s.a;
        }

        if index < path.segment_count() - 2 {
            let s = path.csegment(index + 2);
            if Direction45::from_seg(&s, false) == drag_dir {
                snap_d[1] = s.line_distance(p, false);
            }
            snap_p[1] = s.a;
        }

        let mut best = p;
        let mut min_dist = i32::MAX;
        for i in 0..2 {
            if snap_d[i] >= 0 && snap_d[i] < min_dist && snap_d[i] <= self.snap_threshhold {
                min_dist = snap_d[i];
                best = snap_p[i];
            }
        }
        best
    }

    fn drag_segment45(&mut self, p: V2, index_in: i32, loose_start: bool, loose_end: bool) {
        let loose_a = loose_start && index_in == 0;
        let loose_b = loose_end && index_in == self.line.segment_count() - 1;
        let mut path = self.line.clone();
        let mut guide_a = [Seg::default(); 2];
        let mut guide_b = [Seg::default(); 2];
        let mut index = index_in;

        let target = self.snap_to_neighbour_segments(&path, p, index_in);

        if index == 0 || path.is_pt_on_arc(index as usize) {
            let pt = path.cpoint(index);
            path.insert(if index > 0 { (index + 1) as usize } else { 0 }, pt);
            index += 1;
        }

        if index == path.segment_count() - 1 {
            let last = path.clast_point();
            path.insert((path.point_count() - 1) as usize, last);
        } else if path.is_pt_on_arc((index + 1) as usize) {
            let pt = path.cpoint(index + 1);
            path.insert((index + 1) as usize, pt);
        }

        let mut dragged = path.csegment(index);
        let drag_dir = Direction45::from_seg(&dragged, false);

        let mut s_prev = path.csegment(index - 1);
        let mut s_next = path.csegment(index + 1);

        let mut dir_prev = Direction45::from_seg(&s_prev, false);
        let mut dir_next = Direction45::from_seg(&s_next, false);

        if dir_prev == drag_dir {
            dir_prev = dir_prev.left();
            let pt = path.cpoint(index);
            path.insert(index as usize, pt);
            index += 1;
        } else if dir_prev.dir() == Directions::Undefined {
            dir_prev = drag_dir.left();
        }

        if dir_next == drag_dir {
            dir_next = dir_next.right();
            let pt = path.cpoint(index + 1);
            path.insert((index + 1) as usize, pt);
        } else if dir_next.dir() == Directions::Undefined {
            dir_next = drag_dir.right();
        }

        s_prev = path.csegment(index - 1);
        s_next = path.csegment(index + 1);
        dragged = path.csegment(index);

        let obtuse_or_half_full = AngleType::Obtuse as i32 | AngleType::HalfFull as i32;

        let drag_perp = (dragged.b - dragged.a).perpendicular();

        if loose_a {
            guide_a[0] = Seg::new(dragged.a, dragged.a + drag_perp);
            guide_a[1] = guide_a[0];
        } else if index_in == 0 {
            guide_a[0] = Seg::new(dragged.a, dragged.a + drag_dir.right().to_vector());
            guide_a[1] = Seg::new(dragged.a, dragged.a + drag_dir.left().to_vector());
        } else if angle_in(dir_prev.angle(&drag_dir), obtuse_or_half_full) {
            guide_a[0] = Seg::new(s_prev.a, s_prev.a + drag_dir.left().to_vector());
            guide_a[1] = Seg::new(s_prev.a, s_prev.a + drag_dir.right().to_vector());
        } else {
            guide_a[0] = Seg::new(dragged.a, dragged.a + dir_prev.to_vector());
            guide_a[1] = guide_a[0];
        }

        if loose_b {
            guide_b[0] = Seg::new(dragged.b, dragged.b + drag_perp);
            guide_b[1] = guide_b[0];
        } else if index_in == self.line.segment_count() - 1 {
            guide_b[0] = Seg::new(dragged.b, dragged.b + drag_dir.right().to_vector());
            guide_b[1] = Seg::new(dragged.b, dragged.b + drag_dir.left().to_vector());
        } else if angle_in(dir_next.angle(&drag_dir), obtuse_or_half_full) {
            guide_b[0] = Seg::new(s_next.b, s_next.b + drag_dir.left().to_vector());
            guide_b[1] = Seg::new(s_next.b, s_next.b + drag_dir.right().to_vector());
        } else {
            guide_b[0] = Seg::new(dragged.b, dragged.b + dir_next.to_vector());
            guide_b[1] = guide_b[0];
        }

        let s_current = Seg::new(target, target + drag_dir.to_vector());

        let mut best_len = i32::MAX;
        let mut best = ShapeLineChain::new();

        for i in 0..2 {
            for j in 0..2 {
                let ip1 = s_current.intersect_lines(&guide_a[i]);
                let ip2 = s_current.intersect_lines(&guide_b[j]);
                let mut np = ShapeLineChain::new();

                let (Some(ip1), Some(ip2)) = (ip1, ip2) else { continue };

                if loose_a || loose_b {
                    if !loose_a {
                        np.append(s_prev.a, false);
                    }

                    np.append(ip1, false);
                    np.append(ip2, false);

                    if !loose_b {
                        np.append(s_next.b, false);
                    }

                    if np.length() < best_len as i64 {
                        best_len = np.length() as i32;
                        best = np;
                    }

                    continue;
                }

                let s1 = Seg::new(s_prev.a, ip1);
                let s3 = Seg::new(ip2, s_next.b);

                if let Some(ip) = s1.intersect(&s_next, false, false) {
                    np.append(s1.a, false);
                    np.append(ip, false);
                    np.append(s_next.b, false);
                } else if let Some(ip) = s3.intersect(&s_prev, false, false) {
                    np.append(s_prev.a, false);
                    np.append(ip, false);
                    np.append(s3.b, false);
                } else if let Some(ip) = s1.intersect(&s3, false, false) {
                    np.append(s_prev.a, false);
                    np.append(ip, false);
                    np.append(s_next.b, false);
                } else {
                    np.append(s_prev.a, false);
                    np.append(ip1, false);
                    np.append(ip2, false);
                    np.append(s_next.b, false);
                }

                if np.length() < best_len as i64 {
                    best_len = np.length() as i32;
                    best = np;
                }
            }
        }

        if self.line.point_count() == 1 {
            self.line = best;
        } else if index_in == 0 {
            self.line.replace(0, 1, &best);
        } else if index_in == self.line.segment_count() - 1 {
            self.line.replace(-2, -1, &best);
        } else {
            self.line.replace(index_in, index_in + 1, &best);
        }

        self.line.simplify(0);
    }
}
