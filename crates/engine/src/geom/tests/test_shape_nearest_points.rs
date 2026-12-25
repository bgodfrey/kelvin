// Port of KiCad 10.0.8 qa/tests/libs/kimath/geometry/test_shape_nearest_points.cpp.

use crate::geom::V2;
use crate::geom::seg::Seg;
use crate::geom::shape::{Shape, ShapeRef};
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_circle::ShapeCircle;
use crate::geom::shape_compound::ShapeCompound;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::shape_rect::ShapeRect;
use crate::geom::shape_segment::ShapeSegment;

fn np(a: ShapeRef<'_>, b: ShapeRef<'_>) -> (bool, V2, V2) {
    let (mut pt_a, mut pt_b) = (V2::ZERO, V2::ZERO);
    let result = a.nearest_points(&b, &mut pt_a, &mut pt_b);
    (result, pt_a, pt_b)
}

fn circle(x: i32, y: i32, r: i32) -> ShapeCircle {
    ShapeCircle::new(V2::new(x, y), r)
}

fn rect(x0: i32, y0: i32, x1: i32, y1: i32) -> ShapeRect {
    ShapeRect::from_corners(V2::new(x0, y0), V2::new(x1, y1))
}

fn chain(points: &[(i32, i32)]) -> ShapeLineChain {
    let mut c = ShapeLineChain::new();
    for &(x, y) in points {
        c.append(V2::new(x, y), false);
    }
    c
}

fn arc(a: (i32, i32), b: (i32, i32), c: (i32, i32)) -> ShapeArc {
    ShapeArc::new(V2::new(a.0, a.1), V2::new(b.0, b.1), V2::new(c.0, c.1), 0)
}

fn seg_shape(a: (i32, i32), b: (i32, i32), width: i32) -> ShapeSegment {
    ShapeSegment::new(V2::new(a.0, a.1), V2::new(b.0, b.1), width)
}

#[test]
fn nearest_points_cases() {
    let cases: &[(&str, fn())] = &[
        ("circle_to_circle_separate", || {
    let (a, b) = (circle(0, 0, 5), circle(20, 0, 5));
    assert_eq!(np(ShapeRef::Circle(&a), ShapeRef::Circle(&b)), (true, V2::new(5, 0), V2::new(15, 0)));
}),
        ("circle_to_circle_concentric", || {
    let (a, b) = (circle(0, 0, 5), circle(0, 0, 10));
    assert_eq!(np(ShapeRef::Circle(&a), ShapeRef::Circle(&b)), (true, V2::new(5, 0), V2::new(10, 0)));
}),
        ("circle_to_circle_overlapping", || {
    let (a, b) = (circle(0, 0, 5), circle(6, 0, 5));
    assert_eq!(np(ShapeRef::Circle(&a), ShapeRef::Circle(&b)), (true, V2::new(5, 0), V2::new(1, 0)));
}),
        ("circle_to_rect_outside", || {
    let (c, r) = (circle(-10, 5, 3), rect(0, 0, 10, 10));
    assert_eq!(np(ShapeRef::Circle(&c), ShapeRef::Rect(&r)), (true, V2::new(-7, 5), V2::new(0, 5)));
}),
        ("circle_to_rect_inside", || {
    let (c, r) = (circle(5, 5, 2), rect(0, 0, 10, 10));
    assert_eq!(np(ShapeRef::Circle(&c), ShapeRef::Rect(&r)), (true, V2::new(3, 5), V2::new(0, 5)));
}),
        ("circle_to_segment", || {
    let (c, s) = (circle(0, 5, 2), seg_shape((-5, 0), (5, 0), 0));
    assert_eq!(np(ShapeRef::Circle(&c), ShapeRef::Segment(&s)), (true, V2::new(0, 3), V2::new(0, 0)));
}),
        ("circle_to_segment_center_on_segment", || {
    let (c, s) = (circle(0, 0, 3), seg_shape((-5, 0), (5, 0), 0));
    assert_eq!(np(ShapeRef::Circle(&c), ShapeRef::Segment(&s)), (true, V2::new(0, 3), V2::new(0, 0)));
}),
        ("rect_to_rect_separate", || {
    let (a, b) = (rect(0, 0, 5, 5), rect(10, 0, 25, 25));
    assert_eq!(np(ShapeRef::Rect(&a), ShapeRef::Rect(&b)), (true, V2::new(5, 0), V2::new(10, 0)));
}),
        ("rect_to_rect_corner", || {
    let (a, b) = (rect(0, 0, 5, 5), rect(7, 7, 25, 25));
    assert_eq!(np(ShapeRef::Rect(&a), ShapeRef::Rect(&b)), (true, V2::new(5, 5), V2::new(7, 7)));
}),
        ("line_chain_to_line_chain", || {
    let a = chain(&[(0, 0), (10, 0), (10, 10)]);
    let b = chain(&[(5, 5), (15, 5)]);
    assert_eq!(np(ShapeRef::LineChain(&a), ShapeRef::LineChain(&b)), (true, V2::new(10, 5), V2::new(10, 5)));
}),
        ("line_chain_with_arc", || {
    let a = chain(&[(0, 0), (10, 0)]);
    let mut b = ShapeLineChain::new();
    b.append_arc(&arc((5, 10), (10, 5), (15, 10)));
    assert_eq!(np(ShapeRef::LineChain(&a), ShapeRef::LineChain(&b)), (true, V2::new(10, 0), V2::new(10, 10)));
}),
        ("arc_to_arc", || {
    let a = arc((0, 0), (5, 5), (10, 0));
    let b = arc((15, 0), (20, 5), (25, 0));
    let (pt_a, pt_b, _) = a.nearest_points_arc(&b);
    assert!(pt_a.x <= 10 && pt_a.x >= 0);
    assert!(pt_b.x >= 15 && pt_b.x <= 25);
}),
        ("arc_to_circle", || {
    let a = arc((0, 0), (5, 5), (10, 0));
    let (pt_a, pt_b, _) = a.nearest_points_circle(&circle(5, 10, 3));
    assert!(pt_a.y >= 0);
    assert_eq!(pt_b, V2::new(5, 7));
}),
        ("segment_to_segment", || {
    let (a, b) = (seg_shape((0, 0), (10, 0), 2), seg_shape((5, 5), (5, 15), 2));
    assert_eq!(np(ShapeRef::Segment(&a), ShapeRef::Segment(&b)), (true, V2::new(5, 1), V2::new(5, 4)));
}),
        ("segment_to_circle", || {
    let (s, c) = (seg_shape((0, 0), (10, 0), 4), circle(5, 10, 3));
    assert_eq!(np(ShapeRef::Segment(&s), ShapeRef::Circle(&c)), (true, V2::new(5, 2), V2::new(5, 7)));
}),
        ("compound_shapes", || {
    let mut a = ShapeCompound::new();
    a.add_shape(Shape::Circle(circle(0, 0, 5)));
    a.add_shape(Shape::Rect(rect(10, 0, 5, 5)));
    let mut b = ShapeCompound::new();
    b.add_shape(Shape::Circle(circle(20, 0, 3)));
    assert_eq!(np(ShapeRef::Compound(&a), ShapeRef::Compound(&b)), (true, V2::new(10, 0), V2::new(17, 0)));
}),
        ("poly_set_to_circle", || {
    let mut poly_set = ShapePolySet::new();
    poly_set.new_outline();
    for (x, y) in [(0, 0), (10, 0), (10, 10), (0, 10)] {
        poly_set.append(V2::new(x, y), -1, -1);
    }
    let c = circle(15, 5, 3);
    let (result, _, pt_b) = np(ShapeRef::PolySet(&poly_set), ShapeRef::Circle(&c));
    assert!(result);
    assert_eq!(pt_b, V2::new(12, 5));
}),
        ("rect_to_segment", || {
    let (r, s) = (rect(0, 0, 10, 10), seg_shape((15, 5), (25, 5), 0));
    assert_eq!(np(ShapeRef::Rect(&r), ShapeRef::Segment(&s)), (true, V2::new(10, 5), V2::new(15, 5)));
}),
        ("rect_to_line_chain", || {
    let r = rect(0, 0, 5, 5);
    let c = chain(&[(10, 0), (15, 5), (10, 10)]);
    assert_eq!(np(ShapeRef::Rect(&r), ShapeRef::LineChain(&c)), (true, V2::new(5, 0), V2::new(10, 0)));
}),
        ("segment_to_line_chain", || {
    let s = seg_shape((0, 0), (100, 0), 20);
    let c = chain(&[(50, 100), (150, 100), (150, 50)]);
    assert_eq!(np(ShapeRef::Segment(&s), ShapeRef::LineChain(&c)), (true, V2::new(107, 7), V2::new(150, 50)));
}),
        ("circle_to_line_chain", || {
    let c = circle(0, 0, 3);
    let ch = chain(&[(10, -5), (10, 0), (10, 5)]);
    assert_eq!(np(ShapeRef::Circle(&c), ShapeRef::LineChain(&ch)), (true, V2::new(3, 0), V2::new(10, 0)));
}),
        ("arc_to_rect", || {
    let a = arc((0, 0), (5, 5), (10, 0));
    let (pt_a, pt_b, _) = a.nearest_points_rect(&rect(150, 2, 50, 6));
    assert_eq!((pt_a, pt_b), (V2::new(10, 0), V2::new(50, 2)));
}),
        ("arc_to_segment", || {
    let a = arc((0, 0), (0, 10), (0, 20));
    let (pt_a, pt_b, _) = a.nearest_points_seg(&Seg::new(V2::new(15, 10), V2::new(25, 10)));
    assert!(pt_a.x >= 0);
    assert_eq!(pt_b, V2::new(15, 10));
}),
        ("arc_to_line_chain", || {
    let a = arc((0, 0), (5, 5), (10, 0));
    let c = chain(&[(5, 15), (5, 10), (15, 10)]);
    let (result, pt_b, pt_a) = np(ShapeRef::LineChain(&c), ShapeRef::Arc(&a));
    assert!(result);
    assert_eq!((pt_a, pt_b), (V2::new(5, 5), V2::new(5, 10)));
}),
        ("line_chain_with_mixed_arcs", || {
    let mut a = chain(&[(0, 0), (10, 0)]);
    a.append_arc(&arc((10, 0), (15, 5), (20, 0)));
    a.append(V2::new(30, 0), false);
    let c = circle(15, 15, 3);
    let (result, _, pt_b) = np(ShapeRef::LineChain(&a), ShapeRef::Circle(&c));
    assert!(result);
    assert_eq!(pt_b, V2::new(15, 12));
}),
        ("degenerate_shapes_zero_width_rect", || {
    let (r, c) = (rect(0, 0, 0, 10), circle(5, 5, 2));
    assert_eq!(np(ShapeRef::Rect(&r), ShapeRef::Circle(&c)), (true, V2::new(0, 5), V2::new(3, 5)));
}),
        ("degenerate_shapes_zero_length_segment", || {
    let (s, c) = (seg_shape((5, 5), (5, 5), 0), circle(10, 5, 3));
    assert_eq!(np(ShapeRef::Circle(&c), ShapeRef::Segment(&s)), (true, V2::new(7, 5), V2::new(5, 5)));
}),
        ("single_point_line_chain", || {
    let a = chain(&[(0, 0)]);
    let c = circle(5, 0, 2);
    assert!(!np(ShapeRef::LineChain(&a), ShapeRef::Circle(&c)).0);
}),
        ("negative_coordinates", || {
    let (c, r) = (circle(-10, -5, 3), rect(0, -2, 5, 4));
    assert_eq!(np(ShapeRef::Circle(&c), ShapeRef::Rect(&r)), (true, V2::new(-7, -4), V2::new(0, -2)));
}),
        ("identical_shapes", || {
    let (a, b) = (circle(5, 5, 3), circle(5, 5, 3));
    assert_eq!(np(ShapeRef::Circle(&a), ShapeRef::Circle(&b)), (true, V2::new(8, 5), V2::new(8, 5)));
}),
        ("zero_size_shapes", || {
    let (a, b) = (circle(0, 0, 0), circle(10, 0, 5));
    assert_eq!(np(ShapeRef::Circle(&a), ShapeRef::Circle(&b)), (true, V2::new(0, 0), V2::new(5, 0)));
}),
        ("very_close_shapes", || {
    let (a, b) = (circle(0, 0, 5), circle(10, 0, 5));
    assert_eq!(np(ShapeRef::Circle(&a), ShapeRef::Circle(&b)), (true, V2::new(5, 0), V2::new(5, 0)));
}),
    ];
    crate::test_ref::run_cases(cases);
}

#[test]
fn symmetry_test() {
    let (r, c) = (rect(0, 0, 5, 5), circle(10, 2, 2));
    let (result1, pt_a1, pt_b1) = np(ShapeRef::Rect(&r), ShapeRef::Circle(&c));
    let (result2, pt_a2, pt_b2) = np(ShapeRef::Circle(&c), ShapeRef::Rect(&r));
    assert!(result1 && result2);
    assert_eq!((pt_b1 - pt_a1).euclidean_norm(), (pt_b2 - pt_a2).euclidean_norm());
    assert_eq!(pt_a1, pt_b2);
    assert_eq!(pt_b1, pt_a2);
}
