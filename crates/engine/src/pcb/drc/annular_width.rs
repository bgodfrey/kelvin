// Port of KiCad 10.0.8 pcbnew/drc/drc_test_provider_annular_width.cpp, with FOOTPRINT::GetPads.

use crate::pcb::board::indices;
use crate::geom::shape::{ErrorLoc, ShapeRef};
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::trigo::rotate_point_around;
use crate::geom::util::ki_round;
use crate::geom::vector2d::V2;
use crate::libeval::drc_rule::{DrcConstraintType, Severity};
use crate::properties::ItemRef;

use super::super::expr::item::ItemId;
use super::super::footprint_hull::transform_hole_to_polygon;
use super::super::layer::{PcbLayerId, B_CU, F_CU};
use super::super::pad::{Pad, PadAttrib};
use super::super::padstack::{PadShape, PadstackMode};
use super::super::shape_geom::geom_angle;
use super::code::DrcCode;
use super::engine::Constraint;
use super::provider::DrcRun;

fn has_hole(pad: &Pad) -> bool {
    pad.padstack.drill.size.x > 0 && pad.padstack.drill.size.y > 0
}

fn pad_annulus_pts(run: &DrcRun, footprint: u32, index: u32, layer: PcbLayerId, constraint: &Constraint, same_num_pads: &[u32]) -> (V2, V2) {
    let board = run.board.board;
    let fp = board.footprint(footprint);
    let pad = &fp.pads[index as usize];
    let props = &pad.padstack.copper_layer(layer).shape;
    let max_error = run.board.design.max_error;
    let bbox_of = |p: u32| run.board.pad_shapes(footprint, p).bbox;
    let pad_bbox = bbox_of(index);
    let (mut pt_a, mut pt_b) = (V2::ZERO, V2::ZERO);
    let mut handled = false;
    if props.offset == V2::ZERO {
        let size = pad.padstack.copper_layer(F_CU).shape.size;
        let drill = pad.padstack.drill.size;
        let x_dist = ki_round(f64::from(size.x - drill.x) / 2.0);
        let y_dist = ki_round(f64::from(size.y - drill.y) / 2.0);
        if y_dist < x_dist {
            pt_a = pad.pos - V2::new(0, drill.y / 2);
            pt_b = pad.pos - V2::new(0, size.y / 2);
        } else {
            pt_a = pad.pos - V2::new(drill.x / 2, 0);
            pt_b = pad.pos - V2::new(size.x / 2, 0);
        }
        let orientation = geom_angle(pad.padstack.orientation);
        rotate_point_around(&mut pt_a, pad.pos, orientation);
        rotate_point_around(&mut pt_b, pad.pos, orientation);
        handled = match props.shape {
            PadShape::ChamferedRect => props.chamfered_rect_ratio <= 0.30,
            PadShape::Circle | PadShape::Oval | PadShape::Rectangle | PadShape::RoundRect => true,
            _ => false,
        };
    }
    let overlapping: Vec<u32> =
        same_num_pads.iter().copied().filter(|&p| fp.pads[p as usize].is_on_layer(layer) && pad_bbox.intersects(&bbox_of(p))).collect();
    let mut overlap_has_constraining_hole = false;
    let mut overlap_covers_this_pad = false;
    for &p in &overlapping {
        if bbox_of(p).contains_box(&pad_bbox) {
            overlap_covers_this_pad = true;
        }
        let other = &fp.pads[p as usize];
        if has_hole(other) && pad_bbox.intersects(&other.effective_hole_shape().bbox(0)) {
            overlap_has_constraining_hole = true;
        }
        if overlap_covers_this_pad && overlap_has_constraining_hole {
            break;
        }
    }
    let value = &constraint.value;
    if handled && !overlapping.is_empty() && !overlap_has_constraining_hole && !overlap_covers_this_pad && value.has_min() && !value.has_max() {
        if props.shape == PadShape::Circle || (pt_a - pt_b).euclidean_norm() >= value.min() {
            return (pt_a, pt_b);
        }
    }
    if !handled || !overlapping.is_empty() {
        let slot = pad.effective_hole_shape();
        let mut pad_outline = ShapePolySet::new();
        pad.transform_shape_to_polygon(&mut pad_outline, layer, 0, max_error, ErrorLoc::Inside, max_error);
        let outline = if same_num_pads.is_empty() {
            Some(pad_outline)
        } else if value.has_min() {
            let mut aggregate = pad_outline;
            let mut other_pad_holes = ShapePolySet::new();
            for &p in same_num_pads {
                let same_num_pad = &fp.pads[p as usize];
                same_num_pad.transform_shape_to_polygon(&mut aggregate, layer, 0, max_error, ErrorLoc::Outside, max_error);
                transform_hole_to_polygon(same_num_pad, &mut other_pad_holes, 0, max_error, ErrorLoc::Inside);
            }
            aggregate.boolean_subtract(&other_pad_holes);
            Some(aggregate)
        } else {
            None
        };
        if let Some(outline) = outline {
            if !outline.collide_point(pad.pos, 0, None, None) {
                return (pad.pos, pad.pos);
            }
            ShapeRef::PolySet(&outline).nearest_points(&ShapeRef::Segment(&slot), &mut pt_a, &mut pt_b);
        }
    }
    (pt_a, pt_b)
}

fn check_constraint(run: &mut DrcRun, constraint: &Constraint, item: ItemId, position: V2, pt_a: V2, pt_b: V2, layer: PcbLayerId) {
    if constraint.severity(run.engine) == Severity::Ignore {
        return;
    }
    let board = run.board.board;
    let width = (pt_a - pt_b).euclidean_norm();
    let mode = match item.view(board) {
        ItemRef::Via(via) => via.padstack.mode,
        ItemRef::Pad(pad) => pad.padstack.mode,
        _ => PadstackMode::Normal,
    };
    let layer_desc = || {
        if layer == F_CU || layer == B_CU || mode != PadstackMode::FrontInnerBack {
            board.layer_name(layer)
        } else {
            "Inner Layers".to_string()
        }
    };
    let (mut v_min, mut v_max) = (0, 0);
    let (mut fail_min, mut fail_max) = (false, false);
    if constraint.value.has_min() {
        v_min = constraint.value.min();
        fail_min = width < v_min;
    }
    if constraint.value.has_max() {
        v_max = constraint.value.max();
        fail_max = width > v_max;
    }
    if !fail_min && !fail_max {
        return;
    }
    let name = constraint.name(run.engine);
    let mut violation = run.item(DrcCode::AnnularWidth, &[item], position, layer);
    violation.path = Some((pt_a, pt_b));
    if fail_min {
        let detail = if mode == PadstackMode::Normal {
            run.format_msg("(%s min annular width %s; actual %s)", &name, f64::from(v_min), f64::from(width))
        } else {
            run.format_msg_with("(%s min annular width %s; actual %s on %s)", &name, f64::from(v_min), f64::from(width), Some(&layer_desc()))
        };
        violation.set_error_detail(&detail);
    }
    if fail_max {
        violation.set_error_detail(&run.format_msg("(%s max annular width %s; actual %s)", &name, f64::from(v_max), f64::from(width)));
    }
    violation.rule = run.violating_rule(constraint);
    run.report_violation(violation);
}

fn check_annular_width(run: &mut DrcRun, item: ItemId) -> bool {
    if run.is_error_limit_exceeded(DrcCode::AnnularWidth) {
        return false;
    }
    let board = run.board.board;
    match item.view(board) {
        ItemRef::Via(via) => {
            for layer in via.padstack.unique_layers() {
                let constraint = run.engine.eval_rules(run.board, DrcConstraintType::AnnularWidth, Some(item), None, layer);
                let pt_a = via.pos - V2::new(run.via_drill_value(via, item) / 2, 0);
                let pt_b = via.pos - V2::new(via.width(layer) / 2, 0);
                check_constraint(run, &constraint, item, via.pos, pt_a, pt_b, layer);
            }
        }
        ItemRef::Pad(pad) => {
            if !has_hole(pad) || pad.attribute != PadAttrib::Pth {
                return true;
            }
            let ItemId::Pad { footprint, pad: index } = item else { unreachable!("a pad item is a pad") };
            let fp = board.footprint(footprint);
            let same_num_pads: Vec<u32> = indices(&fp.pads).filter(|&p| p != index && fp.pads[p as usize].number == pad.number).collect();
            for layer in pad.padstack.unique_layers() {
                let constraint = run.engine.eval_rules(run.board, DrcConstraintType::AnnularWidth, Some(item), None, layer);
                let (pt_a, pt_b) = pad_annulus_pts(run, footprint, index, layer, &constraint, &same_num_pads);
                check_constraint(run, &constraint, item, pad.pos, pt_a, pt_b, layer);
            }
        }
        _ => {}
    }
    true
}

fn calc_effort(board: &super::super::board::Board, item: ItemId) -> usize {
    match item.view(board) {
        ItemRef::Via(_) => 1,
        ItemRef::Pad(pad) => {
            if !has_hole(pad) || pad.attribute != PadAttrib::Pth {
                return 0;
            }
            let mut effort = 0;
            for layer in pad.padstack.unique_layers() {
                let props = &pad.padstack.copper_layer(layer).shape;
                if props.offset == V2::ZERO {
                    match props.shape {
                        PadShape::ChamferedRect if props.chamfered_rect_ratio > 0.30 => {}
                        PadShape::ChamferedRect | PadShape::Circle | PadShape::Oval | PadShape::Rectangle | PadShape::RoundRect => effort += 1,
                        _ => {}
                    }
                }
                effort += 5;
            }
            effort
        }
        _ => 0,
    }
}

pub fn run(run: &mut DrcRun) -> bool {
    if run.is_error_limit_exceeded(DrcCode::AnnularWidth) || !run.engine.has_rules_for_constraint_type(DrcConstraintType::AnnularWidth) {
        return true;
    }
    let board = run.board.board;
    let pads = || (0..).zip(board.footprints.iter()).flat_map(|(f, fp)| indices(&fp.pads).map(move |pad| ItemId::Pad { footprint: f, pad }));
    let tracks = || indices(&board.tracks).map(ItemId::Track);
    let total: usize = tracks().chain(pads()).map(|item| calc_effort(board, item)).sum();
    let mut done = 0;
    for index in indices(&board.tracks) {
        let item = ItemId::Track(index);
        done += calc_effort(board, item);
        if !run.report_progress_every(done, total, 500) {
            return false;
        }
        if run.engine.examines_item(item.uuid(board)) && !check_annular_width(run, item) {
            break;
        }
    }
    for (f, fp) in (0..).zip(board.footprints.iter()) {
        for pad in indices(&fp.pads) {
            let item = ItemId::Pad { footprint: f, pad };
            done += calc_effort(board, item);
            if !run.report_progress_every(done, total, 500) {
                return false;
            }
            if run.engine.examines_item(item.uuid(board)) && !check_annular_width(run, item) {
                break;
            }
        }
    }
    true
}
