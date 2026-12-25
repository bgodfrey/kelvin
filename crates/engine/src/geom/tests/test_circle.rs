// Port of KiCad 10.0.8 qa/tests/libs/kimath/geometry/test_circle.cpp.

use super::fixtures::check_unordered_matches;
use crate::geom::V2;
use crate::geom::circle::Circle;
use crate::geom::seg::Seg;
use crate::geom::shape::MIN_PRECISION_IU;

fn compare_length(a: i32, b: i32) -> bool {
    !(a > b + MIN_PRECISION_IU || a < b - MIN_PRECISION_IU)
}

fn compare_vector2i(a: &V2, b: &V2) -> bool {
    compare_length(a.x, b.x) && compare_length(a.y, b.y)
}

const fn c(x: i32, y: i32, r: i32) -> Circle {
    Circle::new(V2::new(x, y), r)
}

const fn s(ax: i32, ay: i32, bx: i32, by: i32) -> Seg {
    Seg::new(V2::new(ax, ay), V2::new(bx, by))
}

fn pts(p: &[(i32, i32)]) -> Vec<V2> {
    p.iter().map(|&(x, y)| V2::new(x, y)).collect()
}

#[test]
fn intersect_circle() {
    let cases: [(&str, Circle, Circle, Vec<V2>); 10] = [
        ("two point aligned", c(10, 10, 20), c(10, 45, 20), pts(&[(0, 27), (21, 27)])),
        ("two point angled", c(10, 10, 20), c(20, 20, 20), pts(&[(2, 28), (28, 2)])),
        ("tangent aligned, external", c(10, 10, 20), c(10, 50, 20), pts(&[(10, 30)])),
        ("tangent aligned, internal", c(10, 10, 40), c(10, 30, 20), pts(&[(10, 50)])),
        ("no intersection", c(10, 10, 20), c(10, 51, 20), vec![]),
        ("KiROUND overflow 1", c(44798001, -94001999, 200001), c(44797999, -94001999, 650001), vec![]),
        ("KiROUND overflow 2", c(50747999, -92402001, 650001), c(50748001, -92402001, 200001), vec![]),
        ("KiROUND overflow 3", c(43947999, -92402001, 650001), c(43948001, -92402001, 200001), vec![]),
        ("KiROUND overflow 4", c(46497999, -94001999, 200001), c(46498001, -94001999, 650001), vec![]),
        ("Co-centered, same radius", c(205999999, 136367974, 3742026), c(205999999, 136367974, 3742026), vec![]),
    ];
    for (name, c1, c2, expected) in cases {
        let ret1 = c1.intersect(&c2);
        assert_eq!(expected.len(), ret1.len(), "{name} Case 1");
        check_unordered_matches(&expected, &ret1, compare_vector2i);
        let ret2 = c2.intersect(&c1);
        assert_eq!(expected.len(), ret2.len(), "{name} Case 2");
        check_unordered_matches(&expected, &ret2, compare_vector2i);
    }
}

#[test]
fn intersect_line() {
    let cases: [(&str, Circle, Seg, Vec<V2>); 5] = [
        ("two point aligned", c(0, 0, 20), s(10, 45, 10, 40), pts(&[(10, -17), (10, 17)])),
        ("two point angled", c(0, 0, 20), s(-20, -40, 20, 40), pts(&[(8, 17), (-8, -17)])),
        ("tangent", c(0, 0, 20), s(20, 0, 20, 40), pts(&[(20, 0)])),
        ("no intersection", c(0, 0, 20), s(25, 0, 25, 40), vec![]),
        ("intersection, seg end points inside circle", c(0, 0, 20), s(0, 10, 0, -10), pts(&[(0, 20), (0, -20)])),
    ];
    for (name, circle, seg, expected) in cases {
        let ret = circle.intersect_line(&seg);
        assert_eq!(expected.len(), ret.len(), "{name}");
        check_unordered_matches(&expected, &ret, compare_vector2i);
    }
}

#[test]
fn construct_from_tan_tan_pt() {
    let cases = [
        ("90 degree segs, point on seg", s(0, 0, 0, 1000), s(0, 0, 1000, 0), (0, 400), c(400, 400, 400)),
        ("90 degree segs, point floating", s(0, 0, 0, 1000), s(0, 0, 1000, 0), (200, 100), c(500, 500, 500)),
        ("45 degree segs, point on seg", s(0, 0, 1000, 0), s(0, 0, 1000, 1000), (400, 0), c(400, 166, 166)),
        (
            "45 degree segs, point floating",
            s(0, 0, 1000000, 0),
            s(0, 0, 1000000, 1000000),
            (200000, 100000),
            c(332439, 137701, 137701),
        ),
        (
            "135 degree segs, point on seg",
            s(0, 0, 1000000, 0),
            s(0, 0, -1000000, 1000000),
            (400000, 0),
            c(400009, 965709, 965709),
        ),
        ("135 degree segs, point floating", s(0, 0, 1000, 0), s(0, 0, -1000, 1000), (200, 100), c(814, 1964, 1964)),
        ("point on intersection", s(10, 0, 1000, 0), s(10, 0, -1000, 1000), (10, 0), c(10, 0, 0)),
    ];
    for (name, seg_a, seg_b, (x, y), expected) in cases {
        let mut circle = Circle::default();
        circle.construct_from_tan_tan_pt(&seg_a, &seg_b, V2::new(x, y));
        assert!(compare_vector2i(&expected.center, &circle.center), "{name}: center {:?}", circle.center);
        assert!(compare_length(expected.radius, circle.radius), "{name}: radius {}", circle.radius);
    }
}
