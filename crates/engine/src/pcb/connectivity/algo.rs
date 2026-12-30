// Port of KiCad 10.0.8 pcbnew/connectivity/connectivity_algo.cpp and connectivity_algo.h.

use crate::pcb::board::indices;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use rayon::prelude::*;
use rustc_hash::FxHashSet;

use crate::geom::stl_sort;

use crate::pcb::board::Board;
use crate::pcb::board_connected_item::{Item, ItemRef};
use crate::pcb::item::{Drawing, PCB_ARC_T, PCB_PAD_T, PCB_TRACE_T, PCB_VIA_T, PCB_ZONE_T};
use crate::pcb::layer::*;
use crate::pcb::pad::ZoneLayerOverride;
use crate::pcb::pad_geom::PadShapes;

use super::items::{CnCluster, CnItem, CnList, ItemId, Renumbered, ZoneLayer};

mod item_map;
mod stored;
mod triangulations;
pub use item_map::{Holders, ItemMap};
use stored::with_stored_triangulations;
pub use stored::zone_triangulation_text;
pub use triangulations::{cache_zone_fill_triangulation, ZoneTriangulations};
pub(crate) use triangulations::{zone_fill_poly_set, zone_layer_items};

const SEQUENTIAL_BELOW: usize = 64;

type Link = (ItemId, ItemId, Option<(ItemId, i32)>);

pub trait NetTarget {
    fn board(&self) -> &Board;
    fn write_item_net(&mut self, item: ItemRef, net: i32);
}

impl NetTarget for Board {
    fn board(&self) -> &Board {
        self
    }

    fn write_item_net(&mut self, item: ItemRef, net: i32) {
        self.set_item_net(item, net);
    }
}

pub struct ReadOnly<'a> {
    pub board: &'a Board,
    pub wrote: bool,
}

impl NetTarget for ReadOnly<'_> {
    fn board(&self) -> &Board {
        self.board
    }

    fn write_item_net(&mut self, _: ItemRef, _: i32) {
        self.wrote = true;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClusterSearchMode {
    Propagate,
    ConnectivityCheck,
    Ratsnest,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IsolatedIslands {
    pub isolated_outlines: Vec<i32>,
    pub single_connection_outlines: Vec<i32>,
}

impl ConnectivityAlgo {
    pub(crate) fn shrink_to_fit(&mut self) {
        self.list.shrink_to_fit();
        for cluster in self.conn_clusters.iter_mut().chain(&mut self.ratsnest_clusters) {
            cluster.shrink_to_fit();
        }
        self.conn_clusters.shrink_to_fit();
        self.ratsnest_clusters.shrink_to_fit();
        self.net_changes.shrink_to_fit();
        self.unsettled.shrink_to_fit();
    }

    #[cfg(test)]
    pub(crate) fn heap_bytes(&self) -> usize {
        let clusters = |list: &[CnCluster]| list.iter().map(CnCluster::heap_bytes).sum::<usize>();
        self.list.heap_bytes() + self.item_map.heap_bytes() + clusters(&self.conn_clusters) + clusters(&self.ratsnest_clusters) + self.net_changes.capacity() * std::mem::size_of::<(ItemRef, i32)>() + self.dirty_nets.capacity() + self.unsettled.capacity() * std::mem::size_of::<ItemId>()
    }
}

#[derive(Default)]
pub struct ConnectivityAlgo {
    pub list: CnList,
    pub item_map: ItemMap,
    pub conn_clusters: Vec<CnCluster>,
    pub ratsnest_clusters: Vec<CnCluster>,
    pub net_changes: Vec<(ItemRef, i32)>,
    pub keep_nets: bool,
    dirty_nets: Vec<bool>,
    next_cluster_serial: u64,
    settled: bool,
    unsettled: Vec<ItemId>,
    zone_nets_for_every_via: bool,
    pairs_as_built: bool,
}

fn zone_layer_jobs(board: &Board) -> Vec<(usize, PcbLayerId)> {
    let mut jobs = Vec::new();
    for (zi, zone) in board.zones.iter().enumerate() {
        if zone.layers.and(Lset::all_cu()).any() {
            let layers = board.enabled_layers.and(zone.layers).and(Lset::all_cu());
            jobs.extend(layers.seq().map(|layer| (zi, layer)));
        }
    }
    jobs
}

fn largest_first<T: Send>(board: &Board, jobs: &[(usize, PcbLayerId)], job: impl Fn(usize, PcbLayerId) -> T + Sync) -> Vec<T> {
    if let [(zi, layer)] = *jobs {
        return vec![job(zi, layer)];
    }
    let points = |&(zi, layer): &(usize, PcbLayerId)| board.zones[zi].fills.get(&layer).map_or(0, |fill| fill.outlines.iter().map(|o| o.points.len()).sum::<usize>());
    let mut order: Vec<usize> = (0..jobs.len()).collect();
    order.sort_by_key(|&j| std::cmp::Reverse(points(&jobs[j])));
    let slots: Vec<Mutex<Option<T>>> = jobs.iter().map(|_| Mutex::new(None)).collect();
    rayon::scope_fifo(|scope| {
        for &j in &order {
            let (slots, job) = (&slots, &job);
            scope.spawn_fifo(move |_| {
                let (zi, layer) = jobs[j];
                *slots[j].lock().expect("a zone job slot is written once") = Some(job(zi, layer));
            });
        }
    });
    slots.into_iter().map(|slot| slot.into_inner().expect("a zone job slot is written once").expect("each zone job runs")).collect()
}

pub fn cache_zone_triangulations(board: &Board) {
    cache_zone_triangulations_with(board, crate::cache::Cache::open());
}

pub fn cache_zone_triangulations_with(board: &Board, cache: Option<crate::cache::Cache>) {
    let jobs = zone_layer_jobs(board);
    with_stored_triangulations(board, &jobs, cache, || {
        largest_first(board, &jobs, |zi, layer| {
            zone_layer_items(board, zi, layer);
        });
    });
}

fn zone_layers_in_parallel(board: &Board, jobs: &[(usize, PcbLayerId)]) -> Vec<Vec<Arc<ZoneLayer>>> {
    largest_first(board, jobs, |zi, layer| zone_layer_items(board, zi, layer))
}

impl ConnectivityAlgo {
    pub fn item_exists(&self, item: ItemRef) -> bool {
        self.item_map.contains_key(&item)
    }

    pub fn item_entry(&self, item: ItemRef) -> &[ItemId] {
        self.item_map.get(&item).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn is_net_dirty(&self, net: i32) -> bool {
        net >= 0 && self.dirty_nets.get(net as usize).copied().unwrap_or(false)
    }

    pub fn clear_dirty_flags(&mut self) {
        self.dirty_nets.iter_mut().for_each(|d| *d = false);
    }

    pub fn renumber_when_mostly_deleted(&mut self) -> Option<Renumbered> {
        let renumbered = self.list.renumber_when_mostly_deleted()?;
        Some(self.renumbered(renumbered))
    }

    pub fn renumber_in_build_order(&mut self, board: &Board) -> Option<Renumbered> {
        self.list.remove_invalid_items();
        let pads = (0..).zip(board.footprints.iter()).flat_map(|(fi, footprint)| (0..footprint.pads.len()).map(move |pi| ItemRef::Pad { footprint: fi, pad: pi as u32 }));
        let parents = (0..board.zones.len())
            .map(|zi| ItemRef::Zone(zi as u32))
            .chain(indices(&board.tracks).map(ItemRef::Track))
            .chain(pads)
            .chain(indices(&board.drawings).map(ItemRef::Shape));
        let order: Vec<ItemId> = parents.flat_map(|parent| self.item_entry(parent).iter().copied()).collect();
        if order.len() != self.list.order.len() {
            return None;
        }
        let renumbered = self.list.renumber_in(order);
        Some(self.renumbered(renumbered))
    }

    fn renumbered(&mut self, renumbered: Renumbered) -> Renumbered {
        self.item_map.renumber(&renumbered.items);
        for cluster in self.conn_clusters.iter_mut().chain(&mut self.ratsnest_clusters) {
            cluster.renumber(&renumbered.items);
        }
        self.unsettled = self.unsettled.iter().filter_map(|&id| renumbered.items[id]).collect();
        renumbered
    }

    fn give_zone_nets_to_every_via(&mut self, board: &mut impl NetTarget) {
        let items = &self.list.items;
        let vias: Vec<(ItemId, Vec<i32>)> = self
            .list
            .order
            .iter()
            .filter(|&&id| items[id].valid() && items[id].kicad_type == PCB_VIA_T && items[id].can_change_net())
            .filter(|&&id| !items[id].connected_items().is_empty() && items[id].connected_items().iter().all(|&c| items[c].kicad_type == PCB_ZONE_T))
            .map(|&id| (id, items[id].connected_items().iter().map(|&c| items[c].net()).collect()))
            .collect();
        for (id, zone_nets) in vias {
            let parent = self.list.items[id].parent;
            let existing = board.board().item_net(parent);
            if !zone_nets.contains(&existing) {
                self.net_changes.push((parent, existing));
                self.set_parent_net(board, parent, zone_nets.into_iter().min().unwrap_or(i32::MAX));
            }
        }
    }

    pub fn net_count(&self) -> usize {
        self.dirty_nets.len()
    }

    pub fn mark_net_as_dirty(&mut self, net: i32) {
        if net < 0 {
            return;
        }
        let net = net as usize;
        if self.dirty_nets.len() <= net {
            let last_net = self.dirty_nets.len().saturating_sub(1);
            self.dirty_nets.resize(net + 1, false);
            for d in &mut self.dirty_nets[last_net..=net] {
                *d = true;
            }
        }
        self.dirty_nets[net] = true;
    }

    fn mark_item_net_as_dirty(&mut self, board: &Board, item: ItemRef) {
        self.mark_net_as_dirty(board.item_net(item));
    }

    pub fn build(&mut self, board: &Board) {
        for (zi, zone) in (0..).zip(board.zones.iter()) {
            if !zone.layers.and(Lset::all_cu()).any() {
                continue;
            }
            self.item_map.insert(ItemRef::Zone(zi), Vec::new());
            self.mark_net_as_dirty(zone.net);
        }
        let jobs = zone_layer_jobs(board);
        let (slots, zone_layers) = with_stored_triangulations(board, &jobs, crate::cache::Cache::open(), || rayon::join(|| self.build_items(board, &jobs), || zone_layers_in_parallel(board, &jobs)));
        for (slots, zitems) in slots.into_iter().zip(zone_layers) {
            assert_eq!(slots.len(), zitems.len(), "a zone layer has one item for each outline of its fill");
            for (id, zitem) in slots.zip(zitems) {
                self.list.items[id].zone = Some(zitem);
            }
        }
    }

    fn build_items(&mut self, board: &Board, jobs: &[(usize, PcbLayerId)]) -> Vec<std::ops::Range<ItemId>> {
        let mut slots = Vec::with_capacity(jobs.len());
        for &(zi, layer) in jobs {
            let parent = ItemRef::Zone(zi as u32);
            let outlines = board.zones[zi].fills.get(&layer).map_or(0, |fill| fill.outlines.len());
            let first = self.list.items.len();
            for _ in 0..outlines {
                let id = self.list.add_zone_layer_slot(board, parent, layer);
                self.item_map.push(parent, id);
            }
            slots.push(first..self.list.items.len());
        }
        for ti in indices(&board.tracks) {
            self.add(board, ItemRef::Track(ti));
        }
        let pads: Vec<ItemRef> = board
            .footprints
            .iter()
            .enumerate()
            .flat_map(|(fi, footprint)| (0..footprint.pads.len()).map(move |pi| ItemRef::Pad { footprint: fi as u32, pad: pi as u32 }))
            .collect();
        self.add_footprint_pads(board, &pads);
        for (di, drawing) in (0..).zip(board.drawings.iter()) {
            if let Drawing::Shape(shape) = drawing {
                if shape.layer.is_copper() {
                    self.add(board, ItemRef::Shape(di));
                }
            }
        }
        slots
    }

    pub fn add(&mut self, board: &Board, item: ItemRef) -> bool {
        self.add_with(board, item, None)
    }

    pub fn add_footprint_pads(&mut self, board: &Board, pads: &[ItemRef]) -> Vec<Option<crate::geom::box2::Box2I>> {
        let shapes_of = |&pad: &ItemRef| match board.item(pad) {
            Item::Pad(found) if board.item_is_on_copper(pad) && found.is_on_copper_layer() => Some(found.build_effective_shapes(board.design.max_error)),
            _ => None,
        };
        let shapes: Vec<Option<PadShapes>> = match pads.len() < SEQUENTIAL_BELOW {
            true => pads.iter().map(shapes_of).collect(),
            false => pads.par_iter().map(shapes_of).collect(),
        };
        let boxes = shapes.iter().map(|shapes| shapes.as_ref().map(|shapes| shapes.bbox)).collect();
        for (&pad, shapes) in pads.iter().zip(shapes) {
            self.add_with(board, pad, shapes);
        }
        boxes
    }

    fn add_with(&mut self, board: &Board, item: ItemRef, pad_shapes: Option<PadShapes>) -> bool {
        if !board.item_is_on_copper(item) {
            return false;
        }
        if self.item_map.get(&item).is_some_and(|e| !e.is_empty()) {
            return false;
        }
        match board.item(item) {
            Item::Pad(_) => {
                let id = match pad_shapes {
                    Some(shapes) => self.list.add_pad_shapes(board, item, shapes),
                    None => self.list.add_pad(board, item),
                };
                self.item_map.insert(item, id.into_iter().collect());
            }
            Item::Track(_) => {
                let id = self.list.add_track(board, item);
                self.item_map.insert(item, vec![id]);
            }
            Item::Via(_) => {
                let id = self.list.add_via(board, item);
                self.item_map.insert(item, vec![id]);
            }
            Item::Shape(shape) => {
                if !shape.layer.is_copper() {
                    return false;
                }
                let id = self.list.add_shape(board, item);
                self.item_map.insert(item, vec![id]);
            }
            Item::Zone(zone) => {
                self.item_map.insert(item, Vec::new());
                let layers = board.enabled_layers.and(zone.layers);
                let ItemRef::Zone(zi) = item else { unreachable!() };
                for layer in layers.seq() {
                    for zl in zone_layer_items(board, zi as usize, layer) {
                        let id = self.list.add_zone_layer(board, item, zl);
                        self.list.add_zone_layer_anchors(id);
                        self.item_map.push(item, id);
                    }
                }
            }
        }
        self.mark_item_net_as_dirty(board, item);
        true
    }

    pub fn add_zones(&mut self, board: &Board, zones: &[u32]) {
        let zones: Vec<u32> = zones
            .iter()
            .copied()
            .filter(|&z| board.item_is_on_copper(ItemRef::Zone(z)) && !self.item_map.get(&ItemRef::Zone(z)).is_some_and(|e| !e.is_empty()))
            .collect();
        let jobs: Vec<(usize, PcbLayerId)> = zones
            .iter()
            .flat_map(|&z| board.enabled_layers.and(board.zone(z).layers).seq().map(move |layer| (z as usize, layer)))
            .collect();
        let zone_layers = zone_layers_in_parallel(board, &jobs);
        let mut zone_layers = jobs.iter().map(|&(z, _)| z as u32).zip(zone_layers).peekable();
        for &z in &zones {
            let item = ItemRef::Zone(z);
            self.item_map.insert(item, Vec::new());
            while let Some((_, layers)) = zone_layers.next_if(|(owner, _)| *owner == z) {
                for zl in layers {
                    let id = self.list.add_zone_layer(board, item, zl);
                    self.list.add_zone_layer_anchors(id);
                    self.item_map.push(item, id);
                }
            }
            self.mark_item_net_as_dirty(board, item);
        }
    }

    pub fn remove(&mut self, board: &Board, item: ItemRef) -> bool {
        self.mark_item_net_as_dirty(board, item);
        let Some(entry) = self.item_map.remove(&item) else { return true };
        for id in entry {
            self.list.items[id].set_valid(false);
        }
        self.list.set_dirty(true);
        self.list.set_has_invalid(true);
        true
    }

    pub fn remove_invalid_refs(&mut self) {
        let valid = self.list.valid_flags();
        let mut holders: Vec<ItemId> = Vec::new();
        for &id in self.list.order.iter().filter(|&&id| !valid[id]) {
            holders.push(id);
            holders.extend_from_slice(self.list.items[id].connected_items());
        }
        holders.sort_unstable();
        holders.dedup();
        for id in holders {
            self.list.items[id].remove_invalid_refs(&valid);
        }
    }

    pub fn search_connections(&mut self, board: &mut impl NetTarget) {
        self.remove_invalid_refs();
        self.list.remove_invalid_items();
        let dirty_items: Vec<ItemId> = self.list.order.iter().copied().filter(|&id| self.list.items[id].dirty()).collect();
        if self.list.is_dirty() {
            let shared: &Board = board.board();
            let nearby = |&id: &ItemId| {
                let mut found = Vec::new();
                self.list.find_nearby(id, |candidate| found.push((id, candidate)));
                found
            };
            let pairs: Vec<(ItemId, ItemId)> = match dirty_items.len() < SEQUENTIAL_BELOW {
                true => dirty_items.iter().flat_map(nearby).collect(),
                false => dirty_items.par_iter().flat_map_iter(nearby).collect(),
            };
            let link = |&(id, candidate): &(ItemId, ItemId)| self.link(shared, id, candidate);
            let links: Vec<Link> = match pairs.len() < SEQUENTIAL_BELOW {
                true => pairs.iter().filter_map(link).collect(),
                false => pairs.par_iter().filter_map(link).collect(),
            };
            let mut deferred: Vec<(ItemId, i32)> = Vec::new();
            for (a, b, defer) in links {
                deferred.extend(defer);
                self.connect(a, b);
            }
            stl_sort::sort_by(&mut deferred, |a, b| a.0 < b.0);
            let mut it = 0;
            while it < deferred.len() {
                let cn_item = deferred[it].0;
                let mut group_end = it;
                while group_end < deferred.len() && deferred[group_end].0 == cn_item {
                    group_end += 1;
                }
                let items = &self.list.items;
                let has_non_zone = items[cn_item].connected_items().iter().any(|&c| items[c].kicad_type != PCB_ZONE_T);
                if !has_non_zone {
                    let parent = items[cn_item].parent;
                    let existing = board.board().item_net(parent);
                    let keep_existing = deferred[it..group_end].iter().any(|e| e.1 == existing);
                    if !keep_existing && !self.keep_nets {
                        let best = deferred[it..group_end].iter().map(|e| e.1).min().unwrap_or(i32::MAX);
                        self.net_changes.push((parent, existing));
                        self.set_parent_net(board, parent, best);
                    }
                }
                it = group_end;
            }
        }
        self.list.clear_dirty_flags();
    }

    fn set_parent_net(&mut self, board: &mut impl NetTarget, parent: ItemRef, net: i32) {
        board.write_item_net(parent, net);
        let net = board.board().item_net(parent);
        for &id in self.item_map.get(&parent).into_iter().flatten() {
            self.list.items[id].set_net(net);
        }
    }

    fn connect(&mut self, a: ItemId, b: ItemId) {
        self.list.items[a].connect(b);
        self.list.items[b].connect(a);
    }

    fn link(&self, board: &Board, item: ItemId, candidate: ItemId) -> Option<Link> {
        let items = &self.list.items;
        let (item, candidate) = match self.pairs_as_built && candidate < item && !items[candidate].dirty() {
            true => (candidate, item),
            false => (item, candidate),
        };
        let (ci, mi) = (&items[candidate], &items[item]);
        if !ci.valid() || !mi.valid() {
            return None;
        }
        if ci.parent == mi.parent {
            return None;
        }
        if !ci.can_change_net() && !mi.can_change_net() && ci.net() != mi.net() {
            return None;
        }
        if ci.dirty() && candidate < item {
            return None;
        }
        let (a_zone, b_zone) = (ci.kicad_type == PCB_ZONE_T, mi.kicad_type == PCB_ZONE_T);
        if a_zone && b_zone {
            return check_zone_zone_connection(mi, ci).then_some((item, candidate, None));
        }
        if a_zone {
            return self.zone_item_link(board, candidate, item);
        }
        if b_zone {
            return self.zone_item_link(board, item, candidate);
        }
        let common = board
            .item_layer_set(ci.parent)
            .and(board.item_layer_set(mi.parent))
            .and(board.enabled_layers);
        for layer in common.seq() {
            let shape_a = ci.effective_shape(board, layer, !conditionally_flashed(board, ci.parent, layer));
            let shape_b = mi.effective_shape(board, layer, !conditionally_flashed(board, mi.parent, layer));
            if shape_a.collide(&shape_b) {
                return Some((item, candidate, None));
            }
        }
        None
    }

    fn zone_item_link(&self, board: &Board, zone_id: ItemId, item_id: ItemId) -> Option<Link> {
        let items = &self.list.items;
        let (zone_item, item) = (&items[zone_id], &items[item_id]);
        let zl = zone_item.zone.as_ref().expect("a zone item has a zone layer");
        if matches!(item.kicad_type, PCB_TRACE_T | PCB_ARC_T) && !zl.may_touch_track(item.bbox()) {
            return None;
        }
        let layer = zl.layer;
        if !board.item_is_on_layer(item.parent, layer) {
            return None;
        }
        match board.item(item.parent) {
            Item::Pad(pad) => {
                if pad.conditionally_flashed(layer) && pad.zone_layer_override(layer) == ZoneLayerOverride::ForceNoZoneConnection {
                    return None;
                }
                if pad.is_backdrilled_or_post_machined(layer, board) {
                    return None;
                }
            }
            Item::Via(via) => {
                if via.conditionally_flashed(layer) && via.zone_layer_override(layer) == ZoneLayerOverride::ForceNoZoneConnection {
                    return None;
                }
                if via.is_backdrilled_or_post_machined(layer, board) {
                    return None;
                }
            }
            _ => {}
        }
        let hit = (0..item.anchor_count()).any(|i| zl.contains_point(item.get_anchor(i, board, &self.list.anchors)))
            || item.effective_shape(board, layer, true).as_ref().is_some_and(|s| zl.collide(s));
        if !hit {
            return None;
        }
        let defer = (item.kicad_type == PCB_VIA_T && item.can_change_net()).then(|| (item_id, zone_item.net()));
        Some((zone_id, item_id, defer))
    }

    pub fn search_clusters(&mut self, board: &mut impl NetTarget, mode: ClusterSearchMode) -> Vec<CnCluster> {
        self.search_clusters_filtered(board, mode, mode == ClusterSearchMode::Propagate, -1)
    }

    pub fn search_clusters_filtered(
        &mut self,
        board: &mut impl NetTarget,
        mode: ClusterSearchMode,
        exclude_zones: bool,
        single_net: i32,
    ) -> Vec<CnCluster> {
        if self.list.is_dirty() {
            self.search_connections(board);
        }
        let mut serial = self.next_cluster_serial;
        let clusters = self.collect_clusters(board.board(), mode, exclude_zones, single_net, &mut serial);
        self.next_cluster_serial = serial;
        clusters
    }

    #[cfg(test)]
    pub fn search_clean_clusters(&self, board: &Board, mode: ClusterSearchMode, exclude_zones: bool, single_net: i32) -> Vec<CnCluster> {
        assert!(!self.list.is_dirty(), "a shared cluster search needs searched connections");
        self.collect_clusters(board, mode, exclude_zones, single_net, &mut self.next_cluster_serial.clone())
    }

    pub fn clean_cluster_parents(&self, item: ItemRef, mode: ClusterSearchMode, exclude_zones: bool, single_net: i32) -> Vec<ItemRef> {
        assert!(!self.list.is_dirty(), "a shared cluster search needs searched connections");
        let within_any_net = mode != ClusterSearchMode::Propagate;
        let items = &self.list.items;
        let walkable = |id: ItemId| items[id].valid() && !(exclude_zones && items[id].kicad_type == PCB_ZONE_T);
        let mut queue: Vec<ItemId> = self
            .item_entry(item)
            .iter()
            .copied()
            .filter(|&id| {
                let net = items[id].net();
                walkable(id) && !(within_any_net && net <= 0) && !(single_net >= 0 && net != single_net)
            })
            .collect();
        let mut seen: FxHashSet<ItemId> = queue.iter().copied().collect();
        let mut at = 0;
        while let Some(&current) = queue.get(at) {
            at += 1;
            for &next in items[current].connected_items() {
                if walkable(next) && !(within_any_net && items[next].net() != items[current].net()) && seen.insert(next) {
                    queue.push(next);
                }
            }
        }
        queue.into_iter().map(|id| items[id].parent).collect()
    }

    fn collect_clusters(
        &self,
        board: &Board,
        mode: ClusterSearchMode,
        exclude_zones: bool,
        single_net: i32,
        serial: &mut u64,
    ) -> Vec<CnCluster> {
        let within_any_net = mode != ClusterSearchMode::Propagate;
        let items = &self.list.items;
        let nets: Vec<i32> = items.iter().map(|item| item.net()).collect();
        let item_set: Vec<ItemId> = self
            .list
            .order
            .iter()
            .copied()
            .filter(|&id| {
                let item = &items[id];
                let net = nets[id];
                !(within_any_net && net <= 0)
                    && item.valid()
                    && !(single_net >= 0 && net != single_net)
                    && !(exclude_zones && item.kicad_type == PCB_ZONE_T)
            })
            .collect();
        let walkable = |id: ItemId| items[id].valid() && !(exclude_zones && items[id].kicad_type == PCB_ZONE_T);
        let joined = |a: ItemId, b: ItemId| !(within_any_net && nets[a] != nets[b]);
        let parents: Vec<AtomicUsize> = (0..items.len()).map(AtomicUsize::new).collect();
        self.list.order.par_iter().filter(|&&a| walkable(a)).for_each(|&a| {
            for &b in items[a].connected_items() {
                if b != a && walkable(b) && joined(a, b) {
                    union(&parents, a, b);
                }
            }
        });
        let mut first_of = vec![usize::MAX; items.len()];
        let mut roots = Vec::new();
        for root in item_set {
            let component = find(&parents, root);
            if first_of[component] == usize::MAX {
                first_of[component] = roots.len();
                roots.push(root);
            }
        }
        let visited: Vec<AtomicBool> = (0..items.len()).map(|_| AtomicBool::new(false)).collect();
        let first_serial = *serial;
        let clusters: Vec<CnCluster> = roots
            .par_iter()
            .enumerate()
            .map(|(at, &root)| {
                let mut cluster = CnCluster::new(first_serial + at as u64);
                visited[root].store(true, Ordering::Relaxed);
                let root_net = nets[root];
                let mut queue = VecDeque::from([root]);
                while let Some(current) = queue.pop_front() {
                    cluster.add(current, nets[current], items, board);
                    for &n in items[current].connected_items() {
                        let ni = &items[n];
                        if within_any_net && nets[n] != root_net {
                            continue;
                        }
                        if exclude_zones && ni.kicad_type == PCB_ZONE_T {
                            continue;
                        }
                        if !visited[n].load(Ordering::Relaxed) && ni.valid() {
                            visited[n].store(true, Ordering::Relaxed);
                            queue.push_back(n);
                        }
                    }
                }
                cluster
            })
            .collect();
        *serial += roots.len() as u64;
        in_net_order(clusters)
    }

    pub fn unsettle(&mut self) {
        self.settled = false;
    }

    pub fn unsettle_every_net(&mut self) {
        self.settled = false;
        self.zone_nets_for_every_via = true;
    }

    pub fn take_nets_from(&mut self, board: &Board) {
        for &id in &self.list.order {
            if self.list.items[id].valid() {
                let net = board.item_net(self.list.items[id].parent);
                self.list.items[id].set_net(net);
            }
        }
        self.net_changes.clear();
        self.settled = false;
        self.zone_nets_for_every_via = true;
        self.pairs_as_built = true;
    }

    pub fn propagate_nets(&mut self, board: &mut impl NetTarget) {
        self.update_jumper_pads(board.board());
        let mut seeds = self.change_seeds();
        let changes_before = self.net_changes.len();
        if self.list.is_dirty() {
            self.search_connections(board);
        }
        if std::mem::take(&mut self.zone_nets_for_every_via) && !self.keep_nets {
            self.give_zone_nets_to_every_via(board);
        }
        for &(parent, _) in &self.net_changes[changes_before..] {
            seeds.extend_from_slice(self.item_entry(parent));
        }
        if self.keep_nets {
            self.unsettled.extend(seeds);
            if self.unsettled.len() > self.list.order.len() {
                self.unsettled.clear();
                self.settled = false;
            }
            self.conn_clusters = Vec::new();
            return;
        }
        self.conn_clusters = match self.settled {
            true => {
                seeds.append(&mut self.unsettled);
                self.clusters_around(board.board(), seeds)
            }
            false => {
                self.unsettled.clear();
                self.search_clusters(board, ClusterSearchMode::Propagate)
            }
        };
        self.settled = true;
        self.propagate_connections(board);
    }

    fn change_seeds(&self) -> Vec<ItemId> {
        let items = &self.list.items;
        let mut seeds = Vec::new();
        for &id in &self.list.order {
            match items[id].valid() {
                true if items[id].dirty() => seeds.push(id),
                true => {}
                false => seeds.extend_from_slice(items[id].connected_items()),
            }
        }
        seeds
    }

    fn clusters_around(&mut self, board: &Board, seeds: Vec<ItemId>) -> Vec<CnCluster> {
        let items = &self.list.items;
        let walkable = |id: ItemId| items[id].valid() && items[id].kicad_type != PCB_ZONE_T;
        let mut reached = vec![false; items.len()];
        let mut roots = Vec::new();
        let mut pending = Vec::new();
        for seed in seeds {
            if !walkable(seed) || reached[seed] {
                continue;
            }
            reached[seed] = true;
            pending.push(seed);
            let mut root = seed;
            while let Some(current) = pending.pop() {
                root = root.min(current);
                for &n in items[current].connected_items() {
                    if walkable(n) && !reached[n] {
                        reached[n] = true;
                        pending.push(n);
                    }
                }
            }
            roots.push(root);
        }
        roots.sort_unstable();
        let mut visited = vec![false; items.len()];
        let first_serial = self.next_cluster_serial;
        let clusters: Vec<CnCluster> = roots
            .iter()
            .enumerate()
            .map(|(at, &root)| {
                let mut cluster = CnCluster::new(first_serial + at as u64);
                visited[root] = true;
                let mut queue = VecDeque::from([root]);
                while let Some(current) = queue.pop_front() {
                    cluster.add(current, items[current].net(), items, board);
                    for &n in items[current].connected_items() {
                        if items[n].kicad_type == PCB_ZONE_T || visited[n] || !items[n].valid() {
                            continue;
                        }
                        visited[n] = true;
                        queue.push_back(n);
                    }
                }
                cluster
            })
            .collect();
        self.next_cluster_serial += roots.len() as u64;
        in_net_order(clusters)
    }

    fn propagate_connections(&mut self, board: &mut impl NetTarget) {
        let clusters = std::mem::take(&mut self.conn_clusters);
        for cluster in &clusters {
            if cluster.is_conflicting() || !cluster.has_valid_net() {
                continue;
            }
            for &id in cluster.items() {
                let item = &self.list.items[id];
                if !item.valid() || !item.can_change_net() {
                    continue;
                }
                let parent = item.parent;
                let net = item.net();
                if net != cluster.origin_net() && !self.keep_nets {
                    self.mark_net_as_dirty(net);
                    self.mark_net_as_dirty(cluster.origin_net());
                    self.net_changes.push((parent, net));
                    self.set_parent_net(board, parent, cluster.origin_net());
                }
            }
        }
        self.conn_clusters = clusters;
    }

    pub fn get_clusters(&mut self, board: &mut impl NetTarget) -> &[CnCluster] {
        self.ratsnest_clusters = self.search_clusters(board, ClusterSearchMode::Ratsnest);
        &self.ratsnest_clusters
    }

    fn update_jumper_pads(&mut self, board: &Board) {
        let mut pads_by_footprint: BTreeMap<usize, BTreeMap<String, Vec<ItemId>>> = BTreeMap::new();
        for &id in &self.list.order {
            let item = &self.list.items[id];
            if !item.valid() || item.kicad_type != PCB_PAD_T {
                continue;
            }
            let ItemRef::Pad { footprint, .. } = item.parent else { continue };
            let fp = board.footprint(footprint);
            if !fp.duplicate_pad_numbers_are_jumpers && fp.jumper_pad_groups.is_empty() {
                continue;
            }
            let Item::Pad(pad) = board.item(item.parent) else { continue };
            pads_by_footprint.entry(footprint as usize).or_default().entry(pad.number.clone()).or_default().push(id);
        }
        for (footprint, pads_map) in &pads_by_footprint {
            let fp = &board.footprints[*footprint];
            if fp.duplicate_pad_numbers_are_jumpers {
                for pads in pads_map.values() {
                    self.connect_all(pads);
                }
            }
            for group in &fp.jumper_pad_groups {
                let to_connect: Vec<ItemId> =
                    group.iter().flat_map(|number| pads_map.get(number).into_iter().flatten().copied()).collect();
                self.connect_all(&to_connect);
            }
        }
    }

    fn connect_all(&mut self, list: &[ItemId]) {
        for i in 0..list.len() {
            for j in 1..list.len() {
                self.connect(list[i], list[j]);
            }
        }
    }

    pub fn fill_isolated_islands_map(&mut self, board: &mut Board, map: &mut BTreeMap<u32, BTreeMap<PcbLayerId, IsolatedIslands>>) {
        self.conn_clusters = self.search_clusters(board, ClusterSearchMode::ConnectivityCheck);
        let mut wanted: HashMap<(u32, PcbLayerId), (&mut IsolatedIslands, bool)> = HashMap::new();
        for (&zone, zone_islands) in map.iter_mut() {
            for (&layer, layer_islands) in zone_islands.iter_mut() {
                if board.zone(zone).fills.get(&layer).is_none_or(|f| f.outlines.is_empty()) {
                    continue;
                }
                wanted.insert((zone, layer), (layer_islands, true));
            }
        }
        for cluster in &self.conn_clusters {
            for &id in cluster.items() {
                let item = &self.list.items[id];
                let ItemRef::Zone(zone) = item.parent else { continue };
                let Some((layer_islands, not_in_connectivity)) = wanted.get_mut(&(zone, item.board_layer())) else { continue };
                let z = item.zone.as_ref().expect("a zone item has a zone layer");
                *not_in_connectivity = false;
                if cluster.is_orphaned() {
                    layer_islands.isolated_outlines.push(z.subpoly_index);
                } else if item.has_single_connection(&self.list.items) {
                    layer_islands.single_connection_outlines.push(z.subpoly_index);
                }
            }
        }
        for ((_, layer), (layer_islands, not_in_connectivity)) in wanted {
            if not_in_connectivity && layer.is_copper() {
                layer_islands.isolated_outlines.push(0);
            }
        }
    }
}

fn find(parents: &[AtomicUsize], mut item: usize) -> usize {
    loop {
        let parent = parents[item].load(Ordering::Relaxed);
        if parent == item {
            return item;
        }
        let grandparent = parents[parent].load(Ordering::Relaxed);
        let _ = parents[item].compare_exchange(parent, grandparent, Ordering::Relaxed, Ordering::Relaxed);
        item = parent;
    }
}

fn union(parents: &[AtomicUsize], a: usize, b: usize) {
    loop {
        let (a, b) = (find(parents, a), find(parents, b));
        if a == b {
            return;
        }
        let (low, high) = (a.min(b), a.max(b));
        if parents[high].compare_exchange(high, low, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
            return;
        }
    }
}

fn conditionally_flashed(board: &Board, item: ItemRef, layer: PcbLayerId) -> bool {
    match board.item(item) {
        Item::Pad(pad) => pad.conditionally_flashed(layer),
        Item::Via(via) => via.conditionally_flashed(layer),
        _ => true,
    }
}

fn check_zone_zone_connection(a: &CnItem, b: &CnItem) -> bool {
    let (Some(za), Some(zb)) = (&a.zone, &b.zone) else { return false };
    if !za.has_valid_outline() || !zb.has_valid_outline() {
        return false;
    }
    let (box_a, box_b) = (a.bbox(), b.bbox());
    if zb.layer != za.layer {
        return false;
    }
    if !box_a.intersects(&box_b) {
        return false;
    }
    for &pt in za.outline().cpoints() {
        if box_b.contains(pt) && zb.contains_point(pt) {
            return true;
        }
    }
    for &pt in zb.outline().cpoints() {
        if box_a.contains(pt) && za.contains_point(pt) {
            return true;
        }
    }
    false
}

fn in_net_order(clusters: Vec<CnCluster>) -> Vec<CnCluster> {
    let mut order: Vec<usize> = (0..clusters.len()).collect();
    stl_sort::sort_by(&mut order, |&a, &b| clusters[a].origin_net() < clusters[b].origin_net());
    let mut slots: Vec<Option<CnCluster>> = clusters.into_iter().map(Some).collect();
    order.into_iter().map(|i| slots[i].take().expect("each cluster once")).collect()
}
