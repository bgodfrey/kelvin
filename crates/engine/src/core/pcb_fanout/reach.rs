use std::collections::HashSet;

use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::{Item, ItemRef};
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::layer::{B_CU, F_CU, Lset, PcbLayerId};
use crate::pcb::pad::Pad;
use crate::pcb::polyline::LineChain;
use crate::pcb::shape_geom::geom_chain;
use crate::pcb::track::BoardTrack;

const PLANE_MIN_AREA: f64 = 4e12;
const SMALL_PLANE_AREA: f64 = 0.5e12;

pub(super) fn copper(board: &Board, pad: &Pad) -> Lset {
    pad.padstack.layer_set.and(board.enabled_layers).copper_only()
}

pub(super) fn stub_layers(board: &Board, pad: &Pad) -> Vec<PcbLayerId> {
    let layers = copper(board, pad);
    if layers.count() > 1 { [F_CU, B_CU].into_iter().filter(|&layer| layers.contains(layer)).collect() } else { layers.seq().collect() }
}

fn area(outline: &LineChain) -> f64 {
    let mut chain = geom_chain(outline);
    chain.set_closed(true);
    chain.area(true)
}

pub(super) fn plane_sized(outlines: &[LineChain], index: usize) -> bool {
    let Some(own) = outlines.get(index).map(area) else { return false };
    own >= PLANE_MIN_AREA || (crate::backplane::compatible() && own >= SMALL_PLANE_AREA && outlines.iter().all(|other| area(other) <= own))
}

pub(super) struct Reach<'a> {
    board: &'a Board,
    connectivity: ConnectivityData,
    distance: i32,
}

impl<'a> Reach<'a> {
    pub(super) fn new(board: &'a Board, distance: i32) -> Reach<'a> {
        Reach { board, connectivity: ConnectivityData::build(&mut board.clone()), distance }
    }

    pub(super) fn covered(&self, item: ItemRef) -> bool {
        let Some(pad) = super::is_pad(self.board, item) else { return false };
        (copper(self.board, pad).count() > 1 && !self.planes_joined(item).is_empty())
            || stub_layers(self.board, pad).into_iter().any(|layer| self.covered_on(item, pad, layer))
    }

    fn near(&self, pad: &Pad, at: V2, extra: i32) -> bool {
        pad.hit_test(at, self.distance.saturating_add(extra), self.board.design.max_error)
    }

    pub(super) fn drops(&self, item: ItemRef, layer: PcbLayerId) -> Vec<(V2, &'static str)> {
        let Some(pad) = super::is_pad(self.board, item) else { return Vec::new() };
        let mut drops = Vec::new();
        for (index, track) in (0..).zip(self.board.tracks.iter()) {
            let BoardTrack::Via(via) = track else { continue };
            let id = ItemRef::Track(index);
            if via.net == pad.net && self.near(pad, via.pos, 0) && self.board.item_layer_set(id).contains(layer) && self.joins_another(id, layer) {
                drops.push((via.pos, "existing via"));
            }
        }
        for (footprint, owner) in (0..).zip(self.board.footprints.iter()) {
            for (index, other) in (0..).zip(owner.pads.iter()) {
                let id = ItemRef::Pad { footprint, pad: index };
                let layers = copper(self.board, other);
                if id != item && other.net == pad.net && layers.count() > 1 && layers.contains(layer) && self.near(pad, other.pos, 0) && self.joins_another(id, layer) {
                    drops.push((other.pos, "existing through-hole pad"));
                }
            }
        }
        let apart = |at: V2| (i128::from(at.x) - i128::from(pad.pos.x)).pow(2) + (i128::from(at.y) - i128::from(pad.pos.y)).pow(2);
        drops.sort_by_key(|&(at, _)| (apart(at), at.x, at.y));
        drops
    }

    fn planes_joined(&self, item: ItemRef) -> Vec<PcbLayerId> {
        let items = &self.connectivity.algo.list.items;
        let net = self.board.item_net(item);
        let mut layers = Vec::new();
        for &id in self.connectivity.algo.item_entry(item) {
            for &next in items[id].connected_items() {
                let other = &items[next];
                let (Some(island), ItemRef::Zone(index)) = (&other.zone, other.parent) else { continue };
                let zone = self.board.zone(index);
                let layer = other.board_layer();
                if other.valid() && zone.net == net && !zone.is_teardrop_area() && zone.fills.get(&layer).is_some_and(|fill| plane_sized(&fill.outlines, island.subpoly_index as usize)) {
                    layers.push(layer);
                }
            }
        }
        layers
    }

    fn joins_another(&self, item: ItemRef, layer: PcbLayerId) -> bool {
        self.planes_joined(item).into_iter().any(|plane| plane != layer)
    }

    fn covered_on(&self, start: ItemRef, pad: &Pad, layer: PcbLayerId) -> bool {
        let items = &self.connectivity.algo.list.items;
        let mut queue = self.connectivity.algo.item_entry(start).to_vec();
        let mut seen: HashSet<usize> = queue.iter().copied().collect();
        while let Some(id) = queue.pop() {
            for &next in items[id].connected_items() {
                let item = &items[next];
                if !item.valid() || self.board.item_net(item.parent) != pad.net || !seen.insert(next) {
                    continue;
                }
                let carries = match self.board.item(item.parent) {
                    Item::Zone(_) => item.board_layer() == layer,
                    Item::Track(track) => {
                        track.layer == layer && [Some(track.start), track.mid, Some(track.end)].into_iter().flatten().all(|at| self.near(pad, at, track.width / 2))
                    }
                    Item::Via(via) => {
                        let near = self.near(pad, via.pos, 0);
                        if near && self.joins_another(item.parent, layer) {
                            return true;
                        }
                        near
                    }
                    Item::Pad(other) => {
                        let near = self.near(pad, other.pos, 0);
                        if near && copper(self.board, other).count() > 1 && self.joins_another(item.parent, layer) {
                            return true;
                        }
                        near && copper(self.board, other).contains(layer)
                    }
                    Item::Shape(_) => false,
                };
                if carries {
                    queue.push(next);
                }
            }
        }
        false
    }
}
