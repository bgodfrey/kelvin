use std::collections::{BTreeMap, BTreeSet};

use kelvin_engine::geom::V2;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::layer::PcbLayerId;
use kelvin_engine::pcb::pad::PadAttrib;
use kelvin_engine::pcb::track::{BoardTrack, ViaType};
use serde::Serialize;

use super::lines::{self, Groups, apart, exact};
use crate::router_bench::geometry::Area;

const SAMPLE_NM: f64 = 100_000.0;
const REFERENCE_SHARE: f64 = 0.25;
const RETURN_VIA_NM: f64 = 2_000_000.0;

type Fills = BTreeMap<PcbLayerId, Vec<(i32, Area)>>;

pub(super) struct References(BTreeMap<PcbLayerId, String>);

#[derive(Serialize)]
pub(super) struct ReturnPath {
    length_mm: f64,
    without_plane_mm: f64,
    longest_gap_mm: f64,
    layer_changes: usize,
    layer_changes_without_return: usize,
}

fn area(points: &[V2]) -> f64 {
    points.iter().zip(points.iter().cycle().skip(1)).map(|(a, b)| f64::from(a.x) * f64::from(b.y) - f64::from(b.x) * f64::from(a.y)).sum::<f64>().abs() / 2.0
}

impl References {
    pub(super) fn of(input: &Board) -> References {
        let mut poured: BTreeMap<PcbLayerId, BTreeMap<i32, f64>> = BTreeMap::new();
        for zone in input.zones.iter().filter(|zone| !zone.is_rule_area && zone.net > 0) {
            for (&layer, fill) in &zone.fills {
                *poured.entry(layer).or_default().entry(zone.net).or_default() += fill.outlines.iter().map(|outline| area(&outline.points)).sum::<f64>();
            }
        }
        let largest = poured.values().map(|nets| nets.values().sum::<f64>()).fold(0.0, f64::max);
        let pads = input.footprints.iter().flat_map(|footprint| &footprint.pads).map(|pad| exact(pad.pos));
        let (low, high) = pads.fold(((f64::MAX, f64::MAX), (f64::MIN, f64::MIN)), |(low, high), at| ((low.0.min(at.0), low.1.min(at.1)), (high.0.max(at.0), high.1.max(at.1))));
        let floor = REFERENCE_SHARE * largest.max((high.0 - low.0).max(0.0) * (high.1 - low.1).max(0.0));
        References(poured.into_iter().filter(|(_, nets)| nets.values().sum::<f64>() >= floor).filter_map(|(layer, nets)| {
            let (net, _) = nets.into_iter().max_by(|a, b| a.1.total_cmp(&b.1))?;
            Some((layer, input.nets[net as usize].clone()))
        }).collect())
    }

    fn beside(&self, stack: &[PcbLayerId], layer: PcbLayerId) -> Vec<PcbLayerId> {
        let Some(at) = stack.iter().position(|&other| other == layer) else { return Vec::new() };
        [at.checked_sub(1), Some(at + 1)].into_iter().flatten().filter_map(|at| stack.get(at)).filter(|layer| self.0.contains_key(layer)).copied().collect()
    }

    fn fills(&self, board: &Board) -> Fills {
        let mut fills: Fills = BTreeMap::new();
        for zone in board.zones.iter().filter(|zone| !zone.is_rule_area && zone.net > 0) {
            for (&layer, fill) in zone.fills.iter().filter(|(layer, _)| self.0.contains_key(layer)) {
                fills.entry(layer).or_default().extend(fill.outlines.iter().filter_map(|outline| Area::new(&outline.points)).map(|area| (zone.net, area)));
            }
        }
        fills
    }

    fn layer_changes(&self, board: &Board, nets: &BTreeSet<i32>, lines: &[lines::Line], stack: &[PcbLayerId]) -> (usize, usize) {
        let mut returns: BTreeMap<&str, Vec<(f64, f64)>> = BTreeMap::new();
        for track in &board.tracks {
            if let BoardTrack::Via(via) = track && via.via_type == ViaType::Through {
                returns.entry(&board.nets[via.net as usize]).or_default().push(exact(via.pos));
            }
        }
        for pad in board.footprints.iter().flat_map(|footprint| &footprint.pads).filter(|pad| pad.attribute == PadAttrib::Pth && pad.net > 0) {
            returns.entry(&board.nets[pad.net as usize]).or_default().push(exact(pad.pos));
        }
        let mut touching: BTreeMap<(i32, i32, i32), BTreeSet<PcbLayerId>> = BTreeMap::new();
        for line in lines {
            for end in line.ends {
                touching.entry((line.net, end.x, end.y)).or_default().insert(line.layer);
            }
        }
        let (mut changes, mut without) = (0, 0);
        for track in &board.tracks {
            let BoardTrack::Via(via) = track else { continue };
            let Some(layers) = touching.get(&(via.net, via.pos.x, via.pos.y)).filter(|layers| nets.contains(&via.net) && layers.len() > 1) else { continue };
            let references: Vec<Vec<PcbLayerId>> = layers.iter().map(|&layer| self.beside(stack, layer)).filter(|beside| !beside.is_empty()).collect();
            if references.len() < 2 {
                continue;
            }
            changes += 1;
            let shared = references[0].iter().any(|layer| references.iter().all(|beside| beside.contains(layer)));
            let near = |net: &str| returns.get(net).into_iter().flatten().any(|&at| apart(at, exact(via.pos)) <= RETURN_VIA_NM);
            without += usize::from(!shared && !references.iter().all(|beside| beside.iter().any(|layer| near(&self.0[layer]))));
        }
        (changes, without)
    }

    pub(super) fn under(&self, board: &Board, nets: &BTreeSet<i32>) -> Option<ReturnPath> {
        if self.0.is_empty() {
            return None;
        }
        let stack = board.enabled_layers.cu_stack();
        let fills = self.fills(board);
        let lines = lines::of(board, nets);
        let mut gaps: Vec<f64> = Vec::new();
        let mut open_ends: BTreeMap<(i32, PcbLayerId, i32, i32), Vec<usize>> = BTreeMap::new();
        let (mut length, mut without) = (0.0, 0.0);
        for line in &lines {
            let beside = self.beside(&stack, line.layer);
            let supported = |(x, y): (f64, f64)| beside.iter().filter_map(|layer| fills.get(layer)).flatten().any(|(_, area)| area.contains(V2::new(x as i32, y as i32)));
            let samples = line.samples(SAMPLE_NM);
            let mut gap = None;
            for (at, (point, part)) in samples.iter().enumerate() {
                length += part;
                if supported(*point) {
                    gap = None;
                    continue;
                }
                without += part;
                let here = *gap.get_or_insert_with(|| {
                    gaps.push(0.0);
                    gaps.len() - 1
                });
                gaps[here] += part;
                for (end, first) in [(0, 0), (1, samples.len() - 1)] {
                    if at == first {
                        open_ends.entry((line.net, line.layer, line.ends[end].x, line.ends[end].y)).or_default().push(here);
                    }
                }
            }
        }
        let mut groups = Groups::new(gaps.len());
        for meeting in open_ends.values() {
            for pair in meeting.windows(2) {
                groups.join(pair[0], pair[1]);
            }
        }
        let mut whole: BTreeMap<usize, f64> = BTreeMap::new();
        for (at, gap) in gaps.iter().enumerate() {
            *whole.entry(groups.home(at)).or_default() += gap;
        }
        let (layer_changes, layer_changes_without_return) = self.layer_changes(board, nets, &lines, &stack);
        Some(ReturnPath {
            length_mm: length / 1e6,
            without_plane_mm: without / 1e6,
            longest_gap_mm: whole.into_values().fold(0.0, f64::max) / 1e6,
            layer_changes,
            layer_changes_without_return,
        })
    }
}
