use crate::geom::V2;

use super::super::pcb_escape::copper::straight;
use super::super::pcb_escape::problem::apart;
use super::gate::{Gate, Spot};
use super::grid::WAYS;
use super::seek::Route;
use super::world::{Piece, World};

#[derive(Clone, Debug, Default)]
pub(super) struct Strand {
    pub(super) lines: Vec<(usize, Vec<V2>)>,
}

impl Strand {
    pub(super) fn vias(&self) -> impl Iterator<Item = V2> + '_ {
        self.lines.iter().skip(1).map(|(_, line)| line[0])
    }

    pub(super) fn length(&self) -> f64 {
        self.lines.iter().flat_map(|(_, line)| line.windows(2)).map(|pair| apart(pair[0], pair[1])).sum()
    }

    pub(super) fn pieces(&self, world: &World, net: i32) -> Vec<Piece> {
        let style = &world.style;
        let track = |layer: usize, pair: &[V2]| Piece { layer: Some(layer), net, a: pair[0], b: pair[1], radius: style.widths[layer] / 2, gap: 0 };
        let tracks = self.lines.iter().flat_map(|(layer, line)| line.windows(2).map(move |pair| track(*layer, pair)));
        let vias = self.vias().map(|at| Piece { layer: None, net, a: at, b: at, radius: style.rules.via / 2, gap: style.rules.ring_gap() });
        tracks.chain(vias).collect()
    }
}

#[derive(Clone, Debug)]
pub(super) struct Duo {
    pub(super) strands: [Strand; 2],
    pub(super) coupled: f64,
    pub(super) loose: [bool; 2],
    pub(super) route: Option<Route>,
    pub(super) uneven: [f64; 2],
}

fn unit(way: u8) -> (f64, f64) {
    let (dx, dy) = WAYS[usize::from(way)];
    let length = f64::from(dx * dx + dy * dy).sqrt();
    (f64::from(dx) / length, f64::from(dy) / length)
}

fn mitre(at: V2, before: u8, after: u8, far: f64) -> V2 {
    let ((ax, ay), (bx, by)) = (unit(before), unit(after));
    let scale = far / (1.0 + ax * bx + ay * by);
    V2::new(at.x + (-(ay + by) * scale).round() as i32, at.y + ((ax + bx) * scale).round() as i32)
}

fn beside(world: &World, spots: &[Spot], side: usize, onward: u8) -> Vec<V2> {
    let layer = usize::from(spots[0].layer);
    let far = f64::from(world.style.pitch(layer)) / 2.0 * if spots[0].left == (side == 0) { 1.0 } else { -1.0 };
    let ways = |index: usize| (spots[index].way, spots.get(index + 1).map_or(onward, |next| next.way));
    spots.iter().enumerate().map(|(index, spot)| mitre(world.grid.at(spot.cell as usize), ways(index).0, ways(index).1, far)).collect()
}

fn widen(world: &World, line: &mut Vec<V2>, layer: usize, via: V2) {
    let by = f64::from(world.style.via_pitch() - world.style.pitch(layer)) / 2.0;
    let clean = straight(line);
    *line = clean;
    let [.., before, last] = line[..] else { return };
    let along = apart(before, last);
    let share = ((along - by) / along).max(0.0);
    let shift = |from: i32, to: i32| from + (f64::from(to - from) * share).round() as i32;
    let end = line.len() - 1;
    line[end] = V2::new(shift(before.x, last.x), shift(before.y, last.y));
    line.push(via);
}

pub(super) fn trace(world: &World, route: Route, from: &Gate, to: &Gate) -> Duo {
    let mut parts: Vec<&[Spot]> = Vec::new();
    let mut start = 0;
    for index in 1..=route.spots.len() {
        if index == route.spots.len() || route.spots[index].layer != route.spots[index - 1].layer {
            parts.push(&route.spots[start..index]);
            start = index;
        }
    }
    let strand = |side: usize| {
        let mut lines = Vec::new();
        if let Some((layer, legs)) = &from.entry {
            lines.push((*layer, legs[side].clone()));
        }
        let mut entered: Option<V2> = None;
        for (index, spots) in parts.iter().enumerate() {
            let layer = usize::from(spots[0].layer);
            let onward = if index + 1 < parts.len() { spots[spots.len() - 1].way } else { to.spot.way };
            let mut line = beside(world, spots, side, onward);
            if let Some(via) = entered.take() {
                line.reverse();
                widen(world, &mut line, layer, via);
                line.reverse();
            } else {
                line.splice(0..0, from.legs[side].split_last().into_iter().flat_map(|(_, leg)| leg.iter().copied()));
            }
            if index + 1 < parts.len() {
                let via = spots[spots.len() - 1].sides(world, world.style.via_pitch())[side];
                widen(world, &mut line, layer, via);
                entered = Some(via);
            } else {
                line.extend(to.legs[side].iter().rev().skip(1).copied());
            }
            lines.push((layer, straight(&line)));
        }
        if let Some((layer, legs)) = &to.entry {
            lines.push((*layer, legs[side].iter().copied().rev().collect()));
        }
        Strand { lines }
    };
    let steps = parts.iter().flat_map(|spots| spots.windows(2)).map(|pair| apart(world.grid.at(pair[0].cell as usize), world.grid.at(pair[1].cell as usize)));
    Duo { loose: [from.is_loose(), to.is_loose()], uneven: [from.uneven(), to.uneven()], coupled: steps.sum(), strands: [strand(0), strand(1)], route: Some(route) }
}
