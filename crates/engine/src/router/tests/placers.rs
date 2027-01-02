use crate::geom::box2::Box2I;
use crate::geom::shape::Shape;
use crate::geom::shape_rect::ShapeRect;
use crate::geom::V2;
use crate::router::pns_algo_base::AlgoCtx;
use crate::router::pns_component_dragger::ComponentDragger;
use crate::router::pns_item::{Item, ItemId, ItemRef, NetHandle, ANY_T, SEGMENT_T, SOLID_T};
use crate::router::pns_itemset::ItemSet;
use crate::router::pns_layerset::PnsLayerRange;
use crate::router::pns_line::Line;
use crate::router::pns_line_placer::LinePlacer;
use crate::router::pns_node::{NodeId, World};
use crate::router::pns_placement_algo::Placer;
use crate::router::pns_router::Router;
use crate::router::pns_routing_settings::{PnsMode, RoutingSettings};
use crate::router::pns_shove::{Shove, ShoveStatus, SHP_SHOVE};
use crate::router::pns_sizes_settings::SizesSettings;
use crate::router::pns_solid::Solid;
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

fn shove_head(world: &mut World<'_>, shove: &mut Shove, head: &Line) -> ShoveStatus {
    let settings = RoutingSettings::default();
    shove.clear_heads();
    shove.add_heads_line(world, head, SHP_SHOVE);
    run(world, &settings, |ctx| shove.run(ctx))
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

    let resolver = MockRuleResolver::default();
    let mut iface = MockIface::new(&resolver);
    let start = V2::new(0, -2000000);
    let original = vec![(-3000000, 300000), (20000000, 300000)];
    iface.sync_items.push(Item::Segment(fixtures::segment(original[0], original[1], F_CU, OBSTACLE_NET, WIDTH)));
    iface.sync_items.push(Item::Solid(fixtures::round_pad((start.x, start.y), 300000, NET)));
    let mut router = new_router(&iface, PnsMode::HugThenShove);
    let world = router.get_world();
    let pad = visible_items(world, World::ROOT).into_iter().find(|id| world.item(*id).net() == NET).unwrap();
    assert!(router.start_routing(start, Some(pad), F_CU));
    let beside = V2::new(2000000, 0);
    for (target, pushes) in [(beside, false), (V2::new(500000, 300000), true), (beside, false), (V2::new(10000000, 1000000), true)] {
        router.move_to(target, None);
        let placer = line_placer(&router);
        let node = placer.current_node(false).expect("a placement node");
        let trace = placer.trace();
        let foreign = net_lines(router.get_world(), node, OBSTACLE_NET);
        assert_eq!(foreign.len(), 1);
        assert_eq!(starting_at(foreign.into_iter().next().unwrap(), original[0]) != original, pushes, "{target:?}");
        let expected = if pushes { target } else { V2::new(2000000, -100000) };
        assert_eq!(trace.clast_point(), expected);
        assert_drc_clean(router.get_world(), node, &[&trace]);
    }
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
