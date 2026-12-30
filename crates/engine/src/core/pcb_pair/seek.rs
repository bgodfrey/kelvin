use std::cmp::Reverse;
use std::collections::HashMap;

use rustc_hash::FxHashMap;

use crate::geom::V2;

use super::super::pcb_escape::outline::point_to_segment;
use super::super::pcb_escape::problem::apart;
use super::far::Far;
use super::gate::{Gate, Spot};
use super::grid::{WAYS, Window, aside};
use super::pace::{POLLED, Pace};
use super::seen::{Record, Scratch, Seen, UNSEEN, Waiting};
use super::world::World;

const TRAIL: usize = 100;
pub(super) const STRAIGHT: u64 = 1_000;
pub(super) const SLANT: u64 = 1_414;
const LONE: u64 = 250;
const BEND: i32 = 1_000_000;
pub(super) const DIVE: i32 = 3_000_000;
pub(super) const BARRED: u64 = u64::MAX / 4;

#[derive(Clone, Debug)]
pub(super) struct Route {
    pub(super) from: usize,
    pub(super) to: usize,
    pub(super) spots: Vec<Spot>,
}

impl Route {
    pub(super) fn turned(self) -> Route {
        let mut spots: Vec<Spot> = self.spots.into_iter().rev().map(Spot::turned).collect();
        for index in (1..spots.len()).rev() {
            if spots[index].layer == spots[index - 1].layer {
                spots[index].way = spots[index - 1].way;
            }
        }
        Route { from: self.to, to: self.from, spots }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Price {
    Shared(u64),
    Wall,
}

impl Price {
    pub(super) fn of(self, others: u64) -> Option<u64> {
        match self {
            Price::Shared(price) => Some(others * price),
            Price::Wall => (others == 0).then_some(0),
        }
    }
}

pub(super) struct Shunned {
    pub(super) layer: Option<usize>,
    pub(super) at: V2,
    pub(super) radius: f64,
}

impl Shunned {
    pub(super) fn holds(&self, layer: usize, at: V2) -> bool {
        self.layer.is_none_or(|on| on == layer) && apart(self.at, at) < self.radius
    }
}

pub(super) fn dive_price(world: &World) -> u64 {
    units(world, f64::from(DIVE))
}

fn units(world: &World, length: f64) -> u64 {
    (length * STRAIGHT as f64 / f64::from(world.grid.step)) as u64
}

fn entry(total: u64, slot: usize, arrived: bool) -> Reverse<u64> {
    Reverse(u64::from(capped(total)) << 32 | u64::from(!((slot as u32) << 1 | u32::from(arrived))))
}

fn capped(cost: u64) -> u32 {
    cost.min(u64::from(u32::MAX - 1)) as u32
}

#[derive(Clone, Copy)]
pub(super) struct Field<'a> {
    pub(super) world: &'a World,
    pub(super) past: &'a [Vec<u16>],
    pub(super) price: Price,
    pub(super) pace: &'a Pace<'a>,
}

impl Field<'_> {
    pub(super) fn is_open(&self, layer: usize, cell: usize) -> bool {
        self.world.is_open(layer, cell) && self.toll(layer, cell).is_some()
    }

    fn toll(&self, layer: usize, cell: usize) -> Option<u64> {
        Some(self.world.layer_cost[layer] + self.price.of(self.world.crowd(layer, cell).into())? + u64::from(self.past[layer][cell]))
    }

    pub(super) fn least_toll(&self, layer: usize, low: (i32, i32), wide: i32) -> Option<u64> {
        let cells = (low.1..low.1 + wide).flat_map(|y| (low.0..low.0 + wide).filter_map(move |x| self.world.grid.cell(x, y)));
        cells.filter(|&cell| self.world.is_open(layer, cell)).filter_map(|cell| self.toll(layer, cell)).min()
    }
}

pub(super) struct Seeker<'a> {
    field: Field<'a>,
    world: &'a World,
    nets: [i32; 2],
    seen: Record<'a>,
    vias: FxHashMap<(u32, u8), bool>,
    avoid: &'a [Shunned],
}

impl<'a> Seeker<'a> {
    pub(super) fn new(field: Field<'a>, nets: [i32; 2], (window, avoid): (Window, &'a [Shunned]), scratch: &'a mut Scratch) -> Seeker<'a> {
        Seeker { field, world: field.world, nets, seen: Record::new(field.world.grid, window, field.world.layers(), scratch), vias: FxHashMap::default(), avoid }
    }

    fn units(&self, length: f64) -> u64 {
        units(self.world, length)
    }

    fn run(&self, layer: usize) -> i32 {
        let style = &self.world.style;
        let widening = (style.via_pitch() - style.pitch(layer)) / 2;
        self.steps(widening.max(style.via_ring() + style.widths[layer] / 2)) + 1
    }

    fn steps(&self, length: i32) -> i32 {
        (length + self.world.grid.step - 1) / self.world.grid.step
    }

    fn holds_vias(&mut self, cell: usize, way: usize) -> bool {
        let (world, nets) = (self.world, self.nets);
        *self.vias.entry((cell as u32, (way % 4) as u8)).or_insert_with(|| {
            let far = f64::from(world.style.via_pitch()) / 2.0;
            [far, -far].into_iter().all(|far| nets.iter().all(|&net| world.holds_via(aside(world.grid.at(cell), way % 4, far), net)))
        })
    }

    fn straight(&self, layer: usize, cell: usize, way: usize, steps: i32) -> Option<(usize, u64)> {
        let mut toll = 0;
        let mut last = cell;
        for step in 1..=steps {
            last = self.world.grid.ahead(cell, way, step).filter(|&next| self.world.is_open(layer, next) && !self.avoid.iter().any(|shunned| shunned.holds(layer, self.world.grid.at(next))))?;
            toll += self.field.toll(layer, last)?;
        }
        Some((last, toll))
    }

    fn step_price(way: usize) -> u64 {
        if way.is_multiple_of(2) { STRAIGHT } else { SLANT }
    }

    fn alone(&self, layer: usize, cell: usize, way: usize) -> u64 {
        let beside = |way: usize| self.world.grid.ahead(cell, way, 1).is_some_and(|cell| self.world.crowd(layer, cell) > 0);
        if beside((way + 2) % 8) || beside((way + 6) % 8) { 0 } else { LONE }
    }

    fn trail(&self, slot: usize) -> Vec<(usize, V2, V2)> {
        let grid = &self.world.grid;
        let mut found = Vec::new();
        let (mut later, mut last) = (slot, true);
        while self.seen.get(later).corner != UNSEEN && found.len() < TRAIL {
            let corner = self.seen.get(later).corner as usize;
            let (a, b) = (self.seen.at(corner), self.seen.at(later));
            let (from, to) = (grid.at(a.cell as usize), grid.at(b.cell as usize));
            let turned = if a.layer == b.layer { Some(from) } else { grid.ahead(a.cell as usize, a.way.into(), self.run(a.layer.into())).map(|via| grid.at(via)) };
            found.extend(turned.filter(|_| !last).map(|turned| (b.layer.into(), turned, to)));
            found.extend(turned.filter(|_| a.layer != b.layer).map(|via| (a.layer.into(), from, via)));
            (later, last) = (corner, false);
        }
        found
    }

    fn meets(&self, trail: &[(usize, V2, V2)], layer: Option<usize>, cell: usize, far: i32) -> bool {
        let at = self.world.grid.at(cell);
        trail.iter().any(|&(on, a, b)| layer.is_none_or(|layer| layer == on) && point_to_segment(at, a, b) < f64::from(far))
    }

    fn dives(&mut self, slot: usize, cost: u64, open: &mut Vec<(Spot, u64)>) {
        let spot = self.seen.at(slot);
        let (layer, way) = (usize::from(spot.layer), usize::from(spot.way));
        let run = self.run(layer);
        let Some((at, before)) = self.straight(layer, spot.cell as usize, way, run) else { return };
        if !self.holds_vias(at, way) {
            return;
        }
        let far = f64::from(self.world.style.via_pitch()) / 2.0;
        let shared: u64 = [far, -far].into_iter().map(|far| u64::from(self.world.via_crowd(aside(self.world.grid.at(at), way, far)))).sum();
        let Some(shared) = self.field.price.of(shared * 4) else { return };
        let base = dive_price(self.world) + before + shared + run as u64 * Seeker::step_price(way);
        for next in (0..self.world.layers()).filter(|&next| next != layer) {
            for (onward, left) in [(way, spot.left), ((way + 4) % 8, !spot.left)] {
                let steps = self.run(next);
                if let Some((end, after)) = self.straight(next, at, onward, steps) {
                    open.push((Spot { cell: end as u32, layer: next as u8, way: onward as u8, left }, base + after + steps as u64 * Seeker::step_price(onward)));
                }
            }
        }
        open.retain(|&(next, price)| capped(cost + price) < self.seen.cost(next));
        if !open.is_empty() && self.seen.get(slot).dived {
            let trail = self.trail(slot);
            let style = &self.world.style;
            let ring = style.via_ring() + style.via_pitch() / 2 + style.half(layer);
            if self.meets(&trail, None, at, ring) {
                open.clear();
            }
            open.retain(|(end, _)| !self.meets(&trail, Some(end.layer.into()), end.cell as usize, 2 * style.half(end.layer.into()) + style.clearance));
        }
    }

    pub(super) fn find(&mut self, from: &[Gate], to: &[Gate], tolls: &[Vec<u64>; 2], far: &Far, effort: &mut usize) -> Option<Route> {
        let mut open = std::mem::take(self.seen.heap());
        open.clear();
        let found = self.search((from, to), tolls, far, effort, &mut open);
        *self.seen.heap() = open;
        found
    }

    fn search(&mut self, (from, to): (&[Gate], &[Gate]), tolls: &[Vec<u64>; 2], far: &Far, effort: &mut usize, open: &mut Waiting) -> Option<Route> {
        let mut targets: HashMap<Spot, usize> = HashMap::new();
        for (index, gate) in to.iter().enumerate().filter(|&(index, _)| tolls[1][index] < BARRED) {
            let held = targets.entry(gate.spot).or_insert(index);
            if self.units(gate.cost) + tolls[1][index] < self.units(to[*held].cost) + tolls[1][*held] {
                *held = index;
            }
        }
        let field = self.field;
        let goal = |spot: Spot| far.least(&field, spot);
        let mut starts: HashMap<usize, usize> = HashMap::new();
        for (index, gate) in from.iter().enumerate() {
            let (Some(ahead), Some(slot)) = (goal(gate.spot).filter(|_| tolls[0][index] < BARRED), self.seen.slot(gate.spot)) else { continue };
            let cost = capped(self.units(gate.cost) + tolls[0][index]);
            if cost < self.seen.get(slot).cost {
                self.seen.set(slot, Seen { cost, from: UNSEEN, corner: UNSEEN, dive: false, dived: false, waits: true });
                starts.insert(slot, index);
                open.push(entry(u64::from(cost) + ahead, slot, false));
            }
        }
        let mut dives = Vec::new();
        let bend = self.units(f64::from(BEND));
        while let Some(Reverse(first)) = open.pop() {
            let packed = !(first as u32);
            let (slot, arrived) = ((packed >> 1) as usize, packed & 1 == 1);
            let spot = self.seen.at(slot);
            if arrived {
                return Some(self.walk(slot, &starts, targets[&spot]));
            }
            if !self.seen.take(slot) {
                continue;
            }
            let cost = u64::from(self.seen.get(slot).cost);
            *effort = effort.checked_sub(1)?;
            if effort.is_multiple_of(POLLED) && field.pace.is_over() {
                return None;
            }
            if let Some(&gate) = targets.get(&spot) {
                let total = cost + self.units(to[gate].cost) + tolls[1][gate];
                open.push(entry(total, slot, true));
            }
            let layer = usize::from(spot.layer);
            for turn in [0, 1, WAYS.len() - 1] {
                let way = (usize::from(spot.way) + turn) % WAYS.len();
                let steps = if turn == 0 { 1 } else { self.steps(self.world.style.pitch(layer)) };
                let Some((cell, toll)) = self.straight(layer, spot.cell as usize, way, steps) else { continue };
                let price = steps as u64 * Seeker::step_price(way) + if turn == 0 { self.alone(layer, cell, way) } else { bend } + toll;
                self.reach(Spot { cell: cell as u32, way: way as u8, ..spot }, slot, cost + price, false, open, &goal);
            }
            dives.clear();
            self.dives(slot, cost, &mut dives);
            for &(next, price) in &dives {
                self.reach(next, slot, cost + price, true, open, &goal);
            }
        }
        None
    }

    fn reach(&mut self, spot: Spot, from: usize, cost: u64, dive: bool, open: &mut Waiting, goal: &impl Fn(Spot) -> Option<u64>) {
        let Some(ahead) = goal(spot) else { return };
        let Some(slot) = self.seen.slot(spot) else { return };
        let cost = capped(cost);
        if cost < self.seen.get(slot).cost {
            let before = self.seen.get(from);
            let onward = !dive && before.corner != UNSEEN && self.seen.at(from).way == spot.way;
            let corner = if onward { before.corner } else { from as u32 };
            self.seen.set(slot, Seen { cost, from: from as u32, corner, dive, dived: dive || before.dived, waits: true });
            open.push(entry(u64::from(cost) + ahead, slot, false));
        }
    }

    fn walk(&self, end: usize, starts: &HashMap<usize, usize>, to: usize) -> Route {
        let mut spots = vec![self.seen.at(end)];
        let mut start = end;
        for (slot, before) in self.seen.back(end).zip(self.seen.back(end).skip(1)) {
            let old = self.seen.at(before);
            if self.seen.get(slot).dive {
                let at = self.world.grid.ahead(old.cell as usize, old.way.into(), self.run(old.layer.into())).expect("the search went there") as u32;
                spots.push(Spot { cell: at, ..self.seen.at(slot) });
                spots.push(Spot { cell: at, ..old });
            }
            spots.push(old);
            start = before;
        }
        spots.reverse();
        Route { from: starts[&start], to, spots }
    }
}
