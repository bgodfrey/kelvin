// Port of KiCad 10.0.8 pcbnew/drc/drc_test_provider_track_segment_length.cpp. KiCad runs the tracks on a thread
// pool; the port runs them in board order.

use crate::pcb::board::indices;
use crate::libeval::drc_rule::DrcConstraintType;
use crate::properties::ItemRef;

use super::super::expr::item::ItemId;
use super::code::DrcCode;
use super::describe::track_length;
use super::provider::DrcRun;

pub fn run(run: &mut DrcRun) -> bool {
    if run.is_error_limit_exceeded(DrcCode::TrackSegmentLength)
        || !run.engine.has_rules_for_constraint_type(DrcConstraintType::TrackSegmentLength)
    {
        return true;
    }
    for index in indices(&run.board.board.tracks) {
        if run.is_error_limit_exceeded(DrcCode::TrackSegmentLength) {
            break;
        }
        let item = ItemId::Track(index);
        let ItemRef::Track(track) = item.view(run.board.board) else { continue };
        if !run.engine.examines_item(track.uuid) {
            continue;
        }
        let actual = track_length(track) as i32;
        let p0 = if track.mid.is_some() { track.start } else { (track.start + track.end) / 2.0 };
        let constraint = run.engine.eval_rules(run.board, DrcConstraintType::TrackSegmentLength, Some(item), None, track.layer);
        let Some(detail) = run.out_of_range_detail(&constraint, "length", actual) else { continue };
        let mut violation = run.item(DrcCode::TrackSegmentLength, &[item], p0, track.layer);
        violation.set_error_detail(&detail);
        violation.rule = run.violating_rule(&constraint);
        run.report_violation(violation);
    }
    true
}
