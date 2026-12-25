// Port of KiCad 10.0.8 qa/tests/libs/kimath/geometry/test_shape_poly_set_arcs.cpp.

use super::fixtures::{CommonTestData, check_unordered_matches, is_poly_set_valid};
use crate::geom::shape_arc::ShapeArc;

fn arcs_of(poly: &crate::geom::shape_poly_set::ShapePolySet) -> Vec<ShapeArc> {
    let mut arcs = Vec::new();
    poly.get_arcs(&mut arcs);
    arcs
}

#[test]
fn test_simplify() {
    let test_data = CommonTestData::new();
    for test_case in [&test_data.holey_curved_poly_single, &test_data.curved_poly_wrap_round] {
        let mut test_poly = test_case.clone();
        let original_area = test_poly.area();
        let original_arcs = arcs_of(&test_poly);
        for _ in 1..=3 {
            test_poly.simplify();
            let found_arcs = arcs_of(&test_poly);
            assert!(is_poly_set_valid(&test_poly));
            assert_eq!(test_poly.area(), original_area);
            assert_eq!(original_arcs.len(), found_arcs.len());
            check_unordered_matches(&original_arcs, &found_arcs, |a, b| a == b || a.reversed() == *b);
        }
    }
}
