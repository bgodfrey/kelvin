use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

use crate::geom::V2;
use crate::geom::seg::Seg;
use crate::geom::shape_arc::ShapeArc;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::{Item, ItemRef};
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::item::{PCB_ARC_T, PCB_PAD_T, PCB_TRACE_T, PCB_VIA_T};
use crate::pcb::layer::{Lset, PcbLayerId};
use crate::pcb::track::Track;

const OFF_CENTRE: i64 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Node {
    pub(super) item: ItemRef,
    pub(super) layer: PcbLayerId,
    along: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    Touch,
    Run(i64),
    Barrel,
}

#[derive(Clone, Copy)]
struct Edge {
    to: Node,
    cost: i64,
    way: Way,
}

pub(super) struct Copper {
    edges: BTreeMap<Node, Vec<Edge>>,
    at: BTreeMap<Node, V2>,
}

pub(super) struct Route {
    nodes: Vec<Node>,
    pub(super) other_way: bool,
}

pub(super) struct Piece {
    pub(super) item: ItemRef,
    pub(super) span: Option<[V2; 2]>,
    pub(super) layers: [PcbLayerId; 2],
}

fn arc(track: &Track) -> Option<ShapeArc> {
    track.mid.map(|mid| ShapeArc::new(track.start, mid, track.end, track.width))
}

fn nearest(track: &Track, at: V2) -> V2 {
    arc(track).map_or_else(|| Seg::new(track.start, track.end).nearest_point(at), |arc| arc.nearest_point(at))
}

fn apart(a: V2, b: V2) -> i64 {
    f64::from(b.x - a.x).hypot(f64::from(b.y - a.y)).round() as i64
}

fn along(track: &Track, at: V2) -> i64 {
    let Some(arc) = arc(track) else { return apart(track.start, at) };
    let (centre, radius) = (arc.center(), arc.radius());
    let turn = |from: V2, to: V2| {
        let angle = |at: V2| f64::from(at.y - centre.y).atan2(f64::from(at.x - centre.x));
        (angle(to) - angle(from)).rem_euclid(std::f64::consts::TAU)
    };
    if at == track.start {
        return 0;
    }
    let angle = if turn(track.start, arc.arc_mid()) < turn(track.start, track.end) { turn(track.start, at) } else { turn(at, track.start) };
    (angle * radius).round() as i64
}

fn meetings(a: &Track, b: &Track) -> Vec<[V2; 2]> {
    let on = |track: &Track, end: V2| Some(nearest(track, end)).filter(|&at| apart(at, end) <= i64::from(track.width / 2) + 1);
    let mut found: Vec<[V2; 2]> = [b.start, b.end].into_iter().filter_map(|end| Some([on(a, end)?, end])).collect();
    found.extend([a.start, a.end].into_iter().filter_map(|end| Some([end, on(b, end)?])));
    if found.is_empty() {
        let crossing = Seg::new(a.start, a.end).intersect(&Seg::new(b.start, b.end), false, false).filter(|_| a.mid.is_none() && b.mid.is_none());
        let closest = || [b.start, b.end].into_iter().map(|end| [nearest(a, end), end]).min_by_key(|&[on, end]| apart(on, end));
        found.extend(crossing.map(|at| [at, at]).or_else(closest));
    }
    found
}

fn layers_of(board: &Board, item: ItemRef) -> Lset {
    match board.item(item) {
        Item::Pad(pad) => pad.padstack.layer_set.and(Lset::all_cu_mask(board.copper_layer_count)),
        Item::Via(via) => via.layer_set(board.copper_layer_count, false, false).and(Lset::all_cu_mask(board.copper_layer_count)),
        Item::Track(track) => Lset::of(&[track.layer]),
        Item::Zone(_) | Item::Shape(_) => Lset::EMPTY,
    }
}

impl Copper {
    pub(super) fn of_net(board: &Board, connectivity: &ConnectivityData, net: i32, height: impl Fn(PcbLayerId, PcbLayerId) -> i32) -> Copper {
        let mut copper = Copper { edges: BTreeMap::new(), at: BTreeMap::new() };
        let items = connectivity.net_items(net, &[PCB_PAD_T, PCB_TRACE_T, PCB_ARC_T, PCB_VIA_T]);
        for &item in &items {
            for layer in layers_of(board, item).cu_stack() {
                match board.item(item) {
                    Item::Track(track) => {
                        copper.node(board, item, layer, track.start);
                        copper.node(board, item, layer, track.end);
                    }
                    Item::Pad(pad) => { copper.node(board, item, layer, pad.pos); }
                    Item::Via(via) => { copper.node(board, item, layer, via.pos); }
                    Item::Zone(_) | Item::Shape(_) => {}
                }
            }
        }
        for &item in &items {
            let others = connectivity.connected_tracks(item).into_iter().chain(connectivity.connected_pads(item));
            for other in others.filter(|&other| other > item && board.item_net(other) == net) {
                copper.touch(board, item, other);
            }
        }
        copper.join_items(board, height);
        copper
    }

    fn node(&mut self, board: &Board, item: ItemRef, layer: PcbLayerId, at: V2) -> Node {
        let node = Node { item, layer, along: if let Item::Track(track) = board.item(item) { along(track, at) } else { 0 } };
        self.at.entry(node).or_insert(at);
        self.edges.entry(node).or_default();
        node
    }

    fn join(&mut self, a: Node, b: Node, cost: i64, way: Way) {
        self.edges.entry(a).or_default().push(Edge { to: b, cost, way });
        self.edges.entry(b).or_default().push(Edge { to: a, cost, way });
    }

    fn touch(&mut self, board: &Board, a: ItemRef, b: ItemRef) {
        let centre = |item: ItemRef| match board.item(item) {
            Item::Pad(pad) => pad.pos,
            Item::Via(via) => via.pos,
            _ => V2::ZERO,
        };
        let points = match (board.item(a), board.item(b)) {
            (Item::Track(one), Item::Track(other)) => meetings(one, other),
            (Item::Track(track), _) => vec![[nearest(track, centre(b)), centre(b)]],
            (_, Item::Track(track)) => vec![[centre(a), nearest(track, centre(a))]],
            _ => vec![[centre(a), centre(b)]],
        };
        for layer in layers_of(board, a).and(layers_of(board, b)).cu_stack() {
            for &[on_a, on_b] in &points {
                let (from, to) = (self.node(board, a, layer, on_a), self.node(board, b, layer, on_b));
                self.join(from, to, OFF_CENTRE * apart(on_a, on_b), Way::Touch);
            }
        }
    }

    fn join_items(&mut self, board: &Board, height: impl Fn(PcbLayerId, PcbLayerId) -> i32) {
        let nodes: Vec<Node> = self.at.keys().copied().collect();
        let mut of_item: BTreeMap<ItemRef, Vec<Node>> = BTreeMap::new();
        nodes.into_iter().for_each(|node| of_item.entry(node.item).or_default().push(node));
        for (item, mut nodes) in of_item {
            if matches!(board.item(item), Item::Track(_)) {
                nodes.sort_by_key(|node| node.along);
                for pair in nodes.windows(2) {
                    let run = pair[1].along - pair[0].along;
                    self.join(pair[0], pair[1], run, Way::Run(run));
                }
            } else {
                let order = layers_of(board, item).cu_stack();
                nodes.sort_by_key(|node| order.iter().position(|&layer| layer == node.layer));
                for pair in nodes.windows(2) {
                    self.join(pair[0], pair[1], i64::from(height(pair[0].layer, pair[1].layer)) + 1, Way::Barrel);
                }
            }
        }
    }

    fn search(&self, from: &[ItemRef], to: &[ItemRef], without: Option<[Node; 2]>) -> Option<Vec<(Node, Way)>> {
        let mut best: BTreeMap<Node, (i64, Option<(Node, Way)>)> = BTreeMap::new();
        let mut open = BinaryHeap::new();
        for &node in self.at.keys().filter(|node| from.contains(&node.item)) {
            best.insert(node, (0, None));
            open.push(Reverse((0, node)));
        }
        while let Some(Reverse((cost, node))) = open.pop() {
            if cost > best[&node].0 {
                continue;
            }
            if to.contains(&node.item) {
                let mut steps = vec![(node, Way::Touch)];
                while let Some((before, way)) = best[&steps.last()?.0].1 {
                    steps.last_mut()?.1 = way;
                    steps.push((before, Way::Touch));
                }
                steps.reverse();
                return Some(steps);
            }
            for edge in &self.edges[&node] {
                if without.is_some_and(|cut| cut == [node, edge.to] || cut == [edge.to, node]) {
                    continue;
                }
                let next = cost + edge.cost;
                if best.get(&edge.to).is_none_or(|&(held, _)| next < held) {
                    best.insert(edge.to, (next, Some((node, edge.way))));
                    open.push(Reverse((next, edge.to)));
                }
            }
        }
        None
    }

    pub(super) fn route(&self, board: &Board, from: &[ItemRef], to: &[ItemRef]) -> Option<Route> {
        let steps = self.search(from, to, None)?;
        let runs = |steps: &[(Node, Way)]| -> BTreeSet<(Node, Node)> {
            steps.windows(2).filter(|pair| matches!(pair[1].1, Way::Run(_))).map(|pair| (pair[0].0.min(pair[1].0), pair[0].0.max(pair[1].0))).collect()
        };
        let width = |node: Node| if let Item::Track(track) = board.item(node.item) { i64::from(track.width) } else { 0 };
        let own = runs(&steps);
        let other_way = steps.windows(2).any(|pair| {
            let [(a, _), (b, way)] = [pair[0], pair[1]];
            let cut = match way {
                Way::Touch => false,
                Way::Run(run) => run > width(a),
                Way::Barrel => !from.contains(&a.item) && !to.contains(&a.item),
            };
            let around = if cut { self.search(from, to, Some([a, b])) } else { None };
            around.is_some_and(|around| runs(&around).difference(&own).any(|&(a, b)| b.along - a.along > width(a)))
        });
        Some(Route { nodes: steps.into_iter().map(|(node, _)| node).collect(), other_way })
    }

    pub(super) fn pieces(&self, board: &Board, route: &Route) -> Vec<Piece> {
        let mut pieces = Vec::new();
        for visit in route.nodes.chunk_by(|a, b| a.item == b.item) {
            let [first, last] = [visit[0], visit[visit.len() - 1]];
            let track = matches!(board.item(first.item), Item::Track(_));
            if !track || first.along != last.along {
                pieces.push(Piece { item: first.item, span: track.then(|| [self.at[&first], self.at[&last]]), layers: [first.layer, last.layer] });
            }
        }
        pieces
    }
}
