use crate::geom::direction45::CornerMode;
use crate::geom::V2;
use crate::router::pns_item::{Item, NetHandle};
use crate::router::pns_node::World;
use crate::router::pns_optimizer::{Optimizer, MERGE_SEGMENTS};

use super::fixtures::{line, points, round_pad, world};
use super::mocks::MockRuleResolver;

const STAIRCASE: [(i32, i32); 4] = [(0, 0), (1000000, 0), (1000000, 1000000), (2000000, 1000000)];

fn merge_segments(world: &World<'_>) -> (bool, Vec<(i32, i32)>) {
    let mut l = line(&STAIRCASE, 100000);
    let rv = Optimizer::optimize_line(&mut l, MERGE_SEGMENTS, world, World::ROOT, CornerMode::Mitered45, V2::ZERO);
    (rv, points(&l.line))
}

#[test]
fn optimizer_merge_segment_cases() {
    let cases: [(&str, fn()); 3] = [
        ("optimizer_merge_full_takes_the_diagonal_bypass", || {
            let resolver = MockRuleResolver::default();
            let world = world(&resolver);

            assert_eq!(merge_segments(&world), (true, vec![(0, 0), (1000000, 1000000), (2000000, 1000000)]));
        }),
        ("optimizer_merge_step_skips_a_colliding_bypass", || {
            let resolver = MockRuleResolver::default();
            let mut world = world(&resolver);
            world.add_raw(World::ROOT, Item::Solid(round_pad((500000, 500000), 100000, NetHandle(2))));

            assert_eq!(merge_segments(&world), (true, vec![(0, 0), (1000000, 0), (2000000, 1000000)]));
        }),
        ("optimizer_merge_full_leaves_two_segment_lines", || {
            let resolver = MockRuleResolver::default();
            let world = world(&resolver);
            let mut l = line(&[(0, 0), (1000000, 0), (1000000, 1000000)], 100000);

            let rv = Optimizer::optimize_line(&mut l, MERGE_SEGMENTS, &world, World::ROOT, CornerMode::Mitered45, V2::ZERO);

            assert!(!rv);
            assert_eq!(points(&l.line), vec![(0, 0), (1000000, 0), (1000000, 1000000)]);
        }),
    ];
    crate::test_ref::run_cases(&cases);
}
