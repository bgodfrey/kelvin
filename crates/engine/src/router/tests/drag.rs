use crate::geom::V2;
use crate::router::pns_dragger::Dragger;
use crate::router::pns_layerset::PnsLayerRange;
use crate::router::pns_multi_dragger::MultiDragger;
use crate::router::pns_via::{Via, ViaType};
use crate::settings::layer_ids::{B_CU, F_CU};
use crate::router::pns_item::{Item, ItemId, NetHandle, SEGMENT_T, VIA_T};
use crate::router::pns_itemset::ItemSet;
use crate::router::pns_node::{NodeId, World};
use crate::router::pns_routing_settings::{PnsMode, RoutingSettings};
use crate::router::pns_router::{DM_ANY, DM_CORNER};

use super::fixtures::{self, NET};
use super::mocks::{MockIface, MockRuleResolver};
use super::placers::{assert_drc_clean, net_lines, new_world, routing_settings, run, starting_at, track, OBSTACLE_NET, WIDTH};

fn start(world: &mut World<'_>, settings: &RoutingSettings, mode: i32, at: V2, item: ItemId) -> Dragger {
    let mut dragger = Dragger::new(World::ROOT);
    dragger.set_world(World::ROOT);
    dragger.set_mode(mode);
    let mut items = ItemSet::new();
    items.add(item);
    assert!(run(world, settings, |ctx| dragger.start(ctx, at, &items)));
    dragger
}

fn dragged_end(world: &World<'_>, node: NodeId, first: (i32, i32)) -> (i32, i32) {
    let lines = net_lines(world, node, NET);
    assert_eq!(lines.len(), 1);
    *starting_at(lines[0].clone(), first).last().expect("a point")
}

#[test]
fn walkaround_drag_stops_at_the_nearest_valid_point_instead_of_snapping_back() {
    let resolver = MockRuleResolver::default();
    let iface = MockIface::new(&resolver);
    let mut world = new_world(&resolver, &iface);
    let dragged = track(&mut world, (0, 0), (5000000, 0), NET);
    track(&mut world, (8000000, 0), (8000000, 1000), OBSTACLE_NET);
    let limit = 8000000 - WIDTH / 2 - WIDTH / 2 - 200000;

    let settings = routing_settings(PnsMode::Walkaround);
    let mut dragger = start(&mut world, &settings, DM_CORNER, V2::new(5000000, 0), dragged);

    let reachable = V2::new(limit - 300000, 0);
    assert!(run(&mut world, &settings, |ctx| dragger.drag(ctx, reachable)));
    assert_eq!(dragged_end(&world, dragger.current_node(), (0, 0)), (reachable.x, 0));

    for overshoot in [100000, 400000] {
        let _r = run(&mut world, &settings, |ctx| dragger.drag(ctx, V2::new(limit + overshoot, 0)));
        let mut status = false;
        assert!(!dragger.get_force_mark_obstacles_mode(&mut status));
        assert!(status, "overshoot {overshoot}: the committed drag is not the shown one");
        let end = dragged_end(&world, dragger.current_node(), (0, 0));
        assert_eq!(end.1, 0);
        assert!(end.0 <= limit && end.0 >= limit - 10000, "overshoot {overshoot}: end at {end:?}, limit {limit}");
    }

    assert!(run(&mut world, &settings, |ctx| dragger.drag(ctx, reachable)));
    assert_eq!(dragged_end(&world, dragger.current_node(), (0, 0)), (reachable.x, 0));

    let mut jumper = start(&mut world, &settings, DM_CORNER, V2::new(5000000, 0), dragged);
    assert!(run(&mut world, &settings, |ctx| jumper.drag(ctx, V2::new(5100000, 0))));
    assert!(!run(&mut world, &settings, |ctx| jumper.drag(ctx, V2::new(8000000, 0))));
    let end = dragged_end(&world, jumper.current_node(), (0, 0));
    assert!(end.0 <= limit && end.0 >= limit - 10000, "the jump ends at {end:?}, limit {limit}");
}

const NET1: NetHandle = NetHandle(1);
const NET2: NetHandle = NetHandle(2);
const VIA_NET: NetHandle = NetHandle(3);

fn two_rails(world: &mut World<'_>, pitch: i32) -> ItemSet {
    let mut items = ItemSet::new();
    for (x, net) in [(0, NET1), (pitch, NET2)] {
        let pts = [(x - 3000000, -13000000), (x, -10000000), (x, 10000000), (x - 3000000, 13000000)];
        let mut middle = None;
        for i in 0..3 {
            let id = track(world, pts[i], pts[i + 1], net);
            if i == 1 {
                middle = Some(id);
            }
        }
        items.add(middle.expect("the middle segment"));
    }
    items
}

fn side_of_via(world: &World<'_>, node: NodeId, net: NetHandle, via_x: i32) -> i32 {
    let mut side: i32 = 0;
    let mut crossings: i32 = 0;
    for id in world.all_items_in_net(node, net, SEGMENT_T) {
        let seg = *world.item(id).as_segment().expect("a segment").seg();
        if seg.a.y.min(seg.b.y) > 0 || seg.a.y.max(seg.b.y) < 0 {
            continue;
        }
        for pt in [seg.a, seg.b] {
            crossings += 1;
            side += if pt.x < via_x { -1 } else { 1 };
        }
    }
    if crossings == 0 || side.abs() != crossings { 0 } else { side.signum() }
}

#[test]
fn walkaround_multidrag_keeps_a_diff_pair_on_one_side_of_a_via() {
    let resolver = MockRuleResolver::diff_pair(NET1, NET2);
    resolver.default_clearance.set(100000);
    let iface = MockIface::new(&resolver);
    let mut world = new_world(&resolver, &iface);
    let via_x = 2000000;
    world.add_raw(
        World::ROOT,
        Item::Via(Via::new(V2::new(via_x, 0), PnsLayerRange::new(F_CU, B_CU), 600000, 300000, VIA_NET, ViaType::Through)),
    );
    let items = two_rails(&mut world, 500000);
    let settings = routing_settings(PnsMode::Walkaround);
    let grab = V2::new(0, 5000000);

    for x in (500000..=3500000).step_by(50000) {
        let mut dragger = MultiDragger::new(World::ROOT);
        assert!(run(&mut world, &settings, |ctx| dragger.start(ctx, grab, &items)));
        assert!(run(&mut world, &settings, |ctx| dragger.drag(ctx, grab + V2::new(x, 0))), "cursor at x = {x}");
        let node = dragger.current_node();
        let first = side_of_via(&world, node, NET1, via_x);
        assert_ne!(first, 0, "cursor at x = {x}");
        assert_eq!(first, side_of_via(&world, node, NET2, via_x), "cursor at x = {x}");
        world.delete_node(node);
    }
}

#[test]
fn multidrag_takes_a_loose_track_end_along_and_keeps_the_pad_end_attached() {
    let pad_end = V2::new(0, 10000000);
    let loose_end = V2::new(500000, 1000000);
    let drag_by = -400000;

    for (mode_name, mode) in [("mark obstacles", PnsMode::MarkObstacles), ("walkaround", PnsMode::Walkaround), ("shove", PnsMode::Shove)] {
        let resolver = MockRuleResolver::default();
        resolver.default_clearance.set(100000);
        let iface = MockIface::new(&resolver);
        let mut world = new_world(&resolver, &iface);

        let mut pad = fixtures::round_pad((0, 0), 500000, NET1);
        pad.set_pos(V2::new(pad_end.x, pad_end.y + 300000));
        world.add_raw(World::ROOT, Item::Solid(pad));

        track(&mut world, (5000000, -5000000), (0, 0), NET1);
        let to_pad = track(&mut world, (0, 0), (pad_end.x, pad_end.y), NET1);
        track(&mut world, (5500000, -5000000), (500000, 0), NET2);
        let stub = track(&mut world, (500000, 0), (loose_end.x, loose_end.y), NET2);

        let mut items = ItemSet::new();
        items.add(to_pad);
        items.add(stub);

        let settings = routing_settings(mode);
        let grab = V2::new(0, 5000000);
        let mut dragger = MultiDragger::new(World::ROOT);
        assert!(run(&mut world, &settings, |ctx| dragger.start(ctx, grab, &items)));
        assert!(run(&mut world, &settings, |ctx| dragger.drag(ctx, grab + V2::new(drag_by / 2, 0))), "{mode_name}");
        assert!(run(&mut world, &settings, |ctx| dragger.drag(ctx, grab + V2::new(drag_by, 0))), "{mode_name}");

        let node = dragger.current_node();
        assert!(world.find_joint(node, loose_end, F_CU, NET2).is_none_or(|j| j.link_list().is_empty()), "{mode_name}: the loose end stayed behind");

        let moved = world.find_joint(node, loose_end + V2::new(drag_by, 0), F_CU, NET2).expect("the moved end");
        assert!(moved.is_trivial_endpoint(&world));
        let line = world.assemble_line(node, moved.link_list()[0]);
        assert_eq!(line.segment_count(), 2, "{mode_name}: the loose end got a jog back");

        let at_pad = world.find_joint(node, pad_end, F_CU, NET1).expect("the pad end");
        assert_eq!(at_pad.link_count(&world, SEGMENT_T), 1, "{mode_name}");
    }
}

fn via_positions(world: &World<'_>, node: NodeId, net: NetHandle) -> Vec<V2> {
    let mut positions: Vec<V2> =
        world.all_items_in_net(node, net, VIA_T).into_iter().map(|id| world.item(id).as_via().expect("via").pos).collect();
    positions.sort_by_key(|p| (p.x, p.y));
    positions
}

fn track_between(world: &World<'_>, node: NodeId, from: V2, to: V2, net: NetHandle) -> Option<usize> {
    let joint = world.find_joint(node, from, F_CU, net)?;
    joint.link_list().iter().filter(|id| world.item(**id).of_kind(SEGMENT_T)).find_map(|id| {
        let line = world.assemble_line(node, *id);
        (line.cpoint(0) == to || line.clast_point() == to).then(|| line.segment_count() as usize)
    })
}

#[test]
fn walkaround_and_shove_drag_several_vias_and_their_fanout_together() {
    let (via_a, via_b, via_c) = (V2::new(0, 0), V2::new(0, 2000000), V2::new(2000000, 0));
    let stub_a = V2::new(-5000000, 0);
    let stub_c = V2::new(2000000, -5000000);
    let delta = V2::new(1000000, 500000);

    for (name, mode) in [("mark obstacles", PnsMode::MarkObstacles), ("walkaround", PnsMode::Walkaround), ("shove", PnsMode::Shove)] {
        let resolver = MockRuleResolver::default();
        let iface = MockIface::new(&resolver);
        let mut world = new_world(&resolver, &iface);
        let mut items = ItemSet::new();
        for (pos, net) in [(via_b, NET), (via_c, OBSTACLE_NET), (via_a, NET)] {
            items.add(world.add_raw(World::ROOT, Item::Via(fixtures::through_via((pos.x, pos.y), net))));
        }
        track(&mut world, (via_a.x, via_a.y), (via_b.x, via_b.y), NET);
        track(&mut world, (via_a.x, via_a.y), (stub_a.x, stub_a.y), NET);
        track(&mut world, (via_c.x, via_c.y), (stub_c.x, stub_c.y), OBSTACLE_NET);

        let settings = routing_settings(mode);
        let mut dragger = Dragger::new(World::ROOT);
        dragger.set_world(World::ROOT);
        dragger.set_mode(DM_ANY);
        assert!(run(&mut world, &settings, |ctx| dragger.start(ctx, via_a, &items)), "{name}");
        assert!(run(&mut world, &settings, |ctx| dragger.drag(ctx, via_a + delta)), "{name}");

        let mut status = false;
        assert!(!dragger.get_force_mark_obstacles_mode(&mut status), "{name}");
        assert!(status, "{name}");

        let node = dragger.current_node();
        assert_eq!(via_positions(&world, node, NET), [via_a + delta, via_b + delta], "{name}");
        assert_eq!(via_positions(&world, node, OBSTACLE_NET), [via_c + delta], "{name}");
        assert!(track_between(&world, node, stub_a, via_a + delta, NET).is_some(), "{name}: the fanout of via A");
        assert!(track_between(&world, node, stub_c, via_c + delta, OBSTACLE_NET).is_some(), "{name}: the fanout of via C");
        assert_eq!(track_between(&world, node, via_a + delta, via_b + delta, NET), Some(1), "{name}: the track between the vias");
        assert_drc_clean(&world, node, &[]);
    }
}

#[test]
fn a_row_of_dragged_vias_lands_on_its_neighbours_without_colliding_with_them() {
    let pitch = V2::new(1500000, 0);

    for (name, mode) in [("mark obstacles", PnsMode::MarkObstacles), ("walkaround", PnsMode::Walkaround), ("shove", PnsMode::Shove)] {
        let resolver = MockRuleResolver::default();
        let iface = MockIface::new(&resolver);
        let mut world = new_world(&resolver, &iface);
        let mut items = ItemSet::new();
        for i in 0..3_i32 {
            let net = NetHandle(i as usize + 1);
            let pos = V2::new(pitch.x * i, 0);
            items.add(world.add_raw(World::ROOT, Item::Via(fixtures::through_via((pos.x, pos.y), net))));
            track(&mut world, (pos.x, pos.y), (pos.x, 5000000), net);
        }

        let settings = routing_settings(mode);
        let mut dragger = Dragger::new(World::ROOT);
        dragger.set_world(World::ROOT);
        dragger.set_mode(DM_ANY);
        assert!(run(&mut world, &settings, |ctx| dragger.start(ctx, V2::ZERO, &items)), "{name}");

        for step in [V2::new(750000, 0), pitch, V2::new(-1500000, 0)] {
            assert!(run(&mut world, &settings, |ctx| dragger.drag(ctx, step)), "{name} {step:?}");
            let mut status = false;
            assert!(!dragger.get_force_mark_obstacles_mode(&mut status), "{name} {step:?}");
            assert!(status, "{name} {step:?}");
            let node = dragger.current_node();
            for i in 0..3_i32 {
                let net = NetHandle(i as usize + 1);
                assert_eq!(via_positions(&world, node, net), [V2::new(pitch.x * i, 0) + step], "{name} {step:?}");
            }
            assert_drc_clean(&world, node, &[]);
        }
    }
}

#[test]
fn a_walk_that_cannot_clear_a_short_obstacle_is_shown_as_a_violation_and_not_committed() {
    let original_line = vec![(-5000000, 0), (0, 0)];
    for via_drag in [true, false] {
        let resolver = MockRuleResolver::default();
        let iface = MockIface::new(&resolver);
        let mut world = new_world(&resolver, &iface);
        let via = world.add_raw(World::ROOT, Item::Via(fixtures::through_via((0, 0), NET)));
        let dragged = track(&mut world, (-5000000, 0), (0, 0), NET);
        track(&mut world, (-2500000, 2500000), (-2500000, 2501000), OBSTACLE_NET);

        let settings = routing_settings(PnsMode::Walkaround);
        let mut dragger = if via_drag {
            start(&mut world, &settings, DM_ANY, V2::ZERO, via)
        } else {
            start(&mut world, &settings, DM_CORNER, V2::ZERO, dragged)
        };
        assert!(run(&mut world, &settings, |ctx| dragger.drag(ctx, V2::new(0, 5000000))));

        let mut status = true;
        assert!(dragger.get_force_mark_obstacles_mode(&mut status), "via drag {via_drag}: the walk cannot clear the obstacle");
        assert!(!status, "via drag {via_drag}: the violation is not a valid drag");
        assert!(!run(&mut world, &settings, |ctx| dragger.fix_route(ctx, false)), "via drag {via_drag}");
        assert_eq!(net_lines(&world, World::ROOT, NET), [original_line.clone()], "via drag {via_drag}");
        assert_eq!(via_positions(&world, World::ROOT, NET), [V2::ZERO], "via drag {via_drag}");
    }
}
