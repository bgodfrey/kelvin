// Port of KiCad 10.0.8 qa/tests/pcbnew/test_pns_basics.cpp.

use std::collections::BTreeSet;

use crate::geom::box2::Box2I;
use crate::geom::eda_angle::EdaAngle;
use crate::geom::seg::Seg;
use crate::geom::shape::Shape;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_circle::ShapeCircle;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::V2;
use crate::pcb::board::Board;
use crate::project::project_file::ProjectFile;
use crate::router::pns_algo_base::AlgoCtx;
use crate::router::pns_arc::Arc;
use crate::router::pns_dragger::Dragger;
use crate::router::pns_item::{Item, ItemId, ItemKey, ItemRef, NetHandle, VIA_T};
use crate::router::pns_itemset::ItemSet;
use crate::router::pns_kicad_iface::{BoardRules, KicadIface};
use crate::router::pns_layerset::PnsLayerRange;
use crate::router::pns_line::Line;
use crate::router::pns_node::{CollisionSearchOptions, Obstacle, World};
use crate::router::pns_router::{Router, RouterMode, DM_ARC};
use crate::router::pns_routing_settings::RoutingSettings;
use crate::router::pns_segment::Segment;
use crate::router::pns_sizes_settings::SizesSettings;
use crate::router::pns_solid::Solid;
use crate::router::pns_topology::Topology;
use crate::router::pns_via::{PadDrillPostMachiningMode, StackMode, Via, ViaType};
use crate::settings::layer_ids::{B_CU, F_CU, IN1_CU, IN2_CU};

use super::mocks::{MockIface, MockRuleResolver};

fn new_world<'r>(resolver: &'r MockRuleResolver, iface: &'r MockIface<'r>) -> World<'r> {
    let mut world = World::new();
    world.set_max_clearance(World::ROOT, 10000000);
    world.set_rule_resolver(resolver);
    world.set_iface(iface);
    world
}

fn query_colliding(world: &World<'_>, id: ItemId) -> (BTreeSet<Obstacle>, i32) {
    let mut obstacles = BTreeSet::new();
    let count = world.query_colliding(World::ROOT, world.item(id), &mut obstacles, &CollisionSearchOptions::default());
    (obstacles, count)
}

fn make_via(pos: V2, net: NetHandle) -> Item {
    let mut v = Via::new(pos, PnsLayerRange::new(F_CU, B_CU), 50000, 10000, NetHandle::NULL, ViaType::Through);
    v.base.net = net;
    Item::Via(v)
}

fn make_solid(center: V2, radius: i32, net: NetHandle, free_pad: bool) -> Item {
    let mut s = Solid::default();
    s.set_shape(Shape::Circle(ShapeCircle::new(center, radius)));
    s.set_pos(center);
    s.base.layers = PnsLayerRange::single(F_CU);
    s.base.net = net;
    s.base.is_free_pad = free_pad;
    Item::Solid(s)
}

fn make_pad(pos: V2, net: NetHandle, free_pad: bool) -> Item {
    make_solid(pos, 250000, net, free_pad)
}

fn hole_key(id: ItemId) -> ItemKey {
    ItemKey::Stored(ItemId(id.0 + 1))
}

#[test]
fn field_via_clearances_distinguish_both_holes_and_expire_after_each_query() {
    let resolver = MockRuleResolver::default();
    let iface = MockIface::new(&resolver);
    let mut world = new_world(&resolver, &iface);
    let id = world.add_raw(World::ROOT, make_via(V2::new(0, 0), NetHandle(1)));
    let opts = CollisionSearchOptions::default();
    let query = |world: &World<'_>, x| {
        let via = Via::new(V2::new(x, 0), PnsLayerRange::new(F_CU, B_CU), 50_000, 10_000, NetHandle(2), ViaType::Through);
        let mut reference = BTreeSet::new();
        world.query_colliding(World::ROOT, ItemRef::from(&via), &mut reference, &opts);
        let mut actual = BTreeSet::new();
        world.query_field_via(&via, &mut actual, &opts);
        let rows = |set: BTreeSet<Obstacle>| set.into_iter().map(|o| (o.head, o.item, o.clearance)).collect::<Vec<_>>();
        let rows_found = rows(actual);
        assert_eq!(rows_found, rows(reference));
        rows_found
    };
    let hits = query(&world, 100_000);
    assert_eq!(hits.len(), 4);
    assert!(hits.contains(&(ItemKey::Head, ItemKey::Stored(id), 200_000)));
    assert!(hits.contains(&(ItemKey::HeadHole, hole_key(id), 220_000)));
    assert!(query(&world, 300_000).is_empty());
    resolver.default_hole2copper.set(400_000);
    assert_eq!(query(&world, 300_000).len(), 2);
    world.add_raw(World::ROOT, make_via(V2::new(310_000, 0), NetHandle(3)));
    assert_eq!(query(&world, 300_000).len(), 6);
}

#[test]
fn pns_hole_collisions() {
    let resolver = MockRuleResolver::default();
    let iface = MockIface::new(&resolver);
    let mut world = new_world(&resolver, &iface);

    let v1 = world.add_raw(World::ROOT, make_via(V2::new(0, 1000000), NetHandle(1)));
    let v2 = world.add_raw(World::ROOT, make_via(V2::new(0, 2000000), NetHandle(2)));

    let (obstacles, count) = query_colliding(&world, v1);
    assert_eq!(obstacles.len(), 0);
    assert_eq!(count, 0);

    resolver.default_clearance.set(1000000);
    let (obstacles, _) = query_colliding(&world, v1);
    assert_eq!(obstacles.len(), 1);
    let first = obstacles.first().unwrap();
    assert_eq!(first.head, ItemKey::Stored(v1));
    assert_eq!(first.item, ItemKey::Stored(v2));
    assert_eq!(first.clearance, resolver.default_clearance.get());

    resolver.default_clearance.set(200000);
    resolver.default_hole2hole.set(1000000);
    let (obstacles, _) = query_colliding(&world, v1);
    assert_eq!(obstacles.len(), 1);
    let first = obstacles.first().unwrap();
    assert_eq!(first.head, hole_key(v1));
    assert_eq!(first.item, hole_key(v2));
    assert_eq!(first.clearance, resolver.default_hole2hole.get());

    resolver.default_hole2hole.set(220000);
    resolver.default_hole2copper.set(1000000);
    let (obstacles, _) = query_colliding(&world, v1);
    assert_eq!(obstacles.len(), 2);
    let first = obstacles.first().unwrap();
    assert!(
        (first.head == ItemKey::Stored(v1) && first.item == hole_key(v2))
            || (first.head == hole_key(v1) && first.item == ItemKey::Stored(v2))
    );
    assert_eq!(first.clearance, resolver.default_hole2copper.get());
}

#[test]
fn pns_via_backdrill_retention() {
    let mut via = Via::new(V2::new(1000, 2000), PnsLayerRange::new(F_CU, B_CU), 40000, 20000, NetHandle::NULL, ViaType::Through);
    via.set_hole_layers(PnsLayerRange::new(F_CU, IN2_CU));
    via.primary_post_machining = Some(PadDrillPostMachiningMode::Countersink);
    via.secondary_drill = Some(12000);
    via.secondary_hole_layers = Some(PnsLayerRange::new(F_CU, IN1_CU));
    via.secondary_post_machining = Some(PadDrillPostMachiningMode::NotPostMachined);

    let via_copy = via.clone();
    let via_clone = via.clone_item();

    for candidate in [&via_copy, &via_clone] {
        assert_eq!(candidate.hole_layers.start(), via.hole_layers.start());
        assert_eq!(candidate.hole_layers.end(), via.hole_layers.end());
        assert_eq!(candidate.primary_post_machining, Some(PadDrillPostMachiningMode::Countersink));
        assert_eq!(candidate.secondary_drill, via.secondary_drill);
        assert!(candidate.secondary_drill.is_some());
        let layers = candidate.secondary_hole_layers.expect("secondary hole layers kept");
        assert_eq!(layers.start(), via.secondary_hole_layers.unwrap().start());
        assert_eq!(layers.end(), via.secondary_hole_layers.unwrap().end());
        assert!(candidate.secondary_post_machining.is_some());
        assert_eq!(candidate.secondary_post_machining, via.secondary_post_machining);
    }
}

#[test]
fn pns_layer_range_swap_behavior() {
    let inner_layers_range_2_layer = PnsLayerRange::new(1, 0);
    assert_eq!(inner_layers_range_2_layer.start(), 0);
    assert_eq!(inner_layers_range_2_layer.end(), 1);
    assert!(inner_layers_range_2_layer.overlaps_layer(0));
    assert!(inner_layers_range_2_layer.overlaps_layer(1));

    let inner_layers_range_4_layer = PnsLayerRange::new(1, 2);
    assert_eq!(inner_layers_range_4_layer.start(), 1);
    assert_eq!(inner_layers_range_4_layer.end(), 2);
    assert!(!inner_layers_range_4_layer.overlaps_layer(0));
    assert!(inner_layers_range_4_layer.overlaps_layer(1));
    assert!(inner_layers_range_4_layer.overlaps_layer(2));
    assert!(!inner_layers_range_4_layer.overlaps_layer(3));
}

#[test]
fn pns_inherit_track_width_cursor_proximity() {
    let board = Board::default();
    let project = ProjectFile::parse(r#"{"net_settings": {"classes": [{"name": "Default"}]}}"#).unwrap();
    let rules = BoardRules::new(&board, Some(&project), None);
    let kicad_iface = KicadIface::new(&board, &rules, Some(&project), true).unwrap();
    let resolver = MockRuleResolver::default();
    let iface = MockIface::new(&resolver);
    let mut world = new_world(&resolver, &iface);

    let pad_pos = V2::new(0, 0);
    let net = NetHandle(1);

    let mut pad = Solid::default();
    pad.set_shape(Shape::Circle(ShapeCircle::new(pad_pos, 500000)));
    pad.set_pos(pad_pos);
    pad.base.layers = PnsLayerRange::single(F_CU);
    pad.base.net = net;
    let pad = world.add_raw(World::ROOT, Item::Solid(pad));

    let narrow_width = 250000;
    let mut narrow_seg = Segment::new(Seg::new(pad_pos, V2::new(5000000, 0)), net);
    narrow_seg.set_width(narrow_width);
    narrow_seg.base.layers = PnsLayerRange::single(F_CU);
    world.add_raw(World::ROOT, Item::Segment(narrow_seg));

    let wide_width = 500000;
    let mut wide_seg = Segment::new(Seg::new(pad_pos, V2::new(0, -5000000)), net);
    wide_seg.set_width(wide_width);
    wide_seg.base.layers = PnsLayerRange::single(F_CU);
    world.add_raw(World::ROOT, Item::Segment(wide_seg));

    let test_inherit_track_width = |start_position: V2| {
        let item = world.item(pad);
        kicad_iface.set_start_layer_from_pns(item.layer());
        kicad_iface.inherit_track_width(&world, item, start_position)
    };

    assert_eq!(test_inherit_track_width(V2::ZERO), Some(narrow_width));
    assert_eq!(test_inherit_track_width(V2::new(2000000, 0)), Some(narrow_width));
    assert_eq!(test_inherit_track_width(V2::new(0, -2000000)), Some(wide_width));
    assert_eq!(test_inherit_track_width(V2::new(100000, 50000)), Some(narrow_width));
    assert_eq!(test_inherit_track_width(V2::new(50000, -100000)), Some(wide_width));
}

#[test]
fn pns_collide_simple_null_shape_guard() {
    let resolver = MockRuleResolver::default();
    let iface = MockIface::new(&resolver);
    let mut world = new_world(&resolver, &iface);

    let solid1 = world.add_raw(World::ROOT, make_solid(V2::new(0, 0), 500000, NetHandle(1), false));
    world.add_raw(World::ROOT, make_solid(V2::new(100000, 0), 500000, NetHandle(2), false));

    let (_, count) = query_colliding(&world, solid1);
    assert!(count > 0);

    let mut null_shape_solid = Solid::default();
    null_shape_solid.set_pos(V2::new(0, 0));
    null_shape_solid.base.layers = PnsLayerRange::single(F_CU);
    null_shape_solid.base.net = NetHandle(2);

    let collided = world.item(solid1).collide(ItemRef::from(&null_shape_solid), &world, World::ROOT, F_CU);
    assert!(!collided);
}

fn quarter_arc_line() -> Line {
    let arc = ShapeArc::from_center(V2::new(0, 0), V2::new(1000000, 0), EdaAngle::degrees(90.0), 250000);
    let mut chain = ShapeLineChain::new();
    chain.set_width(250000);
    chain.append_arc(&arc);

    let mut line = Line::default();
    line.set_width(250000);
    line.line = chain;
    line
}

#[test]
fn pns_line_drag_arc_collapse() {
    let mut line = quarter_arc_line();
    assert_eq!(line.line.arc_count(), 1);

    let apex_idx = line.line.point_count() / 2;
    line.drag_arc(V2::new(999950, 999950), apex_idx);

    assert_eq!(line.line.arc_count(), 0);
}

fn query_finish_anchor(world: &mut World<'_>, track: &Line) -> ItemId {
    let topo = Topology::new(World::ROOT, None);
    let (_point, _layers, item) =
        topo.nearest_unconnected_anchor_point(world, track).expect("an anchor point is found");
    item
}

fn finish_track(net: NetHandle) -> Line {
    let mut track = Line::default();
    track.base.layers = PnsLayerRange::single(F_CU);
    track.base.net = net;
    track.set_width(250000);
    track
}

#[test]
fn pns_finish_anchor_no_dangling_branch_item() {
    let resolver = MockRuleResolver::netcode();
    let mut world = World::new();
    world.set_max_clearance(World::ROOT, 10000000);
    world.set_rule_resolver(&resolver);

    let net = NetHandle(1);

    let mut target = Segment::new(Seg::new(V2::new(10000000, 10000000), V2::new(12000000, 10000000)), net);
    target.set_width(250000);
    target.base.layers = PnsLayerRange::single(F_CU);
    let target = world.add_raw(World::ROOT, Item::Segment(target));

    let mut track = finish_track(net);
    track.line.append(V2::new(0, 0), false);
    track.line.append(V2::new(2000000, 0), false);
    track.line.append(V2::new(2000000, 2000000), false);
    track.line.append(V2::new(0, 2000000), false);
    track.line.append(V2::new(0, 0), false);

    assert_eq!(query_finish_anchor(&mut world, &track), target);
}

#[test]
fn pns_finish_anchor_crosses_arc_in_connectivity() {
    let resolver = MockRuleResolver::netcode();
    let mut world = World::new();
    world.set_max_clearance(World::ROOT, 10000000);
    world.set_rule_resolver(&resolver);

    let net = NetHandle(1);

    let mut target = Segment::new(Seg::new(V2::new(7000000, 0), V2::new(8000000, 0)), net);
    target.set_width(250000);
    target.base.layers = PnsLayerRange::single(F_CU);
    let target = world.add_raw(World::ROOT, Item::Segment(target));

    let mut track = finish_track(net);
    track.line.append(V2::new(0, 0), false);
    track.line.append(V2::new(1000000, 0), false);
    track.line.append_arc(&ShapeArc::new(V2::new(1000000, 0), V2::new(1500000, 500000), V2::new(2000000, 0), 0));
    track.line.append(V2::new(3000000, 0), false);

    assert_eq!(query_finish_anchor(&mut world, &track), target);
}

fn obstacles_of_via(first: Item, via: Item, set_rules: impl Fn(&MockRuleResolver)) -> Vec<i32> {
    let resolver = MockRuleResolver::default();
    let iface = MockIface::new(&resolver);
    let mut world = new_world(&resolver, &iface);
    world.add_raw(World::ROOT, first);
    let via = world.add_raw(World::ROOT, via);
    set_rules(&resolver);
    query_colliding(&world, via).0.iter().map(|obstacle| obstacle.clearance).collect()
}

#[test]
fn pns_collision_physical_rule_cases() {
    let (net, other) = (NetHandle(1), NetHandle(2));
    let via_at = |y: i32, net: NetHandle| make_via(V2::new(0, y), net);
    let pad = |free_pad: bool| make_pad(V2::new(0, 0), net, free_pad);

    let found = obstacles_of_via(via_at(0, net), via_at(100000, net), |rules| {
        rules.has_user_physical_rules.set(false);
        rules.default_clearance.set(1000000);
    });
    assert!(found.is_empty(), "same net, no physical rules, fast path");

    let found = obstacles_of_via(via_at(0, net), via_at(100000, net), |rules| {
        rules.has_user_physical_rules.set(true);
        rules.default_physical_clearance.set(1000000);
    });
    assert_eq!(found.first(), Some(&1000000), "same net with a physical rule");

    let found = obstacles_of_via(pad(true), via_at(100000, other), |rules| {
        rules.has_user_physical_rules.set(false);
        rules.default_clearance.set(1000000);
    });
    assert!(found.is_empty(), "free pad, no physical rules, fast path");

    let found = obstacles_of_via(pad(true), via_at(100000, other), |rules| {
        rules.has_user_physical_rules.set(true);
        rules.default_physical_clearance.set(0);
        rules.default_clearance.set(1000000);
    });
    assert!(found.is_empty(), "free pad, safety net");

    let found = obstacles_of_via(pad(true), via_at(100000, other), |rules| {
        rules.has_user_physical_rules.set(true);
        rules.default_physical_clearance.set(1000000);
    });
    assert!(!found.is_empty(), "free pad, physical rule enforced");

    let found = obstacles_of_via(pad(false), via_at(100000, net), |rules| {
        rules.has_user_physical_rules.set(true);
        rules.default_physical_hole_clearance.set(1000000);
    });
    assert!(!found.is_empty(), "same net, physical hole clearance");

    let found = obstacles_of_via(via_at(0, net), via_at(30000, net), |rules| {
        rules.has_user_physical_rules.set(true);
        rules.default_physical_clearance.set(0);
    });
    assert!(found.is_empty(), "same net, safety net on overlap");

    let found = obstacles_of_via(pad(false), via_at(100000, net), |rules| {
        rules.has_user_physical_rules.set(true);
        rules.default_physical_clearance.set(100000);
        rules.default_physical_hole_clearance.set(2000000);
    });
    assert_eq!(found.iter().max(), Some(&2000000), "the larger physical constraint wins");
}

#[test]
fn pns_diff_pair_via_gap_copper_to_hole_clearance() {
    let mut sizes = SizesSettings::default();
    sizes.via_diameter = 600000;
    sizes.via_drill = 300000;
    sizes.diff_pair_via_gap_same_as_trace_gap = false;
    assert_eq!(sizes.diff_pair_copper_to_hole, 0);

    sizes.diff_pair_via_gap = 200000;
    sizes.diff_pair_hole_to_hole = 500000;
    sizes.diff_pair_copper_to_hole = 400000;
    assert_eq!(sizes.diff_pair_copper_to_hole, 400000);
    assert_eq!(sizes.effective_diff_pair_via_gap(), 250000);

    sizes.diff_pair_hole_to_hole = 900000;
    assert_eq!(sizes.effective_diff_pair_via_gap(), 600000);

    sizes.diff_pair_hole_to_hole = 0;
    sizes.diff_pair_copper_to_hole = 0;
    assert_eq!(sizes.effective_diff_pair_via_gap(), 200000);
}

#[test]
fn pns_drag_arc_rejects_near_180() {
    let settings = RoutingSettings::default();
    let net = NetHandle(1);

    let make_arc = |angle: f64| {
        let sa = ShapeArc::from_center(V2::new(0, 0), V2::new(1000000, 0), EdaAngle::degrees(angle), 250000);
        let mut a = Arc::new(sa, net);
        a.base.layers = PnsLayerRange::single(F_CU);
        a
    };

    for (angle, accepted) in [(90.0, true), (270.0, false), (-270.0, false)] {
        let resolver = MockRuleResolver::default();
        let iface = MockIface::new(&resolver);
        let mut world = new_world(&resolver, &iface);

        let arc = world.add_raw(World::ROOT, Item::Arc(make_arc(angle)));

        let mut dragger = Dragger::new(World::ROOT);
        dragger.set_world(World::ROOT);
        dragger.set_mode(DM_ARC);

        let mut items = ItemSet::new();
        items.add(arc);

        let mut failure_reason = String::new();
        let anchor = world.item(arc).anchor(0);
        let mut ctx = AlgoCtx {
            world: &mut world,
            settings: &settings,
            visible_view_area: Box2I::default(),
            failure_reason: &mut failure_reason,
        };

        assert_eq!(dragger.start(&mut ctx, anchor, &items), accepted);
        assert_eq!(failure_reason.is_empty(), accepted);

        world.kill_children(World::ROOT);
    }
}

#[test]
fn pns_mark_violations_keeps_padstack_via_shape() {
    let resolver = MockRuleResolver::default();
    let mut iface = MockIface::new(&resolver);

    let mut via = Via::new(V2::new(0, 0), PnsLayerRange::new(0, 5), 400000, 100000, NetHandle(1), ViaType::Through);
    via.set_stack_mode(StackMode::FrontInnerBack);
    via.set_diameter(0, 400000);
    via.set_diameter(1, 450000);
    via.set_diameter(5, 400000);
    iface.sync_items.push(Item::Via(via));

    let mut router = Router::new(&iface);
    router.load_settings(RoutingSettings::default());
    router.set_mode(RouterMode::RouteSingle);

    let mut sizes = SizesSettings::default();
    sizes.track_width = 200000;
    sizes.board_min_track_width = 100000;
    router.update_sizes(&sizes);

    router.sync_world();

    assert!(!router.start_routing(V2::new(300000, 0), None, 2));

    let displayed = iface.displayed.borrow();
    let vias: Vec<&(i32, bool)> = displayed.iter().filter(|(kind, _)| *kind == VIA_T).collect();
    assert!(!vias.is_empty(), "Via was not highlighted as a violation");
    assert!(vias.iter().all(|(_, has_shape)| *has_shape), "Highlighted front/inner/back via has no resolvable shape");
}

#[test]
fn temporary_clearance_follows_start_x_in_both_query_orders() {
    use crate::core::design::RulesText;
    use crate::router::pns_kicad_iface::{PcbnewRuleResolver, net_handle};
    use crate::router::pns_node::RuleResolver;

    let mut board = Board::default();
    board.nets.extend(["A".to_string(), "B".to_string()]);
    let text = r#"(version 1)
(rule "base" (constraint clearance (min 0.4mm)))
(rule "wide" (condition "A.Start_X == 1mm") (constraint clearance (min 0.9mm)))
"#;
    let rules = BoardRules::new(&board, None, Some(&RulesText { text: Some(text.into()), name: "position.kicad_dru".into() }));
    let track = |net, x| {
        let mut segment = Segment::new(Seg::new(V2::new(x, 0), V2::new(x, 1_000_000)), net_handle(net));
        segment.base.set_layer(0);
        segment.set_width(200_000);
        segment
    };
    let fixed = track(2, 9_000_000);
    let ask = |resolver: &PcbnewRuleResolver<'_>, x| {
        let moving = track(1, x);
        resolver.clearance(ItemRef::from(&moving), Some(ItemRef::from(&fixed)), false)
    };
    for (x, expected) in [(2_000_000, 400_000), (1_000_000, 900_000)] {
        assert_eq!(ask(&PcbnewRuleResolver::new(&rules, &board), x), expected);
    }
    for (a, b) in [(2_000_000, 1_000_000), (1_000_000, 2_000_000)] {
        let resolver = PcbnewRuleResolver::new(&rules, &board);
        for x in [a, b, a] {
            assert_eq!(ask(&resolver, x), if x == 1_000_000 { 900_000 } else { 400_000 }, "start x = {x}");
        }
    }
}
