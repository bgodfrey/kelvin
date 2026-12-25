// Port of KiCad 10.0.8 qa/tests/libs/kimath/geometry/test_shape_poly_set_collision.cpp.

use super::fixtures::CommonTestData;
use crate::geom::V2;
use crate::geom::seg::Seg;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;

const COLLIDING_POINTS: [V2; 4] = [V2::new(10, 90), V2::new(15, 16), V2::new(40, 25), V2::new(0, 10)];
const NON_COLLIDING_POINTS: [V2; 2] = [V2::new(200, 200), V2::new(15, 12)];

const SEGS: [(Seg, bool, V2); 9] = [
    (Seg::new(V2::new(90, 90), V2::new(110, 110)), true, V2::new(100, 100)),
    (Seg::new(V2::new(110, 110), V2::new(90, 90)), true, V2::new(100, 100)),
    (Seg::new(V2::new(50, -10), V2::new(50, 50)), true, V2::new(50, 0)),
    (Seg::new(V2::new(50, 50), V2::new(50, -10)), true, V2::new(50, 0)),
    (Seg::new(V2::new(80, 80), V2::new(90, 90)), true, V2::new(85, 85)),
    (Seg::new(V2::new(90, 90), V2::new(80, 80)), true, V2::new(85, 85)),
    (Seg::new(V2::new(110, 110), V2::new(120, 120)), false, V2::ZERO),
    (Seg::new(V2::new(100, 100), V2::new(110, 110)), true, V2::new(100, 100)),
    (Seg::new(V2::new(110, 110), V2::new(100, 100)), true, V2::new(100, 100)),
];

#[test]
fn point_on_edge() {
    let holey = CommonTestData::new().holey_poly_set;
    assert!(holey.point_on_edge(V2::new(0, 50), 0));
    assert!(holey.point_on_edge(V2::new(0, 10), 0));
    assert!(holey.point_on_edge(V2::new(10, 11), 0));
    assert!(!holey.point_on_edge(V2::new(12, 12), 0));
    assert!(!holey.point_on_edge(V2::new(90, 90), 0));
    assert!(!holey.point_on_edge(V2::new(200, 200), 0));
}

#[test]
fn point_in_polygon_set() {
    let holey = CommonTestData::new().holey_poly_set;
    for p in COLLIDING_POINTS {
        assert!(holey.contains(p, -1, 0, false), "{p:?}");
    }
    for p in NON_COLLIDING_POINTS {
        assert!(!holey.contains(p, -1, 0, false), "{p:?}");
    }
}

#[test]
fn collide() {
    let holey = CommonTestData::new().holey_poly_set;
    for p in COLLIDING_POINTS {
        assert!(holey.collide_point(p, 0, None, None), "{p:?}");
    }
    for p in NON_COLLIDING_POINTS {
        assert!(!holey.collide_point(p, 0, None, None), "{p:?}");
    }
    assert!(holey.collide_point(V2::new(-1, 10), 5, None, None));
    assert!(holey.collide_point(V2::new(11, 11), 5, None, None));
}

#[test]
fn collide_vertex_cases() {
    let cases: &[(&str, fn())] = &[
        ("collide_vertex", || {
    let common = CommonTestData::new();
    for &p in &common.holey_points {
        assert!(common.holey_poly_set.collide_vertex(p, None, 0), "{p:?}");
    }
}),
        ("collide_vertex_with_clearance", || {
    let common = CommonTestData::new();
    for &p in &common.holey_points {
        assert!(common.holey_poly_set.collide_vertex(p + V2::new(1, 1), None, 2), "{p:?}");
    }
}),
    ];
    crate::test_ref::run_cases(cases);
}

#[test]
fn collide_segments() {
    let holey = CommonTestData::new().holey_poly_set;
    for (seg, expected, expected_location) in SEGS {
        let mut location = V2::ZERO;
        assert_eq!(holey.collide_seg(&seg, 0, None, Some(&mut location)), expected, "{seg:?}");
        if expected {
            assert_eq!(location, expected_location, "{seg:?}");
        }
    }
}

#[test]
fn collide_segment_location_near_miss() {
    let mut square = ShapePolySet::new();
    let mut outline = ShapeLineChain::new();
    outline.append_xy(1000, 1000);
    outline.append_xy(2000, 1000);
    outline.append_xy(2000, 2000);
    outline.append_xy(1000, 2000);
    outline.set_closed(true);
    square.add_outline(&outline);
    let near_misses = [
        Seg::new(V2::new(1400, 950), V2::new(1600, 950)),
        Seg::new(V2::new(1400, 2050), V2::new(1600, 2050)),
        Seg::new(V2::new(950, 1400), V2::new(950, 1600)),
        Seg::new(V2::new(2050, 1400), V2::new(2050, 1600)),
    ];
    for seg in near_misses {
        let mut actual = -1;
        let mut location = V2::new(-1, -1);
        assert!(square.collide_seg(&seg, 100, Some(&mut actual), Some(&mut location)), "{seg:?}");
        assert_ne!(location, V2::ZERO, "{seg:?}");
        assert!(square.point_on_edge(location, 0), "{seg:?}");
        assert_eq!(actual, 50, "{seg:?}");
    }
}
