// Port of KiCad 10.0.8 pcbnew/drc/drc_test_provider_creepage.cpp.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};

use rayon::prelude::*;

use crate::geom::box2::Box2I;
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::vector2d::V2;
use crate::libeval::drc_rule::DrcConstraintType;

use super::super::board_outline::build_board_polygon_outlines;
use super::super::expr::item::ItemId;
use super::super::item::{Drawing, PCB_ARC_T, PCB_PAD_T, PCB_SHAPE_T, PCB_TRACE_T, PCB_VIA_T, PCB_ZONE_T};
use super::super::layer::{PcbLayerId, EDGE_CUTS};
use super::super::pad::PadAttrib;
use super::super::shape::{EdaShape, ShapeType};
use super::super::units::mm_to_iu;
use super::super::footprint_hull::transform_hole_to_polygon;
use super::code::DrcCode;
use super::creepage_graph::{BoardEdge, CreepageGraph, NodeType, Owner};
use super::engine::Constraint;
use super::provider::{item_of, DrcRun};

const DEFAULT_LINE_WIDTH_MM: f64 = 0.10;

pub fn run(run: &mut DrcRun) -> bool {
    if !run.engine.has_rules_for_constraint_type(DrcConstraintType::Creepage) {
        return true;
    }
    if !run.is_error_limit_exceeded(DrcCode::Creepage) {
        test_creepage(run);
    }
    !run.cancelled
}

fn placeholder_constraint(run: &DrcRun, layer: PcbLayerId) -> Constraint {
    run.engine.eval_rules(run.board, DrcConstraintType::Creepage, None, None, layer)
}

fn edge_shape(shape: ShapeType) -> EdaShape {
    let mut edge = EdaShape::new(shape);
    edge.stroke.width = mm_to_iu(DEFAULT_LINE_WIDTH_MM);
    edge
}

fn push_edge(edges: &mut Vec<BoardEdge>, shape: &EdaShape, item: ItemId, max_error: i32) {
    if !shape.is_ellipse() {
        edges.push(BoardEdge { shape: shape.clone(), item: Some(item) });
        return;
    }
    let mut points = shape.ellipse_points(max_error);
    if shape.shape == ShapeType::Ellipse {
        points.extend(points.first().copied());
    }
    for pair in points.windows(2) {
        let mut segment = edge_shape(ShapeType::Segment);
        (segment.start, segment.end) = (pair[0], pair[1]);
        edges.push(BoardEdge { shape: segment, item: Some(item) });
    }
}

fn collect_board_edges(run: &DrcRun) -> Vec<BoardEdge> {
    let pcb = run.board.board;
    let mut edges = Vec::new();
    for (index, drawing) in (0..).zip(pcb.drawings.iter()) {
        if let Drawing::Shape(shape) = drawing {
            if shape.layer == EDGE_CUTS {
                push_edge(&mut edges, &shape.base, ItemId::Drawing(index), run.board.design.max_error);
            }
        }
    }
    for (f, footprint) in (0..).zip(pcb.footprints.iter()) {
        for (index, drawing) in (0..).zip(footprint.drawings.iter()) {
            if let Drawing::Shape(shape) = drawing {
                if shape.layer == EDGE_CUTS {
                    let item = ItemId::FpDrawing { footprint: f, drawing: index };
                    push_edge(&mut edges, &shape.base, item, run.board.design.max_error);
                }
            }
        }
    }
    for footprint in &pcb.footprints {
        for pad in &footprint.pads {
            if pad.attribute != PadAttrib::Npth {
                continue;
            }
            let hole = pad.effective_hole_shape();
            let seg = *hole.get_seg();
            let (pt_a, pt_b) = (seg.a, seg.b);
            let radius = hole.width() / 2;
            if pt_a == pt_b {
                let mut circle = edge_shape(ShapeType::Circle);
                circle.start = pt_a;
                circle.end = pt_a + V2::new(radius, 0);
                edges.push(BoardEdge { shape: circle, item: None });
                continue;
            }
            let axis = pt_b - pt_a;
            let perp = axis.perpendicular().resize(radius);
            for (start, end) in [(pt_a + perp, pt_b + perp), (pt_a - perp, pt_b - perp)] {
                let mut side = edge_shape(ShapeType::Segment);
                side.start = start;
                side.end = end;
                edges.push(BoardEdge { shape: side, item: None });
            }
            let mid_a = pt_a - axis.resize(radius);
            let mut arc_a = edge_shape(ShapeType::Arc);
            arc_a.set_arc_geometry(pt_a + perp, mid_a, pt_a - perp);
            edges.push(BoardEdge { shape: arc_a, item: None });
            let mid_b = pt_b + axis.resize(radius);
            let mut arc_b = edge_shape(ShapeType::Arc);
            arc_b.set_arc_geometry(pt_b - perp, mid_b, pt_b + perp);
            edges.push(BoardEdge { shape: arc_b, item: None });
        }
    }
    edges
}

fn board_outline_without_npth(run: &DrcRun) -> (bool, ShapePolySet) {
    let pcb = run.board.board;
    let mut outline = ShapePolySet::new();
    let success = build_board_polygon_outlines(pcb, &mut outline, false);
    for footprint in &pcb.footprints {
        for pad in &footprint.pads {
            if pad.attribute != PadAttrib::Npth {
                continue;
            }
            let mut hole = ShapePolySet::new();
            transform_hole_to_polygon(pad, &mut hole, 0, run.board.design.max_error, ErrorLoc::Inside);
            if hole.outline_count() > 0 {
                outline.boolean_subtract(&hole);
            }
        }
    }
    outline.simplify();
    (success, outline)
}

fn net_bbox(run: &DrcRun, net: i32) -> Box2I {
    const NET_ITEM_TYPES: [i32; 6] = [PCB_TRACE_T, PCB_ARC_T, PCB_VIA_T, PCB_ZONE_T, PCB_PAD_T, PCB_SHAPE_T];
    let mut bbox = Box2I::default();
    for item in run.board.connectivity.net_items(net, &NET_ITEM_TYPES) {
        bbox.merge(&run.board.bounding_box(item_of(item)));
    }
    bbox
}

struct PairPath {
    owners: Option<(Owner, Owner)>,
    items: [Option<ItemId>; 2],
    distance: f64,
    position: V2,
}

fn shortest_pair_path(graph: &mut CreepageGraph, target: f64, net_code_a: i32, net_code_b: i32, layer: PcbLayerId) -> Option<PairPath> {
    graph.set_target(target);
    let net_a = graph.add_net_elements(net_code_a, layer);
    let net_b = graph.add_net_elements(net_code_b, layer);
    graph.generate_paths(target, layer);

    let temp_nodes: Vec<usize> = (0..graph.nodes.len())
        .filter(|&n| {
            let node = &graph.nodes[n];
            node.parent.is_some_and(|shape| !graph.shape_collection[shape].geom.is_conductive())
                && !node.connect_directly
                && node.ty == NodeType::Point
        })
        .collect();
    for i in 0..temp_nodes.len() {
        for j in i + 1..temp_nodes.len() {
            let (n1, n2) = (temp_nodes[i], temp_nodes[j]);
            if graph.nodes[n1].parent == graph.nodes[n2].parent {
                graph.connect_children(n1, n2);
            }
        }
    }

    let (distance, shortest_path) = graph.solve(net_a, net_b);
    if shortest_path.len() < 4 {
        return None;
    }
    let gc1 = graph.connections[shortest_path[1]];
    let gc2 = graph.connections[shortest_path[shortest_path.len() - 2]];
    let owner_of = |node: usize| graph.nodes[node].parent.map(|shape| graph.shape_collection[shape].parent);
    let (owner1, owner2) = (owner_of(gc1.n1), owner_of(gc2.n2));
    let item_of_owner = |owner: Option<Owner>| match owner? {
        Owner::Item(item) => Some(item),
        Owner::Edge(index) => graph.board_edge[index].item,
    };
    Some(PairPath {
        owners: owner1.zip(owner2),
        items: [item_of_owner(owner1), item_of_owner(owner2)],
        distance,
        position: gc1.path.a2.to_v2(),
    })
}

fn report_pair(run: &mut DrcRun, path: PairPath, net_constraint: Option<&Constraint>, layer: PcbLayerId, reported_pairs: &mut BTreeSet<(Owner, Owner)>) {
    let PairPath { owners, items, distance, position } = path;
    let constraint = match (net_constraint, items) {
        (Some(constraint), _) => constraint.clone(),
        (None, [Some(item1), Some(item2)]) => run.engine.eval_rules(run.board, DrcConstraintType::Creepage, Some(item1), Some(item2), layer),
        (None, _) => placeholder_constraint(run, layer),
    };
    let creepage_value = f64::from(constraint.value.min());
    if creepage_value <= 0.0 || distance - creepage_value >= 0.0 {
        return;
    }

    let mut reported = Vec::new();
    if let Some(owners) = owners {
        if !reported_pairs.insert(owners) {
            return;
        }
        reported.extend(items.into_iter().flatten());
    }
    let detail = run.format_msg("(%s creepage %s; actual %s)", &constraint.name(run.engine), creepage_value, distance);
    let mut violation = run.item(DrcCode::Creepage, &reported, position, layer);
    violation.set_error_detail(&detail);
    violation.rule = run.violating_rule(&constraint);
    run.report_violation(violation);
}

fn test_creepage(run: &mut DrcRun) {
    let net_codes: Vec<i32> = (0..run.board.board.nets.len() as i32).collect();
    let max_constraint =
        run.engine.query_worst_constraint(DrcConstraintType::Creepage, false).map_or(0.0, |worst| f64::from(worst.value.min()));
    if max_constraint <= 0.0 {
        return;
    }
    let has_conditional = run.engine.has_conditional_constraint(DrcConstraintType::Creepage);
    let (has_valid_outline, outline) = board_outline_without_npth(run);
    let board = run.board;
    let mut graph = CreepageGraph::new(board);
    graph.board_outline = has_valid_outline.then_some(outline);
    graph.board_edge = collect_board_edges(run);
    graph.transform_edge_to_creep_shapes();
    graph.remove_duplicated_shapes();
    graph.transform_creep_shapes_to_nodes();
    graph.generate_paths(max_constraint, EDGE_CUTS);

    let be_node_size = graph.nodes.len();
    let be_connections_size = graph.connections.len();
    let be_shape_size = graph.shape_collection.len();
    let net_bboxes: Vec<Box2I> = net_codes.iter().map(|&net| net_bbox(run, net)).collect();
    let layers = board.board.enabled_layers.cu_stack();
    let targets: Vec<(Option<Constraint>, f64)> = layers
        .iter()
        .map(|&layer| {
            let constraint = (!has_conditional).then(|| placeholder_constraint(run, layer));
            let target = constraint.as_ref().map_or(max_constraint, |constraint| f64::from(constraint.value.min()));
            (constraint, target)
        })
        .collect();
    let mut pairs = Vec::new();
    for i in 0..net_codes.len() {
        for j in i + 1..net_codes.len() {
            let distance = net_bboxes[i].distance_box(&net_bboxes[j]) as f64;
            pairs.extend((0..layers.len()).filter(|&k| targets[k].1 > 0.0 && distance <= targets[k].1).map(|k| (net_codes[i], net_codes[j], k)));
        }
    }
    let progress = run.progress;
    let done = AtomicUsize::new(0);
    let paths: Vec<(PairPath, usize)> = pairs
        .par_iter()
        .map_init(
            || graph.clone(),
            |graph, &(net_a, net_b, k)| {
                if let Some(progress) = progress {
                    progress.set_current_progress(done.fetch_add(1, Ordering::Relaxed) as f64 / pairs.len() as f64);
                    if !progress.keep_refreshing() {
                        return None;
                    }
                }
                let path = shortest_pair_path(graph, targets[k].1, net_a, net_b, layers[k]);
                graph.truncate(be_node_size, be_connections_size, be_shape_size);
                path.map(|path| (path, k))
            },
        )
        .flatten()
        .collect();
    run.report_progress(pairs.len(), pairs.len());
    let mut reported_pairs = BTreeSet::new();
    for (path, k) in paths {
        report_pair(run, path, targets[k].0.as_ref(), layers[k], &mut reported_pairs);
    }
}
