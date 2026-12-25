// Port of KiCad 10.0.8 pcbnew/connectivity/connectivity_data.cpp and connectivity_data.h, with BOARD::BuildConnectivity from pcbnew/board.cpp and FlashLayer from pcbnew/pad.cpp and pcbnew/pcb_track.cpp.

pub mod algo;
pub mod delaunator;
pub mod from_to_cache;
pub mod items;
pub mod ratsnest;
pub mod topo_match;

use std::collections::{BTreeMap, BTreeSet};

use rayon::prelude::*;

use self::algo::NetTarget;

use crate::geom::seg::Seg;
use crate::geom::shape::{ErrorLoc, ShapeRef};
use crate::geom::shape_circle::ShapeCircle;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::util::ki_round;
use crate::geom::V2;

use crate::pcb::board::Board;
use crate::pcb::board_connected_item::{Item, ItemRef};
use crate::pcb::item::{PCB_ARC_T, PCB_PAD_T, PCB_TRACE_T, PCB_VIA_T};
use crate::pcb::layer::*;
use crate::pcb::pad::{Pad, PadAttrib, ZoneLayerOverride};
use crate::pcb::padstack::{DrillShape, PadShape, UnconnectedLayerMode};

use algo::{ClusterSearchMode, ConnectivityAlgo, IsolatedIslands};
use items::{CnCluster, ItemId};
use ratsnest::RnNet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnconnectedEdge {
    pub net: i32,
    pub source: ItemRef,
    pub target: ItemRef,
    pub source_pos: V2,
    pub target_pos: V2,
    pub visible: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RnDynamicLine {
    pub net_code: i32,
    pub a: V2,
    pub b: V2,
}

pub struct StaleNetRefs(bool);

#[derive(Default)]
pub struct ConnectivityData {
    pub algo: ConnectivityAlgo,
    nets: Vec<RnNet>,
    dynamic_ratsnest: Vec<RnDynamicLine>,
}

impl std::fmt::Debug for ConnectivityData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectivityData").field("items", &self.algo.list.size()).field("nets", &self.nets.len()).finish()
    }
}

pub fn build_connectivity(board: &mut Board) -> ConnectivityData {
    ConnectivityData::build(board)
}

const NON_ZONE_TYPES: [i32; 4] = [PCB_TRACE_T, PCB_ARC_T, PCB_VIA_T, PCB_PAD_T];

pub fn layer_reads_connectivity(layer: PcbLayerId) -> bool {
    layer.is_copper() || is_front_board_tech(layer) || is_back_board_tech(layer)
}

pub(crate) fn is_front_board_tech(layer: PcbLayerId) -> bool {
    [F_SILKS, F_MASK, F_ADHES, F_PASTE].contains(&layer)
}

pub(crate) fn is_back_board_tech(layer: PcbLayerId) -> bool {
    [B_SILKS, B_MASK, B_ADHES, B_PASTE].contains(&layer)
}

pub fn pad_flash_layer(pad: &Pad, layer: PcbLayerId, is_connected: impl FnOnce(PcbLayerId) -> bool) -> bool {
    if layer == UNDEFINED_LAYER {
        return true;
    }
    if !pad.is_on_layer(layer) {
        return false;
    }
    let ps = &pad.padstack;
    let shape = &ps.copper_layer(layer).shape;
    if pad.attribute == PadAttrib::Npth && layer.is_copper() {
        if shape.shape == PadShape::Circle && ps.drill.shape == DrillShape::Circle {
            if shape.offset == V2::default() && ps.drill.size.x >= shape.size.x {
                return false;
            }
        } else if shape.shape == PadShape::Oval
            && ps.drill.shape == DrillShape::Oblong
            && shape.offset == V2::default()
            && ps.drill.size.x >= shape.size.x
            && ps.drill.size.y >= shape.size.y
        {
            return false;
        }
    }
    if pad.attribute == PadAttrib::Pth && (layer == F_MASK || layer == B_MASK) {
        return true;
    }
    let reads_connectivity = layer_reads_connectivity(layer);
    let layer = if is_front_board_tech(layer) {
        F_CU
    } else if is_back_board_tech(layer) {
        B_CU
    } else {
        layer
    };
    if pad.attribute == PadAttrib::Pth && reads_connectivity {
        match ps.unconnected_layer_mode {
            UnconnectedLayerMode::KeepAll => return true,
            UnconnectedLayerMode::StartEndOnly => return layer == ps.drill.start || layer == ps.drill.end,
            UnconnectedLayerMode::RemoveExceptStartAndEnd if layer.is_external_copper() => return true,
            _ => {}
        }
        if pad.zone_layer_override(layer) == ZoneLayerOverride::ForceFlashed {
            return true;
        }
        return is_connected(layer);
    }
    true
}

impl ConnectivityData {
    pub fn shrink_to_fit(&mut self) {
        self.algo.shrink_to_fit();
        for net in &mut self.nets {
            net.shrink_to_fit();
        }
        self.nets.shrink_to_fit();
        self.dynamic_ratsnest.shrink_to_fit();
    }

    #[cfg(test)]
    pub(crate) fn heap_bytes(&self) -> usize {
        self.algo.heap_bytes() + self.nets.iter().map(RnNet::heap_bytes).sum::<usize>() + self.dynamic_ratsnest.capacity() * std::mem::size_of::<RnDynamicLine>()
    }

    pub fn build(board: &mut impl NetTarget) -> ConnectivityData {
        let _building = crate::pcb::drc::phase::phase("connectivity: build");
        let mut data = ConnectivityData::default();
        let items = crate::pcb::drc::phase::phase("connectivity: items");
        data.algo.build(board.board());
        drop(items);
        let propagating = crate::pcb::drc::phase::phase("connectivity: propagate");
        data.propagate_nets(board);
        drop(propagating);
        let _ratsnest = crate::pcb::drc::phase::phase("connectivity: ratsnest");
        data.rebuild_ratsnest(board);
        data
    }

    pub fn build_keeping_nets(board: &mut impl NetTarget) -> ConnectivityData {
        let _building = crate::pcb::drc::phase::phase("connectivity: build keeping nets");
        let mut data = ConnectivityData::default();
        data.algo.build(board.board());
        data.propagate_keeping_nets(board);
        data
    }

    pub fn propagate_keeping_nets(&mut self, board: &mut impl NetTarget) {
        self.algo.keep_nets = true;
        self.propagate_nets(board);
        self.algo.keep_nets = false;
    }

    pub fn build_before_ratsnest(board: &mut impl NetTarget) -> (ConnectivityData, StaleNetRefs) {
        let _building = crate::pcb::drc::phase::phase("connectivity: build before ratsnest");
        let mut data = ConnectivityData::default();
        crate::trace::mark("connectivity: build start");
        data.algo.build(board.board());
        crate::trace::mark("connectivity: algo built");
        let stale = data.propagate_nets_before_ratsnest(board);
        crate::trace::mark("connectivity: nets propagated");
        (data, stale)
    }

    pub fn local_build(board: &mut impl NetTarget, local_items: &[ItemRef]) -> ConnectivityData {
        let mut data = ConnectivityData::default();
        for &item in local_items.iter().filter(|i| !matches!(i, ItemRef::Zone(_))) {
            data.algo.add(board.board(), item);
        }
        data.internal_recalculate_ratsnest(board);
        data
    }

    pub fn move_by(&mut self, delta: V2) {
        for anchor in &mut self.algo.list.anchors {
            anchor.pos = anchor.pos + delta;
        }
    }

    pub fn block_ratsnest_items(&mut self, items: &[ItemRef]) {
        let list = &self.algo.list;
        let anchors: Vec<usize> =
            items.iter().flat_map(|&i| self.algo.item_entry(i)).flat_map(|&c| list.items[c].anchors().iter().copied()).collect();
        for anchor in anchors {
            self.algo.list.anchors[anchor].noline = true;
        }
    }

    pub fn compute_local_ratsnest(&mut self, board: &Board, items: &[ItemRef], dynamic: &ConnectivityData, internal_offset: V2) {
        self.dynamic_ratsnest.clear();
        for nc in 1..self.nets.len().min(dynamic.nets.len()) {
            let (dynamic_net, static_net) = (&dynamic.nets[nc], &self.nets[nc]);
            if dynamic_net.node_count() != 0 && dynamic_net.node_count() != static_net.node_count() {
                if let Some((a, b)) = static_net.nearest_bicolored_pair(&self.algo.list, dynamic_net, &dynamic.algo.list) {
                    self.dynamic_ratsnest.push(RnDynamicLine { net_code: nc as i32, a, b });
                }
            }
        }
        for edge in self.ratsnest_for_items(board, items) {
            let (a, b) = (board.item_position(edge.source) + internal_offset, board.item_position(edge.target) + internal_offset);
            self.dynamic_ratsnest.push(RnDynamicLine { net_code: 0, a, b });
        }
    }

    pub fn clear_local_ratsnest(&mut self) {
        for anchor in &mut self.algo.list.anchors {
            anchor.noline = false;
        }
        self.hide_local_ratsnest();
    }

    pub fn hide_local_ratsnest(&mut self) {
        self.dynamic_ratsnest.clear();
    }

    pub fn local_ratsnest(&self) -> &[RnDynamicLine] {
        &self.dynamic_ratsnest
    }

    pub fn mark_item_net_as_dirty(&mut self, board: &Board, item: ItemRef) {
        self.algo.mark_net_as_dirty(board.item_net(item));
    }

    pub fn add(&mut self, board: &Board, item: ItemRef) -> bool {
        self.algo.add(board, item);
        true
    }

    pub fn add_footprint_pads(&mut self, board: &Board, pads: &[ItemRef]) -> Vec<Option<crate::geom::box2::Box2I>> {
        self.algo.add_footprint_pads(board, pads)
    }

    pub fn remove(&mut self, board: &Board, item: ItemRef) -> bool {
        self.algo.remove(board, item);
        true
    }

    pub fn add_zones(&mut self, board: &Board, zones: &[u32]) {
        self.algo.add_zones(board, zones);
    }

    pub fn update(&mut self, board: &Board, item: ItemRef) -> bool {
        self.algo.remove(board, item);
        self.algo.add(board, item);
        true
    }

    fn remove_invalid_net_refs(&mut self) {
        if self.algo.list.is_dirty() {
            self.drop_invalid_net_refs();
        }
    }

    fn drop_invalid_net_refs(&mut self) {
        for net in &mut self.nets {
            net.remove_invalid_refs(&self.algo.list);
        }
    }

    pub fn propagate_nets_before_ratsnest(&mut self, board: &mut impl NetTarget) -> StaleNetRefs {
        let stale = StaleNetRefs(self.algo.list.is_dirty());
        self.algo.propagate_nets(board);
        stale
    }

    pub fn rebuild_ratsnest_after(&mut self, stale: StaleNetRefs, board: &mut impl NetTarget) {
        if stale.0 {
            self.drop_invalid_net_refs();
        }
        self.rebuild_ratsnest(board);
    }

    pub fn propagate_nets(&mut self, board: &mut impl NetTarget) {
        self.remove_invalid_net_refs();
        self.algo.propagate_nets(board);
    }

    pub fn recalculate_ratsnest(&mut self, board: &mut Board) {
        self.internal_recalculate_ratsnest(board);
    }

    fn internal_recalculate_ratsnest(&mut self, board: &mut impl NetTarget) {
        self.propagate_nets(board);
        self.rebuild_ratsnest(board);
    }

    pub fn rebuild_ratsnest(&mut self, board: &mut impl NetTarget) {
        self.rebuild(board, false);
    }

    pub(crate) fn rebuild_ratsnest_as_built(&mut self, board: &mut impl NetTarget) {
        self.rebuild(board, true);
    }

    fn rebuild(&mut self, board: &mut impl NetTarget, as_built: bool) {
        let last_net = self.algo.net_count();
        if last_net >= self.nets.len() {
            self.nets.resize_with(last_net + 1, RnNet::default);
        } else {
            for net in &mut self.nets[last_net..] {
                net.clear();
            }
        }
        self.algo.get_clusters(board);
        let clusters = std::mem::take(&mut self.algo.ratsnest_clusters);
        for net in 0..last_net {
            if self.algo.is_net_dirty(net as i32) {
                self.nets[net].clear();
            }
        }
        let mut untouched: Vec<RnNet> = if as_built { (0..last_net).map(|_| RnNet::default()).collect() } else { Vec::new() };
        for cluster in &clusters {
            let net = cluster.origin_net();
            if cluster.is_orphaned() && cluster.size() == 1 && self.algo.list.items[cluster.items()[0]].zone.is_some() {
                continue;
            }
            if self.algo.is_net_dirty(net) {
                self.nets[net as usize].add_cluster(cluster, &mut self.algo.list);
            } else if as_built && net >= 0 {
                untouched[net as usize].add_cluster(cluster, &mut self.algo.list);
            }
        }
        for (net, fresh) in untouched.into_iter().enumerate() {
            if !self.algo.is_net_dirty(net as i32) && !self.nets[net].built_like(&fresh) {
                self.nets[net] = fresh;
            }
        }
        self.algo.ratsnest_clusters = clusters;
        self.algo.clear_dirty_flags();
        self.update_ratsnest(board.board());
        self.renumber_when_mostly_deleted();
    }

    pub fn renumber_when_mostly_deleted(&mut self) {
        if let Some(renumbered) = self.algo.renumber_when_mostly_deleted() {
            for net in &mut self.nets {
                net.renumber(&renumbered);
            }
        }
    }

    pub fn renumber_in_build_order(&mut self, board: &Board) -> bool {
        let Some(renumbered) = self.algo.renumber_in_build_order(board) else { return false };
        for net in &mut self.nets {
            net.renumber(&renumbered);
        }
        true
    }

    fn update_ratsnest(&mut self, board: &Board) {
        let dirty: Vec<bool> = self.nets.iter().enumerate().map(|(i, net)| i > 0 && net.is_dirty() && net.node_count() > 0).collect();
        let list = &self.algo.list;
        let tags: Vec<Vec<(usize, i32)>> =
            self.nets.par_iter_mut().enumerate().filter(|(i, _)| dirty[*i]).map(|(_, net)| net.update_net(list, board)).collect();
        for (anchor, tag) in tags.into_iter().flatten() {
            self.algo.list.anchors[anchor].tag = tag;
        }
        let list = &self.algo.list;
        self.nets.par_iter_mut().enumerate().filter(|(i, _)| dirty[*i]).for_each(|(_, net)| net.optimize_rn_edges(list, board));
    }

    pub fn clear_ratsnest(&mut self) {
        for net in &mut self.nets {
            net.clear();
        }
    }

    pub fn net_count(&self) -> usize {
        self.algo.net_count()
    }

    pub fn ratsnest_for_net(&mut self, net: i32) -> Option<&mut RnNet> {
        if net < 0 {
            return None;
        }
        self.nets.get_mut(net as usize)
    }

    pub fn unconnected_count(&self, visible_only: bool) -> usize {
        let list = &self.algo.list;
        self.nets.iter().map(|net| net.edges(list).iter().filter(|e| e.visible || !visible_only).count()).sum()
    }

    pub fn unconnected_edges(&self) -> Vec<UnconnectedEdge> {
        self.clean_edges(0..self.nets.len() as i32)
    }

    pub fn ratsnest_for_items(&self, board: &Board, items: &[ItemRef]) -> Vec<UnconnectedEdge> {
        let set: BTreeSet<ItemRef> = items.iter().copied().collect();
        let nets: BTreeSet<i32> = items.iter().map(|&i| board.item_net(i)).collect();
        self.clean_edges(nets).into_iter().filter(|e| set.contains(&e.source) && set.contains(&e.target)).collect()
    }

    pub fn ratsnest_for_pads(&self, board: &Board, pads: &[ItemRef]) -> Vec<Vec<UnconnectedEdge>> {
        let mut nets: BTreeMap<i32, Vec<UnconnectedEdge>> = BTreeMap::new();
        for &pad in pads {
            let code = board.item_net(pad);
            if !nets.contains_key(&code) {
                nets.insert(code, self.clean_edges([code]));
            }
        }
        pads.iter()
            .map(|&pad| {
                let edges = &nets[&board.item_net(pad)];
                edges.iter().filter(|e| e.source == pad || e.target == pad).copied().collect()
            })
            .collect()
    }

    pub fn ratsnest_for_component(&self, board: &Board, footprint: usize) -> Vec<UnconnectedEdge> {
        self.ratsnest_of_pads(board, footprint, |source, target| source || target)
    }

    pub fn ratsnest_for_component_external(&self, board: &Board, footprint: usize) -> Vec<UnconnectedEdge> {
        self.ratsnest_of_pads(board, footprint, |source, target| source != target)
    }

    fn ratsnest_of_pads(&self, board: &Board, footprint: usize, wanted: impl Fn(bool, bool) -> bool) -> Vec<UnconnectedEdge> {
        let pads: BTreeSet<ItemRef> =
            (0..board.footprints[footprint].pads.len()).map(|p| ItemRef::Pad { footprint: footprint as u32, pad: p as u32 }).collect();
        let nets: BTreeSet<i32> = pads.iter().map(|&p| board.item_net(p)).collect();
        self.clean_edges(nets).into_iter().filter(|e| wanted(pads.contains(&e.source), pads.contains(&e.target))).collect()
    }

    fn clean_edges(&self, nets: impl IntoIterator<Item = i32>) -> Vec<UnconnectedEdge> {
        let list = &self.algo.list;
        let mut result = Vec::new();
        for code in nets {
            let Some(net) = usize::try_from(code).ok().and_then(|c| self.nets.get(c)) else { continue };
            let edges = net.edges(list);
            for edge in edges {
                let (Some(source), Some(target)) = (edge.source, edge.target) else { continue };
                if net.node_dirty(source, list) || net.node_dirty(target, list) {
                    continue;
                }
                let (a, b) = (net.anchor(source, list), net.anchor(target, list));
                let parent = |item: Option<ItemId>| list.items[item.expect("a clean anchor has an item")].parent;
                result.push(UnconnectedEdge {
                    net: code,
                    source: parent(a.item),
                    target: parent(b.item),
                    source_pos: a.pos,
                    target_pos: b.pos,
                    visible: edge.visible,
                });
            }
        }
        result
    }

    pub fn node_count(&self, net: i32) -> usize {
        if net < 0 {
            self.nets.iter().map(RnNet::node_count).sum()
        } else {
            self.nets.get(net as usize).map_or(0, RnNet::node_count)
        }
    }

    pub fn pad_count(&self, board: &Board, net: i32) -> usize {
        let items = &self.algo.list.items;
        self.algo
            .list
            .order
            .iter()
            .filter(|&&id| {
                let item = &items[id];
                item.valid() && item.kicad_type == PCB_PAD_T && (net < 0 || net == board.item_net(item.parent))
            })
            .count()
    }

    fn connected_of(&self, item: ItemRef) -> impl Iterator<Item = ItemId> + '_ {
        self.algo.item_entry(item).iter().flat_map(|&c| self.algo.list.items[c].connected_items().iter().copied())
    }

    pub fn pad_clusters(&mut self, board: &mut Board) -> BTreeMap<(u32, u32), usize> {
        let clusters = self.algo.search_clusters_filtered(board, ClusterSearchMode::ConnectivityCheck, false, -1);
        let mut pads = BTreeMap::new();
        for (index, cluster) in clusters.iter().enumerate() {
            for &id in cluster.items() {
                if let ItemRef::Pad { footprint, pad } = self.algo.list.items[id].parent {
                    pads.insert((footprint, pad), index);
                }
            }
        }
        pads
    }

    pub fn connected_items(&mut self, board: &mut Board, item: ItemRef, ignore_nets: bool, exclude_zones: bool) -> Vec<ItemRef> {
        self.remove_invalid_net_refs();
        let (mode, net) = connected_items_search(board, item, ignore_nets);
        let clusters = self.algo.search_clusters_filtered(board, mode, exclude_zones, net);
        self.items_of_clusters_holding(&clusters, item)
    }

    pub fn connected_items_clean(&self, board: &Board, item: ItemRef, ignore_nets: bool, exclude_zones: bool) -> Vec<ItemRef> {
        let (mode, net) = connected_items_search(board, item, ignore_nets);
        self.algo.clean_cluster_parents(item, mode, exclude_zones, net)
    }

    fn items_of_clusters_holding(&self, clusters: &[CnCluster], item: ItemRef) -> Vec<ItemRef> {
        let items = &self.algo.list.items;
        clusters
            .iter()
            .filter(|c| c.contains_parent(items, item))
            .flat_map(|c| c.items().iter().filter(|&&i| items[i].valid()).map(|&i| items[i].parent))
            .collect()
    }

    pub fn net_items(&self, net: i32, types: &[i32]) -> Vec<ItemRef> {
        let items = &self.algo.list.items;
        let set: BTreeSet<ItemRef> = self
            .algo
            .list
            .order
            .iter()
            .map(|&id| &items[id])
            .filter(|i| i.valid() && i.net() == net && types.contains(&i.kicad_type))
            .map(|i| i.parent)
            .collect();
        set.into_iter().collect()
    }

    pub fn connected_tracks(&self, item: ItemRef) -> Vec<ItemRef> {
        let items = &self.algo.list.items;
        let set: BTreeSet<ItemRef> = self
            .connected_of(item)
            .filter(|&c| items[c].valid() && matches!(items[c].kicad_type, PCB_TRACE_T | PCB_VIA_T | PCB_ARC_T))
            .map(|c| items[c].parent)
            .collect();
        set.into_iter().collect()
    }

    pub fn connected_pads(&self, item: ItemRef) -> Vec<ItemRef> {
        let items = &self.algo.list.items;
        let set: BTreeSet<ItemRef> =
            self.connected_of(item).filter(|&c| items[c].valid() && items[c].kicad_type == PCB_PAD_T).map(|c| items[c].parent).collect();
        set.into_iter().collect()
    }

    pub fn connected_pads_and_vias(&self, item: ItemRef) -> (Vec<ItemRef>, Vec<ItemRef>) {
        let items = &self.algo.list.items;
        let (mut pads, mut vias) = (Vec::new(), Vec::new());
        for c in self.connected_of(item).filter(|&c| items[c].valid()) {
            match items[c].kicad_type {
                PCB_PAD_T => pads.push(items[c].parent),
                PCB_VIA_T => vias.push(items[c].parent),
                _ => {}
            }
        }
        (pads, vias)
    }

    pub fn zone_island_connections(&self, zone: ItemRef, layer: PcbLayerId) -> Vec<BTreeSet<ItemRef>> {
        let items = &self.algo.list.items;
        self.algo
            .item_entry(zone)
            .iter()
            .map(|&c| &items[c])
            .filter(|island| island.zone.is_some() && island.valid() && island.board_layer() == layer)
            .map(|island| island.connected_items().iter().filter(|&&o| items[o].valid()).map(|&o| items[o].parent).collect())
            .collect()
    }

    pub fn fill_isolated_islands_map(
        &mut self,
        board: &mut Board,
        map: &mut std::collections::BTreeMap<u32, std::collections::BTreeMap<PcbLayerId, IsolatedIslands>>,
    ) {
        self.remove_invalid_net_refs();
        self.algo.fill_isolated_islands_map(board, map);
    }

    pub fn is_connected_on_layer(&self, board: &Board, item: ItemRef, layer: PcbLayerId, types: &[i32]) -> bool {
        let items = &self.algo.list.items;
        let parent_footprint = board.item_footprint(item);
        let ly_idx = if layer == B_CU { i32::MAX } else { layer.0 };
        let item_net = board.item_net(item);
        for c in self.connected_of(item) {
            let connected = &items[c];
            if !(connected.valid()
                && connected.start_layer() <= ly_idx
                && connected.end_layer() >= ly_idx
                && (types.is_empty() || types.contains(&connected.kicad_type))
                && connected.net() == item_net)
            {
                continue;
            }
            let connected_item = connected.parent;
            if connected_item == item {
                continue;
            }
            if parent_footprint.is_some() && board.item_footprint(connected_item) == parent_footprint {
                continue;
            }
            if let (Item::Pad(this_pad), Item::Pad(other_pad)) = (board.item(item), board.item(connected_item)) {
                let conditional = |mode: UnconnectedLayerMode| {
                    matches!(mode, UnconnectedLayerMode::RemoveExceptStartAndEnd | UnconnectedLayerMode::RemoveAll)
                };
                if conditional(this_pad.padstack.unconnected_layer_mode) && conditional(other_pad.padstack.unconnected_layer_mode) {
                    continue;
                }
            }
            if let Some(zone_layer) = &connected.zone {
                let ItemRef::Zone(zi) = connected_item else { unreachable!() };
                let zone = board.zone(zi);
                let island = zone_layer.subpoly_index;
                match board.item(item) {
                    Item::Pad(pad) => {
                        if zone.is_filled {
                            let fill = zone.fill_poly_set(layer);
                            let mut hull = ShapePolySet::new();
                            let max_error = board.design.max_error;
                            pad.transform_shape_to_polygon(&mut hull, pad.padstack.effective_layer_for(layer), 0, max_error, ErrorLoc::Inside, max_error);
                            let hull = hull.coutline(0);
                            if fill.coutline(island).cpoints().iter().any(|&pt| !hull.point_inside(pt, 0, false)) {
                                return true;
                            }
                        }
                        continue;
                    }
                    Item::Via(via) => {
                        if zone.is_filled {
                            let fill = zone.fill_poly_set(layer);
                            let hull = ShapeCircle::new(via.pos, via.width(layer) / 2);
                            let outside = |pt: V2| !ShapeRef::Circle(&hull).collide_seg(&Seg::new(pt, pt), 0, None, None);
                            if fill.coutline(island).cpoints().iter().any(|&pt| outside(pt)) {
                                return true;
                            }
                        }
                        continue;
                    }
                    _ => {}
                }
            }
            return true;
        }
        false
    }

    pub fn flash_layer(&self, board: &Board, item: ItemRef, layer: PcbLayerId) -> bool {
        if layer == UNDEFINED_LAYER {
            return true;
        }
        match board.item(item) {
            Item::Pad(pad) => pad_flash_layer(pad, layer, |layer| self.is_connected_on_layer(board, item, layer, &NON_ZONE_TYPES)),
            Item::Via(via) => {
                if !via.is_on_layer(layer, board) {
                    return false;
                }
                if !layer.is_copper() {
                    return true;
                }
                let drill = &via.padstack.drill;
                match via.padstack.unconnected_layer_mode {
                    UnconnectedLayerMode::KeepAll => return true,
                    UnconnectedLayerMode::RemoveExceptStartAndEnd if layer == drill.start || layer == drill.end => return true,
                    UnconnectedLayerMode::StartEndOnly => return layer == drill.start || layer == drill.end,
                    _ => {}
                }
                via.zone_layer_override(layer) == ZoneLayerOverride::ForceFlashed
                    || self.is_connected_on_layer(board, item, layer, &NON_ZONE_TYPES)
            }
            _ => true,
        }
    }

    pub fn test_track_endpoint_dangling(&self, board: &Board, track: ItemRef, ignore_tracks_in_pads: bool) -> Option<V2> {
        self.test_track_endpoint_dangling_without(board, track, ignore_tracks_in_pads, &|_| false)
    }

    pub fn test_track_endpoint_dangling_without(&self, board: &Board, track: ItemRef, ignore_tracks_in_pads: bool, is_deleted: &dyn Fn(ItemRef) -> bool) -> Option<V2> {
        let entry = self.algo.item_entry(track);
        let &citem = entry.first()?;
        let items = &self.algo.list.items;
        if !items[citem].valid() {
            return None;
        }
        match board.item(track) {
            Item::Track(t) => {
                let layer = t.layer;
                let accuracy = ki_round(f64::from(t.width) / 2.0);
                let (mut start_count, mut end_count) = (0, 0);
                for &c in items[citem].connected_items() {
                    let connected = &items[c];
                    let parent = connected.parent;
                    if is_deleted(parent) {
                        continue;
                    }
                    let (hit_start, hit_end) = if let ItemRef::Zone(zi) = parent {
                        let fill = board.zone(zi).fill_poly_set(layer);
                        let shape = ShapeRef::PolySet(&fill);
                        (shape.collide_point(t.start, accuracy, None, None), shape.collide_point(t.end, accuracy, None, None))
                    } else {
                        let shape = connected.effective_shape(board, layer, self.flash_layer(board, parent, layer));
                        match shape.as_ref() {
                            Some(s) => (s.collide_point(t.start, accuracy, None, None), s.collide_point(t.end, accuracy, None, None)),
                            None => (false, false),
                        }
                    };
                    if hit_start && hit_end {
                        if matches!(parent, ItemRef::Zone(_)) {
                            return None;
                        }
                        if matches!(connected.kicad_type, PCB_PAD_T | PCB_VIA_T) && ignore_tracks_in_pads {
                            return None;
                        }
                        if min_dist(board, parent, t.start) < min_dist(board, parent, t.end) {
                            start_count += 1;
                        } else {
                            end_count += 1;
                        }
                    } else if hit_start {
                        start_count += 1;
                    } else if hit_end {
                        end_count += 1;
                    }
                    if start_count > 0 && end_count > 0 {
                        return None;
                    }
                }
                Some(if start_count == 0 { t.start } else { t.end })
            }
            Item::Via(via) => {
                let connected = items[citem].connected_items();
                if connected.is_empty() {
                    return if via.net <= 0 { None } else { Some(via.pos) };
                }
                let mut first_layer = None;
                for &c in connected.iter().filter(|&&c| !is_deleted(items[c].parent)) {
                    match first_layer {
                        None => first_layer = Some(items[c].layer()),
                        Some(layer) if items[c].layer() != layer => return None,
                        Some(_) => {}
                    }
                }
                Some(via.pos)
            }
            _ => None,
        }
    }
}

fn connected_items_search(board: &Board, item: ItemRef, ignore_nets: bool) -> (ClusterSearchMode, i32) {
    if ignore_nets {
        (ClusterSearchMode::Propagate, -1)
    } else {
        (ClusterSearchMode::ConnectivityCheck, board.item_net(item))
    }
}

fn min_dist(board: &Board, item: ItemRef, point: V2) -> i32 {
    match board.item(item) {
        Item::Track(track) => track.start.distance(point).min(track.end.distance(point)) as i32,
        _ => board.item_position(item).distance(point) as i32,
    }
}
