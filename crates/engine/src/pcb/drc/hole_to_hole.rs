// Port of KiCad 10.0.8 pcbnew/drc/drc_test_provider_hole_to_hole.cpp.

use crate::pcb::board::indices;
use std::collections::HashSet;

use crate::geom::shape::ShapeRef;
use crate::geom::shape_circle::ShapeCircle;
use crate::geom::vector2d::V2;
use crate::libeval::drc_rule::{DrcConstraintType, Severity};
use crate::properties::ItemRef;

use super::super::expr::item::ItemId;
use super::super::item::{PCB_PAD_T, PCB_VIA_T};
use super::super::layer::{Lset, EDGE_CUTS, UNDEFINED_LAYER};
use super::super::track::ViaType;
use super::code::DrcCode;
use super::item_props::has_drilled_hole;
use super::provider::DrcRun;
use super::rtree::DrcRtree;

fn hole_shape(run: &DrcRun, item: ItemId) -> (V2, i32) {
    match item.view(run.board.board) {
        ItemRef::Via(via) => (via.pos, run.via_drill_value(via, item) / 2),
        ItemRef::Pad(pad) => (pad.pos, pad.padstack.drill.size.x / 2),
        _ => (V2::ZERO, 0),
    }
}

fn test_hole_against_hole(run: &mut DrcRun, item: ItemId, hole: (V2, i32), other: ItemId) -> bool {
    let report_co_location = !run.is_error_limit_exceeded(DrcCode::DrilledHolesColocated);
    let report_hole_to_hole = !run.is_error_limit_exceeded(DrcCode::DrilledHolesTooClose);
    if !report_co_location && !report_hole_to_hole {
        return false;
    }
    let pcb = run.board.board;
    let other_hole = hole_shape(run, other);
    let epsilon = run.board.drc_epsilon();
    let epsilon_sq = i64::from(epsilon) * i64::from(epsilon);
    if item.kicad_type(pcb) == PCB_VIA_T && other.kicad_type(pcb) == PCB_VIA_T {
        let via_hole_layers = item.layer_set(pcb).and(Lset::all_cu());
        if !via_hole_layers.and(other.layer_set(pcb)).any() {
            return false;
        }
    }
    let delta = hole.0 - other_hole.0;
    let (mut a, mut b) = (item, other);
    if a.uuid(pcb) > b.uuid(pcb) {
        std::mem::swap(&mut a, &mut b);
    }
    if (i64::from(delta.x) * i64::from(delta.x) + i64::from(delta.y) * i64::from(delta.y)) < epsilon_sq {
        if report_co_location {
            let mut violation = run.item(DrcCode::DrilledHolesColocated, &[a, b], hole.0, UNDEFINED_LAYER);
            violation.path = Some((hole.0, hole.0));
            run.report_violation(violation);
        }
    } else if report_hole_to_hole {
        let actual = (delta.euclidean_norm() - hole.1 - other_hole.1).max(0);
        let constraint = run.engine.eval_rules(run.board, DrcConstraintType::HoleToHole, Some(item), Some(other), UNDEFINED_LAYER);
        let min_clearance = constraint.value.min();
        if constraint.severity(run.engine) != Severity::Ignore && min_clearance >= 0 && actual < (min_clearance - epsilon).max(0) {
            let detail = run.format_msg("(%s min %s; actual %s)", &constraint.name(run.engine), f64::from(min_clearance), f64::from(actual));
            let mut violation = run.item(DrcCode::DrilledHolesTooClose, &[a, b], hole.0, UNDEFINED_LAYER);
            violation.set_error_detail(&detail);
            violation.rule = run.violating_rule(&constraint);
            let (first, second) = (ShapeCircle::new(hole.0, hole.1), ShapeCircle::new(other_hole.0, other_hole.1));
            violation.path = DrcRun::two_shape_path(hole.0, ShapeRef::Circle(&first), ShapeRef::Circle(&second), actual);
            run.report_violation(violation);
        }
    }
    true
}

fn query(run: &mut DrcRun, tree: &DrcRtree, item: ItemId, checked_pairs: &mut HashSet<(ItemId, ItemId)>, clearance: i32) {
    let hole = hole_shape(run, item);
    let board = run.board;
    let mut filter = |other: ItemId| checked_pairs.insert(if item <= other { (item, other) } else { (other, item) });
    let mut visitor = |other: ItemId| test_hole_against_hole(run, item, hole, other);
    tree.query_colliding(board, item, EDGE_CUTS, EDGE_CUTS, Some(&mut filter), Some(&mut visitor), clearance);
}

pub fn run(run: &mut DrcRun) -> bool {
    if run.is_error_limit_exceeded(DrcCode::DrilledHolesTooClose) && run.is_error_limit_exceeded(DrcCode::DrilledHolesColocated) {
        return true;
    }
    let Some(worst) = run.engine.query_worst_constraint(DrcConstraintType::HoleToHole, false) else { return true };
    let largest = worst.value.min();
    let board = run.board;
    let pcb = board.board;
    let mut items = Vec::new();
    run.for_each_geometry_item(&[PCB_PAD_T, PCB_VIA_T], Lset(u128::MAX), |item| {
        items.push(item);
        true
    });
    let count = items.len() * 2;
    let mut done = 0;
    let mut tree = DrcRtree::new();
    for item in items {
        if !run.report_progress_every(done, count, 200) {
            return false;
        }
        done += 1;
        match item.view(pcb) {
            ItemRef::Pad(pad) => {
                let drill = pad.padstack.drill.size;
                if drill.x != 0 && drill.x == drill.y {
                    tree.insert(board, item, EDGE_CUTS, largest, false);
                }
            }
            ItemRef::Via(_) => tree.insert(board, item, EDGE_CUTS, largest, false),
            _ => {}
        }
    }
    let mut checked_pairs = HashSet::new();
    for index in indices(&pcb.tracks) {
        let item = ItemId::Track(index);
        if let ItemRef::Via(via) = item.view(pcb) {
            if !run.report_progress_every(done, count, 200) {
                return false;
            }
            done += 1;
            if via.via_type != ViaType::Micro {
                query(run, &tree, item, &mut checked_pairs, largest);
            }
        }
    }
    checked_pairs.clear();
    for (f, fp) in (0..).zip(pcb.footprints.iter()) {
        for pad in indices(&fp.pads) {
            let item = ItemId::Pad { footprint: f, pad };
            if !run.report_progress_every(done, count, 200) {
                return false;
            }
            done += 1;
            if has_drilled_hole(pcb, item) {
                query(run, &tree, item, &mut checked_pairs, largest);
            }
        }
    }
    true
}
