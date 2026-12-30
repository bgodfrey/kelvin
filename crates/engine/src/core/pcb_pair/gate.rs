use crate::geom::V2;

use super::super::pcb_escape::copper::one_bend;
use super::super::pcb_escape::outline::{Bounds, point_to_segment, segment_to_segment};
use super::super::pcb_escape::problem::apart;
use super::grid::{WAYS, aside};
use super::pace::Pace;
use super::world::{Mode, Piece, World};

const APART: f64 = 7.5;
const EACH_WAY: usize = 12;
const THIN: i32 = 3;
const LOOSE_EACH_WAY: usize = 3;
const LOOSE: f64 = 12_000_000.0;
const REACH: i32 = 1_500_000;
const ALONE: f64 = 1.6;
const UNEVEN: f64 = 2.0;
const VIA_CHOICES: usize = 4;
const VIA_REACH: f64 = 2_300_000.0;
const VIA_SEPARATION: f64 = 220_000.0;

#[derive(Clone, Debug)]
pub(super) struct End {
    pub(super) at: [V2; 2],
    pub(super) half_pad: [Option<V2>; 2],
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
    pub(super) entry: Option<(usize, [Vec<V2>; 2])>,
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

    fn via_lead(&self, layer: usize, side: usize, leg: &[V2], other: V2) -> bool {
        let style = &self.world.style;
        let gap = (style.widths[layer] + style.rules.via) / 2 + style.rules.via_gap();
        leg.len() > 1
            && leg
                .windows(2)
                .all(|pair| segment_to_segment(pair[0], pair[1], other, other) >= f64::from(gap) && self.world.clear(&self.piece(layer, side, pair[0], pair[1])))
    }

    fn through(&self, top: usize, vias: [V2; 2]) -> Option<[Vec<V2>; 2]> {
        let options =
            [0, 1].map(|side| one_bend(self.end.at[side], vias[side]).into_iter().filter(|leg| self.via_lead(top, side, leg, vias[1 - side])).collect::<Vec<_>>());
        let least = f64::from(self.world.style.pitch(top)) - 2.0;
        options[0].iter().flat_map(|p| options[1].iter().map(move |n| (p, n))).find(|(p, n)| gap_between(p, n) >= least).map(|(p, n)| [p.clone(), n.clone()])
    }

    fn emerge(&self, site: Spot, vias: [V2; 2], layer: usize, entry: &[Vec<V2>; 2]) -> Option<Gate> {
        let world = self.world;
        let way = usize::from(site.way);
        let top = usize::from(site.layer);
        let pitch = world.style.pitch(layer);
        let reach = (apart(vias[0], vias[1]).round() as i32).max(world.style.via_pitch());
        let steps = (reach - pitch) / 2 / world.grid.step + THIN;
        let cell = world.grid.ahead(site.cell as usize, way, steps).filter(|&cell| world.is_open(layer, cell))?;
        let spot = Spot { layer: layer as u8, cell: cell as u32, ..site };
        let tips = spot.sides(world, pitch);
        let mut legs = [Vec::new(), Vec::new()];
        for side in 0..2 {
            let mut bends = one_bend(vias[side], tips[side]);
            let score = |leg: &[V2]| if joins(leg, way) && leg.len() > 2 { apart(leg[0], leg[1]) } else { f64::INFINITY };
            if score(&bends[1]) < score(&bends[0]) {
                bends.swap(0, 1);
            }
            legs[side] = bends.into_iter().find(|leg| self.via_lead(layer, side, leg, vias[1 - side]))?;
        }
        if gap_between(&legs[0], &legs[1]) < f64::from(pitch) - 2.0 {
            return None;
        }
        let [p, n] = [0, 1].map(|side| length(&entry[side]) + length(&legs[side]));
        let cost = f64::from(super::seek::DIVE) + ALONE * (p + n) / 2.0 + UNEVEN * (p - n).abs();
        Some(Gate { spot, legs, entry: Some((top, entry.clone())), cost })
    }

    fn via_gates(&self, span: i32, cells: &[usize], middle: V2, gates: &mut Vec<Gate>, pace: &Pace) {
        let world = self.world;
        if self.end.layers.count_ones() != 1 || world.layers() < 2 {
            return;
        }
        let top = self.end.layers.trailing_zeros() as usize;
        let across = self.end.at[0] - self.end.at[1];
        let minimum = world.style.via_pitch() + 4;
        let natural = span.clamp(minimum, minimum.saturating_mul(3));
        let wider = (world.mode == Mode::Close && natural > minimum).then_some(natural);
        let mut sites: [Vec<V2>; 16] = std::array::from_fn(|_| Vec::new());
        for &cell in cells {
            let at = world.grid.at(cell);
            let distance = apart(at, middle);
            if distance > VIA_REACH || pace.is_over() {
                break;
            }
            if distance < f64::from(world.style.rules.via) / 2.0 {
                continue;
            }
            for (way, &(x, y)) in WAYS.iter().enumerate() {
                let direction = V2::new(x, y);
                if (at - middle).dot(direction) < 0 {
                    continue;
                }
                let left = direction.cross(across) > 0;
                let taken = &mut sites[2 * way + usize::from(left)];
                if taken.len() == VIA_CHOICES || taken.iter().any(|&other| apart(other, at) < VIA_SEPARATION) {
                    continue;
                }
                let site = Spot { cell: cell as u32, way: way as u8, left, layer: top as u8 };
                for pitch in std::iter::once(minimum).chain(wider) {
                    let vias = site.sides(world, pitch);
                    if !(0..2).all(|side| world.holds_via(vias[side], self.nets[side])) {
                        continue;
                    }
                    let Some(entry) = self.through(top, vias) else { continue };
                    let before = gates.len();
                    gates.extend((0..world.layers()).filter(|&layer| layer != top).filter_map(|layer| self.emerge(site, vias, layer, &entry)));
                    if gates.len() > before {
                        taken.push(at);
                        break;
                    }
                }
            }
        }
    }

    fn legs(&self, spot: Spot) -> Option<Gate> {
        let layer = usize::from(spot.layer);
        let ends = spot.sides(self.world, self.world.style.pitch(layer));
        let after = self.lead(spot)?;
        let tips = after.sides(self.world, self.world.style.pitch(layer));
        let mut choices = [Vec::new(), Vec::new()];
        for side in 0..2 {
            let found = one_bend(self.end.at[side], ends[side]);
            choices[side] = found
                .into_iter()
                .filter(|leg| leg.len() > 1 && joins(leg, spot.way.into()))
                .filter(|leg| leg.windows(2).all(|pair| self.world.clear(&self.piece(layer, side, pair[0], pair[1]))))
                .map(|leg| [leg, vec![tips[side]]].concat())
                .collect();
        }
        let least = f64::from(self.world.style.pitch(layer)) - 2.0;
        let [first, second] = &choices;
        let mut best: Option<Gate> = None;
        for (a, b) in first.iter().flat_map(|a| second.iter().map(move |b| (a, b))).filter(|(a, b)| gap_between(a, b) >= least) {
            let (p, n) = (length(a), length(b));
            let cost = ALONE * (p + n) / 2.0 + UNEVEN * (p - n).abs();
            if best.as_ref().is_none_or(|best| cost < best.cost) {
                best = Some(Gate { spot: after, entry: None, cost, legs: [a.clone(), b.clone()] });
            }
        }
        best
    }
}

pub(super) fn direct(world: &World, nets: [i32; 2], ends: &[End; 2], short: bool, free: impl Fn(&Piece) -> bool) -> Option<(usize, [Vec<V2>; 2])> {
    let shared = ends[0].layers & ends[1].layers;
    let maker = Maker { world, nets, end: &ends[0] };
    let clear = |layer: usize, side: usize, line: &[V2]| line.windows(2).all(|pair| world.clear(&maker.piece(layer, side, pair[0], pair[1])));
    (0..world.layers()).filter(|layer| shared >> layer & 1 == 1).find_map(|layer| {
        let pitch = world.style.pitch(layer);
        if world.mode != Mode::Standard
            && let Some(lines) = super::direct::shifted(ends, world.style.widths[layer], pitch, world.mode == Mode::Matched).into_iter().find(|lines| {
                gap_between(&lines[0], &lines[1]) >= f64::from(pitch) - 1.0
                    && lines
                        .iter()
                        .enumerate()
                        .all(|(side, line)| clear(layer, side, line) && line.windows(2).all(|pair| free(&maker.piece(layer, side, pair[0], pair[1]))))
            })
        {
            return Some((layer, lines));
        }
        if !short {
            return None;
        }
        if let Some(lines) = super::direct::parallel(ends, world.style.widths[layer], pitch)
            && gap_between(&lines[0], &lines[1]) >= f64::from(pitch)
            && lines.iter().enumerate().all(|(side, line)| clear(layer, side, line))
        {
            return Some((layer, lines));
        }
        let [p, n] = [0, 1].map(|side| one_bend(ends[0].at[side], ends[1].at[side]).into_iter().filter(|line| clear(layer, side, line)).collect::<Vec<_>>());
        let least = f64::from(world.style.pitch(layer)) - 2.0;
        p.iter().flat_map(|a| n.iter().map(move |b| (a, b))).find(|(a, b)| gap_between(a, b) >= least).map(|(a, b)| (layer, [a.clone(), b.clone()]))
    })
}

pub(super) fn gates(world: &World, nets: [i32; 2], end: &End, pace: &Pace) -> Vec<Gate> {
    if pace.is_over() {
        return Vec::new();
    }
    let span = apart(end.at[0], end.at[1]).round() as i32;
    let inset;
    let end = if world.mode != Mode::Standard && end.layers.count_ones() == 1 {
        let layer = end.layers.trailing_zeros() as usize;
        inset = end.inset(world.style.widths[layer], world.style.pitch(layer), world.mode == Mode::Close);
        &inset
    } else {
        end
    };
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
                Some(Gate { spot, entry: None, cost: LOOSE + ALONE * far(cell), legs })
            }));
        }
    }
    if world.mode != Mode::Standard {
        maker.via_gates(span, &cells, middle, &mut found, pace);
    }
    if world.mode == Mode::Close {
        for gate in &mut found {
            if gate.is_loose() {
                continue;
            }
            let pitch = world.style.pitch(usize::from(gate.spot.layer));
            let extra = exposed(&gate.legs, pitch) + gate.entry.as_ref().map_or(0., |(l, lines)| exposed(lines, world.style.pitch(*l)));
            gate.cost += APART * extra;
        }
    }
    found
}

fn exposed(lines: &[Vec<V2>; 2], pitch: i32) -> f64 {
    let limit = f64::from(pitch.max(1));
    let mut extra = 0.0;
    for (own, other) in [(0, 1), (1, 0)] {
        for pair in lines[own].windows(2) {
            let delta = pair[1] - pair[0];
            let mut uncovered = 0.0;
            for i in [1, 3, 5, 7] {
                let sample = |v: i32| (i64::from(v) * i / 8) as i32;
                let at = pair[0] + V2::new(sample(delta.x), sample(delta.y));
                let nearest = lines[other].windows(2).map(|p| point_to_segment(at, p[0], p[1])).fold(f64::INFINITY, f64::min);
                uncovered += (nearest / limit - 1.0).clamp(0.0, 1.0);
            }
            extra += apart(pair[0], pair[1]) * uncovered / 8.0;
        }
    }
    extra
}

fn thinned(world: &World, cells: &[usize], most: usize, make: impl Fn(usize) -> Option<Gate>) -> Vec<Gate> {
    let mut held: Vec<(i32, i32)> = Vec::new();
    let mut found = Vec::new();
    for &cell in cells {
        let (x, y) = world.grid.split(cell);
        if found.len() == most {
            break;
        }
        if held.iter().all(|other| (x - other.0).abs().max((y - other.1).abs()) >= THIN)
            && let Some(gate) = make(cell)
        {
            held.push((x, y));
            found.push(gate);
        }
    }
    found
}

impl End {
    fn inset(&self, width: i32, pitch: i32, rim: bool) -> End {
        let distance = apart(self.at[0], self.at[1]);
        if distance <= f64::from(pitch) {
            return self.clone();
        }
        let at = [0, 1].map(|side| {
            let from = self.at[side];
            let Some(half) = self.half_pad[side] else { return from };
            let across = self.at[1 - side] - from;
            let radius = if rim && across.x == 0 {
                half.y
            } else if rim && across.y == 0 {
                half.x
            } else {
                half.x.min(half.y)
            };
            let room = (radius - if rim { (width / 16).max(1) } else { (width + 1) / 2 }).max(0);
            let fraction = f64::from(room).min((distance - f64::from(pitch)) / 2.0) / distance;
            let shift = |delta: i32| (f64::from(delta) * fraction).round() as i32;
            from + V2::new(shift(across.x), shift(across.y))
        });
        End { at, ..self.clone() }
    }
}

impl Gate {
    pub(super) fn is_loose(&self) -> bool {
        self.legs[0].len() == 1
    }

    pub(super) fn uneven(&self) -> f64 {
        let total = |side: usize| length(&self.legs[side]) + self.entry.as_ref().map_or(0.0, |(_, before)| length(&before[side]));
        (total(0) - total(1)).abs()
    }
}

pub(super) fn arrivals(gates: Vec<Gate>) -> Vec<Gate> {
    gates.into_iter().map(|gate| Gate { spot: gate.spot.turned(), ..gate }).collect()
}
