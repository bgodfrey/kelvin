// Port of KiCad 10.0.8 pcbnew/drc/drc_test_provider_footprint_checks.cpp, with FOOTPRINT::CheckFootprintAttributes,
// GetLikelyAttribute, GetTypeName, CheckPads, CheckNetTies, CheckNetTiePadGroups and PAD::CheckPad, doCheckPad.

use std::borrow::Cow;
use crate::pcb::board::indices;
use std::collections::{BTreeMap, BTreeSet};

use crate::geom::convert_basic_shapes_to_polygon::transform_oval_to_polygon;
use crate::geom::shape::{ErrorLoc, Shape};
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::util::ki_round;
use crate::geom::vector2d::V2;

use super::super::expr::ExprBoard;
use super::super::expr::item::ItemId;
use super::super::footprint::{Footprint, FP_SMD, FP_THROUGH_HOLE};
use super::super::item::Drawing;
use super::super::item_hit::{drawing_hit_point, zone_hit_point};
use super::super::layer::{Lset, PcbLayerId, B_CU, B_MASK, B_PASTE, F_CU, F_MASK, F_PASTE, IN1_CU};
use super::super::pad::{Pad, PadAttrib, PadProp};
use super::super::padstack::{DrillShape, PadShape};
use super::code::DrcCode;
use super::item_props::has_drilled_hole;
use super::provider::DrcRun;

pub(crate) fn likely_attribute(fp: &Footprint) -> i32 {
    let (mut smd_count, mut tht_count) = (0, 0);
    for pad in &fp.pads {
        if matches!(pad.property, PadProp::FiducialGlbl | PadProp::FiducialLocal | PadProp::Heatsink | PadProp::Castellated | PadProp::Mechanical) {
            continue;
        }
        match pad.attribute {
            PadAttrib::Pth => tht_count += 1,
            PadAttrib::Smd if pad.is_on_copper_layer() => smd_count += 1,
            _ => {}
        }
    }
    if tht_count > 0 {
        FP_THROUGH_HOLE
    } else if smd_count > 0 {
        FP_SMD
    } else {
        0
    }
}

fn type_name(fp: &Footprint) -> &'static str {
    if fp.attributes & FP_SMD == FP_SMD {
        "SMD"
    } else if fp.attributes & FP_THROUGH_HOLE == FP_THROUGH_HOLE {
        "Through hole"
    } else {
        "Other"
    }
}

pub(crate) fn check_footprint_attributes(fp: &Footprint) -> Option<String> {
    let likely = likely_attribute(fp) & (FP_SMD | FP_THROUGH_HOLE);
    let set = fp.attributes & (FP_SMD | FP_THROUGH_HOLE);
    if set == 0 || likely == 0 || set == likely {
        return None;
    }
    Some(match likely {
        FP_THROUGH_HOLE => format!("(expected 'Through hole'; actual '{}')", type_name(fp)),
        _ => format!("(expected 'SMD'; actual '{}')", type_name(fp)),
    })
}

fn do_check_pad(run: &DrcRun, footprint: u32, index: u32, layer: PcbLayerId, errors: &mut Vec<(DrcCode, Cow<'static, str>)>) {
    let pad = run.board.board.pad(footprint, index);
    let max_error = run.board.design.max_error;
    let props = &pad.padstack.copper_layer(layer).shape;
    let mut pad_size = props.size;
    if props.shape == PadShape::Custom {
        let size = run.board.pad_shapes(footprint, index).bbox.size();
        pad_size = V2::new(size.x as i32, size.y as i32);
    } else if pad_size.x <= 0 || (pad_size.y <= 0 && props.shape != PadShape::Circle) {
        errors.push((DrcCode::PadstackInvalid, "(Pad must have a positive size)".into()));
    }
    let drill = pad.padstack.drill.size;
    if pad.is_on_copper_layer() && drill.x > 0 {
        let min_drill_size = 4;
        if drill.x <= min_drill_size || drill.y <= min_drill_size {
            let msg = format!("(PTH pad hole size must be larger than {})", run.string_from_value(f64::from(min_drill_size), true));
            errors.push((DrcCode::PadstackInvalid, msg.into()));
        }
        let mut pad_outline = ShapePolySet::new();
        pad.transform_shape_to_polygon(&mut pad_outline, layer, 0, max_error, ErrorLoc::Inside, max_error);
        if pad.attribute == PadAttrib::Pth {
            let hole = pad.effective_hole_shape();
            let mut hole_outline = ShapePolySet::new();
            let seg = hole.get_seg();
            transform_oval_to_polygon(&mut hole_outline, seg.a, seg.b, hole.width(), max_error, ErrorLoc::Outside, 0);
            let mut copper = pad_outline;
            copper.boolean_subtract(&hole_outline);
            if copper.is_empty() {
                errors.push((DrcCode::Padstack, "(PTH pad hole leaves no copper)".into()));
            }
        } else if !pad_outline.collide_point(pad.pos, 0, None, None) {
            errors.push((DrcCode::Padstack, "(pad hole not inside pad shape)".into()));
        }
    }
    if pad.padstack.copper_layer(F_CU).clearance.unwrap_or(0) < 0 {
        errors.push((DrcCode::Padstack, "(negative local clearance values have no effect)".into()));
    }
    if let Some(margin) = pad.padstack.solder_mask_margin.filter(|&margin| margin < 0) {
        let abs_margin = margin.abs();
        if props.shape == PadShape::Custom {
            let primitives = &pad.padstack.copper_layer(layer).custom_shapes;
            let too_small = primitives.iter().any(|primitive| {
                let bbox = primitive.shape.base.bounding_box(max_error);
                i64::from(abs_margin) > bbox.width() || i64::from(abs_margin) > bbox.height()
            });
            if too_small {
                errors.push((
                    DrcCode::Padstack,
                    "(negative solder mask clearance is larger than some shape primitives; results may be surprising)".into(),
                ));
            }
        } else if abs_margin > pad_size.x || abs_margin > pad_size.y {
            errors.push((DrcCode::Padstack, "(negative solder mask clearance is larger than pad; no solder mask will be generated)".into()));
        }
    }
    let paste_margin = pad.padstack.solder_paste_margin.unwrap_or(0);
    let ratio = pad.padstack.solder_paste_margin_ratio.unwrap_or(0.0);
    let paste_x = pad_size.x + paste_margin + ki_round(f64::from(pad_size.x) * ratio);
    let paste_y = pad_size.y + paste_margin + ki_round(f64::from(pad_size.y) * ratio);
    if paste_x <= 0 || paste_y <= 0 {
        errors.push((
            DrcCode::Padstack,
            "(negative solder paste margin is larger than pad; no solder paste mask will be generated)".into(),
        ));
    }
    match props.shape {
        PadShape::RoundRect => {
            if props.round_rect_radius_ratio < 0.0 {
                errors.push((DrcCode::PadstackInvalid, "(negative corner radius is not allowed)".into()));
            } else if props.round_rect_radius_ratio > 50.0 {
                errors.push((DrcCode::Padstack, "(corner size will make pad circular)".into()));
            }
        }
        PadShape::ChamferedRect => {
            if props.chamfered_rect_ratio < 0.0 {
                errors.push((DrcCode::PadstackInvalid, "(negative corner chamfer is not allowed)".into()));
            } else if props.chamfered_rect_ratio > 50.0 {
                errors.push((DrcCode::PadstackInvalid, "(corner chamfer is too large)".into()));
            }
        }
        PadShape::Trapezoid => {
            let delta = props.trapezoid_delta_size;
            let size = props.size;
            if (delta.x < 0 && delta.x < -size.y)
                || (delta.x > 0 && delta.x > size.y)
                || (delta.y < 0 && delta.y < -size.x)
                || (delta.y > 0 && delta.y > size.x)
            {
                errors.push((DrcCode::PadstackInvalid, "(trapezoid delta is too large)".into()));
            }
        }
        _ => {}
    }
    if props.shape == PadShape::Custom && pad.merge_primitives_as_polygon(layer, max_error, ErrorLoc::Inside).outline_count() > 1 {
        errors.push((DrcCode::PadstackInvalid, "(custom pad shape must resolve to a single polygon)".into()));
    }
}

fn padstack(errors: &mut Vec<(DrcCode, Cow<'static, str>)>, msg: &'static str) {
    errors.push((DrcCode::Padstack, msg.into()));
}

pub(crate) fn check_pad(run: &DrcRun, footprint: u32, index: u32) -> Vec<(DrcCode, Cow<'static, str>)> {
    let mut errors = Vec::new();
    let pad: &Pad = run.board.board.pad(footprint, index);
    for layer in pad.padstack.unique_layers() {
        do_check_pad(run, footprint, index, layer, &mut errors);
    }
    let layers = pad.padstack.layer_set;
    let drill = pad.padstack.drill.size;
    if !layers.contains(F_CU) && !layers.contains(B_CU) && (drill.x != 0 || drill.y != 0) && pad.attribute != PadAttrib::Npth {
        padstack(&mut errors, "(plated through holes normally have a copper pad on at least one outer layer)");
    }
    let attribute = pad.attribute;
    match pad.property {
        PadProp::FiducialGlbl | PadProp::FiducialLocal if attribute == PadAttrib::Npth => padstack(&mut errors, "('fiducial' pads are normally plated)"),
        PadProp::Testpoint if attribute == PadAttrib::Npth => padstack(&mut errors, "('testpoint' pads are normally plated)"),
        PadProp::Heatsink if attribute == PadAttrib::Npth => padstack(&mut errors, "('heatsink' pads are normally plated)"),
        PadProp::Castellated if attribute != PadAttrib::Pth => padstack(&mut errors, "('castellated' pads are normally PTH)"),
        PadProp::Bga if attribute != PadAttrib::Smd => padstack(&mut errors, "('BGA' property is for SMD pads)"),
        PadProp::Mechanical if attribute != PadAttrib::Pth => padstack(&mut errors, "('mechanical' pads are normally PTH)"),
        PadProp::Pressfit if attribute != PadAttrib::Pth || !has_drilled_hole(run.board.board, ItemId::Pad { footprint, pad: index }) => {
            padstack(&mut errors, "('press-fit' pads are normally PTH with round holes)")
        }
        _ => {}
    }
    match attribute {
        PadAttrib::Npth | PadAttrib::Pth => {
            if drill.x <= 0 || (drill.y <= 0 && pad.padstack.drill.shape == DrillShape::Oblong) {
                errors.push((DrcCode::PadThWithNoHole, "".into()));
            }
        }
        PadAttrib::Conn | PadAttrib::Smd => {
            if attribute == PadAttrib::Conn && (layers.contains(B_PASTE) || layers.contains(F_PASTE)) {
                padstack(&mut errors, "(connector pads normally have no solder paste; use a SMD pad instead)");
            }
            if drill.x > 0 || drill.y > 0 {
                errors.push((DrcCode::PadstackInvalid, "(SMD pad has a hole)".into()));
            }
            let on = |layer| pad.is_on_layer(layer);
            if on(F_CU) && on(B_CU) {
                padstack(&mut errors, "(SMD pad has copper on both sides of the board)");
            } else if on(F_CU) {
                if on(B_MASK) {
                    padstack(&mut errors, "(SMD pad has copper and mask layers on different sides of the board)");
                } else if on(B_PASTE) {
                    padstack(&mut errors, "(SMD pad has copper and paste layers on different sides of the board)");
                }
            } else if on(B_CU) {
                if on(F_MASK) {
                    padstack(&mut errors, "(SMD pad has copper and mask layers on different sides of the board)");
                } else if on(F_PASTE) {
                    padstack(&mut errors, "(SMD pad has copper and paste layers on different sides of the board)");
                }
            } else if layers.and(Lset::internal_cu()).any() {
                padstack(&mut errors, "(SMD pad has no outer layers)");
            }
        }
    }
    errors
}

pub(crate) fn check_net_tie_pad_groups(fp: &Footprint) -> Vec<String> {
    let mut errors = Vec::new();
    let mut pad_numbers = BTreeSet::new();
    for number in super::item_props::map_pad_numbers_to_net_tie_groups(fp).into_keys() {
        match fp.pads.iter().find(|pad| pad.number == number) {
            None => errors.push(format!("(net-tie pad group contains unknown pad number {number})")),
            Some(pad) => {
                if !pad_numbers.insert(pad.number.clone()) {
                    errors.push(format!("(pad {number} appears in more than one net-tie pad group)"));
                }
            }
        }
    }
    errors
}

pub(crate) fn check_net_ties(board: &ExprBoard, footprint: u32) -> Vec<(Vec<ItemId>, V2)> {
    let fp = board.board.footprint(footprint);
    let groups = super::item_props::map_pad_numbers_to_net_tie_groups(fp);
    let mut copper: Vec<ItemId> = Vec::new();
    for (index, drawing) in (0..).zip(fp.drawings.iter()) {
        if matches!(drawing, Drawing::Shape(_)) && drawing.layer_set().and(Lset::all_cu()).any() {
            copper.push(ItemId::FpDrawing { footprint, drawing: index });
        }
    }
    for (index, zone) in (0..).zip(fp.zones.iter()) {
        if !zone.is_rule_area && zone.layers.and(Lset::all_cu()).any() {
            copper.push(ItemId::FpZone { footprint, zone: index });
        }
    }
    let pad_item = |pad: usize| ItemId::Pad { footprint, pad: pad as u32 };
    let max_error = board.design.max_error;
    let mut out = Vec::new();
    for layer in [F_CU, IN1_CU, B_CU] {
        let mut outlines = ShapePolySet::new();
        for &item in &copper {
            if item.is_on_layer(board.board, layer) {
                board.transform_shape_to_polygon(item, &mut outlines, layer, 0, max_error, ErrorLoc::Outside);
            }
        }
        outlines.simplify();
        let mut by_outline: BTreeMap<i32, Vec<usize>> = BTreeMap::new();
        for pad in 0..fp.pads.len() {
            let shape = board.effective_shape(pad_item(pad), layer);
            for outline in 0..outlines.outline_count() {
                let chain = Shape::LineChain(Box::new(outlines.coutline(outline as i32).clone()));
                if shape.as_ref().collide(&chain.as_ref(), 0, None, None) {
                    by_outline.entry(outline).or_default().push(pad);
                }
            }
        }
        for (outline, pads) in by_outline {
            let Some((&first, rest)) = pads.split_first() else { continue };
            let group = |pad: usize| groups.get(&fp.pads[pad].number).copied().unwrap_or(-1);
            for &this in rest {
                if group(this) < 0 || group(this) != group(first) {
                    let middle = (fp.pads[first].pos + fp.pads[this].pos) / 2.0;
                    let position = outlines.coutline(outline as i32).nearest_point(middle, false);
                    let hit = |item: ItemId| match item {
                        ItemId::FpDrawing { drawing, .. } => {
                            drawing_hit_point(board.board, Some(fp), &fp.drawings[drawing as usize], position, 1).unwrap_or(false)
                        }
                        ItemId::FpZone { zone, .. } => zone_hit_point(&fp.zones[zone as usize], position, 1),
                        _ => false,
                    };
                    let (a, b) = (pad_item(first), pad_item(this));
                    let shorting = copper.iter().copied().find(|&item| hit(item));
                    out.push((shorting.map_or(vec![a, b], |item| vec![item, a, b]), position));
                }
            }
        }
    }
    out
}

fn report(run: &mut DrcRun, item: ItemId, code: DrcCode, msg: &str, position: V2, layer: PcbLayerId) {
    let mut violation = run.item(code, &[item], position, layer);
    if !msg.is_empty() {
        violation.set_error_detail(msg);
    }
    run.report_violation(violation);
}

pub fn run(run: &mut DrcRun) -> bool {
    let board = run.board.board;
    for (f, fp) in (0..).zip(board.footprints.iter()) {
        let footprint = f;
        let fp_item = ItemId::Footprint(footprint);
        if !run.is_error_limit_exceeded(DrcCode::FootprintTypeMismatch) {
            if let Some(msg) = check_footprint_attributes(fp) {
                report(run, fp_item, DrcCode::FootprintTypeMismatch, &msg, fp.pos, fp.layer);
            }
        }
        if !run.is_error_limit_exceeded(DrcCode::FootprintScaledWithPads) && !fp.pads.is_empty() && board.kicad11.as_deref().is_some_and(|origin| origin.is_scaled(&fp.uuid.to_string())) {
            report(run, fp_item, DrcCode::FootprintScaledWithPads, "", fp.pos, fp.layer);
        }
        if !run.is_error_limit_exceeded(DrcCode::PadThWithNoHole) || !run.is_error_limit_exceeded(DrcCode::Padstack) {
            for index in indices(&fp.pads) {
                let item = ItemId::Pad { footprint, pad: index };
                for (code, msg) in check_pad(run, footprint, index) {
                    if !run.is_error_limit_exceeded(code) {
                        report(run, item, code, &msg, fp.pads[index as usize].pos, item.layer(board));
                    }
                }
            }
        }
        if fp.is_net_tie() {
            if !run.is_error_limit_exceeded(DrcCode::ShortingItems) {
                for (items, position) in check_net_ties(run.board, footprint) {
                    let violation = run.item(DrcCode::ShortingItems, &items, position, fp.layer);
                    run.report_violation(violation);
                }
            }
            for msg in check_net_tie_pad_groups(fp) {
                report(run, fp_item, DrcCode::Footprint, &msg, fp.pos, fp.layer);
            }
        }
    }
    true
}
