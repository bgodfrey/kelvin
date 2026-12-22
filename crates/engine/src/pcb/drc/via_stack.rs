// Port of BackplaneWorks KiCad 10.99.0-bp.17.3 pcbnew/drc/drc_test_provider_via_stack.cpp (checkColumn's fill test,
// checkLooseMicrovias, checkConstructability's core and dielectric tests) and pcbnew/pcb_track.cpp (CollectMicroviaColumns).

use std::collections::{HashMap, HashSet};

use super::super::board_stackup::board_stackup;
use super::super::expr::item::ItemId;
use super::super::layer::{PcbLayerId, copper_stack};
use super::super::setup::{Stackup, StackupItem, StackupItemType};
use super::super::track::{BoardTrack, Via, ViaType};
use super::code::DrcCode;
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

fn check_loose_microvias(run: &mut DrcRun) {
    let board_fills_vias = run.board.board.design.fill_vias;
    let columns = collect_microvia_columns(run);
    let count = columns.len();
    for (done, column) in columns.into_iter().enumerate() {
        if !run.report_progress_every(done, count, 250) {
            return;
        }
        for via in column {
            if !via.padstack.drill.is_filled.unwrap_or(board_fills_vias) {
                report(run, DrcCode::MicroviaStackNotFilled, via, None);
            }
        }
    }
}

fn report(run: &mut DrcRun, code: DrcCode, via: &Via, message: Option<String>) {
    let Some(item) = run.board.item_by_uuid(&via.uuid) else { return };
    let mut violation = run.item(code, &[item], via.pos, item.layer(run.board.board));
    violation.message = message.unwrap_or_default();
    run.report_violation(violation);
}

fn dielectrics_between<'s>(stackup: &'s Stackup, via: &Via) -> Option<impl Iterator<Item = &'s StackupItem>> {
    let ends = |item: &StackupItem| item.item_type == StackupItemType::Copper && (item.layer == via.top_layer() || item.layer == via.bottom_layer());
    let first = stackup.items.iter().position(ends)?;
    let last = stackup.items.iter().rposition(ends).filter(|&last| last != first)?;
    Some(stackup.items[first + 1..last].iter().filter(|item| item.item_type == StackupItemType::Dielectric))
}

fn check_constructability(run: &mut DrcRun) {
    let stackup = board_stackup(run.board.board);
    let vias: Vec<&Via> = microvias(run).map(|(_, via)| via).collect();
    let count = vias.len();
    for (done, via) in vias.into_iter().enumerate() {
        if !run.report_progress_every(done, count, 500) {
            return;
        }
        if !run.engine.examines_item(via.uuid) {
            continue;
        }
        let Some(dielectrics) = dielectrics_between(&stackup, via) else { continue };
        let dielectrics: Vec<&StackupItem> = dielectrics.collect();
        let (top, bottom) = (via.top_layer().name(), via.bottom_layer().name());
        if dielectrics.iter().any(|item| item.type_name == "core") {
            let message = format!("The stackup gives the dielectric between {top} and {bottom} as core");
            report(run, DrcCode::MicroviaCrossesCore, via, Some(message));
        }
        if dielectrics.len() > 1 {
            let message = format!("The stackup gives {} dielectrics between {top} and {bottom}", dielectrics.len());
            report(run, DrcCode::MicroviaSpansDielectrics, via, Some(message));
        }
    }
}

pub fn run(run: &mut DrcRun) -> bool {
    if !run.is_error_limit_exceeded(DrcCode::MicroviaStackNotFilled) {
        check_loose_microvias(run);
    }
    !run.cancelled
}

pub fn run_constructability(run: &mut DrcRun) -> bool {
    if !(run.is_error_limit_exceeded(DrcCode::MicroviaCrossesCore) && run.is_error_limit_exceeded(DrcCode::MicroviaSpansDielectrics)) {
        check_constructability(run);
    }
    !run.cancelled
}
