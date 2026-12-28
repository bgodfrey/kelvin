use super::model::{Block, Edge, Problem, Rect};
use super::solve::solve;

fn board(blocks: Vec<Block>, weights: Vec<f64>, connections: usize, thorough: bool) -> Problem {
    let outline = vec![vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]]];
    Problem { blocks, weights, connections, near: Vec::new(), outline, margin: 0.5, gap: 0.5, copper: None, thorough, batch: 0 }
}

fn resistor(sides: [bool; 2], at: [f64; 2]) -> Block {
    let body = Rect { x1: -1.0, y1: -0.5, x2: 1.0, y2: 0.5 };
    let pad = |x: f64| Rect { x1: x - 0.3, y1: -0.3, x2: x + 0.3, y2: 0.3 };
    Block { rects: vec![body], body, sides, edge: Edge::None, pads: vec![(0, [-0.6, 0.0]), (1, [0.6, 0.0])], busy: false, copper: vec![pad(-0.6), pad(0.6)], printed: false, movable: true, at, area: None }
}

fn nearest_pads(thorough: bool) -> f64 {
    let blocks = vec![resistor([true, false], [2.0, 2.0]), resistor([false, true], [8.0, 8.0])];
    let problem = board(blocks, vec![1.0; 2], 2, thorough);
    let solved = solve(&problem, 1, &|| false).expect("nobody stopped it").remove(0);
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
    let seat = |blocks: Vec<Block>| solve(&board(blocks, vec![1.0; 2], 2, true), 1, &|| false).expect("nobody stopped it")[0].seats[0].at;
    let at = seat(vec![kept.clone(), far.clone()]);
    assert!(at[0] <= 3.5 && at[1] <= 3.5, "{at:?} is inside");
    kept.area = None;
    let free = seat(vec![kept, far]);
    assert!(free[0] > 4.0 && free[1] > 4.0, "without the area it moves to {free:?}");
}

#[test]
fn another_attempt_gives_another_placement_and_the_same_one_again() {
    let problem = board(vec![resistor([true, false], [2.0, 2.0]), resistor([true, false], [8.0, 8.0]), resistor([true, false], [5.0, 5.0])], vec![1.0; 2], 2, false);
    let seats = |attempt: u64| super::tried(&problem, attempt, &|| false).expect("nobody stopped it").seats;
    let first = solve(&problem, 1, &|| false).expect("nobody stopped it").remove(0).seats;
    let all: Vec<_> = (0..8).map(seats).collect();
    assert_eq!(all[0], first, "attempt 0 is the placement without it");
    assert!(all[1..4].iter().any(|other| *other != first) && all[4..].iter().any(|other| *other != first), "all attempts end in {first:?}");
    let mut moved = problem.clone();
    moved.blocks[0].at = [3.0, 3.0];
    super::tried(&moved, 5, &|| false).expect("nobody stopped it");
    assert_eq!((0..8).map(seats).collect::<Vec<_>>(), all);
}

#[test]
fn a_route_that_used_up_its_time_does_not_stop_the_placement_after_it() {
    use crate::core::{pcb_tests, route_tests};
    let pads = [(10.0, 10.0), (40.0, 30.0)].iter().zip(1..).map(|(&at, index)| route_tests::footprint(index, at, &route_tests::pair_pad(index, "NA")));
    let edge = "(gr_rect (start 0 0) (end 50 40) (stroke (width 0.1) (type solid)) (fill no) (layer \"Edge.Cuts\") (uuid \"eeeeeeee-0000-4000-8000-0000000000e2\"))";
    let mut engine = pcb_tests::board("arrange-after-route", &(pads.collect::<String>() + edge));
    engine.run_job().restart(Some(std::time::Duration::ZERO));
    assert!(engine.run_job().cancelled());
    let place = pcb_tests::call("board.arrange", serde_json::json!({}));
    engine.apply_batch(std::slice::from_ref(&place)).unwrap();
    engine.run_job().bound(std::time::Duration::ZERO);
    assert!(engine.apply_batch(&[place]).is_err(), "the time of the whole run still counts");
}

#[test]
fn bypass_capacitors_go_to_a_bare_part_of_their_sheet_before_a_second_pin() {
    let part = |index: usize, name: &str, x: usize, sheet: &str, nets: &[&str]| {
        let pads: String = nets.iter().enumerate().map(|(pad, net)| format!("(pad \"{pad}\" smd rect (at {pad} 0) (size 0.5 0.5) (layers \"F.Cu\") (net \"{net}\") (uuid \"22222222-2222-4222-8222-{:012}\"))", index * 100 + pad)).collect();
        format!("(footprint \"P\" (layer \"F.Cu\") (uuid \"11111111-1111-4111-8111-{index:012}\") (at {x} 10) (path \"/{sheet}/11111111-1111-4111-8111-{index:012}\") (property \"Reference\" \"{name}\" (at 0 -1) (layer \"F.SilkS\")) {pads})")
    };
    let (one, two) = ("33333333-3333-4333-8333-000000000001", "33333333-3333-4333-8333-000000000002");
    let text = [
        part(1, "U1", 10, one, &["GND", "VIN", "VIN"]),
        part(2, "U2", 30, one, &["GND", "VIN", "VIN"]),
        part(3, "U3", 50, two, &["GND", "VIN", "VIN"]),
        part(4, "C1", 28, one, &["VIN", "GND"]),
        part(5, "C2", 12, one, &["VIN", "GND"]),
        part(6, "C3", 13, two, &["VIN", "GND"]),
    ]
    .concat();
    let engine = crate::core::pcb_tests::board("arrange-bypasses", &text);
    let board = engine.design().pcb();
    let codes = (1..).zip(0..2).collect();
    let mut pairs: Vec<[&str; 2]> = super::bypasses(board, &[true; 6], &codes, &[]).iter().map(|near| [near.block, near.host].map(|part| board.footprints[part].reference())).collect();
    pairs.sort_unstable();
    pairs.dedup();
    assert_eq!(pairs, if crate::backplane::compatible() { [["C1", "U2"], ["C2", "U1"], ["C3", "U3"]] } else { [["C1", "U1"], ["C2", "U1"], ["C3", "U2"]] });
}
