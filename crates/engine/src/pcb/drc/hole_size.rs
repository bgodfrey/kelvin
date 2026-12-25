// Port of KiCad 10.0.8 pcbnew/drc/drc_test_provider_hole_size.cpp.

use crate::pcb::board::indices;
use crate::geom::vector2d::V2;
use crate::libeval::drc_rule::{DrcConstraintType, Severity};
use crate::properties::ItemRef;

use super::super::expr::item::ItemId;
use super::super::layer::UNDEFINED_LAYER;
use super::super::track::ViaType;
use super::code::DrcCode;
use super::provider::DrcRun;

pub fn run(run: &mut DrcRun) -> bool {
    let board = run.board.board;
    if !run.is_error_limit_exceeded(DrcCode::DrillOutOfRange) {
        let footprints: Vec<u32> = indices(&board.footprints).collect();
        run.for_each_unit(&footprints, |run, &footprint| {
            for pad in indices(&board.footprint(footprint).pads) {
                let item = ItemId::Pad { footprint, pad };
                if !run.is_error_limit_exceeded(DrcCode::DrillOutOfRange) && run.engine.examines_item(item.uuid(board)) {
                    check_pad_hole(run, item);
                }
            }
        });
    }
    if !run.is_error_limit_exceeded(DrcCode::MicroviaDrillOutOfRange) || !run.is_error_limit_exceeded(DrcCode::DrillOutOfRange) {
        let tracks: Vec<u32> = indices(&board.tracks).collect();
        run.for_each_unit(&tracks, |run, &index| {
            let item = ItemId::Track(index);
            let ItemRef::Via(via) = item.view(board) else { return };
            if !run.engine.examines_item(via.uuid) {
                return;
            }
            let exceed_micro = run.is_error_limit_exceeded(DrcCode::MicroviaDrillOutOfRange);
            let exceed_std = run.is_error_limit_exceeded(DrcCode::DrillOutOfRange);
            if exceed_micro && exceed_std {
                return;
            }
            check_via_hole(run, item, exceed_micro, exceed_std);
        });
    }
    true
}

fn pad_hole_radius_offset(drill: V2, along_x: bool) -> V2 {
    if drill.x == drill.y {
        drill.resize(drill.x / 2)
    } else if along_x {
        V2::new(drill.x / 2, 0)
    } else {
        V2::new(0, drill.y / 2)
    }
}

fn check_pad_hole(run: &mut DrcRun, item: ItemId) {
    let ItemRef::Pad(pad) = item.view(run.board.board) else { unreachable!("a pad item is a pad") };
    let drill = pad.padstack.drill.size;
    let hole_minor = drill.x.min(drill.y);
    let hole_major = drill.x.max(drill.y);
    if hole_minor == 0 {
        return;
    }
    let constraint = run.engine.eval_rules(run.board, DrcConstraintType::HoleSize, Some(item), None, UNDEFINED_LAYER);
    if constraint.severity(run.engine) == Severity::Ignore {
        return;
    }
    let mut fail_min = false;
    let mut fail_max = false;
    let mut constraint_value = 0;
    let mut point_b = pad.pos;
    if constraint.value.has_max() && hole_major > constraint.value.max() {
        fail_max = true;
        constraint_value = constraint.value.max();
        point_b = pad.pos - pad_hole_radius_offset(drill, drill.x > drill.y);
    }
    if constraint.value.has_min() && hole_minor < constraint.value.min() {
        fail_min = true;
        constraint_value = constraint.value.min();
        point_b = pad.pos - pad_hole_radius_offset(drill, drill.x < drill.y);
    }
    if !fail_min && !fail_max {
        return;
    }
    let mut violation = run.item(DrcCode::DrillOutOfRange, &[item], pad.pos, UNDEFINED_LAYER);
    violation.path = Some((pad.pos, point_b));
    let mut name = constraint.name(run.engine);
    if fail_min {
        if constraint.parent_rule.is_some_and(|rule| run.engine.rules[rule].is_implicit()) {
            name = "board setup constraints".to_string();
        }
        violation.set_error_detail(&run.format_msg("(%s min hole %s; actual %s)", &name, f64::from(constraint_value), f64::from(hole_minor)));
    } else {
        violation.set_error_detail(&run.format_msg("(%s max hole %s; actual %s)", &name, f64::from(constraint_value), f64::from(hole_major)));
    }
    violation.rule = run.violating_rule(&constraint);
    run.report_violation(violation);
}

fn check_via_hole(run: &mut DrcRun, item: ItemId, exceed_micro: bool, exceed_std: bool) {
    let ItemRef::Via(via) = item.view(run.board.board) else { unreachable!("a via item is a via") };
    let code = if via.via_type == ViaType::Micro {
        if exceed_micro {
            return;
        }
        DrcCode::MicroviaDrillOutOfRange
    } else {
        if exceed_std {
            return;
        }
        DrcCode::DrillOutOfRange
    };
    let constraint = run.engine.eval_rules(run.board, DrcConstraintType::HoleSize, Some(item), None, UNDEFINED_LAYER);
    let drill = run.via_drill_value(via, item);
    let Some(detail) = run.out_of_range_detail(&constraint, "hole", drill) else { return };
    let mut violation = run.item(code, &[item], via.pos, UNDEFINED_LAYER);
    violation.path = Some((via.pos, via.pos - V2::new(drill, drill).resize(drill / 2)));
    violation.set_error_detail(&detail);
    violation.rule = run.violating_rule(&constraint);
    run.report_violation(violation);
}
