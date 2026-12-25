// Port of KiCad 10.0.8 pcbnew/drc/drc_test_provider_connectivity.cpp. KiCad walks m_ZoneIsolatedIslandsMap in
// ZONE* address order; the port walks it in board zone order.

use crate::pcb::board::indices;
use crate::libeval::drc_rule::{DrcConstraintType, Severity};
use crate::properties::ItemRef;

use super::super::board_connected_item::ItemRef as CnItemRef;
use super::super::expr::item::ItemId;
use super::super::layer::UNDEFINED_LAYER;
use super::code::DrcCode;
use super::provider::{cn_item, item_of, DrcRun};

fn connected_parents(run: &DrcRun, item: ItemId, require_valid: bool) -> Vec<ItemId> {
    let algo = &run.board.connectivity.algo;
    let Some(cn) = cn_item(item) else { return Vec::new() };
    let Some(&first) = algo.item_entry(cn).first() else { return Vec::new() };
    let entry = &algo.list.items[first];
    if require_valid && !entry.valid() {
        return Vec::new();
    }
    entry.connected_items().iter().map(|&c| item_of(algo.list.items[c].parent)).collect()
}

fn check_dangling(run: &mut DrcRun, done: &mut usize, count: usize) -> bool {
    let board = run.board.board;
    for index in indices(&board.tracks) {
        let item = ItemId::Track(index);
        if !run.engine.examines_track(item.uuid(board)) {
            continue;
        }
        let exceed_t = run.is_error_limit_exceeded(DrcCode::DanglingTrack);
        let exceed_v = run.is_error_limit_exceeded(DrcCode::DanglingVia);
        let is_via = matches!(item.view(board), ItemRef::Via(_));
        if exceed_v && exceed_t {
            break;
        } else if (is_via && exceed_v) || (!is_via && exceed_t) {
            continue;
        }
        if !run.report_progress_every(*done, count, 250) {
            return false;
        }
        *done += 1;
        let code = if is_via { DrcCode::DanglingVia } else { DrcCode::DanglingTrack };
        let Some(pos) = run.board.connectivity.test_track_endpoint_dangling(board, CnItemRef::Track(index), true) else { continue };
        let layer = item.layer(board);
        let mut violation = run.item(code, &[item], pos, layer);
        if is_via {
            let constraint = run.engine.eval_rules(run.board, DrcConstraintType::ViaDangling, Some(item), None, layer);
            if constraint.severity(run.engine) == Severity::Ignore {
                continue;
            }
            violation.rule = run.violating_rule(&constraint);
        }
        run.report_violation(violation);
    }
    true
}

fn check_post_machined(run: &mut DrcRun) {
    let board = run.board.board;
    for index in indices(&board.tracks) {
        if run.is_error_limit_exceeded(DrcCode::TrackOnPostMachinedLayer) {
            break;
        }
        let item = ItemId::Track(index);
        let ItemRef::Track(track) = item.view(board) else { continue };
        if !run.engine.examines_track(track.uuid) {
            continue;
        }
        let layer = track.layer;
        for other in connected_parents(run, item, true) {
            let is_post_machined = match other.view(board) {
                ItemRef::Pad(pad) => pad.is_backdrilled_or_post_machined(layer, board),
                ItemRef::Via(via) => via.is_backdrilled_or_post_machined(layer, board),
                _ => false,
            };
            if !is_post_machined {
                continue;
            }
            let hit = |position| match other.view(board) {
                ItemRef::Pad(pad) => pad.hit_test(position, 0, run.board.design.max_error),
                ItemRef::Via(via) => via.hit_test(position, 0),
                _ => false,
            };
            let pos = if hit(track.start) {
                track.start
            } else if hit(track.end) {
                track.end
            } else {
                (track.start + track.end) / 2.0
            };
            let violation = run.item(DrcCode::TrackOnPostMachinedLayer, &[item, other], pos, layer);
            run.report_violation(violation);
            break;
        }
    }
}

fn check_not_centered_on_via(run: &mut DrcRun) {
    let board = run.board.board;
    for index in indices(&board.tracks) {
        if run.is_error_limit_exceeded(DrcCode::TrackNotCenteredOnVia) {
            break;
        }
        let item = ItemId::Track(index);
        let ItemRef::Track(track) = item.view(board) else { continue };
        if !run.engine.examines_track(track.uuid) {
            continue;
        }
        for other in connected_parents(run, item, true) {
            let ItemRef::Via(via) = other.view(board) else { continue };
            let via_pos = via.pos;
            let start_in_via = via.hit_test(track.start, 0);
            let end_in_via = via.hit_test(track.end, 0);
            if !start_in_via && !end_in_via {
                continue;
            }
            let layer_has_centered_track = connected_parents(run, other, false).into_iter().any(|conn| {
                matches!(conn.view(board), ItemRef::Track(t) if t.layer == track.layer && (t.start == via_pos || t.end == via_pos))
            });
            if layer_has_centered_track {
                continue;
            }
            let start_violation = start_in_via && track.start != via_pos;
            if start_violation || (end_in_via && track.end != via_pos) {
                let pos = if start_violation { track.start } else { track.end };
                let violation = run.item(DrcCode::TrackNotCenteredOnVia, &[item, other], pos, track.layer);
                run.report_violation(violation);
                break;
            }
        }
    }
}

fn check_isolated_copper(run: &mut DrcRun, done: &mut usize, count: usize) -> bool {
    for (&zone, zone_islands) in &run.state.isolated_islands {
        if run.is_error_limit_exceeded(DrcCode::IsolatedCopper) {
            break;
        }
        if !run.report_progress_every(*done, count, 250) {
            return false;
        }
        *done += 1;
        let item = ItemId::Zone(zone);
        for (&layer, layer_islands) in zone_islands {
            if !layer.is_copper() {
                continue;
            }
            for &poly_idx in &layer_islands.isolated_outlines {
                if run.is_error_limit_exceeded(DrcCode::IsolatedCopper) {
                    break;
                }
                let poly = run.board.zone_fill(item, layer);
                let violation = run.item(DrcCode::IsolatedCopper, &[item], poly.coutline(poly_idx).cpoint(0), layer);
                run.report_violation(violation);
            }
        }
    }
    true
}

fn check_unconnected(run: &mut DrcRun) -> bool {
    let count = run.state.unconnected.len();
    for (index, edge) in run.state.unconnected.iter().enumerate() {
        if run.is_error_limit_exceeded(DrcCode::UnconnectedItems) {
            return true;
        }
        if !run.report_progress_every(index, count, 250) {
            return false;
        }
        let violation = run.item(DrcCode::UnconnectedItems, &[item_of(edge.source), item_of(edge.target)], edge.source_pos, UNDEFINED_LAYER);
        run.report_violation(violation);
    }
    true
}

pub fn run(run: &mut DrcRun) -> bool {
    let half = run.board.board.tracks.len() + run.state.isolated_islands.len();
    let (mut done, count) = (half, half * 2);
    if !check_dangling(run, &mut done, count) {
        return false;
    }
    if !run.is_error_limit_exceeded(DrcCode::TrackOnPostMachinedLayer) {
        check_post_machined(run);
    }
    if !run.is_error_limit_exceeded(DrcCode::TrackNotCenteredOnVia) {
        check_not_centered_on_via(run);
    }
    if !check_isolated_copper(run, &mut done, count) {
        return false;
    }
    if !run.is_error_limit_exceeded(DrcCode::UnconnectedItems) {
        return check_unconnected(run);
    }
    true
}
