// Port of KiCad 10.0.8 qa/tests/libs/kimath/geometry/test_arc_chord_params.cpp.

use std::f64::consts::PI;

use super::fixtures::is_close;
use crate::geom::V2;
use crate::geom::arc_chord_params::ArcChordParams;
use crate::geom::util::ki_round;

fn computed(start: V2, mid: V2, end: V2) -> ArcChordParams {
    let mut params = ArcChordParams::default();
    assert!(params.compute(start, mid, end));
    params
}

#[test]
fn degenerate_cases() {
    let mut params = ArcChordParams::default();
    assert!(!params.compute(V2::new(0, 0), V2::new(500000, 0), V2::new(1000000, 0)));
    assert!(!params.is_valid());
    assert!(!params.compute(V2::new(0, 0), V2::new(500000, 500000), V2::new(0, 0)));
    assert!(!params.is_valid());
    assert!(!params.compute(V2::new(100, 100), V2::new(100, 100), V2::new(100, 100)));
    assert!(!params.is_valid());
}

#[test]
fn arc_chord_params() {
    let cases: &[(&str, fn())] = &[
        ("quarter_circle", || {
    let radius = 1000000;
    let mid_coord = ki_round(radius as f64 * 2.0_f64.sqrt() / 2.0);
    let params = computed(V2::new(radius, 0), V2::new(mid_coord, mid_coord), V2::new(0, radius));
    assert!(params.is_valid());
    assert!(is_close(params.radius(), radius as f64, 0.1));
    assert!(is_close(params.arc_angle(), PI / 2.0, 0.1));
    let center = params.center_point();
    assert!(center.x.abs() <= 1.0);
    assert!(center.y.abs() <= 1.0);
    assert!(is_close(params.chord_length(), radius as f64 * 2.0_f64.sqrt(), 0.1));
    let expected_sagitta = radius as f64 * (1.0 - 2.0_f64.sqrt() / 2.0);
    assert!(is_close(params.sagitta(), expected_sagitta, 0.1));
}),
        ("semicircle", || {
    let radius = 500000;
    let params = computed(V2::new(-radius, 0), V2::new(0, radius), V2::new(radius, 0));
    assert!(params.is_valid());
    assert!(is_close(params.radius(), radius as f64, 0.1));
    assert!(is_close(params.arc_angle(), PI, 0.1));
    let center = params.center_point();
    assert!(center.x.abs() <= 1.0);
    assert!(center.y.abs() <= 1.0);
    assert!(is_close(params.chord_length(), 2.0 * radius as f64, 0.1));
    assert!(is_close(params.sagitta(), radius as f64, 0.1));
    assert!(params.center_offset().abs() <= 1.0);
}),
        ("shallow_arc", || {
    let radius = 10000000;
    let arc_angle_rad = 10.0 * PI / 180.0;
    let half_angle = arc_angle_rad / 2.0;
    let r = radius as f64;
    let start = V2::new(ki_round(r * (-half_angle).cos()), ki_round(r * (-half_angle).sin()));
    let end = V2::new(ki_round(r * half_angle.cos()), ki_round(r * half_angle.sin()));
    let params = computed(start, V2::new(radius, 0), end);
    assert!(params.is_valid());
    assert!(is_close(params.radius(), r, 0.5));
    assert!(is_close(params.arc_angle(), arc_angle_rad, 1.0));
    let center = params.center_point();
    assert!(center.x.abs() <= 100.0);
    assert!(center.y.abs() <= 100.0);
}),
        ("offset_center", || {
    let (cx, cy, radius) = (1000000, 1000000, 500000);
    let mid_coord = ki_round(radius as f64 * 2.0_f64.sqrt() / 2.0);
    let params = computed(V2::new(cx + radius, cy), V2::new(cx + mid_coord, cy + mid_coord), V2::new(cx, cy + radius));
    assert!(params.is_valid());
    assert!(is_close(params.radius(), radius as f64, 0.1));
    let center = params.center_point();
    assert!(is_close(center.x, cx as f64, 0.1));
    assert!(is_close(center.y, cy as f64, 0.1));
}),
        ("arc_direction", || {
    let radius = 1000000;
    let start = V2::new(radius, 0);
    let end = V2::new(-radius, 0);
    let ccw = computed(start, V2::new(0, radius), end);
    let cw = computed(start, V2::new(0, -radius), end);
    assert!(is_close(ccw.radius(), radius as f64, 0.1));
    assert!(is_close(cw.radius(), radius as f64, 0.1));
    assert!(is_close(ccw.arc_angle(), PI, 0.1));
    assert!(is_close(cw.arc_angle(), PI, 0.1));
    assert!(is_close(ccw.normal_unit_vec().y, -cw.normal_unit_vec().y, 0.1));
}),
        ("major_arc", || {
    let radius = 1000000;
    let mid_coord = ki_round(radius as f64 * 2.0_f64.sqrt() / 2.0);
    let params = computed(V2::new(radius, 0), V2::new(-mid_coord, -mid_coord), V2::new(0, radius));
    assert!(params.is_valid());
    assert!(is_close(params.radius(), radius as f64, 0.5));
    assert!(is_close(params.arc_angle(), 3.0 * PI / 2.0, 1.0));
}),
    ];
    crate::test_ref::run_cases(cases);
}

#[test]
fn start_end_angles() {
    let radius = 1000000;
    let params = computed(V2::new(radius, 0), V2::new(0, radius), V2::new(-radius, 0));
    assert!(is_close(params.start_angle().as_degrees(), 0.0, 1.0));
    assert!(is_close(params.end_angle().as_degrees().abs(), 180.0, 1.0));
}
