// Port of KiCad 10.0.8 pcbnew/ratsnest/ratsnest_data.cpp and ratsnest_data.h, with CN_EDGE from pcbnew/connectivity/connectivity_algo.h and CN_ANCHOR::ConnectedItemsCount from connectivity_items.cpp.

use std::collections::HashMap;

use crate::geom::stl_sort;
use crate::geom::{V2, V2L};

use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::item::PCB_ZONE_T;
use crate::pcb::layer::Lset;

use super::delaunator::{Delaunator, INVALID_INDEX};
use super::items::{AnchorId, CnAnchor, CnCluster, CnList, ItemId, Renumbered};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeRef {
    Anchor(AnchorId),
    Made(usize),
}

#[derive(Debug, Clone, Copy)]
pub struct CnEdge {
    pub source: Option<NodeRef>,
    pub target: Option<NodeRef>,
    pub weight: u32,
    pub visible: bool,
}

impl CnEdge {
    fn new(source: AnchorId, target: AnchorId, weight: u32) -> CnEdge {
        CnEdge { source: Some(NodeRef::Anchor(source)), target: Some(NodeRef::Anchor(target)), weight, visible: true }
    }
}

struct DisjointSet {
    data: Vec<usize>,
    depth: Vec<i32>,
}

impl DisjointSet {
    fn new(size: usize) -> DisjointSet {
        DisjointSet { data: (0..size).collect(), depth: vec![0; size] }
    }

    fn find(&mut self, mut val: usize) -> usize {
        let mut root = val;
        while self.data[root] != root {
            root = self.data[root];
        }
        while self.data[val] != val {
            let next = self.data[val];
            self.data[val] = root;
            val = next;
        }
        root
    }

    fn unite(&mut self, a: usize, b: usize) -> bool {
        let (a, b) = (self.find(a), self.find(b));
        if a == b {
            return false;
        }
        if self.depth[a] < self.depth[b] {
            self.data[a] = b;
        } else {
            self.data[b] = a;
            if self.depth[a] == self.depth[b] {
                self.depth[a] += 1;
            }
        }
        true
    }
}

#[derive(Debug, Clone)]
pub struct RnNet {
    nodes: Vec<AnchorId>,
    board_edges: Vec<CnEdge>,
    rn_edges: Vec<CnEdge>,
    made: Vec<CnAnchor>,
    dirty: bool,
    #[cfg(test)]
    sorts: Vec<ZoneSort>,
}

#[cfg(test)]
#[derive(Debug, Clone)]
struct ZoneSort {
    pairs: usize,
    nanos: u128,
    tied: bool,
    shared: bool,
}

impl Default for RnNet {
    fn default() -> RnNet {
        RnNet {
            nodes: Vec::new(),
            board_edges: Vec::new(),
            rn_edges: Vec::new(),
            made: Vec::new(),
            dirty: true,
            #[cfg(test)]
            sorts: Vec::new(),
        }
    }
}

fn dist(a: V2, b: V2) -> u32 {
    (a - b).euclidean_norm() as u32
}

impl RnNet {
    pub(crate) fn shrink_to_fit(&mut self) {
        self.nodes.shrink_to_fit();
        self.board_edges.shrink_to_fit();
        self.rn_edges.shrink_to_fit();
        self.made.shrink_to_fit();
    }

    #[cfg(test)]
    pub(crate) fn heap_bytes(&self) -> usize {
        std::mem::size_of::<RnNet>() + self.nodes.capacity() * std::mem::size_of::<AnchorId>() + (self.board_edges.capacity() + self.rn_edges.capacity()) * std::mem::size_of::<CnEdge>() + self.made.capacity() * std::mem::size_of::<CnAnchor>()
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    pub fn anchor<'a>(&'a self, node: NodeRef, list: &'a CnList) -> &'a CnAnchor {
        match node {
            NodeRef::Anchor(id) => &list.anchors[id],
            NodeRef::Made(i) => &self.made[i],
        }
    }

    fn node_valid(&self, node: NodeRef, list: &CnList) -> bool {
        self.anchor(node, list).item.is_some_and(|i| list.items[i].valid())
    }

    pub fn node_dirty(&self, node: NodeRef, list: &CnList) -> bool {
        match self.anchor(node, list).item {
            Some(i) => !list.items[i].valid() || list.items[i].dirty(),
            None => true,
        }
    }

    pub fn clear(&mut self) {
        self.rn_edges.clear();
        self.board_edges.clear();
        self.nodes.clear();
        self.made.clear();
        #[cfg(test)]
        self.sorts.clear();
        self.dirty = true;
    }

    pub(crate) fn built_like(&self, other: &RnNet) -> bool {
        let ends = |edge: &CnEdge| (edge.source, edge.target);
        self.nodes == other.nodes && self.board_edges.iter().map(ends).eq(other.board_edges.iter().map(ends))
    }

    pub fn add_cluster(&mut self, cluster: &CnCluster, list: &mut CnList) {
        let mut first_anchor: Option<AnchorId> = None;
        for &id in cluster.items() {
            let item = &list.items[id];
            let anchors = item.anchors().to_vec();
            let n_anchors = if item.zone.is_some() { 1.min(anchors.len()) } else { anchors.len() };
            for &anchor in &anchors[..n_anchors] {
                list.anchors[anchor].cluster = Some(cluster.serial);
                let pos = list.anchors[anchor].pos;
                let at = self.nodes.partition_point(|&n| {
                    let p = list.anchors[n].pos;
                    (p.x, p.y) <= (pos.x, pos.y)
                });
                self.nodes.insert(at, anchor);
                match first_anchor {
                    Some(first) if first != anchor => self.board_edges.push(CnEdge::new(first, anchor, 0)),
                    Some(_) => {}
                    None => first_anchor = Some(anchor),
                }
            }
        }
    }

    pub fn update_net(&mut self, list: &CnList, board: &Board) -> Vec<(AnchorId, i32)> {
        let tags = self.compute(list, board);
        self.dirty = false;
        tags
    }

    fn compute(&mut self, list: &CnList, board: &Board) -> Vec<(AnchorId, i32)> {
        if self.nodes.len() <= 2 {
            self.rn_edges.clear();
            if self.board_edges.is_empty() && self.nodes.len() == 2 {
                let (source, target) = (self.nodes[0], self.nodes[1]);
                self.rn_edges.push(CnEdge::new(source, target, 0));
                return vec![(source, 0), (target, 1)];
            }
            return self.nodes.iter().map(|&node| (node, 0)).collect();
        }
        let mut triang_edges = Vec::with_capacity(self.nodes.len() + self.board_edges.len());
        triangulate(&self.nodes, list, board, &mut triang_edges);
        triang_edges.extend_from_slice(&self.board_edges);
        stl_sort::sort_by(&mut triang_edges, |a, b| a.weight < b.weight);
        self.kruskal_mst(&triang_edges, list)
    }

    fn kruskal_mst(&mut self, edges: &[CnEdge], list: &CnList) -> Vec<(AnchorId, i32)> {
        let mut dset = DisjointSet::new(self.nodes.len());
        self.rn_edges.clear();
        let tags: Vec<(AnchorId, i32)> = self.nodes.iter().enumerate().map(|(i, &node)| (node, i as i32)).collect();
        let tag_of: HashMap<AnchorId, usize> = tags.iter().map(|&(node, tag)| (node, tag as usize)).collect();
        for edge in edges {
            let (Some(source), Some(target)) = (edge.source, edge.target) else { continue };
            if self.node_dirty(source, list) || self.node_dirty(target, list) {
                continue;
            }
            let tag = |n: NodeRef| match n {
                NodeRef::Anchor(id) => tag_of[&id],
                NodeRef::Made(i) => self.made[i].tag as usize,
            };
            if dset.unite(tag(source), tag(target)) && edge.weight > 0 {
                self.rn_edges.push(*edge);
            }
        }
        tags
    }

    fn connected_items_count(&self, node: NodeRef, list: &CnList, board: &Board) -> usize {
        let anchor = self.anchor(node, list);
        if anchor.cluster.is_none() {
            return 0;
        }
        let Some(item) = anchor.item else { return 0 };
        list.items[item]
            .connected_items()
            .iter()
            .filter(|&&c| {
                let connected = &list.items[c];
                if connected.kicad_type == PCB_ZONE_T {
                    let ItemRef::Zone(z) = connected.parent else { unreachable!() };
                    board.zones[z as usize].hit_test_filled_area(connected.board_layer(), anchor.pos, 0)
                } else {
                    board.item_hit_test(connected.parent, anchor.pos, 0)
                }
            })
            .count()
    }

    fn optimize_zone_anchor(&mut self, pos: V2, layers: Lset, anchor: NodeRef, list: &CnList) -> Option<NodeRef> {
        let a = self.anchor(anchor, list);
        let item = a.item?;
        let mut closest_dist_sq = V2L::from(a.pos - pos).squared_euclidean_norm();
        let mut closest: Option<(V2, ItemId)> = None;
        let net = list.items[item].net();
        for &c in list.items[item].connected_items() {
            let connected = &list.items[c];
            if net != connected.net() {
                continue;
            }
            let Some(zone) = &connected.zone else { continue };
            if !layers.contains(connected.board_layer()) {
                continue;
            }
            for &pt in zone.outline().cpoints() {
                let dist_sq = V2L::from(pt - pos).squared_euclidean_norm();
                if dist_sq < closest_dist_sq {
                    closest = Some((pt, c));
                    closest_dist_sq = dist_sq;
                }
            }
        }
        let (pt, zone_item) = closest?;
        Some(self.make_anchor(pt, zone_item))
    }

    fn make_anchor(&mut self, pos: V2, item: ItemId) -> NodeRef {
        self.made.push(CnAnchor { pos, item: Some(item), tag: CnAnchor::TAG_UNCONNECTED, noline: false, cluster: None });
        NodeRef::Made(self.made.len() - 1)
    }

    fn optimize_zone_to_zone_anchors(&mut self, a: NodeRef, b: NodeRef, list: &CnList) -> Option<(NodeRef, NodeRef)> {
        let (Some(item_a), Some(item_b)) = (self.anchor(a, list).item, self.anchor(b, list).item) else { return None };
        let connected_a = list.items[item_a].connected_items();
        let connected_b = list.items[item_b].connected_items();
        let center = |c: ItemId| list.items[c].zone.as_ref().map(|z| z.outline().bbox(0).centre());
        let centers_a: Vec<Option<V2>> = connected_a.iter().map(|&c| center(c)).collect();
        let centers_b: Vec<Option<V2>> = connected_b.iter().map(|&c| center(c)).collect();
        let mut pairs: Vec<(i64, usize, usize)> = Vec::new();
        for (ia, ca) in centers_a.iter().enumerate() {
            for (ib, cb) in centers_b.iter().enumerate() {
                if let (Some(pa), Some(pb)) = (ca, cb) {
                    pairs.push(((V2L::from(*pb) - V2L::from(*pa)).squared_euclidean_norm(), ia, ib));
                }
            }
        }
        #[cfg(test)]
        let start = std::time::Instant::now();
        stl_sort::sort_by(&mut pairs, |x, y| x.0 < y.0);
        const C_POLY_PAIRS_LIMIT: usize = 3;
        #[cfg(test)]
        self.sorts.push(ZoneSort {
            pairs: pairs.len(),
            nanos: start.elapsed().as_nanos(),
            tied: pairs.windows(2).take(C_POLY_PAIRS_LIMIT).any(|p| p[0].0 == p[1].0),
            shared: pairs.iter().take(C_POLY_PAIRS_LIMIT).any(|&(_, ia, ib)| connected_a[ia] == connected_b[ib]),
        });
        let mut result = None;
        for &(_, ia, ib) in pairs.iter().take(C_POLY_PAIRS_LIMIT) {
            let (zone_a, zone_b) = (connected_a[ia], connected_b[ib]);
            if zone_a == zone_b {
                continue;
            }
            let outline_a = list.items[zone_a].zone.as_ref().expect("a zone layer").outline();
            let outline_b = list.items[zone_b].zone.as_ref().expect("a zone layer").outline();
            if let Some((pa, pb)) = outline_a.closest_segments_fast(outline_b) {
                result = Some((pa, zone_a, pb, zone_b));
            }
        }
        let (pa, zone_a, pb, zone_b) = result?;
        Some((self.make_anchor(pa, zone_a), self.make_anchor(pb, zone_b)))
    }

    pub fn optimize_rn_edges(&mut self, list: &CnList, board: &Board) {
        for i in 0..self.rn_edges.len() {
            let edge = self.rn_edges[i];
            let (Some(source), Some(target)) = (edge.source, edge.target) else { continue };
            if self.node_dirty(source, list) || self.node_dirty(target, list) {
                continue;
            }
            let parent_layers = |net: &RnNet, n: NodeRef| {
                let item = net.anchor(n, list).item.expect("a valid anchor has an item");
                board.item_layer_set(list.items[item].parent)
            };
            if self.connected_items_count(source, list, board) == 0 {
                let (pos, layers) = (self.anchor(source, list).pos, parent_layers(self, source));
                if let Some(optimized) = self.optimize_zone_anchor(pos, layers, target, list) {
                    self.rn_edges[i].target = Some(optimized);
                }
            } else if self.connected_items_count(target, list, board) == 0 {
                let (pos, layers) = (self.anchor(target, list).pos, parent_layers(self, target));
                if let Some(optimized) = self.optimize_zone_anchor(pos, layers, source, list) {
                    self.rn_edges[i].source = Some(optimized);
                }
            } else if let Some((a, b)) = self.optimize_zone_to_zone_anchors(source, target, list) {
                self.rn_edges[i].source = Some(a);
                self.rn_edges[i].target = Some(b);
            }
        }
    }

    pub fn renumber(&mut self, renumbered: &Renumbered) {
        self.nodes = self.nodes.iter().filter_map(|&node| renumbered.anchors[node]).collect();
        let renumber = |node: Option<NodeRef>| match node {
            Some(NodeRef::Anchor(anchor)) => renumbered.anchors[anchor].map(NodeRef::Anchor),
            other => other,
        };
        for edge in self.rn_edges.iter_mut().chain(self.board_edges.iter_mut()) {
            edge.source = renumber(edge.source);
            edge.target = renumber(edge.target);
        }
        self.rn_edges.retain(|edge| edge.source.is_some() && edge.target.is_some());
        self.board_edges.retain(|edge| edge.source.is_some() && edge.target.is_some());
        for made in &mut self.made {
            made.item = made.item.and_then(|item| renumbered.items[item]);
        }
    }

    pub fn remove_invalid_refs(&mut self, list: &CnList) {
        let mut edges = std::mem::take(&mut self.rn_edges);
        let mut board_edges = std::mem::take(&mut self.board_edges);
        for edge in edges.iter_mut().chain(board_edges.iter_mut()) {
            if edge.source.is_some_and(|n| !self.node_valid(n, list)) {
                edge.source = None;
            }
            if edge.target.is_some_and(|n| !self.node_valid(n, list)) {
                edge.target = None;
            }
        }
        edges.retain(|e| e.source.is_some() && e.target.is_some());
        board_edges.retain(|e| e.source.is_some() && e.target.is_some());
        self.rn_edges = edges;
        self.board_edges = board_edges;
    }

    pub fn edges(&self, list: &CnList) -> Vec<CnEdge> {
        let key = |e: &CnEdge| {
            let p = self.anchor(e.source.expect("a ratsnest edge has a source"), list).pos;
            (p.x, p.y, e.weight, !e.visible)
        };
        let mut edges = self.rn_edges.clone();
        edges.sort_by(|a, b| key(a).cmp(&key(b)));
        edges
    }

    pub fn nearest_bicolored_pair(&self, list: &CnList, other: &RnNet, other_list: &CnList) -> Option<(V2, V2)> {
        let mut best: Option<(V2, V2)> = None;
        let mut dist_max_sq = i64::MAX;
        let pos = |n: AnchorId| list.anchors[n].pos;
        for &node_a in &other.nodes {
            if other_list.anchors[node_a].noline {
                continue;
            }
            let pa = other_list.anchors[node_a].pos;
            let start = self.nodes.partition_point(|&n| (pos(n).x, pos(n).y) < (pa.x, pa.y));
            let verify = |node_b: AnchorId, best: &mut Option<(V2, V2)>, dist_max_sq: &mut i64| -> bool {
                if list.anchors[node_b].noline {
                    return true;
                }
                let pb = pos(node_b);
                let dx = pa.x as i64 - pb.x as i64;
                if dx * dx > *dist_max_sq {
                    return false;
                }
                let dist_sq = V2L::from(pa - pb).squared_euclidean_norm();
                if dist_sq < *dist_max_sq {
                    *dist_max_sq = dist_sq;
                    *best = Some((pa, pb));
                }
                true
            };
            for &node_b in &self.nodes[start..] {
                if !verify(node_b, &mut best, &mut dist_max_sq) {
                    break;
                }
            }
            for &node_b in self.nodes[..start].iter().rev() {
                if !verify(node_b, &mut best, &mut dist_max_sq) {
                    break;
                }
            }
        }
        best
    }
}

fn are_nodes_colinear(nodes: &[AnchorId], list: &CnList) -> bool {
    if nodes.len() <= 2 {
        return true;
    }
    let p0 = list.anchors[nodes[0]].pos;
    let v0 = V2L::from(list.anchors[nodes[1]].pos - p0);
    nodes[2..].iter().all(|&n| v0.cross(V2L::from(list.anchors[n].pos - p0)) == 0)
}

fn triangulate(all_nodes: &[AnchorId], list: &CnList, board: &Board, mst_edges: &mut Vec<CnEdge>) {
    let pos = |n: AnchorId| list.anchors[n].pos;
    let mut node_pts = Vec::with_capacity(2 * all_nodes.len());
    let mut anchors: Vec<AnchorId> = Vec::with_capacity(all_nodes.len());
    let mut anchor_chains: Vec<Vec<AnchorId>> = vec![Vec::new(); all_nodes.len()];
    let add_edge = |edges: &mut Vec<CnEdge>, src: AnchorId, dst: AnchorId| edges.push(CnEdge::new(src, dst, dist(pos(src), pos(dst))));
    let mut prev: Option<AnchorId> = None;
    for &n in all_nodes {
        if prev.is_none_or(|p| pos(p) != pos(n)) {
            node_pts.push(pos(n).x as f64);
            node_pts.push(pos(n).y as f64);
            anchors.push(n);
            prev = Some(n);
        }
        anchor_chains[anchors.len() - 1].push(n);
    }
    if anchors.is_empty() {
        return;
    }
    if anchors.len() == 1 {
        let layers = |n: AnchorId| board.item_layer_set(list.items[list.anchors[n].item.expect("a node has an item")].parent);
        for pair in all_nodes.windows(2) {
            if !layers(pair[0]).and(layers(pair[1])).any() {
                mst_edges.push(CnEdge::new(pair[0], pair[1], 1));
            }
        }
        return;
    }
    if are_nodes_colinear(&anchors, list) {
        for pair in anchors.windows(2) {
            add_edge(mst_edges, pair[0], pair[1]);
        }
    } else {
        let delaunator = Delaunator::new(&node_pts).expect("non-colinear nodes triangulate");
        let triangles = &delaunator.triangles;
        for t in triangles.chunks_exact(3) {
            add_edge(mst_edges, anchors[t[0]], anchors[t[1]]);
            add_edge(mst_edges, anchors[t[1]], anchors[t[2]]);
            add_edge(mst_edges, anchors[t[2]], anchors[t[0]]);
        }
        for (i, &half) in delaunator.halfedges.iter().enumerate() {
            if half == INVALID_INDEX {
                continue;
            }
            add_edge(mst_edges, anchors[triangles[i]], anchors[triangles[half]]);
        }
    }
    for chain in &mut anchor_chains {
        if chain.len() < 2 {
            continue;
        }
        stl_sort::sort_by(chain, |&a, &b| list.anchors[a].cluster < list.anchors[b].cluster);
        for pair in chain.windows(2) {
            let weight = if list.anchors[pair[0]].cluster != list.anchors[pair[1]].cluster { 1 } else { 0 };
            mst_edges.push(CnEdge::new(pair[0], pair[1], weight));
        }
    }
}

#[test]
#[ignore = "requires a disposable KELVIN_GUIDE_BOARD with filled copper islands"]
fn ratsnest_zone_sort_baseline() {
    use std::io::Write;
    let mut report = std::fs::File::create_new(std::env::var_os("KELVIN_GUIDE_REPORT").unwrap()).unwrap();
    let source = std::fs::read_to_string(std::env::var_os("KELVIN_GUIDE_BOARD").unwrap()).unwrap();
    let mut baseline = None;
    for run in 0..=30 {
        let mut board = crate::pcb::parse_board(&source).unwrap();
        let start = std::time::Instant::now();
        let data = super::build_connectivity(&mut board);
        let build_ns = start.elapsed().as_nanos();
        let edges = data.unconnected_edges();
        if let Some(expected) = &baseline {
            assert_eq!(&edges, expected, "ordered guides changed on run {run}");
        } else {
            for edge in &edges {
                writeln!(report, "guide {edge:?}").unwrap();
            }
            baseline = Some(edges);
        }
        let mut calls = 0;
        let mut pairs = 0;
        let mut sort_ns = 0;
        for (net, rn) in data.nets.iter().enumerate() {
            for sample in &rn.sorts {
                calls += 1;
                pairs += sample.pairs;
                sort_ns += sample.nanos;
                if run == 0 {
                    writeln!(report, "net {net} pairs {} tied {} shared {}", sample.pairs, sample.tied, sample.shared).unwrap();
                }
            }
        }
        writeln!(report, "run {run} build_ns {build_ns} calls {calls} pairs {pairs} sort_ns {sort_ns}").unwrap();
    }
}
