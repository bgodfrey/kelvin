// Port of KiCad 10.0.8 pcbnew/drc/drc_engine.cpp (EvalRules, EvalZoneConnection, EvalClearanceBatch,
// ProcessAssertions, IsNetADiffPair, IsNetTieExclusion, GetCachedOwnClearance). The reporter of EvalRules,
// EvalZoneConnection and ProcessAssertions is a list of the HTML lines that `REPORTER::Report` receives.

use rustc_hash::FxHashMap;

use crate::geom::vector2d::V2;
use crate::libeval::drc_rule::{
    DrcConstraintType, DrcImplicitSource, ZoneConnection, DRC_DISALLOW_BLIND_VIAS, DRC_DISALLOW_BURIED_VIAS,
    DRC_DISALLOW_FOOTPRINTS, DRC_DISALLOW_GRAPHICS, DRC_DISALLOW_HOLES, DRC_DISALLOW_MICRO_VIAS, DRC_DISALLOW_PADS,
    DRC_DISALLOW_TEXTS, DRC_DISALLOW_THROUGH_VIAS, DRC_DISALLOW_TRACKS, DRC_DISALLOW_ZONES,
};
use crate::libeval::units::{EdaDataType, EdaUnits, PCB_IU_SCALE};
use crate::properties::units::message_text_from_value;
use crate::properties::ItemRef;

use std::sync::Arc;
use super::super::expr::functions::{via_is_blind, via_is_buried};
use super::super::expr::item::ItemId;
use super::super::expr::{evaluate_for, evaluate_for_report, ExprBoard, Proxy};
use crate::geom::shape::Shape;
use super::describe::item_description;
use crate::font::strings::escape_html;
use super::eval_report::{message_text, print_zone_connection};
use super::super::item::*;
use super::super::layer::{Lset, PcbLayerId, B_CRTYD, F_CRTYD, PCB_LAYER_ID_COUNT, UNDEFINED_LAYER};
use super::super::pad::PadAttrib;
use super::super::track::ViaType;
use super::super::units::{ki_round, mm_to_iu};
use super::dp_suffix::match_dp_suffix;
use super::engine::{Constraint, DrcEngine, EngineConstraint};
use super::item_props::*;

pub(crate) fn maximum_clearance() -> i32 {
    mm_to_iu(500.0)
}

fn is_clearance_type(ty: DrcConstraintType) -> bool {
    use DrcConstraintType::*;
    matches!(
        ty,
        Clearance | CourtyardClearance | SilkClearance | HoleClearance | EdgeClearance | PhysicalClearance | PhysicalHoleClearance
    )
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClearanceBatch {
    pub clearance: i32,
    pub hole_clearance: i32,
    pub hole_to_hole: i32,
    pub edge_clearance: i32,
    pub physical_clearance: i32,
}

macro_rules! report {
    ($sink:expr, $($line:tt)*) => {
        if let Some(sink) = $sink.as_deref_mut() {
            sink.push(format!($($line)*));
        }
    };
}

struct Eval<'e, 'b, 'r> {
    engine: &'e DrcEngine,
    board: &'b ExprBoard<'b>,
    ty: DrcConstraintType,
    a: Option<ItemId>,
    b: Option<ItemId>,
    layer: PcbLayerId,
    proxy: Option<Proxy>,
    a_is_non_copper: bool,
    b_is_non_copper: bool,
    condition_cache: FxHashMap<&'e str, bool>,
    constraint: Constraint,
    origins: [Option<usize>; 3],
    report: Option<&'r mut Vec<String>>,
}

impl<'e> Eval<'e, '_, '_> {
    fn describe(&self, item: Option<ItemId>) -> String {
        item_description(self.board.board, item.expect("a report names an item"), EdaUnits::Mm)
    }

    fn check_condition(&mut self, c: &'e EngineConstraint, reporting: bool) -> bool {
        let Some(condition) = self.engine.condition(c) else { return true };
        let ty = self.engine.source_constraint(c).ty as i32;
        if reporting {
            if let Some(sink) = self.report.as_deref_mut() {
                return evaluate_for_report(condition, self.board, self.a, self.b, ty, self.layer, self.proxy.as_ref(), sink);
            }
        }
        let expression = condition.expression();
        if let Some(&matched) = self.condition_cache.get(expression) {
            return matched;
        }
        let matched = evaluate_for(condition, self.board, self.a, self.b, ty, self.layer, self.proxy.as_ref());
        self.condition_cache.insert(expression, matched);
        matched
    }

    fn asks(&mut self, c: &'e EngineConstraint) -> bool {
        let is_pcb_layer = self.layer.0 >= 0 && self.layer.0 < PCB_LAYER_ID_COUNT;
        (!is_pcb_layer || c.layer_test.contains(self.layer)) && self.check_condition(c, false)
    }

    fn test_assertion(&mut self, c: &'e EngineConstraint) {
        let test = self.engine.source_constraint(c).test.as_ref().expect("an assertion has a test");
        report!(self.report, "Checking assertion '{}'.", escape_html(test.expression()));
        let ty = self.engine.source_constraint(c).ty as i32;
        let Some(sink) = self.report.as_deref_mut() else { return };
        if evaluate_for_report(test, self.board, self.a, self.b, ty, self.layer, self.proxy.as_ref(), sink) {
            sink.push("Assertion passed.".to_string());
        } else {
            sink.push(escape_html("--> Assertion failed. <--"));
        }
    }

    fn apply_constraint(&mut self, c: &EngineConstraint) {
        let source = self.engine.source_constraint(c);
        let value = &mut self.constraint.value;
        if source.value.has_min() {
            self.constraint.implicit_min = self.engine.rules[c.rule].is_implicit();
            value.set_min(source.value.min());
            self.origins[0] = Some(c.rule);
        }
        if source.value.has_opt() {
            value.set_opt(source.value.opt());
            self.origins[1] = Some(c.rule);
        }
        if source.value.has_max() {
            value.set_max(source.value.max());
            self.origins[2] = Some(c.rule);
        }
        if is_clearance_type(source.ty) && value.min() > maximum_clearance() {
            value.set_min(maximum_clearance());
        }
        self.constraint.disallow_flags = source.disallow_flags;
        self.constraint.zone_connection = source.zone_connection;
        self.constraint.parent_rule = Some(c.rule);
        self.constraint.options = source.options();
    }

    fn disallow_applies(&mut self, c: &EngineConstraint, a: ItemId) -> bool {
        let board = self.board.board;
        let implicit = self.engine.rules[c.rule].is_implicit();
        if let Some(zone) = c.implicit_keepout_zone {
            if zone.parent_footprint().map(|fp| ItemId::Footprint(fp as u32)) == Some(a) {
                report!(self.report, "Keepout belongs to the footprint under test; constraint ignored.");
                return false;
            }
        }
        let mask = if matches!(self.proxy, Some(Proxy::Hole(hole)) if hole == a) {
            DRC_DISALLOW_HOLES
        } else if let ItemRef::Via(via) = a.view(board) {
            if via.via_type == ViaType::Micro {
                DRC_DISALLOW_MICRO_VIAS
            } else if via_is_blind(via) {
                DRC_DISALLOW_BLIND_VIAS
            } else if via_is_buried(via) {
                DRC_DISALLOW_BURIED_VIAS
            } else {
                DRC_DISALLOW_THROUGH_VIAS
            }
        } else {
            match a.kicad_type(board) {
                PCB_TRACE_T | PCB_ARC_T => DRC_DISALLOW_TRACKS,
                PCB_PAD_T => DRC_DISALLOW_PADS,
                PCB_FOOTPRINT_T => DRC_DISALLOW_FOOTPRINTS,
                PCB_SHAPE_T | PCB_BARCODE_T => DRC_DISALLOW_GRAPHICS,
                PCB_FIELD_T | PCB_TEXT_T | PCB_TEXTBOX_T | PCB_TABLE_T => DRC_DISALLOW_TEXTS,
                PCB_ZONE_T if is_teardrop_area(board, a) => DRC_DISALLOW_TRACKS,
                PCB_ZONE_T => DRC_DISALLOW_ZONES,
                _ => 0,
            }
        };
        if self.engine.source_constraint(c).disallow_flags & mask == 0 {
            report!(self.report, "{}", if implicit { "Keepout constraint not met." } else { "Disallow constraint not met." });
            return false;
        }
        let mut item_layers = a.layer_set(board);
        if let ItemId::Footprint(index) = a {
            if !self.board.courtyard(index as usize, F_CRTYD).is_empty() {
                item_layers = item_layers.or(Lset::front_mask());
            }
            if !self.board.courtyard(index as usize, B_CRTYD).is_empty() {
                item_layers = item_layers.or(Lset::back_mask());
            }
        }
        if !c.layer_test.and(item_layers).any() {
            if implicit {
                report!(self.report, "Keepout layer(s) not matched.");
            } else {
                report!(self.report, "Rule layer '{}' not matched; rule ignored.", escape_html(&self.engine.rules[c.rule].layer_source));
            }
            return false;
        }
        true
    }

    fn keepout_reaches(&self, c: &EngineConstraint) -> bool {
        let (Some(zone), Some(item)) = (c.implicit_keepout_zone, self.a) else { return true };
        let board = self.board;
        let Some(ItemRef::Zone(data)) = Some(zone.view(board.board)) else { return true };
        if board.item_by_uuid(&data.uuid) != Some(zone) {
            return true;
        }
        let is_area_of_item = zone == item || matches!((zone, item), (ItemId::FpZone { footprint, .. }, ItemId::Footprint(index)) if footprint == index);
        if is_area_of_item {
            return false;
        }
        zone.layer_set(board.board).and(item.layer_set(board.board)).any() && board.bounding_box(zone).intersects(&board.bounding_box(item))
    }

    fn process_constraint(&mut self, c: &'e EngineConstraint) {
        let rule = &self.engine.rules[c.rule];
        let source_ty = self.engine.source_constraint(c).ty;
        let implicit = rule.is_implicit();
        let net_class_rule = rule.implicit_source == DrcImplicitSource::NetClass;
        if net_class_rule {
            if source_ty == DrcConstraintType::Clearance && (self.a_is_non_copper || self.b_is_non_copper) {
                self.report_constraint_header(c);
                report!(self.report, "Netclass clearances apply only between copper items.");
                return;
            }
            if !self.check_condition(c, false) {
                return;
            }
        }
        self.report_constraint_header(c);
        if source_ty == DrcConstraintType::Clearance {
            if self.a_is_non_copper || self.b_is_non_copper {
                let item = if self.a_is_non_copper { self.a } else { self.b };
                let text = escape_html(&self.describe(item));
                report!(self.report, "{text} contains no copper.  Constraint ignored.");
                return;
            }
        } else if source_ty == DrcConstraintType::Disallow {
            let a = self.a.expect("a disallow test names an item");
            if !self.disallow_applies(c, a) {
                return;
            }
        }
        let board = self.board.board;
        let is_pcb_layer = self.layer.0 >= 0 && self.layer.0 < PCB_LAYER_ID_COUNT;
        if (is_pcb_layer && !c.layer_test.contains(self.layer)) || board.enabled_layers.and(c.layer_test).count() == 0 {
            if implicit {
                report!(self.report, "Constraint layer not matched.");
            } else {
                report!(self.report, "Rule layer '{}' not matched; rule ignored.", escape_html(&self.engine.rules[c.rule].layer_source));
            }
            return;
        }
        if source_ty == DrcConstraintType::HoleToHole {
            let drilled = |item: Option<ItemId>| item.is_some_and(|item| has_drilled_hole(board, item));
            if !drilled(self.a) && !drilled(self.b) {
                let text = self.describe(self.a);
                report!(self.report, "{text} is not a drilled hole; rule ignored.");
                return;
            }
        }
        if source_ty == DrcConstraintType::Disallow && self.report.is_none() && !self.keepout_reaches(c) {
            return;
        }
        if self.engine.condition(c).is_none() {
            if self.report.is_some() {
                if implicit {
                    report!(self.report, "Unconditional constraint applied.");
                } else if self.ty == DrcConstraintType::Assertion {
                    report!(self.report, "Unconditional rule applied.");
                    self.test_assertion(c);
                } else {
                    report!(self.report, "Unconditional rule applied; overrides previous constraints.");
                }
            }
            self.apply_constraint(c);
            return;
        }
        if !implicit {
            let expression = self.engine.condition(c).expect("a condition").expression();
            report!(self.report, "Checking rule condition '{}'.", escape_html(expression));
        }
        let matched = net_class_rule || self.check_condition(c, true);
        if matched {
            if self.report.is_some() {
                if implicit {
                    report!(self.report, "Constraint applied.");
                } else if self.ty == DrcConstraintType::Assertion {
                    report!(self.report, "Rule applied.");
                    self.test_assertion(c);
                } else {
                    report!(self.report, "Rule applied; overrides previous constraints.");
                }
            }
            self.apply_constraint(c);
        } else {
            report!(self.report, "{}", if implicit { "Membership not satisfied; constraint ignored." } else { "Condition not satisfied; rule ignored." });
        }
    }

    fn report_constraint_header(&mut self, c: &EngineConstraint) {
        if let Some(sink) = self.report.as_deref_mut() {
            sink.append(&mut self.engine.constraint_header(c));
        }
    }

    fn process_all(&mut self) {
        let engine = self.engine;
        for c in engine.constraints(self.ty) {
            self.process_constraint(c);
        }
    }

    fn has_explicit_parent_rule(&self) -> bool {
        self.constraint.parent_rule.is_some_and(|rule| !self.engine.rules[rule].is_implicit())
    }

    fn set_local(&mut self, name: &str, min: i32) {
        self.constraint.parent_rule = None;
        self.constraint.name = name.to_string();
        self.constraint.value.set_min(min);
        self.origins[0] = None;
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct RuleSide {
    ty: i32,
    net: Option<i32>,
    layer: PcbLayerId,
    footprint_layer: Option<PcbLayerId>,
    connected: bool,
    non_copper: bool,
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct RuleMemoKey {
    ty: i32,
    layer: PcbLayerId,
    a: Option<RuleSide>,
    b: Option<RuleSide>,
    answers: u8,
}

impl RuleMemoKey {
    fn of(board: &ExprBoard, ty: DrcConstraintType, a: Option<ItemId>, b: Option<ItemId>, layer: PcbLayerId, a_non_copper: bool, b_non_copper: bool, answers: u8) -> RuleMemoKey {
        let pcb = board.board;
        let side = |item: Option<ItemId>, non_copper: bool| {
            item.map(|item| RuleSide {
                ty: if item.kicad_type(pcb) == PCB_ZONE_T && is_teardrop_area(pcb, item) { PCB_TRACE_T } else { item.kicad_type(pcb) },
                net: item.net(pcb),
                layer: item.layer(pcb),
                footprint_layer: item.parent_footprint().map(|footprint| pcb.footprints[footprint].layer),
                connected: is_connected(pcb, item),
                non_copper,
            })
        };
        RuleMemoKey { ty: ty as i32, layer, a: side(a, a_non_copper), b: side(b, b_non_copper), answers }
    }
}

impl DrcEngine {
    pub fn eval_rules(
        &self,
        board: &ExprBoard,
        ty: DrcConstraintType,
        a: Option<ItemId>,
        b: Option<ItemId>,
        layer: PcbLayerId,
    ) -> Constraint {
        self.eval(board, ty, a, b, layer, None, None, false).0
    }

    pub fn eval_rules_with_origins(
        &self,
        board: &ExprBoard,
        ty: DrcConstraintType,
        a: Option<ItemId>,
        b: Option<ItemId>,
        layer: PcbLayerId,
    ) -> (Constraint, [Option<usize>; 3]) {
        self.eval(board, ty, a, b, layer, None, None, true)
    }

    pub fn eval_rules_reporting(
        &self,
        board: &ExprBoard,
        ty: DrcConstraintType,
        a: Option<ItemId>,
        b: Option<ItemId>,
        layer: PcbLayerId,
        report: &mut Vec<String>,
    ) -> Constraint {
        self.eval(board, ty, a, b, layer, None, Some(report), false).0
    }

    pub fn eval_hole_proxy_rules(&self, board: &ExprBoard, ty: DrcConstraintType, a: ItemId, layer: PcbLayerId) -> Constraint {
        self.eval(board, ty, Some(a), None, layer, Some(Proxy::Hole(a)), None, false).0
    }

    pub fn eval_thin_edge_rules(&self, board: &ExprBoard, ty: DrcConstraintType, edge: ItemId, item: ItemId, shape: Arc<Shape>) -> Constraint {
        self.eval_replaced_shape_rules(board, ty, edge, item, vec![(edge, shape)])
    }

    pub fn eval_replaced_shape_rules(&self, board: &ExprBoard, ty: DrcConstraintType, a: ItemId, b: ItemId, replaced: Vec<(ItemId, Arc<Shape>)>) -> Constraint {
        self.eval(board, ty, Some(a), Some(b), UNDEFINED_LAYER, Some(Proxy::ThinEdge(replaced)), None, false).0
    }

    fn eval(
        &self,
        board: &ExprBoard,
        ty: DrcConstraintType,
        a: Option<ItemId>,
        b: Option<ItemId>,
        layer: PcbLayerId,
        proxy: Option<Proxy>,
        mut report: Option<&mut Vec<String>>,
        with_origins: bool,
    ) -> (Constraint, [Option<usize>; 3]) {
        use DrcConstraintType::*;
        let describe = |item: Option<ItemId>| escape_html(&item_description(board.board, item.expect("a report names an item"), EdaUnits::Mm));
        let msg = message_text;
        let bb = board.board;
        let bds = board.design;
        let ac = a.filter(|&a| is_connected(bb, a));
        let bc = b.filter(|&b| is_connected(bb, b));
        let non_copper = |item: Option<ItemId>| item.is_some_and(|i| !is_on_copper_layer(bb, i) || is_keepout_zone(bb, i));
        let a_is_non_copper = non_copper(a);
        let b_is_non_copper = non_copper(b);

        let pad_types =
            matches!(ty, ZoneConnection | ThermalReliefGap | ThermalSpokeWidth | SolderMaskExpansion | SolderPasteAbsMargin | SolderPasteRelMargin);
        let mut pad = None;
        let mut zone = None;
        if pad_types {
            for item in [a, b].into_iter().flatten() {
                match item.kicad_type(bb) {
                    PCB_PAD_T => pad = Some(item),
                    PCB_ZONE_T => zone = Some(item),
                    _ => {}
                }
            }
        }
        let parent_footprint = pad.and_then(ItemId::parent_footprint);
        let pad_data = pad.and_then(|pad| pad_of(bb, pad));
        let zone_data = zone.and_then(|zone| zone_of(bb, zone));

        let mut constraint = Constraint::new(ty);
        let footprints = [a.and_then(ItemId::parent_footprint), b.and_then(ItemId::parent_footprint)];

        if ty == Clearance
            && ((ac.is_none() ^ bc.is_none()) || (footprints[0] == footprints[1] && footprints[0].is_some()))
            && !a_is_non_copper
            && !b_is_non_copper
        {
            let children = [a, b];
            let alternates = [bc, ac];
            for ii in 0..2 {
                let (Some(footprint), Some(child), Some(alternate)) = (footprints[ii], children[ii], alternates[ii]) else { continue };
                let net = alternate.net(bb).expect("a connected item has a net");
                if board.net_tie_cache(footprint).get(&child).is_some_and(|nets| nets.contains(&net)) {
                    report!(report, "");
                    report!(report, "Net tie on {}; clearance: 0.", describe(Some(ItemId::Footprint(footprint as u32))));
                    constraint.name = "net tie".to_string();
                    constraint.value.set_min(0);
                    return (constraint, [None; 3]);
                }
            }
        }

        match ty {
            Clearance | HoleClearance => {
                let override_a = ac.filter(|_| !b_is_non_copper).and_then(|a| clearance_overrides(bb, a));
                let override_b = bc.filter(|_| !a_is_non_copper).and_then(|b| clearance_overrides(bb, b));
                if override_a.is_some() || override_b.is_some() {
                    let (mut override_val, mut source_name) = override_a.clone().unwrap_or((0, String::new()));
                    for (value, item) in [(override_a.as_ref(), a), (override_b.as_ref(), b)].into_iter().filter_map(|(o, i)| Some((o?.0, i))) {
                        report!(report, "");
                        report!(report, "Local override on {}; clearance: {}.", describe(item), msg(value));
                    }
                    if let Some((value, source)) = override_b.filter(|&(value, _)| value > override_val) {
                        override_val = value;
                        source_name = source;
                    }
                    if override_val != 0 {
                        if ty == Clearance && override_val < bds.min_clearance {
                            override_val = bds.min_clearance;
                            source_name = "board minimum".to_string();
                            report!(report, "");
                            report!(report, "Board minimum clearance: {}.", msg(override_val));
                        } else if ty == HoleClearance && override_val < bds.hole_clearance {
                            override_val = bds.hole_clearance;
                            source_name = "board minimum hole".to_string();
                            report!(report, "");
                            report!(report, "Board minimum hole clearance: {}.", msg(override_val));
                        }
                        constraint.name = source_name;
                        constraint.value.set_min(override_val);
                        return (constraint, [None; 3]);
                    }
                }
            }
            ZoneConnection => {
                if let Some((_, pad_shape)) = pad_data {
                    let local = pad_local_zone_connection(pad_shape);
                    if local != crate::libeval::drc_rule::ZoneConnection::Inherited {
                        report!(report, "");
                        report!(report, "Local override on {}; zone connection: {}.", describe(pad), print_zone_connection(local));
                        constraint.name = "pad".to_string();
                        constraint.zone_connection = local;
                        return (constraint, [None; 3]);
                    }
                }
            }
            ThermalReliefGap => {
                if let Some(gap) = pad_data.and_then(|(_, pad)| pad.padstack.copper_layer(super::super::layer::F_CU).thermal_gap) {
                    if gap > 0 {
                        report!(report, "");
                        report!(report, "Local override on {}; thermal relief gap: {}.", describe(pad), msg(gap));
                        constraint.name = "pad".to_string();
                        constraint.value.set_min(gap);
                        return (constraint, [None; 3]);
                    }
                }
            }
            ThermalSpokeWidth => {
                let spoke = pad_data.and_then(|(_, pad)| pad.padstack.copper_layer(super::super::layer::F_CU).thermal_spoke_width);
                if let Some(mut spoke) = spoke.filter(|&spoke| spoke > 0) {
                    report!(report, "");
                    report!(report, "Local override on {}; thermal spoke width: {}.", describe(pad), msg(spoke));
                    if let Some(zone_data) = zone_data.filter(|zone| zone.min_thickness > spoke) {
                        spoke = zone_data.min_thickness;
                        report!(report, "");
                        report!(report, "{} min thickness: {}.", describe(zone), msg(spoke));
                    }
                    constraint.name = "pad".to_string();
                    constraint.value.set_min(spoke);
                    return (constraint, [None; 3]);
                }
            }
            SolderMaskExpansion => {
                let mut margin = match pad {
                    Some(pad) => local_solder_mask_margin(bb, pad),
                    None => a.and_then(|a| local_solder_mask_margin(bb, a)),
                };
                let mut margin_item = a;
                if margin.is_none() {
                    margin = pad_data.and_then(|(fp, _)| fp.solder_mask_margin);
                    margin_item = parent_footprint.map(|fp| ItemId::Footprint(fp as u32));
                }
                if let Some(margin) = margin {
                    report!(report, "");
                    report!(report, "Local override on {}; solder mask expansion: {}.", describe(margin_item), msg(margin));
                    constraint.value.set_opt(margin);
                    return (constraint, [None; 3]);
                }
            }
            SolderPasteAbsMargin => {
                let local = pad_data.and_then(|(_, pad)| pad.padstack.solder_paste_margin);
                let margin = local.or(pad_data.and_then(|(fp, _)| fp.solder_paste_margin));
                if let Some(margin) = margin {
                    let margin_item = if local.is_some() { a } else { parent_footprint.map(|fp| ItemId::Footprint(fp as u32)) };
                    report!(report, "");
                    report!(report, "Local override on {}; solder paste absolute clearance: {}.", describe(margin_item), msg(margin));
                    constraint.value.set_opt(margin);
                    return (constraint, [None; 3]);
                }
            }
            SolderPasteRelMargin => {
                let local = pad_data.and_then(|(_, pad)| pad.padstack.solder_paste_margin_ratio);
                let ratio = local.or(pad_data.and_then(|(fp, _)| fp.solder_paste_margin_ratio));
                if let Some(ratio) = ratio {
                    let margin_item = if local.is_some() { a } else { parent_footprint.map(|fp| ItemId::Footprint(fp as u32)) };
                    report!(report, "");
                    report!(report, "Local override on {}; solder paste relative clearance: {}.", describe(margin_item), message_text_from_value(&PCB_IU_SCALE, EdaUnits::Mm, ratio * 100.0, true, EdaDataType::Distance));
                    constraint.value.set_opt(ki_round(ratio * 1000.0));
                    return (constraint, [None; 3]);
                }
            }
            _ => {}
        }

        let mut eval = Eval {
            engine: self,
            board,
            ty,
            a,
            b,
            layer,
            proxy: proxy.clone(),
            a_is_non_copper,
            b_is_non_copper,
            condition_cache: FxHashMap::default(),
            constraint,
            origins: [None; 3],
            report,
        };

        if ty == Clearance
            && !with_origins
            && !self.has_explicit_clearance_rules
            && !self.has_diff_pair_clearance_overrides
            && eval.report.is_none()
            && !a_is_non_copper
            && !b_is_non_copper
        {
            let class_clearance = |item: Option<ItemId>| {
                item.and_then(|item| self.netclass_clearances.get(board.effective_net_class(item).shared_name().as_ref()).copied())
            };
            let mut worst = class_clearance(ac).unwrap_or((0, None));
            if let Some(b_class) = class_clearance(bc).filter(|b_class| b_class.0 > worst.0) {
                worst = b_class;
            }
            if worst.0 > 0 {
                eval.constraint.value.set_min(worst.0);
                eval.constraint.implicit_min = true;
                eval.constraint.parent_rule = worst.1;
            }
        } else {
            let asked = self.conditions_on_items(ty).filter(|_| !with_origins && eval.report.is_none() && proxy.is_none() && eval.constraint == Constraint::new(ty));
            let key = asked.map(|asked| {
                let all = self.constraints(ty);
                let answers = asked.iter().enumerate().filter(|(_, index)| eval.asks(&all[**index])).fold(0, |answers, (bit, _)| answers | 1 << bit);
                RuleMemoKey::of(board, ty, a, b, layer, a_is_non_copper, b_is_non_copper, answers)
            });
            match key.as_ref().and_then(|key| self.rule_memo.get(key)) {
                Some(constraint) => eval.constraint = constraint,
                None => {
                    eval.process_all();
                    if let Some(key) = key {
                        self.remember(key, &eval.constraint);
                    }
                }
            }
        }

        if eval.has_explicit_parent_rule() {
            return (eval.constraint, eval.origins);
        }

        if let (Some(pad), Some(footprint)) = (pad, parent_footprint) {
            let footprint = ItemId::Footprint(footprint as u32);
            report!(eval.report, "");
            report!(eval.report, "Inheriting from parent: {}.", describe(Some(footprint)));
            if eval.a == Some(pad) {
                eval.a = Some(footprint);
            } else {
                eval.b = Some(footprint);
            }
            eval.condition_cache.clear();
            if self.has_rules_for_constraint_type(ty) {
                eval.process_all();
                if eval.has_explicit_parent_rule() {
                    return (eval.constraint, eval.origins);
                }
            }
            let board_setup = match ty {
                SolderMaskExpansion => Some(bds.solder_mask_expansion),
                SolderPasteAbsMargin => Some(bds.solder_paste_margin),
                SolderPasteRelMargin => Some(ki_round(bds.solder_paste_margin_ratio * 1000.0)),
                _ => None,
            };
            if let Some(value) = board_setup {
                eval.constraint.parent_rule = None;
                eval.constraint.name = "board setup".to_string();
                eval.constraint.value.set_opt(value);
                return (eval.constraint, eval.origins);
            }
        }

        match ty {
            Clearance => {
                let mut clearance = eval.constraint.value.min();
                let mut need_blank_line = true;
                for (item, listed) in [(ac, a), (bc, b)] {
                    let Some(item) = item else { continue };
                    if let Some((local, source)) = local_clearance(bb, item) {
                        if need_blank_line {
                            report!(eval.report, "");
                            need_blank_line = false;
                        }
                        report!(eval.report, "Local clearance on {}: {}.", describe(listed), msg(local));
                        if local > clearance {
                            clearance = local;
                            eval.set_local(&source, clearance);
                        }
                    }
                }
                if !a_is_non_copper && !b_is_non_copper {
                    if need_blank_line {
                        report!(eval.report, "");
                    }
                    report!(eval.report, "Board minimum clearance: {}.", msg(bds.min_clearance));
                    if clearance < bds.min_clearance {
                        eval.set_local("board minimum", bds.min_clearance);
                    }
                }
                return (eval.constraint, eval.origins);
            }
            DiffPairGap => {
                report!(eval.report, "");
                report!(eval.report, "Board minimum clearance: {}.", msg(bds.min_clearance));
                if eval.constraint.value.min() < bds.min_clearance {
                    eval.set_local("board minimum", bds.min_clearance);
                }
                return (eval.constraint, eval.origins);
            }
            ZoneConnection => {
                if let Some((fp, _)) = pad_data {
                    let local = zone_connection_of(fp.zone_connection);
                    if local != crate::libeval::drc_rule::ZoneConnection::Inherited {
                        report!(eval.report, "");
                        report!(
                            eval.report,
                            "{} zone connection: {}.",
                            describe(parent_footprint.map(|fp| ItemId::Footprint(fp as u32))),
                            print_zone_connection(local)
                        );
                        eval.constraint.parent_rule = None;
                        eval.constraint.name = "footprint".to_string();
                        eval.constraint.zone_connection = local;
                        return (eval.constraint, eval.origins);
                    }
                }
                if let Some(zone_item) = zone_data {
                    let local = zone_pad_connection(zone_item);
                    report!(eval.report, "");
                    report!(eval.report, "{} pad connection: {}.", describe(zone), print_zone_connection(local));
                    eval.constraint.parent_rule = None;
                    eval.constraint.name = "zone".to_string();
                    eval.constraint.zone_connection = local;
                    return (eval.constraint, eval.origins);
                }
            }
            ThermalReliefGap | ThermalSpokeWidth => {
                if let Some(zone_item) = zone_data {
                    let local = if ty == ThermalReliefGap { zone_item.thermal_gap } else { zone_item.thermal_spoke_width };
                    report!(eval.report, "");
                    report!(
                        eval.report,
                        "{} {}: {}.",
                        describe(zone),
                        if ty == ThermalReliefGap { "thermal relief gap" } else { "thermal spoke width" },
                        msg(local)
                    );
                    eval.set_local("zone", local);
                    return (eval.constraint, eval.origins);
                }
            }
            _ => {}
        }

        if eval.constraint.parent_rule.is_none() {
            eval.constraint.ty = Null;
            eval.constraint.disallow_flags = 0;
        }
        (eval.constraint, eval.origins)
    }

    pub fn eval_zone_connection(&self, board: &ExprBoard, a: ItemId, b: ItemId, layer: PcbLayerId) -> Constraint {
        self.eval_zone_connection_with(board, a, b, layer, None)
    }

    pub fn eval_zone_connection_reporting(&self, board: &ExprBoard, a: ItemId, b: ItemId, layer: PcbLayerId, report: &mut Vec<String>) -> Constraint {
        self.eval_zone_connection_with(board, a, b, layer, Some(report))
    }

    fn eval_zone_connection_with(&self, board: &ExprBoard, a: ItemId, b: ItemId, layer: PcbLayerId, mut report: Option<&mut Vec<String>>) -> Constraint {
        let mut constraint = self.eval(board, DrcConstraintType::ZoneConnection, Some(a), Some(b), layer, None, report.as_deref_mut(), false).0;
        report!(report, "");
        report!(report, "Resolved zone connection type: {}.", print_zone_connection(constraint.zone_connection));
        if constraint.zone_connection == ZoneConnection::ThtThermal {
            let pad = [a, b].into_iter().find(|item| item.kicad_type(board.board) == PCB_PAD_T);
            let pth = pad.and_then(|pad| pad_of(board.board, pad)).is_some_and(|(_, pad)| pad.attribute == PadAttrib::Pth);
            if !pth {
                report!(report, "Pad is not a through hole pad; connection will be: {}.", print_zone_connection(ZoneConnection::Full));
            }
            constraint.zone_connection = if pth { ZoneConnection::Thermal } else { ZoneConnection::Full };
        }
        constraint
    }

    pub fn process_assertions(&self, board: &ExprBoard, a: ItemId, mut failure: impl FnMut(&Constraint)) {
        let layer = a.layer(board.board);
        let ty = DrcConstraintType::Assertion as i32;
        for c in self.constraints(DrcConstraintType::Assertion) {
            let applies = self.condition(c).is_none_or(|condition| evaluate_for(condition, board, Some(a), None, ty, layer, None));
            if !applies {
                continue;
            }
            let test = self.source_constraint(c).test.as_ref().expect("an assertion has a test");
            if !evaluate_for(test, board, Some(a), None, ty, layer, None) {
                failure(&self.constraint_of(c));
            }
        }
    }

    pub fn process_assertions_reporting(&self, board: &ExprBoard, a: ItemId, report: &mut Vec<String>) {
        let layer = a.layer(board.board);
        let ty = DrcConstraintType::Assertion as i32;
        for c in self.constraints(DrcConstraintType::Assertion) {
            report.push(String::new());
            report.push(format!("Checking {}.", self.rules[c.rule].constraint_name()));
            if !a.layer_set(board.board).and(c.layer_test).any() {
                report.push(format!("Rule layer '{}' not matched; rule ignored.", escape_html(&self.rules[c.rule].layer_source)));
            }
            let test = self.source_constraint(c).test.as_ref().expect("an assertion has a test");
            let test_assertion = |report: &mut Vec<String>| {
                report.push(format!("Checking rule assertion '{}'.", escape_html(test.expression())));
                if evaluate_for_report(test, board, Some(a), None, ty, layer, None, report) {
                    report.push("Assertion passed.".to_string());
                } else {
                    report.push(escape_html("--> Assertion failed. <--"));
                }
            };
            match self.condition(c) {
                None => {
                    report.push("Unconditional rule applied.".to_string());
                    test_assertion(report);
                }
                Some(condition) => {
                    report.push(format!("Checking rule condition '{}'.", escape_html(condition.expression())));
                    if evaluate_for_report(condition, board, Some(a), None, ty, layer, None, report) {
                        report.push("Rule applied.".to_string());
                        test_assertion(report);
                    } else {
                        report.push("Condition not satisfied; rule ignored.".to_string());
                    }
                }
            }
        }
    }

    pub fn cached_own_clearance(&self, board: &ExprBoard, item: ItemId, layer: PcbLayerId) -> i32 {
        let key = (item.uuid(board.board), layer);
        if let Some(clearance) = self.own_clearance_cache.get(&key) {
            return clearance;
        }
        let npth = pad_of(board.board, item).is_some_and(|(_, pad)| pad.attribute == PadAttrib::Npth);
        let ty = if npth { DrcConstraintType::HoleClearance } else { DrcConstraintType::Clearance };
        let constraint = self.eval_rules(board, ty, Some(item), None, layer);
        let clearance = if constraint.value.has_min() { constraint.value.min() } else { 0 };
        self.own_clearance_cache.insert(key, clearance);
        clearance
    }
}

pub fn is_net_a_diff_pair(board: &ExprBoard, net: i32) -> Option<(i32, i32)> {
    let nets = &board.board.nets;
    let (polarity, coupled, _) = match_dp_suffix(nets.get(net as usize)?);
    if polarity == 0 {
        return None;
    }
    let coupled = nets.iter().position(|name| *name == coupled)? as i32;
    Some(if polarity > 0 { (net, coupled) } else { (coupled, net) })
}

pub fn is_net_tie_exclusion(board: &ExprBoard, track_net: i32, layer: PcbLayerId, position: V2, colliding: ItemId) -> bool {
    let Some(footprint) = colliding.parent_footprint() else { return false };
    let fp = &board.board.footprints[footprint];
    if !fp.net_tie_pad_groups.iter().any(|group| !group.is_empty()) {
        return false;
    }
    let groups = map_pad_numbers_to_net_tie_groups(fp);
    (0..).zip(fp.pads.iter()).any(|(index, pad)| {
        groups.get(&pad.number).copied().unwrap_or(-1) >= 0
            && pad.net == track_net
            && board
                .effective_shape(ItemId::Pad { footprint: footprint as u32, pad: index }, layer)
                .as_ref()
                .collide_point(position, board.drc_epsilon(), None, None)
    })
}
