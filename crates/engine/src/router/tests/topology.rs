use std::collections::BTreeSet;

use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::V2;
use crate::router::pns_item::{Item, NetHandle, ANY_T, SEGMENT_T};
use crate::router::pns_itemset::SetEntry;
use crate::router::pns_node::World;
use crate::router::pns_topology::Topology;
use crate::settings::layer_ids::{B_CU, F_CU};

use super::fixtures::{line, points, segment, through_via, world, NET};
use super::mocks::MockRuleResolver;

const W: i32 = 100000;

fn y_tree(world: &mut World<'_>) {
    for (a, b) in [((0, 0), (1000000, 0)), ((1000000, 0), (2000000, 0)), ((1000000, 0), (1000000, 1000000))] {
        world.add_segment(World::ROOT, segment(a, b, F_CU, NET, W), false).unwrap();
    }
}

#[test]
fn topology_connected_joints_walks_every_branch() {
    let resolver = MockRuleResolver::default();
    let mut world = world(&resolver);
    y_tree(&mut world);
    world.add_segment(World::ROOT, segment((5000000, 5000000), (6000000, 5000000), F_CU, NET, W), false).unwrap();

    let topo = Topology::new(World::ROOT, None);
    let start = world.find_joint(World::ROOT, V2::new(0, 0), F_CU, NET).unwrap();
    let joints = topo.connected_joints(&world, start);

    let positions: BTreeSet<(i32, i32)> = joints.values().map(|j| (j.pos().x, j.pos().y)).collect();
    assert_eq!(positions, BTreeSet::from([(0, 0), (1000000, 0), (2000000, 0), (1000000, 1000000)]));
}

#[test]
fn topology_nearest_unconnected_item_by_anchor_distance() {
    let resolver = MockRuleResolver::default();
    let mut world = world(&resolver);
    y_tree(&mut world);
    let far = world.add_segment(World::ROOT, segment((5000000, 5000000), (6000000, 5000000), F_CU, NET, W), false).unwrap();
    let via = world.add_via(World::ROOT, through_via((3000000, 0), NET));

    let topo = Topology::new(World::ROOT, None);
    let start = world.find_joint(World::ROOT, V2::new(0, 0), F_CU, NET).unwrap();

    assert_eq!(topo.nearest_unconnected_item(&world, start, ANY_T), Some((via, 0)));
    assert_eq!(topo.nearest_unconnected_item(&world, start, SEGMENT_T), Some((far, 0)));
}

#[test]
fn topology_simplify_line_merges_collinear_segments() {
    let resolver = MockRuleResolver::default();
    let mut world = world(&resolver);
    let s0 = world.add_segment(World::ROOT, segment((0, 0), (1000000, 0), F_CU, NET, W), false).unwrap();
    world.add_segment(World::ROOT, segment((1000000, 0), (2000000, 0), F_CU, NET, W), false).unwrap();

    let topo = Topology::new(World::ROOT, None);
    let l = world.assemble_line(World::ROOT, s0);
    assert!(topo.simplify_line(&mut world, &l));

    let segs: Vec<_> = world.all_items_in_net(World::ROOT, NET, SEGMENT_T).into_iter().collect();
    assert_eq!(segs.len(), 1);
    let seg = *world.item(segs[0]).as_segment().unwrap().seg();
    assert_eq!((seg.a, seg.b), (V2::new(0, 0), V2::new(2000000, 0)));

    let l = world.assemble_line(World::ROOT, segs[0]);
    assert!(!topo.simplify_line(&mut world, &l));
}

#[test]
fn topology_leading_ratline_cases() {
    let cases: [(&str, fn()); 2] = [
        ("topology_leading_rat_line_reaches_nearest_anchor", || {
            let resolver = MockRuleResolver::netcode();
            let mut world = world(&resolver);
            world.add_segment(World::ROOT, segment((5000000, 0), (6000000, 0), F_CU, NET, W), false).unwrap();
            let nodes_before = world.index_size(World::ROOT);

            let topo = Topology::new(World::ROOT, None);
            let track = line(&[(0, 0), (1000000, 0)], W);
            let mut rat_line = ShapeLineChain::new();

            assert!(topo.leading_rat_line(&mut world, &track, &mut rat_line));
            assert_eq!(points(&rat_line), vec![(1000000, 0), (5000000, 0)]);
            assert_eq!(world.index_size(World::ROOT), nodes_before);
            assert!(!world.has_children(World::ROOT));
        }),
        ("topology_leading_rat_line_needs_a_real_net", || {
            let resolver = MockRuleResolver::default();
            let mut world = world(&resolver);
            world.add_segment(World::ROOT, segment((5000000, 0), (6000000, 0), F_CU, NET, W), false).unwrap();

            let topo = Topology::new(World::ROOT, None);
            let mut rat_line = ShapeLineChain::new();
            assert!(!topo.leading_rat_line(&mut world, &line(&[(0, 0), (1000000, 0)], W), &mut rat_line));
        }),
    ];
    crate::test_ref::run_cases(&cases);
}

#[test]
fn topology_assemble_trivial_path_cases() {
    let cases: [(&str, fn()); 2] = [
        ("topology_assemble_trivial_path_follows_through_a_via", || {
            let resolver = MockRuleResolver::default();
            let mut world = world(&resolver);
            let seg1 = world.add_segment(World::ROOT, segment((0, 0), (1000000, 0), F_CU, NET, W), false).unwrap();
            let via = world.add_via(World::ROOT, through_via((1000000, 0), NET));
            let seg2 = world.add_segment(World::ROOT, segment((1000000, 0), (3000000, 0), B_CU, NET, W), false).unwrap();

            let topo = Topology::new(World::ROOT, None);

            for start in [seg1, via] {
                let mut terminals = (None, None);
                let path = topo.assemble_trivial_path(&world, start, Some(&mut terminals), false);

                assert_eq!(path.items.len(), 3);
                let SetEntry::Owned(first) = &path.items[0] else { panic!("the start line is owned") };
                let Item::Line(first) = &**first else { panic!("the start entry is a line") };
                assert_eq!(points(&first.line), vec![(0, 0), (1000000, 0)]);
                assert_eq!(first.links, vec![seg1]);
                assert!(matches!(path.items[1], SetEntry::Stored(id) if id == via));
                let SetEntry::Owned(last) = &path.items[2] else { panic!("the branch line is owned") };
                let Item::Line(last) = &**last else { panic!("the branch entry is a line") };
                assert_eq!(points(&last.line), vec![(1000000, 0), (3000000, 0)]);
                assert_eq!(last.links, vec![seg2]);

                let (a, b) = terminals;
                assert_eq!(a.unwrap().pos(), V2::new(0, 0));
                assert_eq!(b.unwrap().pos(), V2::new(3000000, 0));
            }
        }),
        ("topology_assemble_trivial_path_rejects_fanout_vias", || {
            let resolver = MockRuleResolver::default();
            let mut world = world(&resolver);
            let via = world.add_via(World::ROOT, through_via((1000000, 0), NET));
            world.add_segment(World::ROOT, segment((0, 0), (1000000, 0), F_CU, NET, W), false).unwrap();

            let topo = Topology::new(World::ROOT, None);
            assert!(topo.assemble_trivial_path(&world, via, None, false).items.is_empty());
        }),
    ];
    crate::test_ref::run_cases(&cases);
}

fn cluster_world(world: &mut World<'_>) -> (crate::router::pns_item::ItemId, crate::router::pns_item::ItemId) {
    let via = world.add_via(World::ROOT, through_via((0, 0), NetHandle(2)));
    let seg_a = world.add_segment(World::ROOT, segment((200000, 0), (2000000, 0), F_CU, NetHandle(1), W), false).unwrap();
    world.add_segment(World::ROOT, segment((2000000, -1000000), (2000000, 1000000), F_CU, NetHandle(3), W), false).unwrap();
    (via, seg_a)
}

#[test]
fn topology_assemble_cluster_cases() {
    let cases: [(&str, fn()); 2] = [
        ("topology_assemble_cluster_skips_track_on_track", || {
            let resolver = MockRuleResolver::default();
            let mut world = world(&resolver);
            let (via, seg_a) = cluster_world(&mut world);

            let topo = Topology::new(World::ROOT, None);
            assert_eq!(topo.assemble_cluster(&world, via, F_CU, 0.0, NetHandle::NULL).items, vec![via, seg_a]);
            assert_eq!(topo.assemble_cluster(&world, seg_a, F_CU, 10.0, NetHandle::NULL).items, vec![seg_a, via]);
            assert_eq!(topo.assemble_cluster(&world, seg_a, F_CU, 0.0, NetHandle(2)).items, vec![seg_a]);
        }),
        ("topology_assemble_cluster_stops_at_area_limit", || {
            let resolver = MockRuleResolver::default();
            let mut world = world(&resolver);
            let (via, _) = cluster_world(&mut world);

            let topo = Topology::new(World::ROOT, None);
            assert_eq!(topo.assemble_cluster(&world, via, F_CU, 2.0, NetHandle::NULL).items, vec![via]);
        }),
    ];
    crate::test_ref::run_cases(&cases);
}

