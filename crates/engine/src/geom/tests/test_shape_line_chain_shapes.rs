// Port of KiCad 10.0.8 qa/tests/libs/kimath/geometry/test_shape_line_chain.cpp
// (RemoveShape through Split).

use super::fixtures::is_outline_valid;
use super::test_shape_line_chain::{SlcCases, arc};
use crate::geom::V2;
use crate::geom::eda_angle::ANGLE_180;
use crate::geom::seg::Seg;
use crate::geom::shape::ARC_HIGH_DEF;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_line_chain::ShapeLineChain;

fn remove_shape_cases(s: &SlcCases) -> Vec<(&'static str, &ShapeLineChain, i32, usize, i32, i32, usize)> {
    vec![
        ("Circle1Arc - 1st arc - index on start", &s.circle1_arc, 1, 1, 0, 0, 0),
        ("Circle1Arc - 1st arc - index on mid", &s.circle1_arc, 1, 1, 8, 0, 0),
        ("Circle1Arc - 1st arc - index on end", &s.circle1_arc, 1, 1, 14, 0, 0),
        ("Circle1Arc - 1st arc - index on  -1", &s.circle1_arc, 1, 1, -1, 0, 0),
        ("Circle1Arc - invalid index", &s.circle1_arc, 1, 1, 15, 1, 1),
        ("Circle2Arcs - 1st arc - index on start", &s.circle2_arcs, 2, 2, 0, 2, 1),
        ("Circle2Arcs - 1st arc - index on mid", &s.circle2_arcs, 2, 2, 3, 2, 1),
        ("Circle2Arcs - 1st arc - index on end", &s.circle2_arcs, 2, 2, 7, 2, 1),
        ("Circle2Arcs - 2nd arc - index on start", &s.circle2_arcs, 2, 2, 8, 2, 1),
        ("Circle2Arcs - 2nd arc - index on mid", &s.circle2_arcs, 2, 2, 11, 2, 1),
        ("Circle2Arcs - 2nd arc - index on end", &s.circle2_arcs, 2, 2, 15, 2, 1),
        ("Circle2Arcs - 2nd arc - index on  -1", &s.circle2_arcs, 2, 2, -1, 2, 1),
        ("Circle2Arcs - invalid index", &s.circle2_arcs, 2, 2, 16, 2, 2),
        ("ArcsCoinc. - 1st arc - idx on start", &s.arcs_coincident, 2, 2, 0, 1, 1),
        ("ArcsCoinc. - 1st arc - idx on mid", &s.arcs_coincident, 2, 2, 3, 1, 1),
        ("ArcsCoinc. - 1st arc - idx on end", &s.arcs_coincident, 2, 2, 7, 1, 1),
        ("ArcsCoinc. - 2nd arc - idx on start", &s.arcs_coincident, 2, 2, 8, 1, 1),
        ("ArcsCoinc. - 2nd arc - idx on mid", &s.arcs_coincident, 2, 2, 10, 1, 1),
        ("ArcsCoinc. - 2nd arc - idx on end", &s.arcs_coincident, 2, 2, 13, 1, 1),
        ("ArcsCoinc. - 2nd arc - idx on  -1", &s.arcs_coincident, 2, 2, -1, 1, 1),
        ("ArcsCoinc. - invalid idx", &s.arcs_coincident, 2, 2, 14, 2, 2),
        ("ArcsCoinc. - 1st arc - idx on start", &s.arcs_coincident, 2, 2, 0, 1, 1),
        ("A.Co.Closed - 1st arc - idx on start", &s.arcs_coincident_closed, 3, 2, 1, 2, 1),
        ("A.Co.Closed - 1st arc - idx on mid", &s.arcs_coincident_closed, 3, 2, 3, 2, 1),
        ("A.Co.Closed - 1st arc - idx on end", &s.arcs_coincident_closed, 3, 2, 7, 2, 1),
        ("A.Co.Closed - 2nd arc - idx on start", &s.arcs_coincident_closed, 3, 2, 8, 2, 1),
        ("A.Co.Closed - 2nd arc - idx on mid", &s.arcs_coincident_closed, 3, 2, 10, 2, 1),
        ("A.Co.Closed - 2nd arc - idx on end", &s.arcs_coincident_closed, 3, 2, 13, 2, 1),
        ("A.Co.Closed - 2nd arc - idx on  -1", &s.arcs_coincident_closed, 3, 2, -1, 2, 1),
        ("A.Co.Closed - invalid idx", &s.arcs_coincident_closed, 3, 2, 14, 3, 2),
        ("ArcsIndep. - 1st arc - idx on start", &s.arcs_independent, 3, 2, 0, 1, 1),
        ("ArcsIndep. - 1st arc - idx on mid", &s.arcs_independent, 3, 2, 3, 1, 1),
        ("ArcsIndep. - 1st arc - idx on end", &s.arcs_independent, 3, 2, 8, 1, 1),
        ("ArcsIndep. - 2nd arc - idx on start", &s.arcs_independent, 3, 2, 9, 1, 1),
        ("ArcsIndep. - 2nd arc - idx on mid", &s.arcs_independent, 3, 2, 12, 1, 1),
        ("ArcsIndep. - 2nd arc - idx on end", &s.arcs_independent, 3, 2, 17, 1, 1),
        ("ArcsIndep. - 2nd arc - idx on  -1", &s.arcs_independent, 3, 2, -1, 1, 1),
        ("ArcsIndep. - invalid idx", &s.arcs_independent, 3, 2, 18, 3, 2),
        ("Dup.Arcs - 1st arc - idx on start", &s.duplicate_arcs, 4, 3, 0, 3, 2),
        ("Dup.Arcs - 1st arc - idx on mid", &s.duplicate_arcs, 4, 3, 3, 3, 2),
        ("Dup.Arcs - 1st arc - idx on end", &s.duplicate_arcs, 4, 3, 7, 3, 2),
        ("Dup.Arcs - 2nd arc - idx on start", &s.duplicate_arcs, 4, 3, 8, 3, 2),
        ("Dup.Arcs - 2nd arc - idx on mid", &s.duplicate_arcs, 4, 3, 10, 3, 2),
        ("Dup.Arcs - 2nd arc - idx on end", &s.duplicate_arcs, 4, 3, 13, 3, 2),
        ("Dup.Arcs - 3rd arc - idx on start", &s.duplicate_arcs, 4, 3, 14, 2, 2),
        ("Dup.Arcs - 3rd arc - idx on mid", &s.duplicate_arcs, 4, 3, 17, 2, 2),
        ("Dup.Arcs - 3rd arc - idx on end", &s.duplicate_arcs, 4, 3, 19, 2, 2),
        ("Dup.Arcs - 3rd arc - idx on  -1", &s.duplicate_arcs, 4, 3, -1, 2, 2),
        ("Dup.Arcs - invalid idx", &s.duplicate_arcs, 4, 3, 20, 4, 3),
        ("Arcs Mixed - 1st arc - idx on start", &s.arcs_and_seg_mixed, 4, 2, 0, 2, 1),
        ("Arcs Mixed - 1st arc - idx on mid", &s.arcs_and_seg_mixed, 4, 2, 3, 2, 1),
        ("Arcs Mixed - 1st arc - idx on end", &s.arcs_and_seg_mixed, 4, 2, 8, 2, 1),
        ("Arcs Mixed - Straight segment", &s.arcs_and_seg_mixed, 4, 2, 9, 3, 2),
        ("Arcs Mixed - 2nd arc - idx on start", &s.arcs_and_seg_mixed, 4, 2, 10, 2, 1),
        ("Arcs Mixed - 2nd arc - idx on mid", &s.arcs_and_seg_mixed, 4, 2, 14, 2, 1),
        ("Arcs Mixed - 2nd arc - idx on end", &s.arcs_and_seg_mixed, 4, 2, 18, 2, 1),
        ("Arcs Mixed - 2nd arc - idx on  -1", &s.arcs_and_seg_mixed, 4, 2, -1, 2, 1),
        ("Arcs Mixed - invalid idx", &s.arcs_and_seg_mixed, 4, 2, 19, 4, 2),
    ]
}

#[test]
fn remove_shape() {
    let s = SlcCases::new();
    for (name, chain, shape_count, arc_count, remove_index, expected_shape_count, expected_arc_count) in
        remove_shape_cases(&s)
    {
        let mut slc = chain.clone();
        assert_eq!(slc.shape_count(), shape_count, "{name}");
        assert_eq!(slc.arc_count(), arc_count, "{name}");
        assert!(is_outline_valid(&slc), "{name}");
        slc.remove_shape(remove_index);
        assert_eq!(slc.shape_count(), expected_shape_count, "{name}");
        assert_eq!(slc.arc_count(), expected_arc_count, "{name}");
        assert!(is_outline_valid(&slc), "{name}");
    }
}

#[test]
fn remove_shape_after_simplify() {
    let s = SlcCases::new();
    for (name, chain, shape_count, arc_count, remove_index, expected_shape_count, expected_arc_count) in
        remove_shape_cases(&s)
    {
        let mut slc = chain.clone();
        assert!(is_outline_valid(&slc), "{name}");
        assert_eq!(slc.shape_count(), shape_count, "{name}");
        assert_eq!(slc.arc_count(), arc_count, "{name}");
        slc.simplify(0);
        assert!(is_outline_valid(&slc), "{name}");
        assert_eq!(slc.shape_count(), shape_count, "{name}");
        assert_eq!(slc.arc_count(), arc_count, "{name}");
        slc.remove_shape(remove_index);
        assert!(is_outline_valid(&slc), "{name}");
        assert_eq!(slc.shape_count(), expected_shape_count, "{name}");
        assert_eq!(slc.arc_count(), expected_arc_count, "{name}");
    }
}

#[test]
fn next_shape() {
    let s = SlcCases::new();
    let cases: &[(&ShapeLineChain, &[(i32, i32)])] = &[
        (&s.circle1_arc, &[(0, -1)]),
        (&s.circle2_arcs, &[(0, 8), (8, -1)]),
        (&s.arcs_coincident, &[(0, 8), (8, -1)]),
        (&s.arcs_coincident_closed, &[(0, 8), (8, 13), (13, -1)]),
        (&s.arcs_independent, &[(0, 8), (8, 9), (9, -1)]),
        (&s.duplicate_arcs, &[(0, 8), (8, 13), (13, 14), (14, -1)]),
        (&s.arc_and_point, &[(0, 8), (8, -1)]),
        (&s.arcs_and_seg_mixed, &[(0, 8), (8, 9), (9, 10), (10, -1), (20, -1), (-50, -1)]),
        (&s.seg_and_arc_coincident, &[(0, 1), (1, -1)]),
        (&s.empty_chain, &[(0, -1), (1, -1), (2, -1), (-2, -1)]),
        (&s.one_point, &[(0, -1), (-1, -1), (1, -1), (2, -1), (-2, -1)]),
        (&s.two_points, &[(0, -1), (1, -1), (-1, -1)]),
        (&s.three_points, &[(0, 1), (1, -1), (2, -1), (-1, -1)]),
    ];
    for (i, &(chain, pairs)) in cases.iter().enumerate() {
        for &(index, expected) in pairs {
            assert_eq!(chain.next_shape(index), expected, "case {i} index {index}");
        }
    }
}

fn appended(a: (i32, i32), b: (i32, i32), c: (i32, i32)) -> ShapeLineChain {
    let mut chain = ShapeLineChain::new();
    chain.append_arc_with_error(&arc(a, b, c), ARC_HIGH_DEF);
    assert!(is_outline_valid(&chain));
    chain
}

#[test]
fn append_arc() {
    let chain = appended((100000, 0), (0, 2499), (-100000, 0));
    assert_eq!(chain.arc_count(), 0);
    assert_eq!(chain.point_count(), 2);
    assert_eq!(chain.cpoint(0), V2::new(100000, 0));
    assert_eq!(chain.cpoint(1), V2::new(-100000, 0));
    assert_eq!(chain.cpoint(-1), V2::new(-100000, 0));

    let chain = appended((100000, 0), (0, 0), (100000, 0));
    assert_eq!(chain.arc_count(), 1);
    assert_eq!(chain.point_count(), 10);
    assert_eq!(chain.cpoint(0), V2::new(100000, 0));
    assert_eq!(chain.cpoint(9), V2::new(100000, 0));
    assert_eq!(chain.cpoint(-1), V2::new(100000, 0));

    let chain = appended((2499, 0), (0, 0), (2499, 0));
    assert_eq!(chain.arc_count(), 0);
    assert_eq!(chain.point_count(), 1);
    assert_eq!(chain.cpoint(0), V2::new(2499, 0));

    let chain = appended((1767, 0), (2499, 2499), (0, 1767));
    assert_eq!(chain.arc_count(), 0);
    assert_eq!(chain.point_count(), 2);
    assert_eq!(chain.cpoint(0), V2::new(1767, 0));
    assert_eq!(chain.cpoint(1), V2::new(0, 1767));

    let chain = appended((2499, 0), (2499, 0), (2499, 0));
    assert_eq!(chain.arc_count(), 0);
    assert_eq!(chain.point_count(), 1);
    assert_eq!(chain.cpoint(0), V2::new(2499, 0));

    let chain = appended((2499, 0), (2500, 0), (2501, 0));
    assert_eq!(chain.arc_count(), 0);
    assert_eq!(chain.point_count(), 2);
    assert_eq!(chain.cpoint(0), V2::new(2499, 0));
    assert_eq!(chain.cpoint(1), V2::new(2501, 0));

    let chain = appended((-100000, 0), (0, 1), (100000, 0));
    assert_eq!(chain.arc_count(), 0);
    assert_eq!(chain.point_count(), 2);
    assert_eq!(chain.cpoint(0), V2::new(-100000, 0));
    assert_eq!(chain.cpoint(1), V2::new(100000, 0));
}

#[test]
fn arc_wrapping_to_start_shared_points() {
    let mut chain = ShapeLineChain::new();
    chain.append_arc_with_error(&arc((100000, 0), (0, 100000), (-100000, 0)), ARC_HIGH_DEF);
    chain.append_arc_with_error(&arc((-100000, 0), (0, -100000), (100000, 0)), ARC_HIGH_DEF);
    let flags = |c: &ShapeLineChain, i: usize| (c.is_shared_pt(i), c.is_arc_end(i), c.is_arc_start(i));
    assert_eq!(chain.point_count(), 13);
    assert_eq!(flags(&chain, 0), (false, false, true));
    assert_eq!(flags(&chain, 6), (true, true, true));
    let end_index = chain.point_count() as usize - 1;
    assert_eq!(flags(&chain, end_index), (false, true, false));
    for i in 0..chain.point_count() as usize {
        assert!(chain.is_pt_on_arc(i), "{i}");
    }
    chain.set_closed(true);
    assert_eq!(chain.point_count(), 12);
    assert_eq!(flags(&chain, 0), (true, true, true));
    assert_eq!(flags(&chain, 6), (true, true, true));
    let end_index = chain.point_count() as usize - 1;
    assert_eq!(flags(&chain, end_index), (false, false, false));
}

#[test]
fn split() {
    let seg1 = Seg::new(V2::new(0, 100000), V2::new(50000, 0));
    let seg2 = Seg::new(V2::new(200000, 0), V2::new(300000, 0));
    let arc = ShapeArc::from_center(V2::new(200000, 0), V2::new(300000, 0), ANGLE_180, 0);
    let mut chain = ShapeLineChain::from_points(&[seg1.a, seg1.b], false);
    assert_eq!(chain.point_count(), 2);
    chain.append_arc_with_error(&arc, ARC_HIGH_DEF);
    assert_eq!(chain.point_count(), 9);
    chain.append(seg2.a, false);
    chain.append(seg2.b, false);
    assert_eq!(chain.point_count(), 11);
    assert!(is_outline_valid(&chain));

    let mut copy = chain.clone();
    assert_eq!(copy.split_at(V2::new(400000, 0), false), -1);
    assert_eq!(copy.point_count(), chain.point_count());
    assert_eq!(copy.arc_count(), chain.arc_count());

    let mut copy = chain.clone();
    let split_point = seg1.a + V2::new(5, -10);
    assert_eq!(copy.split_at(split_point, false), 1);
    assert!(is_outline_valid(&copy));
    assert_eq!(copy.cpoint(1), split_point);
    assert_eq!(copy.point_count(), chain.point_count() + 1);
    assert_eq!(copy.arc_count(), chain.arc_count());

    let mut copy = chain.clone();
    let split_point = seg1.b;
    assert_eq!(copy.split_at(split_point, false), 1);
    assert!(is_outline_valid(&copy));
    assert_eq!(copy.cpoint(1), split_point);
    assert_eq!(copy.point_count(), chain.point_count());
    assert_eq!(copy.arc_count(), chain.arc_count());

    let mut copy = chain.clone();
    let split_point = arc.p0();
    assert_eq!(copy.split_at(split_point, false), 2);
    assert!(is_outline_valid(&copy));
    assert_eq!(copy.cpoint(2), split_point);
    assert_eq!(copy.point_count(), chain.point_count());
    assert_eq!(copy.arc_count(), chain.arc_count());

    let mut copy = chain.clone();
    let split_point = arc.p0() + V2::new(-10, 130);
    assert_eq!(copy.split_at(split_point, false), 3);
    assert!(is_outline_valid(&copy));
    assert_eq!(copy.cpoint(3), split_point);
    assert!(copy.is_shared_pt(3));
    assert_eq!(copy.point_count(), chain.point_count() + 1);
    assert_eq!(copy.arc_count(), chain.arc_count() + 1);
}
