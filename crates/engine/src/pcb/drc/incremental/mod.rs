mod diff;
mod fills;
pub(crate) use fills::teardrops_possible;
mod merge;
mod outside;

use crate::pcb::board::indices;
use crate::pcb::drc::report::note_unread;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::core::carry_connectivity_of_unique_items;
use crate::geom::box2::Box2I;
use crate::kiid::Kiid;
use crate::libeval::drc_rule::DrcConstraintType;
use crate::libeval::units::EdaUnits;
use crate::progress_reporter::ProgressReporter;
use crate::project::project_file::ProjectFile;

use super::super::board::Board;
use super::super::export::{BoardFile, DateTime, Reporter};
use super::super::expr::ExprBoard;
use super::super::expr::item::ItemId;
use super::super::item::Drawing;
use super::super::item_bbox::{drawing_bbox, track_bbox};
use super::super::layer::Lset;
use super::super::netlist_reader::Netlist;
use super::super::text_vars;
use super::super::zone::Zone;
use super::super::connectivity::ConnectivityData;
use super::super::connectivity::algo::ZoneTriangulations;
use super::super::zone_fill::{FillReport, fill_board_zones_with_progress, set_conditional_flashing_for_fills};
use super::cache::{RunCaches, max_clearances};
use super::code::DrcCode;
use super::engine::DrcEngine;
use super::item_props::clearance_overrides;
use super::phase::phase;
use super::job::{DrcBoard, board_drawing_sheet};
use super::provider::RunOptions;
use super::report::{ReportContext, Violation, effective_exclusions, resolve_exclusions};
use super::run::run_tests;
use super::solder_mask::memo::MaskMemo;

pub use diff::same_frame;
pub use outside::{Outside, hash_bytes};
use diff::{Changes, changes, duplicated_uuids, duplicates_any, same_copper_but_tracks};
use merge::Plan;

const EXACT_REACH: i32 = 1_000_000;

pub struct Source<'a> {
    pub path: &'a Path,
    pub project: Option<&'a ProjectFile>,
    pub rules: Option<&'a str>,
    pub rules_file: &'a str,
    pub netlist: Option<&'a dyn Fn() -> Option<Arc<Netlist>>>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wanted {
    pub units: EdaUnits,
    pub report_all_track_errors: bool,
    pub refill: bool,
    pub parity: bool,
    pub every: bool,
}

#[derive(Clone, PartialEq)]
struct Key {
    path: PathBuf,
    project: Option<ProjectFile>,
    rules: Option<String>,
    rules_file: String,
    wanted: Wanted,
}

impl Key {
    fn of(source: &Source, wanted: Wanted) -> Key {
        Key { path: source.path.to_path_buf(), project: source.project.cloned(), rules: source.rules.map(str::to_owned), rules_file: source.rules_file.to_owned(), wanted }
    }
}

#[derive(Clone)]
struct Noted {
    violation: Violation,
    nets: Vec<i32>,
}

#[derive(Debug, Clone, Copy)]
struct Renet {
    uuid: Kiid,
    bbox: Box2I,
    layers: Lset,
    was: i32,
    now: i32,
}

pub struct Checked {
    key: Key,
    live: Arc<Board>,
    checked: Arc<Board>,
    noted: Vec<Noted>,
    capped: Vec<DrcCode>,
    renetted: Vec<Renet>,
    reach: i32,
    board_uuid: Kiid,
    caches: Arc<RunCaches>,
    live_triangulations: ZoneTriangulations,
    duplicated: HashSet<Kiid>,
    mask: Option<Arc<MaskMemo>>,
    outside: blake3::Hash,
    connectivity: std::sync::Mutex<Option<ConnectivityData>>,
}

impl Checked {
    pub fn rebase(&mut self, live: Arc<Board>) {
        self.live = live;
    }

    #[cfg(test)]
    pub(super) fn held_bytes(&self) -> usize {
        let fill_bytes = |zone: &super::super::zone::Zone| zone.fills.values().flat_map(|fill| &fill.outlines).map(|chain| chain.points.len() * std::mem::size_of::<crate::geom::V2>()).sum::<usize>();
        let fills: usize = self.checked.zones.iter().zip(self.live.zones.iter()).filter(|(a, b)| a.fills != b.fills).map(|(zone, _)| fill_bytes(zone)).sum();
        let violations: usize = self.noted.iter().map(|noted| std::mem::size_of::<Noted>() + noted.violation.message.len() + noted.violation.items.len() * std::mem::size_of::<Kiid>() + noted.nets.len() * 4).sum();
        let triangulated = |held: &ZoneTriangulations| {
            let live: std::collections::HashMap<(usize, i32), Arc<crate::geom::shape_poly_set::ShapePolySet>> = self.live.zone_triangulations.entries().into_iter().collect();
            let layers: std::collections::HashMap<(usize, i32), usize> = held.zone_layer_bytes().into_iter().collect();
            let mut counted = std::collections::HashSet::new();
            held.entries().into_iter().filter(|(key, poly)| live.get(key).is_none_or(|shared| !Arc::ptr_eq(shared, poly))).map(|(key, poly)| (if counted.insert(Arc::as_ptr(&poly)) { poly.heap_bytes() } else { 0 }) + layers.get(&key).copied().unwrap_or(0)).sum::<usize>()
        };
        let connectivity = self.connectivity.lock().expect("no thread panics while it holds the carried connectivity").as_ref().map_or(0, ConnectivityData::heap_bytes);
        let mask = self.mask.as_ref().map_or(0, |mask| mask.heap_bytes());
        fills + violations + mask + self.renetted.len() * std::mem::size_of::<Renet>() + self.caches.held_bytes() + triangulated(&self.checked.zone_triangulations) + triangulated(&self.live_triangulations) + connectivity
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fallback {
    NoBase,
    RulesReadPlaces,
    CrossReferences,
    CappedBefore,
    BoardWide,
    Teardrops,
    ReachGrows,
    ManyZones,
    FillUnsettled,
    Limits,
    OutsideChanged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Taken {
    Full(Fallback),
    Updated { refilled: usize, examined: usize },
}

pub struct Outcome<T> {
    pub result: T,
    pub checked: Option<Checked>,
    pub taken: Taken,
    pub filled: Option<(Board, FillReport)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    Rules(String),
    Cancelled,
}

struct Ran<T> {
    result: Option<T>,
    noted: Vec<Noted>,
    capped: Vec<DrcCode>,
    renetted: Vec<Renet>,
    reach: i32,
    examined: usize,
    triangulations: ZoneTriangulations,
    connectivity: Option<ConnectivityData>,
    mask: Option<Arc<MaskMemo>>,
}

type UseRun<'a, T> = Box<dyn FnOnce(&ReportContext, &DrcEngine, &[Violation]) -> T + 'a>;

pub fn check<'a, T>(source: &Source, live: Arc<Board>, wanted: Wanted, base: Option<&Checked>, progress: Option<&ProgressReporter>, use_run: impl FnOnce(&ReportContext, &DrcEngine, &[Violation]) -> T + 'a) -> Result<Outcome<T>, Refused> {
    let key = Key::of(source, wanted);
    let digesting = phase("incremental: outside digest");
    let outside = outside::outside_digest(source.path, &live, source.project, std::env::vars_os());
    drop(digesting);
    let mut use_run: Option<UseRun<'a, T>> = Some(Box::new(use_run));
    let fallback = match base.filter(|base| base.key == key) {
        Some(base) if base.outside != outside => Fallback::OutsideChanged,
        Some(base) => match update(source, &live, wanted, base, progress, &mut use_run)? {
            Ok(outcome) => return Ok(outcome),
            Err(fallback) => fallback,
        },
        None => Fallback::NoBase,
    };
    full(source, live, wanted, (key, outside), base, fallback, progress, &mut use_run)
}

fn prepare(board: &mut Board, source: &Source) {
    text_vars::set_project_from(board, source.path, source.project);
    board.synchronize_properties();
}

#[allow(clippy::too_many_arguments)]
fn full<T>(source: &Source, live: Arc<Board>, wanted: Wanted, (key, outside): (Key, blake3::Hash), base: Option<&Checked>, fallback: Fallback, progress: Option<&ProgressReporter>, use_run: &mut Option<UseRun<T>>) -> Result<Outcome<T>, Refused> {
    let board_uuid = base.map_or_else(Kiid::random, |base| base.board_uuid);
    let caches = base.map(|base| base.caches.clone()).unwrap_or_default();
    let live_triangulations = base.map_or_else(|| live.zone_triangulations.clone(), |base| base.live_triangulations.clone());
    let mut board = Board::clone(&live);
    let mut filled = None;
    if wanted.refill {
        let quiet = ProgressReporter::new(0);
        let reporter = progress.unwrap_or(&quiet);
        reporter.advance_phase("Refilling all zones…");
        let report = fill_board_zones_with_progress(&mut board, source.path, source.project, reporter, source.rules, source.rules_file);
        if reporter.is_cancelled() {
            board = Board::clone(&live);
        } else if report.rules_error.is_none() {
            filled = Some((board.clone(), report));
        }
    }
    prepare(&mut board, source);
    let mut checked = board.clone();
    let ran = run_checks(source, board, wanted, board_uuid, None, &caches, progress, use_run)?;
    let result = ran.result.expect("a full run is never merged");
    checked.zone_triangulations = ran.triangulations;
    let cancelled = progress.is_some_and(ProgressReporter::is_cancelled);
    let duplicated = duplicated_uuids(&live);
    let checked = (!cancelled).then(|| Checked { key, live, checked: Arc::new(checked), noted: ran.noted, capped: ran.capped, renetted: ran.renetted, reach: ran.reach, board_uuid, caches, live_triangulations, duplicated, outside, mask: ran.mask, connectivity: std::sync::Mutex::new(ran.connectivity) });
    Ok(Outcome { result, checked, taken: Taken::Full(fallback), filled })
}

fn decide(source: &Source, live: &Board, wanted: Wanted, base: &Checked) -> Result<(), Fallback> {
    let _deciding = phase("incremental: decide");
    let ruling = phase("decide: rules");
    if !merge::rules_are_local(source, live) {
        return Err(Fallback::RulesReadPlaces);
    }
    drop(ruling);
    let referencing = phase("decide: cross references");
    if text_vars::has_cross_references(live) {
        return Err(Fallback::CrossReferences);
    }
    drop(referencing);
    if merge::capped_narrowed(base) {
        return Err(Fallback::CappedBefore);
    }
    let diffing = phase("decide: live diff");
    let Some(edit) = changes(&base.live, live, &HashSet::new(), &base.duplicated) else { return Err(Fallback::BoardWide) };
    drop(diffing);
    let counting = phase("decide: duplicates");
    if duplicates_any(live, &edit.items) {
        return Err(Fallback::BoardWide);
    }
    drop(counting);
    let reaching = phase("decide: reach inputs");
    let ((largest, barcode), (was_largest, was_barcode)) = (reach_inputs(live), reach_inputs(&base.live));
    if largest > was_largest || barcode && !was_barcode {
        return Err(Fallback::ReachGrows);
    }
    drop(reaching);
    let _teardrops = phase("decide: teardrops and zones");
    if wanted.refill && (fills::teardrops_possible(live, source.project) || fills::teardrops_possible(&base.checked, source.project)) {
        return Err(Fallback::Teardrops);
    }
    if wanted.refill && fills::zones_to_refill(live, &edit, base.reach).len() > fills::MOST_REFILLED {
        return Err(Fallback::ManyZones);
    }
    Ok(())
}

fn reach_inputs(board: &Board) -> (i32, bool) {
    let zone = |zone: &Zone| if zone.is_rule_area { 0 } else { zone.clearance };
    let board_zones = board.zones.iter().map(|zone| zone.thermal_gap.max(zone.min_thickness).max(zone.thermal_spoke_width).max(zone.clearance));
    let footprint_zones = board.footprints.iter().flat_map(|footprint| footprint.zones.iter().map(zone));
    let pads = (0..).zip(board.footprints.iter()).flat_map(|(f, footprint)| indices(&footprint.pads).filter_map(move |pad| clearance_overrides(board, ItemId::Pad { footprint: f, pad }).map(|(value, _)| value)));
    let largest = board_zones.chain(footprint_zones).chain(pads).max().unwrap_or(0);
    (largest, board.drawings.iter().any(|drawing| matches!(drawing, Drawing::Barcode(_))))
}

fn update<'a, T>(source: &Source, live: &Arc<Board>, wanted: Wanted, base: &Checked, progress: Option<&ProgressReporter>, use_run: &mut Option<UseRun<'a, T>>) -> Result<Result<Outcome<T>, Fallback>, Refused> {
    if let Err(fallback) = decide(source, live, wanted, base) {
        return Ok(Err(fallback));
    }
    let preparing = phase("incremental: clone and prepare");
    let mut board = Board::clone(live);
    board.zone_triangulations = base.live_triangulations.clone();
    prepare(&mut board, source);
    drop(preparing);
    let mut live_triangulations = base.live_triangulations.clone();
    let mut refilled = 0;
    let mut same_zones = HashSet::new();
    if !wanted.refill || fills::carry_copper(&mut board, &base.checked, &base.live, live) {
        board.zone_triangulations = base.checked.zone_triangulations.clone();
    } else {
        let _refilling = phase("incremental: refill");
        let propagating = phase("incremental: propagate");
        let kept = base.connectivity.lock().expect("no thread panics while it holds the carried connectivity").take().and_then(|data| carry_connectivity_of_unique_items(data, &base.checked, &board));
        let propagated = match kept {
            Some(mut data) => {
                data.propagate_nets_before_ratsnest(&mut board);
                data
            }
            None => ConnectivityData::build_before_ratsnest(&mut board).0,
        };
        let before = board.clone();
        drop(propagating);
        live_triangulations = board.zone_triangulations.clone();
        same_zones = fills::carry(&mut board, &base.checked, &base.live, live);
        board.zone_triangulations = base.checked.zone_triangulations.clone();
        let flashing = phase("incremental: flashing");
        set_conditional_flashing_for_fills(&mut board, source.path, source.project);
        drop(flashing);
        let diffing = phase("incremental: refill diff");
        let Some(edit) = changes(&base.checked, &board, &same_zones, &base.duplicated) else { return Ok(Err(Fallback::BoardWide)) };
        drop(diffing);
        let refilled_zones = fills::refill(&mut board, &base.checked, source, &edit, base.reach, progress, Some((propagated, before)));
        if progress.is_some_and(ProgressReporter::is_cancelled) {
            return Err(Refused::Cancelled);
        }
        let Some(zones) = refilled_zones else { return Ok(Err(Fallback::FillUnsettled)) };
        refilled = zones.len();
        same_zones.retain(|uuid| !zones.contains(uuid));
    }
    let diffing = phase("incremental: checked diff");
    let Some(checked_edit) = changes(&base.checked, &board, &same_zones, &base.duplicated) else { return Ok(Err(Fallback::BoardWide)) };
    drop(diffing);
    let mut checked = board.clone();
    let ran = run_checks(source, board, wanted, base.board_uuid, Some((&checked_edit, base)), &base.caches, progress, use_run)?;
    let Some(result) = ran.result else { return Ok(Err(Fallback::Limits)) };
    if ran.reach > base.reach {
        return Ok(Err(Fallback::ReachGrows));
    }
    checked.zone_triangulations = ran.triangulations;
    let checked = Checked { key: base.key.clone(), live: live.clone(), checked: Arc::new(checked), noted: ran.noted, capped: ran.capped, renetted: ran.renetted, reach: ran.reach, board_uuid: base.board_uuid, caches: base.caches.clone(), live_triangulations, duplicated: base.duplicated.clone(), mask: ran.mask, outside: base.outside, connectivity: std::sync::Mutex::new(ran.connectivity) };
    Ok(Ok(Outcome { result, checked: Some(checked), taken: Taken::Updated { refilled, examined: ran.examined }, filled: None }))
}

fn renetted(source: &Board, propagated: &Board) -> Vec<Renet> {
    let shape_net = |drawing: &Drawing| match drawing {
        Drawing::Shape(shape) => Some(shape.net),
        _ => None,
    };
    let tracks = source
        .tracks
        .iter()
        .zip(propagated.tracks.iter())
        .filter(|(was, now)| diff::track_net(was) != diff::track_net(now))
        .map(|(was, now)| Renet { uuid: now.uuid(), bbox: track_bbox(propagated, now), layers: diff::track_copper_layers(propagated, now), was: diff::track_net(was), now: diff::track_net(now) });
    let drawings = source.drawings.iter().zip(propagated.drawings.iter()).filter_map(|(was, now)| {
        let (before, after) = (shape_net(was)?, shape_net(now)?);
        (before != after).then_some(Renet { uuid: now.uuid(), bbox: drawing_bbox(propagated, None, now)?, layers: Lset::of(&[now.layer()]).and(Lset::all_cu_mask(propagated.copper_layer_count)), was: before, now: after })
    });
    tracks.chain(drawings).collect()
}

fn reach(checker: &DrcEngine, expr: &ExprBoard) -> i32 {
    let worst = |ty| checker.query_worst_constraint(ty, false).map_or(0, |constraint| constraint.value.min());
    let whole = max_clearances(checker, expr);
    let design = expr.design;
    let mask = design.solder_mask_expansion.max(design.solder_mask_to_copper_clearance).max(0);
    let zones = expr.board.zones.iter().map(|zone| zone.thermal_gap.max(zone.min_thickness).max(zone.thermal_spoke_width)).max().unwrap_or(0);
    whole
        .clearance
        .max(whole.physical)
        .max(worst(DrcConstraintType::SilkClearance))
        .max(worst(DrcConstraintType::CourtyardClearance))
        .max(worst(DrcConstraintType::EdgeClearance))
        .max(worst(DrcConstraintType::HoleToHole))
        .max(design.silk_clearance)
        .max(mask)
        .max(zones)
        .saturating_add(EXACT_REACH)
}

fn violation_nets(expr: &ExprBoard, violation: &Violation) -> Vec<i32> {
    violation.items.iter().filter_map(|uuid| expr.item_by_uuid(uuid)?.net(expr.board)).collect()
}

#[allow(clippy::too_many_arguments)]
fn run_checks<T>(source: &Source, board: Board, wanted: Wanted, board_uuid: Kiid, narrowing: Option<(&Changes, &Checked)>, caches: &Arc<RunCaches>, progress: Option<&ProgressReporter>, use_run: &mut Option<UseRun<T>>) -> Result<Ran<T>, Refused> {
    let loading = phase("incremental: load");
    let drawing_sheet = board_drawing_sheet(source.path, &board, source.project, &mut Reporter::default());
    let unpropagated = board.clone();
    let kept = narrowing.filter(|(_, base)| same_copper_but_tracks(&board, &base.checked)).and_then(|(_, base)| {
        let data = base.connectivity.lock().expect("no thread panics while it holds the carried connectivity").take()?;
        if std::ptr::eq(&*board.tracks, &*base.checked.tracks) {
            return Some((data, false));
        }
        let _carrying = phase("load: carry connectivity");
        carry_connectivity_of_unique_items(data, &base.checked, &board).map(|data| (data, true))
    });
    let building = phase("load: drc board");
    let mut drc = DrcBoard::keeping(source.path, board, source.project.cloned(), kept);
    drop(building);
    drc.state.drawing_sheet = Some(drawing_sheet);
    drc.state.board_uuid = board_uuid;
    let connecting = phase("load: connectivity");
    drc.finish_connectivity();
    drop(connecting);
    let renetted = renetted(&unpropagated, &drc.board);
    drop(unpropagated);
    drc.state.netlist = source.netlist.and_then(|netlist| netlist());
    let exprs = phase("load: expr board");
    let expr = drc.expr_board();
    drop(exprs);
    let ruling = phase("load: rules");
    let (mut checker, error) = DrcEngine::with_rules_text(&expr, source.rules, source.rules_file);
    drop(ruling);
    if let Some(error) = error {
        return Err(Refused::Rules(error.to_string()));
    }
    checker.share_run_caches(caches.clone());
    if wanted.every {
        checker.report_every_error();
    }
    drop(loading);
    let reach = reach(&checker, &expr);
    let exclusions = effective_exclusions(&expr);
    let options = RunOptions { units: wanted.units, report_all_track_errors: wanted.report_all_track_errors, test_footprints: drc.state.netlist.is_some() };
    let net_reach = 2 * checker.query_distinct_constraints(DrcConstraintType::ConnectionWidth).last().copied().unwrap_or(0);
    let plan = narrowing.map(|(edit, base)| Plan::of(edit, base, &renetted, (reach, net_reach), &expr));
    match &plan {
        Some(plan) => plan.apply(&mut checker, narrowing.and_then(|(_, base)| base.mask.clone())),
        None => checker.keep_mask_memo(None),
    }
    let testing = phase("incremental: tests");
    let fresh = run_tests(&checker, &expr, &drc.state, options, progress);
    drop(testing);
    let mask = checker.take_mask_memo().map(Arc::new);
    if narrowing.is_some() && progress.is_some_and(ProgressReporter::is_cancelled) {
        return Err(Refused::Cancelled);
    }
    caches.between_checks(narrowing.is_some());
    let triangulations = drc.board.zone_triangulations.clone();
    let capped: Vec<DrcCode> = DrcCode::all().iter().copied().filter(|&code| !drc.design.ignore(code) && checker.is_error_limit_exceeded(code)).collect();
    let fresh: Vec<Noted> = fresh.into_iter().map(|violation| Noted { nets: violation_nets(&expr, &violation), violation }).collect();
    let examined = plan.as_ref().map_or(0, Plan::examined);
    let noted = match (narrowing, &plan) {
        (Some((_, base)), Some(plan)) => {
            match plan.merge(&base.noted, fresh, &expr) {
                Some(merged) if merge::within_limits(&merged, &capped, &drc.design, base) => merged,
                _ => {
                    return Ok(Ran { result: None, noted: Vec::new(), capped, renetted, reach, examined, triangulations, connectivity: None, mask: None });
                }
            }
        }
        _ => fresh,
    };
    let use_run = use_run.take().expect("a check reports once");
    let mut violations: Vec<Violation> = noted.iter().map(|noted| noted.violation.clone()).collect();
    crate::pcb::flex::check::note_flex(&expr, source.project, &mut violations);
    resolve_exclusions(&mut violations, &exclusions);
    note_unread(expr.board, &mut violations);
    let context = ReportContext::new(&expr, wanted.units, board_uuid, BoardFile::new(source.path).full_name(), DateTime::now().iso8601());
    let result = use_run(&context, &checker, &violations);
    drop(context);
    drop(checker);
    drop(expr);
    let shrinking = phase("incremental: keep connectivity");
    let mut connectivity = std::mem::take(&mut drc.connectivity);
    connectivity.shrink_to_fit();
    drop(shrinking);
    let connectivity = Some(connectivity);
    Ok(Ran { result: Some(result), noted, capped, renetted, reach, examined, triangulations, connectivity, mask })
}
