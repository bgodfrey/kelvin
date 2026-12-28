use std::f64::consts::TAU;
use std::sync::atomic::{AtomicBool, Ordering};

use super::cost::{HARD, SEAT_GRID as GRID, State, Table, Work};
use super::model::{Edge, Problem, Seat, Solved};

pub(super) const STARTS: u64 = 4;
const WARM_STARTS: [(u64, f64); 2] = [(2, 0.3), (3, 0.1)];
const STEPS_PER_PART: usize = 14_000;
const MOST_STEPS: usize = 420_000;
const MOST_STEPS_THOROUGH: usize = 1_260_000;

impl Table<'_> {
    fn proposal(&self, state: &State, index: usize, reach: f64, work: &mut Work) -> Seat {
        let (block, seat) = (&self.problem.blocks[index], state.seats[index]);
        let random = &mut work.random;
        if block.edge != Edge::None && random.unit() < 0.6 {
            let turns = random.below(4) as u8;
            let side = self.shapes[index][usize::from(turns)].face.unwrap_or_else(|| random.below(4) as u8);
            return self.to_edge(index, random.unit(), side, turns);
        }
        let turns = if random.unit() < 0.25 { random.below(4) as u8 } else { seat.turns };
        let mut at = seat.at;
        if random.unit() < 0.15 && !self.nets_of[index].is_empty() {
            let net = self.nets_of[index][random.below(self.nets_of[index].len())];
            let friend = self.nets[net][random.below(self.nets[net].len())];
            if friend.0 != index {
                at = self.pad(&state.seats, friend);
            }
        }
        let angle = random.unit() * TAU;
        let far = reach * random.unit();
        Seat { at: [self.snapped(at[0] + far * angle.cos()), self.snapped(at[1] + far * angle.sin())], turns }
    }

    fn anneal(&self, seed: u64, movable: &[usize], stop: &(dyn Fn() -> bool + Sync)) -> (f64, State) {
        let mut work = Work::new(0x9e37_79b9_7f4a_7c15 ^ (seed + 1 + STARTS * self.problem.batch).wrapping_mul(0xbf58_476d_1ce4_e5b9), stop);
        let mut seats: Vec<Seat> = self.problem.blocks.iter().map(|block| Seat { at: block.at, turns: 0 }).collect();
        let (wide, high) = (self.bounds.x2 - self.bounds.x1, self.bounds.y2 - self.bounds.y1);
        let placed = self.problem.thorough && movable.iter().all(|&index| self.outside(index, seats[index]) <= 2.0 * self.problem.margin);
        let warmth = WARM_STARTS.iter().find(|(start, _)| placed && *start == seed).map(|(_, warmth)| *warmth);
        for &index in movable.iter().filter(|_| warmth.is_none()) {
            seats[index].at = [self.snapped(self.bounds.x1 + wide * work.random.unit()), self.snapped(self.bounds.y1 + high * work.random.unit())];
        }
        let mut state = self.state(seats, &mut work);
        let steps = (movable.len() * STEPS_PER_PART).min(if self.problem.thorough { MOST_STEPS_THOROUGH } else { MOST_STEPS });
        let span = wide.max(high);
        for step in 0..steps {
            if step % 256 == 0 && (work.stop)() {
                break;
            }
            let left = 1.0 - step as f64 / steps as f64;
            let heat = 0.02 + 0.6 * span * warmth.unwrap_or(1.0) * left.powi(3);
            let hard = HARD * (0.05 + 0.95 * (1.0 - left).powi(2));
            let reach = (span * warmth.unwrap_or(1.0).sqrt() * left.powi(2)).max(1.5);
            let index = movable[work.random.below(movable.len())];
            if movable.len() > 1 && work.random.unit() < 0.1 {
                let other = movable[work.random.below(movable.len())];
                if other != index && self.problem.blocks[index].edge == Edge::None && self.problem.blocks[other].edge == Edge::None {
                    let (a, b) = (state.seats[index], state.seats[other]);
                    self.step(&mut state, &[(index, Seat { at: b.at, ..a }), (other, Seat { at: a.at, ..b })], heat, hard, &mut work);
                }
                continue;
            }
            let seat = self.proposal(&state, index, reach, &mut work);
            self.step(&mut state, &[(index, seat)], heat, hard, &mut work);
        }
        self.settle(&mut state, movable, &mut work);
        (self.total(&state, HARD), state)
    }

    pub(super) fn settle(&self, state: &mut State, movable: &[usize], work: &mut Work) {
        for _ in 0..6 {
            let mut gained = 0.0;
            for &index in movable {
                if (work.stop)() {
                    return;
                }
                for x in -3..=3 {
                    for y in -3..=3 {
                        for turns in 0..4 {
                            let seat = state.seats[index];
                            let next = Seat { at: [seat.at[0] + f64::from(x) * GRID, seat.at[1] + f64::from(y) * GRID], turns };
                            if next != seat {
                                gained += self.step(state, &[(index, next)], 0.0, HARD, work);
                            }
                        }
                    }
                }
            }
            if gained > -0.01 {
                break;
            }
        }
    }
}

pub(super) fn solve(problem: &Problem, most: usize, stop: &(dyn Fn() -> bool + Sync)) -> Option<Vec<Solved>> {
    let settled = AtomicBool::new(false);
    let spare = || settled.load(Ordering::Relaxed) || stop();
    let solved = std::thread::scope(|scope| {
        let edged = problem.blocks.iter().any(|block| block.movable && block.edge != Edge::None);
        let plain = (edged && Table::new(problem, true).short_sides).then(|| scope.spawn(|| attempt(problem, false, most, &spare)));
        let mut solved = attempt(problem, true, most, stop);
        settled.store(solved[0].left.is_empty(), Ordering::Relaxed);
        if let Some(plain) = plain {
            let plain = plain.join().expect("a placement run does not panic");
            if !solved[0].left.is_empty() && plain[0].left.len() < solved[0].left.len() {
                solved = plain;
            }
        }
        solved
    });
    (!stop()).then_some(solved)
}

fn attempt(problem: &Problem, favour_short_sides: bool, most: usize, stop: &(dyn Fn() -> bool + Sync)) -> Vec<Solved> {
    let table = Table::new(problem, favour_short_sides);
    let movable: Vec<usize> = (0..problem.blocks.len()).filter(|&index| problem.blocks[index].movable).collect();
    let mut work = Work::new(1, stop);
    let start = table.state(problem.blocks.iter().map(|block| Seat { at: block.at, turns: 0 }).collect(), &mut work);
    let before = table.measure(&start);
    if movable.is_empty() {
        return vec![Solved { seats: start.seats, left: Vec::new(), wire: [before.0; 2], crossings: [before.1; 2] }];
    }
    let runs: Vec<(f64, State)> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..STARTS).map(|seed| scope.spawn({ let (table, movable) = (&table, &movable); move || table.anneal(seed, movable, stop) })).collect();
        threads.into_iter().map(|thread| thread.join().expect("a placement run does not panic")).collect()
    });
    let mut order = movable.clone();
    order.sort_by(|&a, &b| {
        let area = |index: usize| { let body = problem.blocks[index].body; (body.x2 - body.x1) * (body.y2 - body.y1) };
        area(b).total_cmp(&area(a))
    });
    let mut polish = Work::new(1, stop);
    let repair = |state: &mut State, work: &mut Work| {
        for _ in 0..2 {
            for &index in &order {
                if table.violates(state, index) {
                    table.rescue(state, index, None, work);
                }
            }
        }
    };
    let states: Vec<State> = if problem.thorough {
        let mut repaired: Vec<_> = runs.into_iter().map(|(_, mut state)| {
            repair(&mut state, &mut work);
            table.settle(&mut state, &movable, &mut polish);
            (table.left(&state, &order).len(), table.total(&state, HARD), state)
        }).collect();
        repaired.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        repaired.into_iter().map(|(_, _, state)| state).collect()
    } else {
        let mut runs = runs;
        runs.sort_by(|a, b| a.0.total_cmp(&b.0));
        runs.into_iter().map(|(_, state)| state).collect()
    };
    let finished = |mut state: State| {
        if !problem.thorough {
            repair(&mut state, &mut work);
        }
        let mut left = table.left(&state, &order);
        if !left.is_empty() {
            let packed = table.repack(&state, &order, &mut work);
            let rest = table.left(&packed, &order);
            if rest.len() < left.len() {
                (state, left) = (packed, rest);
            }
        }
        if left.is_empty() {
            state = table.beside(state, &mut work);
        }
        let after = table.measure(&state);
        Solved { seats: state.seats, left, wire: [before.0, after.0], crossings: [before.1, after.1] }
    };
    states.into_iter().take(most).map(finished).collect()
}
