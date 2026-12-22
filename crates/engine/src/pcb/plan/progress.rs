// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/backplane/board_plan.cpp (PLAN_PROGRESS): how far the board
// has come with its plan.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::item::{Drawing, PCB_PAD_T};

use super::{Audit, BoardPlan, Corridor, Status};

#[derive(Debug, Clone, Default)]
pub struct ItemProgress {
    pub state: &'static str,
    pub routed: i32,
    pub total: i32,
    pub problems: Vec<usize>,
    pub drc: usize,
    pub unrouted: usize,
}

impl ItemProgress {
    pub fn problem_count(&self) -> usize {
        self.problems.len() + self.drc + self.unrouted
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Count {
    pub all: i32,
    pub done: i32,
}

#[derive(Debug, Clone, Default)]
pub struct Progress {
    pub items: BTreeMap<String, ItemProgress>,
    pub layers: BTreeMap<String, Count>,
    pub parts: BTreeMap<String, Count>,
}

pub fn marker_counts(board: &Board) -> BTreeMap<String, usize> {
    let named: BTreeSet<Kiid> = board.markers.iter().flat_map(|marker| marker.items.iter().take(2).copied()).collect();
    if named.is_empty() {
        return BTreeMap::new();
    }
    let pads = board.footprints.iter().flat_map(|footprint| &footprint.pads).map(|pad| (pad.uuid, pad.net));
    let tracks = board.tracks.iter().map(|track| (track.uuid(), track.net()));
    let zones = board.zones.iter().map(|zone| (zone.uuid, zone.net));
    let shapes = board.drawings.iter().filter_map(|drawing| match drawing {
        Drawing::Shape(shape) => Some((shape.uuid, shape.net)),
        _ => None,
    });
    let nets: BTreeMap<Kiid, i32> = pads.chain(tracks).chain(zones).chain(shapes).filter(|(id, _)| named.contains(id)).collect();
    let mut counts = BTreeMap::new();
    for net in board.markers.iter().flat_map(|marker| marker.items.iter().take(2)).filter_map(|id| nets.get(id)) {
        *counts.entry(board.net_name(*net).to_owned()).or_default() += 1;
    }
    counts
}

fn state(status: Status, edited: bool) -> &'static str {
    if status == Status::Proposed && edited { "edited" } else { status.name() }
}

impl Progress {
    pub fn run(plan: &BoardPlan, board: &Board, connectivity: Option<&ConnectivityData>, audit: &Audit) -> Progress {
        let mut out = Progress::default();
        let unrouted_nets = connectivity.map(|connectivity| out.count_parts(board, connectivity)).unwrap_or_default();
        let markers = marker_counts(board);
        let problems = |ids: &[&str]| {
            let named = |(index, warning): (usize, &super::audit::Warning)| warning.items.iter().any(|item| ids.contains(&item.as_str())).then_some(index);
            audit.warnings.iter().enumerate().filter_map(named).collect::<Vec<_>>()
        };
        for corridor in &plan.corridors {
            let (drc, unrouted) = trouble(plan, board, corridor, &markers, &unrouted_nets);
            let item = ItemProgress { state: state(corridor.status, corridor.edited), routed: corridor.routed, total: corridor.total, problems: problems(&[&corridor.id, &corridor.group]), drc, unrouted };
            out.items.insert(corridor.id.clone(), item);
            let layer = out.layers.entry(corridor.layer.clone()).or_default();
            layer.all += 1;
            layer.done += i32::from(matches!(corridor.status, Status::Routed | Status::Verified));
        }
        for plane in &plan.planes {
            let item = ItemProgress { state: state(plane.status, plane.edited), problems: problems(&[&plane.id]), ..ItemProgress::default() };
            out.items.insert(plane.id.clone(), item);
        }
        out
    }

    fn count_parts(&mut self, board: &Board, connectivity: &ConnectivityData) -> BTreeSet<i32> {
        let mut pads_on_net: BTreeMap<i32, usize> = BTreeMap::new();
        for pad in board.footprints.iter().flat_map(|footprint| &footprint.pads).filter(|pad| pad.net > 0) {
            pads_on_net.entry(pad.net).or_insert_with(|| connectivity.net_items(pad.net, &[PCB_PAD_T]).len());
        }
        let open: BTreeSet<ItemRef> = connectivity.unconnected_edges().iter().flat_map(|edge| [edge.source, edge.target]).collect();
        let mut nets = BTreeSet::new();
        for (index, footprint) in board.footprints.iter().enumerate() {
            let part = self.parts.entry(footprint.reference().to_owned()).or_default();
            for (pad_index, pad) in footprint.pads.iter().enumerate().filter(|(_, pad)| pad.net > 0 && pads_on_net[&pad.net] >= 2) {
                part.all += 1;
                if open.contains(&ItemRef::Pad { footprint: index as u32, pad: pad_index as u32 }) {
                    nets.insert(pad.net);
                } else {
                    part.done += 1;
                }
            }
        }
        nets
    }

    pub fn items_json(&self) -> Value {
        let item = |(id, item): (&String, &ItemProgress)| {
            let count = item.problem_count();
            let entry = json!({ "state": item.state, "routed": item.routed, "total": item.total, "problems": item.problems, "drc": item.drc,
                                "unrouted": item.unrouted, "problem_count": count });
            (id.clone(), entry)
        };
        Value::Object(self.items.iter().map(item).collect())
    }

    pub fn to_json(&self) -> Value {
        let counts = |of: &BTreeMap<String, Count>, all: &str, done: &str| Value::Object(of.iter().map(|(key, count)| (key.clone(), json!({ all: count.all, done: count.done }))).collect());
        json!({ "items": self.items_json(), "layers": counts(&self.layers, "groups", "done"), "parts": counts(&self.parts, "pins", "routed") })
    }
}

fn trouble(plan: &BoardPlan, board: &Board, corridor: &Corridor, markers: &BTreeMap<String, usize>, unrouted_nets: &BTreeSet<i32>) -> (usize, usize) {
    let has_copper = matches!(corridor.status, Status::Routed | Status::Verified | Status::Routing);
    let Some(group) = plan.group(&corridor.group).filter(|_| has_copper) else { return (0, 0) };
    let drc = group.nets.iter().filter_map(|net| markers.get(net)).sum();
    let open = |net: &&String| board.find_net_by_name(net).is_some_and(|code| unrouted_nets.contains(&code));
    let unrouted = if corridor.status == Status::Routing { 0 } else { group.nets.iter().filter(open).count() };
    (drc, unrouted)
}
