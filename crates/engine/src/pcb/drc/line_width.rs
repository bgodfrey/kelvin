// Port of BackplaneWorks KiCad 10.99.0-bp.17.3 pcbnew/drc/drc_test_provider_line_width.cpp.

use crate::libeval::drc_rule::{DrcConstraintType, Severity};
use crate::properties::ItemRef;

use super::super::expr::item::ItemId;
use super::super::item::{PCB_SHAPE_T, PCB_TEXTBOX_T};
use super::super::layer::Lset;
use super::code::DrcCode;
use super::describe::item_position;
use super::provider::DrcRun;

fn check_line_width(run: &mut DrcRun, item: ItemId, width: i32) {
    let layer = item.layer(run.board.board);
    let constraint = run.engine.eval_rules(run.board, DrcConstraintType::TextThickness, Some(item), None, layer);
    if constraint.severity(run.engine) == Severity::Ignore {
        return;
    }
    let mut report = |format: &str, limit: i32| {
        let mut violation = run.item(DrcCode::TextThickness, &[item], item_position(run.board, item), layer);
        violation.set_error_detail(&run.format_msg(format, &constraint.name(run.engine), limit as f64, width as f64));
        violation.rule = run.violating_rule(&constraint);
        run.report_violation(violation);
    };
    if constraint.value.has_min() && width < constraint.value.min() {
        report("(%s min width %s; actual %s)", constraint.value.min());
    }
    if constraint.value.has_max() && width > constraint.value.max() {
        report("(%s max width %s; actual %s)", constraint.value.max());
    }
}

pub fn run(run: &mut DrcRun) -> bool {
    if run.is_error_limit_exceeded(DrcCode::TextThickness) || !run.engine.has_rules_for_constraint_type(DrcConstraintType::TextThickness) {
        return true;
    }
    let mut items = Vec::new();
    run.for_each_geometry_item(&[PCB_SHAPE_T, PCB_TEXTBOX_T], Lset(u128::MAX), |item| {
        items.push(item);
        true
    });
    for (index, &item) in items.iter().enumerate() {
        if run.is_error_limit_exceeded(DrcCode::TextThickness) || !run.report_progress_every(index, items.len(), 250) {
            break;
        }
        let board = run.board.board;
        if !run.engine.examines_item(item.uuid(board)) {
            continue;
        }
        match item.view(board) {
            ItemRef::PcbTextBox(textbox) if textbox.border_enabled => check_line_width(run, item, textbox.shape.width()),
            ItemRef::PcbShape(shape) if !shape.base.is_solid_fill() => check_line_width(run, item, shape.base.width()),
            _ => {}
        }
    }
    !run.cancelled
}
