use std::collections::{BTreeMap, BTreeSet, BinaryHeap};
use std::cmp::Reverse;

use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::design_settings::BoardDesignSettings;
use kelvin_engine::pcb::drc::dp_suffix::match_dp_suffix;
use kelvin_engine::pcb::layer::{F_CU, PcbLayerId};
use kelvin_engine::pcb::length_delay::length_delay_calculation::{LengthBoard, stackup_height};
use kelvin_engine::pcb::track::BoardTrack;
use kelvin_engine::router::pns_kicad_iface::length_board;
use serde::Serialize;
use serde_json::{Value, json};

use super::lines::{self, Line, apart, exact};

const SAMPLE_NM: f64 = 100_000.0;
const FARTHEST_PITCH_NM: f64 = 1_500_000.0;
const COUPLED_WITHIN: f64 = 1.3;
const INTENDED_SHARE: f64 = 0.5;

pub(super) struct Wanted {
    names: [String; 2],
    reach: f64,
}

#[derive(Serialize)]
struct Leg {
    coupled_share: f64,
    longest_uncoupled_mm: f64,
    skew_mm: Option<f64>,
}

fn nearest(at: (f64, f64), layer: PcbLayerId, other: &[Line]) -> f64 {
    let to_part = |a: (f64, f64), b: (f64, f64)| {
        let (x, y) = (b.0 - a.0, b.1 - a.1);
        let along = (((at.0 - a.0) * x + (at.1 - a.1) * y) / (x * x + y * y).max(1.0)).clamp(0.0, 1.0);
        apart(at, (a.0 + x * along, a.1 + y * along))
    };
    other.iter().filter(|line| line.layer == layer).flat_map(|line| line.points.windows(2)).map(|part| to_part(part[0], part[1])).fold(f64::INFINITY, f64::min)
}

fn legs(board: &Board, names: &[String; 2]) -> Option<[Vec<Line>; 2]> {
    let codes = [board.find_net_by_name(&names[0])?, board.find_net_by_name(&names[1])?];
    let [p, n] = codes.map(|code| lines::of(board, &BTreeSet::from([code])));
    (!p.is_empty() && !n.is_empty()).then_some([p, n])
}

fn reach(legs: &[Vec<Line>; 2]) -> f64 {
    let mut distances: BTreeMap<PcbLayerId, Vec<f64>> = BTreeMap::new();
    for line in &legs[0] {
        distances.entry(line.layer).or_default().extend(line.samples(SAMPLE_NM).iter().map(|(at, _)| nearest(*at, line.layer, &legs[1])).filter(|distance| *distance <= FARTHEST_PITCH_NM));
    }
    let all: usize = distances.values().map(Vec::len).sum();
    distances.values_mut().filter(|distances| distances.len() * 5 >= all && !distances.is_empty()).map(|distances| {
        distances.sort_by(f64::total_cmp);
        distances[distances.len() / 2]
    }).fold(0.0, f64::max) * COUPLED_WITHIN
}

fn coupled(legs: &[Vec<Line>; 2], reach: f64) -> (f64, f64) {
    let (mut total, mut together, mut longest) = (0.0, 0.0, 0.0_f64);
    for (own, other) in [(0, 1), (1, 0)] {
        for line in &legs[own] {
            let mut alone = 0.0;
            for (at, part) in line.samples(SAMPLE_NM) {
                total += part;
                if nearest(at, line.layer, &legs[other]) <= reach {
                    together += part;
                    alone = 0.0;
                } else {
                    alone += part;
                    longest = longest.max(alone);
                }
            }
        }
    }
    (if total > 0.0 { together / total } else { 0.0 }, longest / 1e6)
}

struct Paths {
    edges: Vec<Vec<(usize, u64)>>,
}

impl Paths {
    fn node(&mut self) -> usize {
        self.edges.push(Vec::new());
        self.edges.len() - 1
    }

    fn join(&mut self, a: usize, b: usize, length: f64) {
        let length = length.round() as u64;
        self.edges[a].push((b, length));
        self.edges[b].push((a, length));
    }

    fn from(&self, start: usize) -> Vec<Option<u64>> {
        let mut found = vec![None; self.edges.len()];
        let mut heap = BinaryHeap::from([Reverse((0, start))]);
        while let Some(Reverse((length, at))) = heap.pop() {
            if found[at].is_some() {
                continue;
            }
            found[at] = Some(length);
            heap.extend(self.edges[at].iter().filter(|(to, _)| found[*to].is_none()).map(|(to, part)| Reverse((length + part, *to))));
        }
        found
    }
}

fn longest_path(board: &Board, stack: &LengthBoard, net: i32, lines: &[Line]) -> Option<f64> {
    let depth = |layer: PcbLayerId| f64::from(stackup_height(stack, F_CU, layer));
    let mut paths = Paths { edges: Vec::new() };
    let ends: Vec<[usize; 2]> = lines.iter().map(|line| {
        let ends = [paths.node(), paths.node()];
        paths.join(ends[0], ends[1], line.length());
        ends
    }).collect();
    for (at, line) in lines.iter().enumerate() {
        for end in 0..2 {
            let point = exact(line.ends[end]);
            for (other, passed) in lines.iter().enumerate().filter(|(other, passed)| *other != at && passed.layer == line.layer) {
                let mut before = 0.0;
                let whole = passed.length();
                for part in passed.points.windows(2) {
                    let (a, b) = (part[0], part[1]);
                    let length = apart(a, b);
                    let along = (((point.0 - a.0) * (b.0 - a.0) + (point.1 - a.1) * (b.1 - a.1)) / (length * length).max(1.0)).clamp(0.0, 1.0);
                    if apart(point, (a.0 + (b.0 - a.0) * along, a.1 + (b.1 - a.1) * along)) <= passed.width / 2.0 {
                        let here = before + along * length;
                        paths.join(ends[at][end], ends[other][0], here);
                        paths.join(ends[at][end], ends[other][1], whole - here);
                        break;
                    }
                    before += length;
                }
            }
        }
    }
    for track in &board.tracks {
        let BoardTrack::Via(via) = track else { continue };
        if via.net != net {
            continue;
        }
        let radius = f64::from(via.padstack.copper_layer(F_CU).shape.size.x) / 2.0;
        let mut on_layer: BTreeMap<PcbLayerId, usize> = BTreeMap::new();
        for (at, line) in lines.iter().enumerate() {
            for end in 0..2 {
                if apart(exact(line.ends[end]), exact(via.pos)) <= radius {
                    let node = *on_layer.entry(line.layer).or_insert_with(|| paths.node());
                    paths.join(ends[at][end], node, 0.0);
                }
            }
        }
        let layers: Vec<(PcbLayerId, usize)> = on_layer.into_iter().collect();
        for (at, a) in layers.iter().enumerate() {
            for b in &layers[at + 1..] {
                paths.join(a.1, b.1, (depth(a.0) - depth(b.0)).abs());
            }
        }
    }
    let mut pads = Vec::new();
    for pad in board.footprints.iter().flat_map(|footprint| &footprint.pads).filter(|pad| pad.net == net) {
        let node = paths.node();
        for (at, line) in lines.iter().enumerate() {
            for end in 0..2 {
                if pad.is_on_layer(line.layer) && pad.hit_test(line.ends[end], 0, board.design.max_error) {
                    paths.join(ends[at][end], node, 0.0);
                }
            }
        }
        pads.push((node, f64::from(pad.pad_to_die_length)));
    }
    let mut longest = None;
    for (at, (from, die)) in pads.iter().enumerate() {
        let found = paths.from(*from);
        for (to, other) in &pads[at + 1..] {
            let length = found[*to]? as f64 + die + other;
            longest = Some(longest.map_or(length, |most: f64| most.max(length)));
        }
    }
    longest
}

fn measured(board: &Board, stack: &LengthBoard, wanted: &Wanted) -> Option<Leg> {
    let legs = legs(board, &wanted.names)?;
    let (coupled_share, longest_uncoupled_mm) = coupled(&legs, wanted.reach);
    let [p, n] = [0, 1].map(|leg| longest_path(board, stack, legs[leg][0].net, &legs[leg]));
    Some(Leg { coupled_share, longest_uncoupled_mm, skew_mm: p.zip(n).map(|(p, n)| (p - n).abs() / 1e6) })
}

pub(super) fn wanted(original: &Board) -> Vec<Wanted> {
    original.nets.iter().skip(1).filter_map(|name| {
        let (polarity, other, _) = match_dp_suffix(name);
        let names = [name.clone(), other];
        let legs = legs(original, &names).filter(|_| polarity > 0)?;
        let reach = reach(&legs);
        (coupled(&legs, reach).0 >= INTENDED_SHARE).then_some(Wanted { names, reach })
    }).collect()
}

pub(super) fn compared(wanted: &[Wanted], settings: &BoardDesignSettings, original: &Board, result: &Board, unfinished: &BTreeSet<String>) -> Value {
    let stack = length_board(original, settings);
    let mut shares = [0.0; 2];
    let mut closed = 0;
    let mut rows = Vec::new();
    for pair in wanted {
        let open = pair.names.iter().filter(|name| unfinished.contains(*name)).count();
        let [theirs, ours] = [original, result].map(|board| measured(board, &stack, pair));
        shares[0] += theirs.as_ref().map_or(0.0, |leg| leg.coupled_share);
        if open == 0 {
            closed += 1;
            shares[1] += ours.as_ref().map_or(0.0, |leg| leg.coupled_share);
        }
        rows.push(json!({ "p": pair.names[0], "n": pair.names[1], "open_legs": open, "original": theirs, "result": ours }));
    }
    let mean = |sum: f64| (!wanted.is_empty()).then(|| sum / wanted.len() as f64);
    json!({ "wanted": wanted.len(), "closed": closed, "coupled_share_original": mean(shares[0]), "coupled_share": mean(shares[1]), "pairs": rows })
}
