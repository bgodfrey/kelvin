// Port of KiCad 10.0.8 pcbnew/fix_board_shape.cpp.

use std::collections::BTreeSet;

use crate::geom::V2;
use crate::geom::eda_angle::ANGLE_45;
use crate::geom::nanoflann::KdTree2;
use crate::geom::seg::Seg;

use super::shape::{EdaShape, ShapeType};
use super::units::mm_to_iu;

fn weld_gap_tolerance() -> i32 {
    mm_to_iu(0.01)
}

struct Endpoints {
    tree: KdTree2,
    owners: Vec<usize>,
}

impl Endpoints {
    fn new(shapes: &[EdaShape]) -> Endpoints {
        let mut points = Vec::with_capacity(shapes.len() * 2);
        let mut owners = Vec::with_capacity(shapes.len() * 2);
        for (index, shape) in shapes.iter().enumerate() {
            for point in [shape.start, shape.end] {
                points.push([f64::from(point.x), f64::from(point.y)]);
                owners.push(index);
            }
        }
        Endpoints { tree: KdTree2::new(points), owners }
    }

    fn find_next(&self, skip: &[bool], shape: usize, point: V2, chaining_epsilon: f64) -> Option<usize> {
        let found = self.tree.knn_search([f64::from(point.x), f64::from(point.y)], 2);
        if found.first().is_none_or(|&(_, distance)| distance == f64::MAX) {
            return None;
        }
        let mut closest = None;
        let mut closest_dist_sq = chaining_epsilon * chaining_epsilon;
        for (index, distance) in found {
            if distance == f64::MAX {
                continue;
            }
            let candidate = self.owners[index];
            if candidate == shape || skip[candidate] {
                continue;
            }
            if distance < closest_dist_sq {
                closest_dist_sq = distance;
                closest = Some(candidate);
            }
        }
        closest
    }
}

fn nearest_ends(first: [V2; 2], second: [V2; 2]) -> (usize, i64) {
    let d = [
        (first[0] - second[0]).squared_euclidean_norm(),
        (first[0] - second[1]).squared_euclidean_norm(),
        (first[1] - second[0]).squared_euclidean_norm(),
        (first[1] - second[1]).squared_euclidean_norm(),
    ];
    let mut idx = 0;
    for (at, &distance) in d.iter().enumerate() {
        if distance < d[idx] {
            idx = at;
        }
    }
    (idx, d[idx])
}

fn set_end(shape: &mut EdaShape, which: usize, point: V2) {
    if which == 0 {
        shape.start = point;
    } else {
        shape.end = point;
    }
}

fn move_bezier_end(shape: &mut EdaShape, which: usize, point: V2) {
    if which == 0 {
        let delta = point - shape.start;
        shape.start = point;
        shape.bezier_c1 = shape.bezier_c1 + delta;
    } else {
        let delta = point - shape.end;
        shape.end = point;
        shape.bezier_c2 = shape.bezier_c2 + delta;
    }
}

fn move_arc_end(shape: &mut EdaShape, which: usize, point: V2) {
    let mid = shape.arc_mid();
    if which == 0 {
        shape.set_arc_geometry(point, mid, shape.end);
    } else {
        shape.set_arc_geometry(shape.start, mid, point);
    }
}

fn connect_pair(prev: &mut EdaShape, shape: &mut EdaShape) -> bool {
    use ShapeType::{Arc, Bezier, Segment};
    match (prev.shape, shape.shape) {
        (Segment, Segment) => {
            let seg0 = Seg::new(prev.start, prev.end);
            let seg1 = Seg::new(shape.start, shape.end);
            let (idx, nearest) = nearest_ends([seg0.a, seg0.b], [seg1.a, seg1.b]);
            let (i0, i1) = (idx / 2, idx % 2);
            if (seg0.intersects(&seg1) || seg0.angle(&seg1) > ANGLE_45)
                && let Some(inter) = seg0.intersect_lines(&seg1)
            {
                set_end(prev, i0, inter);
                set_end(shape, i1, inter);
                return true;
            }
            if nearest <= Seg::square(weld_gap_tolerance()) {
                let mid = ([seg0.a, seg0.b][i0] + [seg1.a, seg1.b][i1]) / 2.0;
                set_end(prev, i0, mid);
                set_end(shape, i1, mid);
                return true;
            }
            false
        }
        (Arc | Bezier, Segment) | (Segment, Arc | Bezier) => {
            let (curve, seg) = if shape.shape == Segment { (&*prev, &mut *shape) } else { (&*shape, &mut *prev) };
            let curve_pts = [curve.start, curve.end];
            let (idx, _) = nearest_ends([seg.start, seg.end], curve_pts);
            set_end(seg, idx / 2, curve_pts[idx % 2]);
            true
        }
        (Bezier, Arc) | (Arc, Bezier) => {
            let (bezier, arc) = if prev.shape == Bezier { (&mut *prev, &*shape) } else { (&mut *shape, &*prev) };
            let arc_pts = [arc.start, arc.end];
            let (idx, _) = nearest_ends([bezier.start, bezier.end], arc_pts);
            move_bezier_end(bezier, idx / 2, arc_pts[idx % 2]);
            true
        }
        (Arc, Arc) | (Bezier, Bezier) => {
            let (prev_pts, shape_pts) = ([prev.start, prev.end], [shape.start, shape.end]);
            let (idx, _) = nearest_ends(prev_pts, shape_pts);
            let (i0, i1) = (idx / 2, idx % 2);
            let middle = (prev_pts[i0] + shape_pts[i1]) / 2.0;
            let move_end = if prev.shape == Arc { move_arc_end } else { move_bezier_end };
            move_end(prev, i0, middle);
            move_end(shape, i1, middle);
            true
        }
        _ => false,
    }
}

fn connect(shapes: &mut [EdaShape], prev: usize, shape: usize) {
    let (low, high) = (prev.min(shape), prev.max(shape));
    let (head, tail) = shapes.split_at_mut(high);
    let (low, high) = (&mut head[low], &mut tail[0]);
    if prev < shape { connect_pair(low, high) } else { connect_pair(high, low) };
}

fn closer_to_first(reference: V2, first: V2, second: V2) -> bool {
    (reference - first).squared_euclidean_norm() < (reference - second).squared_euclidean_norm()
}

fn min_distance_sq(reference: V2, first: V2, second: V2) -> i64 {
    (reference - first).squared_euclidean_norm().min((reference - second).squared_euclidean_norm())
}

pub fn connect_board_shapes(shapes: &mut [EdaShape], chaining_epsilon: i32) {
    if shapes.is_empty() {
        return;
    }
    let endpoints = Endpoints::new(shapes);
    let epsilon = f64::from(chaining_epsilon);
    let mut skip = vec![false; shapes.len()];
    let mut start_candidates: BTreeSet<usize> = shapes
        .iter()
        .enumerate()
        .filter(|(_, shape)| matches!(shape.shape, ShapeType::Segment | ShapeType::Arc | ShapeType::Bezier))
        .map(|(index, _)| index)
        .collect();

    let walk_from = |shapes: &mut [EdaShape], skip: &mut [bool], start_candidates: &mut BTreeSet<usize>, mut current: usize, start: V2| {
        let mut prev_pt = start;
        while let Some(next) = endpoints.find_next(skip, current, prev_pt, epsilon) {
            connect(shapes, current, next);
            prev_pt = if closer_to_first(prev_pt, shapes[next].start, shapes[next].end) { shapes[next].end } else { shapes[next].start };
            current = next;
            skip[current] = true;
            start_candidates.remove(&current);
        }
    };

    while let Some(&graphic) = start_candidates.first() {
        let pt_end = shapes[graphic].end;
        let pt_start = shapes[graphic].start;
        let at_end = endpoints.find_next(&skip, graphic, pt_end, epsilon);
        let at_start = endpoints.find_next(&skip, graphic, pt_start, epsilon);
        let begin_from_end = match (at_end, at_start) {
            (Some(at_end), Some(at_start)) => {
                min_distance_sq(pt_end, shapes[at_end].start, shapes[at_end].end)
                    <= min_distance_sq(pt_start, shapes[at_start].start, shapes[at_start].end)
            }
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => true,
        };
        if begin_from_end {
            let end = shapes[graphic].end;
            walk_from(shapes, &mut skip, &mut start_candidates, graphic, end);
            let start = shapes[graphic].start;
            walk_from(shapes, &mut skip, &mut start_candidates, graphic, start);
        } else {
            let start = shapes[graphic].start;
            walk_from(shapes, &mut skip, &mut start_candidates, graphic, start);
            let end = shapes[graphic].end;
            walk_from(shapes, &mut skip, &mut start_candidates, graphic, end);
        }
        start_candidates.remove(&graphic);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHAINING: i32 = 3_000_000;

    fn segment(start: (i32, i32), end: (i32, i32)) -> EdaShape {
        let mut shape = EdaShape::new(ShapeType::Segment);
        shape.start = V2::new(start.0, start.1);
        shape.end = V2::new(end.0, end.1);
        shape
    }

    fn connected(a: EdaShape, b: EdaShape) -> (EdaShape, EdaShape) {
        let mut shapes = vec![a, b];
        connect_board_shapes(&mut shapes, CHAINING);
        let b = shapes.pop().unwrap();
        (shapes.pop().unwrap(), b)
    }

    #[test]
    fn board_shape_weld_cases() {
        let cases: [(&str, fn()); 4] = [
            ("hairline_collinear_gap_welds", || {
                let (a, b) = connected(segment((0, 0), (1_000_000, 10_000)), segment((1_000_100, 10_100), (2_000_100, 20_100)));
                assert_eq!(a.end, b.start);
                assert_eq!(a.end, V2::new(1_000_050, 10_050));
            }),
            ("large_collinear_gap_survives", || {
                let (a, b) = connected(segment((0, 0), (1_000_000, 10_000)), segment((2_000_000, 20_000), (3_000_000, 30_000)));
                assert_eq!(a.end, V2::new(1_000_000, 10_000));
                assert_eq!(b.start, V2::new(2_000_000, 20_000));
            }),
            ("real_corner_extends_to_intersection", || {
                let (a, b) = connected(segment((0, 0), (999_000, 0)), segment((1_000_000, 1000), (1_000_000, 1_000_000)));
                assert_eq!(a.end, b.start);
                assert_eq!(a.end, V2::new(1_000_000, 0));
            }),
            ("weld_cap_boundary", || {
                let (a, b) = connected(segment((0, 0), (1_000_000, 0)), segment((1_009_000, 0), (2_009_000, 0)));
                assert_eq!(a.end, b.start);
                let (a, b) = connected(segment((0, 0), (1_000_000, 0)), segment((1_011_000, 0), (2_011_000, 0)));
                assert_eq!(a.end.x, 1_000_000);
                assert_eq!(b.start.x, 1_011_000);
            }),
        ];
        crate::test_ref::run_cases(&cases);
    }

}
