// Port of KiCad 10.0.8 qa/tests/libs/kimath/geometry/test_segment.cpp.

use crate::geom::V2;
use crate::geom::seg::Seg;

const SEG_SEG_DIST_CASES: &[(&str, Seg, Seg, i32)] = &[
    ("Parallel, 10 apart", Seg::new(V2::new(0, 0), V2::new(10, 0)), Seg::new(V2::new(0, 10), V2::new(10, 10)), 10),
    ("Non-parallel, 10 apart", Seg::new(V2::new(0, -5), V2::new(10, 0)), Seg::new(V2::new(0, 10), V2::new(10, 10)), 10),
    ("Co-incident", Seg::new(V2::new(0, 0), V2::new(30, 0)), Seg::new(V2::new(10, 0), V2::new(20, 0)), 0),
    ("Crossing", Seg::new(V2::new(0, -10), V2::new(0, 10)), Seg::new(V2::new(-20, 0), V2::new(20, 0)), 0),
    ("T-junction", Seg::new(V2::new(0, -10), V2::new(0, 10)), Seg::new(V2::new(-20, 0), V2::new(0, 0)), 0),
    ("T-junction (no touch)", Seg::new(V2::new(0, -10), V2::new(0, 10)), Seg::new(V2::new(-20, 0), V2::new(-2, 0)), 2),
    ("Zero-length segment A", Seg::new(V2::new(0, 0), V2::new(0, 0)), Seg::new(V2::new(10, 0), V2::new(20, 0)), 10),
    ("Zero-length segment B", Seg::new(V2::new(10, 0), V2::new(20, 0)), Seg::new(V2::new(0, 0), V2::new(0, 0)), 10),
    ("Both zero-length", Seg::new(V2::new(0, 0), V2::new(0, 0)), Seg::new(V2::new(10, 0), V2::new(10, 0)), 10),
];

const SEG_VEC_DIST_CASES: &[(&str, Seg, V2, i32)] = &[
    ("On endpoint", Seg::new(V2::new(0, 0), V2::new(10, 0)), V2::new(0, 0), 0),
    ("On segment", Seg::new(V2::new(0, 0), V2::new(10, 0)), V2::new(3, 0), 0),
    ("At side", Seg::new(V2::new(0, 0), V2::new(10, 0)), V2::new(3, 2), 2),
    ("At end (collinear)", Seg::new(V2::new(0, 0), V2::new(10, 0)), V2::new(12, 0), 2),
    ("At end (not collinear)", Seg::new(V2::new(0, 0), V2::new(1000, 0)), V2::new(1000 + 200, 200), 282),
    ("Issue 18473 (inside hit with rounding error)", Seg::new(V2::new(187360000, 42510000), V2::new(105796472, 42510000)), V2::new(106645000, 42510000), 0),
    ("Straight line x distance", Seg::new(V2::new(187360000, 42510000), V2::new(105796472, 42510000)), V2::new(197360000, 42510000), 10000000),
    ("Straight line -x distance", Seg::new(V2::new(187360000, 42510000), V2::new(105796472, 42510000)), V2::new(104796472, 42510000), 1000000),
];

const SEG_SEG_COLL_CASES: &[(&str, Seg, Seg, i32, bool)] = &[
    ("Parallel, 10 apart, 5 clear", Seg::new(V2::new(0, 0), V2::new(10, 0)), Seg::new(V2::new(0, 10), V2::new(10, 10)), 5, false),
    ("Parallel, 10 apart, 10 clear", Seg::new(V2::new(0, 0), V2::new(10, 0)), Seg::new(V2::new(0, 10), V2::new(10, 10)), 10, false),
    ("Parallel, 10 apart, 11 clear", Seg::new(V2::new(0, 0), V2::new(10, 0)), Seg::new(V2::new(0, 10), V2::new(10, 10)), 11, true),
    ("T-junction, 2 apart, 2 clear", Seg::new(V2::new(0, -10), V2::new(0, 0)), Seg::new(V2::new(-20, 0), V2::new(-2, 0)), 2, false),
    ("T-junction, 2 apart, 3 clear", Seg::new(V2::new(0, -10), V2::new(0, 0)), Seg::new(V2::new(-20, 0), V2::new(-2, 0)), 3, true),
    ("Zero-length segment A, 10 apart", Seg::new(V2::new(0, 0), V2::new(0, 0)), Seg::new(V2::new(10, 0), V2::new(20, 0)), 0, false),
    ("Zero-length segment A, 10 apart, 9 clear", Seg::new(V2::new(0, 0), V2::new(0, 0)), Seg::new(V2::new(10, 0), V2::new(20, 0)), 9, false),
    ("Zero-length segment A, 10 apart, 10 clear", Seg::new(V2::new(0, 0), V2::new(0, 0)), Seg::new(V2::new(10, 0), V2::new(20, 0)), 10, false),
    ("Zero-length segment A, 10 apart, 11 clear", Seg::new(V2::new(0, 0), V2::new(0, 0)), Seg::new(V2::new(10, 0), V2::new(20, 0)), 11, true),
    ("Zero-length segment B, 10 apart", Seg::new(V2::new(10, 0), V2::new(20, 0)), Seg::new(V2::new(0, 0), V2::new(0, 0)), 0, false),
    ("Both zero-length, same point", Seg::new(V2::new(5, 5), V2::new(5, 5)), Seg::new(V2::new(5, 5), V2::new(5, 5)), 0, true),
    ("Both zero-length, 10 apart", Seg::new(V2::new(0, 0), V2::new(0, 0)), Seg::new(V2::new(10, 0), V2::new(10, 0)), 0, false),
    ("Zero-length on segment", Seg::new(V2::new(5, 0), V2::new(5, 0)), Seg::new(V2::new(0, 0), V2::new(10, 0)), 0, true),
    ("Zero-length near segment, x overlaps but y differs", Seg::new(V2::new(5, 5), V2::new(5, 5)), Seg::new(V2::new(0, 0), V2::new(10, 0)), 0, false),
    ("Zero-length near segment, x overlaps but y differs, 4 clear", Seg::new(V2::new(5, 5), V2::new(5, 5)), Seg::new(V2::new(0, 0), V2::new(10, 0)), 4, false),
    ("Zero-length near segment, x overlaps but y differs, 5 clear", Seg::new(V2::new(5, 5), V2::new(5, 5)), Seg::new(V2::new(0, 0), V2::new(10, 0)), 5, false),
    ("Zero-length near segment, x overlaps but y differs, 6 clear", Seg::new(V2::new(5, 5), V2::new(5, 5)), Seg::new(V2::new(0, 0), V2::new(10, 0)), 6, true),
];

const SEG_VEC_COLLINEAR_CASES: &[(&str, Seg, Seg, bool)] = &[
    ("coincident", Seg::new(V2::new(0, 0), V2::new(10, 0)), Seg::new(V2::new(0, 0), V2::new(10, 0)), true),
    ("end-to-end", Seg::new(V2::new(0, 0), V2::new(10, 0)), Seg::new(V2::new(10, 0), V2::new(20, 0)), true),
    ("In segment", Seg::new(V2::new(0, 0), V2::new(10, 0)), Seg::new(V2::new(4, 0), V2::new(7, 0)), true),
    ("At side, parallel", Seg::new(V2::new(0, 0), V2::new(10, 0)), Seg::new(V2::new(4, 1), V2::new(7, 1)), false),
    ("crossing", Seg::new(V2::new(0, 0), V2::new(10, 0)), Seg::new(V2::new(5, -5), V2::new(5, 5)), false),
];

const SEG_VEC_PARALLEL_CASES: &[(&str, Seg, Seg, bool)] = &[
    ("coincident", Seg::new(V2::new(0, 0), V2::new(10, 0)), Seg::new(V2::new(0, 0), V2::new(10, 0)), true),
    ("end-to-end", Seg::new(V2::new(0, 0), V2::new(10, 0)), Seg::new(V2::new(10, 0), V2::new(20, 0)), true),
    ("In segment", Seg::new(V2::new(0, 0), V2::new(10, 0)), Seg::new(V2::new(4, 0), V2::new(7, 0)), true),
    ("At side, parallel", Seg::new(V2::new(0, 0), V2::new(10, 0)), Seg::new(V2::new(4, 1), V2::new(7, 1)), true),
    ("crossing", Seg::new(V2::new(0, 0), V2::new(10, 0)), Seg::new(V2::new(5, -5), V2::new(5, 5)), false),
];

const SEG_VEC_PERPENDICULAR_CASES: &[(&str, Seg, Seg, bool)] = &[
    ("coincident", Seg::new(V2::new(0, 0), V2::new(10, 0)), Seg::new(V2::new(0, 0), V2::new(10, 0)), false),
    ("end-to-end", Seg::new(V2::new(0, 0), V2::new(10, 0)), Seg::new(V2::new(10, 0), V2::new(20, 0)), false),
    ("In segment", Seg::new(V2::new(0, 0), V2::new(10, 0)), Seg::new(V2::new(4, 0), V2::new(7, 0)), false),
    ("At side, parallel", Seg::new(V2::new(0, 0), V2::new(10, 0)), Seg::new(V2::new(4, 1), V2::new(7, 1)), false),
    ("crossing 45 deg", Seg::new(V2::new(0, 0), V2::new(10, 0)), Seg::new(V2::new(0, 0), V2::new(5, 5)), false),
    ("very nearly perpendicular", Seg::new(V2::new(0, 0), V2::new(10, 0)), Seg::new(V2::new(0, 0), V2::new(1, 10)), true),
    ("not really perpendicular", Seg::new(V2::new(0, 0), V2::new(10, 0)), Seg::new(V2::new(0, 0), V2::new(3, 10)), false),
    ("perpendicular", Seg::new(V2::new(0, 0), V2::new(10, 0)), Seg::new(V2::new(0, 0), V2::new(0, 10)), true),
    ("perpendicular not intersecting", Seg::new(V2::new(0, 0), V2::new(10, 0)), Seg::new(V2::new(15, 5), V2::new(15, 10)), true),
];

const SEGMENT_AND_POINT_CASES: &[(&str, Seg, V2)] = &[
    ("Horizontal: point on edge of seg", Seg::new(V2::new(0, 0), V2::new(10, 0)), V2::new(0, 0)),
    ("Horizontal: point in middle of seg", Seg::new(V2::new(0, 0), V2::new(10, 0)), V2::new(5, 0)),
    ("Horizontal: point outside seg", Seg::new(V2::new(0, 0), V2::new(10, 0)), V2::new(20, 20)),
    ("Vertical: point on edge of seg", Seg::new(V2::new(0, 0), V2::new(0, 10)), V2::new(0, 0)),
    ("Vertical: point in middle of seg", Seg::new(V2::new(0, 0), V2::new(0, 10)), V2::new(0, 5)),
    ("Vertical: point outside seg", Seg::new(V2::new(0, 0), V2::new(0, 10)), V2::new(20, 20)),
];

const SEG_INTERSECT_CASES: &[(&str, Seg, Seg, bool, bool, bool, V2)] = &[
    ("Crossing at origin", Seg::new(V2::new(-10, 0), V2::new(10, 0)), Seg::new(V2::new(0, -10), V2::new(0, 10)), false, false, true, V2::new(0, 0)),
    ("Crossing at (5,5)", Seg::new(V2::new(0, 5), V2::new(10, 5)), Seg::new(V2::new(5, 0), V2::new(5, 10)), false, false, true, V2::new(5, 5)),
    ("T-junction intersection", Seg::new(V2::new(0, 0), V2::new(10, 0)), Seg::new(V2::new(5, -5), V2::new(5, 0)), false, false, true, V2::new(5, 0)),
    ("Parallel segments", Seg::new(V2::new(0, 0), V2::new(10, 0)), Seg::new(V2::new(0, 5), V2::new(10, 5)), false, false, false, V2::new(0, 0)),
    ("Separated segments", Seg::new(V2::new(0, 0), V2::new(5, 0)), Seg::new(V2::new(10, 0), V2::new(15, 0)), false, false, false, V2::new(0, 0)),
    ("Lines would intersect, but segments don't", Seg::new(V2::new(0, 0), V2::new(2, 0)), Seg::new(V2::new(5, -5), V2::new(5, 5)), false, false, false, V2::new(0, 0)),
    ("Endpoint touching - should intersect", Seg::new(V2::new(0, 0), V2::new(10, 0)), Seg::new(V2::new(10, 0), V2::new(20, 0)), false, false, true, V2::new(10, 0)),
    ("Endpoint touching - ignore endpoints", Seg::new(V2::new(0, 0), V2::new(10, 0)), Seg::new(V2::new(10, 0), V2::new(20, 0)), true, false, false, V2::new(0, 0)),
    ("Endpoint touching at angle", Seg::new(V2::new(0, 0), V2::new(10, 0)), Seg::new(V2::new(10, 0), V2::new(15, 5)), false, false, true, V2::new(10, 0)),
    ("Collinear overlapping segments", Seg::new(V2::new(0, 0), V2::new(10, 0)), Seg::new(V2::new(5, 0), V2::new(15, 0)), false, false, true, V2::new(7, 0)),
    ("Collinear non-overlapping segments", Seg::new(V2::new(0, 0), V2::new(5, 0)), Seg::new(V2::new(10, 0), V2::new(15, 0)), false, false, false, V2::new(0, 0)),
    ("Collinear touching at endpoint", Seg::new(V2::new(0, 0), V2::new(10, 0)), Seg::new(V2::new(10, 0), V2::new(20, 0)), false, false, true, V2::new(10, 0)),
    ("Collinear contained segment", Seg::new(V2::new(0, 0), V2::new(20, 0)), Seg::new(V2::new(5, 0), V2::new(15, 0)), false, false, true, V2::new(10, 0)),
    ("Collinear vertical overlapping", Seg::new(V2::new(5, 0), V2::new(5, 10)), Seg::new(V2::new(5, 5), V2::new(5, 15)), false, false, true, V2::new(5, 7)),
    ("Lines intersect, segments don't", Seg::new(V2::new(0, 0), V2::new(2, 0)), Seg::new(V2::new(5, -5), V2::new(5, 5)), false, true, true, V2::new(5, 0)),
    ("Parallel lines (infinite)", Seg::new(V2::new(0, 0), V2::new(10, 0)), Seg::new(V2::new(0, 5), V2::new(10, 5)), false, true, false, V2::new(0, 0)),
    ("Collinear lines (infinite)", Seg::new(V2::new(0, 0), V2::new(10, 0)), Seg::new(V2::new(20, 0), V2::new(30, 0)), false, true, true, V2::new(10, 0)),
    ("Zero-length segment intersection", Seg::new(V2::new(5, 5), V2::new(5, 5)), Seg::new(V2::new(0, 5), V2::new(10, 5)), false, false, true, V2::new(5, 5)),
    ("Both zero-length, same point", Seg::new(V2::new(5, 5), V2::new(5, 5)), Seg::new(V2::new(5, 5), V2::new(5, 5)), false, false, true, V2::new(5, 5)),
    ("Both zero-length, different points", Seg::new(V2::new(5, 5), V2::new(5, 5)), Seg::new(V2::new(10, 10), V2::new(10, 10)), false, false, false, V2::new(0, 0)),
    ("45-degree crossing", Seg::new(V2::new(0, 0), V2::new(10, 10)), Seg::new(V2::new(0, 10), V2::new(10, 0)), false, false, true, V2::new(5, 5)),
    ("Arbitrary angle crossing", Seg::new(V2::new(0, 0), V2::new(6, 8)), Seg::new(V2::new(0, 8), V2::new(6, 0)), false, false, true, V2::new(3, 4)),
    ("Far apart horizontal segments", Seg::new(V2::new(0, 0), V2::new(10, 0)), Seg::new(V2::new(100, 0), V2::new(110, 0)), false, false, false, V2::new(0, 0)),
    ("Far apart vertical segments", Seg::new(V2::new(0, 0), V2::new(0, 10)), Seg::new(V2::new(0, 100), V2::new(0, 110)), false, false, false, V2::new(0, 0)),
    ("Far apart diagonal segments", Seg::new(V2::new(0, 0), V2::new(10, 10)), Seg::new(V2::new(100, 100), V2::new(110, 110)), false, false, false, V2::new(0, 0)),
];

const SEG_LINE_INTERSECT_CASES: &[(&str, Seg, f64, f64, bool, V2)] = &[
    ("Horizontal segment, diagonal line", Seg::new(V2::new(0, 5), V2::new(10, 5)), 1.0, 0.0, true, V2::new(5, 5)),
    ("Vertical segment, horizontal line", Seg::new(V2::new(5, 0), V2::new(5, 10)), 0.0, 3.0, true, V2::new(5, 3)),
    ("Diagonal segment, horizontal line crossing", Seg::new(V2::new(0, 0), V2::new(10, 10)), 0.0, 5.0, true, V2::new(5, 5)),
    ("Diagonal segment, vertical line (steep slope)", Seg::new(V2::new(0, 0), V2::new(10, 10)), 1000.0, -5000.0, true, V2::new(5, 5)),
    ("Horizontal segment, parallel horizontal line", Seg::new(V2::new(0, 5), V2::new(10, 5)), 0.0, 10.0, false, V2::new(0, 0)),
    ("Diagonal segment, parallel line", Seg::new(V2::new(0, 0), V2::new(10, 10)), 1.0, 5.0, false, V2::new(0, 0)),
    ("Segment above line", Seg::new(V2::new(0, 10), V2::new(10, 10)), 0.0, 5.0, false, V2::new(0, 0)),
    ("Segment to left of steep line", Seg::new(V2::new(0, 0), V2::new(2, 2)), 1.0, 10.0, false, V2::new(0, 0)),
    ("Horizontal segment on horizontal line", Seg::new(V2::new(0, 5), V2::new(10, 5)), 0.0, 5.0, true, V2::new(5, 5)),
    ("Diagonal segment on diagonal line", Seg::new(V2::new(0, 0), V2::new(10, 10)), 1.0, 0.0, true, V2::new(5, 5)),
    ("Vertical segment, any line slope (collinear impossible)", Seg::new(V2::new(5, 0), V2::new(5, 10)), 2.0, -5.0, true, V2::new(5, 5)),
    ("Zero-length segment (point) on line", Seg::new(V2::new(3, 7), V2::new(3, 7)), 2.0, 1.0, true, V2::new(3, 7)),
    ("Zero-length segment (point) not on line", Seg::new(V2::new(3, 5), V2::new(3, 5)), 2.0, 1.0, false, V2::new(0, 0)),
    ("Line with zero slope (horizontal)", Seg::new(V2::new(0, 0), V2::new(10, 5)), 0.0, 2.5, true, V2::new(5, 2)),
    ("Very steep positive slope", Seg::new(V2::new(0, 0), V2::new(10, 1)), 100.0, -250.0, true, V2::new(2, 0)),
    ("Very steep negative slope", Seg::new(V2::new(0, 0), V2::new(10, 10)), -100.0, 505.0, true, V2::new(5, 5)),
    ("Fractional slope", Seg::new(V2::new(0, 0), V2::new(12, 8)), 0.5, 1.0, true, V2::new(6, 4)),
    ("Line passes through segment start point", Seg::new(V2::new(2, 3), V2::new(80, 90)), 1.0, 1.0, true, V2::new(2, 3)),
    ("Line passes through segment end point", Seg::new(V2::new(20, 30), V2::new(8, 9)), 1.0, 1.0, true, V2::new(8, 9)),
    ("Line intersects near endpoint", Seg::new(V2::new(0, 0), V2::new(10, 0)), 0.0, 0.0, true, V2::new(5, 0)),
    ("Nearly parallel lines", Seg::new(V2::new(0, 0), V2::new(1000, 1)), 0.0011, -0.05, true, V2::new(500, 1)),
    ("Line intersection outside segment bounds", Seg::new(V2::new(5, 5), V2::new(10, 10)), 1.0, -10.0, false, V2::new(0, 0)),
];

fn seg_collide_correct(a: &Seg, b: &Seg, clearance: i32, exp: bool) -> bool {
    let ab = a.collide(b, clearance, None);
    let ba = b.collide(a, clearance, None);
    ab == exp && ba == exp
}

fn seg_distance_correct(a: &Seg, b: &Seg, exp: i32) -> bool {
    let ab = a.distance_seg(b);
    let ba = b.distance_seg(a);
    ab == exp && ba == exp && seg_collide_correct(a, b, 0, exp == 0)
}

fn seg_vec_distance_correct(s: &Seg, v: V2, exp: i32) -> bool {
    assert!(s.squared_distance(v) >= 0);
    s.distance(v) == exp
}

fn seg_parallel_correct(a: &Seg, b: &Seg, exp: bool) -> bool {
    a.approx_parallel(b, 1) == exp && b.approx_parallel(a, 1) == exp
}

fn seg_perpendicular_correct(a: &Seg, b: &Seg, exp: bool) -> bool {
    a.approx_perpendicular(b) == exp && b.approx_perpendicular(a) == exp
}

#[test]
fn seg_seg_distance() {
    for (name, a, b, d) in SEG_SEG_DIST_CASES {
        assert!(seg_distance_correct(a, b, *d), "{name}");
    }
}

#[test]
fn seg_vec_distance() {
    for (name, s, v, d) in SEG_VEC_DIST_CASES {
        assert!(seg_vec_distance_correct(s, *v, *d), "{name}");
    }
}

#[test]
fn seg_seg_collision() {
    for (name, a, b, c, e) in SEG_SEG_COLL_CASES {
        assert!(seg_collide_correct(a, b, *c, *e), "{name}");
    }
}

#[test]
fn seg_seg_collinear() {
    for (name, a, b, e) in SEG_VEC_COLLINEAR_CASES {
        assert!(a.collinear(b) == *e && b.collinear(a) == *e, "{name}");
    }
}

#[test]
fn seg_seg_parallel() {
    for (name, a, b, e) in SEG_VEC_PARALLEL_CASES {
        assert!(seg_parallel_correct(a, b, *e), "{name}");
    }
}

#[test]
fn seg_seg_perpendicular() {
    for (name, a, b, e) in SEG_VEC_PERPENDICULAR_CASES {
        assert!(seg_perpendicular_correct(a, b, *e), "{name}");
    }
}

#[test]
fn seg_create_parallel() {
    for (name, s, v) in SEGMENT_AND_POINT_CASES {
        let p = s.parallel_seg(*v);
        assert!(seg_parallel_correct(&p, s, true), "{name}");
        assert!(seg_vec_distance_correct(&p, *v, 0), "{name}");
    }
}

#[test]
fn seg_create_perpendicular() {
    for (name, s, v) in SEGMENT_AND_POINT_CASES {
        let p = s.perpendicular_seg(*v);
        assert!(seg_perpendicular_correct(&p, s, true), "{name}");
        assert!(seg_vec_distance_correct(&p, *v, 0), "{name}");
    }
}

#[test]
fn line_distance_cases() {
    let cases: &[(&str, fn())] = &[
        ("line_distance", || {
    let s = Seg::from_coords(0, 0, 10, 0);
    assert_eq!(s.line_distance(V2::new(5, 0), false), 0);
    assert_eq!(s.line_distance(V2::new(5, 8), false), 8);
}),
        ("line_distance_sided", || {
    let s = Seg::from_coords(0, 0, 10, 0);
    assert_eq!(s.line_distance(V2::new(5, 8), true), 8);
    assert_eq!(s.line_distance(V2::new(5, -8), true), -8);
}),
    ];
    crate::test_ref::run_cases(cases);
}

fn near(p: V2, e: V2, tol: i32) -> bool {
    (p.x - e.x).abs() <= tol && (p.y - e.y).abs() <= tol
}

#[test]
fn seg_seg_intersection() {
    for (name, a, b, ign, lines, exp, pt) in SEG_INTERSECT_CASES {
        let ra = a.intersect(b, *ign, *lines);
        let rb = b.intersect(a, *ign, *lines);
        assert_eq!(ra.is_some(), *exp, "{name}");
        assert_eq!(rb.is_some(), *exp, "{name}");
        if *exp && *pt != V2::ZERO {
            assert!(near(ra.unwrap(), *pt, 1) && near(rb.unwrap(), *pt, 1), "{name}");
        }
    }
}

#[test]
fn seg_intersect_cases() {
    let cases: &[(&str, fn())] = &[
        ("intersect_large_coordinates", || {
    let a = Seg::from_coords(1000000000, 0, -1000000000, 0);
    let b = Seg::from_coords(0, 1000000000, 0, -1000000000);
    assert_eq!(a.intersect(&b, false, false), Some(V2::new(0, 0)));
}),
        ("intersect_overflow_detection", || {
    let m = i32::MAX;
    let a = Seg::from_coords(0, 0, m, m);
    let b = Seg::from_coords(m, 0, 0, m);
    let _ = a.intersect(&b, false, false);
}),
        ("intersect_precision_edge_cases", || {
    let a = Seg::from_coords(0, 0, 1000000, 1);
    let b = Seg::from_coords(500000, -1, 500000, 2);
    let i = a.intersect(&b, false, false).unwrap();
    assert_eq!(i.x, 500000);
    assert!(i.y >= 0 && i.y <= 1);
}),
        ("intersect_ignore_endpoints_edge_cases", || {
    let a = Seg::from_coords(0, 0, 10, 0);
    let b = Seg::from_coords(5, -5, 5, 5);
    assert_eq!(a.intersect(&b, false, false), Some(V2::new(5, 0)));
    assert_eq!(a.intersect(&b, true, false), Some(V2::new(5, 0)));
    let c = Seg::from_coords(10, 0, 20, 0);
    assert_eq!(a.intersect(&c, false, false), Some(V2::new(10, 0)));
    assert_eq!(a.intersect(&c, true, false), None);
}),
        ("intersect_collinear_regression_tests", || {
    let i = Seg::from_coords(0, 5, 10, 5)
        .intersect(&Seg::from_coords(5, 5, 15, 5), false, false)
        .unwrap();
    assert!(i.y == 5 && i.x >= 5 && i.x <= 10);
    let i = Seg::from_coords(3, 0, 3, 20)
        .intersect(&Seg::from_coords(3, 5, 3, 15), false, false)
        .unwrap();
    assert!(i.x == 3 && i.y >= 5 && i.y <= 15);
    let i = Seg::from_coords(0, 0, 10, 10)
        .intersect(&Seg::from_coords(5, 5, 15, 15), false, false)
        .unwrap();
    assert!(i.x >= 5 && i.x <= 10 && i.y >= 5 && i.y <= 10 && i.x == i.y);
    let s7 = Seg::from_coords(0, 0, 5, 0);
    let s8 = Seg::from_coords(5, 0, 10, 0);
    assert_eq!(s7.intersect(&s8, false, false), Some(V2::new(5, 0)));
    assert_eq!(s7.intersect(&s8, true, false), None);
    let s9 = Seg::from_coords(0, 0, 5, 0);
    assert_eq!(s9.intersect(&Seg::from_coords(10, 0, 15, 0), false, false), None);
}),
        ("intersect_bounding_box_optimization", || {
    let s1 = Seg::from_coords(0, 0, 10, 10);
    assert_eq!(s1.intersect(&Seg::from_coords(100, 100, 110, 110), false, false), None);
    let s3 = Seg::from_coords(0, 0, 10, 0);
    assert_eq!(s3.intersect(&Seg::from_coords(5, 5, 15, 5), false, false), None);
    let s6 = Seg::from_coords(10, 0, 0, 10);
    assert_eq!(s1.intersect(&s6, false, false), Some(V2::new(5, 5)));
}),
        ("intersect_line_vs_segment_mode", || {
    let s1 = Seg::from_coords(0, 0, 5, 0);
    let s2 = Seg::from_coords(10, -5, 10, 5);
    assert_eq!(s1.intersect(&s2, false, false), None);
    assert_eq!(s1.intersect(&s2, false, true), Some(V2::new(10, 0)));
    let s3 = Seg::from_coords(0, 0, 10, 0);
    let s4 = Seg::from_coords(20, 0, 30, 0);
    assert_eq!(s3.intersect(&s4, false, false), None);
    assert!(s3.intersect(&s4, false, true).is_some());
}),
        ("intersect_numerical_stability", || {
    let i = Seg::from_coords(0, 0, 1, 1)
        .intersect(&Seg::from_coords(0, 1, 1, 0), false, false)
        .unwrap();
    assert!(i.x >= 0 && i.x <= 1 && i.y >= 0 && i.y <= 1);
    let s3 = Seg::from_coords(0, 0, 1000, 1);
    assert_eq!(s3.intersect(&Seg::from_coords(0, 1, 1000, 2), false, false), None);
    let s5 = Seg::from_coords(0, 0, 1000000, 1);
    let i = s5.intersect(&Seg::from_coords(500000, -1, 500000, 2), false, false);
    assert_eq!(i.unwrap().x, 500000);
}),
        ("intersect_zero_length_segments", || {
    let p1 = V2::new(5, 5);
    let p2 = V2::new(10, 10);
    let ps1 = Seg::new(p1, p1);
    let ps2 = Seg::new(p2, p2);
    let normal = Seg::from_coords(0, 5, 10, 5);
    assert_eq!(ps1.intersect(&normal, false, false), Some(p1));
    assert_eq!(ps2.intersect(&normal, false, false), None);
    assert_eq!(ps1.intersect(&Seg::new(p1, p1), false, false), Some(p1));
    assert_eq!(ps1.intersect(&ps2, false, false), None);
    let line = Seg::from_coords(0, 0, 1, 1);
    let on_line = Seg::from_coords(100, 100, 100, 100);
    assert_eq!(on_line.intersect(&line, false, false), None);
    assert_eq!(on_line.intersect(&line, false, true), Some(V2::new(100, 100)));
}),
    ];
    crate::test_ref::run_cases(cases);
}

#[test]
fn seg_line_intersection() {
    for (name, s, slope, offset, exp, pt) in SEG_LINE_INTERSECT_CASES {
        let r = s.intersects_line(*slope, *offset);
        assert_eq!(r.is_some(), *exp, "{name}");
        if *exp && *pt != V2::ZERO {
            assert!(near(r.unwrap(), *pt, 1), "{name}: {r:?}");
        }
    }
}

#[test]
fn seg_line_intersect_cases() {
    let cases: &[(&str, fn())] = &[
        ("intersect_line_vertical_segments", || {
    let v = Seg::from_coords(5, 0, 5, 10);
    assert_eq!(v.intersects_line(0.0, 7.0), Some(V2::new(5, 7)));
    assert_eq!(v.intersects_line(2.0, -5.0), Some(V2::new(5, 5)));
    assert_eq!(v.intersects_line(1.0, 20.0), None);
}),
        ("intersect_line_vertical_segments_correction", || {
    let v = Seg::from_coords(5, 0, 5, 10);
    assert_eq!(v.intersects_line(1.0, 20.0), None);
    assert_eq!(v.intersects_line(0.5, 2.0), Some(V2::new(5, 5)));
}),
        ("intersect_line_vertical_segment_miss_beyond_int_range", || {
    let v = Seg::from_coords(95808800, -71602600, 95808800, -66903600);
    assert_eq!(v.intersects_line(-1.0, -2219500000.0), None);
    assert_eq!(v.intersects_line(1.0, 2219500000.0), None);
    assert_eq!(v.intersects_line(-1.0, 26000000.0), Some(V2::new(95808800, -69808800)));
}),
        ("intersect_line_parallel_detection", || {
    let h = Seg::from_coords(0, 5, 10, 5);
    assert_eq!(h.intersects_line(0.0, 8.0), None);
    assert_eq!(h.intersects_line(0.0, 5.0), Some(V2::new(5, 5)));
    let d = Seg::from_coords(0, 0, 10, 10);
    assert_eq!(d.intersects_line(1.0, 3.0), None);
    assert_eq!(d.intersects_line(1.0, 0.0), Some(V2::new(5, 5)));
}),
        ("intersect_line_precision_edge_cases", || {
    let s = Seg::from_coords(0, 100, 1000000, 101);
    if let Some(i) = s.intersects_line(1000.0, -499900.0) {
        assert!(i.x >= 0 && i.x <= 1000000 && i.y >= 100 && i.y <= 101);
    }
    let l = Seg::from_coords(1000000, 1000000, 2000000, 2000000);
    assert_eq!(l.intersects_line(1.0, 0.0), Some(V2::new(1500000, 1500000)));
}),
        ("intersect_line_zero_length_segments", || {
    let p = V2::new(10, 20);
    let s = Seg::new(p, p);
    assert_eq!(s.intersects_line(2.0, 0.0), Some(p));
    assert_eq!(s.intersects_line(3.0, 0.0), None);
    assert_eq!(s.intersects_line(0.0, 20.0), Some(p));
}),
    ];
    crate::test_ref::run_cases(cases);
}

