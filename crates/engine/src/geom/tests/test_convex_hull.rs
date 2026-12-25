use crate::geom::V2;
use crate::geom::convex_hull::{build_convex_hull, build_convex_hull_of_poly_set};
use crate::geom::eda_angle::ANGLE_90;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;

fn pts(p: &[(i32, i32)]) -> Vec<V2> {
    p.iter().map(|&(x, y)| V2::new(x, y)).collect()
}

#[test]
fn convex_hull_cases() {
    let cases: &[(&str, fn())] = &[
        ("hull_drops_interior_and_collinear_points", || {
    let mut result = Vec::new();
    build_convex_hull(&mut result, &pts(&[(0, 0), (10, 0), (10, 10), (0, 10), (5, 5), (5, 0)]));
    assert_eq!(result, pts(&[(0, 0), (10, 0), (10, 10), (0, 10)]));
}),
        ("hull_of_one_point_leaves_result_unchanged", || {
    let mut result = pts(&[(7, 7)]);
    build_convex_hull(&mut result, &pts(&[(1, 2)]));
    assert_eq!(result, pts(&[(7, 7)]));
}),
        ("hull_of_poly_set_is_rotated_then_moved", || {
    let mut set = ShapePolySet::new();
    set.add_outline(&ShapeLineChain::from_points(&pts(&[(0, 0), (10, 0), (10, 10)]), true));
    set.add_outline(&ShapeLineChain::from_points(&pts(&[(0, 10), (5, 5)]), true));
    let mut result = Vec::new();
    build_convex_hull_of_poly_set(&mut result, &set, V2::new(100, 200), ANGLE_90);
    assert_eq!(result, pts(&[(100, 200), (100, 190), (110, 190), (110, 200)]));
}),
    ];
    crate::test_ref::run_cases(cases);
}

