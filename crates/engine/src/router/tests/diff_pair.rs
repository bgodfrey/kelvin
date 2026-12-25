use crate::geom::direction45::AngleType;
use crate::geom::seg::Seg;
use crate::geom::shape::Shape;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_rect::ShapeRect;
use crate::geom::V2;
use crate::router::pns_diff_pair::{DiffPair, DpGateway, DpGateways, DpPrimitivePair};
use crate::router::pns_item::{ItemRef, NetHandle};
use crate::router::pns_layerset::PnsLayerRange;
use crate::router::pns_node::World;
use crate::router::pns_solid::Solid;
use crate::router::pns_topology::Topology;
use crate::settings::layer_ids::F_CU;

use super::fixtures::{points, round_pad, segment, NET};
use super::mocks::MockRuleResolver;

const GAP: i32 = 200000;
const OBTUSE: i32 = AngleType::Obtuse as i32;
const RIGHT: i32 = AngleType::Right as i32;

type GatewaySummary = ((i32, i32), (i32, i32), bool, i32, i32);

fn summary(g: &DpGateway) -> GatewaySummary {
    let p = g.anchor_p();
    let n = g.anchor_n();
    ((p.x, p.y), (n.x, n.y), g.is_diagonal(), g.allowed_angles(), g.priority())
}

fn summaries(gws: &DpGateways) -> Vec<GatewaySummary> {
    gws.cgateways().iter().map(summary).collect()
}

fn rect_pad(center: (i32, i32), w: i32, h: i32) -> Solid {
    let c = V2::new(center.0, center.1);
    let mut s = Solid::default();
    s.set_pos(c);
    s.set_shape(Shape::Rect(ShapeRect::new(c.x - w / 2, c.y - h / 2, w, h)));
    s.base.layers = PnsLayerRange::single(F_CU);
    s.base.net = NET;
    s
}

fn chain(pts: &[(i32, i32)]) -> ShapeLineChain {
    let pts: Vec<V2> = pts.iter().map(|p| V2::new(p.0, p.1)).collect();
    ShapeLineChain::from_points(&pts, false)
}

fn generic_round_pads_expected() -> Vec<GatewaySummary> {
    vec![
        ((450000, 0), (550000, 0), false, RIGHT, 2),
        ((-200000, 0), (-200000, 200000), false, OBTUSE, 0),
        ((-200000, 0), (-200000, -200000), false, OBTUSE, 0),
        ((1200000, 200000), (1200000, 0), false, OBTUSE, 0),
        ((1200000, -200000), (1200000, 0), false, OBTUSE, 0),
        ((400000, -400000), (600000, -400000), true, OBTUSE, 10),
        ((400000, 400000), (600000, 400000), true, OBTUSE, 10),
        ((800000, 800000), (1000000, 800000), true, OBTUSE, 0),
        ((858579, 858579), (1000000, 717157), true, OBTUSE, 0),
        ((0, -717157), (141421, -858579), true, OBTUSE, 0),
        ((0, -800000), (200000, -800000), true, OBTUSE, 0),
        ((800000, -800000), (1000000, -800000), true, OBTUSE, 0),
        ((858579, -858579), (1000000, -717157), true, OBTUSE, 0),
        ((0, 717157), (141421, 858579), true, OBTUSE, 0),
        ((0, 800000), (200000, 800000), true, OBTUSE, 0),
    ]
}

#[test]
fn dp_gateways_build_from_primitive_pair_round_pads() {
    let pad_p = round_pad((0, 0), 300000, NET);
    let pad_n = round_pad((1000000, 0), 300000, NetHandle(2));
    let pair = DpPrimitivePair::from_items(ItemRef::from(&pad_p), ItemRef::from(&pad_n));

    let mut gws = DpGateways::new(GAP);
    gws.build_from_primitive_pair(&pair, false);

    assert_eq!(summaries(&gws), generic_round_pads_expected());
    for g in gws.cgateways() {
        assert!(g.has_entry_lines());
        assert_eq!(g.entry_p().cpoint(0), V2::new(0, 0));
        assert_eq!(g.entry_p().clast_point(), g.anchor_p());
        assert_eq!(g.entry_n().cpoint(0), V2::new(1000000, 0));
        assert_eq!(g.entry_n().clast_point(), g.anchor_n());
    }
}

fn check_rect_fan(p0_n: (i32, i32), fan: [((i32, i32), (i32, i32), i32, [(i32, i32); 3], [(i32, i32); 3]); 4]) {
    let pad_p = rect_pad((0, 0), 600000, 300000);
    let pad_n = rect_pad(p0_n, 600000, 300000);
    let pair = DpPrimitivePair::from_items(ItemRef::from(&pad_p), ItemRef::from(&pad_n));

    let mut gws = DpGateways::new(GAP);
    gws.build_from_primitive_pair(&pair, false);

    let mut generic = DpGateways::new(GAP);
    generic.build_generic(V2::ZERO, V2::new(p0_n.0, p0_n.1), true, false);

    assert_eq!(gws.cgateways().len(), 4 + generic.cgateways().len());

    for (g, (gw_p, gw_n, prio, entry_p, entry_n)) in gws.cgateways().iter().zip(fan) {
        assert_eq!(summary(g), (gw_p, gw_n, false, OBTUSE, prio));
        assert_eq!(points(g.entry_p()), entry_p.to_vec());
        assert_eq!(points(g.entry_n()), entry_n.to_vec());
    }

    for (g, e) in gws.cgateways()[4..].iter().zip(generic.cgateways()) {
        assert_eq!(summary(g), summary(e));
        assert_eq!(points(g.entry_p()), points(e.entry_p()));
        assert_eq!(points(g.entry_n()), points(e.entry_n()));
    }
}

#[test]
fn dp_gateways_rect_fan_cases() {
    let cases: [(&str, fn()); 3] = [
        ("dp_gateways_build_from_primitive_pair_smd_pads_0_degrees", || {
            check_rect_fan(
                (1000000, 0),
                [
                    ((400000, -850001), (600000, -850001), 100, [(0, 0), (0, -450001), (400000, -850001)], [
                        (1000000, 0),
                        (1000000, -450001),
                        (600000, -850001),
                    ]),
                    ((400000, 850001), (600000, 850001), 100, [(0, 0), (0, 450001), (400000, 850001)], [
                        (1000000, 0),
                        (1000000, 450001),
                        (600000, 850001),
                    ]),
                    ((400000, -550000), (600000, -550000), 99, [(0, 0), (0, -150000), (400000, -550000)], [
                        (1000000, 0),
                        (1000000, -150000),
                        (600000, -550000),
                    ]),
                    ((400000, 550000), (600000, 550000), 99, [(0, 0), (0, 150000), (400000, 550000)], [
                        (1000000, 0),
                        (1000000, 150000),
                        (600000, 550000),
                    ]),
                ],
            );
        }),
        ("dp_gateways_build_from_primitive_pair_smd_pads_90_degrees", || {
            check_rect_fan(
                (0, 1000000),
                [
                    ((850001, 400000), (850001, 600000), 100, [(0, 0), (450001, 0), (850001, 400000)], [
                        (0, 1000000),
                        (450001, 1000000),
                        (850001, 600000),
                    ]),
                    ((-850001, 400000), (-850001, 600000), 100, [(0, 0), (-450001, 0), (-850001, 400000)], [
                        (0, 1000000),
                        (-450001, 1000000),
                        (-850001, 600000),
                    ]),
                    ((550000, 400000), (550000, 600000), 99, [(0, 0), (150000, 0), (550000, 400000)], [
                        (0, 1000000),
                        (150000, 1000000),
                        (550000, 600000),
                    ]),
                    ((-550000, 400000), (-550000, 600000), 99, [(0, 0), (-150000, 0), (-550000, 400000)], [
                        (0, 1000000),
                        (-150000, 1000000),
                        (-550000, 600000),
                    ]),
                ],
            );
        }),
        ("dp_gateways_build_from_primitive_pair_smd_pads_45_degrees", || {
            check_rect_fan(
                (707107, 707107),
                [
                    ((883885, -318199), (1025306, -176778), 100, [(0, 0), (318199, -318199), (883885, -318199)], [
                        (707107, 707107),
                        (1025306, 388908),
                        (1025306, -176778),
                    ]),
                    ((-318199, 883885), (-176778, 1025306), 100, [(0, 0), (-318199, 318199), (-318199, 883885)], [
                        (707107, 707107),
                        (388908, 1025306),
                        (-176778, 1025306),
                    ]),
                    ((671752, -106066), (813173, 35355), 99, [(0, 0), (106066, -106066), (671752, -106066)], [
                        (707107, 707107),
                        (813173, 601041),
                        (813173, 35355),
                    ]),
                    ((-106066, 671752), (35355, 813173), 99, [(0, 0), (-106066, 106066), (-106066, 671752)], [
                        (707107, 707107),
                        (601041, 813173),
                        (35355, 813173),
                    ]),
                ],
            );
        }),
    ];
    crate::test_ref::run_cases(&cases);
}

#[test]
fn dp_gateways_build_from_primitive_pair_misaligned_pads_skip_fan() {
    let pad_p = rect_pad((0, 0), 600000, 300000);
    let pad_n = rect_pad((1000000, 300000), 600000, 300000);
    let pair = DpPrimitivePair::from_items(ItemRef::from(&pad_p), ItemRef::from(&pad_n));

    let mut gws = DpGateways::new(GAP);
    gws.build_from_primitive_pair(&pair, false);

    let mut generic = DpGateways::new(GAP);
    generic.build_generic(V2::ZERO, V2::new(1000000, 300000), true, false);
    assert_eq!(summaries(&gws), summaries(&generic));
}

#[test]
fn dp_gateways_build_dp_continuation_track_ends() {
    let seg_p = segment((0, 0), (1000000, 0), F_CU, NET, 100000);
    let seg_n = segment((0, 300000), (1000000, 300000), F_CU, NetHandle(2), 100000);
    let mut pair = DpPrimitivePair::from_items(ItemRef::from(&seg_p), ItemRef::from(&seg_n));
    pair.set_anchors(V2::new(1000000, 0), V2::new(1000000, 300000));

    let mut gws = DpGateways::new(GAP);
    gws.build_from_primitive_pair(&pair, false);

    assert_eq!(
        summaries(&gws),
        vec![
            ((1000000, 0), (1000000, 300000), false, OBTUSE, 100),
            ((1076536, 0), (1000000, 300000), false, OBTUSE, 20),
            ((1000000, 0), (1076536, 300000), false, OBTUSE, 20),
            ((1079750, 0), (1000000, 300000), false, OBTUSE, 5),
            ((1000000, 0), (1079750, 300000), false, OBTUSE, 5),
        ]
    );
    let g = &gws.cgateways()[1];
    assert_eq!(points(g.entry_p()), vec![(1000000, 0), (1076536, 0)]);
    assert_eq!(g.entry_n().point_count(), 0);
    let g = &gws.cgateways()[2];
    assert_eq!(g.entry_p().point_count(), 0);
    assert_eq!(points(g.entry_n()), vec![(1000000, 300000), (1076536, 300000)]);
    assert!(!gws.cgateways()[0].has_entry_lines());
}

#[test]
fn diff_pair_build_initial_cases() {
    let cases: [(&str, fn()); 2] = [
        ("diff_pair_build_initial_straight_between_gateways", || {
            let entry = DpGateway::new(V2::new(0, 0), V2::new(0, 200000), false);
            let target = DpGateway::new(V2::new(1000000, 0), V2::new(1000000, 200000), false);

            let mut dp = DiffPair::with_gap(GAP);
            assert!(dp.build_initial(&entry, &target, false));
            assert_eq!(points(dp.cp()), vec![(0, 0), (1000000, 0)]);
            assert_eq!(points(dp.cn()), vec![(0, 200000), (1000000, 200000)]);
        }),
        ("diff_pair_build_initial_rejects_gap_violation", || {
            let entry = DpGateway::new(V2::new(0, 0), V2::new(0, 200000), false);
            let target = DpGateway::new(V2::new(1000000, 500000), V2::new(1000000, 700000), false);

            let mut dp = DiffPair::with_gap(GAP);
            assert!(!dp.build_initial(&entry, &target, false));
            assert_eq!(points(dp.cp()), vec![(0, 0), (500000, 0), (1000000, 500000)]);
        }),
    ];
    crate::test_ref::run_cases(&cases);
}

#[test]
fn dp_gateways_fit_gateways_skips_failing_target() {
    let mut entries = DpGateways::new(GAP);
    entries.gateways().push(DpGateway::new(V2::new(0, 0), V2::new(0, 200000), false));
    let mut targets = DpGateways::new(GAP);
    targets.gateways().push(DpGateway::new(V2::new(1000000, 0), V2::new(1000000, 200000), false));
    targets.gateways().push(DpGateway::with_angles(V2::new(1000000, 500000), V2::new(1000000, 700000), false, OBTUSE, 5));

    let mut dp = DiffPair::default();
    assert!(entries.fit_gateways(&entries, &targets, false, &mut dp));
    assert_eq!(dp.gap(), GAP);
    assert_eq!(points(dp.cp()), vec![(0, 0), (1000000, 0)]);
    assert_eq!(points(dp.cn()), vec![(0, 200000), (1000000, 200000)]);
}

#[test]
fn diff_pair_coupled_length_and_skew() {
    let p = chain(&[(0, 0), (2000000, 0)]);
    let n = chain(&[(500000, 300000), (2500000, 300000), (2800000, 600000)]);
    let mut dp = DiffPair::from_chains(p, n, 0);
    dp.set_width(100000);
    dp.set_gap(GAP);

    let mut pairs = Vec::new();
    dp.coupled_segment_pairs(&mut pairs);
    assert_eq!(pairs.len(), 1);
    assert_eq!(pairs[0].coupled_p, Seg::new(V2::new(500000, 0), V2::new(2000000, 0)));
    assert_eq!(pairs[0].coupled_n, Seg::new(V2::new(500000, 300000), V2::new(2000000, 300000)));
    assert_eq!((pairs[0].index_p, pairs[0].index_n), (0, 0));

    assert_eq!(dp.coupled_length(), 1500000.0);
    assert_eq!(dp.coupled_length_chains(dp.cp(), dp.cn()), 1500000);
    assert_eq!(dp.coupled_length_segs(&dp.cp().csegment(0), &dp.cn().csegment(0)), 1500000);
    assert_eq!(dp.total_length(), 2212132.0);
    assert_eq!(dp.skew(), -424264.0);
    assert_eq!(dp.coupled_length_factor(), 1500000.0 / 2212132.0);

    dp.set_width(0);
    assert_eq!(dp.coupled_length(), 0.0);
}

const DP_P: NetHandle = NetHandle(1);
const DP_N: NetHandle = NetHandle(2);

#[test]
fn topology_assemble_diff_pair_cases() {
    let cases: [(&str, fn()); 3] = [
        ("topology_assemble_diff_pair_gap_and_width", || {
            let resolver = MockRuleResolver::diff_pair(DP_P, DP_N);
            let mut world = World::new();
            world.set_max_clearance(World::ROOT, 10000000);
            world.set_rule_resolver(&resolver);

            let p = world
                .add_segment(World::ROOT, segment((0, 0), (5000000, 0), F_CU, DP_P, 200000), false)
                .unwrap();
            let n = world
                .add_segment(World::ROOT, segment((0, 400000), (5000000, 400000), F_CU, DP_N, 200000), false)
                .unwrap();

            let topo = Topology::new(World::ROOT, None);

            for start in [p, n] {
                let mut pair = DiffPair::default();
                assert!(topo.assemble_diff_pair(&world, start, &mut pair));
                assert_eq!(pair.width(), 200000);
                assert_eq!(pair.gap(), 200000);
                assert_eq!(pair.gap_constraint().value, 200000);
                assert_eq!((pair.gap_constraint().tolerance_plus, pair.gap_constraint().tolerance_minus), (10000, 10000));
                assert_eq!(points(pair.cp()), vec![(0, 0), (5000000, 0)]);
                assert_eq!(points(pair.cn()), vec![(0, 400000), (5000000, 400000)]);
                assert_eq!((pair.net_p(), pair.net_n()), (DP_P, DP_N));
            }
        }),
        ("topology_assemble_diff_pair_needs_a_coupled_net", || {
            let resolver = MockRuleResolver::default();
            let mut world = World::new();
            world.set_max_clearance(World::ROOT, 10000000);
            world.set_rule_resolver(&resolver);
            let p = world.add_segment(World::ROOT, segment((0, 0), (5000000, 0), F_CU, NET, 200000), false).unwrap();

            let mut pair = DiffPair::default();
            assert!(!Topology::new(World::ROOT, None).assemble_diff_pair(&world, p, &mut pair));
        }),
        ("topology_assemble_diff_pair_stops_at_track_width_changes", || {
            let resolver = MockRuleResolver::diff_pair(DP_P, DP_N);
            let mut world = World::new();
            world.set_max_clearance(World::ROOT, 10000000);
            world.set_rule_resolver(&resolver);

            let p = world
                .add_segment(World::ROOT, segment((0, 0), (2000000, 0), F_CU, DP_P, 85000), false)
                .unwrap();
            world.add_segment(World::ROOT, segment((2000000, 0), (4000000, 0), F_CU, DP_P, 200000), false).unwrap();
            world
                .add_segment(World::ROOT, segment((0, 185000), (2000000, 185000), F_CU, DP_N, 85000), false)
                .unwrap();
            world
                .add_segment(World::ROOT, segment((2000000, 185000), (4000000, 185000), F_CU, DP_N, 200000), false)
                .unwrap();

            let mut pair = DiffPair::default();
            assert!(Topology::new(World::ROOT, None).assemble_diff_pair(&world, p, &mut pair));
            assert_eq!(pair.gap(), 100000);

            for line in [pair.pline().clone(), pair.nline().clone()] {
                assert_eq!(line.width(), 85000);
                assert!(!line.links.is_empty());
                for link in &line.links {
                    assert_eq!(world.item(*link).as_segment().unwrap().width(), line.width());
                }
            }
            assert_eq!(points(pair.cp()), vec![(0, 0), (2000000, 0)]);
            assert_eq!(points(pair.cn()), vec![(0, 185000), (2000000, 185000)]);
        }),
    ];
    crate::test_ref::run_cases(&cases);
}

