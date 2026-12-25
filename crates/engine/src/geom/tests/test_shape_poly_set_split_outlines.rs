// Port of KiCad 10.0.8 qa/tests/libs/kimath/geometry/test_shape_poly_set_split_outlines.cpp.

use super::fixtures::is_poly_set_valid;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;

fn simplified(coords: &[i32]) -> ShapePolySet {
    let mut outline1 = ShapeLineChain::from_coords(coords);
    outline1.set_closed(true);
    let mut poly = ShapePolySet::new();
    poly.add_outline(&outline1);
    poly.simplify();
    poly
}

#[test]
fn split_coincident_outlines() {
    let cases: &[(&str, fn())] = &[
        ("split_coincident_outline_opposite_direction", || {
    let poly = simplified(&[
        7600000, 9000000, 6600000, 9000000, 6600000, 8750000, 7000000, 8750000, 7000000, 9000000, 7250000, 9000000,
        7250000, 8500000, 7000000, 8500000, 7000000, 8750000, 6600000, 8750000, 6600000, 8000000, 7600000, 8000000,
    ]);
    assert_eq!(poly.outline_count(), 1);
    assert_eq!(poly.coutline(0).point_count(), 10);
    assert!(is_poly_set_valid(&poly));
}),
        ("split_coincident_outline_same_direction", || {
    let poly = simplified(&[
        9912310, 8325057, 9288816, 8948550, 8000000, 8567586, 9428364, 8547698, 9585009, 8652365, 9613140, 8624234,
        9471719, 8482813, 9428364, 8547698, 8000000, 8567586,
    ]);
    assert_eq!(poly.outline_count(), 1);
    assert_eq!(poly.coutline(0).point_count(), 7);
    assert!(is_poly_set_valid(&poly));
}),
    ];
    crate::test_ref::run_cases(cases);
}

