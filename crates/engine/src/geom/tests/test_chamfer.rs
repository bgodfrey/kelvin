// Port of KiCad 10.0.8 qa/tests/libs/kimath/geometry/test_chamfer.cpp.

use super::fixtures::segments_have_same_end_points;
use crate::geom::V2;
use crate::geom::corner_operations::{ChamferParams, ChamferResult, compute_chamfer_points};
use crate::geom::seg::Seg;

fn seg(a: (i32, i32), b: (i32, i32)) -> Seg {
    Seg::new(V2::new(a.0, a.1), V2::new(b.0, b.1))
}

fn check_updated_seg(updated: Option<Seg>, expected: Option<Seg>) {
    assert_eq!(updated.is_some(), expected.is_some());
    if let (Some(updated), Some(expected)) = (updated, expected) {
        assert!(segments_have_same_end_points(&updated, &expected), "{updated:?} vs {expected:?}");
    }
}

fn do_chamfer_test_checks(seg_a: Seg, seg_b: Seg, params: ChamferParams, expected: Option<ChamferResult>) {
    let result = compute_chamfer_points(&seg_a, &seg_b, &params);
    assert_eq!(result.is_some(), expected.is_some());
    if let (Some(actual), Some(expected)) = (result, expected) {
        assert!(segments_have_same_end_points(&actual.chamfer, &expected.chamfer), "{:?} vs {:?}", actual.chamfer, expected.chamfer);
        check_updated_seg(actual.updated_seg_a, expected.updated_seg_a);
        check_updated_seg(actual.updated_seg_b, expected.updated_seg_b);
    }
}

fn params(a: i32, b: i32) -> ChamferParams {
    ChamferParams { chamfer_setback_a: a, chamfer_setback_b: b }
}

#[test]
fn chamfer_cases() {
    let cases: &[(&str, fn())] = &[
        ("simple_chamfer_at_origin", || {
    do_chamfer_test_checks(
        seg((0, 0), (1000, 0)),
        seg((0, 0), (0, 1000)),
        params(10, 10),
        Some(ChamferResult {
            chamfer: seg((10, 0), (0, 10)),
            updated_seg_a: Some(seg((10, 0), (1000, 0))),
            updated_seg_b: Some(seg((0, 10), (0, 1000))),
        }),
    );
}),
        ("simple_chamfer_not_at_origin", || {
    do_chamfer_test_checks(
        seg((1000, 1000), (2000, 1000)),
        seg((1000, 1000), (1000, 2000)),
        params(10, 10),
        Some(ChamferResult {
            chamfer: seg((1010, 1000), (1000, 1010)),
            updated_seg_a: Some(seg((1010, 1000), (2000, 1000))),
            updated_seg_b: Some(seg((1000, 1010), (1000, 2000))),
        }),
    );
}),
        ("asymmetric_chamfer", || {
    do_chamfer_test_checks(
        seg((0, 0), (1000, 0)),
        seg((0, 0), (0, 1000)),
        params(10, 100),
        Some(ChamferResult {
            chamfer: seg((10, 0), (0, 100)),
            updated_seg_a: Some(seg((10, 0), (1000, 0))),
            updated_seg_b: Some(seg((0, 100), (0, 1000))),
        }),
    );
}),
        ("chamfer_full_length", || {
    do_chamfer_test_checks(
        seg((0, 0), (1000, 0)),
        seg((0, 0), (0, 100)),
        params(100, 100),
        Some(ChamferResult { chamfer: seg((100, 0), (0, 100)), updated_seg_a: Some(seg((100, 0), (1000, 0))), updated_seg_b: None }),
    );
}),
        ("chamfer_over_full_length", || {
    do_chamfer_test_checks(seg((0, 0), (1000, 0)), seg((0, 0), (0, 100)), params(150, 150), None);
}),
    ];
    crate::test_ref::run_cases(cases);
}

