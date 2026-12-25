// Port of KiCad 10.0.8 libs/kimath/include/geometry/vector_utils.h and src/geometry/vector_utils.cpp.

use super::seg::Seg;
use super::vector2d::V2;

pub fn point_is_in_direction(point: V2, direction: V2, from: V2) -> bool {
    (point - from).dot(direction) > 0
}

pub fn points_are_in_same_direction(point_a: V2, point_b: V2, from: V2) -> bool {
    point_is_in_direction(point_b, point_a - from, from)
}

pub fn point_projects_onto_segment(point: V2, seg: &Seg) -> bool {
    let projected = seg.nearest_point(point);
    projected != seg.a && projected != seg.b
}

pub fn get_length_ratio_from_start(point: V2, seg: &Seg) -> f64 {
    let length = f64::from(seg.length());
    let projected_length = f64::from((point - seg.a).euclidean_norm());
    projected_length / length
}

pub fn get_nearest_endpoint(seg: &Seg, point: V2) -> V2 {
    let dist_to_cb_start = seg.a.distance(point);
    let dist_to_cb_end = seg.b.distance(point);
    if dist_to_cb_start <= dist_to_cb_end { seg.a } else { seg.b }
}
