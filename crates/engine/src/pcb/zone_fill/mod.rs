// Port of KiCad 10.0.8 pcbnew/zone_filler.cpp (ZONE_FILLER::Fill and its helpers), with FillAllZones of
// pcbnew/tools/zone_filler_tool.cpp.

mod board_index;
mod connect;
mod copper;
mod dag;
mod fill_cache;
mod fill_publish;
mod flashing;
mod hatch;
mod memo;
mod report;
mod teardrops;
mod thieving;
pub(crate) mod items;
pub(crate) mod spokes;
#[cfg(test)]
mod tests;
mod zone_geom;

use crate::pcb::board::indices;
use board_index::BoardIndex;
use fill_publish::{cache_fill_triangulation, publish_fills, refresh_zones_in_connectivity};

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex, OnceLock};

use rayon::prelude::*;

use crate::geom::box2::Box2I;
pub use crate::geom::memo::Memo;
use crate::geom::op_trace::{self, Stages};
use crate::geom::poly_containment_index::PolyContainmentIndex;
use crate::geom::shape::ShapeRef;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::{ShapePolySet, Threads};
use crate::geom::stl_sort;
use crate::kiid::Kiid;
use crate::progress_reporter::ProgressReporter;
use crate::project::local_settings::LocalSettings;
use crate::project::project_file::ProjectFile;

use super::board::Board;
use super::board_outline::board_polygon_outlines;
use super::component_class::{combined_component_classes, ComponentClass, ComponentClassSettings};
use super::connectivity::algo::IsolatedIslands;
use super::connectivity::ConnectivityData;
use super::design_settings::BoardDesignSettings;
use super::drc::cache::{biggest_clearance_value, max_clearance_value};
use super::drc::engine::DrcEngine;
use super::drc::geometry::{zone_bbox, zone_outline_poly_set, Courtyard};
use super::expr::item::ItemId;
use super::expr::memo::FunctionMemo;
use super::expr::ExprBoard;
use super::layer::{Lset, PcbLayerId};
use super::net_settings::NetSettings;
use super::pad::ZoneLayerOverride;
use super::teardrop::update_teardrops;
use super::track::BoardTrack;
use super::zone::{CornerSmoothing, IslandRemovalMode, Zone, ZoneFillMode};

pub use memo::{enabled as fill_memo_policy, for_board as fill_memo_for_board, Owner as FillMemoOwner, owned_stats as fill_memo_stats, release as release_fill_memo, release_all as release_all_fill_memos, release_idle as release_idle_fill_memos, set_enabled as set_fill_memo_enabled, set_min_vertices as set_fill_memo_min_vertices};

pub use report::FillReport;
pub(crate) use report::validate_rules;
pub(crate) use teardrops::identify_t_fillets;
pub use teardrops::{update_board_teardrops, update_board_teardrops_after_edit};
pub use hatch::{is_refused_zone_warning, refused_zone_warning};
pub use report::kept_zone_warning;
use report::unread_reason;
pub use zone_geom::higher_priority;

const EXTRA_CLEARANCE: i32 = 500;

pub const MAX_REFILL_ITERATIONS: usize = 8;

#[derive(Clone, Copy)]
pub struct FillRules<'a> {
    pub design: &'a BoardDesignSettings,
    pub net_settings: &'a NetSettings,
    pub project: Option<&'a ProjectFile>,
    pub rules_text: Option<&'a str>,
    pub rules_name: &'a str,
    pub prototype_zone_fill: bool,
    pub iterative_refill: bool,
    pub progress: Option<&'a ProgressReporter>,
    pub memo: Option<&'a Memo>,
}

pub const REFILL_PHASES: i32 = 4;

pub fn fill_all_zones(board: &mut Board, rules: &FillRules) -> FillReport {
    let connectivity = {
        let _scope = op_trace::scope("teardrops");
        match update_teardrops(board, rules) {
            Ok(connectivity) => connectivity,
            Err(error) => return FillReport::refusing(&error),
        }
    };
    let zones: Vec<u32> = indices(&board.zones).collect();
    fill_with_connectivity(board, rules, &zones, connectivity)
}

fn fill_every_zone(board: &mut Board, rules: &FillRules) -> FillReport {
    let zones: Vec<u32> = indices(&board.zones).collect();
    fill(board, rules, &zones)
}

pub fn fill_board_zones_without_teardrops_with_progress(board: &mut Board, path: &Path, project: Option<&ProjectFile>, progress: &ProgressReporter, rules_text: Option<&str>, rules_name: &str) -> FillReport {
    with_rules_texts(memo::Pass::Whole, board, path, project, rules_text, rules_name, |board, rules| {
        fill_every_zone(board, &FillRules { progress: Some(progress), ..*rules })
    })
}

pub fn fill_board_zones(board: &mut Board, path: &Path) -> FillReport {
    with_board_rules(board, path, fill_all_zones)
}

pub fn fill_board_zones_subset(board: &mut Board, path: &Path, zones: &[u32]) -> FillReport {
    with_board_rules(board, path, |board, rules| fill(board, rules, zones))
}

pub fn fill_board_zones_subset_with_progress(board: &mut Board, path: &Path, project: Option<&ProjectFile>, zones: &[u32], progress: &ProgressReporter, rules_text: Option<&str>, rules_name: &str) -> FillReport {
    with_rules_texts(memo::Pass::Whole, board, path, project, rules_text, rules_name, |board, rules| fill(board, &FillRules { progress: Some(progress), ..*rules }, zones))
}

#[allow(clippy::too_many_arguments)]
pub fn fill_board_zones_subset_keeping_nets(board: &mut Board, path: &Path, project: Option<&ProjectFile>, zones: &[u32], progress: &ProgressReporter, rules_text: Option<&str>, rules_name: &str, carried: Option<ConnectivityData>) -> FillReport {
    with_rules_texts(memo::Pass::Partial, board, path, project, rules_text, rules_name, |board, rules| match validate_rules(board, rules) {
        Ok(()) => {
            let connectivity = match carried {
                Some(mut connectivity) => {
                    connectivity.propagate_keeping_nets(board);
                    connectivity
                }
                None => ConnectivityData::build_keeping_nets(board),
            };
            fill_with_connectivity(board, &FillRules { progress: Some(progress), ..*rules }, zones, Some(connectivity))
        }
        Err(error) => FillReport::refusing(&error),
    })
}

pub fn set_conditional_flashing_for_fills(board: &mut Board, path: &Path, project: Option<&ProjectFile>) {
    let max_error = BoardDesignSettings::load(project, board).max_error;
    let board_cu = Lset::all_cu_mask(board.copper_layer_count);
    let setting = super::drc::phase::phase("flashing: set");
    flashing::set_conditional_flashing(board, board_cu, max_error);
    drop(setting);
    let _reevaluating = super::drc::phase::phase("flashing: reevaluate");
    flashing::reevaluate_flashing(board, board_cu, memo::for_board(path).as_deref());
}

pub fn fill_zones_with_project(board: &mut Board, path: &Path, project: &ProjectFile) -> FillReport {
    with_project_rules(board, path, Some(project.clone()), fill_every_zone)
}

pub fn fill_board_zones_with_progress(board: &mut Board, path: &Path, project: Option<&ProjectFile>, progress: &ProgressReporter, rules_text: Option<&str>, rules_name: &str) -> FillReport {
    memo::set_enabled(true);
    with_rules_texts(memo::Pass::Whole, board, path, project, rules_text, rules_name, |board, rules| {
        fill_all_zones(board, &FillRules { progress: Some(progress), ..*rules })
    })
}

fn project_file_of(path: &Path) -> Option<ProjectFile> {
    std::fs::read_to_string(path.with_extension("kicad_pro")).ok().and_then(|text| ProjectFile::load(&text).ok())
}

fn rules_file_text(path: &Path) -> (Option<String>, String) {
    let rules_path = path.with_extension("kicad_dru");
    let text = std::fs::read(&rules_path).ok().map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
    (text, rules_path.to_string_lossy().into_owned())
}

pub(crate) fn with_board_rules(board: &mut Board, path: &Path, run: impl FnOnce(&mut Board, &FillRules) -> FillReport) -> FillReport {
    let started = std::time::Instant::now();
    let project = project_file_of(path);
    if op_trace::enabled() {
        eprintln!("TRACE before the fill: project file {:.3} s", started.elapsed().as_secs_f64());
    }
    with_project_rules(board, path, project, run)
}

fn with_project_rules(board: &mut Board, path: &Path, project: Option<ProjectFile>, run: impl FnOnce(&mut Board, &FillRules) -> FillReport) -> FillReport {
    let (text, name) = rules_file_text(path);
    with_rules_texts(memo::Pass::Whole, board, path, project.as_ref(), text.as_deref(), &name, run)
}

fn with_rules_texts(pass: memo::Pass, board: &mut Board, path: &Path, project: Option<&ProjectFile>, rules_text: Option<&str>, rules_name: &str, run: impl FnOnce(&mut Board, &FillRules) -> FillReport) -> FillReport {
    op_trace::reset();
    let _scope = op_trace::scope("rules_load");
    let read = |extension: &str| std::fs::read_to_string(path.with_extension(extension)).ok();
    let local = read("kicad_prl").and_then(|text| LocalSettings::parse(&text).ok());
    let design = BoardDesignSettings::load(project, board);
    let net_settings = NetSettings::load(project, &board.legacy);
    let memo = memo::for_board(path);
    board.zone_triangulations.set_fill_memo(memo.as_ref().map(std::sync::Arc::downgrade).unwrap_or_default());
    let rules = FillRules {
        design: &design,
        net_settings: &net_settings,
        project,
        rules_text,
        rules_name,
        prototype_zone_fill: local.is_some_and(|local| local.board().prototype_zone_fills),
        iterative_refill: true,
        progress: None,
        memo: memo.as_deref(),
    };
    drop(_scope);
    let _scope = op_trace::scope("run");
    let report = run(board, &rules);
    let started = std::time::Instant::now();
    if memo.is_some() {
        memo::finish_fill(path, pass);
    }
    if op_trace::enabled() {
        eprintln!("TRACE after the fill: memo pass {:.3} s", started.elapsed().as_secs_f64());
    }
    report
}

pub(crate) struct ZoneInfo<'a> {
    pub item: ItemId,
    pub zone: &'a Zone,
    pub bbox: Box2I,
    outline: OnceLock<ShapePolySet>,
}

impl ZoneInfo<'_> {
    pub fn outline(&self) -> &ShapePolySet {
        self.outline.get_or_init(|| {
            let mut poly = zone_outline_poly_set(self.zone);
            poly.cache_triangulation_with(false, false, Threads::Caller);
            poly
        })
    }
}

fn zone_infos(board: &Board) -> Vec<ZoneInfo<'_>> {
    let mut zones = Vec::new();
    for (index, zone) in (0..).zip(board.zones.iter()) {
        zones.push(ZoneInfo { item: ItemId::Zone(index), zone, bbox: zone_bbox(zone), outline: OnceLock::new() });
    }
    for (f, fp) in (0..).zip(board.footprints.iter()) {
        for (z, zone) in (0..).zip(fp.zones.iter()) {
            let item = ItemId::FpZone { footprint: f, zone: z };
            zones.push(ZoneInfo { item, zone, bbox: zone_bbox(zone), outline: OnceLock::new() });
        }
    }
    zones
}

type FillKey = (usize, PcbLayerId);

#[derive(Default)]
struct FillState {
    worst_clearance: i32,
    biggest_clearance: i32,
    prototype_zone_fill: bool,
    board_outline_valid: bool,
    board_outline: ShapePolySet,
    fills: HashMap<FillKey, ShapePolySet>,
    pre_knockout_fill: HashMap<FillKey, ShapePolySet>,
    same_net_apron: HashMap<FillKey, ShapePolySet>,
    pre_hatch_solid_fill: HashMap<FillKey, ShapePolySet>,
    refill_results: HashMap<FillKey, (u128, ShapePolySet)>,
    refused: Mutex<BTreeSet<usize>>,
    rule_memo: FunctionMemo,
    shared_back_half: fill_cache::SharedBackHalf,
}

#[derive(Default)]
struct FillCaches {
    pre_knockout_fill: Option<ShapePolySet>,
    same_net_apron: Option<ShapePolySet>,
    pre_hatch_solid_fill: Option<ShapePolySet>,
}

struct LiveFills {
    index: HashMap<FillKey, usize>,
    slots: Vec<OnceLock<Arc<ShapePolySet>>>,
}

fn live_fill<'f>(zones: &[ZoneInfo<'f>], state: &'f FillState, live: Option<&'f LiveFills>, zone: usize, layer: PcbLayerId) -> Option<Cow<'f, ShapePolySet>> {
    if let Some(live) = live {
        if let Some(&slot) = live.index.get(&(zone, layer)) {
            return Some(live.slots[slot].get().map_or_else(|| Cow::Owned(ShapePolySet::new()), |fill| Cow::Borrowed(&**fill)));
        }
    }
    if let Some(fill) = state.fills.get(&(zone, layer)) {
        return Some(Cow::Borrowed(fill));
    }
    let info = &zones[zone];
    info.zone.layers.contains(layer).then(|| Cow::Owned(info.zone.fill_poly_set(layer)))
}

struct Worker<'a> {
    expr: ExprBoard<'a>,
    engine: DrcEngine,
    bboxes: Mutex<HashMap<ItemId, Box2I>>,
    memo: Option<&'a Memo>,
}

impl<'a> Worker<'a> {
    fn new(board: &'a Board, rules: &'a FillRules<'a>, connectivity: &'a ConnectivityData, parts: &RuleParts) -> Worker<'a> {
        let mut expr = ExprBoard::with_courtyards(board, rules.design, rules.net_settings, connectivity, parts.courtyards.clone());
        expr.component_classes = parts.component_classes.clone();
        let engine = DrcEngine::with_rules_text(&expr, rules.rules_text, rules.rules_name).0;
        Worker { expr, engine, bboxes: Mutex::default(), memo: rules.memo }
    }
}

const INNER_POOL_STACK: usize = 16 << 20;

pub(super) fn inner_pool() -> &'static rayon::ThreadPool {
    static POOL: OnceLock<rayon::ThreadPool> = OnceLock::new();
    POOL.get_or_init(|| rayon::ThreadPoolBuilder::new().stack_size(INNER_POOL_STACK).build().expect("the zone fill thread pool starts"))
}

struct Filler<'a> {
    expr: &'a ExprBoard<'a>,
    engine: &'a DrcEngine,
    zones: &'a [ZoneInfo<'a>],
    max_error: i32,
    iterative_refill: bool,
    bboxes: &'a Mutex<HashMap<ItemId, Box2I>>,
    index: Option<&'a BoardIndex>,
    state: &'a FillState,
    live: Option<&'a LiveFills>,
    memo: Option<&'a Memo>,
}

impl<'a> Filler<'a> {
    fn new(worker: &'a Worker<'a>, zones: &'a [ZoneInfo<'a>], index: Option<&'a BoardIndex>, state: &'a FillState, live: Option<&'a LiveFills>, iterative_refill: bool) -> Filler<'a> {
        let max_error = worker.expr.design.max_error;
        Filler {
            expr: &worker.expr,
            engine: &worker.engine,
            zones,
            max_error,
            iterative_refill,
            bboxes: &worker.bboxes,
            index,
            state,
            live,
            memo: worker.memo,
        }
    }

    fn board(&self) -> &'a Board {
        self.expr.board
    }

    fn item_bbox(&self, item: ItemId) -> Box2I {
        if let Some(bbox) = self.index.and_then(|index| index.boxes.get(&item)) {
            return *bbox;
        }
        if let Some(bbox) = self.bboxes.lock().expect("no fill panics").get(&item) {
            return *bbox;
        }
        let bbox = self.expr.bounding_box(item);
        self.bboxes.lock().expect("no fill panics").insert(item, bbox);
        bbox
    }

    fn live_fill(&self, zone: usize, layer: PcbLayerId) -> Option<Cow<'a, ShapePolySet>> {
        live_fill(self.zones, self.state, self.live, zone, layer)
    }

    fn zone_knockout_may_interact(&self, zone: usize, knockout: usize) -> bool {
        zone_knockout_may_interact(self.zones, self.state, self.expr.design, zone, knockout)
    }

    fn fill_single_zone(&self, zone: usize, layer: PcbLayerId, caches: &mut FillCaches) -> Option<ShapePolySet> {
        let board_outline = self.state.board_outline_valid.then(|| self.state.board_outline.clone());
        let (max_extents, smoothed) = self.build_smoothed_poly(zone, layer, board_outline.as_ref(), true)?;
        let smoothed = smoothed.unwrap_or_default();
        if self.zones[zone].zone.is_on_copper_layer() {
            Some(self.fill_copper_zone(zone, layer, &smoothed, &max_extents, caches))
        } else {
            Some(self.fill_non_copper_zone(zone, layer, &smoothed))
        }
    }
}

fn zone_knockout_may_interact(zones: &[ZoneInfo], state: &FillState, design: &BoardDesignSettings, zone: usize, knockout: usize) -> bool {
    let (a, b) = (&zones[zone], &zones[knockout]);
    let mut reach = state.worst_clearance + EXTRA_CLEARANCE + design.max_error + a.zone.min_thickness;
    if design.zone_keep_external_fillets {
        for z in [a.zone, b.zone] {
            if z.corner_smoothing != CornerSmoothing::None {
                reach += z.corner_radius;
            }
        }
    }
    let mut bbox = a.bbox;
    bbox.inflate_by(reach);
    if !bbox.intersects(&b.bbox) {
        return false;
    }
    a.outline().collide_shape(ShapeRef::PolySet(b.outline()), reach, None, None)
}

fn fill_order(zones: &[ZoneInfo], to_fill: &[FillKey]) -> Vec<FillKey> {
    let mut order = to_fill.to_vec();
    order.sort_by(|a, b| {
        let (za, zb) = (zones[a.0].zone, zones[b.0].zone);
        if higher_priority(za, zb) {
            std::cmp::Ordering::Less
        } else if higher_priority(zb, za) {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        }
    });
    order
}

fn reads_fill_of(zones: &[ZoneInfo], state: &FillState, design: &BoardDesignSettings, waiter: FillKey, dependency: FillKey) -> bool {
    let (zone, layer) = waiter;
    let (other, other_layer) = dependency;
    if zone == other || layer != other_layer {
        return false;
    }
    let (z, k) = (zones[zone].zone, zones[other].zone);
    !k.is_rule_area && k.layers.contains(layer) && higher_priority(k, z) && k.net != z.net && zone_knockout_may_interact(zones, state, design, zone, other)
}

pub struct SmoothedPoly {
    pub polygon: ShapePolySet,
    pub apron: Option<ShapePolySet>,
}

fn single_worker<'a>(board: &'a Board, rules: &'a FillRules, connectivity: &'a ConnectivityData) -> Worker<'a> {
    let expr = expr_board(board, rules, connectivity);
    let engine = DrcEngine::with_rules_text(&expr, rules.rules_text, rules.rules_name).0;
    Worker { expr, engine, bboxes: Mutex::default(), memo: rules.memo }
}

pub fn zone_smoothed_poly(board: &mut Board, rules: &FillRules, zone: usize, layer: PcbLayerId, board_outline: Option<&ShapePolySet>, with_apron: bool) -> Option<SmoothedPoly> {
    let connectivity = ConnectivityData::build(board);
    let worker = single_worker(board, rules, &connectivity);
    let (zones, state) = (zone_infos(board), FillState::default());
    let filler = Filler::new(&worker, &zones, None, &state, None, false);
    filler.build_smoothed_poly(zone, layer, board_outline, with_apron).map(|(polygon, apron)| SmoothedPoly { polygon, apron })
}

pub fn zone_smoothed_outline_polygon(board: &mut Board, rules: &FillRules, zone: usize, clearance: i32, error_loc: crate::geom::shape::ErrorLoc, board_outline: Option<&ShapePolySet>) -> ShapePolySet {
    let connectivity = ConnectivityData::build(board);
    let worker = single_worker(board, rules, &connectivity);
    let (zones, state) = (zone_infos(board), FillState::default());
    let filler = Filler::new(&worker, &zones, None, &state, None, false);
    let mut buffer = ShapePolySet::new();
    filler.transform_smoothed_outline_with_board_outline(zone, &mut buffer, clearance, error_loc, board_outline);
    buffer
}

pub fn zone_interacting_zones(board: &mut Board, rules: &FillRules, zone: usize, layer: PcbLayerId) -> (Vec<usize>, Vec<usize>) {
    let connectivity = ConnectivityData::build(board);
    let worker = single_worker(board, rules, &connectivity);
    let (zones, state) = (zone_infos(board), FillState::default());
    let filler = Filler::new(&worker, &zones, None, &state, None, false);
    filler.interacting_zones(zone, layer)
}

fn hash_of(poly: &ShapePolySet) -> u128 {
    let hash = poly.get_hash();
    u128::from(hash.value64[0]) | (u128::from(hash.value64[1]) << 64)
}

pub(crate) fn expr_board<'a>(board: &'a Board, rules: &'a FillRules, connectivity: &'a ConnectivityData) -> ExprBoard<'a> {
    let mut expr = ExprBoard::new(board, rules.design, rules.net_settings, connectivity);
    let classes = combined_component_classes(&expr, &ComponentClassSettings::load(rules.project));
    expr.set_component_classes(classes);
    expr
}

struct RuleParts {
    courtyards: Vec<Arc<Courtyard>>,
    component_classes: Vec<Arc<ComponentClass>>,
}

fn first_pass(board: &Board, rules: &FillRules, connectivity: &ConnectivityData, parts: &RuleParts, state: &mut FillState, to_fill: &[FillKey]) -> Option<Vec<(FillKey, FillCaches)>> {
    let mut stages = Stages::new();
    stages.next("dag_setup");
    let zones = zone_infos(board);
    let order = fill_order(&zones, to_fill);
    let index: HashMap<FillKey, usize> = order.iter().enumerate().map(|(i, &key)| (key, i)).collect();
    let state_view: &FillState = state;
    let successors: Vec<Vec<usize>> = {
        order
            .par_iter()
            .map(|&dependency| {
                let candidates = order.iter().enumerate().filter(|&(_, &waiter)| reads_fill_of(&zones, state_view, rules.design, waiter, dependency));
                candidates.map(|(waiter, _)| waiter).collect()
            })
            .collect()
    };
    let in_degree: Vec<AtomicUsize> = (0..order.len()).map(|_| AtomicUsize::new(0)).collect();
    for &waiter in successors.iter().flatten() {
        in_degree[waiter].fetch_add(1, AtomicOrdering::Relaxed);
    }
    let mut seeds: Vec<usize> = (0..order.len()).filter(|&i| in_degree[i].load(AtomicOrdering::Relaxed) == 0).collect();
    seeds.sort_by_key(|&i| std::cmp::Reverse(zones[order[i].0].bbox.area()));
    let live = LiveFills { index, slots: (0..order.len()).map(|_| OnceLock::new()).collect() };
    let caches: Vec<Mutex<FillCaches>> = (0..order.len()).map(|_| Mutex::default()).collect();
    stages.next("worker");
    let mut worker = Worker::new(board, rules, connectivity, parts);
    stages.next("board_index");
    let index = BoardIndex::new(board, &worker);
    stages.next("jobs");
    let pass_context = op_trace::context();
    let memo = rules.memo;
    let inline = order.len() <= 8;
    let (sender, receiver) = std::sync::mpsc::channel::<(usize, PcbLayerId, Arc<ShapePolySet>)>();
    let receiver = Mutex::new(receiver);
    let triangulation_context = pass_context.clone();
    std::thread::scope(|scope| {
        if !inline {
            let worker_count = rayon::current_num_threads().min(order.len()).min(8).max(1);
            for _ in 0..worker_count {
                let context = &triangulation_context;
                let receiver = &receiver;
                scope.spawn(move || loop {
                    let task = receiver.lock().expect("no fill panics").recv();
                    let Ok((z, layer, fill)) = task else { break };
                    let _adopted = op_trace::adopt(context);
                    let _scope = op_trace::scope(&format!("triangulate z{z} {}", layer.name()));
                    cache_fill_triangulation(board, z, layer, &fill, memo);
                });
            }
        }
        let sender = Mutex::new(sender);
        {
            let work = |i: usize| {
                if cancelled(rules) {
                    return;
                }
                let (z, layer) = order[i];
                let _adopted = op_trace::adopt(&pass_context);
                let _scope = op_trace::scope(&format!("job z{z} {}", layer.name()));
                let filler = Filler::new(&worker, &zones, Some(&index), state_view, Some(&live), rules.iterative_refill);
                let mut item_caches = FillCaches::default();
                let filled = filler.fill_single_zone(z, layer, &mut item_caches);
                *caches[i].lock().expect("no fill panics") = item_caches;
                if let Some(fill) = filled {
                    let fill = Arc::new(fill);
                    if board.zones.get(z).is_some_and(|zone| zone.is_on_copper_layer()) {
                        if inline {
                            let _scope = op_trace::scope("triangulate");
                            cache_fill_triangulation(board, z, layer, &fill, memo);
                        } else {
                            sender.lock().expect("no fill panics").send((z, layer, fill.clone())).expect("the triangulation worker runs until the jobs finish");
                        }
                    }
                    let _ = live.slots[i].set(fill);
                    if let Some(progress) = rules.progress {
                        progress.advance_progress();
                    }
                }
            };
            dag::run_dag(&successors, &in_degree, &seeds, &work);
        }
        drop(sender);
    });
    if cancelled(rules) {
        return None;
    }
    state.rule_memo = std::mem::take(&mut worker.expr.memo);
    let mut results = Vec::new();
    for ((key, slot), item_caches) in order.iter().zip(live.slots).zip(caches) {
        let fill = Arc::try_unwrap(slot.into_inner().unwrap_or_default()).unwrap_or_else(|arc| (*arc).clone_drop_triangulation());
        state.fills.insert(*key, fill);
        results.push((*key, item_caches.into_inner().expect("no fill panics")));
    }
    Some(results)
}

pub fn fill(board: &mut Board, rules: &FillRules, zones: &[u32]) -> FillReport {
    validate_rules(board, rules).map_or_else(|error| FillReport::refusing(&error), |()| fill_with_connectivity(board, rules, zones, None))
}

fn fill_with_connectivity(board: &mut Board, rules: &FillRules, zones: &[u32], connectivity: Option<ConnectivityData>) -> FillReport {
    let mut refused = Vec::new();
    let refill_converged = fill_traced(board, rules, zones, connectivity, &mut refused);
    op_trace::report("zone fill");
    if op_trace::enabled() {
        match rules.memo {
            Some(memo) => {
                let ((hits, misses), (entries, bytes)) = (memo.stats(), memo.size());
                eprintln!("TRACE fill memo: on, {hits} hits, {misses} misses, {entries} entries, {bytes} bytes");
            }
            None => eprintln!("TRACE fill memo: off"),
        }
    }
    FillReport::done(refill_converged, refused)
}

fn fill_traced(board: &mut Board, rules: &FillRules, zones: &[u32], connectivity: Option<ConnectivityData>, refused: &mut Vec<Kiid>) -> bool {
    let mut stages = Stages::new();
    stages.next("connectivity_build");
    let mut connectivity = connectivity.unwrap_or_else(|| ConnectivityData::build(board));
    let board_cu = Lset::all_cu_mask(board.copper_layer_count);
    stages.next("conditional_flashing");
    flashing::set_conditional_flashing(board, board_cu, rules.design.max_error);
    stages.next("setup");

    let mut to_fill: Vec<FillKey> = Vec::new();
    let mut islands_map: BTreeMap<u32, BTreeMap<PcbLayerId, IsolatedIslands>> = BTreeMap::new();
    let mut state = FillState { prototype_zone_fill: rules.prototype_zone_fill, ..FillState::default() };
    let mut as_before = Vec::new();
    let (kept, zones): (Vec<u32>, Vec<u32>) = zones.iter().partition(|&&z| unread_reason(board, board.zone(z)).is_some());
    refused.extend(kept.iter().map(|&z| board.zone(z)).filter(|zone| !zone.is_rule_area).map(|zone| zone.uuid));
    let zones = zones.as_slice();
    for &z in zones {
        let zone = &mut board.zones[z as usize];
        if zone.is_rule_area || zone.total_vertices() <= 2 {
            continue;
        }
        if hatch::may_be_refused(zone) {
            as_before.push((z as usize, zone.clone()));
        }
        for layer in zone.layers.seq() {
            to_fill.push((z as usize, layer));
            if zone.fill_mode != ZoneFillMode::CopperThieving {
                islands_map.entry(z).or_default().insert(layer, IsolatedIslands::default());
            }
            if zone.fill_mode == ZoneFillMode::HatchPattern {
                board.design.zone_layer_properties.entry(layer).or_default();
            }
        }
        zone.un_fill();
    }

    if let Some(progress) = rules.progress {
        progress.report("Building zone fills…");
        progress.set_max_progress(zones.len() as i32);
        progress.keep_refreshing();
    }

    stages.next("rule_parts");
    let parts = {
        let expr = expr_board(board, rules, &connectivity);
        let engine = DrcEngine::with_rules_text(&expr, rules.rules_text, rules.rules_name).0;
        state.worst_clearance = max_clearance_value(&engine, &expr);
        state.biggest_clearance = biggest_clearance_value(&engine, &expr);
        let (valid, outline) = board_polygon_outlines(board, true);
        state.board_outline_valid = valid;
        state.board_outline = outline;
        RuleParts { courtyards: expr.courtyards, component_classes: expr.component_classes }
    };
    stages.next("first_pass");
    let Some(first) = first_pass(board, rules, &connectivity, &parts, &mut state, &to_fill) else {
        return true;
    };
    for (key, caches) in first {
        if let Some(fill) = caches.pre_knockout_fill {
            state.pre_knockout_fill.insert(key, fill);
        }
        if let Some(apron) = caches.same_net_apron {
            state.same_net_apron.insert(key, apron);
        }
        if let Some(solid) = caches.pre_hatch_solid_fill {
            state.pre_hatch_solid_fill.insert(key, solid);
        }
    }
    stages.next("publish");
    publish_fills(board, &state, &to_fill);
    if cancelled(rules) {
        return true;
    }
    if let Some(progress) = rules.progress {
        progress.advance_phase("Removing isolated copper islands...");
        progress.keep_refreshing();
    }

    stages.next("island_refresh");
    refresh_zones_in_connectivity(&mut connectivity, board, islands_map.keys().copied());
    stages.next("island_map");
    connectivity.fill_isolated_islands_map(board, &mut islands_map);
    stages.next("remove_islands");
    if cancelled(rules) {
        return true;
    }
    for &z in zones {
        let zone = &mut board.zones[z as usize];
        if !zone.is_rule_area {
            zone.is_filled = true;
        }
    }

    let mut removed_island_layers: BTreeSet<FillKey> = BTreeSet::new();
    let mut initially_fully_isolated: BTreeSet<FillKey> = BTreeSet::new();
    for (&z, zone_islands) in &islands_map {
        let z = z as usize;
        let mut all_layers_fully_isolated = true;
        for (&layer, layer_islands) in zone_islands {
            if layer_islands.isolated_outlines.len() == state.fills[&(z, layer)].outline_count() as usize {
                initially_fully_isolated.insert((z, layer));
            } else {
                all_layers_fully_isolated = false;
            }
        }
        if all_layers_fully_isolated {
            continue;
        }
        for (&layer, layer_islands) in zone_islands {
            if layer_islands.isolated_outlines.is_empty() {
                continue;
            }
            let poly = state.fills.get_mut(&(z, layer)).expect("every fill item has a fill");
            if remove_islands(&mut board.zones[z], layer, poly, &layer_islands.isolated_outlines) {
                removed_island_layers.insert((z, layer));
            }
            if cancelled(rules) {
                return true;
            }
        }
    }

    stages.next("refill");
    let mut refill = Refill { board, rules, parts: &parts, connectivity: &mut connectivity, zones, state: &mut state };
    let refill_converged = refill.run(&removed_island_layers, &initially_fully_isolated);
    if cancelled(rules) {
        return refill_converged;
    }
    if let Some(progress) = rules.progress {
        progress.advance_phase(&progress.message());
        progress.keep_refreshing();
    }

    stages.next("outside_board");
    flashing::remove_islands_outside_board(board, zones, &mut state, rules.memo);
    stages.next("publish_final");
    publish_fills(board, &state, &to_fill);
    let not_filled = std::mem::take(&mut state.refused).into_inner().unwrap_or_else(std::sync::PoisonError::into_inner);
    for (z, zone) in as_before {
        if not_filled.contains(&z) {
            refused.push(zone.uuid);
            board.zones[z] = zone;
        }
    }
    stages.next("reevaluate_flashing");
    flashing::reevaluate_flashing(board, board_cu, rules.memo);
    refill_converged
}

fn cancelled(rules: &FillRules) -> bool {
    rules.progress.is_some_and(|progress| progress.is_cancelled())
}

fn remove_islands(zone: &mut Zone, layer: PcbLayerId, poly: &mut ShapePolySet, isolated: &[i32]) -> bool {
    let mut islands = isolated.to_vec();
    stl_sort::sort_by(&mut islands, |a, b| a > b);
    let mut removed = false;
    for idx in islands {
        let delete = match zone.island_removal_mode {
            IslandRemovalMode::Always => true,
            IslandRemovalMode::Area => poly.coutline(idx).area(true) < zone.min_island_area as f64,
            IslandRemovalMode::Never => false,
        };
        if delete {
            poly.delete_polygon_and_triangulation_data(idx, false);
            removed = true;
        } else {
            zone.fills.entry(layer).or_default().islands.insert(idx as usize);
        }
    }
    poly.update_triangulation_data_hash();
    removed
}

struct Refilled {
    fill: ShapePolySet,
    cache: Option<(u128, ShapePolySet)>,
}

struct Refill<'r> {
    board: &'r mut Board,
    rules: &'r FillRules<'r>,
    parts: &'r RuleParts,
    connectivity: &'r mut ConnectivityData,
    zones: &'r [u32],
    state: &'r mut FillState,
}

impl Refill<'_> {
    fn run(&mut self, removed_island_layers: &BTreeSet<FillKey>, initially_fully_isolated: &BTreeSet<FillKey>) -> bool {
        if !self.rules.iterative_refill {
            return true;
        }
        let seeds = self.same_net_overlap_seeds();
        if removed_island_layers.is_empty() && seeds.is_empty() {
            return true;
        }
        let mut changed: BTreeSet<FillKey> = removed_island_layers.clone();
        changed.extend(seeds);
        let mut progress_reported = false;
        for iteration in 0..MAX_REFILL_ITERATIONS {
            let to_refill = self.candidates(&changed);
            if to_refill.is_empty() {
                break;
            }
            if let Some(progress) = self.rules.progress {
                if !progress_reported {
                    progress.advance_phase("Refilling overlapping zones...");
                    progress.keep_refreshing();
                    progress_reported = true;
                }
                if progress.is_cancelled() {
                    return true;
                }
            }
            let _scope = op_trace::scope(&format!("refill_wave{iteration}"));
            let before: Vec<u128> = to_refill.iter().map(|&(z, layer)| hash_of(&self.state.fills[&(z, layer)])).collect();
            self.refill_wave(&to_refill);
            if cancelled(self.rules) {
                return true;
            }
            self.remove_refill_islands(&to_refill, initially_fully_isolated);
            if cancelled(self.rules) {
                return true;
            }
            changed = to_refill
                .iter()
                .zip(before)
                .filter(|&(&(z, layer), old)| hash_of(&self.state.fills[&(z, layer)]) != old)
                .map(|(&key, _)| key)
                .collect();
            if changed.is_empty() {
                break;
            }
            if iteration + 1 >= MAX_REFILL_ITERATIONS {
                return false;
            }
        }
        true
    }

    fn same_net_overlap_seeds(&self) -> BTreeSet<FillKey> {
        let board = &*self.board;
        let board_cu = Lset::all_cu_mask(board.copper_layer_count);
        let infos = zone_infos(board);
        let mut by_net: BTreeMap<i32, Vec<usize>> = BTreeMap::new();
        for (i, info) in infos.iter().enumerate() {
            if !info.zone.is_rule_area && info.zone.teardrop_type == super::zone::TeardropType::None {
                by_net.entry(info.zone.net).or_default().push(i);
            }
        }
        let mut seeds = BTreeSet::new();
        for &z in self.zones {
            let z = z as usize;
            let lower = &infos[z];
            if lower.zone.is_rule_area || lower.zone.teardrop_type != super::zone::TeardropType::None {
                continue;
            }
            let Some(candidates) = by_net.get(&lower.zone.net) else { continue };
            let lower_layers = lower.zone.layers.and(board_cu);
            for &h in candidates {
                let higher = &infos[h];
                if h == z || higher.zone.priority <= lower.zone.priority || !lower.bbox.intersects(&higher.bbox) {
                    continue;
                }
                for layer in lower_layers.and(higher.zone.layers).seq() {
                    seeds.insert((z, layer));
                }
            }
        }
        seeds
    }

    fn candidates(&mut self, changed: &BTreeSet<FillKey>) -> Vec<FillKey> {
        let zones = zone_infos(self.board);
        let mut list = Vec::new();
        let mut seen = BTreeSet::new();
        for &(changed_zone, changed_layer) in changed {
            let changed_info = &zones[changed_zone];
            let mut bbox = changed_info.bbox;
            bbox.inflate_by(self.state.worst_clearance);
            for &z in self.zones {
                let z = z as usize;
                let info = &zones[z];
                if info.zone.is_rule_area || !info.zone.layers.contains(changed_layer) {
                    continue;
                }
                let same_net = changed_info.zone.net == info.zone.net;
                if z != changed_zone && !higher_priority(changed_info.zone, info.zone) && !same_net {
                    continue;
                }
                if z != changed_zone && !same_net {
                    if !zone_knockout_may_interact(&zones, self.state, self.rules.design, z, changed_zone) {
                        continue;
                    }
                } else if !info.bbox.intersects(&bbox) {
                    continue;
                }
                if seen.insert((z, changed_layer)) {
                    list.push((z, changed_layer));
                }
            }
        }
        list
    }

    fn refill_wave(&mut self, items: &[FillKey]) {
        let board_cu = Lset::all_cu_mask(self.board.copper_layer_count);
        let mut snapshot_layers = Lset::EMPTY;
        for &(_, layer) in items {
            snapshot_layers.set(layer);
        }
        let rule_memo = std::mem::take(&mut self.state.rule_memo);
        let connectivity: &ConnectivityData = self.connectivity;
        let board: &Board = self.board;
        let state: &FillState = self.state;
        let zones = zone_infos(board);
        let mut snapshot: HashMap<FillKey, Cow<'_, ShapePolySet>> = HashMap::new();
        for (i, info) in zones.iter().enumerate() {
            if info.zone.is_rule_area {
                continue;
            }
            for layer in info.zone.layers.and(board_cu).and(snapshot_layers).seq() {
                if let Some(fill) = live_fill(&zones, state, None, i, layer) {
                    if fill.outline_count() > 0 {
                        snapshot.insert((i, layer), fill);
                    }
                }
            }
        }
        let iterative = self.rules.iterative_refill;
        let mut worker = Worker::new(board, self.rules, connectivity, self.parts);
        worker.expr.memo = rule_memo;
        let context = op_trace::context();
        let refilled: Vec<Option<Refilled>> = items
            .par_iter()
            .map(|&(z, layer)| {
                let _adopted = op_trace::adopt(&context);
                let _scope = op_trace::scope(&format!("refill z{z} {}", layer.name()));
                let filler = Filler::new(&worker, &zones, None, state, None, iterative);
                let refilled = filler.refill_zone_from_cache(z, layer, &snapshot);
                if let Some(refilled) = &refilled {
                    cache_fill_triangulation(board, z, layer, &refilled.fill, self.rules.memo);
                }
                refilled
            })
            .collect();
        drop(snapshot);
        let rule_memo = std::mem::take(&mut worker.expr.memo);
        drop(worker);
        drop(zones);
        self.state.rule_memo = rule_memo;
        for (&(z, layer), refilled) in items.iter().zip(refilled) {
            let Some(refilled) = refilled else { continue };
            if let Some(cached) = refilled.cache {
                self.state.refill_results.insert((z, layer), cached);
            }
            self.state.fills.insert((z, layer), refilled.fill);
        }
        publish_fills(self.board, self.state, items);
    }

    fn remove_refill_islands(&mut self, items: &[FillKey], initially_fully_isolated: &BTreeSet<FillKey>) {
        let mut map: BTreeMap<u32, BTreeMap<PcbLayerId, IsolatedIslands>> = BTreeMap::new();
        for &(z, layer) in items {
            map.entry(z as u32).or_default().insert(layer, IsolatedIslands::default());
        }
        refresh_zones_in_connectivity(self.connectivity, self.board, map.keys().copied());
        self.connectivity.fill_isolated_islands_map(self.board, &mut map);
        for (&z, zone_islands) in &map {
            let z = z as usize;
            for (&layer, layer_islands) in zone_islands {
                if layer_islands.isolated_outlines.is_empty() {
                    continue;
                }
                let poly = self.state.fills.get_mut(&(z, layer)).expect("every refill item has a fill");
                if initially_fully_isolated.contains(&(z, layer)) && layer_islands.isolated_outlines.len() == poly.outline_count() as usize {
                    continue;
                }
                remove_islands(&mut self.board.zones[z], layer, poly, &layer_islands.isolated_outlines);
            }
        }
        publish_fills(self.board, self.state, items);
    }
}
