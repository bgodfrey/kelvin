use std::collections::{BTreeMap, BTreeSet};

use crate::geom::shape::Shape;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_circle::ShapeCircle;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::layer::{Lset, PcbLayerId, UNDEFINED_LAYER};
use crate::pcb::length_delay::length_delay_calculation::{
    LengthBoard, LengthDelayCalculation, LengthDelayDomainOpt, LengthDelayLayerOpt, PathOptimisations,
};
use crate::pcb::length_delay::length_delay_calculation_item::{LengthDelayCalculationItem, LengthPad, LengthVia};
use crate::pcb::length_delay::tuning_profiles::{
    DelayProfileTrackPropagationEntry, DelayProfileViaOverrideEntry, ProfileType, TuningProfile,
};
use crate::pcb::pad::PadAttrib;
use crate::pcb::setup::{Stackup, StackupItem, StackupItemType};
use crate::project::project_file::NetClass;
use crate::router::pns_arc::Arc;
use crate::router::pns_item::{BoardItemKind, BoardItemRef, ItemId};
use crate::router::pns_itemset::{ItemSet, SetEntry};
use crate::router::pns_layerset::PnsLayerRange;
use crate::router::pns_node::World;
use crate::router::pns_solid::Solid;
use crate::router::pns_topology::Topology;
use crate::router::pns_topology_dp::TuningBoardItems;
use crate::settings::layer_ids::{B_CU, F_CU};

use super::fixtures::{points, segment, through_via, world, NET};
use super::mocks::{MockIface, MockRuleResolver};

const PCB_F_CU: PcbLayerId = PcbLayerId(F_CU);
const PCB_B_CU: PcbLayerId = PcbLayerId(B_CU);
const PCB_IN1_CU: PcbLayerId = PcbLayerId(4);
const PCB_IN2_CU: PcbLayerId = PcbLayerId(6);

fn parent_of(id: u8, kind: BoardItemKind, layer: i32) -> Option<BoardItemRef> {
    Some(BoardItemRef { uuid: Kiid([id; 16]), kind, layer, net: None, has_solder_mask: false, local_solder_mask_margin: None })
}

fn parent(id: u8, layer: i32) -> Option<BoardItemRef> {
    parent_of(id, BoardItemKind::Pad { npth: false }, layer)
}

fn square(center: V2, half_w: i32, half_h: i32) -> ShapePolySet {
    let mut poly = ShapePolySet::new();
    poly.new_outline();
    for (dx, dy) in [(-half_w, -half_h), (half_w, -half_h), (half_w, half_h), (-half_w, half_h)] {
        poly.append(center + V2::new(dx, dy), 0, -1);
    }
    poly
}

fn length_pad(center: V2, half_w: i32, half_h: i32, layer: PcbLayerId) -> LengthPad {
    LengthPad {
        position: center,
        effective_polygons: BTreeMap::from([(layer, square(center, half_w, half_h))]),
        flashed_layers: Lset::of(&[layer]),
        layer_set: Lset::of(&[layer]),
        attribute: PadAttrib::Smd,
        footprint_layer: layer,
        pad_to_die_length: 0,
        pad_to_die_delay: 0,
    }
}

fn length_via(center: V2, radius: i32) -> LengthVia {
    LengthVia {
        position: center,
        layer: PCB_F_CU,
        start_layer: PCB_F_CU,
        end_layer: PCB_B_CU,
        top_layer: PCB_F_CU,
        bottom_layer: PCB_B_CU,
        flashed_shapes: BTreeMap::from([(PCB_F_CU, ShapeCircle::new(center, radius)), (PCB_B_CU, ShapeCircle::new(center, radius))]),
        unique_layer_widths: vec![2 * radius],
        connected_pad: None,
    }
}

struct PadViaPad {
    s1: ItemId,
    via: ItemId,
    pad_a: ItemId,
    pad_b: ItemId,
}

fn round_solid(center: (i32, i32), radius: i32) -> Solid {
    let c = V2::new(center.0, center.1);
    let mut s = Solid::default();
    s.set_pos(c);
    s.set_shape(Shape::Circle(ShapeCircle::new(c, radius)));
    s.base.layers = PnsLayerRange::single(F_CU);
    s.base.net = NET;
    s
}

fn pad_via_pad(world: &mut World<'_>) -> PadViaPad {
    let mut a = round_solid((0, 0), 500000);
    a.base.set_parent(parent(1, F_CU));
    let pad_a = world.add_solid(World::ROOT, a);

    let s1 = world.add_segment(World::ROOT, segment((0, 0), (3000000, 0), F_CU, NET, 200000), false).unwrap();

    let mut v = through_via((3000000, 0), NET);
    v.base.set_parent(parent_of(2, BoardItemKind::Other, F_CU));
    let via = world.add_via(World::ROOT, v);

    world.add_segment(World::ROOT, segment((3000000, 0), (6000000, 0), B_CU, NET, 200000), false).unwrap();

    let mut b = round_solid((6000000, 0), 500000);
    b.base.layers = PnsLayerRange::single(B_CU);
    b.base.set_parent(parent(3, B_CU));
    let pad_b = world.add_solid(World::ROOT, b);

    PadViaPad { s1, via, pad_a, pad_b }
}

fn board_items() -> TuningBoardItems {
    TuningBoardItems {
        pads: BTreeMap::from([
            (Kiid([1; 16]), length_pad(V2::new(0, 0), 500000, 500000, PCB_F_CU)),
            (Kiid([3; 16]), length_pad(V2::new(6000000, 0), 500000, 500000, PCB_B_CU)),
        ]),
        vias: BTreeMap::from([(Kiid([2; 16]), length_via(V2::new(3000000, 0), 250000))]),
    }
}

fn line_points(world: &World<'_>, path: &ItemSet, idx: usize) -> Vec<(i32, i32)> {
    points(&path.items[idx].get(world).as_line().expect("a line").line)
}

#[test]
fn tuning_path_pad_via_pad_cases() {
    let resolver = MockRuleResolver::default();
    let iface = MockIface::new(&resolver);
    let mut world = world(&resolver);
    let ids = pad_via_pad(&mut world);
    let topo = Topology::new(World::ROOT, Some(&iface));
    let assemble = |items: &TuningBoardItems, start: ItemId| {
        let (mut start_pad, mut end_pad) = (None, None);
        let path = topo.assemble_tuning_path(&world, &iface, items, start, Some(&mut start_pad), Some(&mut end_pad));
        (path, start_pad, end_pad)
    };

    let (path, start_pad, end_pad) = assemble(&TuningBoardItems::default(), ids.s1);
    assert_eq!(path.items.len(), 3, "without board items");
    assert_eq!(line_points(&world, &path, 0), vec![(0, 0), (3000000, 0)]);
    assert!(matches!(path.items[1], SetEntry::Stored(id) if id == ids.via));
    assert_eq!(line_points(&world, &path, 2), vec![(3000000, 0), (6000000, 0)]);
    assert_eq!((start_pad, end_pad), (None, None));

    let (path, start_pad, end_pad) = assemble(&board_items(), ids.s1);
    assert_eq!((start_pad, end_pad), (Some(ids.pad_a), Some(ids.pad_b)), "clips into the pads and the via");
    assert_eq!(path.items.len(), 3);
    assert_eq!(line_points(&world, &path, 0), vec![(0, 0), (500000, 0), (2750000, 0), (3000000, 0)]);
    assert!(matches!(path.items[1], SetEntry::Stored(id) if id == ids.via));
    assert_eq!(line_points(&world, &path, 2), vec![(3000000, 0), (3250000, 0), (5500000, 0), (6000000, 0)]);

    let (path, start_pad, end_pad) = assemble(&board_items(), ids.via);
    assert_eq!(BTreeSet::from([start_pad, end_pad]), BTreeSet::from([Some(ids.pad_a), Some(ids.pad_b)]), "starts from the via");
    assert_eq!(path.items.len(), 3);
}

#[test]
fn topology_assemble_tuning_path_from_a_fanout_via_starts_with_the_arc() {
    let resolver = MockRuleResolver::default();
    let iface = MockIface::new(&resolver);
    let mut world = world(&resolver);
    let first = world.add_segment(World::ROOT, segment((0, 0), (3000000, 0), F_CU, NET, 200000), false).unwrap();
    let via = world.add_via(World::ROOT, through_via((3000000, 0), NET));
    let mut arc = Arc::new(ShapeArc::new(V2::new(5000000, 0), V2::new(4000000, 1000000), V2::new(3000000, 0), 200000), NET);
    arc.base.layers = PnsLayerRange::single(F_CU);
    let arc = world.add_arc(World::ROOT, arc, false).unwrap();
    world.add_segment(World::ROOT, segment((3000000, 0), (3000000, -2000000), B_CU, NET, 200000), false).unwrap();

    let topo = Topology::new(World::ROOT, Some(&iface));
    let path = topo.assemble_tuning_path(&world, &iface, &TuningBoardItems::default(), via, None, None);

    let line = path.items[0].get(&world).as_line().expect("a line");
    assert_eq!(line.links, vec![arc]);
    assert!(first < arc);
}

fn four_layer_board() -> LengthBoard {
    let copper = |layer: PcbLayerId| {
        let mut item = StackupItem::new(StackupItemType::Copper);
        item.layer = layer;
        item
    };
    let dielectric = |thickness: i32, id: i32| {
        let mut item = StackupItem::new(StackupItemType::Dielectric);
        item.sublayers[0].thickness = thickness;
        item.dielectric_layer_id = id;
        item
    };
    let stackup = Stackup {
        items: vec![
            copper(PCB_F_CU),
            dielectric(200000, 1),
            copper(PCB_IN1_CU),
            dielectric(1000000, 2),
            copper(PCB_IN2_CU),
            dielectric(200000, 3),
            copper(PCB_B_CU),
        ],
        ..Stackup::default()
    };
    LengthBoard {
        use_height_for_length_calcs: true,
        has_stackup: true,
        stackup,
        enabled_layers: Lset::all_cu_mask(4),
        copper_layer_count: 4,
        board_thickness: 1600000,
    }
}

fn track_entry(layer: PcbLayerId, delay: i32) -> DelayProfileTrackPropagationEntry {
    DelayProfileTrackPropagationEntry { signal_layer: layer, delay, enable_time_domain_tuning: true, ..DelayProfileTrackPropagationEntry::default() }
}

fn profile(via_overrides: Vec<DelayProfileViaOverrideEntry>) -> TuningProfile {
    let entries = vec![track_entry(PCB_F_CU, 6000), track_entry(PCB_IN2_CU, 7000)];
    TuningProfile {
        profile_name: "fast".into(),
        type_: ProfileType::Single,
        target_impedance: 50.0,
        enable_time_domain_tuning: true,
        track_propagation_entries_map: entries.iter().map(|e| (e.signal_layer, *e)).collect(),
        track_propagation_entries: entries,
        via_propagation_delay: 8000,
        via_overrides,
    }
}

fn chain(a: (i32, i32), b: (i32, i32)) -> ShapeLineChain {
    ShapeLineChain::from_points(&[V2::new(a.0, a.1), V2::new(b.0, b.1)], false)
}

fn pad_via_pad_items<'a>(
    pad_a: &'a LengthPad,
    via: &'a LengthVia,
    pad_b: &'a LengthPad,
    net_class: &'a NetClass,
) -> Vec<LengthDelayCalculationItem<'a>> {
    let mut items = vec![LengthDelayCalculationItem::default(); 5];
    items[0].set_pad(pad_a);
    items[1].set_line(chain((0, 0), (5000000, 0)));
    items[1].set_layers(PCB_F_CU, UNDEFINED_LAYER);
    items[2].set_via(via);
    items[2].calculate_via_layers(Lset::all_cu_mask(4), |layer| layer == PCB_F_CU || layer == PCB_IN2_CU);
    items[3].set_line(chain((5000000, 0), (8000000, 0)));
    items[3].set_layers(PCB_IN2_CU, UNDEFINED_LAYER);
    items[4].set_pad(pad_b);
    for item in &mut items {
        item.set_effective_net_class(Some(net_class));
    }
    items
}

#[test]
fn length_delay_four_layer_stackup_heights() {
    let calc = LengthDelayCalculation::new(four_layer_board());
    assert_eq!(calc.stackup_height(PCB_F_CU, PCB_B_CU), 1540000);
    assert_eq!(calc.stackup_height(PCB_F_CU, PCB_IN1_CU), 252500);
    assert_eq!(calc.stackup_height(PCB_IN1_CU, PCB_IN2_CU), 1035000);
    assert_eq!(calc.stackup_height(PCB_B_CU, PCB_IN2_CU), 252500);
    assert_eq!(calc.stackup_height(PCB_F_CU, PCB_IN2_CU), 1287500);
    assert_eq!(calc.stackup_height(PCB_IN2_CU, PCB_IN2_CU), 0);
}

#[test]
fn length_delay_pad_via_pad_on_four_layers() {
    let mut pad_a = length_pad(V2::new(0, 0), 500000, 500000, PCB_F_CU);
    pad_a.pad_to_die_length = 100000;
    pad_a.pad_to_die_delay = 50;
    let pad_b = length_pad(V2::new(8000000, 0), 500000, 500000, PCB_IN2_CU);
    let via = length_via(V2::new(5000000, 0), 250000);
    let net_class = NetClass { name: "HS".into(), tuning_profile: Some("fast".into()), ..NetClass::default() };

    let mut calc = LengthDelayCalculation::new(four_layer_board());
    calc.synchronize_tuning_profile_properties(&[profile(Vec::new())]);

    let mut items = pad_via_pad_items(&pad_a, &via, &pad_b, &net_class);
    assert_eq!(items[2].get_layers(), (PCB_F_CU, PCB_IN2_CU));

    let stats = calc.calculate_length_details(
        &mut items,
        PathOptimisations::default(),
        Some(&pad_a),
        Some(&pad_b),
        LengthDelayLayerOpt::WithLayerDetail,
        LengthDelayDomainOpt::WithDelayDetail,
    );
    assert_eq!(stats.track_length, 8000000);
    assert_eq!(stats.via_length, 1287500);
    assert_eq!(stats.pad_to_die_length, 100000);
    assert_eq!((stats.num_pads, stats.num_vias), (2, 1));
    assert_eq!(stats.total_length(), 9387500);
    assert_eq!(stats.layer_lengths, Some(BTreeMap::from([(PCB_F_CU, 5000000), (PCB_IN2_CU, 3000000)])));

    assert_eq!(stats.track_delay, 30000 + 21000);
    assert_eq!(stats.via_delay, 10300);
    assert_eq!(stats.pad_to_die_delay, 50);
    assert_eq!(stats.total_delay(), 61350);
    assert_eq!(stats.layer_delays, Some(BTreeMap::from([(PCB_F_CU, 30000), (PCB_IN2_CU, 21000)])));

    let mut items = pad_via_pad_items(&pad_a, &via, &pad_b, &net_class);
    assert_eq!(calc.calculate_length(&mut items, PathOptimisations::default(), None, None), 9387500);
    let mut items = pad_via_pad_items(&pad_a, &via, &pad_b, &net_class);
    assert_eq!(calc.calculate_delay(&mut items, PathOptimisations::default(), None, None), 61350);
}

#[test]
fn length_delay_via_override_and_flat_board() {
    let pad_a = length_pad(V2::new(0, 0), 500000, 500000, PCB_F_CU);
    let pad_b = length_pad(V2::new(8000000, 0), 500000, 500000, PCB_IN2_CU);
    let via = length_via(V2::new(5000000, 0), 250000);
    let net_class = NetClass { name: "HS".into(), tuning_profile: Some("fast".into()), ..NetClass::default() };

    let mut calc = LengthDelayCalculation::new(four_layer_board());
    calc.synchronize_tuning_profile_properties(&[profile(vec![DelayProfileViaOverrideEntry {
        signal_layer_from: PCB_F_CU,
        signal_layer_to: PCB_IN2_CU,
        via_layer_from: PCB_F_CU,
        via_layer_to: PCB_B_CU,
        delay: 4242,
    }])]);
    let mut items = pad_via_pad_items(&pad_a, &via, &pad_b, &net_class);
    assert_eq!(calc.calculate_delay(&mut items, PathOptimisations::default(), None, None), 30000 + 21000 + 4242);

    calc.board.use_height_for_length_calcs = false;
    let mut items = pad_via_pad_items(&pad_a, &via, &pad_b, &net_class);
    assert_eq!(calc.calculate_length(&mut items, PathOptimisations::default(), None, None), 8000000);
    let mut items = pad_via_pad_items(&pad_a, &via, &pad_b, &net_class);
    assert_eq!(calc.calculate_delay(&mut items, PathOptimisations::default(), None, None), 51000);
}

#[test]
fn length_delay_length_for_delay() {
    let net_class = NetClass { name: "HS".into(), tuning_profile: Some("fast".into()), ..NetClass::default() };
    let mut calc = LengthDelayCalculation::new(four_layer_board());
    calc.synchronize_tuning_profile_properties(&[profile(Vec::new())]);

    let ctx = crate::pcb::length_delay::tuning_profile_parameters_user_defined::TuningProfileGeometryContext {
        net_class: Some(&net_class),
        layer: PCB_IN2_CU,
        ..Default::default()
    };
    assert!(calc.can_calculate_length_for_delay(&ctx));
    assert_eq!(calc.calculate_length_for_delay(21000, &ctx), 3000000);
    assert_eq!(calc.calculate_propagation_delay_for_shape_line_chain(&chain((0, 0), (3000000, 0)), &ctx), 21000);

    let ctx = crate::pcb::length_delay::tuning_profile_parameters_user_defined::TuningProfileGeometryContext {
        layer: PCB_IN1_CU,
        ..ctx
    };
    assert!(!calc.can_calculate_length_for_delay(&ctx));
    assert_eq!(calc.calculate_length_for_delay(21000, &ctx), 0);
}
