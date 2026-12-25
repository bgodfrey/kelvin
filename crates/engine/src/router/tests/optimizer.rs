use crate::geom::direction45::CornerMode;
use crate::geom::V2;
use crate::router::pns_item::{Item, NetHandle};
use crate::router::pns_line::Line;
use crate::router::pns_node::World;
use crate::router::pns_optimizer::{CostEstimator, Optimizer, MERGE_COLINEAR, MERGE_SEGMENTS, SMART_PADS};

use super::fixtures::{line, points, round_pad, through_via, world, NET};
use super::mocks::MockRuleResolver;

const STAIRCASE: [(i32, i32); 4] = [(0, 0), (1000000, 0), (1000000, 1000000), (2000000, 1000000)];

fn merge_segments(world: &World<'_>) -> (bool, Vec<(i32, i32)>) {
    let mut l = line(&STAIRCASE, 100000);
    let rv = Optimizer::optimize_line(&mut l, MERGE_SEGMENTS, world, World::ROOT, CornerMode::Mitered45, V2::ZERO);
    (rv, points(&l.line))
}

#[test]
fn cost_estimator_corner_cost() {
    assert_eq!(CostEstimator::corner_cost(&line(&STAIRCASE, 100000)), 60);
    assert_eq!(CostEstimator::corner_cost(&line(&[(0, 0), (1000000, 1000000), (2000000, 1000000)], 100000)), 10);
    assert_eq!(CostEstimator::corner_cost(&line(&[(0, 0), (1000000, 0), (0, 0)], 100000)), 60);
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

#[test]
fn optimizer_merge_colinear() {
    let resolver = MockRuleResolver::default();
    let world = world(&resolver);
    let mut l = line(&[(0, 0), (1000000, 0), (2000000, 0), (2000000, 1000000)], 100000);

    let rv = Optimizer::optimize_line(&mut l, MERGE_COLINEAR, &world, World::ROOT, CornerMode::Mitered45, V2::ZERO);

    assert!(rv);
    assert_eq!(points(&l.line), vec![(0, 0), (2000000, 0), (2000000, 1000000)]);
}

const PAD_EXIT: [(i32, i32); 3] = [(0, 0), (2000000, 0), (2000000, -3000000)];

const OPTIMAL_EXIT: [(i32, i32); 3] = [(0, 0), (0, -3000000), (3000000, -6000000)];

fn smart_pads(world: &World<'_>, exit: &[(i32, i32)]) -> (bool, Line) {
    let mut opt = Optimizer::new(World::ROOT, CornerMode::Mitered45);
    opt.set_effort_level(SMART_PADS);
    let mut result = Line::default();
    let rv = opt.optimize(world, &line(exit, 200000), Some(&mut result), None);
    (rv, result)
}

#[test]
fn optimizer_smart_pad_cases() {
    let cases: [(&str, fn()); 4] = [
        ("optimizer_smart_pads_single_lowers_corner_cost", || {
            let resolver = MockRuleResolver::default();
            let mut world = world(&resolver);
            world.add_raw(World::ROOT, Item::Solid(round_pad((0, 0), 500000, NET)));

            let (rv, result) = smart_pads(&world, &PAD_EXIT);

            assert!(rv);
            assert_eq!(points(&result.line), vec![(0, 0), (0, -1000000), (2000000, -3000000)]);
            assert!(result.links.is_empty());
        }),
        ("optimizer_smart_pads_single_keeps_an_exit_whose_cost_cannot_drop", || {
            let resolver = MockRuleResolver::default();
            let mut world = world(&resolver);
            world.add_raw(World::ROOT, Item::Solid(round_pad((0, 0), 500000, NET)));

            let (rv, result) = smart_pads(&world, &OPTIMAL_EXIT);

            assert!(rv);
            assert_eq!(points(&result.line), OPTIMAL_EXIT.to_vec());
        }),
        ("optimizer_smart_pads_single_keeps_via_exits", || {
            let resolver = MockRuleResolver::default();
            let mut world = world(&resolver);
            world.add_via(World::ROOT, through_via((0, 0), NET));

            let (rv, result) = smart_pads(&world, &PAD_EXIT);

            assert!(rv);
            assert_eq!(points(&result.line), PAD_EXIT.to_vec());
        }),
        ("optimizer_smart_pads_without_a_pad_only_simplifies", || {
            let resolver = MockRuleResolver::default();
            let world = world(&resolver);

            let (rv, result) = smart_pads(&world, &PAD_EXIT);

            assert!(rv);
            assert_eq!(points(&result.line), PAD_EXIT.to_vec());
        }),
    ];
    crate::test_ref::run_cases(&cases);
}

