// Port of KiCad 10.0.8 qa/tests/libs/kimath/geometry/test_segment.cpp.

use crate::geom::V2;
use crate::geom::seg::Seg;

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

fn seg_vec_distance_correct(s: &Seg, v: V2, exp: i32) -> bool {
    assert!(s.squared_distance(v) >= 0);
    s.distance(v) == exp
}

#[test]
fn seg_vec_distance() {
    for (name, s, v, d) in SEG_VEC_DIST_CASES {
        assert!(seg_vec_distance_correct(s, *v, *d), "{name}");
    }
}
