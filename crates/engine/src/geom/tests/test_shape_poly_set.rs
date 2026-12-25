// Port of KiCad 10.0.8 qa/tests/libs/kimath/geometry/test_shape_poly_set.cpp.

use crate::geom::shape_poly_set::ShapePolySet;

fn append_outline(set: &mut ShapePolySet, points: &[(i32, i32)]) {
    set.new_outline();
    for &(x, y) in points {
        set.append_xy(x, y, -1, -1, true);
    }
}

#[test]
fn remove_null_segments() {
    let mut base_set = ShapePolySet::new();
    append_outline(&mut base_set, &[(0, 0), (0, 10), (10, 10), (10, 10), (10, 10), (10, 10), (10, 0)]);
    assert_eq!(base_set.remove_null_segments(), 3);
    assert_eq!(base_set.vertex_count(-1, -1), 4);
    base_set.delete_polygon(0);
    append_outline(&mut base_set, &[(0, 0), (0, 10), (0, 10), (10, 10), (10, 10), (10, 0), (10, 0), (0, 0)]);
    assert_eq!(base_set.remove_null_segments(), 4);
    assert_eq!(base_set.vertex_count(-1, -1), 4);
}

#[test]
fn neighbour_indexes_cases() {
    let cases: &[(&str, fn())] = &[
        ("get_neighbour_indexes", || {
    let mut base_set = ShapePolySet::new();
    append_outline(&mut base_set, &[(0, 0), (0, 10), (10, 10), (10, 0)]);
    assert_eq!(base_set.outline_count(), 1);
    assert_eq!(base_set.full_point_count(), 4);
    assert_eq!(base_set.get_neighbour_indexes(0), Some((3, 1)));
    assert_eq!(base_set.get_neighbour_indexes(1), Some((0, 2)));
    assert_eq!(base_set.get_neighbour_indexes(2), Some((1, 3)));
    assert_eq!(base_set.get_neighbour_indexes(3), Some((2, 0)));
    assert_eq!(base_set.get_neighbour_indexes(4), None);
    assert_eq!(base_set.get_neighbour_indexes(-1), None);
}),
        ("get_neighbour_indexes_multi_outline", || {
    let mut base_set = ShapePolySet::new();
    append_outline(&mut base_set, &[(0, 0), (0, 10), (10, 10), (10, 0)]);
    append_outline(&mut base_set, &[(20, 0), (20, 10), (30, 10), (30, 0)]);
    assert_eq!(base_set.outline_count(), 2);
    assert_eq!(base_set.full_point_count(), 8);
    assert_eq!(base_set.get_neighbour_indexes(0), Some((3, 1)));
    assert_eq!(base_set.get_neighbour_indexes(3), Some((2, 0)));
    assert_eq!(base_set.get_neighbour_indexes(4), Some((7, 5)));
    assert_eq!(base_set.get_neighbour_indexes(7), Some((6, 4)));
    assert_eq!(base_set.get_neighbour_indexes(8), None);
    assert_eq!(base_set.get_neighbour_indexes(-1), None);
}),
    ];
    crate::test_ref::run_cases(cases);
}

