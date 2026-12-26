// Port of KiCad 10.0.8 pcbnew/drc/drc_test_provider_physical_clearance.cpp.

use std::cell::RefCell;
use std::collections::HashMap;
use std::f64::consts::PI;

use crate::geom::geometry_utils::get_arc_to_segment_count;
use crate::geom::shape::{Shape, ShapeRef};
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_segment::ShapeSegment;
use crate::geom::vector2d::V2;
use crate::libeval::drc_rule::{DrcConstraintType, Severity};
use crate::properties::ItemRef;

use super::super::expr::item::ItemId;
use super::super::expr::ExprBoard;
use super::super::item::{
    PCB_ARC_T, PCB_BARCODE_T, PCB_DIMENSION_T, PCB_FIELD_T, PCB_FOOTPRINT_T, PCB_PAD_T, PCB_SHAPE_T, PCB_TABLECELL_T, PCB_TABLE_T,
    PCB_TEXTBOX_T, PCB_TEXT_T, PCB_TRACE_T, PCB_VIA_T, PCB_ZONE_T,
};
use super::super::layer::{
    Lset, PcbLayerId, B_ADHES, B_CRTYD, B_CU, B_MASK, B_PASTE, B_SILKS, EDGE_CUTS, F_ADHES, F_CRTYD, F_CU, F_MASK, F_PASTE, F_SILKS,
};
use super::super::shape::ShapeType;
use super::super::shape_geom::{geom_angle, geom_chain};
use super::super::trigo::{rotate_point, rotate_point_about, EdaAngle};
use super::code::DrcCode;
use super::engine::Constraint;
use super::geometry::flash_layer;
use super::item_props::{has_hole, pad_of, zone_of};
use super::provider::DrcRun;
use super::rtree::DrcRtree;

const ITEM_TYPES: [i32; 13] = [
    PCB_TRACE_T,
    PCB_ARC_T,
    PCB_VIA_T,
    PCB_FOOTPRINT_T,
    PCB_PAD_T,
    PCB_SHAPE_T,
    PCB_FIELD_T,
    PCB_TEXT_T,
    PCB_TEXTBOX_T,
    PCB_TABLE_T,
    PCB_TABLECELL_T,
    PCB_DIMENSION_T,
    PCB_BARCODE_T,
];

const CLEARANCE_FORMAT: &str = "(%s clearance %s; actual %s)";

const SLIVER_ANGLE_TOLERANCE: f64 = 20.0;

fn courtyards() -> Lset {
    Lset::of(&[F_CRTYD, B_CRTYD])
}

fn front_board_tech() -> Lset {
    Lset::of(&[F_SILKS, F_MASK, F_ADHES, F_PASTE])
}

fn back_board_tech() -> Lset {
    Lset::of(&[B_SILKS, B_MASK, B_ADHES, B_PASTE])
}

fn hole_layers(layers: Lset, board_copper: Lset) -> Lset {
    let mut layers = layers;
    if layers.contains(F_CU) {
        layers = layers.or(front_board_tech()).or(Lset::of(&[F_CRTYD]));
    }
    if layers.contains(B_CU) {
        layers = layers.or(back_board_tech()).or(Lset::of(&[B_CRTYD]));
    }
    if layers.contains(F_CU) && layers.contains(B_CU) {
        layers = layers.or(board_copper);
    }
    layers
}

fn cell_parent(item: ItemId) -> Option<ItemId> {
    match item {
        ItemId::TableCell { table, .. } => Some(ItemId::Drawing(table)),
        ItemId::FpTableCell { footprint, table, .. } => Some(ItemId::FpDrawing { footprint, drawing: table }),
        _ => None,
    }
}

fn pair_key(a: ItemId, b: ItemId) -> (ItemId, ItemId) {
    if a <= b { (a, b) } else { (b, a) }
}

fn angle_diff(a: f64, b: f64) -> f64 {
    let (a, b) = if a > b { (b, a) } else { (a, b) };
    let diff = b - a;
    if diff > PI { 2.0 * PI - diff } else { diff }
}

struct Physical<'r, 'a> {
    run: &'r mut DrcRun<'a>,
    board: &'a ExprBoard<'a>,
    epsilon: i32,
    board_copper: Lset,
}

impl Physical<'_, '_> {
    fn eval(&self, ty: DrcConstraintType, a: ItemId, b: Option<ItemId>, layer: PcbLayerId) -> Constraint {
        self.run.engine.eval_rules(self.board, ty, Some(a), b, layer)
    }

    fn ignored(&self, constraint: &Constraint) -> bool {
        constraint.severity(self.run.engine) == Severity::Ignore
    }

    fn report(&mut self, code: DrcCode, items: &[ItemId], pos: V2, layer: PcbLayerId, constraint: &Constraint, clearance: i32, actual: i32, path: Option<(V2, V2)>) {
        let detail = self.run.format_msg(CLEARANCE_FORMAT, &constraint.name(self.run.engine), f64::from(clearance), f64::from(actual));
        let mut violation = self.run.item(code, items, pos, layer);
        violation.set_error_detail(&detail);
        violation.rule = self.run.violating_rule(constraint);
        violation.path = path;
        self.run.report_violation(violation);
    }

    fn hole_shape(&self, item: ItemId, layer: PcbLayerId) -> Option<Option<ShapeSegment>> {
        let pcb = self.board.board;
        if item.kicad_type(pcb) == PCB_VIA_T {
            if !hole_layers(item.layer_set(pcb), self.board_copper).contains(layer) {
                return None;
            }
            return Some(self.board.effective_hole_shape(item));
        }
        Some(if has_hole(pcb, item) { self.board.effective_hole_shape(item) } else { None })
    }

    fn test_item_against_item(&mut self, item: ItemId, item_shape: &Shape, layer: PcbLayerId, other: ItemId) -> i32 {
        let board = self.board;
        let test_clearance = !self.run.is_error_limit_exceeded(DrcCode::Clearance);
        let test_holes = !self.run.is_error_limit_exceeded(DrcCode::HoleClearance);
        let mut constraint = Constraint::new(DrcConstraintType::Null);
        let mut clearance = 0;
        let mut violations = 0;
        let other_shape = board.effective_shape(other, layer);
        let (mut item, mut other) = (item, other);
        let (mut item_shape, mut other_shape) = (item_shape, &other_shape);
        if test_clearance {
            constraint = self.eval(DrcConstraintType::PhysicalClearance, item, Some(other), layer);
            clearance = constraint.value.min();
        }
        if !self.ignored(&constraint) && clearance > 0 {
            if item.uuid(board.board) > other.uuid(board.board) {
                std::mem::swap(&mut item, &mut other);
                std::mem::swap(&mut item_shape, &mut other_shape);
            }
            let mut actual = 0;
            let mut pos = V2::ZERO;
            if item_shape.as_ref().collide(&other_shape.as_ref(), clearance, Some(&mut actual), Some(&mut pos)) {
                let path = DrcRun::two_shape_path(pos, item_shape.as_ref(), other_shape.as_ref(), actual);
                self.report(DrcCode::Clearance, &[item, other], pos, layer, &constraint, clearance, actual, path);
                violations += 1;
            }
        }
        if test_holes {
            clearance = 0;
            let Some(item_hole) = self.hole_shape(item, layer) else { return violations };
            let Some(other_hole) = self.hole_shape(other, layer) else { return violations };
            if item_hole.is_some() || other_hole.is_some() {
                constraint = self.eval(DrcConstraintType::PhysicalHoleClearance, other, Some(item), layer);
                clearance = constraint.value.min();
            }
            if !self.ignored(&constraint) && clearance > 0 {
                let mut actual = 0;
                let mut pos = V2::ZERO;
                if let Some(hole) = &item_hole {
                    if ShapeRef::Segment(hole).collide(&other_shape.as_ref(), clearance, Some(&mut actual), Some(&mut pos)) {
                        let path = DrcRun::two_shape_path(pos, ShapeRef::Segment(hole), other_shape.as_ref(), actual);
                        self.report(DrcCode::HoleClearance, &[item, other], pos, layer, &constraint, clearance, actual, path);
                        violations += 1;
                    }
                }
                if let Some(hole) = &other_hole {
                    if ShapeRef::Segment(hole).collide(&item_shape.as_ref(), clearance, Some(&mut actual), Some(&mut pos)) {
                        let path = DrcRun::two_shape_path(pos, ShapeRef::Segment(hole), item_shape.as_ref(), actual);
                        self.report(DrcCode::HoleClearance, &[item, other], pos, layer, &constraint, clearance, actual, path);
                        violations += 1;
                    }
                }
            }
        }
        violations
    }

    fn test_item_against_zones(&mut self, item: ItemId, layer: PcbLayerId) {
        let board = self.board;
        let pcb = board.board;
        let zones = self.run.caches.zones.clone();
        for zone_item in zones {
            let zone = zone_of(pcb, zone_item).expect("a zone");
            if !zone.layers.contains(layer) {
                continue;
            }
            let item_bbox = board.bounding_box(item);
            let mut worst_case_bbox = item_bbox;
            worst_case_bbox.inflate_by(self.run.caches.max_clearance);
            if !worst_case_bbox.intersects(&self.run.caches.zone_bbox(zone_item)) {
                continue;
            }
            let test_clearance = !self.run.is_error_limit_exceeded(DrcCode::Clearance);
            let test_holes = !self.run.is_error_limit_exceeded(DrcCode::HoleClearance);
            if !test_clearance && !test_holes {
                return;
            }
            let zone_query = self.run.caches.copper_zone(board, zone_item);
            let collide = |shape: ShapeRef, clearance: i32| -> Option<(i32, V2)> {
                match &zone_query {
                    Some(query) if layer.is_copper() => query.query_colliding_actual(board, &item_bbox, shape, layer, clearance),
                    _ => {
                        let mut actual = 0;
                        let mut pos = V2::ZERO;
                        board.zone_outline(zone_item).collide_shape(shape, clearance, Some(&mut actual), Some(&mut pos)).then_some((actual, pos))
                    }
                }
            };
            let mut constraint = Constraint::new(DrcConstraintType::Null);
            let mut clearance = -1;
            if test_clearance {
                constraint = self.eval(DrcConstraintType::PhysicalClearance, item, Some(zone_item), layer);
                clearance = constraint.value.min();
            }
            if !self.ignored(&constraint) && clearance > 0 {
                let mut item_shape = board.effective_shape(item, layer);
                if let Some((_, pad)) = pad_of(pcb, item) {
                    if !flash_layer(board, item, layer) {
                        if pad.padstack.drill.size.x == 0 && pad.padstack.drill.size.y == 0 {
                            continue;
                        }
                        let hole = board.effective_hole_shape(item).expect("a pad hole");
                        item_shape = Shape::Segment(ShapeSegment::from_seg(*hole.get_seg(), hole.width()));
                    }
                }
                if let Some((actual, pos)) = collide(item_shape.as_ref(), clearance) {
                    let (first, second) = (board.effective_shape(item, layer), board.effective_shape(zone_item, layer));
                    let path = DrcRun::two_shape_path(pos, first.as_ref(), second.as_ref(), actual);
                    self.report(DrcCode::Clearance, &[item, zone_item], pos, layer, &constraint, clearance, actual, path);
                }
            }
            if test_holes {
                let hole = if item.kicad_type(pcb) == PCB_VIA_T {
                    if item.layer_set(pcb).contains(layer) { board.effective_hole_shape(item) } else { None }
                } else if has_hole(pcb, item) {
                    board.effective_hole_shape(item)
                } else {
                    None
                };
                if let Some(hole) = hole {
                    let constraint = self.eval(DrcConstraintType::PhysicalHoleClearance, item, Some(zone_item), layer);
                    let clearance = constraint.value.min();
                    if !self.ignored(&constraint) && clearance > 0 {
                        if let Some((actual, pos)) = collide(ShapeRef::Segment(&hole), clearance) {
                            let zone_shape = board.effective_shape(zone_item, layer);
                            let path = DrcRun::two_shape_path(pos, ShapeRef::Segment(&hole), zone_shape.as_ref(), actual);
                            self.report(DrcCode::HoleClearance, &[item, zone_item], pos, layer, &constraint, clearance, actual, path);
                        }
                    }
                }
            }
        }
    }

    fn test_shape_line_chain(&mut self, outline: &ShapeLineChain, line_width: i32, layer: PcbLayerId, parent: ItemId, constraint: &Constraint) {
        let angle_tolerance = (180.0 - SLIVER_ANGLE_TOLERANCE) * PI / 180.0;
        let epsilon = self.epsilon;
        let count = outline.segment_count();
        let clearance = constraint.value.min();
        if self.ignored(constraint) || clearance - epsilon <= 0 {
            return;
        }
        let min_length = (i64::from(epsilon) * 2) * (i64::from(epsilon) * 2);
        let seg_angle = |index: i32| {
            let seg = outline.csegment(index);
            geom_angle_of(seg.b - seg.a)
        };
        let mut angles: Vec<f64> = Vec::with_capacity(count as usize);
        for ii in 0..count {
            let seg = outline.csegment(ii);
            if seg.squared_length() > min_length {
                angles.push(seg_angle(ii));
            } else if ii > 0 {
                angles.push(*angles.last().expect("an earlier angle"));
            } else {
                for jj in 1..count {
                    let following = outline.csegment(jj);
                    if following.squared_length() > min_length || jj == count - 1 {
                        angles.push(seg_angle(jj));
                        break;
                    }
                }
            }
        }
        let mut collisions: Vec<(V2, i32)> = Vec::new();
        for ii in 0..count {
            let seg = outline.csegment(ii);
            let angle = angles[ii as usize];
            let mut first_candidate = ii + 1;
            let mut last_candidate = count - 1;
            while first_candidate < count {
                if angle_diff(angle, angles[first_candidate as usize]) < angle_tolerance {
                    first_candidate += 1;
                } else {
                    break;
                }
            }
            if outline.is_closed() {
                if ii > 0 {
                    last_candidate = ii - 1;
                }
                while last_candidate != first_candidate.min(count - 1) {
                    if angle_diff(angle, angles[last_candidate as usize]) < angle_tolerance {
                        last_candidate = if last_candidate == 0 { count - 1 } else { last_candidate - 1 };
                    } else {
                        break;
                    }
                }
            }
            if last_candidate < ii {
                last_candidate = count - 1;
            }
            for jj in first_candidate..=last_candidate {
                let candidate = outline.csegment(jj);
                let mut actual = 0;
                if seg.collide(&candidate, clearance + line_width - epsilon, Some(&mut actual)) {
                    let first_point = seg.nearest_point_seg(&candidate);
                    let second_point = candidate.nearest_point_seg(&seg);
                    let pos = (first_point + second_point) / 2.0;
                    if let Some(last) = collisions.last_mut() {
                        if i64::from((pos - last.0).euclidean_norm()) < i64::from(clearance) * 2 {
                            if actual < last.1 {
                                *last = (pos, actual);
                            }
                            continue;
                        }
                    }
                    collisions.push((pos, actual));
                }
            }
        }
        let pcb = self.board.board;
        for (mut pt, actual) in collisions {
            if let Some(footprint) = parent.parent_footprint() {
                let fp = &pcb.footprints[footprint];
                pt = rotate_point(pt, fp.orient);
                pt = pt + fp.pos;
            }
            let message = self.run.format_msg(
                "Internal clearance violation (%s clearance %s; actual %s)",
                &constraint.name(self.run.engine),
                f64::from(clearance),
                f64::from(actual),
            );
            let mut violation = self.run.item(DrcCode::Clearance, &[parent], pt, layer);
            violation.message = message;
            violation.rule = self.run.violating_rule(constraint);
            self.run.report_violation(violation);
        }
    }

    fn test_zone_layer(&mut self, zone_item: ItemId, layer: PcbLayerId, constraint: &Constraint) {
        let epsilon = self.epsilon;
        let clearance = constraint.value.min();
        if self.ignored(constraint) || clearance - epsilon <= 0 {
            return;
        }
        let zone = zone_of(self.board.board, zone_item).expect("a zone");
        if !zone.fills.contains_key(&layer) {
            return;
        }
        let mut fill = self.board.zone_fill(zone_item, layer).clone_drop_triangulation();
        fill.simplify();
        for outline_idx in 0..fill.outline_count() {
            let first_outline = fill.coutline(outline_idx);
            for ii in outline_idx + 1..fill.outline_count() {
                let second_outline = fill.coutline(ii);
                for jj in 0..second_outline.segment_count() {
                    let second_seg = second_outline.csegment(jj);
                    let mut actual = 0;
                    let mut pos = V2::ZERO;
                    if first_outline.collide_seg(&second_seg, clearance - epsilon, Some(&mut actual), Some(&mut pos)) {
                        self.report(DrcCode::Clearance, &[zone_item], pos, layer, constraint, clearance, actual, None);
                    }
                }
            }
            for hole_idx in 0..fill.hole_count(outline_idx) {
                let hole = fill.chole(outline_idx, hole_idx);
                self.test_shape_line_chain(hole, 0, layer, zone_item, constraint);
            }
        }
    }

    fn test_polygonal_item(&mut self, item: ItemId, done: &mut usize, count: usize) -> bool {
        let board = self.board;
        let pcb = board.board;
        if zone_of(pcb, item).is_some_and(|zone| zone.is_rule_area) {
            return true;
        }
        let max_error = board.design.max_error;
        for layer in item.layer_set(pcb).seq() {
            if !layer.is_copper() {
                continue;
            }
            if !self.run.report_progress_every(*done, count, 100) {
                return false;
            }
            *done += 1;
            let constraint = self.eval(DrcConstraintType::PhysicalClearance, item, None, layer);
            if let ItemRef::PcbShape(shape) = item.view(pcb) {
                let shape = &shape.base;
                let width = shape.width();
                match shape.shape {
                    ShapeType::Poly => {
                        if let Some(outline) = shape.poly.iter().find_map(|polygon| polygon.first()) {
                            self.test_shape_line_chain(&geom_chain(outline), width, layer, item, &constraint);
                        }
                    }
                    ShapeType::Bezier => {
                        let mut as_poly = ShapeLineChain::new();
                        for point in shape.bezier_points(max_error) {
                            as_poly.append(point, false);
                        }
                        self.test_shape_line_chain(&as_poly, width, layer, item, &constraint);
                    }
                    ShapeType::Ellipse | ShapeType::EllipseArc => {
                        let chain = ShapeLineChain::from_points(&shape.ellipse_points(max_error), shape.shape == ShapeType::Ellipse);
                        self.test_shape_line_chain(&chain, width, layer, item, &constraint);
                    }
                    ShapeType::Arc => {
                        let mut as_poly = ShapeLineChain::new();
                        let center = shape.arc_center;
                        let angle = -shape.arc_angle();
                        let radius = shape.radius();
                        let steps = get_arc_to_segment_count(radius, max_error, geom_angle(angle));
                        as_poly.append(shape.start, false);
                        for step in 1..=steps {
                            let rotation = EdaAngle(angle.degrees() * f64::from(step) / f64::from(steps));
                            as_poly.append(rotate_point_about(shape.start, center, rotation), false);
                        }
                        self.test_shape_line_chain(&as_poly, width, layer, item, &constraint);
                    }
                    _ => {}
                }
            }
            if zone_of(pcb, item).is_some() {
                self.test_zone_layer(item, layer, &constraint);
            }
        }
        true
    }
}

fn geom_angle_of(v: V2) -> f64 {
    crate::geom::eda_angle::EdaAngle::from_vector(v).as_radians()
}

pub fn run(run: &mut DrcRun) -> bool {
    if run.caches.max_physical_clearance <= 0 {
        return true;
    }
    let board = run.board;
    let pcb = board.board;
    let board_copper = Lset::all_cu_mask(pcb.copper_layer_count);
    let max_physical_clearance = run.caches.max_physical_clearance;
    let mut items = Vec::new();
    run.for_each_geometry_item(&ITEM_TYPES, Lset(u128::MAX), |item| {
        items.push(item);
        true
    });
    items.retain(|&item| !run.is_invisible_text(item));
    let count = items.len();
    let physical_layers = back_board_tech().or(front_board_tech()).or(Lset::all_cu());
    let mut tree = DrcRtree::new();
    for (index, &item) in items.iter().enumerate() {
        if !run.report_progress_every(index, count, 250) {
            return false;
        }
        let mut layers = item.layer_set(pcb);
        if has_hole(pcb, item) {
            layers = hole_layers(layers, board_copper);
        } else if item.kicad_type(pcb) == PCB_FOOTPRINT_T {
            layers = courtyards();
        } else if item.is_on_layer(pcb, EDGE_CUTS) {
            layers = layers.or(physical_layers).or(courtyards());
        }
        for layer in layers.seq() {
            tree.insert(board, item, layer, max_physical_clearance, true);
        }
    }
    let epsilon = board.drc_epsilon();
    let mut test = Physical { run, board, epsilon, board_copper };
    if !test.run.is_error_limit_exceeded(DrcCode::Clearance) || !test.run.is_error_limit_exceeded(DrcCode::HoleClearance) {
        let checked_pairs: RefCell<HashMap<(ItemId, ItemId), Lset>> = RefCell::new(HashMap::new());
        for (index, &item) in items.iter().enumerate() {
            if !test.run.report_progress_every(index, count, 100) {
                return false;
            }
            let layers = if item.kicad_type(pcb) == PCB_FOOTPRINT_T { courtyards() } else { item.layer_set(pcb) };
            for layer in layers.seq() {
                let item_shape = board.effective_shape(item, layer);
                let mut filter = |other: ItemId| {
                    if cell_parent(item) == Some(other) {
                        return false;
                    }
                    let mut pairs = checked_pairs.borrow_mut();
                    let checked = pairs.entry(pair_key(item, other)).or_insert(Lset::EMPTY);
                    if checked.contains(layer) {
                        return false;
                    }
                    checked.set(layer);
                    true
                };
                let mut visitor = |other: ItemId| {
                    if test.test_item_against_item(item, &item_shape, layer, other) > 0 {
                        checked_pairs.borrow_mut().insert(pair_key(item, other), Lset(u128::MAX));
                    }
                    true
                };
                tree.query_colliding(board, item, layer, layer, Some(&mut filter), Some(&mut visitor), max_physical_clearance);
                test.test_item_against_zones(item, layer);
            }
        }
    }
    let mut polygonal = Vec::new();
    test.run.for_each_geometry_item(&[PCB_ZONE_T, PCB_SHAPE_T], board_copper, |item| {
        polygonal.push(item);
        true
    });
    let polygonal_count: usize = polygonal
        .iter()
        .filter(|&&item| !zone_of(pcb, item).is_some_and(|zone| zone.is_rule_area))
        .map(|&item| item.layer_set(pcb).and(board_copper).count() as usize)
        .sum();
    let mut done = 0;
    for item in polygonal {
        if !test.test_polygonal_item(item, &mut done, polygonal_count) {
            return false;
        }
    }
    true
}
