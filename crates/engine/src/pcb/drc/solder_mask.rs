// Port of KiCad 10.0.8 pcbnew/drc/drc_test_provider_solder_mask.cpp.

pub mod memo;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::geom::box2::Box2I;
use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::shape::{ErrorLoc, Shape, ShapeRef};
use crate::geom::shape_compound::ShapeCompound;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::shape_simple::ShapeSimple;
use crate::geom::vector2d::V2;
use crate::libeval::drc_rule::{DrcConstraintType, Severity};
use crate::properties::ItemRef;

use super::super::expr::item::ItemId;
use super::super::expr::ExprBoard;
use super::super::item::{PCB_ARC_T, PCB_PAD_T, PCB_SHAPE_T, PCB_TRACE_T, PCB_ZONE_T};
use super::super::layer::{Lset, PcbLayerId, B_CU, B_MASK, B_SILKS, F_CU, F_MASK, F_SILKS};
use super::super::pad::{Pad, PadAttrib};
use super::super::padstack::PadShape;
use super::super::text_polygons::text_to_poly_set;
use super::code::DrcCode;
use super::edge_clearance::ALL_BASIC_ITEMS;
use super::engine::Constraint;
use super::item_props::{is_connected, map_pad_numbers_to_net_tie_groups, net_tie_group, pad_of, zone_of};
use super::provider::DrcRun;
use super::report::ViolatingRule;
use super::rtree::DrcRtree;
use super::silk_clearance::is_tented;
use crate::kiid::Kiid;
use memo::{MaskMemo, Record};

const CLEARANCE_FORMAT: &str = "(%s clearance %s; actual %s)";
const BRIDGE_RULE: &str = "board setup solder mask min width";

fn bridge_message(layer: PcbLayerId) -> &'static str {
    if layer == F_MASK {
        "Front solder mask aperture bridges items with different nets"
    } else {
        "Rear solder mask aperture bridges items with different nets"
    }
}

fn net_of(board: &ExprBoard, item: ItemId) -> i32 {
    if is_connected(board.board, item) { item.net(board.board).unwrap_or(0) } else { -1 }
}

pub(super) fn solder_mask_expansion(run: &DrcRun, item: ItemId, layer: PcbLayerId) -> i32 {
    let board = run.board;
    let pcb = board.board;
    let has_rules = run.engine.has_rules_for_constraint_type(DrcConstraintType::SolderMaskExpansion);
    let ruled = |layer: PcbLayerId| {
        let constraint = run.engine.eval_rules(board, DrcConstraintType::SolderMaskExpansion, Some(item), None, layer);
        constraint.value.has_opt().then(|| constraint.value.opt())
    };
    match item.view(pcb) {
        ItemRef::Pad(pad) => {
            if !pad.padstack.layer_set.and(Lset::all_cu()).any() {
                return 0;
            }
            let layer = if layer.is_front() {
                F_MASK
            } else if layer.is_back() {
                B_MASK
            } else {
                return 0;
            };
            let margin = if has_rules {
                ruled(layer)
            } else {
                pad.padstack
                    .solder_mask_margin
                    .or_else(|| item.parent_footprint().and_then(|fp| pcb.footprints[fp].solder_mask_margin))
                    .or(Some(board.design.solder_mask_expansion))
            };
            let mut margin = margin.unwrap_or(0);
            let size = pad.size(if layer == B_MASK { B_CU } else { F_CU });
            let min_size = -size.x.min(size.y) / 2;
            if margin < 0 && margin < min_size {
                margin = min_size;
            }
            margin
        }
        ItemRef::Via(_) => board.design.solder_mask_expansion,
        ItemRef::Track(track) => {
            let mut margin = if has_rules {
                ruled(track.layer).unwrap_or(0)
            } else {
                track.local_solder_mask_margin.unwrap_or(board.design.solder_mask_expansion)
            };
            if margin < 0 {
                margin = margin.max(-track.width / 2);
            }
            margin
        }
        ItemRef::PcbShape(shape) => {
            let mut margin = if has_rules {
                ruled(shape.layer).unwrap_or(0)
            } else {
                shape.local_solder_mask_margin.unwrap_or(board.design.solder_mask_expansion)
            };
            if margin < 0 && !shape.base.is_solid_fill() {
                margin = margin.max(-shape.base.width() / 2);
            }
            margin
        }
        _ => 0,
    }
}

pub(super) fn aperture_shape(run: &DrcRun, item: ItemId, layer: PcbLayerId) -> Shape {
    let board = run.board;
    if board.board.kicad11.is_some() && matches!(item, ItemId::Pad { .. }) && (layer == F_MASK || layer == B_MASK) {
        let expansion = solder_mask_expansion(run, item, layer);
        if expansion != 0 {
            let mut aperture = ShapePolySet::new();
            board.transform_shape_to_polygon(item, &mut aperture, layer, expansion, board.design.max_error, ErrorLoc::Outside);
            let mut shape = ShapeCompound::new();
            for i in 0..aperture.outline_count() {
                shape.add_shape(Shape::Simple(Box::new(ShapeSimple::from_line_chain(aperture.coutline(i)))));
            }
            return Shape::Compound(shape);
        }
    }
    board.effective_shape(item, layer)
}

fn aperture_expansion(run: &DrcRun, item: ItemId, layer: PcbLayerId) -> i32 {
    match item.view(run.board.board) {
        ItemRef::Pad(_) if run.board.board.kicad11.is_some() => 0,
        ItemRef::Pad(_) => solder_mask_expansion(run, item, layer),
        ItemRef::Via(_) if !is_tented(run.board, item, layer) => solder_mask_expansion(run, item, layer),
        ItemRef::PcbShape(_) => solder_mask_expansion(run, item, layer),
        _ => 0,
    }
}

pub fn is_npth_with_no_copper(pad: &Pad) -> bool {
    if pad.attribute != PadAttrib::Npth {
        return false;
    }
    let drill = pad.padstack.drill.size;
    let has_copper = pad.padstack.unique_layers().into_iter().any(|layer| {
        let shape = &pad.padstack.copper_layer(layer).shape;
        match shape.shape {
            PadShape::Circle => shape.size.x > drill.x,
            PadShape::Oval => shape.size.x > drill.x || shape.size.y > drill.y,
            _ => true,
        }
    });
    !has_copper
}

fn is_npth_pad_with_no_copper(board: &ExprBoard, item: ItemId) -> bool {
    pad_of(board.board, item).is_some_and(|(_, pad)| is_npth_with_no_copper(pad))
}

fn is_mask_aperture(board: &ExprBoard, item: ItemId) -> bool {
    let pcb = board.board;
    if let Some((_, pad)) = pad_of(pcb, item) {
        if pad.is_free_pad(&item.net_name(pcb)) {
            return true;
        }
    }
    let saved = Lset::of(&[F_MASK, B_MASK]);
    let layers = item.layer_set(pcb);
    layers.and(saved).any() && !layers.without(saved).and(Lset::all_cu()).any()
}

fn same_pad_or_net_tie(board: &ExprBoard, a: ItemId, b: ItemId) -> bool {
    let pcb = board.board;
    let (Some((fp, pad_a)), Some((_, pad_b))) = (pad_of(pcb, a), pad_of(pcb, b)) else { return false };
    if a.parent_footprint() != b.parent_footprint() {
        return false;
    }
    if !pad_a.number.is_empty() && pad_a.number == pad_b.number {
        return true;
    }
    if !fp.is_net_tie() {
        return false;
    }
    let group_a = net_tie_group(fp, pad_a);
    group_a >= 0 && group_a == net_tie_group(fp, pad_b)
}

fn net_tie_allows(board: &ExprBoard, item: ItemId, net: i32) -> bool {
    let Some(fp) = item.parent_footprint() else { return false };
    board.net_tie_cache(fp).get(&item).is_some_and(|nets| nets.contains(&net))
}

struct Collision {
    aperture: ItemId,
    colliding: ItemId,
    colliding_net: i32,
    pos: V2,
    layer: PcbLayerId,
}

struct SolderMask<'r, 'a> {
    run: &'r mut DrcRun<'a>,
    web_width: i32,
    largest_clearance: i32,
    item_tree: DrcRtree,
    full_mask: [ShapePolySet; 2],
    checked_pairs: RefCell<HashMap<(ItemId, ItemId), Lset>>,
    aperture_net_map: HashMap<(ItemId, PcbLayerId), (ItemId, i32)>,
    aperture_net_map_all: HashMap<(ItemId, PcbLayerId), Vec<(ItemId, i32)>>,
    pending: Vec<Collision>,
    recording: RefCell<Record>,
    replayed: HashMap<ItemId, Arc<Record>>,
    records: MaskMemo,
}

impl SolderMask<'_, '_> {
    fn bridge_rule() -> Option<ViolatingRule> {
        Some(ViolatingRule { name: BRIDGE_RULE.to_string(), severity: Severity::Undefined, implicit: false })
    }

    fn add_item_to_rtrees(&mut self, item: ItemId, solder_mask: &mut [ShapePolySet; 2]) {
        let board = self.run.board;
        let pcb = board.board;
        if item.kicad_type(pcb) == PCB_ZONE_T && zone_of(pcb, item).is_some_and(|zone| zone.is_rule_area) {
            return;
        }
        let max_error = board.design.max_error;
        for (side, layer) in [F_MASK, B_MASK].into_iter().enumerate() {
            if !item.is_on_layer(pcb, layer) {
                continue;
            }
            if item.kicad_type(pcb) == PCB_ZONE_T {
                let zone = zone_of(pcb, item).expect("a zone");
                if zone.fills.contains_key(&layer) {
                    solder_mask[side].boolean_add(&zone.fill_poly_set(layer));
                }
                continue;
            }
            if self.web_width > 0 {
                let expansion = if matches!(item.view(pcb), ItemRef::Track(_)) { 0 } else { solder_mask_expansion(self.run, item, layer) };
                let clearance = self.web_width / 2 + expansion;
                let footprint = item.parent_footprint().map(|fp| &*pcb.footprints[fp]);
                match item.view(pcb) {
                    ItemRef::PcbText(text) => text_to_poly_set(
                        pcb,
                        footprint,
                        text,
                        text.knockout,
                        &mut solder_mask[side],
                        clearance,
                        max_error,
                        ErrorLoc::Outside,
                    ),
                    ItemRef::PcbField(field) => text_to_poly_set(
                        pcb,
                        footprint,
                        &field.text,
                        field.text.knockout,
                        &mut solder_mask[side],
                        clearance,
                        max_error,
                        ErrorLoc::Outside,
                    ),
                    _ => board.transform_shape_to_polygon(item, &mut solder_mask[side], layer, clearance, max_error, ErrorLoc::Outside),
                }
            }
            self.item_tree.insert(board, item, layer, self.largest_clearance, false);
        }
    }

    fn build_rtrees(&mut self) {
        let board = self.run.board;
        let mut items = Vec::new();
        self.run.for_each_geometry_item(&ALL_BASIC_ITEMS, Lset::of(&[F_MASK, B_MASK, F_CU, B_CU]), |item| {
            items.push(item);
            true
        });
        let mut solder_mask = [ShapePolySet::new(), ShapePolySet::new()];
        for (index, &item) in items.iter().enumerate() {
            if !self.run.report_progress_every(index, items.len(), 500) {
                break;
            }
            self.add_item_to_rtrees(item, &mut solder_mask);
        }
        if self.web_width > 0 {
            let max_error = board.design.max_error;
            for fill in &mut solder_mask {
                fill.simplify();
                fill.deflate(self.web_width / 2, CornerStrategy::ChamferAllCorners, max_error);
                fill.cache_triangulation(true, false);
            }
        }
        self.full_mask = solder_mask;
        self.checked_pairs.borrow_mut().clear();
    }

    fn full_mask_colliding(&self, bbox: &Box2I, shape: ShapeRef, mask_layer: PcbLayerId, clearance: i32) -> Option<(i32, V2)> {
        let fill = &self.full_mask[usize::from(mask_layer != F_MASK)];
        let mut bbox = *bbox;
        bbox.inflate_by(clearance);
        let mut collision = false;
        let mut actual = i32::MAX;
        let mut pos = V2::default();
        for index in 0..fill.triangulated_poly_count() {
            for tri in fill.triangulated_polygon(index as i32).tri_refs() {
                let tri = ShapeRef::Tri(tri);
                if !tri.bbox(0).intersects(&bbox) {
                    continue;
                }
                let mut current_actual = 0;
                let mut current_pos = V2::default();
                if shape.collide(&tri, clearance, Some(&mut current_actual), Some(&mut current_pos)) {
                    collision = true;
                    if current_actual < actual {
                        actual = current_actual;
                        pos = current_pos;
                    }
                    if actual <= 0 {
                        return Some((0, pos));
                    }
                }
            }
        }
        collision.then_some((actual.max(0), pos))
    }

    fn test_silk_to_mask_clearance(&mut self) {
        if self.web_width <= 0 {
            return;
        }
        let board = self.run.board;
        let pcb = board.board;
        let mut items = Vec::new();
        self.run.for_each_geometry_item(&ALL_BASIC_ITEMS, Lset::of(&[F_SILKS, B_SILKS]), |item| {
            items.push(item);
            true
        });
        'items: for (index, &item) in items.iter().enumerate() {
            if self.run.is_error_limit_exceeded(DrcCode::SilkMaskClearance) || !self.run.report_progress_every(index, items.len(), 250) {
                return;
            }
            if self.run.is_invisible_text(item) {
                continue;
            }
            for layer in [F_SILKS, B_SILKS] {
                if !item.is_on_layer(pcb, layer) {
                    continue;
                }
                let mask_layer = if layer == F_SILKS { F_MASK } else { B_MASK };
                let bbox = board.bounding_box(item);
                let constraint = self.run.engine.eval_rules(board, DrcConstraintType::SilkClearance, Some(item), None, mask_layer);
                let clearance = constraint.value.min();
                if constraint.severity(self.run.engine) == Severity::Ignore || clearance < 0 {
                    continue 'items;
                }
                let shape = board.effective_shape(item, layer);
                if let Some((actual, pos)) = self.full_mask_colliding(&bbox, shape.as_ref(), mask_layer, clearance) {
                    let mut violation = self.run.item(DrcCode::SilkMaskClearance, &[item], pos, layer);
                    if clearance > 0 {
                        let detail = self.run.format_msg(CLEARANCE_FORMAT, &constraint.name(self.run.engine), f64::from(clearance), f64::from(actual));
                        violation.set_error_detail(&detail);
                    }
                    violation.rule = self.run.violating_rule(&constraint);
                    self.run.report_violation(violation);
                }
            }
        }
    }

    fn check_mask_aperture(&mut self, mask_item: ItemId, test_item: ItemId, test_layer: PcbLayerId, test_net: i32) -> Option<ItemId> {
        let board = self.run.board;
        let pcb = board.board;
        if test_layer == F_MASK && !test_item.is_on_layer(pcb, F_CU) {
            return None;
        }
        if test_layer == B_MASK && !test_item.is_on_layer(pcb, B_CU) {
            return None;
        }
        let mask_layer = if test_layer.is_front() { F_MASK } else { B_MASK };
        let fp = mask_item.parent_footprint().map(|index| &*pcb.footprints[index]);
        if fp.is_some_and(|fp| fp.allow_solder_mask_bridges) {
            return None;
        }
        let key = (mask_item, mask_layer);
        let Some(&(encountered, encountered_net)) = self.aperture_net_map.get(&key) else {
            self.aperture_net_map.insert(key, (test_item, test_net));
            self.aperture_net_map_all.entry(key).or_default().push((test_item, test_net));
            return None;
        };
        self.aperture_net_map_all.entry(key).or_default().push((test_item, test_net));
        if encountered_net == test_net || test_net <= 0 {
            return None;
        }
        if encountered_net <= 0 {
            self.aperture_net_map.insert(key, (test_item, test_net));
            return None;
        }
        if let Some(fp) = fp.filter(|_| test_item.parent_footprint() == mask_item.parent_footprint()) {
            let knows = |pad: &Pad| map_pad_numbers_to_net_tie_groups(fp).contains_key(&pad.number);
            let pad_a = pad_of(pcb, encountered).map(|(_, pad)| pad);
            let pad_b = pad_of(pcb, test_item).map(|(_, pad)| pad);
            match (pad_a, pad_b) {
                (Some(_), Some(_)) => {
                    if same_pad_or_net_tie(board, encountered, test_item) {
                        return None;
                    }
                }
                (Some(pad_a), None) if test_item.kicad_type(pcb) == PCB_SHAPE_T => {
                    if knows(pad_a) {
                        return None;
                    }
                }
                (None, Some(pad_b)) if encountered.kicad_type(pcb) == PCB_SHAPE_T => {
                    if knows(pad_b) {
                        return None;
                    }
                }
                _ => {}
            }
        }
        Some(encountered)
    }

    fn check_item_mask(&self, item: ItemId, test_net: i32) -> bool {
        let pcb = self.run.board.board;
        let Some(fp_index) = item.parent_footprint() else { return true };
        let fp = &pcb.footprints[fp_index];
        if fp.allow_solder_mask_bridges {
            return false;
        }
        if let (Some((_, pad)), true) = (pad_of(pcb, item), fp.is_net_tie()) {
            let groups = map_pad_numbers_to_net_tie_groups(fp);
            let group = groups.get(&pad.number).copied().unwrap_or(0);
            if group >= 0 {
                if test_net < 0 || pad.net == test_net {
                    return false;
                }
                let in_group = |other: &&Pad| groups.get(&other.number).copied().unwrap_or(0) == group;
                if fp.pads.iter().filter(in_group).any(|other| other.net == test_net) {
                    return false;
                }
            }
        }
        true
    }

    fn filter(&self, item: ItemId, item_net: i32, other: ItemId, target_layer: PcbLayerId) -> bool {
        let board = self.run.board;
        let pcb = board.board;
        let item_fp = item.parent_footprint();
        let other_net = net_of(board, other);
        if other_net > 0 && other_net == item_net {
            return false;
        }
        if is_npth_pad_with_no_copper(board, other) {
            return false;
        }
        if let Some(fp) = item_fp.filter(|&fp| Some(fp) == other.parent_footprint()) {
            if pcb.design.allow_soldermask_bridges_in_fps || pcb.footprints[fp].allow_solder_mask_bridges {
                return false;
            }
        }
        if same_pad_or_net_tie(board, item, other) {
            return false;
        }
        if item_fp.is_some_and(|fp| pcb.footprints[fp].is_net_tie()) && (other_net < 0 || net_tie_allows(board, item, other_net)) {
            return false;
        }
        if other.parent_footprint().is_some_and(|fp| pcb.footprints[fp].is_net_tie())
            && (item_net < 0 || net_tie_allows(board, other, item_net))
        {
            return false;
        }
        let other_record = self.replayed.get(&other);
        let item_uuid = item.uuid(pcb);
        self.recording.borrow_mut().candidates.push((other.uuid(pcb), target_layer));
        if other_record.is_some_and(|record| record.candidates.contains(&(item_uuid, target_layer))) {
            return false;
        }
        let key = if item < other { (item, other) } else { (other, item) };
        let mut checked = self.checked_pairs.borrow_mut();
        let layers = checked.entry(key).or_default();
        if layers.contains(target_layer) {
            return false;
        }
        layers.set(target_layer);
        true
    }

    fn test_item_against_items(&mut self, item: ItemId, ref_layer: PcbLayerId, target_layer: PcbLayerId) {
        let board = self.run.board;
        let item_net = net_of(board, item);
        let item_shape = aperture_shape(self.run, item, ref_layer);
        let mut candidates = Vec::new();
        {
            let this = &*self;
            let mut filter = |other: ItemId| this.filter(item, item_net, other, target_layer);
            let mut visitor = |other: ItemId| {
                candidates.push(other);
                true
            };
            this.item_tree.query_colliding(board, item, ref_layer, target_layer, Some(&mut filter), Some(&mut visitor), this.largest_clearance);
        }
        let mut item_constraint: Option<Constraint> = None;
        for other in candidates {
            self.visit(item, item_net, &item_shape, ref_layer, target_layer, other, &mut item_constraint);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn visit(
        &mut self,
        item: ItemId,
        item_net: i32,
        item_shape: &Shape,
        ref_layer: PcbLayerId,
        target_layer: PcbLayerId,
        other: ItemId,
        item_constraint: &mut Option<Constraint>,
    ) {
        let board = self.run.board;
        let other_shape = aperture_shape(self.run, other, target_layer);
        let other_net = net_of(board, other);
        let mut clearance = if ref_layer == F_MASK || ref_layer == B_MASK {
            self.web_width
        } else {
            board.design.solder_mask_to_copper_clearance
        };
        clearance += aperture_expansion(self.run, item, ref_layer);
        clearance += aperture_expansion(self.run, other, target_layer);
        let mut actual = 0;
        let mut pos = V2::ZERO;
        if !item_shape.as_ref().collide(&other_shape.as_ref(), clearance, Some(&mut actual), Some(&mut pos)) {
            return;
        }
        self.recording.borrow_mut().quiet = false;
        let engine = self.run.engine;
        let item_constraint =
            item_constraint.get_or_insert_with(|| engine.eval_rules(board, DrcConstraintType::BridgedMask, Some(item), None, ref_layer));
        let other_constraint = engine.eval_rules(board, DrcConstraintType::BridgedMask, Some(other), None, target_layer);
        let item_ignored = item_constraint.severity(engine) == Severity::Ignore;
        let other_ignored = other_constraint.severity(engine) == Severity::Ignore;
        let item_is_aperture = is_mask_aperture(board, item);
        let other_is_aperture = is_mask_aperture(board, other);
        if (item_is_aperture && item_ignored) || (other_is_aperture && other_ignored) || (item_ignored && other_ignored) {
            return;
        }
        if item_is_aperture {
            if self.check_mask_aperture(item, other, ref_layer, other_net).is_some() {
                self.pending.push(Collision { aperture: item, colliding: other, colliding_net: other_net, pos, layer: target_layer });
            }
        } else if other_is_aperture {
            if self.check_mask_aperture(other, item, ref_layer, item_net).is_some() {
                self.pending.push(Collision { aperture: other, colliding: item, colliding_net: item_net, pos, layer: target_layer });
            }
        } else if self.check_item_mask(other, item_net) {
            let mut violation = self.run.item(DrcCode::SoldermaskBridge, &[item, other], pos, target_layer);
            violation.message = bridge_message(target_layer).to_string();
            violation.rule = Self::bridge_rule();
            self.run.report_violation(violation);
        }
    }

    fn test_mask_item_against_zones(&mut self, item: ItemId, item_bbox: &Box2I, mask_layer: PcbLayerId, target_layer: PcbLayerId, kept: Option<&Record>) {
        let board = self.run.board;
        let pcb = board.board;
        let zones = self.run.caches.copper_zones.clone();
        if zones.is_empty() {
            return;
        }
        let shape = aperture_shape(self.run, item, mask_layer);
        let mut aperture_bbox = *item_bbox;
        if pcb.kicad11.is_some() {
            aperture_bbox.merge(&shape.as_ref().bbox(0));
        }
        let clearance = board.design.solder_mask_to_copper_clearance + aperture_expansion(self.run, item, target_layer);
        for zone in zones {
            if !zone.layer_set(pcb).contains(target_layer) {
                continue;
            }
            if kept.is_some_and(|kept| self.unchanged(zone.uuid(pcb)) && !kept.hit_zones.contains(&zone.uuid(pcb))) {
                continue;
            }
            let zone_net = zone.net(pcb).unwrap_or(0);
            if is_connected(pcb, item) && zone_net == item.net(pcb).unwrap_or(0) && zone_net > 0 {
                continue;
            }
            let mut inflated = aperture_bbox;
            inflated.inflate_by(clearance);
            if !inflated.intersects(&self.run.caches.zone_bbox(zone)) {
                continue;
            }
            let Some(zone_query) = self.run.caches.copper_zone(board, zone) else { continue };
            let Some((_, pos)) = zone_query.query_colliding_actual(board, &aperture_bbox, shape.as_ref(), target_layer, clearance) else { continue };
            self.recording.borrow_mut().hit_zones.push(zone.uuid(pcb));
            let items = if is_mask_aperture(board, item) && zone_net >= 0 {
                match self.check_mask_aperture(item, zone, target_layer, zone_net) {
                    Some(colliding) => vec![item, colliding, zone],
                    None => continue,
                }
            } else {
                vec![item, zone]
            };
            let mut violation = self.run.item(DrcCode::SoldermaskBridge, &items, pos, target_layer);
            violation.message = bridge_message(mask_layer).to_string();
            violation.rule = Self::bridge_rule();
            self.run.report_violation(violation);
        }
    }

    fn unchanged(&self, uuid: Kiid) -> bool {
        self.run.engine.mask_carry().is_some_and(|carry| !carry.changed.contains(&uuid))
    }

    fn kept_record(&self, item: ItemId) -> Option<Arc<Record>> {
        let carry = self.run.engine.mask_carry().filter(|carry| carry.memo.largest == self.largest_clearance)?;
        let uuid = item.uuid(self.run.board.board);
        carry.memo.records.get(&uuid).filter(|_| self.unchanged(uuid)).cloned()
    }

    fn undisturbed(&self, bbox: &Box2I) -> bool {
        let mut reach = *bbox;
        reach.inflate_by(self.largest_clearance.saturating_mul(2));
        self.run.engine.mask_carry().is_some_and(|carry| !carry.dirty.iter().any(|dirty| dirty.intersects(&reach)))
    }

    fn test_mask_bridges(&mut self) {
        let board = self.run.board;
        let pcb = board.board;
        let types: Vec<i32> = ALL_BASIC_ITEMS.iter().copied().filter(|&ty| ty != PCB_ZONE_T).collect();
        let mut items = Vec::new();
        self.run.for_each_geometry_item(&types, Lset::of(&[F_MASK, B_MASK, F_CU, B_CU]), |item| {
            items.push(item);
            true
        });
        let count = items.len();
        for (done, item) in items.into_iter().enumerate() {
            if self.run.is_error_limit_exceeded(DrcCode::SoldermaskBridge) {
                break;
            }
            if !self.run.report_progress(done, count) {
                return;
            }
            let bbox = board.bounding_box(item);
            let npth_no_copper = is_npth_pad_with_no_copper(board, item);
            let kept = self.kept_record(item);
            let replay = kept.as_ref().filter(|kept| kept.quiet && self.undisturbed(&bbox));
            *self.recording.borrow_mut() = match replay {
                Some(kept) => Record { quiet: true, candidates: kept.candidates.clone(), hit_zones: Vec::new() },
                None => Record { quiet: true, ..Record::default() },
            };
            let test_items = replay.is_none();
            let replay = replay.cloned();
            for (mask, copper) in [(F_MASK, F_CU), (B_MASK, B_CU)] {
                if item.is_on_layer(pcb, mask) && !npth_no_copper {
                    if test_items {
                        self.test_item_against_items(item, mask, mask);
                    }
                    self.test_mask_item_against_zones(item, &bbox, mask, copper, kept.as_deref());
                } else if item.is_on_layer(pcb, copper) && test_items {
                    self.test_item_against_items(item, copper, mask);
                }
            }
            let record = std::mem::take(&mut *self.recording.borrow_mut());
            let record = match replay {
                Some(kept) => {
                    let record = Arc::new(Record { hit_zones: record.hit_zones, ..record });
                    self.replayed.insert(item, kept);
                    record
                }
                None => Arc::new(record),
            };
            self.records.records.insert(item.uuid(pcb), record);
        }
        let mut reported: HashSet<(ItemId, ItemId, ItemId)> = HashSet::new();
        let report_all = self.run.options.report_all_track_errors;
        for collision in std::mem::take(&mut self.pending) {
            if self.run.is_error_limit_exceeded(DrcCode::SoldermaskBridge) {
                break;
            }
            let mask_layer = if collision.layer.is_front() { F_MASK } else { B_MASK };
            let in_aperture = self.aperture_net_map_all.get(&(collision.aperture, mask_layer)).cloned().unwrap_or_default();
            let mut reported_any_track = false;
            for (first_item, first_net) in in_aperture {
                if first_net == collision.colliding_net || first_net <= 0 {
                    continue;
                }
                if !reported.insert((collision.aperture, first_item, collision.colliding)) {
                    continue;
                }
                reported.insert((collision.aperture, collision.colliding, first_item));
                let first_is_track = matches!(first_item.kicad_type(pcb), PCB_TRACE_T | PCB_ARC_T);
                if first_is_track && !report_all && reported_any_track {
                    continue;
                }
                let items = [collision.aperture, first_item, collision.colliding];
                let mut violation = self.run.item(DrcCode::SoldermaskBridge, &items, collision.pos, collision.layer);
                violation.message = bridge_message(collision.layer).to_string();
                violation.rule = Self::bridge_rule();
                self.run.report_violation(violation);
                reported_any_track |= first_is_track;
            }
        }
    }
}

fn largest_clearance(run: &DrcRun) -> i32 {
    let board = run.board;
    let mut largest = 0;
    let mut items = Vec::new();
    run.for_each_geometry_item(&[PCB_PAD_T, PCB_SHAPE_T, PCB_TRACE_T, PCB_ARC_T, super::super::item::PCB_VIA_T], Lset(u128::MAX), |item| {
        items.push(item);
        true
    });
    for item in items {
        let expansion = match item.view(board.board) {
            ItemRef::Via(via) => {
                let margin = board.design.solder_mask_expansion;
                if margin < 0 { margin.max(-via.width(F_CU) / 2) } else { margin }
            }
            _ => solder_mask_expansion(run, item, F_CU),
        };
        largest = largest.max(expansion);
    }
    largest
}

pub fn run(run: &mut DrcRun) -> bool {
    if run.is_error_limit_exceeded(DrcCode::SilkMaskClearance) && run.is_error_limit_exceeded(DrcCode::SoldermaskBridge) {
        return true;
    }
    let board = run.board;
    let web_width = board.design.solder_mask_min_width;
    let mut largest = largest_clearance(run);
    largest += largest + web_width;
    largest = largest.max(board.design.solder_mask_to_copper_clearance);
    if let Some(worst) = run.engine.query_worst_constraint(DrcConstraintType::SilkClearance, false) {
        largest = largest.max(worst.value.min());
    }
    let mut mask = SolderMask {
        run,
        web_width,
        largest_clearance: largest,
        item_tree: DrcRtree::new(),
        full_mask: [ShapePolySet::new(), ShapePolySet::new()],
        checked_pairs: RefCell::new(HashMap::new()),
        aperture_net_map: HashMap::new(),
        aperture_net_map_all: HashMap::new(),
        pending: Vec::new(),
        recording: RefCell::default(),
        replayed: HashMap::new(),
        records: MaskMemo { largest, records: HashMap::new() },
    };
    mask.build_rtrees();
    if mask.run.cancelled {
        return false;
    }
    mask.test_silk_to_mask_clearance();
    if mask.run.cancelled {
        return false;
    }
    mask.test_mask_bridges();
    let records = std::mem::take(&mut mask.records);
    mask.run.engine.store_mask_memo(records);
    !mask.run.cancelled
}
