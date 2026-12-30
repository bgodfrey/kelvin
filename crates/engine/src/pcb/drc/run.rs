// Port of KiCad 10.0.8 pcbnew/drc/drc_engine.cpp (RunTests). The component classes are computed when the
// expression board is built, so the recalculation that KiCad does here has nothing to do. With a progress
// reporter, each provider reports the first phase of its `Run` (`reportPhase`), and a cancel stops the run before
// the next provider. A reporter that shows no progress only carries a cancel: the providers run as without one.

use std::collections::HashMap;

use rayon::prelude::*;

use crate::progress_reporter::ProgressReporter;

use super::super::expr::item::ItemId;
use super::super::expr::{ExprBoard, PcbExpr};
use super::super::layer::{Lset, PcbLayerId};
use super::super::track::BoardTrack;
use super::cache::DrcCaches;
use crate::libeval::drc_rule::{DrcConstraintType, DrcRuleCondition};

use super::engine::DrcEngine;
use super::phase::phase;
use super::provider::{BoardState, DrcRun, Provider, RunOptions};
use super::registry::{ProviderEntry, PROVIDERS, providers};
use super::report::{NO_PROVIDER, Violation};

pub fn phase_count() -> i32 {
    1 + providers().filter(|provider| provider.run.is_some() && provider.phase.is_some()).count() as i32
}

pub fn run_tests(engine: &DrcEngine, board: &ExprBoard, state: &BoardState, options: RunOptions, progress: Option<&ProgressReporter>) -> Vec<Violation> {
    let report_phase = |message: &str| progress.is_none_or(|progress| {
        progress.advance_phase(message);
        progress.keep_refreshing()
    });
    engine.reset_error_limits(board.design);
    board.increment_time_stamp();
    if !report_phase("Gathering copper items...") {
        return Vec::new();
    }
    if engine.has_rules_for_constraint_type(DrcConstraintType::SolderMaskExpansion) {
        board.set_track_mask_margins(track_mask_margins(engine, board));
    }
    let generating = phase("tests: caches");
    let caches = DrcCaches::generate(engine, board);
    let copper = Lset::all_cu_mask(board.board.copper_layer_count);
    let fills: Vec<(ItemId, PcbLayerId)> = caches
        .copper_zones
        .iter()
        .flat_map(|&zone| copper.seq().filter(move |&layer| zone.is_on_layer(board.board, layer)).map(move |layer| (zone, layer)))
        .collect();
    let filling = phase("tests: zone fills");
    board.cache_zone_fills(&fills);
    drop(filling);
    drop(generating);
    let _providers = phase("tests: providers");
    let mut run = DrcRun::new(engine, board, &caches, state, options, progress);
    let providers: Vec<(&ProviderEntry, Provider)> = providers().filter(|provider| engine.runs(provider.codes, board.design)).filter_map(|provider| Some((provider, provider.run?))).collect();
    let run_provider = |run: &mut DrcRun, &(provider, func): &(&ProviderEntry, Provider)| {
        let first = run.violations.len();
        if let Some(phase) = provider.phase
            && !report_phase(phase)
        {
            run.cancelled = true;
            return;
        }
        let started = std::time::Instant::now();
        if !func(run) {
            run.cancelled = true;
        }
        let index = PROVIDERS.iter().position(|entry| entry.name == provider.name).map_or(NO_PROVIDER, |index| index as u8);
        for violation in &mut run.violations[first..] {
            violation.provider = index;
        }
        if std::env::var_os("KELVIN_DRC_TRACE").is_some() {
            eprintln!("provider {}: {:.2} s, {} violations", provider.name, started.elapsed().as_secs_f64(), run.violations.len());
        }
    };
    if progress.is_some_and(ProgressReporter::shows_progress) {
        for unit in &providers {
            run_provider(&mut run, unit);
            if run.cancelled {
                break;
            }
        }
    } else if calls_from_to(engine) {
        let first_from_to = providers.iter().position(|(provider, _)| provider.name == "matched_length").unwrap_or(providers.len());
        let (before, after) = providers.split_at(first_from_to);
        rayon::join(
            || providers.iter().any(|(p, _)| p.name == "sliver_checker").then(|| caches.copper_slivers(board)),
            || run.for_each_unit(before, run_provider),
        );
        if !run.cancelled {
            board.rebuild_from_to_cache();
            run.for_each_unit(after, run_provider);
        }
    } else {
        run.for_each_unit(&providers, run_provider);
    }
    super::phase::report_accrued();
    run.violations
}

fn calls_from_to(engine: &DrcEngine) -> bool {
    let mentions = |condition: Option<&DrcRuleCondition<PcbExpr>>| condition.is_some_and(|c| c.expression().to_lowercase().contains("fromto"));
    engine.rules.iter().any(|rule| mentions(rule.condition.as_ref()) || rule.constraints.iter().any(|constraint| mentions(constraint.test.as_ref())))
}

fn track_mask_margins(engine: &DrcEngine, board: &ExprBoard) -> HashMap<ItemId, i32> {
    board
        .board
        .tracks
        .par_iter()
        .enumerate()
        .filter_map(|(index, entry)| {
            let BoardTrack::Track(track) = entry else { return None };
            let item = ItemId::Track(index as u32);
            let constraint = engine.eval_rules(board, DrcConstraintType::SolderMaskExpansion, Some(item), None, track.layer);
            let margin = if constraint.value.has_opt() { constraint.value.opt() } else { 0 };
            Some((item, track.clamped_mask_margin(margin)))
        })
        .collect()
}
