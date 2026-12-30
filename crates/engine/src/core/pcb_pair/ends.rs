use std::collections::{BTreeMap, BTreeSet};

use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::track::BoardTrack;

use super::super::pcb_escape::problem::apart;
use super::chips::Exits;
use super::gate::{End, Link};

const FARTHEST_APART: f64 = 4_000_000.0;
const FAN_OUT: f64 = 6_000_000.0;
const EVEN: f64 = 1.0;
const TWINS: f64 = 3_000_000.0;

#[derive(Clone, Copy)]
struct Point {
    at: V2,
    half_pad: Option<V2>,
    lead: f64,
    layers: u32,
    group: usize,
    footprint: u32,
}

pub(super) struct Points {
    by_net: BTreeMap<i32, Vec<Point>>,
}

fn mask(layers: &[PcbLayerId], on: impl Fn(PcbLayerId) -> bool) -> u32 {
    layers.iter().enumerate().filter(|(_, layer)| on(**layer)).map(|(index, _)| 1 << index).sum()
}

impl Points {
    pub(super) fn of(board: &Board, nets: &BTreeSet<i32>, layers: &[PcbLayerId], exits: &Exits) -> Points {
        let mut copy = board.clone();
        let groups = ConnectivityData::build_before_ratsnest(&mut copy).0.pad_clusters(&mut copy);
        let mut by_net: BTreeMap<i32, Vec<Point>> = BTreeMap::new();
        for (&(footprint, index), &group) in &groups {
            let pad = &board.footprints[footprint as usize].pads[index as usize];
            if !nets.contains(&pad.net) {
                continue;
            }
            let copper = pad.padstack.layer_set.and(board.enabled_layers).copper_only();
            let exit = exits.at.get(&(footprint, index)).map(|leave| (leave.at, leave.lead, mask(layers, |layer| leave.layer.is_none_or(|on| on == layer))));
            let tail = exit.or_else(|| tail(board, pad.net, pad.pos, layers));
            let (at, lead, layers) = tail.unwrap_or((pad.pos, 0.0, mask(layers, |layer| copper.contains(layer))));
            let half_pad = if tail.is_none() { super::direct::half_pad(pad, &copper.cu_stack()) } else { None };
            by_net.entry(pad.net).or_default().push(Point { at, half_pad, lead, layers, group, footprint });
        }
        Points { by_net }
    }

    pub(super) fn links(&self, nets: [i32; 2], mode: super::world::Mode) -> Vec<Link> {
        let dense = mode != super::world::Mode::Standard;
        let [Some(p), Some(n)] = nets.map(|net| self.by_net.get(&net)) else { return Vec::new() };
        let ends = matched(p, n, if dense { FAN_OUT } else { FARTHEST_APART });
        let middle = |(p, n): &(Point, Point)| V2::new(p.at.x + (n.at.x - p.at.x) / 2, p.at.y + (n.at.y - p.at.y) / 2);
        let twins = |a: usize, b: usize| {
            let [one, other] = [a, b].map(|end| middle(&ends[end]));
            let parts = [ends[a].0, ends[a].1, ends[b].0, ends[b].1].map(|point| point.footprint);
            let [across, back] = [a, b].map(|end| ends[end].1.at - ends[end].0.at);
            let (between, turned) = (other - one, across.dot(back) < 0);
            parts.iter().all(|&part| part == parts[0]) && apart(one, other) < TWINS && (turned || across.dot(between).abs() >= across.cross(between).abs())
        };
        let mut joined: Vec<usize> = (0..ends.len()).collect();
        for a in 0..ends.len() {
            for b in 0..a {
                if twins(a, b) || ends[a].0.group == ends[b].0.group && ends[a].1.group == ends[b].1.group {
                    merge(&mut joined, a, b);
                }
            }
        }
        let mut ways: Vec<(f64, usize, usize)> = (0..ends.len()).flat_map(|a| (0..a).map(move |b| (a, b))).map(|(a, b)| (apart(middle(&ends[a]), middle(&ends[b])), a, b)).collect();
        ways.sort_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
        let use_edges = p.len() == 2 && n.len() == 2 || mode == super::world::Mode::Matched;
        let end = |index: usize| End {
            half_pad: if use_edges { [ends[index].0.half_pad, ends[index].1.half_pad] } else { [None; 2] },
            at: [ends[index].0.at, ends[index].1.at],
            lead: [ends[index].0.lead, ends[index].1.lead],
            layers: ends[index].0.layers & ends[index].1.layers,
        };
        let mut links = Vec::new();
        for (length, a, b) in ways {
            if joined[a] != joined[b] {
                merge(&mut joined, a, b);
                links.push(Link { nets, ends: [end(b), end(a)], length });
            }
        }
        links
    }
}

fn merge(joined: &mut [usize], a: usize, b: usize) {
    let (from, to) = (joined[a], joined[b]);
    joined.iter_mut().filter(|group| **group == from).for_each(|group| *group = to);
}

fn tail(board: &Board, net: i32, from: V2, layers: &[PcbLayerId]) -> Option<(V2, f64, u32)> {
    let (mut at, mut lead) = (from, 0.0);
    let mut found = None;
    let mut used = BTreeSet::new();
    loop {
        let next = board.tracks.iter().enumerate().filter(|(index, track)| track.net() == net && !used.contains(index)).find_map(|(index, track)| match track {
            BoardTrack::Track(track) if track.start == at => Some((index, track.end, mask(layers, |layer| layer == track.layer))),
            BoardTrack::Track(track) if track.end == at => Some((index, track.start, mask(layers, |layer| layer == track.layer))),
            _ => None,
        });
        let Some((index, end, layer)) = next else { return found };
        used.insert(index);
        lead += apart(at, end);
        at = end;
        found = Some((at, lead, layer));
    }
}

fn matched(p: &[Point], n: &[Point], limit: f64) -> Vec<(Point, Point)> {
    let mut pairs: Vec<(f64, usize, usize)> = (0..p.len()).flat_map(|a| (0..n.len()).map(move |b| (a, b))).map(|(a, b)| (apart(p[a].at, n[b].at), a, b)).collect();
    pairs.retain(|&(far, a, b)| (EVEN..=limit).contains(&far) && p[a].layers & n[b].layers != 0);
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
    let (mut used_p, mut used_n) = (vec![false; p.len()], vec![false; n.len()]);
    let mut found = Vec::new();
    for (_, a, b) in pairs {
        if !used_p[a] && !used_n[b] {
            (used_p[a], used_n[b]) = (true, true);
            found.push((p[a], n[b]));
        }
    }
    found
}
