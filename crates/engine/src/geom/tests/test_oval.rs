// Port of KiCad 10.0.8 qa/tests/libs/kimath/geometry/test_oval.cpp.

use crate::geom::V2;
use crate::geom::eda_angle::ANGLE_45;
use crate::geom::oval::{OVAL_ALL_KEY_POINTS, get_oval_key_points};
use crate::geom::point_types::{PT_CENTER, PT_END, PT_MID, PT_QUADRANT, TypedPoint2I};
use crate::geom::shape_segment::ShapeSegment;
use crate::geom::trigo::get_rotated;

fn do_oval_point_test_checks(oval: ShapeSegment, expected: &[((i32, i32), i32)]) {
    let expected: Vec<TypedPoint2I> = expected.iter().map(|&((x, y), t)| TypedPoint2I::new(V2::new(x, y), t)).collect();
    let actual = get_oval_key_points(&oval, OVAL_ALL_KEY_POINTS);
    for p in &expected {
        assert!(actual.contains(p), "expected item not found: {p:?} in {actual:?}");
    }
    for p in &actual {
        assert!(expected.contains(p), "unexpected item: {p:?}");
    }
    assert_eq!(expected.len(), actual.len());
}

#[test]
fn oval_cases() {
    let cases: &[(&str, fn())] = &[
        ("simple_oval_vertical", || {
    do_oval_point_test_checks(
        ShapeSegment::new(V2::new(0, -1000), V2::new(0, 1000), 1000),
        &[
            ((0, 0), PT_CENTER),
            ((0, 1500), PT_QUADRANT),
            ((0, -1500), PT_QUADRANT),
            ((500, 0), PT_MID),
            ((-500, 0), PT_MID),
            ((0, 1000), PT_CENTER),
            ((0, -1000), PT_CENTER),
            ((500, 1000), PT_END),
            ((500, -1000), PT_END),
            ((-500, 1000), PT_END),
            ((-500, -1000), PT_END),
        ],
    );
}),
        ("simple_oval_horizontal", || {
    do_oval_point_test_checks(
        ShapeSegment::new(V2::new(-1000, 0), V2::new(1000, 0), 1000),
        &[
            ((0, 0), PT_CENTER),
            ((0, 500), PT_MID),
            ((0, -500), PT_MID),
            ((1500, 0), PT_QUADRANT),
            ((-1500, 0), PT_QUADRANT),
            ((1000, 0), PT_CENTER),
            ((-1000, 0), PT_CENTER),
            ((1000, 500), PT_END),
            ((1000, -500), PT_END),
            ((-1000, 500), PT_END),
            ((-1000, -500), PT_END),
        ],
    );
}),
        ("simple_oval_45_degrees", || {
    do_oval_point_test_checks(
        ShapeSegment::new(get_rotated(V2::new(-1500, 0), ANGLE_45), get_rotated(V2::new(1500, 0), ANGLE_45), 1000),
        &[
            ((0, 0), PT_CENTER),
            ((1414, -1414), PT_END),
            ((-1414, 1414), PT_END),
            ((354, 354), PT_MID),
            ((-354, -354), PT_MID),
            ((-1414, 707), PT_END),
            ((1414, -707), PT_END),
            ((-707, 1414), PT_END),
            ((707, -1414), PT_END),
            ((1061, -1061), PT_CENTER),
            ((-1061, 1061), PT_CENTER),
            ((-1061 - 500, 1061), PT_QUADRANT),
            ((-1061, 1061 + 500), PT_QUADRANT),
            ((1061 + 500, -1061), PT_QUADRANT),
            ((1061, -1061 - 500), PT_QUADRANT),
        ],
    );
}),
    ];
    crate::test_ref::run_cases(cases);
}

