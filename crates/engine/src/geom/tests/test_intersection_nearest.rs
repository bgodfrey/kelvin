use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::circle::Circle;
use crate::geom::half_line::HalfLine;
use crate::geom::intersection::{IntersectableGeom, find_intersections};
use crate::geom::nearest::{NearableGeom, get_nearest_point, get_nearest_point_of_any};
use crate::geom::seg::Seg;
use crate::geom::vector2d::V2L;

fn sorted_intersections(a: &IntersectableGeom, b: &IntersectableGeom) -> Vec<V2> {
    let mut out = Vec::new();
    find_intersections(a, b, &mut out);
    out.sort();
    out
}

fn square(x: i32, y: i32, size: i64) -> Box2I {
    Box2I::new(V2::new(x, y), V2L::new(size, size))
}

#[test]
fn intersections_cases() {
    let cases: &[(&str, fn())] = &[
        ("seg_crosses_box_on_two_sides", || {
    let seg = IntersectableGeom::Seg(Seg::new(V2::new(-10, 5), V2::new(20, 5)));
    let rect = IntersectableGeom::Box(square(0, 0, 10));
    let expected = vec![V2::new(0, 5), V2::new(10, 5)];
    assert_eq!(sorted_intersections(&seg, &rect), expected);
    assert_eq!(sorted_intersections(&rect, &seg), expected);
}),
        ("half_line_meets_circle_once", || {
    let circle = IntersectableGeom::Circle(Circle::new(V2::new(0, 0), 10));
    let ray = IntersectableGeom::HalfLine(HalfLine::new(V2::new(0, 0), V2::new(1, 0)));
    assert_eq!(sorted_intersections(&circle, &ray), vec![V2::new(10, 0)]);
    assert_eq!(sorted_intersections(&ray, &circle), vec![V2::new(10, 0)]);
}),
        ("overlapping_boxes_cross_twice", || {
    let a = IntersectableGeom::Box(square(0, 0, 10));
    let b = IntersectableGeom::Box(square(5, 5, 10));
    assert_eq!(sorted_intersections(&a, &b), vec![V2::new(5, 10), V2::new(10, 5)]);
}),
    ];
    crate::test_ref::run_cases(cases);
}

#[test]
fn nearest_point_on_box_and_of_any() {
    let rect = NearableGeom::Box(square(0, 0, 10));
    assert_eq!(get_nearest_point(&rect, V2::new(20, 4)), V2::new(10, 4));
    assert_eq!(get_nearest_point(&rect, V2::new(5, 3)), V2::new(5, 0));
    let geoms = [NearableGeom::Point(V2::new(100, 100)), rect, NearableGeom::Seg(Seg::new(V2::new(30, 0), V2::new(30, 10)))];
    assert_eq!(get_nearest_point_of_any(&geoms, V2::new(22, 4)), Some(V2::new(30, 4)));
    assert_eq!(get_nearest_point_of_any(&[], V2::new(0, 0)), None);
}
