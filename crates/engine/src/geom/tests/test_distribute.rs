// Port of KiCad 10.0.8 qa/tests/libs/kimath/geometry/test_distribute.cpp.

use crate::geom::distribute::{get_deltas_for_distribute_by_gaps, get_deltas_for_distribute_by_points};

fn check_deltas(deltas: &[i32], expected: &[i32]) {
    assert_eq!(deltas.len(), expected.len());
    assert_eq!(deltas[0], 0);
    assert_eq!(deltas[deltas.len() - 1], 0);
    assert_eq!(deltas, expected);
}

#[test]
fn distribute_gaps_cases() {
    let cases: &[(&str, fn())] = &[
        ("distribute_gaps_no_change_needed", || {
    check_deltas(&get_deltas_for_distribute_by_gaps(&[(0, 100), (200, 300), (400, 500)]), &[0, 0, 0]);
}),
        ("distribute_gaps_simple_shift_needed", || {
    check_deltas(&get_deltas_for_distribute_by_gaps(&[(0, 100), (149, 249), (400, 500)]), &[0, 51, 0]);
}),
        ("distribute_gaps_rounding", || {
    check_deltas(&get_deltas_for_distribute_by_gaps(&[(-100, 0), (0, 100), (0, 100), (300, 400)]), &[0, 33, 167, 0]);
}),
    ];
    crate::test_ref::run_cases(cases);
}

#[test]
fn distribute_points_cases() {
    let cases: &[(&str, fn())] = &[
        ("distribute_points_no_change_needed", || {
    check_deltas(&get_deltas_for_distribute_by_points(&[0, 100, 200, 300, 400]), &[0, 0, 0, 0, 0]);
}),
        ("distribute_points_simple_shift_needed", || {
    check_deltas(&get_deltas_for_distribute_by_points(&[0, 49, 200]), &[0, 51, 0]);
}),
        ("distribute_points_rounding", || {
    check_deltas(&get_deltas_for_distribute_by_points(&[0, 0, 0, 100]), &[0, 33, 67, 0]);
}),
    ];
    crate::test_ref::run_cases(cases);
}

