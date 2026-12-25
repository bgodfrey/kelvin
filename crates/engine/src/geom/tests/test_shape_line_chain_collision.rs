// Port of KiCad 10.0.8 qa/tests/libs/kimath/geometry/test_shape_line_chain_collision.cpp.

use crate::geom::V2;
use crate::geom::shape::ShapeRef;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_line_chain::ShapeLineChain;

fn line(a: V2, b: V2) -> ShapeLineChain {
    let mut chain = ShapeLineChain::new();
    chain.append(a, false);
    chain.append(b, false);
    chain
}

fn arc_chain(a: V2, b: V2, c: V2) -> ShapeLineChain {
    let mut chain = ShapeLineChain::new();
    chain.append_arc(&ShapeArc::new(a, b, c, 0));
    chain
}

fn collide(a: &ShapeLineChain, b: &ShapeLineChain, clearance: i32) -> (bool, i32, V2) {
    let mut actual = 0;
    let mut location = V2::ZERO;
    let collided =
        ShapeRef::LineChain(a).collide(&ShapeRef::LineChain(b), clearance, Some(&mut actual), Some(&mut location));
    (collided, actual, location)
}

#[test]
fn linechain_collide_cases() {
    let cases: &[(&str, fn())] = &[
        ("collide_line_to_line", || {
    let line_a = line(V2::new(0, 0), V2::new(10, 0));
    let line_b = line(V2::new(5, 5), V2::new(5, -5));
    assert_eq!(collide(&line_a, &line_b, 0), (true, 0, V2::new(5, 0)));
}),
        ("collide_line_to_arc", || {
    let line_a = line(V2::new(0, 0), V2::new(10, 0));
    let arc_b = arc_chain(V2::new(5, 5), V2::new(6, 4), V2::new(7, 0));
    assert_eq!(collide(&line_a, &arc_b, 0), (true, 0, V2::new(7, 0)));
}),
        ("collide_arc_to_arc", || {
    let arc_a = arc_chain(V2::new(0, 0), V2::new(10, 0), V2::new(5, 5));
    let arc_b = arc_chain(V2::new(5, 5), V2::new(5, -5), V2::new(10, 0));
    assert_eq!(collide(&arc_a, &arc_b, 0), (true, 0, V2::new(5, 5)));
}),
        ("collide_with_clearance", || {
    let line_a = line(V2::new(0, 0), V2::new(10, 0));
    let line_b = line(V2::new(5, 6), V2::new(-5, 6));
    assert_eq!(collide(&line_a, &line_b, 7), (true, 6, V2::new(0, 0)));
}),
        ("collide_no_clearance", || {
    let line_a = line(V2::new(0, 0), V2::new(10, 0));
    let line_b = line(V2::new(5, 6), V2::new(-5, 6));
    let (collided, actual, _) = collide(&line_a, &line_b, 0);
    assert!(!collided);
    assert_eq!(actual, 0);
}),
    ];
    crate::test_ref::run_cases(cases);
}

