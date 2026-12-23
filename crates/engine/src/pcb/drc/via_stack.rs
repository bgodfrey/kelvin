// Port of BackplaneWorks KiCad 10.99.0-bp.17.3 pcbnew/drc/drc_test_provider_via_stack.cpp (checkColumn,
// checkLooseMicrovias, checkConstructability) and pcbnew/pcb_track.cpp (CollectMicroviaColumns).

use std::collections::{HashMap, HashSet};

use crate::geom::V2;
use crate::libeval::drc_rule::{DrcConstraintType, Severity};

use super::super::board_stackup::board_stackup;
use super::super::expr::item::ItemId;
use super::super::layer::{PcbLayerId, UNDEFINED_LAYER, copper_stack};
use super::super::pad::PadAttrib;
use super::super::setup::{Stackup, StackupItem, StackupItemType};
use super::super::track::{BoardTrack, Via, ViaType};
use super::code::DrcCode;
use super::engine::Constraint;
use super::provider::DrcRun;

struct Microvia<'a> {
    item: ItemId,
    via: &'a Via,
    drill: i32,
    upper: usize,
    lower: usize,
}

fn microvias<'a>(run: &DrcRun<'a>) -> impl Iterator<Item = (ItemId, &'a Via)> {
    run.board.board.tracks.iter().enumerate().filter_map(|(index, track)| match track {
        BoardTrack::Via(via) if via.via_type == ViaType::Micro => Some((ItemId::Track(index as u32), via)),
        _ => None,
    })
}

fn collect_microvia_columns<'a>(run: &DrcRun<'a>) -> Vec<Vec<&'a Via>> {
    let stack = copper_stack(run.board.board.copper_layer_count);
    let ordinal = |layer: PcbLayerId| stack.iter().position(|&copper| copper == layer);
    let microvias: Vec<Microvia> = microvias(run)
        .filter(|(_, via)| via.top_layer() != via.bottom_layer())
        .filter_map(|(item, via)| {
            let (top, bottom) = (ordinal(via.top_layer())?, ordinal(via.bottom_layer())?);
            Some(Microvia { item, via, drill: run.via_drill_value(via, item), upper: top.min(bottom), lower: top.max(bottom) })
        })
        .collect();
    let overlaps = |a: &Microvia, b: &Microvia| {
        let (dx, dy) = ((a.via.pos.x - b.via.pos.x) as f64, (a.via.pos.y - b.via.pos.y) as f64);
        dx.hypot(dy) <= (a.drill as f64 + b.drill as f64) / 2.0
    };
    let cell_size = microvias.iter().map(|via| via.drill).fold(1, i32::max);
    let cell = |coord: i32| coord.div_euclid(cell_size);
    let mut by_cell: HashMap<(usize, i32, i32), Vec<usize>> = HashMap::new();
    for (index, via) in microvias.iter().enumerate() {
        by_cell.entry((via.upper, cell(via.via.pos.x), cell(via.via.pos.y))).or_default().push(index);
    }
    let below = |index: usize| {
        let via = &microvias[index];
        let (x, y) = (cell(via.via.pos.x), cell(via.via.pos.y));
        (-1..=1)
            .flat_map(|dx| (-1..=1).map(move |dy| (dx, dy)))
            .filter_map(|(dx, dy)| by_cell.get(&(via.lower, x + dx, y + dy)))
            .flatten()
            .copied()
            .find(|&other| microvias[other].item != via.item && overlaps(via, &microvias[other]))
    };
    let carried: HashSet<usize> = (0..microvias.len()).filter_map(below).collect();
    let mut taken = HashSet::new();
    let mut columns = Vec::new();
    for start in (0..microvias.len()).filter(|index| !carried.contains(index)) {
        let mut column = Vec::new();
        let mut lands_on_another = false;
        let mut step = Some(start);
        while let Some(index) = step {
            if !taken.insert(index) {
                lands_on_another = true;
                break;
            }
            column.push(microvias[index].via);
            if column.len() > stack.len() {
                break;
            }
            step = below(index);
        }
        if column.len() > 1 || lands_on_another {
            columns.push(column);
        }
    }
    columns
}

fn check_column(run: &mut DrcRun, column: &[&Via]) {
    let Some(&top) = column.first() else { return };
    let Some(item) = run.board.item_by_uuid(&top.uuid) else { return };
    let constraint = run.engine.eval_rules(run.board, DrcConstraintType::MicroviaStackDepth, Some(item), None, item.layer(run.board.board));
    if constraint.severity(run.engine) != Severity::Ignore && constraint.value.has_max() && column.len() as i32 > constraint.value.max() {
        let message = format!("Stack is {} hops deep, limit is {}", column.len(), constraint.value.max());
        report(run, DrcCode::MicroviaStackDepth, (item, top.pos), message, Some(&constraint));
    }
    if run.is_error_limit_exceeded(DrcCode::MicroviaStackNotFilled) {
        return;
    }
    let board_fills_vias = run.board.board.design.fill_vias;
    for via in column.iter().filter(|via| !via.padstack.drill.is_filled.unwrap_or(board_fills_vias)) {
        let Some(item) = run.board.item_by_uuid(&via.uuid) else { continue };
        report(run, DrcCode::MicroviaStackNotFilled, (item, via.pos), String::new(), None);
    }
}

fn check_loose_microvias(run: &mut DrcRun) {
    let columns = collect_microvia_columns(run);
    let count = columns.len();
    for (done, column) in columns.into_iter().enumerate() {
        if !run.report_progress_every(done, count, 250) {
            return;
        }
        check_column(run, &column);
    }
}

fn report(run: &mut DrcRun, code: DrcCode, (item, position): (ItemId, V2), message: String, constraint: Option<&Constraint>) {
    let board = run.board.board;
    let mut violation = run.item(code, &[item], position, item.layer(board));
    violation.message = message;
    violation.rule = constraint.and_then(|constraint| run.violating_rule(constraint));
    run.report_violation(violation);
}

fn stack_thickness(items: &[StackupItem]) -> i32 {
    let counted = items.iter().filter(|item| matches!(item.item_type, StackupItemType::Dielectric | StackupItemType::Copper));
    counted.flat_map(|item| &item.sublayers).map(|sublayer| sublayer.thickness).sum()
}

fn via_ends(stackup: &Stackup, via: &Via) -> Option<(usize, usize)> {
    let ends = |item: &StackupItem| item.item_type == StackupItemType::Copper && (item.layer == via.top_layer() || item.layer == via.bottom_layer());
    let first = stackup.items.iter().position(ends)?;
    let last = stackup.items.iter().rposition(ends).filter(|&last| last != first)?;
    Some((first, last))
}

fn via_hole_depth(stackup: &Stackup, via: &Via, first: usize, last: usize) -> i32 {
    let (top, bottom) = (&stackup.items[first], &stackup.items[last]);
    let (top_external, bottom_external) = (top.layer.is_external_copper(), bottom.layer.is_external_copper());
    let (entry, exit) = if bottom_external && !top_external { (bottom, top) } else { (top, bottom) };
    let leaves_through_far_foil = via.via_type != ViaType::Micro && top_external == bottom_external;
    let inner = stack_thickness(&stackup.items[first + 1..last]) + stack_thickness(std::slice::from_ref(entry));
    if leaves_through_far_foil { inner + stack_thickness(std::slice::from_ref(exit)) } else { inner }
}

fn check_aspect_ratio(run: &mut DrcRun, (item, position): (ItemId, V2), depth: i32, drill: i32) {
    if drill <= 0 {
        return;
    }
    let constraint = run.engine.eval_rules(run.board, DrcConstraintType::HoleAspectRatio, Some(item), None, UNDEFINED_LAYER);
    if constraint.severity(run.engine) == Severity::Ignore || !constraint.value.has_max() {
        return;
    }
    let limit = f64::from(constraint.value.max()) / 1000.0;
    let ratio = f64::from(depth) / f64::from(drill);
    if limit > 0.0 && ratio > limit {
        report(run, DrcCode::HoleAspectRatio, (item, position), format!("Aspect ratio {ratio:.2} exceeds the {limit:.2} limit"), Some(&constraint));
    }
}

fn check_microvia_dielectrics(run: &mut DrcRun, item: ItemId, via: &Via, between: &[StackupItem]) {
    let dielectrics: Vec<&StackupItem> = between.iter().filter(|item| item.item_type == StackupItemType::Dielectric).collect();
    let (top, bottom) = (via.top_layer().name(), via.bottom_layer().name());
    if dielectrics.iter().any(|item| item.type_name == "core") {
        let message = format!("The stackup gives the dielectric between {top} and {bottom} as core");
        report(run, DrcCode::MicroviaCrossesCore, (item, via.pos), message, None);
    }
    if dielectrics.len() > 1 {
        let message = format!("The stackup gives {} dielectrics between {top} and {bottom}", dielectrics.len());
        report(run, DrcCode::MicroviaSpansDielectrics, (item, via.pos), message, None);
    }
}

fn check_constructability(run: &mut DrcRun) {
    let board = run.board.board;
    let stackup = board_stackup(board);
    let check_ratio = run.engine.has_rules_for_constraint_type(DrcConstraintType::HoleAspectRatio);
    for (index, track) in board.tracks.iter().enumerate() {
        if !run.report_progress_every(index, board.tracks.len(), 500) {
            return;
        }
        let BoardTrack::Via(via) = track else { continue };
        if !run.engine.examines_item(via.uuid) {
            continue;
        }
        let Some((first, last)) = via_ends(&stackup, via) else { continue };
        let item = ItemId::Track(index as u32);
        if via.via_type == ViaType::Micro {
            check_microvia_dielectrics(run, item, via, &stackup.items[first + 1..last]);
        }
        if check_ratio {
            check_aspect_ratio(run, (item, via.pos), via_hole_depth(&stackup, via, first, last), run.via_drill_value(via, item));
        }
    }
    if !check_ratio {
        return;
    }
    let depth = stack_thickness(&stackup.items);
    for (footprint, owner) in board.footprints.iter().enumerate() {
        for (pad, drilled) in owner.pads.iter().enumerate() {
            if drilled.attribute == PadAttrib::Pth && run.engine.examines_item(drilled.uuid) {
                let size = drilled.padstack.drill.size;
                check_aspect_ratio(run, (ItemId::Pad { footprint: footprint as u32, pad: pad as u32 }, drilled.pos), depth, size.x.min(size.y));
            }
        }
    }
}

pub fn run(run: &mut DrcRun) -> bool {
    if !(run.is_error_limit_exceeded(DrcCode::MicroviaStackNotFilled) && run.is_error_limit_exceeded(DrcCode::MicroviaStackDepth)) {
        check_loose_microvias(run);
    }
    !run.cancelled
}

pub fn run_constructability(run: &mut DrcRun) -> bool {
    if ![DrcCode::HoleAspectRatio, DrcCode::MicroviaCrossesCore, DrcCode::MicroviaSpansDielectrics].into_iter().all(|code| run.is_error_limit_exceeded(code)) {
        check_constructability(run);
    }
    !run.cancelled
}
