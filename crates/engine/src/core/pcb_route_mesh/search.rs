use rustc_hash::{FxHashMap, FxHashSet};

use crate::pcb::layer_direction::{Pace, Tolls};

use super::super::job::Job;
use super::blind::Blind;
use super::distance::Distance;
use super::heap::RadixHeap;
use super::lattice::{DX, DY, Lattice, SIDE, TILE_NODES};
use super::pours::{MARKS, Toll};
use super::stubs::Stub;
use super::walls::{OPEN, Walls};

pub(super) const STEP: u32 = 100;
pub(super) const DIAGONAL: u32 = 141;
const UNCOUPLED: u32 = 105;
const HARD_TURN: u32 = 400;
const NECK: u32 = 200;
const SMALL: u32 = 800;
const START: u8 = 255;
const MANY: u32 = 4;
const LOOK_BACK: [usize; 2] = [3_000, 300_000];
const LONG: usize = 1_000_000;
const BESIDE: i32 = 2;

#[derive(Clone, Copy, Debug)]
pub(super) struct Bounds {
    pub(super) low: (i32, i32),
    pub(super) high: (i32, i32),
}

impl Bounds {
    pub(super) fn at(x: i32, y: i32) -> Bounds {
        Bounds { low: (x, y), high: (x, y) }
    }

    pub(super) fn with(self, other: Bounds) -> Bounds {
        Bounds { low: (self.low.0.min(other.low.0), self.low.1.min(other.low.1)), high: (self.high.0.max(other.high.0), self.high.1.max(other.high.1)) }
    }

    pub(super) fn grown(self, by: i32) -> Bounds {
        Bounds { low: (self.low.0 - by, self.low.1 - by), high: (self.high.0 + by, self.high.1 + by) }
    }

    pub(super) fn span(self) -> i32 {
        (self.high.0 - self.low.0).max(self.high.1 - self.low.1)
    }

    pub(super) fn holds(self, x: i32, y: i32) -> bool {
        x >= self.low.0 && y >= self.low.1 && x <= self.high.0 && y <= self.high.1
    }

    pub(super) fn meets(self, other: Bounds) -> bool {
        self.low.0 <= other.high.0 && other.low.0 <= self.high.0 && self.low.1 <= other.high.1 && other.low.1 <= self.high.1
    }

    pub(super) fn within(self, lattice: &Lattice) -> Bounds {
        Bounds { low: (self.low.0.max(0), self.low.1.max(0)), high: (self.high.0.min(lattice.nx as i32 - 1), self.high.1.min(lattice.ny as i32 - 1)) }
    }

    pub(super) fn apart(self, other: Bounds) -> i32 {
        (self.low.0 - other.high.0).max(other.low.0 - self.high.0).max(0) + (self.low.1 - other.high.1).max(other.low.1 - self.high.1).max(0)
    }
}

pub(super) struct Terrain<'a> {
    pub(super) lattice: &'a Lattice,
    pub(super) walls: &'a Walls,
    pub(super) crowd: [&'a [u8]; 2],
    pub(super) history: &'a [u16],
    pub(super) returns: &'a [u16],
    pub(super) dues: [Option<Toll<'a>>; MARKS],
    pub(super) layer_cost: &'a [u32],
    pub(super) tolls: &'a [Tolls],
    pub(super) allowed: u32,
    pub(super) net: u16,
    pub(super) present: u32,
    pub(super) job: &'a Job,
    pub(super) via_cost: u32,
    pub(super) lone: u32,
    pub(super) soft: u32,
    pub(super) beside_mate: Option<&'a FxHashSet<u32>>,
}

#[derive(Clone, Copy)]
pub(super) struct Errand<'a> {
    pub(super) sources: &'a [(u32, u32)],
    pub(super) goals: &'a [u32],
    pub(super) doors: &'a FxHashMap<u32, u32>,
    pub(super) pool: &'a [u32],
    pub(super) window: Bounds,
    pub(super) lands: &'a dyn Fn(u32) -> bool,
    pub(super) via_clear: &'a dyn Fn(i32, i32) -> bool,
}

const GOAL: u8 = 1;
const DOOR: u8 = 2;
const SETTLED: u8 = 4;
const THROUGH: u32 = 1 << 31;
pub(super) const MOST_NODES: usize = THROUGH as usize;
const LOOK_UP: usize = 1 << 14;

#[derive(Clone, Copy)]
struct Cell {
    cost: u32,
    from: u8,
    mark: u8,
}

const FRESH: Cell = Cell { cost: u32::MAX, from: START, mark: 0 };

impl Cell {
    fn improve(&mut self, heap: &mut RadixHeap, node: u32, cost: u32, from: u8, left: impl FnOnce() -> u32) {
        if cost < self.cost {
            (self.cost, self.from) = (cost, from);
            self.mark &= !SETTLED;
            heap.push(cost.saturating_add(left()), node);
        }
    }
}

struct TooLong;

struct Cells {
    pages: Vec<(u32, u32)>,
    cells: Vec<Cell>,
    used: u32,
    epoch: u32,
}

impl Cells {
    fn over(lattice: &Lattice) -> Cells {
        Cells { pages: vec![(0, 0); lattice.nodes() / TILE_NODES], cells: Vec::new(), used: 0, epoch: 0 }
    }

    fn renew(&mut self) {
        self.used = 0;
        self.epoch += 1;
    }

    fn at(&mut self, node: u32) -> &mut Cell {
        let index = self.index(node);
        &mut self.cells[index]
    }

    #[inline(always)]
    fn index(&mut self, node: u32) -> usize {
        let tile = node as usize / TILE_NODES;
        let (epoch, start) = self.pages[tile];
        let start = if epoch == self.epoch { start } else { self.open(tile) };
        start as usize + node as usize % TILE_NODES
    }

    #[cold]
    fn open(&mut self, tile: usize) -> u32 {
        let start = self.used;
        self.pages[tile] = (self.epoch, start);
        self.used += TILE_NODES as u32;
        if self.cells.len() < self.used as usize {
            self.cells.resize(self.used as usize, FRESH);
        } else {
            self.cells[start as usize..self.used as usize].fill(FRESH);
        }
        start
    }
}

pub(super) struct Scratch {
    front: Cells,
    back: Cells,
    heap: RadixHeap,
    distance: Distance,
    pub(super) expanded: usize,
}

impl Scratch {
    pub(super) fn new(lattice: &Lattice) -> Scratch {
        Scratch { front: Cells::over(lattice), back: Cells::over(lattice), heap: RadixHeap::new(), distance: Distance::unset(), expanded: 0 }
    }

    pub(super) fn find(&mut self, terrain: &Terrain<'_>, errand: &Errand<'_>) -> Option<Vec<u32>> {
        let mut distance = std::mem::replace(&mut self.distance, Distance::unset());
        let found = if errand.pool.is_empty() {
            let mut found = Err(TooLong);
            for (back, most) in LOOK_BACK.into_iter().zip([LONG, usize::MAX]) {
                if found.is_err() {
                    let open = self.look_back(terrain, errand, &mut distance, back);
                    found = if open { self.reach(terrain, errand, &distance, most) } else { Ok(None) };
                }
            }
            found.unwrap_or(None)
        } else {
            let lattice = terrain.lattice;
            distance.start(errand.window, home(lattice, errand), terrain.least_hole(), &terrain.paces());
            errand.goals.iter().chain(errand.doors.keys()).chain(errand.pool).for_each(|&node| distance.seed(lattice, node, 0));
            distance.spread();
            self.reach(terrain, errand, &distance, usize::MAX).unwrap_or(None)
        };
        self.distance = distance;
        found
    }

    fn reach(&mut self, terrain: &Terrain<'_>, errand: &Errand<'_>, distance: &Distance, most: usize) -> Result<Option<Vec<u32>>, TooLong> {
        let lattice = terrain.lattice;
        let window = errand.window;
        let last = self.expanded.saturating_add(most);
        self.front.renew();
        self.heap.clear();
        let left = |layer: usize, x: i32, y: i32| distance.left(layer, x, y);
        let inside = |node: u32| {
            let (layer, x, y) = lattice.split(node);
            window.holds(x, y).then(|| (node, left(layer, x, y)))
        };
        for (goal, _) in errand.goals.iter().copied().filter_map(inside) {
            self.front.at(goal).mark |= GOAL;
        }
        for (door, _) in errand.doors.keys().copied().filter_map(inside) {
            self.front.at(door).mark |= DOOR;
        }
        for &(source, cost) in errand.sources {
            if let Some((source, left)) = inside(source) {
                self.front.at(source).improve(&mut self.heap, source, cost, START, || left);
            }
        }
        while let Some((_, node)) = self.heap.pop() {
            if node & THROUGH != 0 {
                return Ok(Some(self.trace(lattice, node ^ THROUGH)));
            }
            let (layer, x, y) = lattice.split(node);
            let index = self.front.index(node);
            let cell = &mut self.front.cells[index];
            let Cell { cost, from, mark } = *cell;
            if mark & SETTLED != 0 {
                continue;
            }
            cell.mark |= SETTLED;
            if mark & GOAL != 0 || (errand.lands)(node) {
                return Ok(Some(self.trace(lattice, node)));
            }
            if mark & DOOR != 0 {
                self.heap.push(cost.saturating_add(errand.doors[&node]), node | THROUGH);
            }
            self.expanded += 1;
            if self.expanded.is_multiple_of(LOOK_UP) && terrain.job.cancelled() {
                return Ok(None);
            }
            if self.expanded > last {
                return Err(TooLong);
            }
            if terrain.allowed >> layer & 1 == 1 {
                let interior = (1..SIDE - 1).contains(&(x as usize % SIDE)) && (1..SIDE - 1).contains(&(y as usize % SIDE))
                    && x > window.low.0 && x < window.high.0 && y > window.low.1 && y < window.high.1;
                let mut directions = if from < 8 { 0b1100_0111u8.rotate_left(u32::from(from)) } else { u8::MAX };
                while directions != 0 {
                    let direction = directions.trailing_zeros() as u8;
                    directions &= directions - 1;
                    let turn = if from >= 8 || direction == from { 0 } else if (direction ^ from) & 1 != 0 { terrain.soft } else { HARD_TURN };
                    let (dx, dy) = (DX[direction as usize], DY[direction as usize]);
                    let (tx, ty) = (x + dx, y + dy);
                    let (next, at) = if interior {
                        let delta = dx + dy * SIDE as i32;
                        (node.wrapping_add_signed(delta), index.wrapping_add_signed(delta as isize))
                    } else {
                        if !window.holds(tx, ty) {
                            continue;
                        }
                        let next = lattice.node(layer, tx, ty);
                        (next, self.front.index(next))
                    };
                    let base = if direction % 2 == 0 { STEP } else { DIAGONAL };
                    let reached = cost.saturating_add(base * terrain.layer_cost[layer] / STEP + terrain.tolls[layer][usize::from(direction)] + turn);
                    let cell = &mut self.front.cells[at];
                    if cell.cost <= reached {
                        continue;
                    }
                    let Some(ground) = terrain.ground(next) else { continue };
                    let reached = reached.saturating_add(ground);
                    if cell.cost <= reached {
                        continue;
                    }
                    let alone = if terrain.lone != 0 && alone(lattice, terrain.crowd[0], next, usize::from(direction)) { base * terrain.lone / STEP } else { 0 };
                    let exposed = if terrain.beside_mate.is_some_and(|nodes| !nodes.contains(&next)) { base * UNCOUPLED / STEP } else { 0 };
                    cell.improve(&mut self.heap, next, reached.saturating_add(alone + exposed), direction, || left(layer, tx, ty));
                }
            }
            if from < 8 || from == START {
                self.dive(terrain, errand, (layer, x, y), cost, distance);
            }
            if !lattice.blinds.is_empty() {
                let before = (8..START).contains(&from).then(|| usize::from(from - 8));
                self.sink(terrain, errand, (layer, x, y), (before, cost), distance);
            }
        }
        Ok(None)
    }

    fn look_back(&mut self, terrain: &Terrain<'_>, errand: &Errand<'_>, distance: &mut Distance, most: usize) -> bool {
        let lattice = terrain.lattice;
        self.back.renew();
        self.heap.clear();
        let seeds = errand.goals.iter().map(|&goal| (goal, 0)).chain(errand.doors.iter().map(|(&door, &cost)| (door, cost)));
        for (node, cost) in seeds {
            let (_, x, y) = lattice.split(node);
            if errand.window.holds(x, y) {
                self.fall_back(node, cost, GOAL);
            }
        }
        let mut settled: Vec<(u32, u32)> = Vec::new();
        while settled.len() < most {
            if settled.len() % LOOK_UP == LOOK_UP - 1 && terrain.job.cancelled() {
                return false;
            }
            let Some((cost, node)) = self.heap.pop() else { break };
            let cell = self.back.at(node);
            if cost > cell.cost {
                continue;
            }
            let goal = std::mem::replace(&mut cell.from, SETTLED) == GOAL;
            settled.push((node, cost));
            self.step_back(terrain, errand.window, node, cost, goal);
        }
        let sealed = settled.len() < most && !errand.sources.iter().any(|&(source, _)| self.back.at(source).from == SETTLED);
        distance.start(errand.window, home(lattice, errand), terrain.least_hole(), &terrain.paces());
        while let Some((cost, node)) = self.heap.pop() {
            if self.back.at(node).from != SETTLED {
                distance.seed(lattice, node, cost);
            }
        }
        distance.spread();
        settled.into_iter().for_each(|(node, cost)| distance.seed(lattice, node, cost));
        !sealed
    }

    fn step_back(&mut self, terrain: &Terrain<'_>, window: Bounds, node: u32, cost: u32, goal: bool) {
        let lattice = terrain.lattice;
        let (layer, x, y) = lattice.split(node);
        let ground = terrain.ground(node);
        if let Some(ground) = ground.filter(|_| terrain.allowed >> layer & 1 == 1) {
            for direction in 0..8 {
                let (tx, ty) = (x - DX[direction], y - DY[direction]);
                if window.holds(tx, ty) {
                    let base = if direction % 2 == 0 { STEP } else { DIAGONAL };
                    self.fall_back(lattice.node(layer, tx, ty), cost.saturating_add(base * terrain.layer_cost[layer] / STEP + terrain.tolls[layer][direction] + ground), START);
                }
            }
        }
        let spot = lattice.spot(x, y);
        if let Some((hole, _)) = terrain.hole(spot).filter(|_| goal || (ground.is_some() && terrain.allowed >> layer & 1 == 1)) {
            for other in (0..lattice.layers.len()).filter(|&other| other != layer) {
                self.fall_back(lattice.node(other, x, y), cost.saturating_add(terrain.via_cost + hole), START);
            }
        }
        for (blind, hole) in terrain.sinks(spot, layer) {
            for other in blind.layers().filter(|&other| other != layer) {
                self.fall_back(lattice.node(other, x, y), cost.saturating_add(hole), START);
            }
        }
    }

    fn fall_back(&mut self, node: u32, cost: u32, from: u8) {
        let cell = self.back.at(node);
        if cost < cell.cost && cell.from != SETTLED {
            (cell.cost, cell.from) = (cost, from);
            self.heap.push(cost, node);
        }
    }

    fn dive(&mut self, terrain: &Terrain<'_>, errand: &Errand<'_>, (layer, x, y): (usize, i32, i32), cost: u32, distance: &Distance) {
        let lattice = terrain.lattice;
        let spot = lattice.spot(x, y);
        let Some((hole, _)) = terrain.hole(spot).filter(|_| (errand.via_clear)(x, y)) else { return };
        let cost = cost.saturating_add(terrain.via_cost + hole);
        for other in (0..lattice.layers.len()).filter(|&other| other != layer) {
            let node = lattice.node(other, x, y);
            let cell = self.front.at(node);
            if cell.cost <= cost {
                continue;
            }
            let goal = cell.mark & (GOAL | DOOR) != 0 || (errand.lands)(node);
            if goal || (terrain.allowed >> other & 1 == 1 && terrain.can_enter(node as usize)) {
                cell.improve(&mut self.heap, node, cost, 8 + layer as u8, || distance.left(other, x, y));
            }
        }
    }

    fn sink(&mut self, terrain: &Terrain<'_>, errand: &Errand<'_>, (layer, x, y): (usize, i32, i32), (before, cost): (Option<usize>, u32), distance: &Distance) {
        let lattice = terrain.lattice;
        let spot = lattice.spot(x, y);
        let above = before.map(|before| (before, terrain.bore(spot, before, layer).and_then(|(_, hole)| lattice.blind(hole))));
        if above.is_some_and(|(before, blind)| blind.is_none_or(|blind| !blind.ends(before, layer))) || !(errand.via_clear)(x, y) {
            return;
        }
        for (blind, hole) in terrain.sinks(spot, layer).filter(|(blind, _)| before.is_none_or(|before| blind.follows(before, layer))) {
            let cost = cost.saturating_add(hole);
            for other in blind.layers().filter(|&other| other != layer) {
                let node = lattice.node(other, x, y);
                let cell = self.front.at(node);
                if cell.cost <= cost {
                    continue;
                }
                let goal = cell.mark & (GOAL | DOOR) != 0 || (errand.lands)(node);
                let stacks = blind.ends(layer, other) && lattice.blinds.iter().any(|next| next.follows(layer, other));
                if goal || stacks || (terrain.allowed >> other & 1 == 1 && terrain.can_enter(node as usize)) {
                    cell.improve(&mut self.heap, node, cost, 8 + layer as u8, || distance.left(other, x, y));
                }
            }
        }
    }

    fn trace(&mut self, lattice: &Lattice, end: u32) -> Vec<u32> {
        let mut path = vec![end];
        loop {
            let node = path[path.len() - 1];
            let (layer, x, y) = lattice.split(node);
            path.push(match self.front.at(node).from {
                START => break,
                from @ 0..8 => lattice.node(layer, x - DX[from as usize], y - DY[from as usize]),
                from => lattice.node(usize::from(from - 8), x, y),
            });
        }
        path.reverse();
        path
    }
}

fn home(lattice: &Lattice, errand: &Errand<'_>) -> Option<usize> {
    let mut layers = errand.goals.iter().chain(errand.doors.keys()).chain(errand.pool).map(|&node| lattice.split(node).0);
    let first = layers.next()?;
    layers.all(|layer| layer == first).then_some(first)
}

pub(super) fn alone(lattice: &Lattice, crowd: &[u8], node: u32, direction: usize) -> bool {
    let (layer, x, y) = lattice.split(node);
    let (dx, dy) = (DX[(direction + 2) % 8], DY[(direction + 2) % 8]);
    (1..=BESIDE).flat_map(|far| [far, -far]).all(|far| {
        let (x, y) = (x + dx * far, y + dy * far);
        !lattice.holds(x, y) || crowd[lattice.node(layer, x, y) as usize] == 0
    })
}

impl Terrain<'_> {
    fn paces(&self) -> Vec<Pace> {
        let open = |layer: usize| self.allowed >> layer & 1 == 1;
        if (0..self.tolls.len()).all(|layer| !open(layer) || self.tolls[layer] == [0; 8]) {
            return Vec::new();
        }
        let shut = Pace { across: u32::from(u16::MAX), along: u32::from(u16::MAX), slant: u32::from(u16::MAX) };
        self.tolls.iter().enumerate().map(|(layer, &tolls)| if open(layer) { Pace::new(STEP, DIAGONAL, tolls) } else { shut }).collect()
    }

    fn passes(&self, wall: u16) -> bool {
        wall == OPEN || wall == self.net
    }

    fn pressure(&self, crowd: &[u8], at: usize) -> u32 {
        self.present * u32::from(crowd[at]).min(MANY) + u32::from(self.history[at]) + self.returns.get(at).map_or(0, |&price| u32::from(price))
            + self.dues.iter().flatten().map(|toll| toll.at(self.net, at)).sum::<u32>()
    }

    pub(super) fn through(&self, stub: &Stub, astride: impl Fn(bool, [u32; 2]) -> usize) -> u32 {
        let crowd = self.crowd[usize::from(stub.thin)];
        let pressures = stub.beside.iter().map(|&ends| {
            let [taken, history] = [ends.map(|end| u32::from(crowd[end as usize])), ends.map(|end| u32::from(self.history[end as usize]))].map(|[a, b]| a.min(b));
            let others = if taken > 0 { astride(stub.thin, ends) as u32 } else { 0 };
            self.present * others.min(MANY) + history
        });
        pressures.fold(stub.cost, u32::saturating_add)
    }

    pub(super) fn hole(&self, spot: usize) -> Option<(u32, bool)> {
        let at = self.lattice.nodes() + spot;
        let wide = self.passes(self.walls.via[spot]).then(|| (self.pressure(self.crowd[0], at), false));
        if wide.is_some_and(|(price, _)| price <= SMALL) {
            return wide;
        }
        let small = self.walls.small.as_ref().filter(|small| self.passes(small[spot])).map(|_| (SMALL + self.pressure(self.crowd[1], at), true));
        wide.into_iter().chain(small).min()
    }

    fn sinks(&self, spot: usize, layer: usize) -> impl Iterator<Item = (&Blind, u32)> {
        let kinds = self.lattice.blinds.iter().zip(&self.walls.blinds).enumerate();
        kinds.filter(move |(_, (blind, walls))| blind.holds(layer) && self.passes(walls[spot])).map(move |(at, (blind, _))| {
            (blind, blind.price(self.via_cost) + self.pressure(self.crowd[0], self.lattice.bore(at as u8 + 2, spot)))
        })
    }

    fn least_hole(&self) -> u32 {
        Blind::cheapest(&self.lattice.blinds, self.via_cost)
    }

    pub(super) fn bore(&self, spot: usize, from: usize, to: usize) -> Option<(u32, u8)> {
        let through = self.hole(spot).map(|(price, small)| (self.via_cost + price, u8::from(small)));
        let blinds = self.lattice.blinds.iter().zip(&self.walls.blinds).enumerate().filter(|(_, (blind, walls))| blind.holds(from) && blind.holds(to) && self.passes(walls[spot]));
        through.into_iter().chain(blinds.map(|(at, (blind, _))| {
            let hole = at as u8 + 2;
            (blind.price(self.via_cost) + self.pressure(self.crowd[0], self.lattice.bore(hole, spot)), hole)
        })).min()
    }

    fn can_enter(&self, at: usize) -> bool {
        self.passes(self.walls.track[at]) || self.walls.neck.as_ref().is_some_and(|neck| self.passes(neck[at]))
    }

    fn wide(&self, at: usize) -> Option<u32> {
        self.passes(self.walls.track[at]).then(|| self.pressure(self.crowd[0], at))
    }

    fn thin(&self, at: usize) -> Option<u32> {
        self.walls.neck.as_ref().filter(|neck| self.passes(neck[at])).map(|_| NECK + self.pressure(self.crowd[1], at))
    }

    #[inline(always)]
    fn ground(&self, node: u32) -> Option<u32> {
        let at = node as usize;
        match self.wide(at) {
            Some(wide) if wide <= NECK => Some(wide),
            Some(wide) => Some(self.thin(at).map_or(wide, |thin| thin.min(wide))),
            None => self.thin(at),
        }
    }

    pub(super) fn narrows(&self, node: u32) -> bool {
        let at = node as usize;
        match (self.wide(at), self.thin(at)) {
            (Some(wide), Some(thin)) => thin < wide,
            (wide, _) => wide.is_none(),
        }
    }
}
