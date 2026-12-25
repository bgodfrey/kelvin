use crate::geom::V2;

use super::super::pcb_escape::copper::one_bend;
use super::super::pcb_escape::outline::{Bounds, segment_to_segment};
use super::super::pcb_escape::problem::apart;
use super::grid::{WAYS, aside};
use super::pace::Pace;
use super::world::{Piece, World};

const EACH_WAY: usize = 12;
const THIN: i32 = 3;
const LOOSE_EACH_WAY: usize = 3;
const LOOSE: f64 = 12_000_000.0;
const REACH: i32 = 1_500_000;
const ALONE: f64 = 1.6;
const UNEVEN: f64 = 2.0;

#[derive(Clone, Debug)]
pub(super) struct End {
    pub(super) at: [V2; 2],
    pub(super) lead: [f64; 2],
    pub(super) layers: u32,
}

pub(super) struct Link {
    pub(super) nets: [i32; 2],
    pub(super) ends: [End; 2],
    pub(super) length: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) struct Spot {
    pub(super) cell: u32,
    pub(super) layer: u8,
    pub(super) way: u8,
    pub(super) left: bool,
}

impl Spot {
    pub(super) fn turned(self) -> Spot {
        Spot { way: (self.way + 4) % 8, left: !self.left, ..self }
    }
}

impl Spot {
    pub(super) fn sides(&self, world: &World, pitch: i32) -> [V2; 2] {
        let middle = world.grid.at(self.cell as usize);
        let far = f64::from(pitch) / 2.0;
        let sign = if self.left { 1.0 } else { -1.0 };
        [aside(middle, self.way.into(), sign * far), aside(middle, self.way.into(), -sign * far)]
    }
}

#[derive(Clone, Debug)]
pub(super) struct Gate {
    pub(super) spot: Spot,
    pub(super) cost: f64,
    pub(super) legs: [Vec<V2>; 2],
}

fn length(line: &[V2]) -> f64 {
    line.windows(2).map(|pair| apart(pair[0], pair[1])).sum()
}

fn joins(leg: &[V2], way: usize) -> bool {
    let [.., a, b] = leg else { return true };
    let (dx, dy) = (f64::from(b.x - a.x), f64::from(b.y - a.y));
    let (wx, wy) = (f64::from(WAYS[way].0), f64::from(WAYS[way].1));
    (dx * wx + dy * wy) / (dx.hypot(dy) * wx.hypot(wy)) > 0.7
}

fn gap_between(one: &[V2], other: &[V2]) -> f64 {
    one.windows(2).flat_map(|a| other.windows(2).map(move |b| segment_to_segment(a[0], a[1], b[0], b[1]))).fold(f64::INFINITY, f64::min)
}

struct Maker<'a> {
    world: &'a World,
    nets: [i32; 2],
    end: &'a End,
}

impl Maker<'_> {
    fn piece(&self, layer: usize, side: usize, a: V2, b: V2) -> Piece {
        Piece { layer: Some(layer), net: self.nets[side], a, b, radius: self.world.style.widths[layer] / 2, gap: 0 }
    }

    fn lead(&self, spot: Spot) -> Option<Spot> {
        let layer = usize::from(spot.layer);
        let steps = self.world.style.pitch(layer) / self.world.grid.step + 1;
        let ahead = |cell: usize| self.world.grid.ahead(cell, spot.way.into(), 1).filter(|&cell| self.world.is_open(layer, cell));
        let cell = (0..steps).try_fold(spot.cell as usize, |cell, _| ahead(cell))?;
        Some(Spot { cell: cell as u32, ..spot })
    }

    fn legs(&self, spot: Spot) -> Option<Gate> {
        let layer = usize::from(spot.layer);
        let ends = spot.sides(self.world, self.world.style.pitch(layer));
        let after = self.lead(spot)?;
        let tips = after.sides(self.world, self.world.style.pitch(layer));
        let mut choices = [Vec::new(), Vec::new()];
        for side in 0..2 {
            let found = one_bend(self.end.at[side], ends[side]);
            choices[side] = found.into_iter().filter(|leg| leg.len() > 1 && joins(leg, spot.way.into())).filter(|leg| leg.windows(2).all(|pair| self.world.clear(&self.piece(layer, side, pair[0], pair[1])))).map(|leg| [leg, vec![tips[side]]].concat()).collect();
        }
        let least = f64::from(self.world.style.pitch(layer)) - 2.0;
        let [first, second] = &choices;
        let mut best: Option<Gate> = None;
        for (a, b) in first.iter().flat_map(|a| second.iter().map(move |b| (a, b))).filter(|(a, b)| gap_between(a, b) >= least) {
            let (p, n) = (length(a), length(b));
            let cost = ALONE * (p + n) / 2.0 + UNEVEN * (p - n).abs();
            if best.as_ref().is_none_or(|best| cost < best.cost) {
                best = Some(Gate { spot: after, cost, legs: [a.clone(), b.clone()] });
            }
        }
        best
    }
}

pub(super) fn direct(world: &World, nets: [i32; 2], ends: &[End; 2]) -> Option<(usize, [Vec<V2>; 2])> {
    let shared = ends[0].layers & ends[1].layers;
    let maker = Maker { world, nets, end: &ends[0] };
    let clear = |layer: usize, side: usize, line: &[V2]| line.windows(2).all(|pair| world.clear(&maker.piece(layer, side, pair[0], pair[1])));
    (0..world.layers()).filter(|layer| shared >> layer & 1 == 1).find_map(|layer| {
        let [p, n] = [0, 1].map(|side| one_bend(ends[0].at[side], ends[1].at[side]).into_iter().filter(|line| clear(layer, side, line)).collect::<Vec<_>>());
        let least = f64::from(world.style.pitch(layer)) - 2.0;
        p.iter().flat_map(|a| n.iter().map(move |b| (a, b))).find(|(a, b)| gap_between(a, b) >= least).map(|(a, b)| (layer, [a.clone(), b.clone()]))
    })
}

pub(super) fn gates(world: &World, nets: [i32; 2], end: &End, pace: &Pace) -> Vec<Gate> {
    if pace.is_over() {
        return Vec::new();
    }
    let [p, n] = end.at;
    let middle = V2::new(p.x + (n.x - p.x) / 2, p.y + (n.y - p.y) / 2);
    let maker = Maker { world, nets, end };
    let reach = REACH + apart(p, n) as i32;
    let mut cells: Vec<usize> = world.grid.inside(Bounds::of([middle]).expect("one point").grown(reach)).collect();
    let far = |cell: usize| apart(world.grid.at(cell), middle);
    cells.sort_by(|&a, &b| far(a).total_cmp(&far(b)).then(a.cmp(&b)));
    let mut found = Vec::new();
    for layer in 0..world.layers() {
        let open: Vec<usize> = cells.iter().copied().filter(|&cell| world.is_open(layer, cell)).collect();
        for (way, left) in (0..WAYS.len()).flat_map(|way| [(way, true), (way, false)]) {
            if pace.is_over() {
                return found;
            }
            let spot = |cell: usize| Spot { cell: cell as u32, layer: layer as u8, way: way as u8, left };
            if end.layers >> layer & 1 == 1 {
                found.extend(thinned(world, &open, EACH_WAY, |cell| maker.legs(spot(cell))));
            }
            let away = open.partition_point(|&cell| far(cell) < f64::from(reach) / 2.0);
            found.extend(thinned(world, &open[away..], LOOSE_EACH_WAY, |cell| {
                let spot = maker.lead(spot(cell))?;
                let legs = spot.sides(world, world.style.pitch(layer)).map(|tip| vec![tip]);
                Some(Gate { spot, cost: LOOSE + ALONE * far(cell), legs })
            }));
        }
    }
    found
}

fn thinned(world: &World, cells: &[usize], most: usize, make: impl Fn(usize) -> Option<Gate>) -> Vec<Gate> {
    let mut held: Vec<(i32, i32)> = Vec::new();
    let mut found = Vec::new();
    for &cell in cells {
        let (x, y) = world.grid.split(cell);
        if found.len() == most {
            break;
        }
        if held.iter().all(|other| (x - other.0).abs().max((y - other.1).abs()) >= THIN) && let Some(gate) = make(cell) {
            held.push((x, y));
            found.push(gate);
        }
    }
    found
}

impl Gate {
    pub(super) fn is_loose(&self) -> bool {
        self.legs[0].len() == 1
    }

    pub(super) fn uneven(&self) -> f64 {
        (length(&self.legs[0]) - length(&self.legs[1])).abs()
    }
}

pub(super) fn arrivals(gates: Vec<Gate>) -> Vec<Gate> {
    gates.into_iter().map(|gate| Gate { spot: gate.spot.turned(), ..gate }).collect()
}
