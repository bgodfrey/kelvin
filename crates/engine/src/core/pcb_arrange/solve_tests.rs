use super::model::{Block, Edge, Problem, Rect};
use super::solve::solve;

fn board(blocks: Vec<Block>, weights: Vec<f64>, connections: usize, thorough: bool) -> Problem {
    let outline = vec![vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]]];
    Problem { blocks, weights, connections, near: Vec::new(), outline, margin: 0.5, gap: 0.5, copper: None, thorough }
}

fn resistor(sides: [bool; 2], at: [f64; 2]) -> Block {
    let body = Rect { x1: -1.0, y1: -0.5, x2: 1.0, y2: 0.5 };
    let pad = |x: f64| Rect { x1: x - 0.3, y1: -0.3, x2: x + 0.3, y2: 0.3 };
    Block { rects: vec![body], body, sides, edge: Edge::None, pads: vec![(0, [-0.6, 0.0]), (1, [0.6, 0.0])], busy: false, copper: vec![pad(-0.6), pad(0.6)], printed: false, movable: true, at, area: None }
}

fn nearest_pads(thorough: bool) -> f64 {
    let blocks = vec![resistor([true, false], [2.0, 2.0]), resistor([false, true], [8.0, 8.0])];
    let problem = board(blocks, vec![1.0; 2], 2, thorough);
    let solved = solve(&problem, &|| false).expect("nobody stopped it");
    assert!(solved.left.is_empty());
    let pads = |index: usize| problem.blocks[index].copper.iter().map(|pad| pad.turned(solved.seats[index].turns).at(solved.seats[index].at)).collect::<Vec<_>>();
    pads(0).iter().flat_map(|a| pads(1).into_iter().map(|b| a.overlap(&b, 0.0))).fold(0.0, f64::max)
}

#[test]
fn a_part_on_the_back_leaves_room_for_the_via_beside_the_pad_in_front() {
    assert!(nearest_pads(false) > 0.5, "upstream puts the pads on top of each other");
    assert!(nearest_pads(true) <= 0.0, "with the switch a via fits beside the pads");
}

#[test]
fn a_part_stays_in_its_area_although_its_wires_pull_it_out() {
    let mut kept = resistor([true, false], [2.0, 2.0]);
    kept.area = Some(Rect { x1: 0.0, y1: 0.0, x2: 4.0, y2: 4.0 });
    let mut far = resistor([true, false], [8.0, 8.0]);
    far.movable = false;
    let seat = |blocks: Vec<Block>| solve(&board(blocks, vec![1.0; 2], 2, true), &|| false).expect("nobody stopped it").seats[0].at;
    let at = seat(vec![kept.clone(), far.clone()]);
    assert!(at[0] <= 3.5 && at[1] <= 3.5, "{at:?} is inside");
    kept.area = None;
    let free = seat(vec![kept, far]);
    assert!(free[0] > 4.0 && free[1] > 4.0, "without the area it moves to {free:?}");
}
