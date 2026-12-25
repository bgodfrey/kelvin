// Port of KiCad 10.0.8 qa/tests/libs/kimath/geometry/test_roundrect.cpp
// and test_shape_rect_corner.cpp.

use crate::geom::V2;
use crate::geom::roundrect::RoundRect;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::shape_rect::ShapeRect;

fn check_polygon_fits_rect(width: i32, height: i32, radius: i32) {
    let max_error = 100;
    let pos = V2::new(1000, 2000);
    let rr = RoundRect::new(ShapeRect::from_pos_size(pos, width, height), radius, false);
    let mut poly = ShapePolySet::new();
    rr.transform_to_polygon(&mut poly, max_error);
    assert_eq!(poly.outline_count(), 1);
    let bbox = poly.bbox(0);
    let tol = max_error as i64;
    assert!(((bbox.left() - pos.x) as i64).abs() <= tol);
    assert!(((bbox.top() - pos.y) as i64).abs() <= tol);
    assert!((bbox.width() - width as i64).abs() <= tol);
    assert!((bbox.height() - height as i64).abs() <= tol);
}

#[test]
fn roundrect_cases() {
    let cases: &[(&str, fn())] = &[
        ("circle_from_square", || {
    check_polygon_fits_rect(10000000, 10000000, 5000000);
}),
        ("oval_wide", || {
    check_polygon_fits_rect(20000000, 10000000, 5000000);
}),
        ("oval_tall", || {
    check_polygon_fits_rect(10000000, 20000000, 5000000);
}),
        ("normal_roundrect", || {
    check_polygon_fits_rect(20000000, 10000000, 2000000);
}),
        ("plain_rectangle", || {
    check_polygon_fits_rect(20000000, 10000000, 0);
}),
    ];
    crate::test_ref::run_cases(cases);
}
