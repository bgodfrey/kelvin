// Port of KiCad 10.0.8 qa/tests/libs/kimath/geometry/test_shape_line_chain.cpp.

use super::fixtures::is_outline_valid;
use super::test_shape_line_chain::{SlcCases, pts};
use crate::geom::V2;
use crate::geom::eda_angle::ANGLE_180;
use crate::geom::seg::Seg;
use crate::geom::shape::ARC_HIGH_DEF;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_line_chain::ShapeLineChain;

fn arc_from(start: V2, end: V2, of: &ShapeArc) -> ShapeArc {
    let mut a = ShapeArc::default();
    a.construct_from_start_end_center(start, end, of.center(), of.is_clockwise(), 0.0);
    a
}

fn check_arc_span(chain: &ShapeLineChain, start: usize, end: usize) {
    assert!(chain.is_arc_start(start));
    for i in start + 1..end {
        assert!(!chain.is_arc_start(i), "arc start at {i}");
    }
    for i in start..end - 1 {
        assert!(!chain.is_arc_end(i), "arc end at {i}");
    }
    assert!(chain.is_arc_end(end));
}

#[test]
fn slice() {
    let target_segment = Seg::new(V2::new(200000, 0), V2::new(300000, 0));
    let first_arc = ShapeArc::from_center(V2::new(200000, 0), V2::new(300000, 0), ANGLE_180, 0);
    let second_arc = ShapeArc::from_center(V2::new(-200000, -200000), V2::new(-300000, -100000), -ANGLE_180, 0);
    let tol = ShapeArc::default_accuracy_for_pcb();
    let mut chain = ShapeLineChain::from_points(&pts(&[(0, 0), (0, 100000), (100000, 0)]), false);
    assert_eq!(chain.point_count(), 3);
    chain.append_arc_with_error(&first_arc, ARC_HIGH_DEF);
    assert_eq!(chain.point_count(), 10);
    chain.append(target_segment.a, false);
    chain.append(target_segment.b, false);
    assert_eq!(chain.point_count(), 12);
    chain.append_arc_with_error(&second_arc, ARC_HIGH_DEF);
    assert_eq!(chain.point_count(), 20);
    assert!(is_outline_valid(&chain));

    let r = chain.slice_with_error(9, 18, ARC_HIGH_DEF);
    assert!(is_outline_valid(&r));
    assert_eq!(r.arc_count(), 1);
    let expected = arc_from(second_arc.p0(), chain.cpoint(18), &second_arc);
    assert_eq!(r.arc(0).p0(), expected.p0());
    assert!(r.arc(0).collide_point(expected.arc_mid(), tol, None, None));
    assert!(r.arc(0).collide_point(expected.p1(), tol, None, None));
    assert_eq!(r.point_count(), 10);
    assert_eq!(r.cpoint(0), first_arc.p1());
    assert_eq!(r.cpoint(1), target_segment.a);
    assert_eq!(r.cpoint(2), target_segment.b);
    assert_eq!(r.cpoint(3), expected.p0());
    assert!(r.is_arc_start(3));
    for i in 4..=8 {
        assert!(!r.is_arc_start(i));
    }
    for i in 3..=7 {
        assert!(!r.is_arc_end(i));
    }
    assert!(r.is_arc_end(9));
    assert_eq!(r.cpoint(9), expected.p1());

    let r = chain.slice_with_error(5, 12, ARC_HIGH_DEF);
    assert!(is_outline_valid(&r));
    assert_eq!(r.arc_count(), 1);
    let expected = arc_from(chain.cpoint(5), first_arc.p1(), &first_arc);
    assert_eq!(r.arc(0).p1(), expected.p1());
    assert!(r.arc(0).collide_point(expected.arc_mid(), tol, None, None));
    assert!(r.arc(0).collide_point(expected.p0(), tol, None, None));
    assert_eq!(r.point_count(), 8);
    assert_eq!(r.cpoint(0), expected.p0());
    check_arc_span(&r, 0, 4);
    assert_eq!(r.cpoint(4), expected.p1());
    assert_eq!(r.cpoint(5), target_segment.a);
    assert_eq!(r.cpoint(6), target_segment.b);
    assert_eq!(r.cpoint(7), second_arc.p0());

    let r = chain.slice_with_error(3, 9, ARC_HIGH_DEF);
    assert!(is_outline_valid(&r));
    assert_eq!(r.arc_count(), 1);
    let a0 = r.arc(0).clone();
    assert_eq!(first_arc.p1(), a0.p1());
    assert_eq!(first_arc.arc_mid(), a0.arc_mid());
    assert_eq!(r.point_count(), 7);
    assert_eq!(r.cpoint(0), a0.p0());
    check_arc_span(&r, 0, 6);
    assert_eq!(r.cpoint(6), a0.p1());

    let r = chain.slice_with_error(3, 12, ARC_HIGH_DEF);
    assert!(is_outline_valid(&r));
    assert_eq!(r.arc_count(), 1);
    let a0 = r.arc(0).clone();
    assert_eq!(first_arc.p1(), a0.p1());
    assert_eq!(first_arc.arc_mid(), a0.arc_mid());
    assert_eq!(r.point_count(), 10);
    assert_eq!(r.cpoint(0), a0.p0());
    check_arc_span(&r, 0, 6);
    assert_eq!(r.cpoint(6), a0.p1());
    assert_eq!(r.cpoint(7), target_segment.a);
    assert_eq!(r.cpoint(8), target_segment.b);
    assert_eq!(r.cpoint(9), second_arc.p0());

    let mut chain_copy = chain.clone();
    chain_copy.append(V2::new(400000, 400000), false);
    let r = chain_copy.slice_with_error(11, -1, ARC_HIGH_DEF);
    assert!(is_outline_valid(&r));
    assert_eq!(r.cpoint(-1), V2::new(400000, 400000));

    let cases = SlcCases::new();
    let r = cases.one_point.slice_with_error(0, -1, ARC_HIGH_DEF);
    assert_eq!(r.point_count(), 1);
    assert_eq!(r.cpoint(0), V2::new(233450000, 228360000));
    assert_eq!(r.cpoint(-1), V2::new(233450000, 228360000));

    let r = cases.two_points.slice_with_error(0, -1, ARC_HIGH_DEF);
    assert_eq!(r.point_count(), 2);
    assert_eq!(r.cpoint(0), V2::new(233450000, 228360000));
    assert_eq!(r.cpoint(1), V2::new(263450000, 258360000));
    assert_eq!(r.cpoint(-1), V2::new(263450000, 258360000));

    let r = chain.slice_with_error(12, 19, ARC_HIGH_DEF);
    assert!(is_outline_valid(&r));
    assert_eq!(r.arc_count(), 1);
    let a0 = r.arc(0).clone();
    assert_eq!(second_arc.p1(), a0.p1());
    assert_eq!(second_arc.arc_mid(), a0.arc_mid());
    assert_eq!(r.point_count(), 8);
    assert_eq!(r.cpoint(0), a0.p0());
    check_arc_span(&r, 0, 7);
    assert_eq!(r.cpoint(7), a0.p1());

    let r = chain.slice_with_error(16, 19, ARC_HIGH_DEF);
    assert!(is_outline_valid(&r));
    assert_eq!(r.arc_count(), 1);
    let expected = arc_from(chain.cpoint(16), second_arc.p1(), &second_arc);
    assert_eq!(r.arc(0).p1(), expected.p1());
    assert!(r.arc(0).collide_point(expected.arc_mid(), tol, None, None));
    assert!(r.arc(0).collide_point(expected.p0(), tol, None, None));
    assert_eq!(r.point_count(), 4);
    assert_eq!(r.cpoint(0), expected.p0());
    check_arc_span(&r, 0, 3);
    assert_eq!(r.cpoint(3), expected.p1());

    let mut chain10 = ShapeLineChain::new();
    chain10.append_arc_with_error(&first_arc, ARC_HIGH_DEF);
    let r = chain10.slice_with_error(3, 6, ARC_HIGH_DEF);
    assert!(is_outline_valid(&r));
    assert_eq!(r.arc_count(), 1);
    let expected = arc_from(chain10.cpoint(3), first_arc.p1(), &first_arc);
    assert_eq!(r.arc(0).p1(), expected.p1());
    assert!(r.arc(0).collide_point(expected.arc_mid(), tol, None, None));
    assert!(r.arc(0).collide_point(expected.p0(), tol, None, None));
    assert_eq!(r.point_count(), 4);
    assert_eq!(r.cpoint(0), expected.p0());
    check_arc_span(&r, 0, 3);
    assert_eq!(r.cpoint(3), expected.p1());
}

#[test]
fn nearest_point_pt() {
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
    let close_to_start = V2::new(297553, 31697);
    let close_to_end = V2::new(139709, 82983);
    assert_eq!(chain.nearest_point(close_to_start, true), close_to_start);
    assert_eq!(chain.nearest_point(close_to_start, false), arc.p0());
    assert_eq!(chain.nearest_point(close_to_end, true), close_to_end);
    assert_eq!(chain.nearest_point(close_to_end, false), arc.p1());
}

#[test]
fn replace_chain() {
    let line_pts = pts(&[
        (206000000, 140110000),
        (192325020, 140110000),
        (192325020, 113348216),
        (192251784, 113274980),
        (175548216, 113274980),
        (175474980, 113348216),
        (175474980, 136694980),
        (160774511, 121994511),
        (160774511, 121693501),
        (160086499, 121005489),
        (159785489, 121005489),
        (159594511, 120814511),
        (160086499, 120814511),
        (160774511, 120126499),
        (160774511, 119153501),
        (160086499, 118465489),
        (159113501, 118465489),
        (158425489, 119153501),
        (158425489, 119645489),
        (157325020, 118545020),
        (157325020, 101925020),
        (208674980, 101925020),
        (208674980, 145474980),
        (192325020, 145474980),
        (192325020, 140110000),
    ]);
    let mut base_chain = ShapeLineChain::from_points(&line_pts, false);
    base_chain.set_width(250000);
    assert_eq!(base_chain.point_count() as usize, line_pts.len());
    let replace_chain = ShapeLineChain::from_points(&[V2::new(192325020, 140110000)], false);
    assert_eq!(replace_chain.point_count(), 1);
    base_chain.replace(1, 23, &replace_chain);
    assert_eq!(base_chain.point_count() as usize, line_pts.len() - (23 - 1));
    let last = base_chain.point_count() - 1;
    base_chain.replace_with_point(last, last, V2::new(-1, -1));
    assert_eq!(base_chain.clast_point(), V2::new(-1, -1));
}

fn closed_chain(p: &[(i32, i32)]) -> ShapeLineChain {
    let mut chain = ShapeLineChain::new();
    for &(x, y) in p {
        chain.append(V2::new(x, y), false);
    }
    chain.set_closed(true);
    chain
}

#[test]
fn compare_geometry_cases() {
    let cases: &[(&str, fn())] = &[
        ("compare_geometry", || {
    let chain1 = closed_chain(&[(0, 0), (100, 0), (100, 100), (0, 100)]);
    let mut chain2 = chain1.clone();
    assert!(chain1.compare_geometry(&chain2, false, 0));
    chain2.set_point(2, V2::new(101, 101));
    assert!(!chain1.compare_geometry(&chain2, false, 0));
    assert!(chain1.compare_geometry(&chain2, false, 2));
    let mut chain3 = closed_chain(&[(100, 0), (100, 100), (0, 100), (0, 0)]);
    assert!(!chain1.compare_geometry(&chain3, false, 0));
    assert!(chain1.compare_geometry(&chain3, true, 0));
    chain3.append(V2::new(50, 50), false);
    assert!(!chain1.compare_geometry(&chain3, true, 0));
    let chain4 = closed_chain(&[(0, 0), (50, 0), (100, 0), (100, 100), (0, 100)]);
    assert!(chain1.compare_geometry(&chain4, false, 0));
}),
        ("compare_geometry_reversed", || {
    let chain_a = ShapeLineChain::from_points(&pts(&[(0, 0), (100, 0), (100, 100), (0, 100)]), true);
    let chain_b = ShapeLineChain::from_points(&pts(&[(0, 0), (0, 100), (100, 100), (100, 0)]), true);
    assert!(!chain_a.compare_geometry(&chain_b, false, 0));
    assert!(chain_a.compare_geometry(&chain_b, true, 0));
}),
    ];
    crate::test_ref::run_cases(cases);
}

const ISSUE_22597_POINTS: [(i32, i32); 164] = [
    (135095398, 233618441),
    (135024554, 233546880),
    (134887999, 233398857),
    (134757514, 233245455),
    (134633313, 233086923),
    (134515595, 232923519),
    (134404553, 232755507),
    (134300366, 232583161),
    (134203203, 232406759),
    (134113222, 232226587),
    (134030567, 232042939),
    (133955377, 231856111),
    (133887768, 231666408),
    (133827854, 231474135),
    (133775731, 231279607),
    (133731482, 231083137),
    (133695180, 230885045),
    (133666884, 230685652),
    (133646639, 230485281),
    (133634480, 230284257),
    (133630425, 230082907),
    (133634480, 229881557),
    (133646639, 229680533),
    (133666884, 229480162),
    (133695180, 229280769),
    (133731482, 229082677),
    (133775731, 228886207),
    (133827854, 228691679),
    (133887768, 228499406),
    (133955377, 228309703),
    (134030567, 228122875),
    (134113222, 227939227),
    (134203203, 227759055),
    (134300366, 227582653),
    (134404553, 227410307),
    (134515595, 227242295),
    (134633313, 227078891),
    (134757514, 226920359),
    (134887999, 226766957),
    (135024554, 226618934),
    (135095398, 226547373),
    (148530427, 213112344),
    (148601988, 213041500),
    (148750011, 212904945),
    (148903413, 212774460),
    (149061945, 212650259),
    (149225349, 212532541),
    (149393361, 212421499),
    (149565707, 212317312),
    (149742109, 212220149),
    (149922281, 212130168),
    (150105929, 212047514),
    (150292757, 211972323),
    (150482460, 211904715),
    (150674733, 211844800),
    (150869261, 211792677),
    (151065731, 211748428),
    (151263823, 211712126),
    (151463216, 211683830),
    (151710655, 211863478),
    (151864611, 211651426),
    (152065961, 211647371),
    (152267311, 211651426),
    (152468335, 211663586),
    (152668706, 211683830),
    (152868099, 211712126),
    (153066191, 211748428),
    (153262661, 211792677),
    (153457189, 211844800),
    (153649462, 211904715),
    (153839165, 211972323),
    (154025993, 212047514),
    (154209641, 212130168),
    (154389813, 212220149),
    (154566215, 212317312),
    (154738561, 212421499),
    (154906573, 212532541),
    (155069977, 212650259),
    (155228509, 212774460),
    (155381911, 212904945),
    (155529934, 213041500),
    (155601495, 213112344),
    (160551242, 218062092),
    (160622086, 218133653),
    (160758641, 218281676),
    (160889126, 218435078),
    (161013327, 218593610),
    (161131045, 218757014),
    (161242087, 218925026),
    (161346274, 219097372),
    (161443437, 219273774),
    (161533418, 219453946),
    (161616072, 219637594),
    (161691263, 219824422),
    (161758871, 220014125),
    (161818786, 220206398),
    (161870909, 220400926),
    (161915158, 220597396),
    (161951460, 220795488),
    (161979756, 220994881),
    (162000000, 221195252),
    (162012160, 221396276),
    (162016215, 221597626),
    (162012160, 221798976),
    (162000000, 222000000),
    (161979756, 222200371),
    (161951460, 222399764),
    (161915158, 222597856),
    (161870909, 222794326),
    (161818786, 222988854),
    (161758871, 223181127),
    (161691263, 223370830),
    (161616072, 223557658),
    (161533418, 223741306),
    (161443437, 223921478),
    (161346274, 224097880),
    (161242087, 224270226),
    (161131045, 224438238),
    (161013327, 224601642),
    (160889126, 224760174),
    (160758641, 224913576),
    (160622086, 225061599),
    (160551242, 225133160),
    (147116213, 238568188),
    (147044657, 238639037),
    (146896633, 238775592),
    (146743231, 238906077),
    (146584699, 239030279),
    (146421295, 239147996),
    (146253283, 239259039),
    (146080936, 239363226),
    (145904534, 239460389),
    (145724362, 239550371),
    (145540714, 239633024),
    (145353886, 239708216),
    (145164182, 239775824),
    (144971909, 239835739),
    (144777380, 239887863),
    (144580910, 239932111),
    (144382818, 239968413),
    (144183424, 239996709),
    (143983053, 240016953),
    (143782029, 240029113),
    (143580679, 240033169),
    (143379329, 240029113),
    (143178305, 240016953),
    (142977934, 239996709),
    (142778540, 239968413),
    (142580448, 239932111),
    (142383978, 239887863),
    (142189449, 239835739),
    (141997176, 239775824),
    (141807472, 239708216),
    (141620644, 239633024),
    (141436996, 239550371),
    (141256824, 239460389),
    (141080422, 239363226),
    (140908075, 239259039),
    (140740063, 239147996),
    (140576659, 239030279),
    (140418127, 238906077),
    (140264725, 238775592),
    (140116701, 238639037),
    (140045145, 238568188),
];

#[test]
fn simplify_with_tolerance_issue_22597() {
    let mut chain = closed_chain(&ISSUE_22597_POINTS);
    assert!(is_outline_valid(&chain));
    let original_point_count = chain.point_count();
    assert_eq!(original_point_count, 164);
    chain.simplify(2000000);
    let simplified_count = chain.point_count();
    assert!(is_outline_valid(&chain));
    assert!(simplified_count < original_point_count);
    assert!(simplified_count <= 20, "simplified point count: {simplified_count}");
}

fn open_chain(p: &[(i32, i32)]) -> ShapeLineChain {
    ShapeLineChain::from_points(&pts(p), false)
}

#[test]
fn self_intersecting_cases() {
    let cases: &[(&str, fn())] = &[
        ("self_intersecting_no_intersection_open_chain", || {
    assert!(open_chain(&[(0, 0), (1000, 0), (2000, 1000), (3000, 0)]).self_intersecting().is_none());
}),
        ("self_intersecting_no_intersection_closed_chain", || {
    let mut chain = open_chain(&[(0, 0), (10000, 0), (10000, 10000), (0, 10000)]);
    chain.set_closed(true);
    assert!(chain.self_intersecting().is_none());
}),
        ("self_intersecting_crossing_segments", || {
    let result = open_chain(&[(0, 0), (10000, 10000), (10000, 0), (0, 10000)]).self_intersecting().unwrap();
    assert_eq!(result.index_our, 0);
    assert_eq!(result.index_their, 2);
}),
        ("self_intersecting_closed_figure_eight", || {
    let mut chain = open_chain(&[(0, 0), (10000, 10000), (10000, 0), (0, 10000)]);
    chain.set_closed(true);
    assert!(chain.self_intersecting().is_some());
}),
        ("self_intersecting_vertex_on_segment", || {
    let chain = open_chain(&[(0, 0), (20000, 0), (20000, 10000), (10000, 0), (10000, -10000)]);
    let result = chain.self_intersecting().unwrap();
    assert_eq!(result.p, V2::new(10000, 0));
}),
        ("self_intersecting_two_segments", || {
    assert!(open_chain(&[(0, 0), (10000, 0)]).self_intersecting().is_none());
}),
        ("self_intersecting_single_point", || {
    let mut chain = ShapeLineChain::new();
    chain.append(V2::new(0, 0), false);
    assert!(chain.self_intersecting().is_none());
}),
        ("self_intersecting_adjacent_segments_ignored", || {
    let chain = open_chain(&[(0, 0), (5000, 10000), (10000, 0), (15000, 10000), (20000, 0)]);
    assert!(chain.self_intersecting().is_none());
}),
        ("self_intersecting_closed_triangle", || {
    let mut chain = open_chain(&[(0, 0), (10000, 0), (5000, 10000)]);
    chain.set_closed(true);
    assert!(chain.self_intersecting().is_none());
}),
        ("self_intersecting_spatially_distant", || {
    let chain = open_chain(&[(0, 0), (1000, 0), (1000, 1000000), (2000, 1000000), (2000, 2000000), (3000, 2000000)]);
    assert!(chain.self_intersecting().is_none());
}),
        ("self_intersecting_large_non_intersecting", || {
    let mut chain = ShapeLineChain::new();
    for i in 0..200 {
        chain.append(V2::new(i * 1000, (i % 2) * 5000), false);
    }
    assert!(chain.self_intersecting().is_none());
}),
        ("self_intersecting_large_with_crossing", || {
    let mut chain = ShapeLineChain::new();
    for i in 0..50 {
        chain.append(V2::new(i * 1000, 0), false);
    }
    chain.append(V2::new(5000, 10000), false);
    chain.append(V2::new(5000, -10000), false);
    assert!(chain.self_intersecting().is_some());
}),
    ];
    crate::test_ref::run_cases(cases);
}

