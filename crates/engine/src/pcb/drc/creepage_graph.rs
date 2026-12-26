// Port of KiCad 10.0.8 pcbnew/drc/drc_creepage_utils.cpp (CREEPAGE_GRAPH, the ConnectChildren overrides,
// PATH_CONNECTION::isValid and SegmentIntersectsBoard) and the GRAPH_NODE and GRAPH_CONNECTION classes of
// drc_creepage_utils.h. ADVANCED_CFG::m_EnableCreepageSlot is off, so the minimum groove width is always 0 and the
// groove code paths are left out.

use crate::pcb::board::indices;
use std::collections::{BTreeSet, HashMap};
use std::f64::consts::PI;

use rayon::prelude::*;

use crate::geom::box2::Box2I;
use crate::geom::eda_angle::{EdaAngle, ANGLE_360};
use crate::geom::seg::Seg;
use crate::geom::shape::Shape;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::shape_segment::ShapeSegment;
use crate::geom::vector2d::V2;

use super::super::expr::item::ItemId;
use super::super::expr::ExprBoard;
use super::super::item::PCB_TRACE_T;
use super::super::item_polygons::geom_angle;
use super::super::layer::{PcbLayerId, EDGE_CUTS, UNDEFINED_LAYER};
use super::super::shape::{EdaShape, ShapeType};
use super::creepage_shapes::{
    get_paths, segment_intersects_arc, segment_intersects_circle, segments_intersect, std_max, BeArc, BeCircle, BePoint,
    CreepGeom, CreepType, CuArc, CuCircle, CuSegment, PathConnection,
};
use super::item_props::is_connected;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NodeType {
    Point,
    Circle,
    Arc,
    Segment,
    Virtual,
}

#[derive(Debug, Clone)]
pub struct GraphNode {
    pub parent: Option<usize>,
    pub node_conns: BTreeSet<usize>,
    pub pos: V2,
    pub connect_directly: bool,
    pub net: i32,
    pub ty: NodeType,
}

#[derive(Debug, Clone, Copy)]
pub struct GraphConnection {
    pub n1: usize,
    pub n2: usize,
    pub path: PathConnection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Owner {
    Edge(usize),
    Item(ItemId),
}

#[derive(Debug, Clone, Copy)]
pub struct CreepShape {
    pub geom: CreepGeom,
    pub parent: Owner,
}

#[derive(Debug, Clone)]
pub struct BoardEdge {
    pub shape: EdaShape,
    pub item: Option<ItemId>,
}

#[derive(Clone)]
pub struct CreepageGraph<'g> {
    pub board: &'g ExprBoard<'g>,
    pub board_edge: Vec<BoardEdge>,
    pub board_outline: Option<ShapePolySet>,
    pub has_overlapping_cutouts: bool,
    pub nodes: Vec<GraphNode>,
    pub connections: Vec<GraphConnection>,
    pub shape_collection: Vec<CreepShape>,
    pub nodeset: HashMap<(NodeType, Option<usize>, V2), usize>,
    creepage_target: f64,
}

fn poly_points(shape: &EdaShape) -> Vec<V2> {
    shape.poly.iter().filter_map(|polygon| polygon.first()).flat_map(|outline| outline.points.iter().copied()).collect()
}

fn segment_intersects_board(p1: V2, p2: V2, edges: &[BoardEdge], max_error: i32) -> bool {
    for edge in edges {
        let d = &edge.shape;
        let intersects = match d.shape {
            ShapeType::Segment => segments_intersect(p1, p2, d.start, d.end),
            ShapeType::Rectangle if d.corner_radius > 0 => {
                let r = d.corner_radius;
                let (x1, y1) = (d.start.x.min(d.end.x), d.start.y.min(d.end.y));
                let (x2, y2) = (d.start.x.max(d.end.x), d.start.y.max(d.end.y));
                let (w, h) = (x2 - x1, y2 - y1);
                let mut intersects = false;
                if w > 2 * r {
                    intersects |= segments_intersect(p1, p2, V2::new(x1 + r, y1), V2::new(x2 - r, y1));
                    intersects |= segments_intersect(p1, p2, V2::new(x2 - r, y2), V2::new(x1 + r, y2));
                }
                if h > 2 * r {
                    intersects |= segments_intersect(p1, p2, V2::new(x2, y1 + r), V2::new(x2, y2 - r));
                    intersects |= segments_intersect(p1, p2, V2::new(x1, y2 - r), V2::new(x1, y1 + r));
                }
                if intersects {
                    return false;
                }
                let deg = EdaAngle::degrees;
                let arcs = if h == 2 * r {
                    vec![(V2::new(x1 + r, y1 + r), deg(90.0), deg(270.0)), (V2::new(x2 - r, y1 + r), deg(-90.0), deg(90.0))]
                } else if w == 2 * r {
                    vec![(V2::new(x1 + r, y1 + r), deg(-180.0), deg(0.0)), (V2::new(x1 + r, y2 - r), deg(0.0), deg(180.0))]
                } else {
                    vec![
                        (V2::new(x1 + r, y1 + r), deg(-180.0), deg(-90.0)),
                        (V2::new(x2 - r, y1 + r), deg(-90.0), deg(0.0)),
                        (V2::new(x2 - r, y2 - r), deg(0.0), deg(90.0)),
                        (V2::new(x1 + r, y2 - r), deg(90.0), deg(180.0)),
                    ]
                };
                arcs.into_iter().any(|(center, start, end)| segment_intersects_arc(p1, p2, center, f64::from(r), start, end))
            }
            ShapeType::Rectangle => {
                let c1 = d.start;
                let c2 = V2::new(d.start.x, d.end.y);
                let c3 = d.end;
                let c4 = V2::new(d.end.x, d.start.y);
                [(c1, c2), (c2, c3), (c3, c4), (c4, c1)].into_iter().fold(false, |any, (a, b)| any | segments_intersect(p1, p2, a, b))
            }
            ShapeType::Poly => {
                let points = poly_points(d);
                if points.len() < 2 {
                    continue;
                }
                let mut prev_point = *points.last().expect("a polygon of two points or more");
                let mut intersects = false;
                for &p in &points {
                    intersects |= segments_intersect(p1, p2, prev_point, p);
                    prev_point = p;
                }
                intersects
            }
            ShapeType::Circle => segment_intersects_circle(p1, p2, d.shape_center(max_error), f64::from(d.radius())),
            ShapeType::Arc => {
                let (a, b) = d.calc_arc_angles();
                segment_intersects_arc(p1, p2, d.shape_center(max_error), f64::from(d.radius()), geom_angle(a), geom_angle(b))
            }
            ShapeType::Bezier | ShapeType::Ellipse | ShapeType::EllipseArc => false,
        };
        if intersects {
            return false;
        }
    }
    true
}

struct DijkstraQueue {
    heap: Vec<usize>,
}

impl DijkstraQueue {
    fn push(&mut self, value: usize, less: &impl Fn(usize, usize) -> bool) {
        self.heap.push(value);
        let hole = self.heap.len() - 1;
        self.push_heap_by_index(hole, 0, value, less);
    }

    fn push_heap_by_index(&mut self, mut hole: usize, top: usize, value: usize, less: &impl Fn(usize, usize) -> bool) {
        while top < hole {
            let idx = (hole - 1) >> 1;
            if !less(self.heap[idx], value) {
                break;
            }
            self.heap[hole] = self.heap[idx];
            hole = idx;
        }
        self.heap[hole] = value;
    }

    fn pop(&mut self, less: &impl Fn(usize, usize) -> bool) -> usize {
        let top = self.heap[0];
        let count = self.heap.len();
        if count >= 2 {
            let value = self.heap[count - 1];
            self.heap[count - 1] = top;
            let bottom = count - 1;
            let mut hole = 0;
            let mut idx = 0;
            let max_non_leaf = (bottom - 1) >> 1;
            while idx < max_non_leaf {
                idx = 2 * idx + 2;
                if less(self.heap[idx], self.heap[idx - 1]) {
                    idx -= 1;
                }
                self.heap[hole] = self.heap[idx];
                hole = idx;
            }
            if idx == max_non_leaf && bottom % 2 == 0 {
                self.heap[hole] = self.heap[bottom - 1];
                hole = bottom - 1;
            }
            self.push_heap_by_index(hole, 0, value, less);
        }
        self.heap.pop();
        top
    }
}

impl<'g> CreepageGraph<'g> {
    pub fn new(board: &'g ExprBoard<'g>) -> CreepageGraph<'g> {
        CreepageGraph {
            board,
            board_edge: Vec::new(),
            board_outline: None,
            has_overlapping_cutouts: false,
            nodes: Vec::new(),
            connections: Vec::new(),
            shape_collection: Vec::new(),
            nodeset: HashMap::new(),
            creepage_target: -1.0,
        }
    }

    pub fn set_target(&mut self, target: f64) {
        self.creepage_target = target;
    }

    fn max_error(&self) -> i32 {
        self.board.design.max_error
    }

    pub fn transform_edge_to_creep_shapes(&mut self) {
        let max_error = self.max_error();
        let cutouts: Vec<Box2I> = self
            .board_edge
            .iter()
            .filter(|edge| matches!(edge.shape.shape, ShapeType::Rectangle | ShapeType::Circle | ShapeType::Poly))
            .map(|edge| edge.shape.bounding_box(max_error))
            .collect();
        'outer: for i in 0..cutouts.len() {
            for j in i + 1..cutouts.len() {
                if cutouts[i].intersects(&cutouts[j]) && !cutouts[i].contains_box(&cutouts[j]) && !cutouts[j].contains_box(&cutouts[i]) {
                    self.has_overlapping_cutouts = true;
                    break 'outer;
                }
            }
        }

        let mut shapes = Vec::new();
        for (index, edge) in self.board_edge.iter().enumerate() {
            let d = &edge.shape;
            let mut add = |geom: CreepGeom| shapes.push(CreepShape { geom, parent: Owner::Edge(index) });
            let point = |pos: V2| CreepGeom::BePoint(BePoint { pos });
            match d.shape {
                ShapeType::Segment => {
                    add(point(d.start));
                    add(point(d.end));
                }
                ShapeType::Rectangle if d.corner_radius > 0 => {
                    let r = d.corner_radius;
                    let (x1, y1) = (d.start.x.min(d.end.x), d.start.y.min(d.end.y));
                    let (x2, y2) = (d.start.x.max(d.end.x), d.start.y.max(d.end.y));
                    let (w, h) = (x2 - x1, y2 - y1);
                    let mut add_arc = |center: V2, start_pt: V2, end_pt: V2| {
                        let start_angle = EdaAngle::from_vector_d((start_pt - center).to_v2d());
                        let mut end_angle = EdaAngle::from_vector_d((end_pt - center).to_v2d());
                        while end_angle < start_angle {
                            end_angle += ANGLE_360;
                        }
                        add(CreepGeom::BeArc(BeArc { pos: center, radius: r, start_angle, end_angle, start_point: start_pt, end_point: end_pt }));
                    };
                    let p = V2::new;
                    if h == 2 * r {
                        add_arc(p(x1 + r, y1 + r), p(x1 + r, y2), p(x1 + r, y1));
                        add_arc(p(x2 - r, y1 + r), p(x2 - r, y1), p(x2 - r, y2));
                    } else if w == 2 * r {
                        add_arc(p(x1 + r, y1 + r), p(x1, y1 + r), p(x2, y1 + r));
                        add_arc(p(x1 + r, y2 - r), p(x2, y2 - r), p(x1, y2 - r));
                    } else {
                        add_arc(p(x1 + r, y1 + r), p(x1, y1 + r), p(x1 + r, y1));
                        add_arc(p(x2 - r, y1 + r), p(x2 - r, y1), p(x2, y1 + r));
                        add_arc(p(x2 - r, y2 - r), p(x2, y2 - r), p(x2 - r, y2));
                        add_arc(p(x1 + r, y2 - r), p(x1 + r, y2), p(x1, y2 - r));
                    }
                }
                ShapeType::Rectangle => {
                    add(point(d.start));
                    add(point(d.end));
                    add(point(V2::new(d.end.x, d.start.y)));
                    add(point(V2::new(d.start.x, d.end.y)));
                }
                ShapeType::Poly => {
                    for p in poly_points(d) {
                        add(point(p));
                    }
                }
                ShapeType::Circle => add(CreepGeom::BeCircle(BeCircle { pos: d.shape_center(max_error), radius: d.radius() })),
                ShapeType::Arc => {
                    let (alpha, beta) = d.calc_arc_angles();
                    add(CreepGeom::BeArc(BeArc {
                        pos: d.shape_center(max_error),
                        radius: d.radius(),
                        start_angle: geom_angle(alpha),
                        end_angle: geom_angle(beta),
                        start_point: d.start,
                        end_point: d.end,
                    }));
                }
                ShapeType::Bezier | ShapeType::Ellipse | ShapeType::EllipseArc => {}
            }
        }
        self.shape_collection.extend(shapes);
    }

    pub fn remove_duplicated_shapes(&mut self) {
        self.shape_collection.sort_by_key(|shape| super::creepage_shapes::compare_key(&shape.geom));
        let mut kept: Vec<CreepShape> = Vec::new();
        for shape in self.shape_collection.drain(..) {
            if kept.last().is_some_and(|last| super::creepage_shapes::are_equivalent(&last.geom, &shape.geom)) {
                kept.pop();
            }
            kept.push(shape);
        }
        self.shape_collection = kept;
    }

    pub fn transform_creep_shapes_to_nodes(&mut self) {
        for index in 0..self.shape_collection.len() {
            let geom = self.shape_collection[index].geom;
            let ty = match geom.ty() {
                CreepType::Point => NodeType::Point,
                CreepType::Circle => NodeType::Circle,
                CreepType::Arc => NodeType::Arc,
                CreepType::Undefined => continue,
            };
            self.add_node(ty, Some(index), geom.pos());
        }
    }

    pub fn add_node(&mut self, ty: NodeType, parent: Option<usize>, pos: V2) -> usize {
        if let Some(&node) = self.nodeset.get(&(ty, parent, pos)) {
            return node;
        }
        let node = self.nodes.len();
        self.nodes.push(GraphNode { parent, node_conns: BTreeSet::new(), pos, connect_directly: true, net: -1, ty });
        self.nodeset.insert((ty, parent, pos), node);
        node
    }

    pub fn add_node_virtual(&mut self) -> usize {
        let node = self.nodes.len();
        self.nodes.push(GraphNode {
            parent: None,
            node_conns: BTreeSet::new(),
            pos: V2::ZERO,
            connect_directly: true,
            net: -1,
            ty: NodeType::Virtual,
        });
        node
    }

    pub fn add_connection(&mut self, n1: usize, n2: usize, path: PathConnection) -> usize {
        let connection = self.connections.len();
        self.connections.push(GraphConnection { n1, n2, path });
        self.nodes[n1].node_conns.insert(connection);
        self.nodes[n2].node_conns.insert(connection);
        connection
    }

    fn add_hidden_connection(&mut self, n1: usize, n2: usize) {
        let path = PathConnection { a1: self.nodes[n1].pos.to_v2d(), a2: self.nodes[n2].pos.to_v2d(), weight: 0.0 };
        self.add_connection(n1, n2, path);
    }

    pub fn truncate(&mut self, node_count: usize, connection_count: usize, shape_count: usize) {
        for index in connection_count..self.connections.len() {
            let GraphConnection { n1, n2, .. } = self.connections[index];
            self.nodes[n1].node_conns.remove(&index);
            self.nodes[n2].node_conns.remove(&index);
        }
        self.connections.truncate(connection_count);
        for node in self.nodes.drain(node_count..) {
            self.nodeset.remove(&(node.ty, node.parent, node.pos));
        }
        self.shape_collection.truncate(shape_count);
    }

    pub fn add_shape(&mut self, shape: &Shape, connect_to: usize, parent: Owner) {
        let segment = |a: V2, b: V2| Shape::Segment(ShapeSegment::new(a, b, 0));
        let (geom, ty) = match shape {
            Shape::Segment(segment) => {
                let seg = segment.get_seg();
                (CreepGeom::CuSegment(CuSegment { start: seg.a, end: seg.b, width: f64::from(segment.width()) }), NodeType::Segment)
            }
            Shape::Circle(circle) => (CreepGeom::CuCircle(CuCircle { pos: circle.center(), radius: f64::from(circle.radius()) }), NodeType::Circle),
            Shape::Arc(arc) => {
                let mut eda_arc = EdaShape::new(ShapeType::Arc);
                if arc.is_clockwise() {
                    eda_arc.set_arc_geometry(arc.p0(), arc.arc_mid(), arc.p1());
                } else {
                    eda_arc.set_arc_geometry(arc.p1(), arc.arc_mid(), arc.p0());
                }
                let (alpha, beta) = eda_arc.calc_arc_angles();
                let geom = CreepGeom::CuArc(CuArc {
                    pos: eda_arc.arc_center,
                    radius: f64::from(eda_arc.radius()),
                    width: arc.width(),
                    start_angle: geom_angle(alpha),
                    end_angle: geom_angle(beta),
                    start_point: arc.p0(),
                    end_point: arc.p1(),
                });
                (geom, NodeType::Arc)
            }
            Shape::Compound(compound) => {
                let count = compound.shapes().len();
                for sub in compound.shapes() {
                    if !(matches!(sub, Shape::Rect(_)) && count == 5) {
                        self.add_shape(sub, connect_to, parent);
                    }
                }
                return;
            }
            Shape::PolySet(poly) => {
                let mut it = poly.citerate_segments_with_holes();
                while it.valid() {
                    let seg = it.get(poly);
                    self.add_shape(&segment(seg.a, seg.b), connect_to, parent);
                    it.advance(poly);
                }
                return;
            }
            Shape::LineChain(chain) => {
                if chain.point_count() == 0 {
                    return;
                }
                let mut prev_point = chain.clast_point();
                for &point in chain.cpoints() {
                    self.add_shape(&segment(point, prev_point), connect_to, parent);
                    prev_point = point;
                }
                return;
            }
            Shape::Simple(simple) => {
                let vertices = simple.vertices();
                if vertices.point_count() < 3 {
                    return;
                }
                let mut prev_point = vertices.clast_point();
                for &point in vertices.cpoints() {
                    if point != prev_point {
                        self.add_shape(&segment(prev_point, point), connect_to, parent);
                    }
                    prev_point = point;
                }
                return;
            }
            Shape::Rect(rect) => {
                let point0 = rect.get_position();
                let size = rect.get_size();
                let point1 = point0 + V2::new(size.x, 0);
                let point2 = point0 + size;
                let point3 = point0 + V2::new(0, size.y);
                for (a, b) in [(point0, point1), (point1, point2), (point2, point3), (point3, point0)] {
                    self.add_shape(&segment(a, b), connect_to, parent);
                }
                return;
            }
            Shape::Null => return,
        };
        let shape_index = self.shape_collection.len();
        self.shape_collection.push(CreepShape { geom, parent });
        let node = self.add_node(ty, Some(shape_index), geom.pos());
        self.nodes[node].net = self.nodes[connect_to].net;
        self.add_hidden_connection(node, connect_to);
    }

    pub fn add_net_elements(&mut self, net_code: i32, layer: PcbLayerId) -> usize {
        let virtual_node = self.add_node_virtual();
        self.nodes[virtual_node].net = net_code;
        let board = self.board;
        let pcb = board.board;
        for (f, footprint) in (0..).zip(pcb.footprints.iter()) {
            for (p, pad) in (0..).zip(footprint.pads.iter()) {
                if pad.net != net_code || !pad.is_on_layer(layer) {
                    continue;
                }
                let item = ItemId::Pad { footprint: f, pad: p };
                self.add_shape(&board.effective_shape(item, layer), virtual_node, Owner::Item(item));
            }
        }
        for index in indices(&pcb.tracks) {
            let item = ItemId::Track(index);
            if item.net(pcb) != Some(net_code) || !item.layer_set(pcb).contains(layer) {
                continue;
            }
            self.add_shape(&board.effective_shape(item, UNDEFINED_LAYER), virtual_node, Owner::Item(item));
        }
        for (index, zone) in (0..).zip(pcb.zones.iter()) {
            let item = ItemId::Zone(index);
            if zone.is_rule_area || zone.net != net_code || !item.layer_set(pcb).contains(layer) {
                continue;
            }
            self.add_shape(&board.effective_shape(item, layer), virtual_node, Owner::Item(item));
        }
        for index in indices(&pcb.drawings) {
            let item = ItemId::Drawing(index);
            if !is_connected(pcb, item) {
                continue;
            }
            if item.net(pcb) != Some(net_code) || !item.layer_set(pcb).contains(layer) {
                continue;
            }
            self.add_shape(&board.effective_shape(item, UNDEFINED_LAYER), virtual_node, Owner::Item(item));
        }
        virtual_node
    }

    fn is_valid(&self, pc: &PathConnection, layer: PcbLayerId, tracks: &[Seg]) -> bool {
        let Some(outline) = &self.board_outline else { return true };
        let (a1, a2) = (pc.a1.to_v2(), pc.a2.to_v2());
        if !segment_intersects_board(a1, a2, &self.board_edge, self.max_error()) {
            return false;
        }
        let mid_point = ((pc.a1 + pc.a2) / 2.0).to_v2();
        let tolerance = 100;
        if !(outline.contains(mid_point, -1, tolerance, false) || outline.point_on_edge(mid_point, tolerance)) {
            return false;
        }
        if layer != EDGE_CUTS {
            let seg_path = Seg::new(a1, a2);
            if tracks.iter().any(|track| seg_path.intersects(track)) {
                return false;
            }
        }
        true
    }

    pub fn generate_paths(&mut self, max_weight: f64, layer: PcbLayerId) {
        let board = self.board;
        let pcb = board.board;
        let mut tracks = Vec::new();
        if layer != EDGE_CUTS {
            for index in indices(&pcb.tracks) {
                let item = ItemId::Track(index);
                if item.kicad_type(pcb) == PCB_TRACE_T && item.layer_set(pcb).contains(layer) {
                    if let Shape::Segment(segment) = board.effective_shape(item, UNDEFINED_LAYER) {
                        tracks.push(*segment.get_seg());
                    }
                }
            }
        }

        let mut nodes: Vec<usize> = (0..self.nodes.len())
            .filter(|&n| {
                let node = &self.nodes[n];
                node.parent.is_some() && node.connect_directly && node.ty != NodeType::Virtual
            })
            .collect();
        nodes.sort_by_key(|&n| (self.nodes[n].parent, self.nodes[n].net));

        let mut groups: Vec<(Owner, Vec<(i32, Vec<usize>)>)> = Vec::new();
        let mut group_of: HashMap<Owner, usize> = HashMap::new();
        for &n in &nodes {
            let node = &self.nodes[n];
            let owner = self.shape_collection[node.parent.expect("filtered on a parent")].parent;
            let group = *group_of.entry(owner).or_insert_with(|| {
                groups.push((owner, Vec::new()));
                groups.len() - 1
            });
            let nets = &mut groups[group].1;
            match nets.iter_mut().find(|(net, _)| *net == node.net) {
                Some((_, list)) => list.push(n),
                None => nets.push((node.net, vec![n])),
            }
        }
        let max_error = self.max_error();
        let bboxes: Vec<Box2I> = groups
            .iter()
            .map(|(owner, _)| match *owner {
                Owner::Edge(index) => self.board_edge[index].shape.bounding_box(max_error),
                Owner::Item(item) => board.bounding_box(item),
            })
            .collect();

        let max_dist = max_weight as i64;
        let shape_of = |graph: &CreepageGraph, n: usize| graph.shape_collection[graph.nodes[n].parent.expect("filtered on a parent")].geom;
        let near = |graph: &CreepageGraph, n1: usize, n2: usize| {
            let (s1, s2) = (shape_of(graph, n1), shape_of(graph, n2));
            let center_dist_sq = (s1.pos() - s2.pos()).squared_euclidean_norm();
            let threshold = max_weight + f64::from(s1.radius()) + f64::from(s2.radius());
            center_dist_sq as f64 <= threshold * threshold
        };
        let conductive_net: Vec<Option<i32>> = groups
            .iter()
            .map(|(_, nets)| match nets.as_slice() {
                [(net, nodes)] if nodes.iter().all(|&n| shape_of(self, n).is_conductive()) => Some(*net),
                _ => None,
            })
            .collect();
        let mut work_items: Vec<(usize, usize)> = Vec::new();
        let mut same_net_end = 0;
        for i in 0..groups.len() {
            let bbox1 = &bboxes[i];
            if same_net_end <= i {
                same_net_end = i + 1;
                while conductive_net[i].is_some() && conductive_net.get(same_net_end) == Some(&conductive_net[i]) {
                    same_net_end += 1;
                }
            }
            for j in same_net_end..groups.len() {
                let bbox2 = &bboxes[j];
                let dist_x = if bbox2.left() > bbox1.right() {
                    i64::from(bbox2.left()) - i64::from(bbox1.right())
                } else if bbox1.left() > bbox2.right() {
                    i64::from(bbox1.left()) - i64::from(bbox2.right())
                } else {
                    0
                };
                let dist_y = if bbox2.top() > bbox1.bottom() {
                    i64::from(bbox2.top()) - i64::from(bbox1.bottom())
                } else if bbox1.top() > bbox2.bottom() {
                    i64::from(bbox1.top()) - i64::from(bbox2.bottom())
                } else {
                    0
                };
                if dist_x * dist_x + dist_y * dist_y > max_dist * max_dist {
                    continue;
                }
                for (net1, nodes1) in &groups[i].1 {
                    for (net2, nodes2) in &groups[j].1 {
                        if net1 == net2 && shape_of(self, nodes1[0]).is_conductive() && shape_of(self, nodes2[0]).is_conductive() {
                            continue;
                        }
                        for &gn1 in nodes1 {
                            for &gn2 in nodes2 {
                                if near(self, gn1, gn2) {
                                    work_items.push((gn1, gn2));
                                }
                            }
                        }
                    }
                }
            }
        }
        for ((_, nets), _) in groups.iter().zip(&conductive_net).filter(|(_, net)| net.is_none()) {
            let same_parent: Vec<usize> = nets.iter().flat_map(|(_, list)| list.iter().copied()).collect();
            for i in 0..same_parent.len() {
                for j in i + 1..same_parent.len() {
                    let (gn1, gn2) = (same_parent[i], same_parent[j]);
                    if self.nodes[gn1].parent == self.nodes[gn2].parent {
                        continue;
                    }
                    if shape_of(self, gn1).is_conductive() && shape_of(self, gn2).is_conductive() && self.nodes[gn1].net == self.nodes[gn2].net {
                        continue;
                    }
                    if near(self, gn1, gn2) {
                        work_items.push((gn1, gn2));
                    }
                }
            }
        }

        let valid_paths: Vec<Vec<PathConnection>> = work_items
            .par_iter()
            .map(|&(gn1, gn2)| {
                let mut paths = get_paths(&shape_of(self, gn1), &shape_of(self, gn2), max_weight);
                paths.retain(|pc| self.is_valid(pc, layer, &tracks));
                paths
            })
            .collect();
        for ((gn1, gn2), paths) in work_items.into_iter().zip(valid_paths) {
            let shape1 = shape_of(self, gn1);
            let shape2 = shape_of(self, gn2);
            for pc in paths {
                let mut connect1 = gn1;
                let mut connect2 = gn2;
                if shape1.ty() != CreepType::Point {
                    let gnt1 = self.add_node(NodeType::Point, self.nodes[gn1].parent, pc.a1.to_v2());
                    self.nodes[gnt1].connect_directly = false;
                    connect1 = gnt1;
                    if shape1.is_conductive() {
                        self.add_hidden_connection(gn1, gnt1);
                    }
                }
                if shape2.ty() != CreepType::Point {
                    let gnt2 = self.add_node(NodeType::Point, self.nodes[gn2].parent, pc.a2.to_v2());
                    self.nodes[gnt2].connect_directly = false;
                    connect2 = gnt2;
                    if shape2.is_conductive() {
                        self.add_hidden_connection(gn2, gnt2);
                    }
                }
                self.add_connection(connect1, connect2, pc);
            }
        }
    }

    pub fn connect_children(&mut self, a1: usize, a2: usize) {
        let geom = self.shape_collection[self.nodes[a1].parent.expect("a child node has a parent")].geom;
        let (p1, p2) = (self.nodes[a1].pos, self.nodes[a2].pos);
        let weight = match geom {
            CreepGeom::BeCircle(circle) => {
                if circle.radius == 0 {
                    return;
                }
                let a1r = EdaAngle::from_vector(p1 - circle.pos).as_radians();
                let a2r = EdaAngle::from_vector(p2 - circle.pos).as_radians();
                let mut delta = a2r - a1r;
                while delta > PI {
                    delta -= 2.0 * PI;
                }
                while delta < -PI {
                    delta += 2.0 * PI;
                }
                if !self.arc_inside_board(circle.pos, circle.radius, a1r, delta) {
                    return;
                }
                let dist = (p1 - p2).to_v2d();
                let weight = f64::from(circle.radius * 2) * (dist.euclidean_norm() / (2.0 * f64::from(circle.radius))).asin();
                if weight > self.creepage_target {
                    return;
                }
                std_max(weight, 0.0)
            }
            CreepGeom::BeArc(arc) => {
                let angle1 = arc.angle_between_start_and_end(p1);
                let angle2 = arc.angle_between_start_and_end(p2);
                let (a1r, a2r) = (angle1.as_radians(), angle2.as_radians());
                if !self.arc_inside_board(arc.pos, arc.radius, a1r, a2r - a1r) {
                    return;
                }
                let weight = (f64::from(arc.radius) * (angle2 - angle1).as_radians()).abs();
                if weight > self.creepage_target {
                    return;
                }
                weight
            }
            _ => return,
        };
        self.add_connection(a1, a2, PathConnection { a1: p1.to_v2d(), a2: p2.to_v2d(), weight, ..PathConnection::default() });
    }

    fn arc_inside_board(&self, center: V2, radius: i32, start: f64, delta: f64) -> bool {
        let Some(outline) = self.board_outline.as_ref().filter(|_| self.has_overlapping_cutouts) else { return true };
        let tol = self.max_error() + 1000;
        (0..=8).all(|i| {
            let a = start + delta * f64::from(i) / 8.0;
            let p = V2::new(
                (f64::from(center.x) + f64::from(radius) * a.cos()) as i32,
                (f64::from(center.y) + f64::from(radius) * a.sin()) as i32,
            );
            outline.contains(p, -1, tol, false) || outline.point_on_edge(p, tol)
        })
    }

    pub fn solve(&self, from: usize, to: usize) -> (f64, Vec<usize>) {
        if from == to {
            return (0.0, Vec::new());
        }
        let distances = std::cell::RefCell::new(vec![f64::INFINITY; self.nodes.len()]);
        let mut previous: Vec<Option<usize>> = vec![None; self.nodes.len()];
        distances.borrow_mut()[from] = 0.0;
        let less = |left: usize, right: usize| {
            let distances = distances.borrow();
            let (dist_left, dist_right) = (distances[left], distances[right]);
            if dist_left == dist_right {
                return left > right;
            }
            dist_left > dist_right
        };
        let mut pq = DijkstraQueue { heap: Vec::new() };
        pq.push(from, &less);
        while !pq.heap.is_empty() {
            let current = pq.pop(&less);
            if current == to {
                break;
            }
            for &connection in &self.nodes[current].node_conns {
                let GraphConnection { n1, n2, path } = self.connections[connection];
                let neighbor = if n1 == current { n2 } else { n1 };
                if path.weight < 0.0 {
                    continue;
                }
                let alt = distances.borrow()[current] + path.weight;
                if alt < distances.borrow()[neighbor] {
                    distances.borrow_mut()[neighbor] = alt;
                    previous[neighbor] = Some(current);
                    pq.push(neighbor, &less);
                }
            }
        }
        let path_weight = distances.borrow()[to];
        if path_weight == f64::INFINITY {
            return (f64::INFINITY, Vec::new());
        }
        let mut result = Vec::new();
        let mut step = to;
        while step != from {
            let prev_node = previous[step].expect("a reached node has a predecessor");
            for &connection in &self.nodes[step].node_conns {
                let GraphConnection { n1, n2, .. } = self.connections[connection];
                if (n1 == prev_node && n2 == step) || (n1 == step && n2 == prev_node) {
                    result.push(connection);
                    break;
                }
            }
            step = prev_node;
        }
        (path_weight, result)
    }
}
