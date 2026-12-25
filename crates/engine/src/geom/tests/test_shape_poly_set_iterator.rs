// Port of KiCad 10.0.8 qa/tests/libs/kimath/geometry/test_shape_poly_set_iterator.cpp.

use super::fixtures::CommonTestData;
use crate::geom::V2;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;

const NULL_POINTS: [V2; 3] = [V2::new(100, 100), V2::new(0, 100), V2::new(0, 0)];

fn null_segment_poly_set(sequence: [(usize, bool); 4]) -> ShapePolySet {
    let mut poly_line = ShapeLineChain::new();
    for (i, allow_dup) in sequence {
        poly_line.append(NULL_POINTS[i], allow_dup);
    }
    poly_line.set_closed(true);
    let mut set = ShapePolySet::new();
    set.add_outline(&poly_line);
    set
}

#[test]
fn vertex_iterator() {
    let common = CommonTestData::new();
    let set = &common.holey_poly_set;
    let mut it = set.citerate_with_holes();
    let mut vertex_index = 0;
    while it.valid(set) {
        assert_eq!(common.holey_points[vertex_index], it.get(set));
        vertex_index += 1;
        it.advance(set);
    }
    assert_eq!(vertex_index, common.holey_points.len());
}

#[test]
fn segment_iterator() {
    let common = CommonTestData::new();
    let set = &common.holey_poly_set;
    let mut it = set.citerate_segments_with_holes();
    let mut segment_index = 0;
    while it.valid() {
        let segment = it.get(set);
        assert_eq!(common.holey_segments[segment_index].a, segment.a);
        assert_eq!(common.holey_segments[segment_index].b, segment.b);
        segment_index += 1;
        it.advance(set);
    }
    assert_eq!(segment_index, common.holey_segments.len());
}

#[test]
fn empty_polygon() {
    let common = CommonTestData::new();
    assert!(!common.empty_poly_set.citerate_segments_with_holes().valid());
}

#[test]
fn unique_vertex() {
    let common = CommonTestData::new();
    let set = &common.unique_vertex_poly_set;
    let mut it = set.citerate_segments_with_holes();
    let segment = it.get(set);
    assert_eq!(segment.a, common.unique_points[0]);
    assert_eq!(segment.b, common.unique_points[0]);
    it.advance(set);
    assert!(!it.valid());
}

#[test]
fn remove_null_segments() {
    let polygon_sets = [
        null_segment_poly_set([(0, false), (1, false), (2, false), (2, true)]),
        null_segment_poly_set([(0, false), (0, true), (1, false), (2, false)]),
        null_segment_poly_set([(0, false), (1, false), (1, true), (2, false)]),
    ];
    for mut polygon_set in polygon_sets {
        assert_eq!(polygon_set.total_vertices(), 4);
        assert_eq!(polygon_set.remove_null_segments(), 1);
        assert_eq!(polygon_set.total_vertices(), 3);
        for (i, &p) in NULL_POINTS.iter().enumerate() {
            assert_eq!(polygon_set.cvertex_global(i as i32), Ok(p));
        }
    }
}
