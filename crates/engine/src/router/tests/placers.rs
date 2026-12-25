use crate::geom::box2::Box2I;
use crate::geom::shape::Shape;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_rect::ShapeRect;
use crate::geom::V2;
use crate::router::pns_algo_base::AlgoCtx;
use crate::router::pns_component_dragger::ComponentDragger;
use crate::router::pns_dragger::Dragger;
use crate::router::pns_item::{Item, ItemId, ItemRef, NetHandle, ANY_T, SEGMENT_T, SOLID_T, VIA_T};
use crate::router::pns_itemset::ItemSet;
use crate::router::pns_layerset::PnsLayerRange;
use crate::router::pns_line::Line;
use crate::router::pns_line_placer::LinePlacer;
use crate::router::pns_node::{NodeId, World};
use crate::router::pns_placement_algo::Placer;
use crate::router::pns_router::{Router, DM_ANY};
use crate::router::pns_routing_settings::{PnsMode, RoutingSettings};
use crate::router::pns_shove::{Shove, ShoveStatus, SHP_SHOVE};
use crate::router::pns_sizes_settings::SizesSettings;
use crate::router::pns_solid::Solid;
use crate::router::pns_walkaround::{Walkaround, WalkaroundStatus, WalkPolicy};
use crate::settings::layer_ids::F_CU;

use super::fixtures::{self, points, NET};
use super::mocks::{MockIface, MockRuleResolver};

pub(super) const OBSTACLE_NET: NetHandle = NetHandle(2);
pub(super) const WIDTH: i32 = 200000;

pub(super) fn new_world<'r>(resolver: &'r MockRuleResolver, iface: &'r MockIface<'r>) -> World<'r> {
    let mut world = fixtures::world(resolver);
    world.set_iface(iface);
    world
}

pub(super) fn rect_solid(x0: i32, y0: i32, w: i32, h: i32, net: NetHandle) -> Solid {
    let mut s = Solid::default();
    s.set_pos(V2::new(x0 + w / 2, y0 + h / 2));
    s.set_shape(Shape::Rect(ShapeRect::new(x0, y0, w, h)));
    s.base.layers = PnsLayerRange::single(F_CU);
    s.base.net = net;
    s
}

pub(super) fn track(world: &mut World<'_>, a: (i32, i32), b: (i32, i32), net: NetHandle) -> ItemId {
    world.add_raw(World::ROOT, Item::Segment(fixtures::segment(a, b, F_CU, net, WIDTH)))
}

pub(super) fn run<R>(world: &mut World<'_>, settings: &RoutingSettings, f: impl FnOnce(&mut AlgoCtx<'_, '_>) -> R) -> R {
    let mut failure_reason = String::new();
    let mut ctx = AlgoCtx { world, settings, visible_view_area: Box2I::default(), failure_reason: &mut failure_reason };
    f(&mut ctx)
}

pub(super) fn visible_items(world: &World<'_>, node: NodeId) -> Vec<ItemId> {
    let mut items: Vec<ItemId> = world.index_items(node).collect();
    if node != World::ROOT {
        items.extend(world.index_items(World::ROOT).filter(|id| !world.overrides(node, *id)));
    }
    items
}

pub(super) fn assert_drc_clean(world: &World<'_>, node: NodeId, extra: &[&Line]) {
    for id in visible_items(world, node) {
        let obstacle = world.check_colliding(node, world.item(id), ANY_T);
        assert!(obstacle.is_none(), "item {id:?} violates clearance against {:?}", obstacle.map(|o| o.item));
    }
    for line in extra {
        let obstacle = world.check_colliding(node, ItemRef::from(*line), ANY_T);
        assert!(obstacle.is_none(), "line {:?} violates clearance", points(&line.line));
    }
}

pub(super) fn net_lines(world: &World<'_>, node: NodeId, net: NetHandle) -> Vec<Vec<(i32, i32)>> {
    let mut seen = Vec::new();
    let mut lines = Vec::new();
    for seg in world.all_items_in_net(node, net, SEGMENT_T) {
        if seen.contains(&seg) {
            continue;
        }
        let line = world.assemble_line(node, seg);
        seen.extend(line.links.iter().copied());
        lines.push(points(&line.line));
    }
    lines
}

pub(super) fn starting_at(mut pts: Vec<(i32, i32)>, start: (i32, i32)) -> Vec<(i32, i32)> {
    if pts.first() != Some(&start) {
        pts.reverse();
    }
    pts
}

fn is_45_degree(chain: &ShapeLineChain) -> bool {
    (0..chain.segment_count()).map(|i| chain.csegment(i)).all(|s| {
        let d = s.b - s.a;
        d.x == 0 || d.y == 0 || d.x.abs() == d.y.abs()
    })
}

fn covers_horizontal(chain: &ShapeLineChain, y: i32, x0: i32, x1: i32) -> bool {
    (0..chain.segment_count())
        .map(|i| chain.csegment(i))
        .any(|s| s.a.y == y && s.b.y == y && s.a.x.min(s.b.x) <= x0 && s.a.x.max(s.b.x) >= x1)
}

#[test]
fn walkaround_route_one_obstacle_cw_and_ccw() {
    let resolver = MockRuleResolver::default();
    let iface = MockIface::new(&resolver);
    let mut world = new_world(&resolver, &iface);
    world.add_raw(World::ROOT, Item::Solid(rect_solid(4000000, -1000000, 2000000, 2000000, OBSTACLE_NET)));

    let settings = RoutingSettings::default();
    let path = fixtures::line(&[(0, 0), (10000000, 0)], WIDTH);

    let mut walkaround = Walkaround::new(World::ROOT, &settings);
    walkaround.set_allowed_policies(&[WalkPolicy::Cw, WalkPolicy::Ccw]);
    let result = walkaround.route(&world, &settings, &path);

    let cw = WalkPolicy::Cw as usize;
    let ccw = WalkPolicy::Ccw as usize;
    assert_eq!(result.status[cw], WalkaroundStatus::Done);
    assert_eq!(result.status[ccw], WalkaroundStatus::Done);
    assert_eq!(
        points(&result.lines[cw].line),
        [(0, 0), (3700000, 0), (3700000, -1300000), (6300000, -1300000), (6300000, 0), (10000000, 0)]
    );
    assert_eq!(
        points(&result.lines[ccw].line),
        [(0, 0), (3700000, 0), (3700000, 1300000), (6300000, 1300000), (6300000, 0), (10000000, 0)]
    );
    assert_drc_clean(&world, World::ROOT, &[&result.lines[cw], &result.lines[ccw]]);
}

fn shove_head(world: &mut World<'_>, shove: &mut Shove, head: &Line) -> ShoveStatus {
    let settings = RoutingSettings::default();
    shove.clear_heads();
    shove.add_heads_line(world, head, SHP_SHOVE);
    run(world, &settings, |ctx| shove.run(ctx))
}

#[test]
fn shove_obstacle_line_one_parallel_track() {
    let resolver = MockRuleResolver::default();
    let iface = MockIface::new(&resolver);
    let mut world = new_world(&resolver, &iface);
    track(&mut world, (-3000000, 300000), (7000000, 300000), OBSTACLE_NET);

    let head = fixtures::line(&[(0, 0), (4000000, 0)], WIDTH);
    let mut shove = Shove::new(World::ROOT);
    assert_eq!(shove_head(&mut world, &mut shove, &head), ShoveStatus::Ok);

    let node = shove.current_node();
    assert_eq!(
        net_lines(&world, node, OBSTACLE_NET),
        [vec![(-3000000, 300000), (-265685, 300000), (-165685, 400000), (4165685, 400000), (4265685, 300000), (7000000, 300000)]]
    );
    assert_drc_clean(&world, node, &[&head]);
}

#[test]
fn shove_main_loop_stack_of_three_tracks() {
    let resolver = MockRuleResolver::default();
    let iface = MockIface::new(&resolver);
    let mut world = new_world(&resolver, &iface);
    let nets = [NetHandle(2), NetHandle(3), NetHandle(4)];
    for (net, y) in nets.iter().zip([300000, 700000, 1100000]) {
        track(&mut world, (-3000000, y), (7000000, y), *net);
    }

    let head = fixtures::line(&[(0, 0), (4000000, 0)], WIDTH);
    let mut shove = Shove::new(World::ROOT);
    assert_eq!(shove_head(&mut world, &mut shove, &head), ShoveStatus::Ok);

    let node = shove.current_node();
    for (net, y) in nets.iter().zip([400000, 800000, 1200000]) {
        let lines = net_lines(&world, node, *net);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].iter().map(|p| p.1).max(), Some(y));
    }
    assert_drc_clean(&world, node, &[&head]);
}

fn world_with_wall_under_track<'r>(resolver: &'r MockRuleResolver, iface: &'r MockIface<'r>, x0: i32, x1: i32) -> World<'r> {
    let mut world = new_world(resolver, iface);
    track(&mut world, (-3000000, 300000), (7000000, 300000), OBSTACLE_NET);
    world.add_raw(World::ROOT, Item::Solid(rect_solid(x0, 650000, x1 - x0, 1000000, NetHandle(3))));
    world
}

#[test]
fn shove_on_colliding_solid_walks_the_far_side_of_a_wall() {
    let resolver = MockRuleResolver::default();
    let iface = MockIface::new(&resolver);
    let mut world = world_with_wall_under_track(&resolver, &iface, -10000000, 20000000);

    let head = fixtures::line(&[(0, 0), (4000000, 0)], WIDTH);
    let mut shove = Shove::new(World::ROOT);
    assert_eq!(shove_head(&mut world, &mut shove, &head), ShoveStatus::Ok);

    let node = shove.current_node();
    assert_eq!(
        net_lines(&world, node, OBSTACLE_NET),
        [vec![
            (-3000000, 300000),
            (-265685, 300000),
            (-215685, 350000),
            (-10300000, 350000),
            (-10300000, 1950000),
            (20300000, 1950000),
            (20300000, 350000),
            (4215685, 350000),
            (4265685, 300000),
            (7000000, 300000),
        ]]
    );
    assert_drc_clean(&world, node, &[&head]);
}

#[test]
fn shove_on_colliding_solid_fails_against_a_long_wall() {
    let resolver = MockRuleResolver::default();
    let iface = MockIface::new(&resolver);
    let mut world = world_with_wall_under_track(&resolver, &iface, -100000000, 100000000);

    let head = fixtures::line(&[(0, 0), (4000000, 0)], WIDTH);
    let mut shove = Shove::new(World::ROOT);
    assert_eq!(shove_head(&mut world, &mut shove, &head), ShoveStatus::Incomplete);
    assert_eq!(shove.current_node(), World::ROOT);
}

#[test]
fn shove_on_colliding_via_pushes_it_out() {
    let resolver = MockRuleResolver::default();
    let iface = MockIface::new(&resolver);
    let mut world = new_world(&resolver, &iface);
    world.add_raw(World::ROOT, Item::Via(fixtures::through_via((2000000, 300000), OBSTACLE_NET)));

    let head = fixtures::line(&[(0, 0), (4000000, 0)], WIDTH);
    let mut shove = Shove::new(World::ROOT);
    assert_eq!(shove_head(&mut world, &mut shove, &head), ShoveStatus::Ok);

    let node = shove.current_node();
    let vias: Vec<V2> = world
        .all_items_in_net(node, OBSTACLE_NET, VIA_T)
        .into_iter()
        .map(|id| world.item(id).as_via().expect("via").pos)
        .collect();
    assert_eq!(vias, [V2::new(2000000, 560000)]);
    assert_drc_clean(&world, node, &[&head]);
}

#[test]
fn shove_reduce_springback_restores_on_retreat() {
    let resolver = MockRuleResolver::default();
    let iface = MockIface::new(&resolver);
    let mut world = new_world(&resolver, &iface);
    track(&mut world, (-3000000, 300000), (7000000, 300000), OBSTACLE_NET);

    let short_head = fixtures::line(&[(0, 0), (2000000, 0)], WIDTH);
    let long_head = fixtures::line(&[(0, 0), (4000000, 0)], WIDTH);
    let short_result =
        vec![(-3000000, 300000), (-265685, 300000), (-165685, 400000), (2165685, 400000), (2265685, 300000), (7000000, 300000)];

    let mut shove = Shove::new(World::ROOT);
    assert_eq!(shove_head(&mut world, &mut shove, &short_head), ShoveStatus::Ok);
    let short_node = shove.current_node();
    assert_eq!(net_lines(&world, short_node, OBSTACLE_NET), [short_result.clone()]);

    assert_eq!(shove_head(&mut world, &mut shove, &long_head), ShoveStatus::Ok);
    let long_node = shove.current_node();
    assert_eq!(world.get_parent(long_node), Some(short_node));

    assert_eq!(shove_head(&mut world, &mut shove, &short_head), ShoveStatus::Ok);
    let retreat_node = shove.current_node();
    assert!(!world.node_exists(long_node));
    assert_eq!(world.get_parent(retreat_node), Some(short_node));
    assert_eq!(net_lines(&world, retreat_node, OBSTACLE_NET), [short_result]);
    assert_drc_clean(&world, retreat_node, &[&short_head]);
}

pub(super) fn routing_settings(mode: PnsMode) -> RoutingSettings {
    let mut settings = RoutingSettings::default();
    settings.set_mode(mode);
    settings
}

pub(super) fn router_sizes() -> SizesSettings {
    let mut sizes = SizesSettings::default();
    sizes.track_width = WIDTH;
    sizes.board_min_track_width = 100000;
    sizes
}

pub(super) fn new_router<'r>(iface: &'r MockIface<'r>, mode: PnsMode) -> Router<'r> {
    let mut router = Router::new(iface);
    router.load_settings(routing_settings(mode));
    router.update_sizes(&router_sizes());
    router.sync_world();
    router
}

pub(super) fn line_placer<'a>(router: &'a Router<'_>) -> &'a LinePlacer {
    let Some(Placer::Line(placer)) = router.placer() else { panic!("the router is not placing a line") };
    placer
}

fn pad_obstacle_iface(resolver: &MockRuleResolver) -> MockIface<'_> {
    let mut iface = MockIface::new(resolver);
    iface.sync_items.push(Item::Solid(rect_solid(4000000, -1000000, 2000000, 2000000, OBSTACLE_NET)));
    iface
}

fn route_past_pad(mode: PnsMode) -> Line {
    let resolver = MockRuleResolver::default();
    let iface = pad_obstacle_iface(&resolver);
    let mut router = new_router(&iface, mode);

    assert!(router.start_routing(V2::new(0, 0), None, F_CU));
    assert!(router.move_to(V2::new(10000000, 0), None));

    let placer = line_placer(&router);
    let trace = placer.trace();
    let node = placer.current_node(false).expect("a placement node");

    if mode == PnsMode::MarkObstacles {
        assert!(router.get_world().check_colliding(node, ItemRef::from(&trace), ANY_T).is_some());
    } else {
        assert_drc_clean(router.get_world(), node, &[&trace]);
    }
    trace
}

#[test]
fn line_placer_rh_mark_obstacles_keeps_the_straight_head() {
    let trace = route_past_pad(PnsMode::MarkObstacles);
    assert_eq!(points(&trace.line), [(0, 0), (10000000, 0)]);

    let resolver = MockRuleResolver::default();
    let iface = pad_obstacle_iface(&resolver);
    let mut router = new_router(&iface, PnsMode::MarkObstacles);
    assert!(router.start_routing(V2::new(0, 0), None, F_CU));
    assert!(router.move_to(V2::new(10000000, 0), None));
    assert!(!router.fix_route(V2::new(10000000, 0), None, false, false));
}

#[test]
fn line_placer_rh_walk_only_goes_around_the_pad() {
    let trace = route_past_pad(PnsMode::Walkaround);
    let pts = points(&trace.line);
    assert_eq!(pts.first(), Some(&(0, 0)));
    assert_eq!(pts.last(), Some(&(10000000, 0)));
    assert!(is_45_degree(&trace.line), "{pts:?}");
    assert!(covers_horizontal(&trace.line, -1300000, 3700000, 6300000), "{pts:?}");
}

#[test]
fn line_placer_rh_shove_only_walks_solids_like_walkaround() {
    let walk = route_past_pad(PnsMode::Walkaround);
    let shove = route_past_pad(PnsMode::Shove);
    assert_eq!(points(&shove.line), points(&walk.line));
}

#[test]
fn line_placer_merge_head_over_several_moves() {
    let resolver = MockRuleResolver::default();
    let iface = pad_obstacle_iface(&resolver);
    let mut router = new_router(&iface, PnsMode::Walkaround);
    assert!(router.start_routing(V2::new(0, 0), None, F_CU));

    assert!(router.move_to(V2::new(10000000, 0), None));
    let placer = line_placer(&router);
    assert_eq!(placer.head().point_count(), 0);
    assert_eq!(points(&placer.tail().line), points(&placer.trace().line));

    for cursor in [(12000000, 0), (12000000, 3000000), (10000000, 0)] {
        assert!(router.move_to(V2::new(cursor.0, cursor.1), None));
        let placer = line_placer(&router);
        let trace = placer.trace();
        let pts = points(&trace.line);
        assert_eq!(pts.first(), Some(&(0, 0)), "{cursor:?}");
        assert_eq!(pts.last(), Some(&cursor), "{cursor:?}");

        let (head, tail) = (placer.head(), placer.tail());
        if head.point_count() > 0 && tail.point_count() > 0 {
            assert_eq!(tail.line.clast_point(), head.line.cpoint(0), "{cursor:?}");
        }
        assert_drc_clean(router.get_world(), placer.current_node(false).expect("node"), &[&trace]);
    }
}

#[test]
fn line_placer_fix_route_then_unfix_route() {
    let resolver = MockRuleResolver::default();
    let mut iface = MockIface::new(&resolver);
    iface.sync_items.push(Item::Solid(fixtures::round_pad((0, 0), 250000, NET)));
    let mut router = new_router(&iface, PnsMode::MarkObstacles);

    let pad = router.get_world().index_items(World::ROOT).find(|id| router.get_world().item(*id).of_kind(SOLID_T));
    assert!(router.start_routing(V2::new(0, 0), pad, F_CU));
    assert!(router.move_to(V2::new(4000000, 0), None));
    assert!(!router.fix_route(V2::new(4000000, 0), None, false, false));

    let placer = line_placer(&router);
    assert_eq!(placer.current_start(), V2::new(4000000, 0));
    let fixed_node = placer.current_node(false).expect("node");
    assert_eq!(net_lines(router.get_world(), fixed_node, NET), [vec![(0, 0), (4000000, 0)]]);

    assert!(router.move_to(V2::new(4000000, 2000000), None));
    assert_eq!(points(&line_placer(&router).trace().line), [(4000000, 0), (4000000, 2000000)]);

    assert_eq!(router.undo_last_segment(), Some(V2::new(4000000, 0)));
    let placer = line_placer(&router);
    assert_eq!(placer.current_start(), V2::new(0, 0));
    assert!(net_lines(router.get_world(), placer.current_node(false).expect("node"), NET).is_empty());

    assert!(router.move_to(V2::new(4000000, 0), None));
    let placer = line_placer(&router);
    let trace = placer.trace();
    assert_eq!(points(&trace.line), [(0, 0), (4000000, 0)]);
    assert_drc_clean(router.get_world(), placer.current_node(false).expect("node"), &[&trace]);
}

fn drag(world: &mut World<'_>, start: V2, item: ItemId, to: V2) -> NodeId {
    let settings = routing_settings(PnsMode::MarkObstacles);
    let mut dragger = Dragger::new(World::ROOT);
    dragger.set_world(World::ROOT);
    dragger.set_mode(DM_ANY);

    let mut items = ItemSet::new();
    items.add(item);
    assert!(run(world, &settings, |ctx| dragger.start(ctx, start, &items)));
    assert!(run(world, &settings, |ctx| dragger.drag(ctx, to)));
    dragger.current_node()
}

#[test]
fn dragger_drag_cases() {
    let cases: [(&str, fn()); 3] = [
        ("dragger_drag_segment45_moves_the_middle_leg", || {
            let resolver = MockRuleResolver::default();
            let iface = MockIface::new(&resolver);
            let mut world = new_world(&resolver, &iface);
            track(&mut world, (0, 0), (2000000, 0), NET);
            let middle = track(&mut world, (2000000, 0), (2000000, 2000000), NET);
            track(&mut world, (2000000, 2000000), (4000000, 2000000), NET);
            track(&mut world, (-1000000, 3000000), (5000000, 3000000), OBSTACLE_NET);

            let node = drag(&mut world, V2::new(2000000, 1000000), middle, V2::new(3000000, 1000000));
            let lines = net_lines(&world, node, NET);
            assert_eq!(lines.len(), 1);
            assert_eq!(starting_at(lines[0].clone(), (0, 0)), [(0, 0), (3000000, 0), (3000000, 2000000), (4000000, 2000000)]);
            assert_drc_clean(&world, node, &[]);
        }),
        ("dragger_drag_corner45_moves_the_shared_vertex", || {
            let resolver = MockRuleResolver::default();
            let iface = MockIface::new(&resolver);
            let mut world = new_world(&resolver, &iface);
            let first = track(&mut world, (0, 0), (2000000, 0), NET);
            track(&mut world, (2000000, 0), (2000000, 2000000), NET);
            track(&mut world, (-1000000, 3000000), (5000000, 3000000), OBSTACLE_NET);

            let node = drag(&mut world, V2::new(2000000, 0), first, V2::new(3000000, 1000000));
            let lines = net_lines(&world, node, NET);
            assert_eq!(lines.len(), 1);
            assert_eq!(starting_at(lines[0].clone(), (0, 0)), [(0, 0), (2000000, 0), (3000000, 1000000), (2000000, 2000000)]);
            assert_drc_clean(&world, node, &[]);
        }),
        ("dragger_drag_via_mark_obstacles_drags_the_fanout", || {
            let resolver = MockRuleResolver::default();
            let iface = MockIface::new(&resolver);
            let mut world = new_world(&resolver, &iface);
            track(&mut world, (0, 0), (2000000, 0), NET);
            let via = world.add_raw(World::ROOT, Item::Via(fixtures::through_via((2000000, 0), NET)));
            track(&mut world, (-1000000, 3000000), (5000000, 3000000), OBSTACLE_NET);

            let node = drag(&mut world, V2::new(2000000, 0), via, V2::new(2000000, 1000000));
            let vias: Vec<V2> =
                world.all_items_in_net(node, NET, VIA_T).into_iter().map(|id| world.item(id).as_via().expect("via").pos).collect();
            assert_eq!(vias, [V2::new(2000000, 1000000)]);

            let lines = net_lines(&world, node, NET);
            assert_eq!(lines.len(), 1);
            assert_eq!(starting_at(lines[0].clone(), (0, 0)), [(0, 0), (1000000, 0), (2000000, 1000000)]);
            assert_drc_clean(&world, node, &[]);
        }),
    ];
    crate::test_ref::run_cases(&cases);
}

#[test]
fn component_dragger_drag_moves_pad_and_attached_track() {
    let resolver = MockRuleResolver::default();
    let iface = MockIface::new(&resolver);
    let mut world = new_world(&resolver, &iface);
    let pad = world.add_raw(World::ROOT, Item::Solid(fixtures::round_pad((0, 0), 500000, NET)));
    track(&mut world, (0, 0), (4000000, 0), NET);
    track(&mut world, (-2000000, 2000000), (6000000, 2000000), OBSTACLE_NET);

    let mut dragger = ComponentDragger::new(World::ROOT);
    let mut items = ItemSet::new();
    items.add(pad);
    assert!(dragger.start(&world, V2::new(0, 0), &items));
    assert!(dragger.drag(&mut world, V2::new(0, 1000000)));

    let node = dragger.current_node();
    let pads: Vec<V2> =
        world.all_items_in_net(node, NET, SOLID_T).into_iter().map(|id| world.item(id).as_solid().expect("solid").pos).collect();
    assert_eq!(pads, [V2::new(0, 1000000)]);

    let lines = net_lines(&world, node, NET);
    assert_eq!(lines.len(), 1);
    assert_eq!(starting_at(lines[0].clone(), (0, 1000000)), [(0, 1000000), (1000000, 0), (4000000, 0)]);
    assert_drc_clean(&world, node, &[]);

    let settings = RoutingSettings::default();
    assert!(run(&mut world, &settings, |ctx| dragger.fix_route(ctx, false)));
    let committed = net_lines(&world, World::ROOT, NET);
    assert_eq!(committed.len(), 1);
    assert_eq!(starting_at(committed[0].clone(), (0, 1000000)), [(0, 1000000), (1000000, 0), (4000000, 0)]);
}
