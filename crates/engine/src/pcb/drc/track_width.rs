// Port of KiCad 10.0.8 pcbnew/drc/drc_test_provider_track_width.cpp.

use crate::pcb::board::indices;
use crate::libeval::drc_rule::DrcConstraintType;
use crate::properties::ItemRef;

use super::super::expr::item::ItemId;
use super::code::DrcCode;
use super::provider::DrcRun;

pub fn run(run: &mut DrcRun) -> bool {
    if run.is_error_limit_exceeded(DrcCode::TrackWidth) || !run.engine.has_rules_for_constraint_type(DrcConstraintType::TrackWidth) {
        return true;
    }
    let tracks: Vec<u32> = indices(&run.board.board.tracks).collect();
    run.for_each_unit(&tracks, |run, &index| {
        if !run.report_progress_every(index as usize, run.board.board.tracks.len(), 250) {
            return;
        }
        if run.is_error_limit_exceeded(DrcCode::TrackWidth) {
            return;
        }
        let item = ItemId::Track(index);
        if !run.engine.examines_item(item.uuid(run.board.board)) {
            return;
        }
        let ItemRef::Track(track) = item.view(run.board.board) else { return };
        let actual = track.width;
        let p0 = if track.mid.is_some() { track.start } else { (track.start + track.end) / 2.0 };
        let constraint = run.engine.eval_rules(run.board, DrcConstraintType::TrackWidth, Some(item), None, track.layer);
        let Some(detail) = run.out_of_range_detail(&constraint, "width", actual) else { return };
        let mut violation = run.item(DrcCode::TrackWidth, &[item], p0, track.layer);
        violation.set_error_detail(&detail);
        violation.rule = run.violating_rule(&constraint);
        run.report_violation(violation);
    });
    true
}
