use std::collections::BTreeMap;

use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::pcb::board::Board;
use crate::pcb::layer::PcbLayerId;

use super::super::pcb_route_field::TILE;
use super::blind::Blind;

pub(super) const SIDE: usize = TILE as usize;
pub(super) const TILE_NODES: usize = SIDE * SIDE;
const PHASE_STEP: i32 = 1_000;
const TIGHT_VOTES: usize = 100;
const SIDE_BITS: u32 = SIDE.trailing_zeros();
pub(super) const DX: [i32; 8] = [1, 1, 0, -1, -1, -1, 0, 1];
pub(super) const DY: [i32; 8] = [0, 1, 1, 1, 0, -1, -1, -1];

pub(super) struct Lattice {
    pub(super) origin: V2,
    pub(super) pitch: i32,
    pub(super) nx: usize,
    pub(super) ny: usize,
    pub(super) flat: usize,
    pub(super) layers: Vec<PcbLayerId>,
    pub(super) blinds: Vec<Blind>,
}

pub(super) fn phase(board: &Board, pitch: i32, unit: i32) -> V2 {
    let mut votes: [BTreeMap<i32, usize>; 2] = Default::default();
    for pads in board.footprints.iter().map(|footprint| &footprint.pads) {
        let mut spots: Vec<V2> = pads.iter().map(|pad| pad.pos).collect();
        spots.sort_unstable_by_key(|at| (at.x, at.y));
        for pad in pads.iter().filter(|pad| pad.net > 0) {
            let near = spots.partition_point(|at| at.x < pad.pos.x - unit - pitch)..spots.partition_point(|at| at.x <= pad.pos.x + unit + pitch);
            let tight = |across: fn(V2) -> i32, along: fn(V2) -> i32| spots[near.clone()].iter().any(|&at| {
                across(at) == across(pad.pos) && at != pad.pos && (along(at) - along(pad.pos)).abs() < unit + pitch
            });
            let axes: [(fn(V2) -> i32, fn(V2) -> i32); 2] = [(|at| at.y, |at| at.x), (|at| at.x, |at| at.y)];
            for (votes, (across, along)) in votes.iter_mut().zip(axes) {
                let weight = if tight(across, along) { TIGHT_VOTES } else { 1 };
                *votes.entry(along(pad.pos).rem_euclid(pitch) / PHASE_STEP * PHASE_STEP).or_default() += weight;
            }
        }
    }
    let [x, y] = votes.map(|votes| votes.into_iter().max_by_key(|&(phase, count)| (count, -phase)).map_or(0, |(phase, _)| phase));
    V2::new(x, y)
}

impl Lattice {
    pub(super) fn over(area: &Box2I, pitch: i32, phase: V2, layers: Vec<PcbLayerId>) -> Lattice {
        let cells = |span: i64| ((span / i64::from(pitch)) as usize + 2).next_multiple_of(SIDE);
        let start = |edge: i32, phase: i32| edge - pitch - (edge - pitch - phase).rem_euclid(pitch);
        let origin = V2::new(start(area.left(), phase.x), start(area.top(), phase.y));
        let (nx, ny) = (cells(i64::from(area.right()) - i64::from(origin.x)), cells(i64::from(area.bottom()) - i64::from(origin.y)));
        Lattice { origin, pitch, nx, ny, flat: nx * ny, layers, blinds: Vec::new() }
    }

    pub(super) fn nodes(&self) -> usize {
        self.flat * self.layers.len()
    }

    pub(super) fn cells(&self) -> usize {
        self.nodes() + self.flat * (1 + self.blinds.len())
    }

    pub(super) fn blind(&self, hole: u8) -> Option<&Blind> {
        usize::from(hole).checked_sub(2).map(|at| &self.blinds[at])
    }

    pub(super) fn drilled(&self, hole: u8) -> std::ops::RangeInclusive<usize> {
        self.blind(hole).map_or(0..=self.layers.len() - 1, Blind::layers)
    }

    pub(super) fn bore(&self, hole: u8, spot: usize) -> usize {
        self.nodes() + self.flat * usize::from(hole).saturating_sub(1) + spot
    }

    pub(super) fn place(&self, x: i32, y: i32) -> V2 {
        V2::new(self.origin.x + x * self.pitch, self.origin.y + y * self.pitch)
    }

    pub(super) fn split(&self, node: u32) -> (usize, i32, i32) {
        let node = node as usize;
        let (layer, flat) = (node / self.flat, node % self.flat);
        let (tile, cell) = (flat / TILE_NODES, flat % TILE_NODES);
        let across = self.nx / SIDE;
        (layer, (tile % across * SIDE + cell % SIDE) as i32, (tile / across * SIDE + cell / SIDE) as i32)
    }

    pub(super) fn at(&self, node: u32) -> V2 {
        let (_, x, y) = self.split(node);
        self.place(x, y)
    }

    pub(super) fn spot(&self, x: i32, y: i32) -> usize {
        let (x, y) = (x as usize, y as usize);
        let tile = (y >> SIDE_BITS) * (self.nx >> SIDE_BITS) + (x >> SIDE_BITS);
        tile * TILE_NODES + (y % SIDE) * SIDE + x % SIDE
    }

    pub(super) fn node(&self, layer: usize, x: i32, y: i32) -> u32 {
        (layer * self.flat + self.spot(x, y)) as u32
    }

    pub(super) fn stacked(&self, a: u32, b: u32) -> bool {
        (a.abs_diff(b) as usize).is_multiple_of(self.flat)
    }

    pub(super) fn row(&self, y: i32, first: i32, last: i32) -> impl Iterator<Item = std::ops::Range<usize>> + '_ {
        let side = SIDE as i32;
        (first / side..=last / side).map(move |tile| {
            let (from, to) = (first.max(tile * side), last.min(tile * side + side - 1));
            let start = self.spot(from, y);
            start..start + (to - from) as usize + 1
        })
    }

    pub(super) fn exact(&self, at: V2) -> (f64, f64) {
        let along = |at: i32, from: i32| f64::from(at - from) / f64::from(self.pitch);
        (along(at.x, self.origin.x), along(at.y, self.origin.y))
    }

    pub(super) fn holds(&self, x: i32, y: i32) -> bool {
        x >= 0 && y >= 0 && (x as usize) < self.nx && (y as usize) < self.ny
    }

    pub(super) fn nearest(&self, at: V2) -> (i32, i32) {
        let round = |along: i32, from: i32, count: usize| (along - from + self.pitch / 2).div_euclid(self.pitch).clamp(0, count as i32 - 1);
        (round(at.x, self.origin.x, self.nx), round(at.y, self.origin.y, self.ny))
    }

    pub(super) fn layer_index(&self, layer: PcbLayerId) -> Option<usize> {
        self.layers.iter().position(|&other| other == layer)
    }
}
