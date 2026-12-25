// Port of KiCad 10.0.8 pcbnew/drc/drc_test_provider_courtyard_clearance.cpp.

use crate::pcb::board::indices;
use crate::geom::box2::Box2I;
use crate::geom::shape::ShapeRef;
use crate::geom::vector2d::V2;
use crate::libeval::drc_rule::{DrcConstraintType, Severity};

use super::super::expr::item::ItemId;
use super::super::layer::{PcbLayerId, B_CRTYD, B_CU, F_CRTYD, F_CU, UNDEFINED_LAYER};
use super::super::pad::{PadAttrib, PadProp};
use super::code::DrcCode;
use super::engine::Constraint;
use super::geometry::Courtyard;
use super::item_props::has_hole;
use super::provider::DrcRun;

const CLEARANCE_FORMAT: &str = "(%s clearance %s; actual %s)";

fn eval(run: &DrcRun, a: usize, b: usize, layer: PcbLayerId) -> Constraint {
    let (a, b) = (ItemId::Footprint(a as u32), ItemId::Footprint(b as u32));
    run.engine.eval_rules(run.board, DrcConstraintType::CourtyardClearance, Some(a), Some(b), layer)
}

fn test_footprint_courtyard_definitions(run: &mut DrcRun) {
    if run.is_error_limit_exceeded(DrcCode::MalformedCourtyard)
        && run.is_error_limit_exceeded(DrcCode::MissingCourtyard)
        && run.is_error_limit_exceeded(DrcCode::OverlappingFootprints)
    {
        return;
    }
    let board = run.board;
    for (index, fp) in board.board.footprints.iter().enumerate() {
        if !run.report_progress_every(index, board.board.footprints.len(), 500) {
            return;
        }
        if !run.engine.examines_local_item(fp.uuid) {
            continue;
        }
        let courtyard = &board.courtyards[index];
        if courtyard.is_malformed() {
            if run.is_error_limit_exceeded(DrcCode::MalformedCourtyard) {
                continue;
            }
            for error in Courtyard::outline_errors(fp, board.design.max_error) {
                let mut violation = run.item(DrcCode::MalformedCourtyard, &[ItemId::Footprint(index as u32)], error.point, UNDEFINED_LAYER);
                violation.set_error_detail(&error.message);
                run.report_violation(violation);
            }
            continue;
        }
        if courtyard.front.outline_count() == 0 && courtyard.back.outline_count() == 0 {
            if run.is_error_limit_exceeded(DrcCode::MissingCourtyard) || fp.allow_missing_courtyard {
                continue;
            }
            let violation = run.item(DrcCode::MissingCourtyard, &[ItemId::Footprint(index as u32)], fp.pos, UNDEFINED_LAYER);
            run.report_violation(violation);
        }
    }
}

fn test_courtyard_clearances(run: &mut DrcRun, largest: i32) {
    let board = run.board;
    let pcb = board.board;
    let mut footprints: Vec<usize> = (0..pcb.footprints.len()).collect();
    footprints.sort_by_key(|&index| pcb.footprints[index].uuid);
    let fp_bboxes: Vec<Box2I> = indices(&pcb.footprints).map(|index| board.bounding_box(ItemId::Footprint(index))).collect();
    let front_bboxes: Vec<Box2I> = (0..pcb.footprints.len()).map(|index| board.courtyard(index, F_CRTYD).bbox(0)).collect();
    let back_bboxes: Vec<Box2I> = (0..pcb.footprints.len()).map(|index| board.courtyard(index, B_CRTYD).bbox(0)).collect();
    let examined: Vec<bool> = pcb.footprints.iter().map(|fp| run.engine.examines_local_item(fp.uuid)).collect();
    let no_hole_tests = |run: &DrcRun| run.is_error_limit_exceeded(DrcCode::PthInCourtyard) && run.is_error_limit_exceeded(DrcCode::NpthInCourtyard);
    for (position, &a) in footprints.iter().enumerate() {
        if !run.report_progress_every(position, footprints.len(), 100) {
            return;
        }
        if run.is_error_limit_exceeded(DrcCode::OverlappingFootprints) && no_hole_tests(run) {
            return;
        }
        let front_a = board.courtyard(a, F_CRTYD);
        let back_a = board.courtyard(a, B_CRTYD);
        if front_a.outline_count() == 0 && back_a.outline_count() == 0 && no_hole_tests(run) {
            continue;
        }
        let mut front_a_worst = front_bboxes[a];
        let mut back_a_worst = back_bboxes[a];
        front_a_worst.inflate_by(largest);
        back_a_worst.inflate_by(largest);
        let fp_a_bbox = fp_bboxes[a];
        for &b in &footprints[position + 1..] {
            if !examined[a] && !examined[b] {
                continue;
            }
            let front_b = board.courtyard(b, F_CRTYD);
            let back_b = board.courtyard(b, B_CRTYD);
            if front_b.outline_count() == 0 && back_b.outline_count() == 0 && no_hole_tests(run) {
                continue;
            }
            let fp_b_bbox = fp_bboxes[b];
            for (side_a, side_a_worst, side_b, side_b_bbox, copper, courtyard_layer) in [
                (front_a, front_a_worst, front_b, front_bboxes[b], F_CU, F_CRTYD),
                (back_a, back_a_worst, back_b, back_bboxes[b], B_CU, B_CRTYD),
            ] {
                if side_a.outline_count() > 0
                    && side_b.outline_count() > 0
                    && side_a_worst.intersects(&side_b_bbox)
                    && !run.is_error_limit_exceeded(DrcCode::OverlappingFootprints)
                {
                    let constraint = eval(run, a, b, copper);
                    let clearance = constraint.value.min();
                    if constraint.severity(run.engine) != Severity::Ignore && clearance >= 0 {
                        let mut actual = 0;
                        let mut pos = V2::ZERO;
                        if side_a.collide_shape(ShapeRef::PolySet(side_b), clearance, Some(&mut actual), Some(&mut pos)) {
                            let items = [ItemId::Footprint(a as u32), ItemId::Footprint(b as u32)];
                            let mut violation = run.item(DrcCode::OverlappingFootprints, &items, pos, courtyard_layer);
                            if clearance > 0 {
                                let detail =
                                    run.format_msg(CLEARANCE_FORMAT, &constraint.name(run.engine), f64::from(clearance), f64::from(actual));
                                violation.set_error_detail(&detail);
                            }
                            violation.rule = run.violating_rule(&constraint);
                            violation.path = DrcRun::two_shape_path(pos, ShapeRef::PolySet(side_a), ShapeRef::PolySet(side_b), actual);
                            run.report_violation(violation);
                        }
                    }
                }
            }
            let a_reaches_b = (front_a.outline_count() > 0 && front_a_worst.intersects(&fp_b_bbox))
                || (back_a.outline_count() > 0 && back_a_worst.intersects(&fp_b_bbox));
            let b_reaches_a = (front_b.outline_count() > 0 && front_bboxes[b].intersects(&fp_a_bbox))
                || (back_b.outline_count() > 0 && back_bboxes[b].intersects(&fp_a_bbox));
            let mut check_front = false;
            let mut check_back = false;
            if a_reaches_b || b_reaches_a {
                let passes = |constraint: Constraint| constraint.severity(run.engine) != Severity::Ignore && constraint.value.min() >= 0;
                check_front |= passes(eval(run, a, b, F_CU));
                check_front |= passes(eval(run, b, a, F_CU));
                check_back |= passes(eval(run, a, b, B_CU));
                check_back |= passes(eval(run, b, a, B_CU));
            }
            let test_pads_against_courtyards = |run: &mut DrcRun, pads_of: usize, courtyard_of: usize| {
                for (p, pad) in pcb.footprints[pads_of].pads.iter().enumerate() {
                    let code = match (pad.property, pad.attribute) {
                        (PadProp::Heatsink, _) => continue,
                        (_, PadAttrib::Pth) => DrcCode::PthInCourtyard,
                        (_, PadAttrib::Npth) => DrcCode::NpthInCourtyard,
                        _ => continue,
                    };
                    if run.is_error_limit_exceeded(code) {
                        continue;
                    }
                    let pad_item = ItemId::Pad { footprint: pads_of as u32, pad: p as u32 };
                    if !has_hole(pcb, pad_item) {
                        continue;
                    }
                    let hole = board.effective_hole_shape(pad_item).expect("a pad hole");
                    let front = board.courtyard(courtyard_of, F_CRTYD);
                    let back = board.courtyard(courtyard_of, B_CRTYD);
                    let collides = |courtyard: &crate::geom::shape_poly_set::ShapePolySet| {
                        courtyard.outline_count() > 0 && courtyard.collide_shape(ShapeRef::Segment(&hole), 0, None, None)
                    };
                    let layer = if check_front && collides(front) {
                        F_CRTYD
                    } else if check_back && collides(back) {
                        B_CRTYD
                    } else {
                        continue;
                    };
                    let violation = run.item(code, &[pad_item, ItemId::Footprint(courtyard_of as u32)], pad.pos, layer);
                    run.report_violation(violation);
                }
            };
            if a_reaches_b {
                test_pads_against_courtyards(run, b, a);
            }
            if b_reaches_a {
                test_pads_against_courtyards(run, a, b);
            }
        }
    }
}

pub fn run(run: &mut DrcRun) -> bool {
    let largest = run.engine.query_worst_constraint(DrcConstraintType::CourtyardClearance, false).map_or(0, |worst| worst.value.min());
    test_footprint_courtyard_definitions(run);
    if run.cancelled {
        return false;
    }
    test_courtyard_clearances(run, largest);
    !run.cancelled
}
