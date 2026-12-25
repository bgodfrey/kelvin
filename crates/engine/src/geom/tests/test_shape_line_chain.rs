// Port of KiCad 10.0.8 qa/tests/libs/kimath/geometry/test_shape_line_chain.cpp.

use super::fixtures::is_outline_valid;
use crate::geom::V2;
use crate::geom::eda_angle::ANGLE_180;
use crate::geom::shape::ARC_HIGH_DEF;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_line_chain::ShapeLineChain;

pub(super) struct SlcCases {
    pub circle1_arc: ShapeLineChain,
    pub circle2_arcs: ShapeLineChain,
    pub arcs_coincident: ShapeLineChain,
    pub arcs_coincident_closed: ShapeLineChain,
    pub arcs_independent: ShapeLineChain,
    pub duplicate_arcs: ShapeLineChain,
    pub arcs_and_seg_mixed: ShapeLineChain,
    pub arc_and_point: ShapeLineChain,
    pub one_point: ShapeLineChain,
    pub two_points: ShapeLineChain,
    pub three_points: ShapeLineChain,
}

pub(super) fn arc(a: (i32, i32), b: (i32, i32), c: (i32, i32)) -> ShapeArc {
    ShapeArc::new(V2::new(a.0, a.1), V2::new(b.0, b.1), V2::new(c.0, c.1), 0)
}

pub(super) fn pts(p: &[(i32, i32)]) -> Vec<V2> {
    p.iter().map(|&(x, y)| V2::new(x, y)).collect()
}

impl SlcCases {
    pub fn new() -> SlcCases {
        let arc_circle = arc((183450000, 128360000), (183850000, 128360000), (183450000, 128360000));
        let arc0a = arc((183450000, 128360000), (183650000, 128560000), (183850000, 128360000));
        let arc0b = arc((183850000, 128360000), (183650000, 128160000), (183450000, 128360000));
        let arc1 = arc((183850000, 128360000), (183638550, 128640305), (183500000, 129204974));
        let arc2 = arc((283450000, 228360000), (283650000, 228560000), (283850000, 228360000));

        let mut circle1_arc = ShapeLineChain::new();
        circle1_arc.append_arc_with_error(&arc_circle, ARC_HIGH_DEF);
        circle1_arc.set_closed(true);
        let mut circle2_arcs = ShapeLineChain::new();
        circle2_arcs.append_arc_with_error(&arc0a, ARC_HIGH_DEF);
        circle2_arcs.append_arc_with_error(&arc0b, ARC_HIGH_DEF);
        circle2_arcs.set_closed(true);
        let mut arcs_coincident = ShapeLineChain::new();
        arcs_coincident.append_arc_with_error(&arc0a, ARC_HIGH_DEF);
        arcs_coincident.append_arc_with_error(&arc1, ARC_HIGH_DEF);
        let mut arcs_coincident_closed = arcs_coincident.clone();
        arcs_coincident_closed.set_closed(true);
        let mut arcs_independent = ShapeLineChain::new();
        arcs_independent.append_arc_with_error(&arc0a, ARC_HIGH_DEF);
        arcs_independent.append_arc_with_error(&arc2, ARC_HIGH_DEF);
        let mut duplicate_arcs = arcs_coincident.clone();
        duplicate_arcs.append_arc_with_error(&arc1, ARC_HIGH_DEF);
        let mut arc_and_point = ShapeLineChain::new();
        arc_and_point.append_arc_with_error(&arc0a, ARC_HIGH_DEF);
        arc_and_point.append(V2::new(233450000, 228360000), false);
        let mut arcs_and_seg_mixed = arc_and_point.clone();
        arcs_and_seg_mixed.append_arc_with_error(&arc2, ARC_HIGH_DEF);
        let mut one_point = ShapeLineChain::new();
        one_point.append(V2::new(233450000, 228360000), false);
        let mut two_points = ShapeLineChain::new();
        two_points.append(V2::new(233450000, 228360000), false);
        two_points.append(V2::new(263450000, 258360000), false);
        let mut three_points = two_points.clone();
        three_points.append(V2::new(263450000, 308360000), false);

        SlcCases {
            circle1_arc,
            circle2_arcs,
            arcs_coincident,
            arcs_coincident_closed,
            arcs_independent,
            duplicate_arcs,
            arcs_and_seg_mixed,
            arc_and_point,
            one_point,
            two_points,
            three_points,
        }
    }
}

#[test]
fn arc_to_polyline_large_coords() {
    let mut base_chain = ShapeLineChain::from_points(&pts(&[(0, 0), (0, 100000), (100000, 0)]), false);
    let chain_insert = ShapeLineChain::from_points(&pts(&[(0, 1500000), (1500000, 1500000), (1500000, 0)]), false);
    base_chain.append_arc_with_error(
        &ShapeArc::from_center(V2::new(200000, 0), V2::new(300000, 100000), ANGLE_180, 0),
        ARC_HIGH_DEF,
    );
    assert!(is_outline_valid(&base_chain));
    assert_eq!(base_chain.point_count(), 11);
    base_chain.insert(9, V2::new(250000, 0));
    assert!(is_outline_valid(&base_chain));
    assert_eq!(base_chain.point_count(), 12);
    assert_eq!(base_chain.arc_count(), 2);
    base_chain.replace(5, 6, &chain_insert);
    assert!(is_outline_valid(&base_chain));
    assert_eq!(base_chain.point_count(), 13);
    assert_eq!(base_chain.arc_count(), 3);
    base_chain.replace_with_point(4, 6, V2::new(550000, 0));
    assert!(is_outline_valid(&base_chain));
    assert_eq!(base_chain.point_count(), 11);
    assert_eq!(base_chain.arc_count(), 3);
    base_chain.set_closed(true);
    let area_prior_to_arc_removal = base_chain.area(true);
    base_chain.clear_arcs();
    assert!(is_outline_valid(&base_chain));
    assert_eq!(base_chain.cpoints().len(), base_chain.cshapes().len());
    assert_eq!(base_chain.point_count(), 11);
    assert_eq!(base_chain.arc_count(), 0);
    assert_eq!(base_chain.area(true), area_prior_to_arc_removal);
}

#[test]
fn toggle_closed() {
    let s = SlcCases::new();
    let cases = [
        ("Circle1Arc", &s.circle1_arc, true, 1, 15, 1, 16),
        ("Circle2Arcs", &s.circle2_arcs, true, 2, 16, 2, 17),
        ("ArcsCoincident", &s.arcs_coincident, false, 2, 14, 3, 14),
        ("ArcsCoincidentClosed", &s.arcs_coincident_closed, true, 3, 14, 2, 14),
        ("ArcsIndependent", &s.arcs_independent, false, 3, 18, 4, 18),
        ("DuplicateArcs", &s.duplicate_arcs, false, 4, 20, 5, 20),
        ("ArcAndPoint", &s.arc_and_point, false, 2, 10, 3, 10),
        ("ArcsAndSegMixed", &s.arcs_and_seg_mixed, false, 4, 19, 5, 19),
        ("OnePoint", &s.one_point, false, 0, 1, 0, 1),
        ("TwoPoints", &s.two_points, false, 1, 2, 2, 2),
        ("ThreePoints", &s.three_points, false, 2, 3, 3, 3),
    ];
    for (name, chain, closed, shape_count, point_count, expected_shape_count, expected_point_count) in cases {
        let mut slc = chain.clone();
        let check = |slc: &ShapeLineChain, closed: bool, shapes: i32, points: i32| {
            assert!(is_outline_valid(slc), "{name}");
            assert_eq!(slc.is_closed(), closed, "{name}");
            assert_eq!(slc.shape_count(), shapes, "{name}");
            assert_eq!(slc.point_count(), points, "{name}");
        };
        check(&slc, closed, shape_count, point_count);
        slc.set_closed(!closed);
        check(&slc, !closed, expected_shape_count, expected_point_count);
        slc.set_closed(closed);
        check(&slc, closed, shape_count, point_count);
    }
}

#[test]
fn point_in_polygon() {
    let mut outline1 = ShapeLineChain::from_points(
        &pts(&[
            (1316455, 913576),
            (1316455, 901129),
            (1321102, 901129),
            (1322152, 901191),
            (1323055, 901365),
            (1323830, 901639),
            (1324543, 902036),
            (1325121, 902521),
            (1325581, 903100),
            (1325914, 903759),
            (1326120, 904516),
            (1326193, 905390),
            (1326121, 906253),
            (1325915, 907005),
            (1325581, 907667),
            (1325121, 908248),
            (1324543, 908735),
            (1323830, 909132),
            (1323055, 909406),
            (1322153, 909579),
            (1321102, 909641),
            (1317174, 909641),
            (1317757, 909027),
            (1317757, 913576),
        ]),
        false,
    );
    let mut outline2 = ShapeLineChain::from_points(
        &pts(&[
            (1297076, 916244),
            (1284629, 916244),
            (1284629, 911597),
            (1284691, 910547),
            (1284865, 909644),
            (1285139, 908869),
            (1285536, 908156),
            (1286021, 907578),
            (1286600, 907118),
            (1287259, 906785),
            (1288016, 906579),
            (1288890, 906506),
            (1289753, 906578),
            (1290505, 906784),
            (1291167, 907118),
            (1291748, 907578),
            (1292235, 908156),
            (1292632, 908869),
            (1292906, 909644),
            (1293079, 910546),
            (1293141, 911597),
            (1293141, 915525),
            (1292527, 914942),
            (1297076, 914942),
        ]),
        false,
    );
    outline1.set_closed(true);
    outline2.set_closed(true);
    assert!(outline1.point_inside(V2::new(1317757, 909133), 0, false));
    assert!(outline2.point_inside(V2::new(1292633, 914942), 0, false));
}

fn chain_of(points: &[(i32, i32)]) -> ShapeLineChain {
    let mut chain = ShapeLineChain::new();
    for &(x, y) in points {
        chain.append(V2::new(x, y), false);
    }
    chain
}

#[test]
fn linechain_simplify_cases() {
    let cases: &[(&str, fn())] = &[
        ("simplify_duplicate_point", || {
    let mut chain = ShapeLineChain::new();
    chain.append(V2::new(100, 100), false);
    chain.append(V2::new(100, 100), true);
    chain.append(V2::new(200, 100), false);
    assert!(is_outline_valid(&chain));
    assert_eq!(chain.point_count(), 3);
    chain.simplify(0);
    assert_eq!(chain.cpoints().len(), chain.cshapes().len());
    assert_eq!(chain.point_count(), 2);
    assert!(is_outline_valid(&chain));
}),
        ("simplify_keep_end_point", || {
    let mut chain = chain_of(&[(114772424, 90949410), (114767360, 90947240), (114772429, 90947228)]);
    chain.set_closed(true);
    assert!(is_outline_valid(&chain));
    assert_eq!(chain.point_count(), 3);
    chain.simplify(0);
    assert_eq!(chain.cpoints().len(), chain.cshapes().len());
    assert_eq!(chain.point_count(), 3);
    assert!(is_outline_valid(&chain));
}),
        ("simplify_pns_chain", || {
    let mut chain = chain_of(&[
        (157527820, 223074385),
        (186541122, 159990156),
        (186528624, 159977658),
        (186528624, 159770550),
        (186528625, 159366691),
        (186541122, 159354195),
        (186541122, 155566877),
        (187291125, 154816872),
        (187291125, 147807837),
        (189301788, 145797175),
        (194451695, 145797175),
        (195021410, 146366890),
    ]);
    assert!(is_outline_valid(&chain));
    assert_eq!(chain.point_count(), 12);
    chain.simplify(10);
    assert_eq!(chain.point_count(), 11);
}),
    ];
    crate::test_ref::run_cases(cases);
}

#[test]
fn insert_after_vertices_equals_one_insert_per_point() {
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut below = move |bound: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % bound.max(1) as u64) as usize
    };
    for case in 0..20_000 {
        let mut chain = ShapeLineChain::new();
        for _ in 0..below(7) {
            chain.append(V2::new(below(4) as i32, below(4) as i32), true);
        }
        chain.set_closed(case % 2 == 0);
        let len = chain.point_count() as usize;
        let mut pairs: Vec<(usize, V2)> = (0..below(9)).map(|_| (below(len + usize::from(case % 5 == 0)), V2::new(below(6) as i32, below(6) as i32))).collect();
        if case % 3 == 0 && len > 0 {
            let last = chain.cpoints()[len - 1];
            pairs.extend([(len - 1, last), (len - 1, last)]);
        }
        pairs.sort_by(|a, b| b.0.cmp(&a.0));
        let mut one_by_one = chain.clone();
        for &(vertex, p) in &pairs {
            one_by_one.insert(vertex + 1, p);
        }
        let mut at_once = chain.clone();
        at_once.insert_after_vertices(&pairs);
        assert_eq!(at_once.cpoints(), one_by_one.cpoints(), "case {case}: {pairs:?}");
        assert_eq!(at_once.cached_bbox(), one_by_one.cached_bbox(), "case {case}: {pairs:?}");
        assert_eq!(format!("{at_once:?}"), format!("{one_by_one:?}"), "case {case}: {pairs:?}");
    }
}
