use crate::geom::V2;
use crate::pcb::layer_direction::{Pace, Tolls};

use super::grid::{Grid, FREE, TAKEN};
use super::path::{joined, AHEAD, LENGTH, TURNED};
use super::patience::Patience;
use super::queue::Queue;

const DROP: u32 = 1_600;
const UNSEEN: u32 = u32::MAX;
const HERE: u8 = 8;
const DROPPED: u8 = 9;
const CLOSED: u8 = 0x80;

pub(in crate::router) struct Field {
    grid: Grid,
    sheets: Vec<Vec<u8>>,
    drops: Vec<bool>,
    ways: Vec<Option<Tolls>>,
    paces: Vec<Pace>,
    best: Pace,
    reached: Vec<u32>,
    came: Vec<u8>,
    waiting: Queue,
    toward: (i32, i32, usize),
    goal: V2,
    spent: usize,
}

pub(in crate::router) struct Leg {
    pub(in crate::router) layer: usize,
    pub(in crate::router) points: Vec<V2>,
}

impl Field {
    pub(in crate::router) fn new(grid: Grid, sheets: Vec<Vec<u8>>, drops: Vec<bool>, ways: Vec<Option<Tolls>>, goal: V2, goal_layers: impl Fn(usize) -> bool, toward: (V2, usize)) -> Option<Field> {
        let count = grid.cells();
        let (x, y) = grid.split(grid.cell(toward.0)?);
        let states = count * sheets.len();
        let start = grid.cell(goal)?;
        let layers = 0..sheets.len();
        let pace = |tolls: Tolls| Pace::new(LENGTH[0], LENGTH[1], tolls);
        let paces = ways.iter().map(|tolls| pace(tolls.unwrap_or_default())).collect();
        let best = ways.iter().flatten().map(|&tolls| pace(tolls)).reduce(Pace::least).unwrap_or(pace([0; 8]));
        let mut field = Field { grid, sheets, drops, ways, paces, best, reached: vec![UNSEEN; states], came: vec![HERE; states], waiting: Queue::default(), toward: (x, y, toward.1), goal, spent: 0 };
        for layer in layers.filter(|layer| goal_layers(*layer)) {
            field.offer(layer * count + start, 0, HERE);
        }
        Some(field)
    }

    pub(in crate::router) fn spent(&self) -> usize {
        self.spent
    }

    pub(in crate::router) fn is_shut_in(&self) -> bool {
        self.waiting.is_empty()
    }

    fn left(&self, state: usize) -> u32 {
        let count = self.grid.cells();
        let (x, y) = self.grid.split(state % count);
        let (dx, dy) = (x - self.toward.0, y - self.toward.1);
        let moved = self.best.over(dx, dy) + DROP;
        if state / count == self.toward.2 { moved.min(self.paces[state / count].over(dx, dy)) } else { moved }
    }

    fn offer(&mut self, state: usize, reached: u32, came: u8) {
        if reached < self.reached[state] {
            self.reached[state] = reached;
            self.came[state] = came;
            self.waiting.push(reached + self.left(state), reached, state as u32);
        }
    }

    fn open(&self, layer: usize, cell: usize) -> bool {
        self.sheets[layer][cell] != TAKEN
    }

    fn grown_to(&mut self, wanted: &[usize], effort: usize, patience: &Patience) -> bool {
        let count = self.grid.cells();
        let mut spent = 0;
        while !wanted.iter().any(|state| self.came[*state] & CLOSED != 0) {
            let Some((reached, state)) = self.waiting.pop() else { return false };
            let state = state as usize;
            if reached != self.reached[state] || self.came[state] & CLOSED != 0 {
                continue;
            }
            spent += 1;
            self.spent += 1;
            let came = self.came[state];
            self.came[state] |= CLOSED;
            let (layer, cell) = (state / count, state % count);
            let (x, y) = self.grid.split(cell);
            for (heading, (step_x, step_y), toll) in self.ways[layer].into_iter().flat_map(|tolls| (0..8).map(move |way| (way, AHEAD[way], tolls[way]))) {
                let turn = if came >= HERE { 0 } else { let turn = (heading as u8).abs_diff(came); TURNED[turn.min(8 - turn) as usize] };
                let (x, y) = (x + step_x, y + step_y);
                if turn == u32::MAX || !(0..self.grid.wide).contains(&x) || !(0..self.grid.high).contains(&y) {
                    continue;
                }
                let next = y as usize * self.grid.wide as usize + x as usize;
                if self.open(layer, next) {
                    self.offer(layer * count + next, reached + LENGTH[heading % 2] + toll + turn, heading as u8);
                }
            }
            if self.drops[cell] {
                for other in (0..self.sheets.len()).filter(|other| *other != layer) {
                    self.offer(other * count + cell, reached + DROP, DROPPED + layer as u8);
                }
            }
            if spent >= effort || spent % 1024 == 0 && patience.is_out() {
                break;
            }
        }
        wanted.iter().any(|state| self.came[*state] & CLOSED != 0)
    }

    pub(in crate::router) fn way_home(&mut self, from: V2, layer: usize, effort: usize, patience: &Patience) -> Option<Vec<Leg>> {
        let count = self.grid.cells();
        let (x, y) = self.grid.split(self.grid.cell(from)?);
        let beside = std::iter::once((0, 0)).chain(AHEAD).map(|(dx, dy)| (x + dx, y + dy));
        let inside = beside.filter(|(x, y)| (0..self.grid.wide).contains(x) && (0..self.grid.high).contains(y));
        let start = inside.map(|(x, y)| y as usize * self.grid.wide as usize + x as usize).find(|cell| self.open(layer, *cell))?;
        let state = layer * count + start;
        self.grown_to(&[state], effort, patience).then(|| self.read_back(state, from))
    }

    pub(in crate::router) fn way_from_any(&mut self, doors: &[V2], effort: usize, patience: &Patience) -> Option<Vec<V2>> {
        let states: Vec<usize> = doors.iter().filter_map(|door| self.grid.cell(*door)).filter(|cell| self.open(0, *cell)).collect();
        if !self.grown_to(&states, effort, patience) {
            return None;
        }
        let nearest = states.into_iter().filter(|state| self.came[*state] & CLOSED != 0).min_by_key(|state| self.reached[*state])?;
        self.read_back(nearest, self.grid.point(nearest)).pop().map(|leg| leg.points)
    }

    fn read_back(&self, mut state: usize, from: V2) -> Vec<Leg> {
        let count = self.grid.cells();
        let mut legs = Vec::new();
        let (mut corners, mut start_at, mut last) = (vec![self.grid.point(state % count)], from, HERE);
        loop {
            let (layer, cell, came) = (state / count, state % count, self.came[state] & !CLOSED);
            let here = self.grid.point(cell);
            if came != last && corners.last() != Some(&here) {
                corners.push(here);
            }
            last = came;
            if came < HERE {
                let (x, y) = self.grid.split(cell);
                let (step_x, step_y) = AHEAD[came as usize];
                state = layer * count + (y - step_y) as usize * self.grid.wide as usize + (x - step_x) as usize;
                continue;
            }
            let end = if came == HERE { self.goal } else { here };
            legs.push(Leg { layer, points: joined(&corners, start_at, end) });
            if came == HERE {
                return legs;
            }
            (corners, start_at) = (vec![here], here);
            state = usize::from(came - DROPPED) * count + cell;
        }
    }
}

impl Grid {
    pub(in crate::router) fn drops(sheets: &[Vec<u8>]) -> Vec<bool> {
        let count = sheets.first().map_or(0, Vec::len);
        (0..count).map(|cell| sheets.iter().all(|sheet| sheet[cell] == FREE)).collect()
    }
}
