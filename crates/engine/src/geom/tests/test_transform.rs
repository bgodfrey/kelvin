use crate::geom::eda_angle::EdaAngle;
use crate::geom::transform::Transform;

fn close(angle: EdaAngle, degrees: f64) -> bool {
    (angle.as_degrees() - degrees).abs() < 1e-9
}

#[test]
fn map_angles_cases() {
    let cases: &[(&str, fn())] = &[
        ("map_angles_swaps_under_mirror", || {
    let (mut a1, mut a2) = (EdaAngle::degrees(0.0), EdaAngle::degrees(90.0));
    assert!(Transform::new(1, 0, 0, -1).map_angles(&mut a1, &mut a2));
    assert!(close(a1, -90.0) && close(a2, 0.0), "{a1:?} {a2:?}");

}),
        ("map_angles_swaps_under_identity_as_kicad_does", || {
    let (mut a1, mut a2) = (EdaAngle::degrees(10.0), EdaAngle::degrees(20.0));
    assert!(Transform::default().map_angles(&mut a1, &mut a2));
    assert!(close(a1, -340.0) && close(a2, 10.0), "{a1:?} {a2:?}");
}),
    ];
    crate::test_ref::run_cases(cases);
}
