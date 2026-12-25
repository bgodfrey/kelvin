// Port of KiCad 10.0.8 pcbnew/drc/drc_test_provider_via_diameter.cpp.

use crate::pcb::board::indices;
use crate::libeval::drc_rule::DrcConstraintType;
use crate::properties::ItemRef;

use super::super::expr::item::ItemId;
use super::super::layer::{B_CU, F_CU};
use super::super::padstack::PadstackMode;
use super::code::DrcCode;
use super::provider::{DrcRun, OutOfRange};

pub fn run(run: &mut DrcRun) -> bool {
    if run.is_error_limit_exceeded(DrcCode::ViaDiameter) || !run.engine.has_rules_for_constraint_type(DrcConstraintType::ViaDiameter) {
        return true;
    }
    let board = run.board.board;
    let tracks: Vec<u32> = indices(&board.tracks).collect();
    run.for_each_unit(&tracks, |run, &index| {
        if !run.report_progress_every(index as usize, board.tracks.len(), 500) {
            return;
        }
        if run.is_error_limit_exceeded(DrcCode::ViaDiameter) {
            return;
        }
        let item = ItemId::Track(index);
        let ItemRef::Via(via) = item.view(board) else { return };
        if !run.engine.examines_item(via.uuid) {
            return;
        }
        for layer in via.padstack.unique_layers() {
            let constraint = run.engine.eval_rules(run.board, DrcConstraintType::ViaDiameter, Some(item), None, layer);
            let actual = via.width(layer);
            let layer_desc = || {
                if layer == F_CU || layer == B_CU {
                    board.layer_name(layer)
                } else if via.padstack.mode == PadstackMode::FrontInnerBack {
                    "Inner Layers".to_string()
                } else {
                    board.layer_name(layer)
                }
            };
            let Some(OutOfRange { bound, limit, source }) = run.out_of_range(&constraint, actual) else { continue };
            let (limit, actual) = (f64::from(limit), f64::from(actual));
            let msg = if via.padstack.mode == PadstackMode::Normal {
                run.format_msg(&format!("(%s {bound} diameter %s; actual %s)"), &source, limit, actual)
            } else {
                run.format_msg_with(&format!("(%s {bound} diameter %s; actual %s on %s)"), &source, limit, actual, Some(&layer_desc()))
            };
            let mut violation = run.item(DrcCode::ViaDiameter, &[item], via.pos, item.layer(board));
            violation.set_error_detail(&msg);
            violation.rule = run.violating_rule(&constraint);
            run.report_violation(violation);
        }
    });
    true
}
