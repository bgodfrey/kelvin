// Port of KiCad 10.0.8 pcbnew/drc/drc_test_provider_copper_clearance.cpp.

use crate::pcb::board::indices;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use crate::geom::box2::Box2I;
use crate::geom::seg::Seg;
use crate::geom::shape::{Shape, ShapeRef};
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::shape_segment::ShapeSegment;
use crate::geom::vector2d::V2;
use crate::libeval::drc_rule::{DrcConstraintType, Severity};
use crate::properties::ItemRef;

use super::super::netinfo::short_netname;
use super::super::expr::item::ItemId;
use super::super::expr::ExprBoard;
use super::super::item::{PCB_ARC_T, PCB_BARCODE_T, PCB_PAD_T, PCB_REFERENCE_IMAGE_T, PCB_SHAPE_T, PCB_TEXTBOX_T, PCB_TRACE_T, PCB_VIA_T};
use super::super::layer::{Lset, PcbLayerId, UNDEFINED_LAYER};
use super::super::pad::PadAttrib;
use super::code::DrcCode;
use super::describe::item_position;
use super::engine::Constraint;
use super::eval::is_net_tie_exclusion;
use super::geometry::flash_layer;
use super::item_props::{self, is_connected, is_on_copper_layer, is_teardrop_area, map_pad_numbers_to_net_tie_groups, net_tie_group, pad_of, zone_of};
use super::phase::{self, phase};
use super::provider::DrcRun;
use super::rtree::effective_parent_shape;

const CLEARANCE_FORMAT: &str = "(%s clearance %s; actual %s)";

fn net_of(board: &ExprBoard, item: ItemId) -> Option<i32> {
    if is_connected(board.board, item) { item.net(board.board) } else { None }
}

fn net_code(net: Option<i32>) -> i32 {
    net.unwrap_or(0)
}

fn netname(board: &ExprBoard, net: i32) -> String {
    board.board.nets.get(net as usize).cloned().unwrap_or_default()
}

fn nets_detail(board: &ExprBoard, a: i32, b: i32) -> String {
    let name = |net: i32| if net != 0 { netname(board, net) } else { "<no net>".to_string() };
    format!("(nets {} and {})", name(a), name(b))
}

fn has_hole(board: &ExprBoard, item: ItemId) -> bool {
    item_props::has_hole(board.board, item)
}

fn hole_centre(hole: &ShapeSegment) -> V2 {
    let seg = hole.get_seg();
    seg.a + (seg.b - seg.a) / 2.0
}

fn is_track_type(ty: i32) -> bool {
    matches!(ty, PCB_TRACE_T | PCB_ARC_T | PCB_VIA_T)
}

struct Clearance<'r, 'a> {
    run: &'r mut DrcRun<'a>,
    board: &'a ExprBoard<'a>,
    epsilon: i32,
}

impl Clearance<'_, '_> {
    fn sub_e(&self, clearance: i32) -> i32 {
        (clearance - self.epsilon).max(0)
    }

    fn limit_exceeded(&self, code: DrcCode) -> bool {
        self.run.is_error_limit_exceeded(code)
    }

    fn eval(&self, ty: DrcConstraintType, a: ItemId, b: ItemId, layer: PcbLayerId) -> Constraint {
        self.run.engine.eval_rules(self.board, ty, Some(a), Some(b), layer)
    }

    fn ignored(&self, constraint: &Constraint) -> bool {
        constraint.severity(self.run.engine) == Severity::Ignore
    }

    fn report(&mut self, code: DrcCode, items: [ItemId; 2], pos: V2, layer: PcbLayerId, detail: &str, constraint: Option<&Constraint>) {
        self.report_with_path(code, items, pos, layer, detail, constraint, None);
    }

    fn item_path(&self, pos: V2, first: ItemId, second: ItemId, layer: PcbLayerId, distance: i32) -> Option<(V2, V2)> {
        let first = self.board.effective_shape(first, layer);
        let second = self.board.effective_shape(second, layer);
        DrcRun::two_shape_path(pos, first.as_ref(), second.as_ref(), distance)
    }

    fn zone_path(&self, pos: V2, first: ShapeRef, zone_item: ItemId, layer: PcbLayerId, distance: i32) -> Option<(V2, V2)> {
        if self.run.engine.skips_zone_marker_paths() {
            return None;
        }
        DrcRun::two_shape_path(pos, first, ShapeRef::PolySet(&self.board.zone_fill(zone_item, layer)), distance)
    }

    fn report_with_path(&mut self, code: DrcCode, items: [ItemId; 2], pos: V2, layer: PcbLayerId, detail: &str, constraint: Option<&Constraint>, path: Option<(V2, V2)>) {
        let mut violation = self.run.item(code, &items, pos, layer);
        violation.path = path;
        violation.set_error_detail(detail);
        if let Some(constraint) = constraint {
            violation.rule = self.run.violating_rule(constraint);
        }
        self.run.report_violation(violation);
    }

    fn clearance_detail(&self, constraint: &Constraint, clearance: i32, actual: i32) -> String {
        self.run.format_msg(CLEARANCE_FORMAT, &constraint.name(self.run.engine), f64::from(clearance), f64::from(actual))
    }

    fn net_tie_exclusion(&self, net: i32, layer: PcbLayerId, pos: V2, colliding: ItemId) -> bool {
        is_net_tie_exclusion(self.board, net, layer, pos, colliding)
    }

    fn nothing_within(&self, item: ItemId, item_shape: &Shape, other: ItemId, other_shape: &Shape, bound: i32) -> bool {
        let board = self.board;
        if item_shape.as_ref().collide(&other_shape.as_ref(), bound, None, None) {
            return false;
        }
        let holed = |x: ItemId| x.kicad_type(board.board) == PCB_VIA_T || has_hole(board, x);
        for (holder, against) in [(item, other_shape), (other, item_shape)] {
            if !holed(holder) {
                continue;
            }
            if let Some(hole) = board.effective_hole_shape(holder)
                && against.as_ref().collide(&ShapeRef::Segment(&hole), bound, None, None)
            {
                return false;
            }
        }
        true
    }

    fn test_single_layer_item_against_item(&mut self, item: ItemId, item_shape: &Shape, layer: PcbLayerId, other: ItemId) -> bool {
        let board = self.board;
        let pcb = board.board;
        let mut test_clearance = !self.limit_exceeded(DrcCode::Clearance);
        let mut test_shorting = !self.limit_exceeded(DrcCode::ShortingItems);
        let test_holes = !self.limit_exceeded(DrcCode::HoleClearance);
        let mut constraint = Constraint::new(DrcConstraintType::Null);
        let mut clearance = -1;
        let mut has_error = false;
        let mut item_net = net_of(board, item);
        let mut other_net = net_of(board, other);
        let orphaned = |id: ItemId, net| net == Some(0) && matches!(id.view(pcb), ItemRef::PcbShape(_));
        if item_net == other_net && orphaned(item, item_net) == orphaned(other, other_net) {
            test_clearance = false;
            test_shorting = false;
        }
        let mut other_shape = None;
        match other.view(pcb) {
            ItemRef::Pad(pad) => {
                if !flash_layer(board, other, layer) {
                    if pad.attribute == PadAttrib::Npth {
                        test_clearance = false;
                        test_shorting = false;
                    }
                    other_shape = board.effective_hole_shape(other).map(Shape::Segment);
                }
            }
            ItemRef::Via(_) => {
                if !flash_layer(board, other, layer) {
                    other_shape = board.effective_hole_shape(other).map(Shape::Segment);
                }
            }
            _ => {}
        }
        let other_shape = other_shape.unwrap_or_else(|| board.effective_shape(other, layer));
        let bound = self.run.caches.item_clearance(self.run.engine, board);
        let point_trace = |id: ItemId| id.kicad_type(pcb) == PCB_TRACE_T && matches!(id.view(pcb), ItemRef::Track(track) if track.start == track.end);
        if bound > 0 && !point_trace(item) && !point_trace(other) && self.nothing_within(item, item_shape, other, &other_shape, bound) {
            return true;
        }
        let (mut item, mut other) = (item, other);
        let (mut item_shape, mut other_shape) = (item_shape, &other_shape);
        if item.uuid(pcb) > other.uuid(pcb) {
            std::mem::swap(&mut item, &mut other);
            std::mem::swap(&mut item_shape, &mut other_shape);
            std::mem::swap(&mut item_net, &mut other_net);
        }
        if test_clearance || test_shorting {
            constraint = self.eval(DrcConstraintType::Clearance, item, other, layer);
            clearance = constraint.value.min();
        }
        if !self.ignored(&constraint) && clearance > 0 {
            if let (ItemRef::Track(track), ItemRef::Track(other_track)) = (item.view(pcb), other.view(pcb)) {
                if item.kicad_type(pcb) == PCB_TRACE_T && other.kicad_type(pcb) == PCB_TRACE_T {
                    let track_seg = Seg::new(track.start, track.end);
                    let other_seg = Seg::new(other_track.start, other_track.end);
                    if let Some(intersection) = track_seg.intersect(&other_seg, false, false) {
                        let mut violation = self.run.item(DrcCode::TracksCrossing, &[item, other], intersection, layer);
                        violation.path = Some((intersection, intersection));
                        violation.rule = self.run.violating_rule(&constraint);
                        self.run.report_violation(violation);
                        return false;
                    }
                }
            }
            let mut actual = 0;
            let mut pos = V2::ZERO;
            if item_shape.as_ref().collide(&other_shape.as_ref(), self.sub_e(clearance), Some(&mut actual), Some(&mut pos)) {
                let excluded = item_net.is_some_and(|net| self.net_tie_exclusion(net, layer, pos, other))
                    || other_net.is_some_and(|net| self.net_tie_exclusion(net, layer, pos, item));
                if excluded {
                } else if actual == 0 && other_net.is_some() && test_shorting {
                    let detail = nets_detail(board, net_code(item_net), net_code(other_net));
                    self.report_with_path(DrcCode::ShortingItems, [item, other], pos, layer, &detail, None, Some((pos, pos)));
                    has_error = true;
                    if !self.run.options.report_all_track_errors {
                        return false;
                    }
                } else if test_clearance {
                    let detail = self.clearance_detail(&constraint, clearance, actual);
                    let path = DrcRun::two_shape_path(pos, item_shape.as_ref(), other_shape.as_ref(), actual);
                    self.report_with_path(DrcCode::Clearance, [item, other], pos, layer, &detail, Some(&constraint), path);
                    has_error = true;
                    if !self.run.options.report_all_track_errors {
                        return false;
                    }
                }
            }
        }
        if test_holes && (has_hole(board, item) || has_hole(board, other)) {
            let a = [item, other];
            let b = [other, item];
            let b_net = [other_net, item_net];
            let a_shape = [item_shape, other_shape];
            for ii in 0..2 {
                let hole = if b[ii].kicad_type(pcb) == PCB_VIA_T {
                    if !b[ii].layer_set(pcb).contains(layer) {
                        continue;
                    }
                    board.effective_hole_shape(b[ii])
                } else {
                    if !has_hole(board, b[ii]) {
                        continue;
                    }
                    board.effective_hole_shape(b[ii])
                };
                let Some(hole) = hole else { continue };
                let netcode = net_code(b_net[ii]);
                if netcode != 0 && self.net_tie_exclusion(netcode, layer, hole_centre(&hole), a[ii]) {
                    continue;
                }
                let constraint = self.eval(DrcConstraintType::HoleClearance, b[ii], a[ii], layer);
                let clearance = constraint.value.min();
                if !self.ignored(&constraint) {
                    let mut actual = 0;
                    let mut pos = V2::ZERO;
                    if a_shape[ii].as_ref().collide(&ShapeRef::Segment(&hole), self.sub_e(clearance), Some(&mut actual), Some(&mut pos)) {
                        let format = if clearance != 0 { CLEARANCE_FORMAT } else { "(%s clearance %s; actual < 0)" };
                        let detail = self.run.format_msg(format, &constraint.name(self.run.engine), f64::from(clearance), f64::from(actual));
                        let path = DrcRun::two_shape_path(pos, a_shape[ii].as_ref(), ShapeRef::Segment(&hole), actual);
                        self.report_with_path(DrcCode::HoleClearance, [a[ii], b[ii]], pos, layer, &detail, Some(&constraint), path);
                        return false;
                    }
                }
            }
        }
        !has_error
    }

    fn test_item_against_zone(&mut self, item: ItemId, zone_item: ItemId, layer: PcbLayerId) {
        let board = self.board;
        let pcb = board.board;
        let zone = zone_of(pcb, zone_item).expect("a copper zone");
        if !zone.layers.contains(layer) {
            return;
        }
        if zone.net != 0 && is_connected(pcb, item) && Some(zone.net) == item.net(pcb) {
            return;
        }
        let item_bbox = board.bounding_box(item);
        let mut worst_case_bbox = item_bbox;
        worst_case_bbox.inflate_by(self.run.caches.max_clearance);
        if !worst_case_bbox.intersects(&self.run.caches.zone_bbox(zone_item)) {
            return;
        }
        if let Some(footprint) = item.parent_footprint() {
            let fp = &pcb.footprints[footprint];
            let is_shape = matches!(item.view(pcb), ItemRef::PcbShape(_) | ItemRef::PcbTextBox(_) | ItemRef::PcbTableCell(_));
            if fp.net_tie_pad_groups.iter().any(|group| !group.is_empty()) && is_shape {
                let groups = map_pad_numbers_to_net_tie_groups(fp);
                let group_of = |number: &str| groups.get(number).copied().unwrap_or(-1);
                let mut allowed: Vec<ItemId> = Vec::new();
                for (index, pad) in (0..).zip(fp.pads.iter()) {
                    if pad.net == zone.net && zone.net != 0 {
                        let pad_item = ItemId::Pad { footprint: footprint as u32, pad: index };
                        if pad_item.is_on_layer(pcb, layer) && !allowed.contains(&pad_item) {
                            allowed.push(pad_item);
                        }
                        let group = group_of(&pad.number);
                        if group >= 0 {
                            for (other_index, other) in (0..).zip(fp.pads.iter()) {
                                let other_item = ItemId::Pad { footprint: footprint as u32, pad: other_index };
                                if group_of(&other.number) == group && other_item.is_on_layer(pcb, layer) && !allowed.contains(&other_item) {
                                    allowed.push(other_item);
                                }
                            }
                        }
                    }
                }
                if !allowed.is_empty() {
                    let item_shape = board.effective_shape(item, UNDEFINED_LAYER);
                    for pad in allowed {
                        if board.bounding_box(pad).intersects(&item_bbox)
                            && board.effective_shape(pad, layer).as_ref().collide(&item_shape.as_ref(), 0, None, None)
                        {
                            return;
                        }
                    }
                }
            }
        }
        let mut test_clearance = !self.limit_exceeded(DrcCode::Clearance);
        let test_holes = !self.limit_exceeded(DrcCode::HoleClearance);
        if !test_clearance && !test_holes {
            return;
        }
        let treeing = phase::accrue("zone tree");
        let Some(zone_query) = self.run.caches.copper_zone(board, zone_item) else { return };
        drop(treeing);
        let mut constraint = Constraint::new(DrcConstraintType::Null);
        let mut clearance = -1;
        if let Some((_, pad)) = pad_of(pcb, item) {
            let flashed = flash_layer(board, item, layer);
            let plated_hole = has_hole(board, item) && pad.attribute == PadAttrib::Pth;
            if !flashed && !plated_hole {
                test_clearance = false;
            }
        }
        if test_clearance {
            let _eval = phase::accrue("zone eval");
            constraint = self.eval(DrcConstraintType::Clearance, item, zone_item, layer);
            clearance = constraint.value.min();
        }
        let _query = phase::accrue("zone query");
        if !self.ignored(&constraint) && clearance > 0 {
            let item_shape = effective_parent_shape(board, item, layer);
            if let Some((actual, pos)) = zone_query.query_colliding_actual(board, &item_bbox, item_shape.as_ref(), layer, self.sub_e(clearance)) {
                let detail = self.clearance_detail(&constraint, clearance, actual);
                let path = self.zone_path(pos, board.effective_shape(item, layer).as_ref(), zone_item, layer, actual);
                self.report_with_path(DrcCode::Clearance, [item, zone_item], pos, layer, &detail, Some(&constraint), path);
            }
        }
        if test_holes && has_hole(board, item) {
            let hole = if item.kicad_type(pcb) == PCB_VIA_T {
                if item.layer_set(pcb).contains(layer) { board.effective_hole_shape(item) } else { None }
            } else {
                board.effective_hole_shape(item)
            };
            if let Some(hole) = hole {
                let constraint = self.eval(DrcConstraintType::HoleClearance, item, zone_item, layer);
                let clearance = constraint.value.min();
                if !self.ignored(&constraint) && clearance > 0 {
                    if let Some((actual, pos)) = zone_query.query_colliding_actual(board, &item_bbox, ShapeRef::Segment(&hole), layer, self.sub_e(clearance)) {
                        let detail = self.clearance_detail(&constraint, clearance, actual);
                        let path = self.zone_path(pos, ShapeRef::Segment(&hole), zone_item, layer, actual);
                        self.report_with_path(DrcCode::HoleClearance, [item, zone_item], pos, layer, &detail, Some(&constraint), path);
                    }
                }
            }
        }
    }

    fn test_knockout_text_against_zone(&mut self, text: ItemId, inherited_net: &mut Option<i32>, zone_item: ItemId) {
        let board = self.board;
        let pcb = board.board;
        let test_clearance = !self.limit_exceeded(DrcCode::Clearance);
        let test_shorts = !self.limit_exceeded(DrcCode::ShortingItems);
        if !test_clearance && !test_shorts {
            return;
        }
        let layer = text.layer(pcb);
        let zone = zone_of(pcb, zone_item).expect("a copper zone");
        if !zone.layers.contains(layer) {
            return;
        }
        let item_bbox = board.bounding_box(text);
        let mut worst_case_bbox = item_bbox;
        worst_case_bbox.inflate_by(self.run.caches.max_clearance);
        if !worst_case_bbox.intersects(&self.run.caches.zone_bbox(zone_item)) {
            return;
        }
        let Some(zone_query) = self.run.caches.copper_zone(board, zone_item) else { return };
        let item_shape = board.effective_shape(text, layer);
        if inherited_net.is_none() && zone_query.query_colliding_box(board, &item_bbox, item_shape.as_ref(), layer) {
            *inherited_net = Some(zone.net);
        }
        if *inherited_net == Some(zone.net) {
            return;
        }
        let constraint = self.eval(DrcConstraintType::Clearance, text, zone_item, layer);
        let clearance = constraint.value.min();
        if !self.ignored(&constraint) && clearance >= 0 {
            if let Some((actual, pos)) = zone_query.query_colliding_actual(board, &item_bbox, item_shape.as_ref(), layer, self.sub_e(clearance)) {
                let (code, detail) = match *inherited_net {
                    Some(inherited) if test_shorts && actual == 0 => (DrcCode::ShortingItems, nets_detail(board, inherited, zone.net)),
                    _ => (DrcCode::Clearance, self.clearance_detail(&constraint, clearance, actual)),
                };
                let path = self.item_path(pos, text, zone_item, layer, actual);
                self.report_with_path(code, [text, zone_item], pos, layer, &detail, Some(&constraint), path);
            }
        }
    }

    fn test_pad_against_item(&mut self, pad_item: ItemId, pad_shape: &Shape, layer: PcbLayerId, other: ItemId) -> bool {
        let board = self.board;
        let pcb = board.board;
        let (fp, pad) = pad_of(pcb, pad_item).expect("a pad");
        let mut test_clearance = !self.limit_exceeded(DrcCode::Clearance);
        let mut test_shorting = !self.limit_exceeded(DrcCode::ShortingItems);
        let mut test_holes = !self.limit_exceeded(DrcCode::HoleClearance);
        let other_pad = pad_of(pcb, other).map(|(_, other_pad)| other_pad);
        let same_logical_pad = other_pad.is_some_and(|other_pad| {
            other.parent_footprint() == pad_item.parent_footprint() && !pad.number.is_empty() && pad.number == other_pad.number
        });
        if other.parent_footprint() == pad_item.parent_footprint() {
            let pad_group = net_tie_group(fp, pad);
            if let Some(other_pad) = other_pad {
                if pad_group >= 0 && pad_group == net_tie_group(fp, other_pad) {
                    test_clearance = false;
                    test_shorting = false;
                }
                if same_logical_pad {
                    test_holes = false;
                }
            }
            if other.kicad_type(pcb) == PCB_SHAPE_T && pad_group >= 0 {
                test_clearance = false;
                test_shorting = false;
            }
        }
        let other_via = match other.view(pcb) {
            ItemRef::Via(via) => Some(via),
            _ => None,
        };
        if !layer.is_copper() {
            test_clearance = false;
            test_shorting = false;
        }
        if pad.attribute == PadAttrib::Npth && !flash_layer(board, pad_item, layer) {
            test_clearance = false;
            test_shorting = false;
        }
        if other_pad.is_some_and(|other_pad| other_pad.attribute == PadAttrib::Npth) && !flash_layer(board, other, layer) {
            test_clearance = false;
            test_shorting = false;
        }
        let other_type = other.kicad_type(pcb);
        if is_track_type(other_type) || other_type == PCB_SHAPE_T || other_type == PCB_TEXTBOX_T {
            test_clearance = false;
            test_shorting = false;
        }
        let pad_net = pad.net;
        let other_net = net_of(board, other).unwrap_or(0);
        if other_net != 0 && other_net == pad_net {
            test_clearance = false;
            test_shorting = false;
            test_holes = false;
        }
        if !(pad.padstack.drill.size.x > 0)
            && !other_pad.is_some_and(|other_pad| other_pad.padstack.drill.size.x > 0)
            && !other_via.is_some_and(|via| via.padstack.drill.size.x > 0)
        {
            test_holes = false;
        }
        if !test_clearance && !test_shorting && !test_holes {
            return true;
        }
        let other_shape = board.effective_shape(other, layer);
        let mut constraint = Constraint::new(DrcConstraintType::Null);
        let mut has_error = false;
        if let (Some(other_pad), true) = (other_pad, same_logical_pad) {
            if test_shorting {
                if pad.net == 0 || pad.net == other_pad.net {
                    return true;
                }
                let pad_name = netname(board, pad.net);
                let other_name = netname(board, other_pad.net);
                if short_netname(&pad_name).starts_with("unconnected-(") && short_netname(&other_name).starts_with("unconnected-(") {
                    return true;
                }
                let detail = nets_detail(board, pad_net, other_net);
                let pos = item_position(board, other);
                self.report(DrcCode::ShortingItems, [pad_item, other], pos, layer, &detail, None);
                has_error = true;
            }
            return !has_error;
        }
        if test_clearance || test_shorting {
            constraint = self.eval(DrcConstraintType::Clearance, pad_item, other, layer);
            let clearance = constraint.value.min();
            if !self.ignored(&constraint) && clearance > 0 {
                let mut actual = 0;
                let mut pos = V2::ZERO;
                if pad_shape.as_ref().collide(&other_shape.as_ref(), self.sub_e(clearance), Some(&mut actual), Some(&mut pos)) {
                    if self.net_tie_exclusion(pad.net, layer, pos, other) {
                    } else if actual == 0 && pad_net != 0 && other_net != 0 && test_shorting {
                        let detail = nets_detail(board, pad_net, other_net);
                        self.report_with_path(DrcCode::ShortingItems, [pad_item, other], pos, layer, &detail, None, Some((pos, pos)));
                        has_error = true;
                        test_holes = false;
                    } else if test_clearance {
                        let detail = self.clearance_detail(&constraint, clearance, actual);
                        let path = DrcRun::two_shape_path(pos, pad_shape.as_ref(), other_shape.as_ref(), actual);
                        self.report_with_path(DrcCode::Clearance, [pad_item, other], pos, layer, &detail, Some(&constraint), path);
                        has_error = true;
                        test_holes = false;
                    }
                }
            }
        }
        if test_holes {
            constraint = self.eval(DrcConstraintType::HoleClearance, pad_item, other, layer);
            if self.ignored(&constraint) {
                test_holes = false;
            }
        }
        let mut test_hole = |this: &mut Self, test_holes: &mut bool, item: ItemId, shape: ShapeRef, other_item: ItemId, hole: &ShapeSegment, clearance: i32| {
            let mut actual = 0;
            let mut pos = V2::ZERO;
            if shape.collide(&ShapeRef::Segment(hole), this.sub_e(clearance), Some(&mut actual), Some(&mut pos)) {
                let detail = this.clearance_detail(&constraint, clearance, actual);
                let path = DrcRun::two_shape_path(pos, shape, ShapeRef::Segment(hole), actual);
                this.report_with_path(DrcCode::HoleClearance, [item, other_item], pos, layer, &detail, Some(&constraint), path);
                has_error = true;
                *test_holes = false;
            }
        };
        let clearance = constraint.value.min();
        if test_holes && other_pad.is_some() && has_hole(board, other) && flash_layer(board, pad_item, layer) && clearance > 0 {
            let hole = board.effective_hole_shape(other).expect("a pad hole");
            test_hole(self, &mut test_holes, pad_item, pad_shape.as_ref(), other, &hole, clearance);
        }
        if test_holes && has_hole(board, pad_item) && other_pad.is_some() && flash_layer(board, other, layer) && clearance > 0 {
            let hole = board.effective_hole_shape(pad_item).expect("a pad hole");
            test_hole(self, &mut test_holes, other, other_shape.as_ref(), pad_item, &hole, clearance);
        }
        if test_holes && other_via.is_some() {
            let clearance = if other.is_on_layer(pcb, layer) { clearance } else { 0 };
            if clearance > 0 {
                let hole = board.effective_hole_shape(other).expect("a via hole");
                test_hole(self, &mut test_holes, pad_item, pad_shape.as_ref(), other, &hole, clearance);
            }
        }
        !has_error
    }

    fn is_knockout_text(&self, item: ItemId) -> bool {
        match item.view(self.board.board) {
            ItemRef::PcbText(text) => text.knockout,
            ItemRef::PcbField(field) => field.text.knockout,
            _ => false,
        }
    }

    fn test_graphic_against_zone(&mut self, item: ItemId) {
        let pcb = self.board.board;
        if item.kicad_type(pcb) == PCB_REFERENCE_IMAGE_T || self.run.is_invisible_text(item) {
            return;
        }
        let layer = item.layer(pcb);
        if !layer.is_copper() {
            return;
        }
        let mut inherited_net = None;
        let copper_zones = self.run.caches.copper_zones.clone();
        for zone in copper_zones {
            if self.is_knockout_text(item) {
                self.test_knockout_text_against_zone(item, &mut inherited_net, zone);
            } else {
                self.test_item_against_zone(item, zone, layer);
            }
        }
    }

    fn test_copper_graphic(&mut self, graphic: ItemId) {
        let board = self.board;
        let pcb = board.board;
        let layer = graphic.layer(pcb);
        let tree = self.run.caches.copper_item_tree(board);
        let graphic_type = graphic.kicad_type(pcb);
        let graphic_footprint = graphic.parent_footprint();
        let graphic_net = net_of(board, graphic).unwrap_or(0);
        let graphic_uuid = graphic.uuid(pcb);
        let graphic_shape = board.effective_shape(graphic, UNDEFINED_LAYER);
        let max_clearance = self.run.caches.max_clearance;
        let mut filter = |other: ItemId| {
            let other_type = other.kicad_type(pcb);
            if graphic_type == PCB_SHAPE_T && other_type == PCB_SHAPE_T && graphic_footprint.is_some() && graphic_footprint == other.parent_footprint() {
                return false;
            }
            if is_track_type(other_type) {
                return false;
            }
            let other_net = net_of(board, other).unwrap_or(0);
            if graphic_net != 0 && graphic_net == other_net {
                return false;
            }
            !(matches!(other_type, PCB_SHAPE_T | PCB_TEXTBOX_T | PCB_BARCODE_T) && graphic_uuid > other.uuid(pcb))
        };
        let mut visitor = |other: ItemId| {
            self.test_single_layer_item_against_item(graphic, &graphic_shape, layer, other);
            true
        };
        tree.query_colliding(board, graphic, layer, layer, Some(&mut filter), Some(&mut visitor), max_clearance);
    }

    fn test_graphic(&mut self, item: ItemId) {
        self.test_graphic_against_zone(item);
        let pcb = self.board.board;
        if matches!(item.kicad_type(pcb), PCB_SHAPE_T | PCB_BARCODE_T) && is_on_copper_layer(pcb, item) {
            self.test_copper_graphic(item);
        }
    }

    fn test_graphic_clearances(&mut self) {
        if self.run.cancelled {
            return;
        }
        let pcb = self.board.board;
        for index in indices(&pcb.drawings) {
            self.test_graphic(ItemId::Drawing(index));
        }
        for (f, fp) in (0..).zip(pcb.footprints.iter()) {
            let footprint = f;
            for drawing in indices(&fp.drawings) {
                self.test_graphic(ItemId::FpDrawing { footprint, drawing });
            }
            for field in indices(&fp.fields) {
                self.test_graphic_against_zone(ItemId::Field { footprint, field });
            }
        }
    }

    fn test_teardrop_clearances(&mut self) {
        if self.run.cancelled {
            return;
        }
        let pcb = self.board.board;
        let copper = Lset::all_cu_mask(pcb.copper_layer_count);
        let copper_zones = self.run.caches.copper_zones.clone();
        for (teardrop_index, &teardrop) in copper_zones.iter().enumerate() {
            if !is_teardrop_area(pcb, teardrop) {
                continue;
            }
            for layer in teardrop.layer_set(pcb).and(copper).seq() {
                for (zone_index, &zone) in copper_zones.iter().enumerate() {
                    if zone == teardrop || !zone.layer_set(pcb).contains(layer) {
                        continue;
                    }
                    if is_teardrop_area(pcb, zone) && zone_index < teardrop_index {
                        continue;
                    }
                    self.test_item_against_zone(teardrop, zone, layer);
                }
            }
        }
    }

    fn test_zones_to_zones(&mut self) {
        if self.run.cancelled {
            return;
        }
        let board = self.board;
        let pcb = board.board;
        let test_clearance = !self.limit_exceeded(DrcCode::Clearance);
        let test_intersects = !self.limit_exceeded(DrcCode::ZonesIntersect);
        let copper_zones = self.run.caches.copper_zones.clone();
        let mut zone_idx_by_layer: BTreeMap<PcbLayerId, Vec<usize>> = BTreeMap::new();
        for (ii, &zone) in copper_zones.iter().enumerate() {
            if is_teardrop_area(pcb, zone) {
                continue;
            }
            for layer in zone.layer_set(pcb).seq() {
                if layer.is_copper() {
                    zone_idx_by_layer.entry(layer).or_default().push(ii);
                }
            }
        }
        let mut poly_segments: HashMap<(usize, PcbLayerId), Arc<ZoneSegments>> = HashMap::new();
        let mut jobs: Vec<(usize, usize, bool, PcbLayerId)> = Vec::new();
        let mut poly_boxes: HashMap<(usize, Option<PcbLayerId>), Box2I> = HashMap::new();
        for layer in Lset::all_cu_mask(pcb.copper_layer_count).seq() {
            if !pcb.enabled_layers.contains(layer) {
                continue;
            }
            let indices = zone_idx_by_layer.get(&layer).cloned().unwrap_or_default();
            for (position, &ia) in indices.iter().enumerate() {
                let zone_a = zone_of(pcb, copper_zones[ia]).expect("a copper zone");
                for &ib in &indices[position + 1..] {
                    let zone_b = zone_of(pcb, copper_zones[ib]).expect("a copper zone");
                    if !self.run.engine.examines_zone(zone_a.uuid) && !self.run.engine.examines_zone(zone_b.uuid) {
                        continue;
                    }
                    let same_net = zone_a.net == zone_b.net && zone_a.net >= 0;
                    if same_net && (pcb.kicad11.is_some() || crate::backplane::compatible() || zone_a.priority != zone_b.priority) {
                        continue;
                    }
                    if zone_a.is_rule_area || zone_b.is_rule_area {
                        continue;
                    }
                    let mut poly_box = |index: usize, fill_layer: Option<PcbLayerId>| {
                        *poly_boxes.entry((index, fill_layer)).or_insert_with(|| match fill_layer {
                            Some(layer) => board.zone_fill(copper_zones[index], layer).bbox(0),
                            None => board.zone_outline(copper_zones[index]).bbox(0),
                        })
                    };
                    let boxes = if same_net {
                        Some((poly_box(ia, None), poly_box(ib, None)))
                    } else if zone_a.fills.contains_key(&layer) && zone_b.fills.contains_key(&layer) {
                        Some((poly_box(ia, Some(layer)), poly_box(ib, Some(layer))))
                    } else {
                        None
                    };
                    let Some((box_a, box_b)) = boxes else { continue };
                    if !box_a.intersects(&box_b) {
                        continue;
                    }
                    jobs.push((ia, ib, same_net, layer));
                }
            }
        }
        for (ia, ib, same_net, layer) in jobs {
            let (zone_a, zone_b) = (copper_zones[ia], copper_zones[ib]);
            if same_net && test_intersects {
                let mut actual = 0;
                let mut pt = V2::ZERO;
                let outline_b = board.zone_outline(zone_b);
                if board.zone_outline(zone_a).collide_shape(ShapeRef::PolySet(&outline_b), 0, Some(&mut actual), Some(&mut pt)) {
                    let detail = "(intersecting zones must have distinct priorities)";
                    self.report(DrcCode::ZonesIntersect, [zone_a, zone_b], pt, layer, detail, None);
                }
            } else if !same_net && test_clearance {
                let constraint = self.eval(DrcConstraintType::Clearance, zone_a, zone_b, layer);
                let clearance = constraint.value.min();
                if !self.ignored(&constraint) && clearance > 0 {
                    let mut segments = |index: usize| poly_segments.entry((index, layer)).or_insert_with(|| Arc::new(ZoneSegments::of(&board.zone_fill(copper_zones[index], layer)))).clone();
                    let (reference, test) = (segments(ia), segments(ib));
                    for ref_segment in &reference.segments {
                        let mut found = None;
                        test.for_each_candidate(ref_segment, clearance, |test_segment| {
                            let (pt, _, dist_sq) = ref_segment.nearest_points(test_segment);
                            let actual = ((dist_sq as f64).sqrt() + 0.5).floor() as i32;
                            if actual < clearance {
                                found = Some((pt, actual));
                            }
                            found.is_none()
                        });
                        if let Some((pt, actual)) = found {
                            let detail = self.clearance_detail(&constraint, clearance, actual.max(0));
                            let path = self.item_path(pt, zone_a, zone_b, layer, actual);
                            self.report_with_path(DrcCode::Clearance, [zone_a, zone_b], pt, layer, &detail, Some(&constraint), path);
                            break;
                        }
                    }
                }
            }
        }
    }
}

fn segment_box(seg: &Seg, margin: i32) -> ([i32; 2], [i32; 2]) {
    let grow = |a: i32, b: i32| (a.min(b).saturating_sub(margin), a.max(b).saturating_add(margin));
    let (x0, x1) = grow(seg.a.x, seg.b.x);
    let (y0, y1) = grow(seg.a.y, seg.b.y);
    ([x0, y0], [x1, y1])
}

const SEGMENT_BLOCK: usize = 32;

pub(super) struct ZoneSegments {
    segments: Vec<Seg>,
    blocks: Vec<[i32; 3]>,
    reach: Vec<i32>,
}

impl ZoneSegments {
    fn of(fill: &ShapePolySet) -> ZoneSegments {
        let mut segments = Vec::with_capacity(fill.full_point_count() as usize);
        let mut it = fill.citerate_segments_with_holes();
        while it.valid() {
            let seg = it.get(fill);
            segments.push(if seg.a.x > seg.b.x { seg.reversed() } else { seg });
            it.advance(fill);
        }
        ZoneSegments::from_segments(segments)
    }

    pub(super) fn from_segments(mut segments: Vec<Seg>) -> ZoneSegments {
        segments.sort_by(|a, b| (a.a.x, a.a.y, a.b.x, a.b.y).cmp(&(b.a.x, b.a.y, b.b.x, b.b.y)));
        let blocks: Vec<[i32; 3]> = segments
            .chunks(SEGMENT_BLOCK)
            .map(|block| block.iter().fold([i32::MIN, i32::MAX, i32::MIN], |[x, low, high], seg| [x.max(seg.b.x), low.min(seg.a.y.min(seg.b.y)), high.max(seg.a.y.max(seg.b.y))]))
            .collect();
        let reach = blocks.iter().scan(i32::MIN, |reach, block| {
            *reach = (*reach).max(block[0]);
            Some(*reach)
        }).collect();
        ZoneSegments { segments, blocks, reach }
    }

    pub(super) fn for_each_candidate(&self, reference: &Seg, clearance: i32, mut visit: impl FnMut(&Seg) -> bool) {
        let (min, max) = segment_box(reference, clearance);
        let end = self.segments.partition_point(|seg| seg.a.x <= reference.b.x);
        let first = self.reach.partition_point(|&reach| reach < min[0]);
        for block in first..end.div_ceil(SEGMENT_BLOCK) {
            let [right, low, high] = self.blocks[block];
            if right < min[0] || low > max[1] || high < min[1] {
                continue;
            }
            for seg in &self.segments[block * SEGMENT_BLOCK..((block + 1) * SEGMENT_BLOCK).min(end)] {
                let (seg_min, seg_max) = segment_box(seg, 0);
                if seg_min[0] <= max[0] && seg_max[0] >= min[0] && seg_min[1] <= max[1] && seg_max[1] >= min[1] && !visit(seg) {
                    return;
                }
            }
        }
    }
}

fn free_pad_boxes(board: &ExprBoard) -> Vec<Box2I> {
    let pcb = board.board;
    let pads = (0..).zip(pcb.footprints.iter()).flat_map(|(f, footprint)| indices(&footprint.pads).map(move |pad| ItemId::Pad { footprint: f, pad }));
    pads.filter(|&pad| matches!(pad.view(pcb), ItemRef::Pad(data) if data.is_free_pad(&pad.net_name(pcb)))).map(|pad| board.bounding_box(pad)).collect()
}

fn test_track_clearances(run: &mut DrcRun, epsilon: i32) {
    let board = run.board;
    let pcb = board.board;
    let copper = Lset::all_cu_mask(pcb.copper_layer_count);
    let caches = run.caches;
    let treeing = phase("copper: tree");
    let tree = caches.copper_item_tree(board);
    drop(treeing);
    let _tracks = phase("copper: tracks");
    let max_clearance = caches.max_clearance;
    let free_pads_usage: Mutex<HashMap<ItemId, i32>> = Mutex::default();
    let claimable = if run.engine.examines_all_places() { Vec::new() } else { free_pad_boxes(board) };
    let tracks: Vec<u32> = indices(&pcb.tracks).collect();
    run.for_each_unit(&tracks, |run, &index| {
        if !run.report_progress(index as usize, pcb.tracks.len()) {
            return;
        }
        let mut free_pads = if run.is_speculative() { None } else { Some(free_pads_usage.lock().expect("the lock is not poisoned")) };
        let mut needs_ordered_run = false;
        let mut test = Clearance { run, board, epsilon };
        let track = ItemId::Track(index);
        let track_net = track.net(pcb).unwrap_or(0);
        let track_uuid = track.uuid(pcb);
        let track_bbox = board.bounding_box(track);
        if !test.run.engine.examines_near(|| track_bbox) && !claimable.iter().any(|pad: &Box2I| pad.intersects(&track_bbox)) {
            return;
        }
        for layer in track.layer_set(pcb).and(copper).seq() {
            let track_shape = board.effective_shape(track, layer);
            let mut filter = |other: ItemId| {
                if is_connected(pcb, other) && other.net(pcb) == Some(track_net) {
                    return false;
                }
                !(is_track_type(other.kicad_type(pcb)) && track_uuid > other.uuid(pcb))
            };
            let mut visitor = |other: ItemId| {
                if let ItemRef::Pad(pad) = other.view(pcb) {
                    if pad.is_free_pad(&other.net_name(pcb))
                        && board.effective_shape(other, layer).as_ref().collide(&track_shape.as_ref(), 0, None, None)
                    {
                        let Some(free_pads_usage) = free_pads.as_mut() else {
                            needs_ordered_run = true;
                            return false;
                        };
                        match free_pads_usage.get(&other) {
                            None => {
                                free_pads_usage.insert(other, track_net);
                                return true;
                            }
                            Some(&net) if net == track_net => return true,
                            Some(_) => {}
                        }
                    }
                }
                if !test.test_single_layer_item_against_item(track, &track_shape, layer, other) && !test.run.options.report_all_track_errors {
                    return false;
                }
                true
            };
            {
                let _tree = phase::accrue("track vs tree");
                tree.query_colliding(board, track, layer, layer, Some(&mut filter), Some(&mut visitor), max_clearance);
            }
            if needs_ordered_run {
                test.run.require_ordered_run();
                return;
            }
            let _zones = phase::accrue("track vs zones");
            for zone in caches.copper_zones_within(track_bbox) {
                test.test_item_against_zone(track, zone, layer);
            }
        }
    });
}

fn test_pad_clearances(run: &mut DrcRun, epsilon: i32) {
    if run.cancelled {
        return;
    }
    let board = run.board;
    let pcb = board.board;
    let copper = Lset::all_cu_mask(pcb.copper_layer_count);
    let caches = run.caches;
    let _pads = phase("copper: pads");
    let tree = caches.copper_item_tree(board);
    let max_clearance = caches.max_clearance;
    let footprints: Vec<usize> = (0..pcb.footprints.len()).collect();
    run.for_each_unit(&footprints, |run, &f| {
        if !run.report_progress(f, pcb.footprints.len()) {
            return;
        }
        let mut test = Clearance { run, board, epsilon };
        for p in 0..pcb.footprints[f].pads.len() as u32 {
            let pad = ItemId::Pad { footprint: f as u32, pad: p };
            let pad_uuid = pad.uuid(pcb);
            let pad_bbox = board.bounding_box(pad);
            if !test.run.engine.examines_near(|| pad_bbox) {
                continue;
            }
            for layer in pad.layer_set(pcb).and(copper).seq() {
                let pad_shape = board.effective_shape(pad, layer);
                let mut filter = |other: ItemId| !(other.kicad_type(pcb) == PCB_PAD_T && pad_uuid > other.uuid(pcb));
                let mut visitor = |other: ItemId| {
                    test.test_pad_against_item(pad, &pad_shape, layer, other);
                    true
                };
                {
                    let _tree = phase::accrue("pad vs tree");
                    tree.query_colliding(board, pad, layer, layer, Some(&mut filter), Some(&mut visitor), max_clearance);
                }
                let _zones = phase::accrue("pad vs zones");
                for zone in caches.copper_zones_within(pad_bbox) {
                    test.test_item_against_zone(pad, zone, layer);
                }
            }
        }
    });
}

pub fn run(run: &mut DrcRun) -> bool {
    if run.caches.max_clearance <= 0 {
        return true;
    }
    let board = run.board;
    let epsilon = board.drc_epsilon();
    if !run.is_error_limit_exceeded(DrcCode::Clearance) || !run.is_error_limit_exceeded(DrcCode::HoleClearance) {
        test_track_clearances(run, epsilon);
    }
    if !run.is_error_limit_exceeded(DrcCode::Clearance)
        || !run.is_error_limit_exceeded(DrcCode::ShortingItems)
        || !run.is_error_limit_exceeded(DrcCode::HoleClearance)
    {
        test_pad_clearances(run, epsilon);
    }
    let mut test = Clearance { run, board, epsilon };
    let exceeded = |test: &Clearance, code: DrcCode| test.limit_exceeded(code);
    if !exceeded(&test, DrcCode::Clearance) || !exceeded(&test, DrcCode::HoleClearance) {
        { let t = std::time::Instant::now(); test.test_graphic_clearances(); if std::env::var_os("KELVIN_DRC_TRACE").is_some() { eprintln!("  test_graphic_clearances: {:.2} s", t.elapsed().as_secs_f64()); } }
    }
    if !exceeded(&test, DrcCode::Clearance) {
        { let t = std::time::Instant::now(); test.test_zones_to_zones(); if std::env::var_os("KELVIN_DRC_TRACE").is_some() { eprintln!("  test_zones_to_zones: {:.2} s", t.elapsed().as_secs_f64()); } }
        { let t = std::time::Instant::now(); test.test_teardrop_clearances(); if std::env::var_os("KELVIN_DRC_TRACE").is_some() { eprintln!("  test_teardrop_clearances: {:.2} s", t.elapsed().as_secs_f64()); } }
    } else if !exceeded(&test, DrcCode::ZonesIntersect) {
        { let t = std::time::Instant::now(); test.test_zones_to_zones(); if std::env::var_os("KELVIN_DRC_TRACE").is_some() { eprintln!("  test_zones_to_zones: {:.2} s", t.elapsed().as_secs_f64()); } }
    }
    true
}
