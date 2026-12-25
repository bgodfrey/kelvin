// Port of KiCad 10.0.8 pcbnew/tools/board_inspection_tool.cpp (reportClearance).

use crate::libeval::drc_rule::{DrcConstraintType, ZoneConnection as ZoneKind};

use super::super::expr::item::{find_by_uuid, ItemId};
use super::super::item::*;
use super::super::layer::{
    Lset, PcbLayerId, B_ADHES, B_CRTYD, B_CU, B_MASK, B_PASTE, B_SILKS, EDGE_CUTS, F_ADHES, F_CRTYD, F_CU, F_MASK, F_PASTE, F_SILKS, MARGIN,
    UNDEFINED_LAYER,
};
use super::dp_suffix::match_dp_suffix;
use super::geometry::flash_layer;
use super::inspection::{InspectError, Inspector, ReportPage};
use super::item_props::{has_drilled_hole, has_hole, is_connected, is_on_copper_layer, pad_of, zone_of};
use super::silk_clearance::is_tented;

fn physical_layers_mask() -> Lset {
    Lset::all_cu().or(Lset::of(&[B_SILKS, B_MASK, B_ADHES, B_PASTE, F_SILKS, F_MASK, F_ADHES, F_PASTE]))
}

impl Inspector<'_> {
    fn layer_name(&self, layer: PcbLayerId) -> String {
        self.board.board.layer_name(layer)
    }

    fn net_of(&self, item: ItemId) -> i32 {
        item.net(self.board.board).unwrap_or(0)
    }

    fn resolve_group(&self, item: ItemId) -> Result<ItemId, InspectError> {
        let board = self.board.board;
        let members = match item {
            ItemId::Group(group) => Some(&board.groups[group as usize].members),
            _ => None,
        };
        match members {
            None => Ok(item),
            Some(members) => members.iter().find_map(|kiid| find_by_uuid(board, kiid)).ok_or(InspectError::EmptyGroup),
        }
    }

    fn single_pad(&self, footprint: ItemId) -> ItemId {
        let ItemId::Footprint(index) = footprint else { return footprint };
        let fp = &self.board.board.footprints[index as usize];
        let mut found: Option<usize> = None;
        for (pad_index, pad) in fp.pads.iter().enumerate() {
            match found {
                Some(first) if !(!pad.number.is_empty() && pad.number == fp.pads[first].number) => return footprint,
                _ => found = Some(pad_index),
            }
        }
        match found {
            Some(pad) => ItemId::Pad { footprint: index, pad: pad as u32 },
            None => footprint,
        }
    }

    pub fn inspect_clearance(&self, item_a: ItemId, item_b: ItemId) -> Result<Vec<ReportPage>, InspectError> {
        use DrcConstraintType::*;
        let board = self.board.board;
        let mut a = self.resolve_group(item_a)?;
        let mut b = self.resolve_group(item_b)?;
        if a.kicad_type(board) == PCB_FOOTPRINT_T {
            a = self.single_pad(a);
        }
        if b.kicad_type(board) == PCB_FOOTPRINT_T {
            b = self.single_pad(b);
        }
        if a.kicad_type(board) != PCB_ZONE_T && b.kicad_type(board) == PCB_ZONE_T {
            std::mem::swap(&mut a, &mut b);
        } else if !is_connected(board, a) && is_connected(board, b) {
            std::mem::swap(&mut a, &mut b);
        }

        let active = self.active;
        let layer_intersection = a.layer_set(board).and(b.layer_set(board));
        let copper_intersection = layer_intersection.and(Lset::all_cu());
        let ac = Some(a).filter(|&a| is_connected(board, a));
        let bc = Some(b).filter(|&b| is_connected(board, b));
        let zone = zone_of(board, a).map(|_| a);
        let pad = pad_of(board, b).map(|_| b);
        let a_footprint = (a.kicad_type(board) == PCB_FOOTPRINT_T).then_some(a);
        let b_footprint = (b.kicad_type(board) == PCB_FOOTPRINT_T).then_some(b);
        let mut pages: Vec<ReportPage> = Vec::new();

        if let (true, Some(zone), Some(pad)) = (copper_intersection.any() && self.net_of(a) == self.net_of(b), zone, pad) {
            let layer = if zone.is_on_layer(board, active) {
                active
            } else if zone.layer_set(board).count() > 0 {
                zone.layer_set(board).seq()[0]
            } else {
                UNDEFINED_LAYER
            };
            let mut page = ReportPage::new("Zone");
            let lines = &mut page.lines;
            self.report_header(lines, "Zone connection resolution for:", &[a, b], Some(layer));
            let constraint = self.engine.eval_zone_connection_reporting(self.board, pad, zone, layer, lines);
            if constraint.zone_connection == ZoneKind::Thermal {
                lines.extend([String::new(), String::new()]);
                let gap = self.report_rule(lines, "Thermal-relief gap resolution for:", ThermalReliefGap, [a, b], [pad, zone], Some(layer)).value.min();
                lines.push(String::new());
                lines.push(format!("Resolved thermal relief gap: {}.", self.string_from_value(gap)));

                lines.extend([String::new(), String::new()]);
                let width = self.report_rule(lines, "Thermal-relief spoke width resolution for:", ThermalSpokeWidth, [a, b], [pad, zone], Some(layer)).value.opt();
                lines.push(String::new());
                lines.push(format!("Resolved spoke width: {}.", self.string_from_value(width)));

                lines.extend([String::new(), String::new()]);
                let spokes = self.report_rule(lines, "Thermal-relief min spoke count resolution for:", MinResolvedSpokes, [a, b], [pad, zone], Some(layer)).value.min();
                lines.push(String::new());
                lines.push(format!("Resolved min spoke count: {spokes}."));
            } else if constraint.zone_connection == ZoneKind::None {
                lines.extend([String::new(), String::new()]);
                self.report_header(lines, "Zone clearance resolution for:", &[a, b], Some(layer));
                let mut clearance = zone_of(board, zone).map_or(0, |zone| zone.clearance);
                lines.push(String::new());
                lines.push(format!("Zone clearance: {}.", self.string_from_value(clearance)));
                let physical = self.engine.eval_rules_reporting(self.board, PhysicalClearance, Some(pad), Some(zone), layer, lines);
                if physical.value.min() > clearance {
                    clearance = physical.value.min();
                    lines.push(String::new());
                    lines.push(format!(
                        "Overridden by larger physical clearance from {};clearance: {}.",
                        crate::font::strings::escape_html(&physical.name(self.engine)),
                        self.string_from_value(clearance)
                    ));
                }
                if !flash_layer(self.board, pad, layer) {
                    let hole = self.engine.eval_rules_reporting(self.board, PhysicalHoleClearance, Some(pad), Some(zone), layer, lines);
                    if hole.value.min() > clearance {
                        clearance = hole.value.min();
                        lines.push(String::new());
                        lines.push(format!(
                            "Overridden by larger physical hole clearance from {}; clearance: {}.",
                            crate::font::strings::escape_html(&hole.name(self.engine)),
                            self.string_from_value(clearance)
                        ));
                    }
                }
                if self.compile_error {
                    self.report_compile_error(lines);
                }
                lines.push(String::new());
                lines.push(format!("Resolved min clearance: {}.", self.string_from_value(clearance)));
            } else {
                lines.extend([String::new(), String::new()]);
                self.report_header(lines, "Zone clearance resolution for:", &[a, b], Some(layer));
                if self.compile_error {
                    self.report_compile_error(lines);
                }
                lines.push(String::new());
                lines.push(format!("Resolved min clearance: {}.", self.string_from_value(0)));
            }
            pages.push(page);
        } else if copper_intersection.any() && a_footprint.is_none() && b_footprint.is_none() {
            let same_net = ac.is_some() && bc.is_some() && self.net_of(a) > 0 && self.net_of(a) == self.net_of(b);
            let mut layers = Vec::new();
            if copper_intersection.contains(active) {
                layers.push(active);
            }
            layers.extend(copper_intersection.seq().into_iter().filter(|&layer| layer != active));
            let fill = |layer: PcbLayerId, lines: &mut Vec<String>| {
                self.report_header(lines, "Clearance resolution for:", &[a, b], Some(layer));
                if same_net {
                    lines.push("Items belong to the same net. Min clearance is 0.".to_string());
                    return;
                }
                let constraint = self.engine.eval_rules_reporting(self.board, Clearance, Some(a), Some(b), layer, lines);
                let clearance = constraint.value.min();
                if self.compile_error {
                    self.report_compile_error(lines);
                }
                lines.push(String::new());
                if constraint.is_null() {
                    lines.push("Min clearance is 0.".to_string());
                } else if clearance < 0 {
                    lines.push(format!("Resolved clearance: {}; clearance will not be tested.", self.string_from_value(clearance)));
                } else {
                    lines.push(format!("Resolved min clearance: {}.", self.string_from_value(clearance)));
                }
            };
            if layers.len() == 1 {
                let mut page = ReportPage::new(self.layer_name(layers[0]));
                fill(layers[0], &mut page.lines);
                pages.push(page);
            } else {
                let mut page = ReportPage::new("Clearance");
                for &layer in &layers {
                    let mut lines = Vec::new();
                    fill(layer, &mut lines);
                    page.per_layer.push((self.layer_name(layer), lines));
                }
                pages.push(page);
            }
        }

        if let (Some(ac), Some(bc)) = (ac, bc) {
            let (polarity, coupled, _) = match_dp_suffix(&ac.net_name(board));
            if polarity != 0 && bc.net_name(board) == coupled {
                let dp_intersection = ac.layer_set(board).and(bc.layer_set(board)).and(Lset::all_cu());
                let mut dp_layer = active;
                if !dp_intersection.contains(dp_layer) && dp_intersection.any() {
                    dp_layer = dp_intersection.seq()[0];
                }
                let mut page = ReportPage::new("Diff Pair");
                let lines = &mut page.lines;
                self.report_header(lines, "Diff-pair gap resolution for:", &[ac, bc], Some(dp_layer));
                let constraint = self.engine.eval_rules_reporting(self.board, DiffPairGap, Some(ac), Some(bc), dp_layer, lines);
                lines.push(String::new());
                lines.push(format!(
                    "Resolved gap constraints: min {}; opt {}; max {}.",
                    self.report_min(&constraint),
                    self.report_opt(&constraint),
                    self.report_max(&constraint)
                ));
                lines.extend([String::new(), String::new(), String::new()]);
                self.report_header(lines, "Diff-pair max uncoupled length resolution for:", &[ac, bc], Some(dp_layer));
                if !self.engine.has_rules_for_constraint_type(MaxUncoupled) {
                    lines.push(String::new());
                    lines.push("No 'diff_pair_uncoupled' constraints defined.".to_string());
                } else {
                    let constraint = self.engine.eval_rules_reporting(self.board, MaxUncoupled, Some(ac), Some(bc), dp_layer, lines);
                    lines.push(String::new());
                    lines.push(format!("Resolved max uncoupled length: {}.", self.report_max(&constraint)));
                }
                pages.push(page);
            }
        }

        let on_corresponding = |item: ItemId, layer: PcbLayerId, warning: &mut String| -> bool {
            if item.is_on_layer(board, layer) {
                return true;
            }
            let (mask, copper) = if layer.is_front() { (F_MASK, F_CU) } else { (B_MASK, B_CU) };
            if item.is_on_layer(board, mask) {
                return true;
            }
            if is_tented(self.board, item, mask) && item.is_on_layer(board, copper) {
                *warning = format!("Note: {} is tented; clearance will only be applied to holes.", self.item_description(item));
                return true;
            }
            false
        };
        for layer in [F_SILKS, B_SILKS] {
            let mut warning = String::new();
            let hit = (a.is_on_layer(board, layer) && on_corresponding(b, layer, &mut warning))
                || (b.is_on_layer(board, layer) && on_corresponding(a, layer, &mut warning));
            if !hit {
                continue;
            }
            let mut page = ReportPage::new(self.layer_name(layer));
            let lines = &mut page.lines;
            let constraint = self.report_rule(lines, "Silkscreen clearance resolution for:", SilkClearance, [a, b], [a, b], Some(layer));
            lines.push(String::new());
            if !warning.is_empty() {
                lines.push(warning);
            }
            lines.push(format!("Resolved min clearance: {}.", self.string_from_value(constraint.value.min())));
            pages.push(page);
        }

        for layer in [F_CRTYD, B_CRTYD] {
            let has_courtyard = |footprint: Option<ItemId>| match footprint {
                Some(ItemId::Footprint(index)) => self.board.courtyard(index as usize, layer).outline_count() > 0,
                _ => false,
            };
            if has_courtyard(a_footprint) && has_courtyard(b_footprint) {
                let mut page = ReportPage::new(self.layer_name(layer));
                let lines = &mut page.lines;
                let constraint = self.report_rule(lines, "Courtyard clearance resolution for:", CourtyardClearance, [a, b], [a, b], Some(layer));
                self.report_min_clearance(lines, &constraint);
                pages.push(page);
            }
        }

        let a_hole = has_hole(board, a);
        let b_hole = has_hole(board, b);
        if a_hole || b_hole {
            let mut layer = UNDEFINED_LAYER;
            let mut page_added = false;
            if a_hole && b.is_on_layer(board, active) && active.is_copper() {
                layer = active;
            } else if b_hole && a.is_on_layer(board, active) && active.is_copper() {
                layer = active;
            } else if a_hole && is_on_copper_layer(board, b) {
                layer = b.layer(board);
            } else if b_hole && is_on_copper_layer(board, a) {
                layer = a.layer(board);
            }
            let mut page = ReportPage::new("Hole");
            if layer.0 >= 0 {
                page_added = true;
                let lines = &mut page.lines;
                let constraint = self.report_rule(lines, "Hole clearance resolution for:", HoleClearance, [a, b], [a, b], Some(layer));
                self.report_min_clearance(lines, &constraint);
            }
            if has_drilled_hole(board, a) || has_drilled_hole(board, b) {
                let lines = &mut page.lines;
                if page_added {
                    lines.extend([String::new(), String::new(), String::new()]);
                }
                page_added = true;
                let constraint = self.report_rule(lines, "Hole-to-hole clearance resolution for:", HoleToHole, [a, b], [a, b], None);
                self.report_min_clearance(lines, &constraint);
            }
            if page_added {
                pages.push(page);
            }
        }

        for edge_layer in [EDGE_CUTS, MARGIN] {
            let mut layer = UNDEFINED_LAYER;
            let pick = |other: ItemId| {
                if other.is_on_layer(board, active) && active.is_copper() {
                    Some(active)
                } else if other.layer(board).is_copper() {
                    Some(other.layer(board))
                } else {
                    None
                }
            };
            if a.is_on_layer(board, edge_layer) && b.kicad_type(board) != PCB_FOOTPRINT_T {
                layer = pick(b).unwrap_or(layer);
            } else if b.is_on_layer(board, edge_layer) && a.kicad_type(board) != PCB_FOOTPRINT_T {
                layer = pick(a).unwrap_or(layer);
            }
            if layer.0 >= 0 {
                let mut page = ReportPage::new(format!("{} Clearance", self.layer_name(edge_layer)));
                let lines = &mut page.lines;
                let constraint = self.report_rule(lines, "Edge clearance resolution for:", EdgeClearance, [a, b], [a, b], Some(layer));
                self.report_min_clearance(lines, &constraint);
                pages.push(page);
            }
        }

        let mut physical = ReportPage::new("Physical Clearances");
        let lines = &mut physical.lines;
        if self.compile_error {
            self.report_compile_error(lines);
        } else if !self.engine.has_rules_for_constraint_type(PhysicalClearance) {
            lines.push(String::new());
            lines.push("No 'physical_clearance' constraints defined.".to_string());
        } else {
            let mut report_layers = layer_intersection;
            let mut reported = false;
            if a.is_on_layer(board, EDGE_CUTS) {
                let interacting = if b_footprint.is_some() { Lset::of(&[F_CRTYD, B_CRTYD]) } else { b.layer_set(board).and(physical_layers_mask()) };
                report_layers = report_layers.or(interacting);
            }
            if b.is_on_layer(board, EDGE_CUTS) {
                let interacting = if a_footprint.is_some() { Lset::of(&[F_CRTYD, B_CRTYD]) } else { a.layer_set(board).and(physical_layers_mask()) };
                report_layers = report_layers.or(interacting);
            }
            for layer in report_layers.seq() {
                reported = true;
                self.report_header(lines, "Physical clearance resolution for:", &[a, b], Some(layer));
                let constraint = self.engine.eval_rules_reporting(self.board, PhysicalClearance, Some(a), Some(b), layer, lines);
                lines.push(String::new());
                if constraint.is_null() {
                    lines.push(format!("No 'physical_clearance' constraints in effect on {}.", self.layer_name(layer)));
                } else {
                    lines.push(format!("Resolved min clearance: {}.", self.string_from_value(constraint.value.min())));
                }
                lines.extend([String::new(), String::new(), String::new()]);
            }
            if !reported {
                self.report_header(lines, "Physical clearance resolution for:", &[a, b], None);
                lines.push(String::new());
                lines.push("Items share no relevant layers.  No 'physical_clearance' constraints will be applied.".to_string());
            }
        }

        if a_hole || b_hole {
            let layer = if a_hole && b.is_on_layer(board, active) {
                active
            } else if b_hole && a.is_on_layer(board, active) {
                active
            } else if a_hole {
                b.layer(board)
            } else {
                a.layer(board)
            };
            self.report_header(lines, "Physical hole clearance resolution for:", &[a, b], Some(layer));
            let constraint = self.engine.eval_rules_reporting(self.board, PhysicalHoleClearance, Some(a), Some(b), layer, lines);
            if self.compile_error {
                self.report_compile_error(lines);
            } else if !self.engine.has_rules_for_constraint_type(PhysicalHoleClearance) {
                lines.push(String::new());
                lines.push("No 'physical_hole_clearance' constraints defined.".to_string());
            } else {
                self.report_min_clearance(lines, &constraint);
            }
        }
        pages.push(physical);
        Ok(pages)
    }
}
