// Port of KiCad 10.0.8 pcbnew/drc/drc_test_provider_misc.cpp (testOutline, findClosestOutlineGap).

use crate::geom::shape::ShapeRef;
use crate::geom::shape_compound::ShapeCompound;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::vector2d::V2;

use super::super::footprint_bbox::{BoardVisibility, compute_bounding_box};
use super::super::board_outline::{build_board_outlines_reporting, test_board_outlines_graphic_items, OutlineError};
use super::super::expr::item::ItemId;
use super::super::item::Drawing;
use super::super::layer::EDGE_CUTS;
use super::super::shape::EdaShape;
use super::super::units::mm_to_iu;
use super::code::DrcCode;
use super::provider::DrcRun;
use super::report::{MarkerLayer, Violation};

const DEFAULT_CHAINING_EPSILON_MM: f64 = 0.01;

fn edge_shapes<'a>(run: &DrcRun<'a>) -> Vec<(ItemId, &'a EdaShape)> {
    let pcb = run.board.board;
    let mut shapes = Vec::new();
    for (f, footprint) in (0..).zip(pcb.footprints.iter()) {
        for (d, drawing) in (0..).zip(footprint.drawings.iter()) {
            if let Drawing::Shape(shape) = drawing {
                if shape.layer == EDGE_CUTS {
                    shapes.push((ItemId::FpDrawing { footprint: f, drawing: d }, &shape.base));
                }
            }
        }
    }
    for (d, drawing) in (0..).zip(pcb.drawings.iter()) {
        if let Drawing::Shape(shape) = drawing {
            if shape.layer == EDGE_CUTS {
                shapes.push((ItemId::Drawing(d), &shape.base));
            }
        }
    }
    shapes
}

fn effective(shape: &EdaShape, max_error: i32) -> ShapeCompound {
    ShapeCompound::from_shapes(shape.make_effective_shapes(false, false, max_error))
}

fn find_closest_outline_gap(shapes: &[(ItemId, &EdaShape)], max_error: i32) -> Option<(usize, usize, V2, i32)> {
    let mut best: Option<(usize, usize, V2, i32)> = None;
    for ii in 0..shapes.len() {
        let shape_a = effective(shapes[ii].1, max_error);
        for jj in ii + 1..shapes.len() {
            let shape_b = effective(shapes[jj].1, max_error);
            let (mut pt_a, mut pt_b) = (V2::ZERO, V2::ZERO);
            if ShapeRef::Compound(&shape_a).nearest_points(&ShapeRef::Compound(&shape_b), &mut pt_a, &mut pt_b) {
                let dist = (pt_a - pt_b).euclidean_norm();
                if best.is_none_or(|(_, _, _, best_dist)| dist < best_dist) {
                    best = Some((ii, jj, (pt_a + pt_b) / 2.0, dist));
                }
            }
        }
    }
    best
}

fn outline_marker(run: &DrcRun, shapes: &[(ItemId, &EdaShape)], error: OutlineError<usize>) -> Violation {
    let max_error = run.board.design.max_error;
    let (mut a, mut b) = (error.a, error.b);
    if a.is_none() {
        std::mem::swap(&mut a, &mut b);
    }
    let mut marker_pos = error.point;
    let mut gap = 0;
    let mut used_gap = false;
    let pair = match (a, b) {
        (Some(a), Some(b)) => Some((a, b)),
        _ => {
            let closest = find_closest_outline_gap(shapes, max_error);
            match closest {
                Some((ii, jj, midpoint, dist)) => {
                    marker_pos = midpoint;
                    gap = dist;
                    used_gap = true;
                    Some((ii, jj))
                }
                None => {
                    marker_pos = V2::default();
                    None
                }
            }
        }
    };
    if let Some((ii, jj)) = pair {
        let (shape_a, shape_b) = (effective(shapes[ii].1, max_error), effective(shapes[jj].1, max_error));
        let overlap = shape_a.bbox(0).intersect(&shape_b.bbox(0));
        if overlap.width() > 0 && overlap.height() > 0 {
            marker_pos = overlap.center();
            used_gap = false;
        } else {
            let (mut pt_a, mut pt_b) = (V2::ZERO, V2::ZERO);
            if ShapeRef::Compound(&shape_a).nearest_points(&ShapeRef::Compound(&shape_b), &mut pt_a, &mut pt_b) {
                gap = (pt_a - pt_b).euclidean_norm();
                marker_pos = (pt_a + pt_b) / 2.0;
                used_gap = true;
            }
        }
    }
    let items: Vec<ItemId> = pair.map(|(ii, jj)| vec![shapes[ii].0, shapes[jj].0]).unwrap_or_default();
    let mut violation = run.item(DrcCode::InvalidOutline, &items, marker_pos, EDGE_CUTS);
    if pair.is_some() && used_gap {
        violation.set_error_detail(&format!("{} (gap {})", error.message, run.message_text(f64::from(gap))));
    } else {
        violation.set_error_detail(&error.message);
    }
    violation
}

fn board_marker(run: &DrcRun, detail: &str) -> Violation {
    let center = compute_bounding_box(run.board.board, &BoardVisibility::default(), false, true).center();
    let uuids = vec![run.state.board_uuid];
    let mut violation = Violation::new(DrcCode::InvalidOutline, uuids, center, MarkerLayer::Board(EDGE_CUTS));
    violation.set_error_detail(detail);
    violation
}

pub fn test_outline(run: &mut DrcRun) {
    let shapes = edge_shapes(run);
    let edge: Vec<&EdaShape> = shapes.iter().map(|(_, shape)| *shape).collect();
    let pcb = run.board.board;
    let chaining_epsilon = mm_to_iu(DEFAULT_CHAINING_EPSILON_MM);
    let mut errors: Vec<OutlineError<usize>> = Vec::new();
    let graphics_ok =
        test_board_outlines_graphic_items(&edge, mm_to_iu(0.001), pcb.design.max_error, chaining_epsilon, &mut |error| errors.push(error));
    let mut violations: Vec<Violation> = Vec::new();
    let handled = !errors.is_empty();
    for error in errors.drain(..) {
        violations.push(outline_marker(run, &shapes, error));
    }
    if !graphics_ok && !handled {
        violations.push(board_marker(run, "(Suspicious items found on Edge.Cuts layer)"));
    }
    for violation in violations.drain(..) {
        if !run.is_error_limit_exceeded(DrcCode::InvalidOutline) {
            run.report_violation(violation);
        }
    }

    let mut board_errors: Vec<OutlineError<&EdaShape>> = Vec::new();
    let mut outline = ShapePolySet::new();
    let built = build_board_outlines_reporting(pcb, &mut outline, mm_to_iu(0.05), mm_to_iu(DEFAULT_CHAINING_EPSILON_MM), true, Some(&mut |error| board_errors.push(error)));
    let handled = handled || !board_errors.is_empty();
    for error in board_errors {
        let index = |shape: &EdaShape| shapes.iter().position(|(_, s)| std::ptr::eq(*s, shape)).expect("an outline error names an Edge.Cuts shape");
        violations.push(outline_marker(run, &shapes, error.map(index)));
    }
    if !built && !handled {
        violations.push(board_marker(run, "(no edges found on Edge.Cuts layer)"));
    }
    for violation in violations {
        if !run.is_error_limit_exceeded(DrcCode::InvalidOutline) {
            run.report_violation(violation);
        }
    }
}
