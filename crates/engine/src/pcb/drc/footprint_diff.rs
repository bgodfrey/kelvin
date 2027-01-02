// Port of KiCad 10.0.8 pcbnew/drc/drc_test_provider_library_parity.cpp: FOOTPRINT::FootprintNeedsUpdate with the TEST
// macros, padNeedsUpdate, padHasOverrides, zoneNeedsUpdate, stackupNeedsUpdate and footprintVsBoardStackup.
// With a reporter every property is checked and each difference is reported. Without one, each TEST macro returns
// at the first difference.

use super::super::board::Board;
use super::super::footprint::{
    FP_BOARD_ONLY, FP_DNP, FP_EXCLUDE_FROM_BOM, FP_EXCLUDE_FROM_POS_FILES, FP_SMD, FP_THROUGH_HOLE, Footprint, StackupMode, cmp_drawings, cmp_pads,
};
use super::super::footprint_flip::flip_footprint;
use super::super::footprint_rotate::set_footprint_orientation;
use super::super::item::Drawing;
use super::super::layer::{F_CU, IN1_CU, Lset};
use super::super::pad::Pad;
use super::super::padstack::{CopperLayerProps, DrillShape, PadShape, ZONE_CONNECTION_INHERITED};
use super::super::sort::ordered_set_by_less;
use super::super::zone::{Zone, cmp_footprint_zones};
use super::describe::{barcode_description, shape_description, zone_description};
use super::footprint_needs_update::{board_normalized, differs_d, differs_pt, layers_match, normalize_for_compare, primitive_needs_update, shape_needs_update, zone_corners_differ};
use crate::core::pcb_item::move_footprint;

macro_rules! test {
    ($comparison:expr, $diff:ident, $differs:expr, $message:expr) => {
        if $differs {
            $diff = true;
            if let Some(report) = $comparison.report.as_mut() {
                let message: String = $message;
                if !message.is_empty() {
                    report.push(message);
                }
            }
        }
        if $diff && $comparison.report.is_none() {
            return $diff;
        }
    };
}

struct Comparison<'b, 'r> {
    board: &'b Board,
    report: Option<&'r mut Vec<String>>,
}

fn pad_orientation_differs(board: &Board, a: &Pad, b: &Pad, fp: &Footprint, lib: &Footprint) -> bool {
    let relative = |pad: &Pad, parent: &Footprint| (pad.padstack.orientation - parent.orient).normalize().degrees();
    let (first, second) = (relative(a, fp), relative(b, lib));
    if board.kicad11.is_none() {
        return differs_d(first, second);
    }
    let angle = (first - second).abs() % 360.0;
    let delta = angle.min(360.0 - angle);
    if !differs_d(delta, 0.0) {
        return false;
    }
    let (a, b) = (&a.padstack, &b.padstack);
    if a.mode != b.mode || a.drill.shape != b.drill.shape {
        return true;
    }
    let mut circular = [a, b].iter().all(|stack| {
        let d = &stack.drill;
        d.shape == DrillShape::Circle || (d.shape == DrillShape::Oblong && d.size.x == d.size.y)
    });
    let mut half_turn = !differs_d(delta, 180.0);
    for layer in a.unique_layers() {
        let (x, y) = (&a.copper_layer(layer).shape, &b.copper_layer(layer).shape);
        if x.shape != y.shape || [x, y].iter().any(|s| s.offset != crate::geom::V2::ZERO || s.trapezoid_delta_size != crate::geom::V2::ZERO) {
            return true;
        }
        circular &= x.shape == PadShape::Circle || (x.shape == PadShape::Oval && x.size.x == x.size.y);
        half_turn &= matches!(x.shape, PadShape::Circle | PadShape::Rectangle | PadShape::Oval | PadShape::RoundRect);
    }
    !circular && !half_turn
}

fn sorted_drawings(footprint: &Footprint, keep: fn(&Drawing) -> bool) -> Vec<&Drawing> {
    ordered_set_by_less(footprint.drawings.iter().filter(|drawing| keep(drawing)).collect::<Vec<_>>(), |a, b| cmp_drawings(a, b, &footprint.frame()))
}

fn pad_has_overrides(a: &Pad, b: &Pad, report: &mut Vec<String>) -> bool {
    let name = format!("Pad {}", a.number);
    let (ca, cb) = (a.padstack.copper_layer(F_CU), b.padstack.copper_layer(F_CU));
    let (pa, pb) = (&a.padstack, &b.padstack);
    let connection = |props: &CopperLayerProps| props.zone_connection.unwrap_or(ZONE_CONNECTION_INHERITED);
    let mut diff = false;
    let mut flag = |differs: bool, what: &str| {
        if differs {
            diff = true;
            report.push(format!("{name} has {what} override."));
        }
    };
    flag(ca.clearance.is_some() && ca.clearance != cb.clearance, "clearance");
    flag(pa.solder_mask_margin.is_some() && pa.solder_mask_margin != pb.solder_mask_margin, "solder mask expansion");
    flag(pa.solder_paste_margin.is_some() && pa.solder_paste_margin != pb.solder_paste_margin, "solder paste clearance");
    flag(pa.solder_paste_margin_ratio.is_some() && pa.solder_paste_margin_ratio != pb.solder_paste_margin_ratio, "solder paste clearance");
    flag(connection(ca) != ZONE_CONNECTION_INHERITED && connection(ca) != connection(cb), "zone connection");
    flag(ca.thermal_gap.is_some() && ca.thermal_gap.unwrap_or(0) != cb.thermal_gap.unwrap_or(0), "thermal relief gap");
    flag(ca.thermal_spoke_width.is_some() && ca.thermal_spoke_width != cb.thermal_spoke_width, "thermal relief spoke width");
    flag(pa.thermal_spoke_angle(F_CU) != pb.thermal_spoke_angle(F_CU), "thermal relief spoke angle");
    flag(pa.custom_shape_in_zone_convexhull != pb.custom_shape_in_zone_convexhull, "zone knockout setting");
    diff
}

impl Comparison<'_, '_> {
    fn say(&mut self, message: impl FnOnce() -> String) {
        if let Some(report) = self.report.as_mut() {
            report.push(message());
        }
    }

    fn pad_needs_update(&mut self, a: &Pad, b: &Pad, fp: &Footprint, lib: &Footprint) -> bool {
        let mut diff = false;
        let name = format!("Pad {}", a.number);
        test!(self, diff, a.pad_to_die_length != b.pad_to_die_length, format!("{name} pad to die length differs."));
        test!(
            self,
            diff,
            differs_pt(a.fp_relative_position(Some(&fp.frame())), b.fp_relative_position(Some(&lib.frame()))),
            format!("{name} position differs.")
        );
        test!(self, diff, a.number != b.number, format!("{name} has different numbers."));

        let mut layer_settings_differ = a.padstack.remove_unconnected() != b.padstack.remove_unconnected();
        if a.padstack.remove_unconnected() {
            layer_settings_differ |= a.padstack.keep_start_end() != b.padstack.keep_start_end();
        }
        let allow_expansion = fp.stackup_mode == StackupMode::ExpandInnerLayers;
        if layer_settings_differ
            || !layers_match(board_normalized(a.padstack.layer_set, self.board), board_normalized(b.padstack.layer_set, self.board), allow_expansion)
        {
            diff = true;
            if self.report.is_none() {
                return true;
            }
            self.say(|| format!("{name} layers differ."));
        }

        test!(self, diff, a.attribute != b.attribute, format!("{name} pad type differs."));
        test!(self, diff, a.property != b.property, format!("{name} fabrication property differs."));
        test!(self, diff, pad_orientation_differs(self.board, a, b, fp, lib), format!("{name} orientation differs."));

        for layer in a.padstack.unique_layers() {
            let layer_name = self.board.layer_name(layer);
            let (sa, sb) = (&a.padstack.copper_layer(layer).shape, &b.padstack.copper_layer(layer).shape);
            test!(self, diff, sa.shape != sb.shape, format!("{name} pad shape type differs on layer {layer_name}."));
            test!(self, diff, sa.size != sb.size, format!("{name} size differs on layer {layer_name}."));
            test!(self, diff, sa.trapezoid_delta_size != sb.trapezoid_delta_size, format!("{name} trapezoid delta differs on layer {layer_name}."));
            if matches!(sa.shape, PadShape::RoundRect | PadShape::ChamferedRect) {
                test!(self, diff, differs_d(sa.round_rect_radius_ratio, sb.round_rect_radius_ratio), format!("{name} rounded corners differ on layer {layer_name}."));
            }
            if sa.shape == PadShape::ChamferedRect {
                test!(self, diff, differs_d(sa.chamfered_rect_ratio, sb.chamfered_rect_ratio), format!("{name} chamfered corner sizes differ on layer {layer_name}."));
                test!(self, diff, sa.chamfered_rect_positions != sb.chamfered_rect_positions, format!("{name} chamfered corners differ on layer {layer_name}."));
            }
            test!(self, diff, differs_pt(sa.offset, sb.offset), format!("{name} shape offset from hole differs on layer {layer_name}."));
        }

        test!(self, diff, a.padstack.drill.shape != b.padstack.drill.shape, format!("{name} drill shape differs."));
        test!(self, diff, a.padstack.drill.size != b.padstack.drill.size, format!("{name} drill size differs."));

        if let Some(report) = self.report.as_deref_mut() {
            if pad_has_overrides(a, b, report) {
                diff = true;
            }
        }

        let mut primitives_differ = false;
        let mut first_differing_layer = None;
        for layer in a.padstack.unique_layers() {
            let (pa, pb) = (&a.padstack.copper_layer(layer).custom_shapes, &b.padstack.copper_layer(layer).custom_shapes);
            if pa.len() != pb.len() || pa.iter().zip(pb).any(|(x, y)| primitive_needs_update(x, y)) {
                primitives_differ = true;
            }
            if primitives_differ && first_differing_layer.is_none() {
                first_differing_layer = Some(layer);
            }
        }
        if primitives_differ {
            diff = true;
            if self.report.is_none() {
                return true;
            }
            let layer_name = first_differing_layer.map(|layer| self.board.layer_name(layer)).unwrap_or_default();
            self.say(|| format!("{name} shape primitives differ on layer {layer_name}."));
        }
        diff
    }

    fn zone_needs_update(&mut self, a: &Zone, b: &Zone) -> bool {
        let mut diff = false;
        let name = zone_description(self.board, a);
        test!(self, diff, a.corner_smoothing != b.corner_smoothing, format!("{name} corner smoothing setting differs."));
        test!(self, diff, a.corner_radius != b.corner_radius, format!("{name} corner smoothing radius differs."));
        test!(self, diff, a.name != b.name, format!("{name} name differs."));
        test!(self, diff, a.priority != b.priority, format!("{name} priority differs."));
        test!(self, diff, a.is_rule_area != b.is_rule_area, format!("{name} keep-out property differs."));
        test!(self, diff, a.do_not_allow_zone_fills != b.do_not_allow_zone_fills, format!("{name} keep out zone fill setting differs."));
        test!(self, diff, a.do_not_allow_footprints != b.do_not_allow_footprints, format!("{name} keep out footprints setting differs."));
        test!(self, diff, a.do_not_allow_pads != b.do_not_allow_pads, format!("{name} keep out pads setting differs."));
        test!(self, diff, a.do_not_allow_tracks != b.do_not_allow_tracks, format!("{name} keep out tracks setting differs."));
        test!(self, diff, a.do_not_allow_vias != b.do_not_allow_vias, format!("{name} keep out vias setting differs."));

        let inner_layer_expansion_allowed = b.layers.contains(IN1_CU);
        if !layers_match(a.layers, board_normalized(b.layers, self.board), inner_layer_expansion_allowed) {
            diff = true;
            if self.report.is_none() {
                return true;
            }
            self.say(|| format!("{name} layers differ."));
        }

        test!(self, diff, a.pad_connection != b.pad_connection, format!("{name} pad connection property differs."));
        test!(self, diff, a.clearance != b.clearance, format!("{name} local clearance differs."));
        test!(self, diff, a.thermal_gap != b.thermal_gap, format!("{name} thermal relief gap differs."));
        test!(self, diff, a.thermal_spoke_width != b.thermal_spoke_width, format!("{name} thermal relief spoke width differs."));
        test!(self, diff, a.min_thickness != b.min_thickness, format!("{name} min thickness differs."));
        test!(self, diff, a.island_removal_mode != b.island_removal_mode, format!("{name} remove islands setting differs."));
        test!(self, diff, a.min_island_area != b.min_island_area, format!("{name} minimum island size setting differs."));
        test!(self, diff, a.fill_mode != b.fill_mode, format!("{name} fill type differs."));
        test!(self, diff, a.hatch_thickness != b.hatch_thickness, format!("{name} hatch width differs."));
        test!(self, diff, a.hatch_gap != b.hatch_gap, format!("{name} hatch gap differs."));
        test!(self, diff, differs_d(a.hatch_orientation, b.hatch_orientation), format!("{name} hatch orientation differs."));
        test!(self, diff, a.hatch_smoothing_level != b.hatch_smoothing_level, format!("{name} hatch smoothing level differs."));
        test!(self, diff, a.hatch_smoothing_value != b.hatch_smoothing_value, format!("{name} hatch smoothing amount differs."));
        test!(self, diff, a.hatch_hole_min_area != b.hatch_hole_min_area, format!("{name} minimum hatch hole setting differs."));
        test!(self, diff, a.total_vertices() != b.total_vertices(), format!("{name} outline corner count differs."));

        if zone_corners_differ(a, b) {
            diff = true;
            self.say(|| format!("{name} corners differ."));
        }
        diff
    }

    fn footprint_vs_board_stackup(&mut self, footprint: &Footprint) {
        if self.report.is_none() || footprint.stackup_mode == StackupMode::ExpandInnerLayers {
            return;
        }
        let board_layers = self.board.enabled_layers.and(Lset::all_cu().or(Lset::user_defined_layers()));
        let only_in_fp = footprint.stackup_layers.without(board_layers);
        let cu_only_in_board = board_layers.without(footprint.stackup_layers).and(Lset::all_cu());
        let names = |layers: Lset| layers.ui_order().into_iter().map(|layer| self.board.layer_name(layer)).collect::<Vec<_>>().join(", ");
        let mut lines = Vec::new();
        if only_in_fp.count() > 0 {
            lines.push(format!("Footprint has {} layers not on board: {}", only_in_fp.count(), names(only_in_fp)));
        }
        if cu_only_in_board.count() > 0 {
            lines.push(format!("Board has {} copper layers not in footprint: {}", cu_only_in_board.count(), names(cu_only_in_board)));
        }
        if let Some(report) = self.report.as_mut() {
            report.extend(lines);
        }
    }

    fn compare(&mut self, footprint: &Footprint, temp: &Footprint, dummy: &Footprint, drc: bool) -> bool {
        let mut diff = false;
        self.footprint_vs_board_stackup(footprint);

        let kind = FP_THROUGH_HOLE | FP_SMD;
        test!(self, diff, footprint.attributes & kind != temp.attributes & kind, "Footprint types differ.".to_owned());
        test!(
            self,
            diff,
            footprint.allow_solder_mask_bridges != temp.allow_solder_mask_bridges,
            "'Allow bridged solder mask apertures between pads' settings differ.".to_owned()
        );

        if !drc {
            for (flag, what) in [
                (FP_BOARD_ONLY, "Not in schematic"),
                (FP_EXCLUDE_FROM_POS_FILES, "Exclude from position files"),
                (FP_EXCLUDE_FROM_BOM, "Exclude from bill of materials"),
                (FP_DNP, "Do not populate"),
            ] {
                test!(self, diff, footprint.attributes & flag != temp.attributes & flag, format!("'{what}' settings differ."));
            }
        }

        let mut stackup_diff = false;
        test!(self, stackup_diff, footprint.stackup_mode != temp.stackup_mode, "Footprint stackup mode differs.".to_owned());
        test!(self, stackup_diff, footprint.layer != temp.layer, "Footprint layers differ.".to_owned());
        if stackup_diff {
            diff = true;
            self.say(|| "Footprint stackup differs.".to_owned());
        }

        if !drc {
            let overrides = [
                (footprint.clearance.is_some() && footprint.clearance != temp.clearance, "Pad clearance overridden."),
                (footprint.solder_mask_margin.is_some() && footprint.solder_mask_margin != temp.solder_mask_margin, "Solder mask expansion overridden."),
                (footprint.solder_paste_margin.is_some() && footprint.solder_paste_margin != temp.solder_paste_margin, "Solder paste absolute clearance overridden."),
                (
                    footprint.solder_paste_margin_ratio.is_some() && footprint.solder_paste_margin_ratio != temp.solder_paste_margin_ratio,
                    "Solder paste relative clearance overridden.",
                ),
                (footprint.zone_connection != ZONE_CONNECTION_INHERITED && footprint.zone_connection != temp.zone_connection, "Zone connection overridden."),
            ];
            for (overridden, what) in overrides {
                if overridden {
                    diff = true;
                    if self.report.is_none() {
                        return true;
                    }
                    self.say(|| what.to_owned());
                }
            }
        }

        test!(self, diff, footprint.net_tie_pad_groups.len() != temp.net_tie_pad_groups.len(), "Net tie pad groups differ.".to_owned());
        for (index, group) in footprint.net_tie_pad_groups.iter().enumerate() {
            test!(self, diff, temp.net_tie_pad_groups.get(index) != Some(group), "Net tie pad groups differ.".to_owned());
        }

        let (a_shapes, b_shapes) = (sorted_drawings(dummy, |d| matches!(d, Drawing::Shape(_))), sorted_drawings(temp, |d| matches!(d, Drawing::Shape(_))));
        if a_shapes.len() != b_shapes.len() {
            diff = true;
            self.say(|| "Graphic item count differs.".to_owned());
        } else {
            for (a, b) in a_shapes.iter().zip(&b_shapes) {
                if let (Drawing::Shape(a), Drawing::Shape(b)) = (a, b) {
                    if shape_needs_update(a, b) {
                        diff = true;
                        let board = self.board;
                        self.say(|| format!("{} differs.", shape_description(board, Some(dummy), a, false)));
                    }
                }
            }
        }
        if diff && self.report.is_none() {
            return diff;
        }

        let (a_barcodes, b_barcodes) = (sorted_drawings(dummy, |d| matches!(d, Drawing::Barcode(_))), sorted_drawings(temp, |d| matches!(d, Drawing::Barcode(_))));
        if a_barcodes.len() != b_barcodes.len() {
            diff = true;
            self.say(|| "Barcode count differs.".to_owned());
        } else {
            for (a, b) in a_barcodes.iter().zip(&b_barcodes) {
                if let (Drawing::Barcode(a), Drawing::Barcode(b)) = (a, b) {
                    if a.text != b.text
                        || differs_pt(a.pos, b.pos)
                        || a.width != b.width
                        || a.height != b.height
                        || a.text_size != b.text_size
                        || a.kind != b.kind
                        || a.error_correction != b.error_correction
                    {
                        diff = true;
                        let board = self.board;
                        self.say(|| format!("{} differs.", barcode_description(board, a, false)));
                    }
                }
            }
        }
        if diff && self.report.is_none() {
            return diff;
        }

        let (a_frame, b_frame) = (footprint.frame(), temp.frame());
        let a_pads = ordered_set_by_less(footprint.pads.iter().collect::<Vec<_>>(), |a, b| cmp_pads(a, b, &a_frame));
        let b_pads = ordered_set_by_less(temp.pads.iter().collect::<Vec<_>>(), |a, b| cmp_pads(a, b, &b_frame));
        if a_pads.len() != b_pads.len() {
            diff = true;
            self.say(|| "Pad count differs.".to_owned());
        } else {
            for (a, b) in a_pads.iter().zip(&b_pads) {
                if self.pad_needs_update(a, b, footprint, temp) {
                    diff = true;
                }
            }
        }
        if diff && self.report.is_none() {
            return diff;
        }

        let a_zones = ordered_set_by_less(footprint.zones.iter().collect::<Vec<_>>(), cmp_footprint_zones);
        let b_zones = ordered_set_by_less(temp.zones.iter().collect::<Vec<_>>(), cmp_footprint_zones);
        if a_zones.len() != b_zones.len() {
            diff = true;
            self.say(|| "Rule area count differs.".to_owned());
        } else {
            for (a, b) in a_zones.iter().zip(&b_zones) {
                diff |= self.zone_needs_update(a, b);
            }
        }
        diff
    }
}

pub const COMPARE_DRC: i32 = 0x01;
pub const COMPARE_INSTANCE_TO_INSTANCE: i32 = 0x02;

pub fn footprint_diff(board: &Board, footprint: &Footprint, library: &Footprint, max_error: i32, compare_flags: i32, report: Option<&mut Vec<String>>) -> Option<bool> {
    let mut temp = library.clone();
    temp.drawings.retain(|drawing| matches!(drawing, Drawing::Shape(_) | Drawing::Barcode(_)));
    if compare_flags & COMPARE_INSTANCE_TO_INSTANCE == 0 {
        if footprint.is_flipped() != temp.is_flipped() {
            flip_footprint(board, &mut temp);
        }
        if footprint.pos != temp.pos {
            let delta = footprint.pos - temp.pos;
            move_footprint(&mut temp, delta);
        }
        if footprint.orient != temp.orient && !set_footprint_orientation(&mut temp, footprint.orient, max_error) {
            return None;
        }
    }
    for drawing in &mut temp.drawings {
        if let Drawing::Shape(shape) = drawing {
            normalize_for_compare(&mut shape.base);
        }
    }
    let mut dummy = footprint.clone();
    for drawing in &mut dummy.drawings {
        if let Drawing::Shape(shape) = drawing {
            normalize_for_compare(&mut shape.base);
        }
    }
    Some(Comparison { board, report }.compare(footprint, &temp, &dummy, compare_flags & COMPARE_DRC != 0))
}
