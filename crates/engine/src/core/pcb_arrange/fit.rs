use std::ops::Range;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use super::cost::{HARD, Rest, SEAT_GRID as GRID, State, TIE, Table, Work, length};
use super::model::{Edge, Near, Rect, Seat};

const BESIDE_STEP: f64 = 0.25;
const BESIDE_REACH: f64 = 5.0;
const BESIDE_GAIN: f64 = 0.2;
const BESIDE_ROOM: f64 = 0.4;
const BESIDE_WIRE: f64 = 1.02;
const BESIDE_TRIES: usize = 40;
const SURELY: f64 = 1e-5;
const AWAY: [f64; 2] = [1e6, 1e6];

#[derive(Clone, Copy)]
struct Choice {
    cost: f64,
    seat: Seat,
}

struct Search<'t, 'p> {
    table: &'t Table<'p>,
    state: State,
    index: usize,
    rests: &'t [Rest],
    bound: &'t AtomicU64,
    work: Work<'t>,
}

impl<'t, 'p> Search<'t, 'p> {
    fn new(table: &'t Table<'p>, state: State, index: usize, rests: &'t [Rest], bound: &'t AtomicU64, stop: &'t (dyn Fn() -> bool + Sync)) -> Search<'t, 'p> {
        Search { table, state, index, rests, bound, work: Work::new(1, stop) }
    }

    fn beaten(&self, cost: f64) -> bool {
        cost > f64::from_bits(self.bound.load(Ordering::Relaxed)) + TIE
    }

    fn offer(&mut self, seat: Seat, best: &mut Option<Choice>) {
        let (table, index) = (self.table, self.index);
        table.put(&mut self.state, index, seat);
        if self.beaten(table.floor_cost(&self.state, index)) || table.violates(&self.state, index) {
            return;
        }
        let local = table.seat_cost(&self.state, index, HARD) + table.near_cost(&self.state.seats, index);
        if self.beaten(local) {
            return;
        }
        let wires: f64 = table.nets_of[index].iter().map(|&net| table.problem.weights[net] * table.rejoined_length(&self.state.seats, net, self.rests, &mut self.work)).sum();
        let cost = local + wires;
        if !self.beaten(cost) {
            self.keep(Choice { cost, seat }, best);
        }
    }

    fn exact(&mut self, choice: Choice) -> f64 {
        let (table, index) = (self.table, self.index);
        table.put(&mut self.state, index, choice.seat);
        let local = table.seat_cost(&self.state, index, HARD) + table.near_cost(&self.state.seats, index);
        local + table.nets_of[index].iter().map(|&net| table.problem.weights[net] * table.tree_length(&self.state.seats, net, &mut self.work)).sum::<f64>()
    }

    fn keep(&mut self, choice: Choice, best: &mut Option<Choice>) {
        let wins = match *best {
            None => true,
            Some(held) if (choice.cost - held.cost).abs() <= TIE && !self.rests.is_empty() => self.exact(choice) < self.exact(held),
            Some(held) => choice.cost < held.cost,
        };
        if wins {
            *best = Some(choice);
            let _ = self.bound.try_update(Ordering::Relaxed, Ordering::Relaxed, |bits| (choice.cost < f64::from_bits(bits)).then(|| choice.cost.to_bits()));
        }
    }
}

struct Grid {
    size: [usize; 2],
    taken: Vec<bool>,
}

impl Table<'_> {
    fn taken(&self, state: &State, index: usize, turns: u8, grid: &mut Grid) {
        let block = &self.problem.blocks[index];
        let [wide, high] = grid.size;
        grid.taken.clear();
        grid.taken.resize(wide * high, false);
        for (other, held) in self.problem.blocks.iter().enumerate() {
            if other == index || !(0..2).any(|side| block.sides[side] && held.sides[side]) {
                continue;
            }
            let seat = state.seats[other];
            for b in &self.shape(other, seat).rects {
                let b = b.at(seat.at);
                for a in self.facing(index, turns, other) {
                    let solid = |r: &Rect| r.x2 - r.x1 > 2.0 * SURELY && r.y2 - r.y1 > 2.0 * SURELY;
                    if !solid(a) || !solid(&b) {
                        continue;
                    }
                    let span = |low: f64, high: f64, origin: f64, count: usize| {
                        let first = ((low + SURELY - origin) / GRID).floor() + 1.0;
                        let past = ((high - SURELY - origin) / GRID).ceil();
                        (first.max(0.0) as usize).min(count)..(past.max(0.0) as usize).min(count)
                    };
                    let across = span(b.x1 - a.x2, b.x2 - a.x1, self.bounds.x1, wide);
                    let down = span(b.y1 - a.y2, b.y2 - a.y1, self.bounds.y1, high);
                    if !across.is_empty() {
                        for y in down {
                            grid.taken[y * wide..][across.clone()].fill(true);
                        }
                    }
                }
            }
        }
    }

    pub(super) fn rescue(&self, state: &mut State, index: usize, home: Option<Seat>, work: &mut Work) {
        let best = match home {
            Some(home) => self.nearest(state, index, home, work.stop),
            None => self.cheapest(state, index, work.stop),
        };
        if let Some(seat) = best {
            self.step(state, &[(index, seat)], 0.0, HARD * 100.0, work);
        }
    }

    fn places(&self) -> [usize; 2] {
        let steps = |low: f64, high: f64| ((high - low) / GRID).ceil().max(0.0) as usize + 1;
        [steps(self.bounds.x1, self.bounds.x2), steps(self.bounds.y1, self.bounds.y2)]
    }

    fn offer(&self, state: &State, index: usize, turns: u8, columns: Range<usize>, grid: &mut Grid, seat: &mut dyn FnMut(Seat)) {
        self.taken(state, index, turns, grid);
        let [wide, high] = grid.size;
        for x in columns {
            for y in 0..high {
                if !grid.taken[y * wide + x] {
                    seat(Seat { at: [self.bounds.x1 + x as f64 * GRID, self.bounds.y1 + y as f64 * GRID], turns });
                }
            }
        }
    }

    fn at_edges(&self, index: usize, turns: u8, seat: &mut dyn FnMut(Seat)) {
        if self.problem.blocks[index].edge != Edge::None {
            for side in 0..4 {
                for along in 0..=40 {
                    seat(self.to_edge(index, f64::from(along) / 40.0, side, turns));
                }
            }
        }
    }

    fn nearest(&self, state: &mut State, index: usize, home: Seat, stop: &dyn Fn() -> bool) -> Option<Seat> {
        let held = state.seats[index];
        let mut grid = Grid { size: self.places(), taken: Vec::new() };
        let mut best: Option<(f64, Seat)> = None;
        for turns in 0..4 {
            if stop() {
                break;
            }
            self.taken(state, index, turns, &mut grid);
            let [wide, high] = grid.size;
            let mut offer = |seat: Seat| {
                let cost = length([seat.at, home.at]) + if seat.turns == home.turns { 0.0 } else { 3.0 };
                if best.is_none_or(|(least, _)| cost < least) {
                    self.put(state, index, seat);
                    if !self.violates(state, index) {
                        best = Some((cost, seat));
                    }
                }
            };
            for x in 0..wide {
                for y in 0..high {
                    if !grid.taken[y * wide + x] {
                        offer(Seat { at: [self.bounds.x1 + x as f64 * GRID, self.bounds.y1 + y as f64 * GRID], turns });
                    }
                }
            }
            self.at_edges(index, turns, &mut offer);
        }
        self.put(state, index, held);
        best.map(|(_, seat)| seat)
    }

    fn cheapest(&self, state: &State, index: usize, stop: &(dyn Fn() -> bool + Sync)) -> Option<Seat> {
        let rests = self.rests(state, index);
        let wide = self.places()[0];
        let stripes = (wide / 4).clamp(1, 32);
        let next = AtomicUsize::new(0);
        let bound = AtomicU64::new(f64::INFINITY.to_bits());
        let threads = std::thread::available_parallelism().map_or(1, |count| count.get()).min(4 * (stripes + 1));
        let mut found: Vec<(usize, Choice)> = std::thread::scope(|scope| {
            let runs: Vec<_> = (0..threads)
                .map(|_| {
                    scope.spawn(|| {
                        let mut search = Search::new(self, state.clone(), index, &rests, &bound, stop);
                        let mut grid = Grid { size: self.places(), taken: Vec::new() };
                        let mut found = Vec::new();
                        loop {
                            let unit = next.fetch_add(1, Ordering::Relaxed);
                            if unit >= 4 * (stripes + 1) || stop() {
                                return found;
                            }
                            let (turns, stripe) = ((unit / (stripes + 1)) as u8, unit % (stripes + 1));
                            let mut best = None;
                            let mut offer = |seat: Seat| search.offer(seat, &mut best);
                            if stripe < stripes {
                                self.offer(state, index, turns, stripe * wide / stripes..(stripe + 1) * wide / stripes, &mut grid, &mut offer);
                            } else {
                                self.at_edges(index, turns, &mut offer);
                            }
                            found.extend(best.map(|best| (unit, best)));
                        }
                    })
                })
                .collect();
            runs.into_iter().flat_map(|run| run.join().expect("a search does not panic")).collect()
        });
        found.sort_by_key(|(unit, _)| *unit);
        let mut search = Search::new(self, state.clone(), index, &rests, &bound, stop);
        let mut best = None;
        for (_, choice) in found {
            search.keep(choice, &mut best);
        }
        best.map(|choice| choice.seat)
    }

    pub(super) fn beside(&self, mut state: State, work: &mut Work) -> State {
        let area = |index: usize| { let body = self.problem.blocks[index].body; (body.x2 - body.x1) * (body.y2 - body.y1) };
        let mut pairs = self.problem.near.clone();
        pairs.sort_by(|a, b| area(a.block).total_cmp(&area(b.block)));
        let mut paired = std::collections::HashSet::new();
        pairs.retain(|near| paired.insert((near.block, near.host)));
        let mut seated: Vec<usize> = Vec::new();
        for Near { block, pad, host, host_pad } in pairs {
            if !self.problem.blocks[block].movable {
                continue;
            }
            if (work.stop)() {
                break;
            }
            let pin = self.pad(&state.seats, (host, host_pad));
            let back = self.problem.near.iter().find(|near| near.block == block && near.host == host && near.pad != pad).map(|near| (near.pad, self.pad(&state.seats, (host, near.host_pad))));
            let apart = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
            let now = apart(self.pad(&state.seats, (block, pad)), pin);
            let reach = (now - BESIDE_GAIN).min(BESIDE_REACH);
            let steps = (reach / BESIDE_STEP).ceil() as i32;
            let mut found: Vec<(f64, Vec<usize>, Seat)> = Vec::new();
            let home = state.seats[block];
            for turns in 0..4 {
                let pads = &self.shapes[block][usize::from(turns)].pads;
                for x in -steps..=steps {
                    for y in -steps..=steps {
                        let (dx, dy) = (f64::from(x) * BESIDE_STEP, f64::from(y) * BESIDE_STEP);
                        let near = dx.hypot(dy);
                        if near > reach {
                            continue;
                        }
                        let seat = Seat { at: [pin[0] + dx - pads[pad][0], pin[1] + dy - pads[pad][1]], turns };
                        if self.outside(block, seat) > 0.0 {
                            continue;
                        }
                        self.put(&mut state, block, seat);
                        let Some(over) = self.over(&state, block, host, &seated) else { continue };
                        let placed = |at: usize| [pads[at][0] + seat.at[0], pads[at][1] + seat.at[1]];
                        let far = match back {
                            Some((other, home)) => apart(placed(other), home) / 2.0,
                            None => 0.3 * (near - (0..pads.len()).map(|other| apart(placed(other), pin)).fold(0.0, f64::max)),
                        };
                        found.push((near + far + 1.5 * over.len() as f64, over, seat));
                    }
                }
            }
            self.put(&mut state, block, home);
            found.sort_by(|a, b| a.0.total_cmp(&b.0));
            let (held_wire, held_crossings) = self.measure(&state);
            for (_, over, seat) in found.into_iter().take(BESIDE_TRIES) {
                if (work.stop)() {
                    break;
                }
                let mut seats = state.seats.clone();
                seats[block] = seat;
                let homes: Vec<Seat> = over.iter().map(|&other| { let home = seats[other]; seats[other].at = AWAY; home }).collect();
                let mut tried = self.state(seats, work);
                for (&other, home) in over.iter().zip(homes) {
                    self.rescue(&mut tried, other, Some(home), work);
                }
                let (wire, crossings) = self.measure(&tried);
                if over.iter().all(|&other| tried.seats[other].at != AWAY) && crossings <= held_crossings + 1 && wire <= held_wire * BESIDE_WIRE {
                    state = self.state(tried.seats, work);
                    break;
                }
            }
            seated.push(block);
        }
        state
    }

    fn over(&self, state: &State, block: usize, host: usize, seated: &[usize]) -> Option<Vec<usize>> {
        let mut over: Vec<usize> = Vec::new();
        for other in self.around(state, block, BESIDE_ROOM) {
            let held = &self.problem.blocks[other];
            let room = if other == host { 0.0 } else { BESIDE_ROOM };
            let room = if held.printed { 0.0 } else { room };
            if !self.rects(state, block, other).any(|a| self.rects(state, other, block).any(|b| a.overlap(&b, room) > 1e-6)) {
                continue;
            }
            over.push(other);
            if over.len() > 2 || !held.movable || held.edge != Edge::None || other == host || seated.contains(&other) {
                return None;
            }
        }
        Some(over)
    }

    pub(super) fn left(&self, state: &State, order: &[usize]) -> Vec<usize> {
        order.iter().rev().copied().filter(|&index| self.violates(state, index)).collect()
    }

    pub(super) fn repack(&self, state: &State, order: &[usize], work: &mut Work) -> State {
        let mut seats = state.seats.clone();
        for &index in order {
            seats[index].at = AWAY;
        }
        let mut packed = self.state(seats, work);
        for &index in order {
            self.rescue(&mut packed, index, Some(state.seats[index]), work);
        }
        let seated: Vec<usize> = order.iter().copied().filter(|&index| packed.seats[index].at != AWAY).collect();
        for &index in order.iter().filter(|index| !seated.contains(index)) {
            packed.seats[index] = state.seats[index];
        }
        let mut packed = self.state(packed.seats, work);
        self.settle(&mut packed, &seated, work);
        packed
    }
}
