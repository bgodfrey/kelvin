
use crate::geom::V2;
use crate::router::pns_item::{Item, ANY_T, SEGMENT_T};
use crate::router::pns_itemset::SetEntry;
use crate::router::pns_node::World;
use crate::router::pns_topology::Topology;
use crate::settings::layer_ids::{B_CU, F_CU};

use super::fixtures::{points, segment, through_via, world, NET};
use super::mocks::MockRuleResolver;

const W: i32 = 100000;

fn y_tree(world: &mut World<'_>) {
    for (a, b) in [((0, 0), (1000000, 0)), ((1000000, 0), (2000000, 0)), ((1000000, 0), (1000000, 1000000))] {
        world.add_segment(World::ROOT, segment(a, b, F_CU, NET, W), false).unwrap();
    }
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
