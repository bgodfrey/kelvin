// Port of KiCad 10.0.8 pcbnew/drc/drc_test_provider_creepage.cpp.

use std::collections::BTreeSet;

use crate::geom::box2::Box2I;
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_poly_set::ShapePolySet;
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

fn collect_board_edges(run: &DrcRun) -> Vec<BoardEdge> {
    let pcb = run.board.board;
    let mut edges = Vec::new();
    for (index, drawing) in (0..).zip(pcb.drawings.iter()) {
        if let Drawing::Shape(shape) = drawing {
            if shape.layer == EDGE_CUTS {
                edges.push(BoardEdge { shape: shape.base.clone(), item: Some(ItemId::Drawing(index)) });
            }
        }
    }
    for (f, footprint) in (0..).zip(pcb.footprints.iter()) {
        for (index, drawing) in (0..).zip(footprint.drawings.iter()) {
            if let Drawing::Shape(shape) = drawing {
                if shape.layer == EDGE_CUTS {
                    let item = ItemId::FpDrawing { footprint: f, drawing: index };
                    edges.push(BoardEdge { shape: shape.base.clone(), item: Some(item) });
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
                circle.end = pt_a + crate::geom::vector2d::V2::new(radius, 0);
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

struct PairTest<'t, 'g> {
    graph: &'t mut CreepageGraph<'g>,
    net_bboxes: &'t [Box2I],
    max_creepage: f64,
    has_conditional: bool,
    reported_pairs: &'t mut BTreeSet<(Owner, Owner)>,
}

fn test_pair(run: &mut DrcRun, t: &mut PairTest, net_code_a: i32, net_code_b: i32, layer: PcbLayerId) -> bool {
    let net_constraint = (!t.has_conditional).then(|| placeholder_constraint(run, layer));
    let target = match &net_constraint {
        Some(constraint) => f64::from(constraint.value.min()),
        None => t.max_creepage,
    };
    let graph = &mut *t.graph;
    graph.set_target(target);
    if target <= 0.0 {
        return false;
    }
    let (bbox_a, bbox_b) = (&t.net_bboxes[net_code_a as usize], &t.net_bboxes[net_code_b as usize]);
    if bbox_a.distance_box(bbox_b) as f64 > target {
        return false;
    }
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
        return true;
    }
    let gc1 = graph.connections[shortest_path[1]];
    let gc2 = graph.connections[shortest_path[shortest_path.len() - 2]];
    let owner_of = |node: usize| graph.nodes[node].parent.map(|shape| graph.shape_collection[shape].parent);
    let (owner1, owner2) = (owner_of(gc1.n1), owner_of(gc2.n2));
    let item_of_owner = |owner: Option<Owner>| match owner? {
        Owner::Item(item) => Some(item),
        Owner::Edge(index) => graph.board_edge[index].item,
    };
    let (item1, item2) = (item_of_owner(owner1), item_of_owner(owner2));

    let constraint = match (net_constraint, item1, item2) {
        (Some(constraint), _, _) => constraint,
        (None, Some(item1), Some(item2)) => run.engine.eval_rules(run.board, DrcConstraintType::Creepage, Some(item1), Some(item2), layer),
        (None, _, _) => placeholder_constraint(run, layer),
    };
    let creepage_value = f64::from(constraint.value.min());
    if creepage_value <= 0.0 || distance - creepage_value >= 0.0 {
        return true;
    }

    let mut items = Vec::new();
    if let (Some(owner1), Some(owner2)) = (owner1, owner2) {
        if !t.reported_pairs.insert((owner1, owner2)) {
            return true;
        }
        items.extend(item1.into_iter().chain(item2));
    }
    let detail = run.format_msg("(%s creepage %s; actual %s)", &constraint.name(run.engine), creepage_value, distance);
    let mut violation = run.item(DrcCode::Creepage, &items, gc1.path.a2.to_v2(), layer);
    violation.set_error_detail(&detail);
    violation.rule = run.violating_rule(&constraint);
    run.report_violation(violation);
    true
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
    let mut reported_pairs = BTreeSet::new();
    let mut test = PairTest {
        graph: &mut graph,
        net_bboxes: &net_bboxes,
        max_creepage: max_constraint,
        has_conditional,
        reported_pairs: &mut reported_pairs,
    };
    let mut prev_test_changed_graph = false;
    let mut current = 0;
    let total = net_codes.len() * net_codes.len().saturating_sub(1) / 2 * layers.len();
    for i in 0..net_codes.len() {
        for j in i + 1..net_codes.len() {
            for &layer in &layers {
                run.report_progress_every(current, total, 1);
                current += 1;
                if prev_test_changed_graph {
                    test.graph.truncate(be_node_size, be_connections_size, be_shape_size);
                }
                prev_test_changed_graph = test_pair(run, &mut test, net_codes[i], net_codes[j], layer);
            }
        }
    }
}
