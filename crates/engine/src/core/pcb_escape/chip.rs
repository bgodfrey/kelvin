use std::collections::BTreeMap;

use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;
use crate::pcb::layer::{B_CU, F_CU, LayerType, Lset, PcbLayerId};
use crate::pcb::pad::{Pad, PadAttrib};

use super::super::pcb_route_auto::planes;
use super::problem::apart;

const FEWEST_PINS: usize = 16;
const WIDEST_PITCH: i32 = 1_300_000;

fn copper(board: &Board, pad: &Pad) -> Lset {
    pad.padstack.layer_set.and(board.enabled_layers).copper_only()
}

fn side(footprint: &Footprint) -> PcbLayerId {
    if footprint.is_flipped() { B_CU } else { F_CU }
}

pub(super) fn surface_pads(board: &Board, footprint: &Footprint) -> Vec<u32> {
    let surface = Lset::of(&[side(footprint)]);
    let on_surface = |pad: &Pad| matches!(pad.attribute, PadAttrib::Smd | PadAttrib::Conn) && copper(board, pad) == surface;
    footprint.pads.iter().enumerate().filter(|(_, pad)| on_surface(pad)).map(|(index, _)| index as u32).collect()
}

pub(in crate::core) fn pitch(places: &[V2]) -> Option<i32> {
    let mut order: Vec<V2> = places.to_vec();
    order.sort_by_key(|at| (at.x, at.y));
    let nearest = |index: usize| -> i64 {
        let here = order[index];
        let mut best = i64::MAX;
        for other in &order[index + 1..] {
            if i64::from(other.x) - i64::from(here.x) >= best {
                break;
            }
            best = best.min(apart(here, *other).round() as i64);
        }
        best
    };
    let mut found: Vec<i64> = (0..order.len()).map(nearest).filter(|&gap| gap > 0 && gap < i64::MAX).collect();
    found.sort_unstable();
    found.get(found.len() / 4).and_then(|&gap| i32::try_from(gap).ok())
}

pub(in crate::core) fn dense(board: &Board) -> Vec<usize> {
    let is_dense = |footprint: &Footprint| {
        let pads = surface_pads(board, footprint);
        let places: Vec<V2> = pads.iter().map(|&pad| footprint.pads[pad as usize].pos).collect();
        pads.len() >= FEWEST_PINS && pitch(&places).is_some_and(|pitch| pitch <= WIDEST_PITCH)
    };
    (0..board.footprints.len()).filter(|&index| is_dense(&board.footprints[index])).collect()
}

pub(super) fn signal_layers(board: &Board, footprint: &Footprint) -> Vec<PcbLayerId> {
    let mut stack = signal_stack(board);
    if footprint.is_flipped() {
        stack.reverse();
    }
    stack
}

pub(in crate::core) fn signal_stack(board: &Board) -> Vec<PcbLayerId> {
    let planes = planes::classify(board);
    let mut stack = board.enabled_layers.cu_stack();
    let is_plane = |layer: PcbLayerId| planes.contains(&layer) || board.layer_type(layer) == LayerType::Power;
    stack.retain(|&layer| layer.is_external_copper() || !is_plane(layer));
    stack
}

pub(super) struct Planes<'a> {
    board: &'a Board,
    side: PcbLayerId,
}

impl<'a> Planes<'a> {
    pub(super) fn new(board: &'a Board, footprint: &Footprint) -> Planes<'a> {
        Planes { board, side: side(footprint) }
    }

    pub(super) fn below(&self, net: i32, at: V2) -> bool {
        let stack = self.board.enabled_layers.cu_stack();
        stack.into_iter().filter(|&layer| layer != self.side).any(|layer| {
            let here = self.board.zones.iter().filter(|zone| !zone.is_rule_area && !zone.is_teardrop_area() && zone.layers.contains(layer) && zone.outline.iter().take(1).any(|outline| holds(&outline.points, at)));
            here.max_by_key(|zone| zone.priority).is_some_and(|zone| zone.net == net)
        })
    }
}

fn holds(points: &[V2], at: V2) -> bool {
    let crossed = |a: V2, b: V2| (a.y > at.y) != (b.y > at.y) && f64::from(at.x) < f64::from(b.x - a.x) * f64::from(at.y - a.y) / f64::from(b.y - a.y) + f64::from(a.x);
    points.iter().zip(points.iter().cycle().skip(1)).filter(|&(&a, &b)| crossed(a, b)).count() % 2 == 1
}

pub(super) struct Joins {
    pads: BTreeMap<i32, Vec<Joined>>,
}

#[derive(Clone, Copy)]
struct Joined {
    footprint: u32,
    at: V2,
    group: usize,
}

impl Joins {
    pub(super) fn of(board: &Board) -> Joins {
        let mut copy = board.clone();
        let groups = crate::pcb::connectivity::ConnectivityData::build_before_ratsnest(&mut copy).0.pad_clusters(&mut copy);
        let mut pads: BTreeMap<i32, Vec<Joined>> = BTreeMap::new();
        for (&(footprint, pad), &group) in &groups {
            let data = &board.footprints[footprint as usize].pads[pad as usize];
            pads.entry(data.net).or_default().push(Joined { footprint, at: data.pos, group });
        }
        Joins { pads }
    }

    pub(super) fn target(&self, footprint: u32, net: i32, at: V2) -> Option<V2> {
        let pads = self.pads.get(&net)?;
        let own = pads.iter().find(|pad| pad.footprint == footprint && pad.at == at)?.group;
        if pads.iter().any(|pad| pad.footprint != footprint && pad.group == own) {
            return None;
        }
        pads.iter().filter(|pad| pad.footprint != footprint).map(|pad| pad.at).min_by(|a, b| apart(*a, at).total_cmp(&apart(*b, at)).then((a.x, a.y).cmp(&(b.x, b.y))))
    }

    pub(super) fn is_open(&self, footprint: u32, net: i32, at: V2) -> bool {
        let Some(pads) = self.pads.get(&net) else { return false };
        let own = pads.iter().find(|pad| pad.footprint == footprint && pad.at == at).map(|pad| pad.group);
        pads.iter().any(|pad| Some(pad.group) != own)
    }
}
