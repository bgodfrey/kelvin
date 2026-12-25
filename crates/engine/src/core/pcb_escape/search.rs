use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

use crate::geom::V2;

use super::field::Field;
use super::lattice::FREE;
use super::problem::{Problem, SURFACE, Want};
use super::ring::{Leg, Ring, octile};

const PASSES: usize = 8;
const COST_BITS: u32 = 44;
const NODE_BITS: u32 = 32;
const NOWHERE: u32 = u32::MAX;
const UNIT: i64 = 100;
const BREADTH: usize = 8;
const TRADES: usize = 1;
const EFFORT: usize = 30_000_000;
const PARTED: i64 = 6;

#[derive(Clone, Copy)]
struct Prices {
    dive: i64,
    bend: i64,
    cross: i64,
}

pub(crate) type Path = Vec<u32>;

#[derive(Clone, Copy)]
struct Seen {
    turn: u32,
    cost: i64,
    from: u32,
}

fn entry(total: i64, cost: i64, node: usize, stage: Stage) -> Reverse<u128> {
    let kept = (1_u128 << COST_BITS) - 1;
    Reverse((total as u128) << (COST_BITS + NODE_BITS + 2) | (kept - cost as u128) << (NODE_BITS + 2) | (node as u128) << 2 | stage as u128)
}

fn read(entry: u128) -> (i64, i64, usize, Stage) {
    let (costs, nodes) = ((1_u128 << COST_BITS) - 1, (1_u128 << NODE_BITS) - 1);
    let stage = [Stage::Out, Stage::Exit, Stage::Path][(entry & 3) as usize];
    let cost = costs - (entry >> (NODE_BITS + 2) & costs);
    ((entry >> (COST_BITS + NODE_BITS + 2)) as i64, cost as i64, (entry >> 2 & nodes) as usize, stage)
}

#[derive(Clone, Copy)]
enum Stage {
    Out,
    Exit,
    Path,
}

pub(crate) struct Search<'a> {
    problem: &'a Problem,
    field: &'a Field,
    ring: Ring,
    prices: Prices,
    starts: &'a [Vec<usize>],
    used: Vec<bool>,
    beside: Vec<u32>,
    seen: Vec<Seen>,
    turn: u32,
    effort: usize,
    exits: Vec<Option<usize>>,
    legs: Vec<Vec<(usize, Leg)>>,
    stirred: Vec<bool>,
    laid: Vec<u32>,
    settled: HashMap<(usize, usize), (u32, u32)>,
    pub(crate) paths: Vec<Option<Path>>,
}

impl<'a> Search<'a> {
    pub(crate) fn new(problem: &'a Problem, field: &'a Field, starts: &'a [Vec<usize>], paths: Vec<Option<Path>>) -> Search<'a> {
        let step = i64::from(problem.rules.step()) / UNIT;
        let pitch = i64::from(problem.pitch) / UNIT;
        let count = field.len();
        let mut search = Search {
            problem,
            field,
            ring: Ring::new(problem.pads().grown(problem.margin)),
            prices: Prices { dive: 2 * pitch, bend: step, cross: 6 * pitch },
            starts,
            used: vec![false; count],
            beside: vec![0; count],
            seen: vec![Seen { turn: 0, cost: 0, from: NOWHERE }; count],
            turn: 0,
            effort: EFFORT,
            exits: vec![None; problem.pins.len()],
            legs: vec![Vec::new(); problem.layers()],
            stirred: vec![true; problem.pins.len()],
            laid: vec![0; problem.pins.len()],
            settled: HashMap::new(),
            paths: vec![None; problem.pins.len()],
        };
        for (pin, path) in paths.into_iter().enumerate() {
            if let Some(path) = path {
                search.lay(pin, path);
            }
        }
        search
    }

    fn toward(&self, pin: usize) -> V2 {
        match self.problem.pins[pin].want {
            Want::Leave { toward } => toward,
            _ => unreachable!("only a pin that leaves has a path"),
        }
    }

    fn lay(&mut self, pin: usize, path: Path) {
        let exit = path[path.len() - 1] as usize;
        for &node in &path {
            self.used[node as usize] = true;
        }
        let leg = self.ring.leg(self.field.at(exit), self.toward(pin));
        self.legs[self.field.layer_of(exit)].push((pin, leg));
        self.exits[pin] = Some(exit);
        self.paths[pin] = Some(path);
    }

    fn lift(&mut self, pin: usize) {
        if let Some(exit) = self.exits[pin].take() {
            self.legs[self.field.layer_of(exit)].retain(|&(other, _)| other != pin);
        }
        for node in self.paths[pin].take().into_iter().flatten() {
            self.used[node as usize] = false;
        }
    }

    fn mark_beside(&mut self, mate: usize) -> bool {
        let Some(path) = &self.paths[mate] else { return false };
        for &node in path {
            for (next, _) in self.field.neighbours(node as usize) {
                self.beside[next] = self.turn;
            }
        }
        true
    }

    fn order_price(&self, pin: usize, node: usize) -> i64 {
        let layer = self.field.layer_of(node);
        let exit = self.field.at(node);
        let leg = self.ring.leg(exit, self.toward(pin));
        let crossed = self.legs[layer].iter().filter(|&&(other, held)| other != pin && self.ring.crosses(leg, held)).count() as i64;
        let mate = self.problem.pins[pin].mate.and_then(|mate| self.exits[mate]);
        let parted = mate.map_or(0, |mate| self.parted_price(node, mate));
        self.prices.cross * crossed + parted
    }

    fn parted_price(&self, a: usize, b: usize) -> i64 {
        if self.field.layer_of(a) != self.field.layer_of(b) {
            return 2 * PARTED * self.prices.cross;
        }
        let apart = octile(self.field.at(a), self.field.at(b));
        if apart <= i64::from(self.problem.pitch) { 0 } else { PARTED * self.prices.cross + apart / UNIT }
    }

    fn beyond(&self, pin: usize, node: usize) -> i64 {
        self.ring.outside(self.field.at(node), self.toward(pin)) / UNIT
    }

    fn dive_price(&self, start: usize) -> i64 {
        if self.field.layer_of(start) == SURFACE { 0 } else { self.prices.dive }
    }

    fn bend_price(&self, before: u32, here: V2, there: V2) -> i64 {
        if before == NOWHERE {
            return 0;
        }
        let before = self.field.at(before as usize);
        if (before.x == here.x) == (here.x == there.x) { 0 } else { self.prices.bend }
    }

    fn find(&mut self, pin: usize, ceiling: i64, only: Option<usize>) -> Option<Path> {
        let toward = self.toward(pin);
        let net = self.problem.pins[pin].net;
        let (field, starts) = (self.field, self.starts);
        self.turn += 1;
        let coupled = self.problem.pins[pin].mate.is_some_and(|mate| self.mark_beside(mate));
        let goal = |at: V2| octile(at, toward) / UNIT;
        let mut open = BinaryHeap::new();
        let (part, parts) = (self.turn as usize, self.legs.len().div_ceil(BREADTH));
        let allowed = |layer: usize| only.map_or(layer == SURFACE || (layer + part).is_multiple_of(parts), |only| layer == only);
        for &node in starts[pin].iter().filter(|&&node| allowed(field.layer_of(node))) {
            let cost = self.dive_price(node);
            self.seen[node] = Seen { turn: self.turn, cost, from: NOWHERE };
            open.push(entry(cost + goal(field.at(node)), cost, node, Stage::Path));
        }
        while let Some(Reverse(next)) = open.pop() {
            let (total, cost, at, stage) = read(next);
            self.effort = self.effort.saturating_sub(1);
            if total >= ceiling {
                return None;
            }
            match stage {
                Stage::Out => return Some(self.walk(at)),
                Stage::Exit => {
                    open.push(entry(total + self.order_price(pin, at), cost, at, Stage::Out));
                    continue;
                }
                Stage::Path => (),
            }
            let seen = self.seen[at];
            if cost > seen.cost {
                continue;
            }
            let own = field.owner(at) == net;
            if !own && field.is_exit(at) {
                open.push(entry(cost + self.beyond(pin, at), cost, at, Stage::Exit));
                continue;
            }
            let here = field.at(at);
            for (next, way) in field.neighbours(at) {
                let owner = field.owner(next);
                let legal = (owner == FREE || own && owner == net) && (way == FREE || own && way == net);
                if !legal || self.used[next] {
                    continue;
                }
                let there = field.at(next);
                let length = (i64::from(there.x - here.x).abs() + i64::from(there.y - here.y).abs()) / UNIT;
                let alone = if coupled && self.beside[next] != self.turn { length / 2 } else { 0 };
                let reached = cost + length + alone + self.bend_price(seen.from, here, there);
                let known = &mut self.seen[next];
                if known.turn != self.turn || reached < known.cost {
                    *known = Seen { turn: self.turn, cost: reached, from: at as u32 };
                    open.push(entry(reached + goal(there), reached, next, Stage::Path));
                }
            }
        }
        None
    }

    fn walk(&self, end: usize) -> Path {
        let mut path = vec![end as u32];
        let mut from = self.seen[end].from;
        while from != NOWHERE {
            path.push(from);
            from = self.seen[from as usize].from;
        }
        path.reverse();
        path
    }

    fn route(&mut self, pin: usize, ceiling: i64, only: Option<usize>) -> bool {
        let found = self.find(pin, ceiling, only);
        let routed = found.is_some();
        if let Some(path) = found {
            self.lay(pin, path);
        }
        routed
    }

    pub(crate) fn greedy(&mut self) {
        let middle = self.problem.middle();
        let mut waiting: Vec<usize> = (0..self.paths.len()).filter(|&pin| self.paths[pin].is_none() && !self.starts[pin].is_empty()).collect();
        waiting.sort_by_key(|&pin| (Reverse(octile(self.problem.pins[pin].at, middle)), pin));
        for pin in waiting {
            self.route(pin, i64::MAX, None);
        }
    }

    fn price_of(&self, pin: usize) -> i64 {
        let (Some(path), Some(exit)) = (&self.paths[pin], self.exits[pin]) else { return 0 };
        let points: Vec<V2> = path.iter().map(|&node| self.field.at(node as usize)).collect();
        let length: i64 = points.windows(2).map(|pair| i64::from(pair[1].x - pair[0].x).abs() + i64::from(pair[1].y - pair[0].y).abs()).sum();
        let bends: i64 = path.windows(2).zip(&points[2.min(points.len())..]).zip(&points[1..]).map(|((pair, &there), &here)| self.bend_price(pair[0], here, there)).sum();
        self.dive_price(path[0] as usize) + length / UNIT + bends + self.beyond(pin, exit) + self.order_price(pin, exit)
    }

    fn trade(&mut self, pins: &[usize], only: Option<usize>) -> bool {
        if self.effort == 0 {
            return false;
        }
        let sum = |search: &Search| -> i64 { pins.iter().map(|&pin| search.price_of(pin)).sum() };
        let before = sum(self);
        let old: Vec<Option<(usize, Leg)>> = pins.iter().map(|&pin| self.place_of(pin)).collect();
        let held: Vec<Option<Path>> = pins.iter().map(|&pin| self.paths[pin].clone()).collect();
        for &pin in pins {
            self.lift(pin);
        }
        if pins.iter().all(|&pin| self.route(pin, before, only)) && sum(self) < before {
            for (&pin, old) in pins.iter().zip(old) {
                self.laid[pin] += 1;
                let new = self.place_of(pin);
                old.into_iter().chain(new).for_each(|(layer, leg)| self.stir(layer, leg));
            }
            return true;
        }
        for &pin in pins {
            self.lift(pin);
        }
        for (&pin, path) in pins.iter().zip(held) {
            self.lay(pin, path.expect("a traded pin has a path"));
        }
        false
    }

    fn place_of(&self, pin: usize) -> Option<(usize, Leg)> {
        let exit = self.exits[pin]?;
        Some((self.field.layer_of(exit), self.ring.leg(self.field.at(exit), self.toward(pin))))
    }

    fn stir(&mut self, layer: usize, leg: Leg) {
        for &(other, held) in &self.legs[layer] {
            self.stirred[other] |= self.ring.crosses(leg, held);
        }
    }

    pub(crate) fn improve(&mut self) {
        for _ in 0..PASSES {
            let mut better = false;
            for pin in 0..self.paths.len() {
                let try_again = std::mem::take(&mut self.stirred[pin]) && self.paths[pin].is_some();
                better |= try_again && self.trade(&[pin], None);
            }
            if !better {
                break;
            }
        }
    }

    pub(crate) fn couple(&mut self) {
        for a in 0..self.paths.len() {
            let Some(b) = self.problem.pins[a].mate.filter(|&b| b > a) else { continue };
            if self.is_apart(a, b) {
                for layer in 0..self.legs.len() {
                    if !self.trade(&[a, b], Some(layer)) {
                        self.trade(&[b, a], Some(layer));
                    }
                }
            }
        }
    }

    fn is_apart(&self, a: usize, b: usize) -> bool {
        let (Some(a), Some(b)) = (self.exits[a], self.exits[b]) else { return false };
        self.parted_price(a, b) > 0
    }

    pub(crate) fn pairs(&self) -> (usize, usize) {
        let mates = (0..self.paths.len()).filter_map(|a| self.problem.pins[a].mate.filter(|&b| b > a).map(|b| (a, b)));
        let out: Vec<(usize, usize)> = mates.filter(|&(a, b)| self.exits[a].is_some() && self.exits[b].is_some()).collect();
        (out.iter().filter(|&&(a, b)| !self.is_apart(a, b)).count(), out.len())
    }

    pub(crate) fn uncross(&mut self) -> bool {
        let mut better = false;
        for layer in 0..self.legs.len() {
            let mut left = TRADES * self.legs[layer].len();
            for (a, b) in self.crossing(layer) {
                let still = self.leg_of(a, layer).zip(self.leg_of(b, layer)).is_some_and(|(a, b)| self.ring.crosses(a, b));
                let laid = (self.laid[a], self.laid[b]);
                if left == 0 || !still || self.settled.get(&(a, b)) == Some(&laid) {
                    continue;
                }
                left -= 1;
                if self.trade(&[a, b], None) || self.trade(&[b, a], None) {
                    better = true;
                } else {
                    self.settled.insert((a, b), laid);
                }
            }
        }
        better
    }

    fn leg_of(&self, pin: usize, layer: usize) -> Option<Leg> {
        self.legs[layer].iter().find(|&&(other, _)| other == pin).map(|&(_, leg)| leg)
    }

    fn crossing(&self, layer: usize) -> Vec<(usize, usize)> {
        let legs = &self.legs[layer];
        let pairs = legs.iter().enumerate().flat_map(|(index, a)| legs[index + 1..].iter().map(move |b| (a, b)));
        pairs.filter(|(a, b)| self.ring.crosses(a.1, b.1)).map(|(a, b)| (a.0, b.0)).collect()
    }

    pub(crate) fn crossings(&self) -> usize {
        (0..self.legs.len()).map(|layer| self.crossing(layer).len()).sum()
    }
}
