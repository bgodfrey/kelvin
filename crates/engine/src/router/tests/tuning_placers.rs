use crate::geom::shape::Shape;
use crate::geom::shape_circle::ShapeCircle;
use crate::geom::V2;
use crate::router::pns_diff_pair::DpPrimitivePair;
use crate::router::pns_diff_pair_placer::DiffPairPlacer;
use crate::router::pns_item::{Item, ItemId, NetHandle, ARC_T, SEGMENT_T};
use crate::router::pns_meander::MeanderSettings;
use crate::router::pns_meander_placer_base::TuningStatus;
use crate::router::pns_layerset::PnsLayerRange;
use crate::router::pns_node::World;
use crate::router::pns_placement_algo::Placer;
use crate::router::pns_router::{Router, RouterMode};
use crate::router::pns_routing_settings::{PnsMode, RoutingSettings};
use crate::router::pns_sizes_settings::SizesSettings;
use crate::router::pns_solid::Solid;
use crate::settings::layer_ids::F_CU;

use super::fixtures::{self, points, segment, NET};
use super::mocks::{MockIface, MockRuleResolver};

const P: NetHandle = NetHandle(1);
const N: NetHandle = NetHandle(2);
const WIDTH: i32 = 200000;
const GAP: i32 = 200000;
const MM: i32 = 1000000;

fn sizes() -> SizesSettings {
    let mut sizes = SizesSettings::default();
    sizes.track_width = WIDTH;
    sizes.board_min_track_width = 100000;
    sizes.diff_pair_width = WIDTH;
    sizes.diff_pair_gap = GAP;
    sizes.via_diameter = 500000;
    sizes.via_drill = 250000;
    sizes
}

fn new_router<'r>(iface: &'r MockIface<'r>, mode: PnsMode, router_mode: RouterMode) -> Router<'r> {
    let mut router = Router::new(iface);
    let mut settings = RoutingSettings::default();
    settings.set_mode(mode);
    router.load_settings(settings);
    router.update_sizes(&sizes());
    router.set_mode(router_mode);
    router.sync_world();
    router
}

fn first_in_net(router: &Router<'_>, net: NetHandle, kind: i32) -> ItemId {
    *router.get_world().all_items_in_net(World::ROOT, net, kind).iter().next().expect("an item in the net")
}

fn net_length(router: &Router<'_>, net: NetHandle) -> i64 {
    let world = router.get_world();
    let mut length = 0.0;
    for id in world.all_items_in_net(World::ROOT, net, SEGMENT_T | ARC_T) {
        let item = world.item(id);
        length += match item.as_segment() {
            Some(s) => s.seg().length() as f64,
            None => item.as_arc().expect("an arc").arc.length(),
        };
    }
    length.round() as i64
}

fn round_pad(center: (i32, i32), radius: i32, net: NetHandle) -> Solid {
    let c = V2::new(center.0, center.1);
    let mut s = Solid::default();
    s.set_pos(c);
    s.set_shape(Shape::Circle(ShapeCircle::new(c, radius)));
    s.base.layers = PnsLayerRange::single(F_CU);
    s.base.net = net;
    s
}

fn pad_pair_iface(resolver: &MockRuleResolver) -> MockIface<'_> {
    let mut iface = MockIface::new(resolver);
    iface.sync_items.push(Item::Solid(round_pad((0, -400000), 150000, P)));
    iface.sync_items.push(Item::Solid(round_pad((0, 400000), 150000, N)));
    iface
}

fn route_pair_from_pads(mode: PnsMode) {
    let resolver = MockRuleResolver::diff_pair(P, N);
    let iface = pad_pair_iface(&resolver);
    let mut router = new_router(&iface, mode, RouterMode::RouteDiffPair);
    let start = router.get_world().all_items_in_net(World::ROOT, P, -1).into_iter().next().unwrap();

    assert!(router.start_routing(V2::new(0, -400000), Some(start), F_CU), "{}", router.failure_reason());
    assert!(router.move_to(V2::new(5 * MM, 0), None));

    let Some(Placer::DiffPair(placer)) = router.placer_mut() else { panic!("the router is not placing a pair") };
    let traces = placer.traces();
    assert_eq!(traces.items.len(), 2);
    assert_eq!(placer.current_nets(), vec![P, N]);

    let world = router.get_world();
    let line_p = traces.items[0].get(world).as_line().unwrap().clone();
    let line_n = traces.items[1].get(world).as_line().unwrap().clone();
    assert_eq!((line_p.base.net, line_n.base.net), (P, N));
    assert_eq!(line_p.line.cpoint(0), V2::new(0, -400000));
    assert_eq!(line_n.line.cpoint(0), V2::new(0, 400000));
    assert_eq!(line_p.width(), WIDTH);
    let end_p = line_p.line.clast_point();
    let end_n = line_n.line.clast_point();
    assert_eq!((end_p - end_n).euclidean_norm(), GAP + WIDTH, "{:?} {:?}", points(&line_p.line), points(&line_n.line));

    assert!(!router.fix_route(V2::new(5 * MM, 0), None, false, false));
    assert!(net_length(&router, P) > 0);
    assert!(net_length(&router, N) > 0);
    router.stop_routing();
}

#[test]
fn diff_pair_placer_mode_cases() {
    let cases: [(&str, fn()); 3] = [
        ("diff_pair_placer_routes_from_two_pads_mark_obstacles", || {
            route_pair_from_pads(PnsMode::MarkObstacles);
        }),
        ("diff_pair_placer_routes_from_two_pads_walkaround", || {
            route_pair_from_pads(PnsMode::Walkaround);
        }),
        ("diff_pair_placer_routes_from_two_pads_shove", || {
            route_pair_from_pads(PnsMode::Shove);
        }),
    ];
    crate::test_ref::run_cases(&cases);
}

#[test]
fn find_dp_primitive_pair_error_messages() {
    let plain = MockRuleResolver::default();
    let mut world = fixtures::world(&plain);
    let lone = world.add_segment(World::ROOT, segment((0, 0), (MM, 0), F_CU, P, WIDTH), false).unwrap();
    let mut pair = DpPrimitivePair::default();
    let mut err = String::new();
    assert!(!DiffPairPlacer::find_dp_primitive_pair(&world, World::ROOT, V2::ZERO, Some(world.item(lone)), &mut pair, Some(&mut err)));
    assert_eq!(
        err,
        "Unable to find complementary differential pair nets. Make sure the names of the nets belonging to a differential pair \
         end with either N/P or +/-."
    );

    let resolver = MockRuleResolver::diff_pair(P, N);
    let mut world = fixtures::world(&resolver);
    world.add_segment(World::ROOT, segment((0, 0), (MM, 0), F_CU, P, WIDTH), false).unwrap();
    let middle = world.add_segment(World::ROOT, segment((MM, 0), (2 * MM, 0), F_CU, P, WIDTH), false).unwrap();
    world.add_segment(World::ROOT, segment((2 * MM, 0), (3 * MM, 0), F_CU, P, WIDTH), false).unwrap();
    assert!(!DiffPairPlacer::find_dp_primitive_pair(&world, World::ROOT, V2::ZERO, Some(world.item(middle)), &mut pair, Some(&mut err)));
    assert_eq!(
        err,
        "Can't find a suitable starting point.  If starting from an existing differential pair make sure you are at the end."
    );

    let lone = world.add_segment(World::ROOT, segment((0, 5 * MM), (MM, 5 * MM), F_CU, P, WIDTH), false).unwrap();
    assert!(!DiffPairPlacer::find_dp_primitive_pair(&world, World::ROOT, V2::ZERO, Some(world.item(lone)), &mut pair, Some(&mut err)));
    assert_eq!(err, "Can't find a suitable starting point for coupled net \"\".");

    assert!(!DiffPairPlacer::find_dp_primitive_pair(&world, World::ROOT, V2::ZERO, None, &mut pair, None));
}

#[test]
fn find_dp_primitive_pair_orders_p_first_and_takes_the_nearest_coupled_end() {
    let resolver = MockRuleResolver::diff_pair(P, N);
    let mut world = fixtures::world(&resolver);
    let p = world.add_segment(World::ROOT, segment((0, 0), (MM, 0), F_CU, P, WIDTH), false).unwrap();
    world.add_segment(World::ROOT, segment((0, 3 * MM), (MM, 3 * MM), F_CU, N, WIDTH), false).unwrap();
    let near = world.add_segment(World::ROOT, segment((0, 400000), (MM, 400000), F_CU, N, WIDTH), false).unwrap();

    for start in [p, near] {
        let mut pair = DpPrimitivePair::default();
        assert!(DiffPairPlacer::find_dp_primitive_pair(&world, World::ROOT, V2::ZERO, Some(world.item(start)), &mut pair, None));
        assert_eq!(pair.prim_p().unwrap().net(), P);
        assert_eq!(pair.prim_n().unwrap().net(), N);
        assert_eq!(pair.anchor_p(), V2::new(0, 0));
        assert_eq!(pair.anchor_n(), V2::new(0, 400000));
    }
}

fn tuning_settings(target: i64) -> MeanderSettings {
    let mut settings = MeanderSettings::default();
    settings.set_target_length(target);
    settings
}

fn single_track_iface(resolver: &MockRuleResolver) -> MockIface<'_> {
    let mut iface = MockIface::new(resolver);
    iface.sync_items.push(Item::Segment(segment((0, 0), (20 * MM, 0), F_CU, NET, WIDTH)));
    iface
}

fn pair_tracks_iface(resolver: &MockRuleResolver) -> MockIface<'_> {
    let mut iface = MockIface::new(resolver);
    iface.sync_items.push(Item::Segment(segment((0, 0), (20 * MM, 0), F_CU, P, WIDTH)));
    iface.sync_items.push(Item::Segment(segment((0, GAP + WIDTH), (20 * MM, GAP + WIDTH), F_CU, N, WIDTH)));
    iface
}

#[test]
fn meander_placer_tunes_a_straight_track_to_the_target_length() {
    let resolver = MockRuleResolver::default();
    let iface = single_track_iface(&resolver);
    let mut router = new_router(&iface, PnsMode::MarkObstacles, RouterMode::TuneSingle);
    let seg = first_in_net(&router, NET, SEGMENT_T);

    assert!(router.start_routing(V2::new(0, 0), Some(seg), F_CU), "{}", router.failure_reason());
    router.placer_mut().unwrap().update_settings(&tuning_settings(25 * MM as i64));
    assert_eq!(router.placer().unwrap().tuning_length_result(router.get_world()), Some(20 * MM as i64));

    assert!(router.move_to(V2::new(20 * MM, 0), None));
    let placer = router.placer().unwrap();
    assert_eq!(placer.tuning_status(), Some(TuningStatus::Tuned));
    let tuned = placer.tuning_length_result(router.get_world()).unwrap();
    let target = tuning_settings(25 * MM as i64).target_length;
    assert!(tuned >= target.min() && tuned <= target.max(), "tuned length {tuned}");

    assert!(router.fix_route(V2::new(20 * MM, 0), None, false, false));
    router.stop_routing();
    let committed = net_length(&router, NET);
    assert!((committed - tuned).abs() < 100, "committed {committed} tuned {tuned}");
}

#[test]
fn meander_placer_reports_too_long_and_rejects_a_bad_start_item() {
    let resolver = MockRuleResolver::default();
    let iface = single_track_iface(&resolver);
    let mut router = new_router(&iface, PnsMode::MarkObstacles, RouterMode::TuneSingle);
    let seg = first_in_net(&router, NET, SEGMENT_T);

    assert!(!router.start_routing(V2::new(0, 0), None, F_CU));
    assert_eq!(router.failure_reason(), "Please select a track whose length you want to tune.");

    assert!(router.start_routing(V2::new(0, 0), Some(seg), F_CU));
    router.placer_mut().unwrap().update_settings(&tuning_settings(10 * MM as i64));
    assert!(router.move_to(V2::new(20 * MM, 0), None));
    let placer = router.placer().unwrap();
    assert_eq!(placer.tuning_status(), Some(TuningStatus::TooLong));
    assert_eq!(placer.tuning_length_result(router.get_world()), Some(20 * MM as i64));
}

#[test]
fn dp_meander_placer_tunes_both_lanes() {
    let resolver = MockRuleResolver::diff_pair(P, N);
    let iface = pair_tracks_iface(&resolver);
    let mut router = new_router(&iface, PnsMode::MarkObstacles, RouterMode::TuneDiffPair);
    let seg = first_in_net(&router, P, SEGMENT_T);

    assert!(router.start_routing(V2::new(0, 0), Some(seg), F_CU), "{}", router.failure_reason());
    router.placer_mut().unwrap().update_settings(&tuning_settings(25 * MM as i64));
    assert!(router.move_to(V2::new(20 * MM, 0), None));

    let placer = router.placer().unwrap();
    assert_eq!(placer.tuning_status(), Some(TuningStatus::Tuned));
    assert_eq!(placer.current_nets(), vec![P, N]);
    let tuned = placer.tuning_length_result(router.get_world()).unwrap();
    let target = tuning_settings(25 * MM as i64).target_length;
    assert!(tuned >= target.min() && tuned <= target.max(), "tuned length {tuned}");

    assert!(router.fix_route(V2::new(20 * MM, 0), None, false, false));
    router.stop_routing();
    let len_p = net_length(&router, P);
    let len_n = net_length(&router, N);
    assert!(len_p.max(len_n) > 24 * MM as i64, "{len_p} {len_n}");
}

#[test]
fn meander_skew_placer_lengthens_one_lane_by_the_target_skew() {
    let resolver = MockRuleResolver::diff_pair(P, N);
    let iface = pair_tracks_iface(&resolver);
    let mut router = new_router(&iface, PnsMode::MarkObstacles, RouterMode::TuneDiffPairSkew);
    let seg = first_in_net(&router, P, SEGMENT_T);

    assert!(router.start_routing(V2::new(0, 0), Some(seg), F_CU), "{}", router.failure_reason());
    let mut settings = MeanderSettings::default();
    settings.target_skew.set_min(1900000);
    settings.target_skew.set_opt(2 * MM);
    settings.target_skew.set_max(2100000);
    router.placer_mut().unwrap().update_settings(&settings);
    assert_eq!(router.placer().unwrap().tuning_length_result(router.get_world()), Some(0));

    assert!(router.move_to(V2::new(20 * MM, 0), None));
    let placer = router.placer().unwrap();
    assert_eq!(placer.tuning_status(), Some(TuningStatus::Tuned));
    let skew = placer.tuning_length_result(router.get_world()).unwrap();
    assert!((1900000..=2100000).contains(&skew), "skew {skew}");

    assert!(router.fix_route(V2::new(20 * MM, 0), None, false, false));
    router.stop_routing();
    assert_eq!(net_length(&router, N), 20 * MM as i64);
    assert!((net_length(&router, P) - net_length(&router, N) - skew).abs() < 10);
}
