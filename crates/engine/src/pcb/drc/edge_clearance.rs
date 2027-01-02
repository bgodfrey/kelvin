// Port of KiCad 10.0.8 pcbnew/drc/drc_test_provider_edge_clearance.cpp.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use rayon::prelude::*;

use crate::geom::box2::Box2I;
use crate::geom::rtree::RTree;
use crate::geom::shape::{Shape, ShapeRef};
use crate::geom::shape_compound::ShapeCompound;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::vector2d::V2;
use crate::kiid::Kiid;
use crate::libeval::drc_rule::{DrcConstraintType, Severity};
use crate::properties::ItemRef;

use super::super::board_outline::board_polygon_outlines;
use super::super::expr::item::ItemId;
use super::super::expr::ExprBoard;
use super::super::item::{
    PCB_ARC_T, PCB_BARCODE_T, PCB_DIMENSION_T, PCB_FIELD_T, PCB_PAD_T, PCB_SHAPE_T, PCB_TABLECELL_T, PCB_TABLE_T, PCB_TARGET_T,
    PCB_TEXTBOX_T, PCB_TEXT_T, PCB_TRACE_T, PCB_VIA_T, PCB_ZONE_T,
};
use super::super::layer::{Lset, PcbLayerId, B_SILKS, EDGE_CUTS, F_SILKS, MARGIN, UNDEFINED_LAYER};
use super::super::pad::{PadAttrib, PadProp};
use super::super::shape::{EdaShape, ShapeType};
use super::super::trigo::calc_arc_center;
use super::super::board::Board;
use super::code::DrcCode;
use super::describe::item_position;
use super::engine::{Constraint, DrcEngine};
use super::item_props::{has_hole, is_on_copper_layer, pad_of, zone_of};
use super::phase::phase;
use super::provider::DrcRun;

pub const ALL_BASIC_ITEMS: [i32; 14] = [
    PCB_TRACE_T,
    PCB_VIA_T,
    PCB_ARC_T,
    PCB_SHAPE_T,
    PCB_TEXT_T,
    PCB_TEXTBOX_T,
    PCB_TABLE_T,
    PCB_TABLECELL_T,
    PCB_TARGET_T,
    PCB_BARCODE_T,
    PCB_DIMENSION_T,
    PCB_ZONE_T,
    PCB_FIELD_T,
    PCB_PAD_T,
];

const CLEARANCE_FORMAT: &str = "(%s clearance %s; actual %s)";

const REACH_MARGIN: i32 = 10_000;
const HALF_INT_MAX: i64 = i32::MAX as i64 / 2;

#[derive(Clone, Copy, PartialEq, Eq)]
enum SilkDisposition {
    Unknown,
    OnBoard,
    OffBoard,
    CrossesEdge,
}

pub(crate) struct Edge {
    pub(crate) source: ItemId,
    pub(crate) shape: Shape,
    parts: Vec<(Shape, PcbLayerId)>,
}

struct EdgeTree {
    edges: Vec<Edge>,
    entries: Vec<(usize, Shape)>,
    trees: HashMap<PcbLayerId, RTree<u32, i32>>,
}

fn collide_item(item_shape: ShapeRef, edge: ShapeRef, clearance: i32, actual: Option<&mut i32>, location: Option<&mut V2>) -> bool {
    match item_shape {
        ShapeRef::PolySet(fill) if !matches!(edge, ShapeRef::Segment(_) | ShapeRef::Circle(_)) && fill.is_triangulation_up_to_date() => {
            collide_fill_triangles(fill, edge, clearance, actual, location)
        }
        _ => item_shape.collide(&edge, clearance, actual, location),
    }
}

fn collide_fill_triangles(fill: &ShapePolySet, edge: ShapeRef, clearance: i32, actual: Option<&mut i32>, location: Option<&mut V2>) -> bool {
    let mut reach = edge.bbox(0);
    let mut extent = reach;
    extent.merge(&ShapeRef::PolySet(fill).bbox(0));
    let may_wrap = i64::from(extent.right()) - i64::from(extent.left()) > HALF_INT_MAX || i64::from(extent.bottom()) - i64::from(extent.top()) > HALF_INT_MAX;
    reach.inflate_by(clearance.max(0) + REACH_MARGIN);
    let wants_nearest = actual.is_some() || location.is_some();
    let mut best_actual = i32::MAX;
    let mut best_location = V2::ZERO;
    for index in 0..fill.triangulated_poly_count() as i32 {
        for tri in fill.triangulated_polygon(index).tri_refs() {
            if !may_wrap && !reach.intersects(&tri.bbox(0)) {
                continue;
            }
            let tri = ShapeRef::Tri(tri);
            if wants_nearest {
                let mut tri_actual = 0;
                let mut tri_location = V2::ZERO;
                if edge.collide(&tri, clearance, Some(&mut tri_actual), Some(&mut tri_location)) && tri_actual < best_actual {
                    best_actual = tri_actual;
                    best_location = tri_location;
                }
            } else if edge.collide(&tri, clearance, None, None) {
                return true;
            }
        }
    }
    if best_actual == i32::MAX {
        return false;
    }
    if let Some(a) = actual {
        *a = 0.max(best_actual);
    }
    if let Some(l) = location {
        *l = best_location;
    }
    true
}

fn subshapes(shape: &Shape) -> Vec<Shape> {
    match shape {
        Shape::Compound(compound) => compound.shapes().to_vec(),
        Shape::Null => Vec::new(),
        whole => vec![whole.clone()],
    }
}

impl EdgeTree {
    fn insert(&mut self, edge: usize, shape: Shape, layer: PcbLayerId, clearance: i32) {
        let mut bbox = shape.as_ref().bbox(0);
        bbox.inflate_by(clearance);
        self.entries.push((edge, shape));
        let index = (self.entries.len() - 1) as u32;
        self.trees.entry(layer).or_default().insert([bbox.x(), bbox.y()], [bbox.right(), bbox.bottom()], index);
    }

    fn reaches(&self, bbox: &Box2I, layer: PcbLayerId, clearance: i32) -> bool {
        let Some(tree) = self.trees.get(&layer) else { return false };
        let mut bbox = *bbox;
        bbox.inflate_by(clearance);
        let mut found = false;
        tree.search([bbox.x(), bbox.y()], [bbox.right(), bbox.bottom()], |_| {
            found = true;
            false
        });
        found
    }

    fn query_colliding(&self, bbox: &Box2I, ref_shape: ShapeRef, layer: PcbLayerId, clearance: i32, mut visitor: impl FnMut(usize) -> bool) {
        let Some(tree) = self.trees.get(&layer) else { return };
        let mut bbox = *bbox;
        bbox.inflate_by(clearance);
        let mut colliding: HashSet<usize> = HashSet::new();
        tree.search([bbox.x(), bbox.y()], [bbox.right(), bbox.bottom()], |index| {
            let (edge, shape) = &self.entries[index as usize];
            if colliding.contains(edge) {
                return true;
            }
            if collide_item(ref_shape, shape.as_ref(), clearance, None, None) {
                colliding.insert(*edge);
                return visitor(*edge);
            }
            true
        });
    }

    fn objects_at(&self, point: V2, layer: PcbLayerId, clearance: i32) -> Vec<usize> {
        let mut found = Vec::new();
        if let Some(tree) = self.trees.get(&layer) {
            tree.search([point.x - clearance, point.y - clearance], [point.x + clearance, point.y + clearance], |index| {
                let edge = self.entries[index as usize].0;
                if !found.contains(&edge) {
                    found.push(edge);
                }
                true
            });
        }
        found
    }
}

fn shape_get_center(shape: &EdaShape, bbox: &Box2I) -> V2 {
    match shape.shape {
        ShapeType::Arc => shape.arc_center,
        ShapeType::Circle => shape.start,
        ShapeType::Segment => (shape.start + shape.end) / 2.0,
        _ => bbox.centre(),
    }
}

struct EdgeClearance<'r, 'a> {
    run: &'r mut DrcRun<'a>,
    tree: &'r EdgeTree,
    castellated_pads: &'r [ItemId],
    largest_edge_clearance: i32,
    epsilon: i32,
    silk_disposition: HashMap<ItemId, SilkDisposition>,
    emitted_edge_reports: HashSet<(Kiid, Kiid, V2)>,
}

impl EdgeClearance<'_, '_> {
    fn item_center(&self, item: ItemId) -> V2 {
        let board = self.run.board;
        match item.view(board.board) {
            ItemRef::Pad(pad) => pad.pos,
            ItemRef::PcbShape(shape) => shape_get_center(&shape.base, &board.bounding_box(item)),
            ItemRef::Track(track) if track.mid.is_some() => calc_arc_center(track.start, track.mid.expect("an arc"), track.end),
            ItemRef::Barcode(barcode) => barcode.pos,
            _ => board.bounding_box(item).centre(),
        }
    }

    fn test_against_edge(
        &mut self,
        item: ItemId,
        item_shape: ShapeRef,
        shape_layer: PcbLayerId,
        edge: usize,
        ty: DrcConstraintType,
        code: DrcCode,
    ) -> bool {
        let board = self.run.board;
        let pcb = board.board;
        let source = self.tree.edges[edge].source;
        let (constraint, shape) = edge_constraint(self.run.engine, board, &self.tree.edges[edge], item, ty);
        let min_clearance = constraint.value.min();
        let is_track = matches!(item.kicad_type(pcb), PCB_TRACE_T | PCB_ARC_T);
        if constraint.severity(self.run.engine) != Severity::Ignore && min_clearance >= 0 {
            let mut actual = 0;
            let mut pos = V2::ZERO;
            if collide_item(item_shape, shape.as_ref(), (min_clearance - self.epsilon).max(0), Some(&mut actual), Some(&mut pos)) {
                if is_track {
                    for &pad in self.castellated_pads {
                        if let Some(hole) = board.effective_hole_shape(pad) {
                            if ShapeRef::Segment(&hole).collide_point(pos, 0, None, None) {
                                return true;
                            }
                        }
                    }
                }
                let report_all = self.run.options.report_all_track_errors;
                if !self.emitted_edge_reports.insert((item.uuid(pcb), source.uuid(pcb), pos)) {
                    return is_track && report_all;
                }
                let mut violation = self.run.item(code, &[source, item], pos, shape_layer);
                if min_clearance > 0 {
                    let detail =
                        self.run.format_msg(CLEARANCE_FORMAT, &constraint.name(self.run.engine), f64::from(min_clearance), f64::from(actual));
                    violation.set_error_detail(&detail);
                }
                violation.rule = self.run.violating_rule(&constraint);
                let edge_shape = if source.kicad_type(pcb) == PCB_PAD_T { board.effective_shape(source, shape_layer) } else { shape };
                let item_effective = board.effective_shape(item, shape_layer);
                violation.path = DrcRun::two_shape_path(pos, edge_shape.as_ref(), item_effective.as_ref(), actual);
                self.run.report_violation(violation);
                if code == DrcCode::SilkEdgeClearance {
                    self.silk_disposition.insert(item, SilkDisposition::CrossesEdge);
                }
                return is_track && report_all;
            }
        }
        true
    }

    fn resolve_silk_disposition(&mut self, item: ItemId, item_shape: ShapeRef, outline: &ShapePolySet) {
        let mut disposition = SilkDisposition::Unknown;
        let contains = |p: V2| outline.contains(p, -1, 0, false);
        match item_shape {
            ShapeRef::Compound(compound) => {
                for elem in compound.shapes() {
                    let elem_disposition =
                        if contains(elem.as_ref().centre()) { SilkDisposition::OnBoard } else { SilkDisposition::OffBoard };
                    if disposition == SilkDisposition::Unknown {
                        disposition = elem_disposition;
                    } else if disposition != elem_disposition {
                        disposition = SilkDisposition::CrossesEdge;
                        break;
                    }
                }
            }
            shape => {
                disposition = if contains(shape.centre()) { SilkDisposition::OnBoard } else { SilkDisposition::OffBoard };
            }
        }
        self.silk_disposition.insert(item, disposition);
        if disposition != SilkDisposition::CrossesEdge {
            return;
        }
        let item_pos = self.item_center(item);
        let squared = |p: V2| {
            let d = p - item_pos;
            i64::from(d.x) * i64::from(d.x) + i64::from(d.y) * i64::from(d.y)
        };
        let mut nearest_edge_pt = outline.coutline(0).nearest_point(item_pos, false);
        for outline_idx in 1..outline.outline_count() {
            let other_edge_pt = outline.coutline(outline_idx).nearest_point(item_pos, false);
            if squared(other_edge_pt) < squared(nearest_edge_pt) {
                nearest_edge_pt = other_edge_pt;
            }
        }
        let epsilon = self.epsilon;
        let pcb = self.run.board.board;
        let mut hit = self.tree.objects_at(nearest_edge_pt, EDGE_CUTS, epsilon).into_iter().filter(|&edge| self.edge_hit_test(edge, nearest_edge_pt, epsilon));
        let nearest_edge = if pcb.kicad11.is_some() || crate::backplane::compatible() { hit.min_by_key(|&edge| self.tree.edges[edge].source.uuid(pcb)) } else { hit.next() };
        let Some(edge) = nearest_edge else { return };
        let board = self.run.board;
        let source = self.tree.edges[edge].source;
        let constraint = self.run.engine.eval_rules(board, DrcConstraintType::SilkClearance, Some(source), Some(item), UNDEFINED_LAYER);
        let min_clearance = constraint.value.min();
        if constraint.severity(self.run.engine) != Severity::Ignore && min_clearance >= 0 {
            let layer = item.layer(board.board);
            let mut violation = self.run.item(DrcCode::SilkEdgeClearance, &[source, item], nearest_edge_pt, layer);
            if min_clearance > 0 {
                let detail = self.run.format_msg(CLEARANCE_FORMAT, &constraint.name(self.run.engine), f64::from(min_clearance), 0.0);
                violation.set_error_detail(&detail);
            }
            violation.rule = self.run.violating_rule(&constraint);
            violation.path = Some((nearest_edge_pt, nearest_edge_pt));
            self.run.report_violation(violation);
        }
    }

    fn edge_hit_test(&self, edge: usize, point: V2, accuracy: i32) -> bool {
        let source = self.tree.edges[edge].source;
        let shape = if source.kicad_type(self.run.board.board) == PCB_PAD_T {
            self.run.board.effective_shape(source, UNDEFINED_LAYER)
        } else {
            self.tree.edges[edge].shape.clone()
        };
        shape.as_ref().collide_point(point, accuracy, None, None)
    }
}

fn edge_copies(shape: &EdaShape, on_edge_cuts: bool, max_error: i32) -> Vec<EdaShape> {
    let mut stroke = shape.stroke.clone();
    if on_edge_cuts {
        stroke.width = 0;
    }
    let solid = shape.is_solid_fill();
    let copy = |kind: ShapeType| {
        let mut copy = shape.clone();
        copy.shape = kind;
        copy.stroke = stroke.clone();
        copy
    };
    let mut copies = Vec::new();
    if shape.shape == ShapeType::Rectangle && !solid {
        if shape.corner_radius > 0 {
            for subshape in shape.make_effective_shapes(true, false, max_error) {
                match subshape {
                    Shape::Segment(segment) => {
                        let mut edge = copy(ShapeType::Segment);
                        edge.start = segment.get_start();
                        edge.end = segment.get_end();
                        copies.push(edge);
                    }
                    Shape::Arc(arc) => {
                        let mut edge = copy(ShapeType::Arc);
                        edge.set_arc_geometry(arc.p0(), arc.arc_mid(), arc.p1());
                        copies.push(edge);
                    }
                    _ => {}
                }
            }
        } else {
            let mut edge = copy(ShapeType::Segment);
            edge.end.x = shape.start.x;
            copies.push(edge);
            let mut edge = copy(ShapeType::Segment);
            edge.end.y = shape.start.y;
            copies.push(edge);
            let mut edge = copy(ShapeType::Segment);
            edge.start.x = shape.end.x;
            copies.push(edge);
            let mut edge = copy(ShapeType::Segment);
            edge.start.y = shape.end.y;
            copies.push(edge);
        }
    } else if shape.shape == ShapeType::Poly && !solid {
        if let Some(polygon) = shape.poly.first().and_then(|polygon| polygon.first()) {
            let chain = super::super::shape_geom::geom_chain(polygon);
            for ii in 0..chain.segment_count() {
                let seg = chain.csegment(ii);
                let mut edge = copy(ShapeType::Segment);
                edge.start = seg.a;
                edge.end = seg.b;
                copies.push(edge);
            }
        }
    } else {
        let mut edge = shape.clone();
        edge.stroke = stroke;
        copies.push(edge);
    }
    copies
}

pub(crate) fn collect_edges(board: &ExprBoard, max_error: i32) -> Vec<Edge> {
    let pcb = board.board;
    let mut edges = Vec::new();
    let mut sources = Vec::new();
    super::provider::for_each_geometry_item(board, &[PCB_SHAPE_T], Lset::of(&[EDGE_CUTS, MARGIN]), &mut |item| {
        sources.push(item);
        true
    });
    for item in sources {
        let ItemRef::PcbShape(shape) = item.view(pcb) else { continue };
        for copy in edge_copies(&shape.base, item.is_on_layer(pcb, EDGE_CUTS), max_error) {
            let effective = Shape::Compound(ShapeCompound::from_shapes(copy.make_effective_shapes(false, false, max_error)));
            let mut parts = Vec::new();
            for layer in [EDGE_CUTS, MARGIN] {
                if item.is_on_layer(pcb, layer) {
                    parts.extend(subshapes(&effective).into_iter().map(|subshape| (subshape, layer)));
                }
            }
            edges.push(Edge { source: item, shape: effective, parts });
        }
    }
    for (f, fp) in (0..).zip(pcb.footprints.iter()) {
        for (p, pad) in (0..).zip(fp.pads.iter()) {
            let item = ItemId::Pad { footprint: f, pad: p };
            if pcb.kicad11.is_none() && !crate::backplane::compatible() && pad.attribute == PadAttrib::Npth && has_hole(pcb, item) && pad.padstack.drill.size.x != pad.padstack.drill.size.y {
                let mut parts: Vec<(Shape, PcbLayerId)> = subshapes(&board.effective_shape(item, EDGE_CUTS)).into_iter().map(|subshape| (subshape, EDGE_CUTS)).collect();
                if let Some(hole) = board.effective_hole_shape(item) {
                    parts.push((Shape::Segment(hole), EDGE_CUTS));
                }
                edges.push(Edge { source: item, shape: Shape::Null, parts });
            }
        }
    }
    edges
}

pub(crate) fn edge_shape(board: &ExprBoard, edge: &Edge) -> Shape {
    if edge.source.kicad_type(board.board) == PCB_PAD_T {
        return board.effective_hole_shape(edge.source).map_or(Shape::Null, Shape::Segment);
    }
    edge.shape.clone()
}

pub(crate) fn edge_constraint(engine: &DrcEngine, board: &ExprBoard, edge: &Edge, item: ItemId, ty: DrcConstraintType) -> (Constraint, Shape) {
    let shape = edge_shape(board, edge);
    let constraint = if edge.source.kicad_type(board.board) == PCB_PAD_T {
        engine.eval_rules(board, ty, Some(edge.source), Some(item), UNDEFINED_LAYER)
    } else {
        engine.eval_thin_edge_rules(board, ty, edge.source, item, Arc::new(shape.clone()))
    };
    (constraint, shape)
}

pub(crate) fn edge_constraint_of_candidate(engine: &DrcEngine, board: &ExprBoard, edge: &Edge, item: ItemId, ty: DrcConstraintType, candidate: Shape) -> Constraint {
    let mut replaced = vec![(item, Arc::new(candidate))];
    if edge.source.kicad_type(board.board) != PCB_PAD_T {
        replaced.push((edge.source, Arc::new(edge_shape(board, edge))));
    }
    engine.eval_replaced_shape_rules(board, ty, edge.source, item, replaced)
}

pub fn run(run: &mut DrcRun) -> bool {
    let test_outside = crate::backplane::compatible() && !run.is_error_limit_exceeded(DrcCode::CopperOutsideBoard);
    if !test_outside && run.is_error_limit_exceeded(DrcCode::EdgeClearance) && run.is_error_limit_exceeded(DrcCode::SilkEdgeClearance) {
        return true;
    }
    let board = run.board;
    let pcb = board.board;
    let max_error = board.design.max_error;
    let largest_edge_clearance =
        run.engine.query_worst_constraint(DrcConstraintType::EdgeClearance, false).map_or(0, |worst| worst.value.min());
    let building = phase("edge: tree");
    let mut tree = EdgeTree { edges: Vec::new(), entries: Vec::new(), trees: HashMap::new() };
    for edge in collect_edges(board, max_error) {
        let index = tree.edges.len();
        let parts = edge.parts.clone();
        tree.edges.push(edge);
        for (shape, layer) in parts {
            tree.insert(index, shape, layer, largest_edge_clearance);
        }
    }
    if pcb.kicad11.is_some() {
        for layer in tree.trees.values_mut() {
            layer.pack_by_index();
        }
    }
    let castellated_pads: Vec<ItemId> = pcb
        .footprints
        .iter()
        .enumerate()
        .flat_map(|(f, fp)| fp.pads.iter().enumerate().map(move |(p, pad)| (ItemId::Pad { footprint: f as u32, pad: p as u32 }, pad)))
        .filter(|(_, pad)| pad.property == PadProp::Castellated)
        .map(|(item, _)| item)
        .collect();
    drop(building);
    let outlining = phase("edge: outline");
    let (has_outline, mut outline) = board_polygon_outlines(pcb, false);
    if has_outline {
        outline.fracture(false);
    }
    drop(outlining);
    let _items = phase("edge: items");
    let epsilon = board.drc_epsilon();
    let mut items = Vec::new();
    run.for_each_geometry_item(&ALL_BASIC_ITEMS, Lset(u128::MAX), |item| {
        items.push(item);
        true
    });
    let count = items.len();
    let mut uuid_counts: HashMap<Kiid, usize> = HashMap::new();
    for item in &items {
        *uuid_counts.entry(item.uuid(pcb)).or_default() += 1;
    }
    let shared_reports = Mutex::new(HashSet::new());
    let engine = run.engine;
    let units: Vec<(usize, ItemId)> = items.into_par_iter().enumerate().filter(|&(_, item)| uuid_counts[&item.uuid(pcb)] > 1 || engine.examines_near(|| board.bounding_box(item))).collect();
    run.for_each_unit(&units, |run, &(done, item)| {
        let shared_uuid = uuid_counts[&item.uuid(pcb)] > 1;
        if shared_uuid && run.is_speculative() {
            run.require_ordered_run();
            return;
        }
        if !shared_uuid && !run.engine.examines_near(|| run.board.bounding_box(item)) {
            return;
        }
        let mut test = EdgeClearance {
            run,
            tree: &tree,
            castellated_pads: &castellated_pads,
            largest_edge_clearance,
            epsilon,
            silk_disposition: HashMap::new(),
            emitted_edge_reports: HashSet::new(),
        };
        if shared_uuid {
            test.emitted_edge_reports = std::mem::take(&mut *shared_reports.lock().expect("the lock is not poisoned"));
        }
        test_item(&mut test, item, done, count, &outline);
        if shared_uuid {
            *shared_reports.lock().expect("the lock is not poisoned") = test.emitted_edge_reports;
        }
    });
    if test_outside && has_outline && !run.cancelled {
        super::copper_outside_board::test(run, &units, outline);
    } else if pcb.kicad11.is_some() && has_outline {
        test_copper_outside_board(run, &units, &outline);
    }
    !run.cancelled
}

fn test_copper_outside_board(run: &mut DrcRun, units: &[(usize, ItemId)], outline: &ShapePolySet) {
    let board = run.board;
    let pcb = board.board;
    let outline = ShapeRef::PolySet(outline);
    for &(_, item) in units {
        if run.is_error_limit_exceeded(DrcCode::CopperOutsideBoard) {
            return;
        }
        if zone_of(pcb, item).is_some() || !is_on_copper_layer(pcb, item) || run.is_invisible_text(item) {
            continue;
        }
        if pad_of(pcb, item).is_some_and(|(_, pad)| pad.property == PadProp::Castellated || pad.attribute == PadAttrib::Conn) {
            continue;
        }
        let layers = copper_test_layers(pcb, item);
        if layers.iter().any(|&layer| outline.collide(&board.effective_shape(item, layer).as_ref(), 0, None, None)) {
            continue;
        }
        let layer = if layers[0] == UNDEFINED_LAYER { item.layer(pcb) } else { layers[0] };
        let violation = run.item(DrcCode::CopperOutsideBoard, &[item], item_position(board, item), layer);
        run.report_violation(violation);
    }
}

fn copper_test_layers(pcb: &Board, item: ItemId) -> Vec<PcbLayerId> {
    match item.view(pcb) {
        ItemRef::Pad(pad) => pad.padstack.unique_layers(),
        ItemRef::Via(via) => via.padstack.unique_layers(),
        ItemRef::Zone(zone) => zone.layers.seq().collect(),
        _ => vec![UNDEFINED_LAYER],
    }
}

fn test_item(test: &mut EdgeClearance, item: ItemId, done: usize, count: usize, outline: &ShapePolySet) {
    let board = test.run.board;
    let pcb = board.board;
    let test_copper = !test.run.is_error_limit_exceeded(DrcCode::EdgeClearance);
    let test_silk = !test.run.is_error_limit_exceeded(DrcCode::SilkEdgeClearance);
    if !test_copper && !test_silk {
        return;
    }
    if !test.run.report_progress_every(done, count, 200) {
        return;
    }
    if test.run.is_invisible_text(item) {
        return;
    }
    if zone_of(pcb, item).is_some_and(|zone| zone.is_rule_area) {
        return;
    }
    if let Some((_, pad)) = pad_of(pcb, item) {
        if pad.property == PadProp::Castellated || pad.attribute == PadAttrib::Conn {
            return;
        }
    }
    let layers_to_test = copper_test_layers(pcb, item);
    let on_silk = item.is_on_layer(pcb, F_SILKS) || item.is_on_layer(pcb, B_SILKS);
    let on_copper = is_on_copper_layer(pcb, item);
    let wants_copper = test_copper && on_copper;
    let wants_silk = test_silk && on_silk;
    if !wants_copper && !wants_silk {
        return;
    }
    let item_bbox = board.bounding_box(item);
    if !wants_silk && ![EDGE_CUTS, MARGIN].iter().any(|&layer| test.tree.reaches(&item_bbox, layer, test.largest_edge_clearance)) {
        return;
    }
    for shape_layer in layers_to_test {
        let fill = zone_of(pcb, item).filter(|zone| zone.fills.contains_key(&shape_layer)).map(|_| board.zone_fill(item, shape_layer));
        let owned_shape = if fill.is_some() { Shape::Null } else { board.effective_shape(item, shape_layer) };
        let item_shape = fill.as_deref().map_or(owned_shape.as_ref(), ShapeRef::PolySet);
        let clearance = test.largest_edge_clearance;
        for test_layer in [EDGE_CUTS, MARGIN] {
            for (wanted, ty, code) in [
                (wants_copper, DrcConstraintType::EdgeClearance, DrcCode::EdgeClearance),
                (wants_silk, DrcConstraintType::SilkClearance, DrcCode::SilkEdgeClearance),
            ] {
                if !wanted {
                    continue;
                }
                let mut hits = Vec::new();
                test.tree.query_colliding(&item_bbox, item_shape, test_layer, clearance, |edge| {
                    hits.push(edge);
                    true
                });
                for edge in hits {
                    if !test.test_against_edge(item, item_shape, shape_layer, edge, ty, code) {
                        break;
                    }
                }
            }
        }
        if wants_silk {
            let unknown = test.silk_disposition.get(&item).is_none_or(|&d| d == SilkDisposition::Unknown);
            if unknown && !outline.is_empty() {
                test.resolve_silk_disposition(item, item_shape, outline);
            }
        }
    }
}
