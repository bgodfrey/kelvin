// Port of KiCad 10.0.8 pcbnew/drc/drc_test_provider_track_angle.cpp, with BOARD::GetPad( aPosition, aLayerSet ).
// KiCad runs the tracks on a thread pool; the port runs them in board order.

use crate::pcb::board::indices;
use crate::geom::eda_angle::{EdaAngle, ANGLE_0, ANGLE_90};
use crate::geom::seg::Seg;
use crate::geom::vector2d::{V2, V2D};
use crate::libeval::drc_rule::{DrcConstraintType, Severity};
use crate::properties::ItemRef;

use super::super::board::Board;
use super::super::expr::item::ItemId;
use super::super::layer::Lset;
use super::code::DrcCode;
use super::provider::{cn_item, item_of, DrcRun};

fn pad_at(board: &Board, position: V2, layers: Lset, max_error: i32) -> bool {
    board.footprints.iter().any(|fp| fp.pads.iter().any(|pad| pad.padstack.layer_set.and(layers).any() && pad.hit_test(position, 0, max_error)))
}

pub fn run(run: &mut DrcRun) -> bool {
    if run.is_error_limit_exceeded(DrcCode::TrackAngle) || !run.engine.has_rules_for_constraint_type(DrcConstraintType::TrackAngle) {
        return true;
    }
    let board = run.board.board;
    for index in indices(&board.tracks) {
        if run.is_error_limit_exceeded(DrcCode::TrackAngle) {
            break;
        }
        let item = ItemId::Track(index);
        let ItemRef::Track(track) = item.view(board) else { continue };
        if track.mid.is_some() {
            continue;
        }
        let segment = Seg::new(track.start, track.end);
        let connected = cn_item(item).map(|cn| run.board.connectivity.connected_tracks(cn)).unwrap_or_default();
        for other_item in connected.into_iter().map(item_of) {
            let ItemRef::Track(other) = other_item.view(board) else { continue };
            if other.mid.is_some() {
                continue;
            }
            let other_segment = Seg::new(other.start, other.end);
            let Some(p0) = segment.intersect(&other_segment, false, false) else { continue };
            if pad_at(board, p0, Lset::of(&[track.layer]), run.board.design.max_error) {
                continue;
            }
            let constraint = run.engine.eval_rules(run.board, DrcConstraintType::TrackAngle, Some(item), Some(other_item), track.layer);
            let mut direction = V2D::from(track.end - track.start).resize(1.0);
            let mut other_direction = V2D::from(other.end - other.start).resize(1.0);
            let mut angle_below_90 = false;
            if segment.b == p0 {
                direction = direction * -1.0;
            } else if segment.a != p0 {
                angle_below_90 = true;
            }
            if other_segment.b == p0 {
                other_direction = other_direction * -1.0;
            } else if other_segment.a != p0 {
                angle_below_90 = true;
            }
            let mut actual = EdaAngle::arccos(direction.dot(other_direction));
            if angle_below_90 && actual > ANGLE_90 {
                actual = actual - ANGLE_90;
            }
            let mut fail_min = false;
            let mut fail_max = false;
            let mut constraint_angle = ANGLE_0;
            if constraint.severity(run.engine) != Severity::Ignore {
                if constraint.value.has_min() && actual.as_degrees() < f64::from(constraint.value.min()) {
                    fail_min = true;
                    constraint_angle = EdaAngle::degrees(f64::from(constraint.value.min()));
                }
                if constraint.value.has_max() && actual.as_degrees() > f64::from(constraint.value.max()) {
                    fail_max = true;
                    constraint_angle = EdaAngle::degrees(f64::from(constraint.value.max()));
                }
            }
            if !fail_min && !fail_max {
                continue;
            }
            let name = constraint.name(run.engine);
            let format = if fail_min { "(%s min angle %s; actual %s)" } else { "(%s max angle %s; actual %s)" };
            let mut violation = run.item(DrcCode::TrackAngle, &[item, other_item], p0, track.layer);
            violation.set_error_detail(&run.format_msg_angle(format, &name, constraint_angle, actual));
            violation.rule = run.violating_rule(&constraint);
            run.report_violation(violation);
        }
    }
    true
}
