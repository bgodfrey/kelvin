// Port of KiCad 10.0.8 pcbnew/drc/drc_interactive_courtyard_clearance.cpp (Init, Run and UpdateConflicts as one query: the conflicts of footprints that move by an offset).

use crate::core::ReadScope;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::geom::box2::Box2I;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::component_class::{combined_component_classes, ComponentClassSettings};
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::drc::engine::DrcEngine;
use crate::pcb::drc::geometry::Courtyard;
use crate::pcb::drc::interactive_courtyard_clearance::{courtyard_conflicts_of, worst_courtyard_clearance};
use crate::pcb::expr::item::ItemId;
use crate::pcb::expr::{ExprBoard, ExprState};
use crate::pcb::layer::{B_CRTYD, F_CRTYD};
use crate::pcb::net_settings::NetSettings;
use crate::pcb::zone::Zone;
use crate::project::project_file::ProjectFile;

use super::args::{ArgDef, ArgKind, Args};
use super::design::RulesText;
use super::pcb_item::move_footprint;
use super::queries::QueryDef;
use super::CommandError;
use super::Engine;

pub(super) const COURTYARD_CONFLICTS: QueryDef = QueryDef {
    name: "pcb.courtyard_conflicts",
    effects: &[],
    scope: ReadScope::Board,
    title: "Courtyard conflicts of moving footprints",
    description: "Lists the footprints and keepout areas whose courtyards collide with the courtyards, or the pad holes, of \
                  the given footprints after they move by an offset, as the move and drag tools show them while a footprint \
                  moves. Each conflict has the item, its kind (footprint or zone) and the outlines that the view shades: the \
                  courtyard outlines of a footprint and the outline of a zone, in the positions after the move. Nothing on \
                  the board changes.",
    args: &[
        ArgDef::new("items", ArgKind::Ids, "The footprints that move.").required(),
        ArgDef::new("offset", ArgKind::Point, "The movement of the footprints, in nanometres; left out, they stay."),
        ArgDef::new("highlight_moved", ArgKind::Bool, "Also list the moving footprints that are in conflict, as the move tool does and the router drag does not.")
            .default("true"),
    ],
    run: courtyard_conflicts,
};

pub(super) struct Cached {
    pub(super) revision: u64,
    used: Instant,
    rules_stamp: u64,
    board: Board,
    design: BoardDesignSettings,
    net_settings: NetSettings,
    connectivity: ConnectivityData,
    state: Option<ExprState>,
    pub(super) largest: i32,
    footprint_bboxes: Vec<Box2I>,
    displaced: Vec<usize>,
    shifted: Vec<(usize, V2)>,
    pub(super) last: Option<(Vec<Kiid>, V2, bool, Vec<Conflict>)>,
}

impl Cached {
    fn serves(&self, revision: u64, rules_stamp: u64) -> bool {
        self.revision == revision && self.rules_stamp == rules_stamp && self.state.is_some()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Conflict {
    pub item: Kiid,
    pub kind: &'static str,
    pub outlines: Vec<Vec<V2>>,
}

const IDLE: Duration = if cfg!(test) { Duration::from_millis(400) } else { Duration::from_secs(10) };
const TICK: Duration = if cfg!(test) { Duration::from_millis(50) } else { Duration::from_secs(1) };

pub(super) struct Request {
    pub(super) revision: u64,
    pub(super) board: Arc<Board>,
    pub(super) file: Option<ProjectFile>,
    pub(super) rules: RulesText,
}

type Built = Box<dyn FnOnce() + Send>;

#[derive(Default)]
pub(super) struct Warming {
    request: Mutex<Option<Request>>,
    wake: Condvar,
    running: AtomicBool,
    waiting: Mutex<Vec<Built>>,
}

#[derive(Default)]
pub(super) struct CourtyardCache(pub(super) Mutex<Option<Cached>>, Warming);

impl CourtyardCache {
    pub(super) fn current(&self, revision: u64) -> bool {
        let Ok(mut slot) = self.0.try_lock() else { return true };
        match slot.as_mut() {
            Some(cached) if cached.revision == revision && cached.state.is_some() => {
                cached.used = Instant::now();
                true
            }
            _ => false,
        }
    }

    pub(super) fn recently_used(&self) -> bool {
        self.0.try_lock().is_ok_and(|slot| slot.as_ref().is_some_and(|cached| cached.used.elapsed() < IDLE))
    }
}

pub(super) fn warm_and_tell(cache: &Arc<CourtyardCache>, request: Request, built: Built) {
    cache.1.waiting.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push(built);
    warm(cache, request);
}

pub(super) fn warm(cache: &Arc<CourtyardCache>, request: Request) {
    let mut pending = cache.1.request.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    *pending = Some(request);
    cache.1.wake.notify_one();
    if cache.1.running.swap(true, Ordering::AcqRel) {
        return;
    }
    let worker = cache.clone();
    let started = std::thread::Builder::new().name("kelvin-courtyards".into()).spawn(move || keep_warm(&worker));
    if started.is_err() {
        cache.1.running.store(false, Ordering::Release);
    }
}

fn keep_warm(cache: &CourtyardCache) {
    loop {
        let request = {
            let mut pending = cache.1.request.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if pending.is_none() {
                pending = cache.1.wake.wait_timeout(pending, TICK).unwrap_or_else(|poisoned| poisoned.into_inner()).0;
            }
            match pending.take() {
                Some(request) => request,
                None => {
                    let Ok(mut slot) = cache.0.try_lock() else { continue };
                    if slot.as_ref().is_none_or(|cached| cached.used.elapsed() >= IDLE) {
                        *slot = None;
                        cache.1.running.store(false, Ordering::Release);
                        return;
                    }
                    continue;
                }
            }
        };
        let mut slot = cache.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let stamp = request.rules.stamp();
        match slot.as_mut() {
            Some(cached) if cached.serves(request.revision, stamp) => cached.used = Instant::now(),
            _ => *slot = Some(fresh(request.revision, &request.board, request.file.as_ref(), &request.rules)),
        }
        drop(slot);
        let waiting = std::mem::take(&mut *cache.1.waiting.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
        waiting.into_iter().for_each(|built| built());
    }
}

impl std::fmt::Debug for CourtyardCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CourtyardCache")
    }
}

fn fresh(revision: u64, source: &Board, file: Option<&ProjectFile>, rules: &RulesText) -> Cached {
    let zones: Vec<crate::pcb::shared::Shared<Zone>> = source.zones.iter().map(|zone| Zone { fills: Default::default(), ..(**zone).clone() }.into()).collect();
    let board = Board { tracks: Default::default(), zones, markers: Vec::new(), zone_triangulations: Default::default(), ..source.clone() };
    let design = BoardDesignSettings::load(file, &board);
    let net_settings = NetSettings::load(file, &board.legacy);
    let connectivity = ConnectivityData::default();
    let courtyards = board.footprints.iter().map(|footprint| std::sync::Arc::new(Courtyard::build(footprint, design.max_error))).collect();
    let mut expr = ExprBoard::with_courtyards(&board, &design, &net_settings, &connectivity, courtyards);
    let classes = combined_component_classes(&expr, &ComponentClassSettings::load(file));
    expr.set_component_classes(classes);
    let (drc, _) = DrcEngine::with_rules_text(&expr, rules.text.as_deref(), &rules.name);
    let largest = worst_courtyard_clearance(&drc);
    let footprint_bboxes = (0..board.footprints.len()).map(|index| expr.bounding_box(ItemId::Footprint(index as u32))).collect();
    let state = Some(expr.into_state());
    let mut board = board;
    for footprint in &mut board.footprints {
        footprint.drawings = Vec::new();
    }
    Cached {
        revision,
        used: Instant::now(),
        rules_stamp: rules.stamp(),
        board,
        design,
        net_settings,
        connectivity,
        state,
        largest,
        footprint_bboxes,
        displaced: Vec::new(),
        shifted: Vec::new(),
        last: None,
    }
}

fn courtyard_conflicts(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let offset = args.opt_v2("offset").unwrap_or(V2::ZERO);
    let conflicts = moving_conflicts(engine, args.ids("items"), offset, args.bool("highlight_moved")).map_err(|id| CommandError::argument("items", format!("{id} is not a footprint of the board")))?;
    let conflicts: Vec<Value> = conflicts.into_iter().map(|conflict| json!({ "item": conflict.item.to_string(), "kind": conflict.kind, "outlines": conflict.outlines.iter().map(|outline| points(outline)).collect::<Vec<_>>() })).collect();
    Ok(json!({ "conflicts": conflicts }))
}

fn translatable(footprint: &crate::pcb::footprint::Footprint) -> bool {
    !footprint.drawings.iter().any(|drawing| matches!(drawing, crate::pcb::item::Drawing::Dimension(_)))
}

fn indices(source: &Board, items: &[Kiid]) -> Result<Vec<usize>, Kiid> {
    items.iter().map(|&id| source.footprints.iter().position(|footprint| footprint.uuid == id).ok_or(id)).collect()
}

pub(super) fn moving_conflicts(engine: &Engine, items: &[Kiid], offset: V2, highlight_moved: bool) -> Result<Vec<Conflict>, Kiid> {
    let source = engine.design().pcb();
    let moving = indices(source, items)?;
    let rules = engine.design().rules_source().to_owned();
    let mut guard = engine.courtyard_cache.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let stamp = rules.stamp();
    if !guard.as_ref().is_some_and(|cached| cached.serves(engine.revision(), stamp)) {
        *guard = Some(fresh(engine.revision(), source, engine.project.as_ref().map(|project| &project.file), &rules));
    }
    let cached = guard.as_mut().expect("the cache was just filled");
    Ok(answer(cached, source, moving, items, offset, highlight_moved))
}

pub(super) fn moving_conflicts_if_built(engine: &Engine, items: &[Kiid], offset: V2, highlight_moved: bool) -> Option<Result<Vec<Conflict>, Kiid>> {
    let source = engine.design().pcb();
    let moving = match indices(source, items) {
        Ok(moving) => moving,
        Err(id) => return Some(Err(id)),
    };
    let stamp = engine.design().rules_source().stamp();
    let mut guard = engine.courtyard_cache.0.try_lock().ok()?;
    let cached = guard.as_mut().filter(|cached| cached.serves(engine.revision(), stamp))?;
    Some(Ok(answer(cached, source, moving, items, offset, highlight_moved)))
}

fn answer(cached: &mut Cached, source: &Board, moving: Vec<usize>, items: &[Kiid], offset: V2, highlight_moved: bool) -> Vec<Conflict> {
    cached.used = Instant::now();
    if let Some((ids, at, highlight, conflicts)) = &cached.last
        && (ids.as_slice(), *at, *highlight) == (items, offset, highlight_moved)
    {
        return conflicts.clone();
    }
    let touched: Vec<usize> = cached.displaced.iter().chain(&moving).copied().collect();
    let distinct = moving.iter().enumerate().all(|(at, index)| !moving[..at].contains(index));
    let shifted_by = |index: usize| cached.shifted.iter().find(|(shifted, _)| *shifted == index).map(|&(_, by)| by);
    let kept: Vec<Option<V2>> = moving.iter().map(|&index| shifted_by(index).filter(|_| distinct && translatable(&source.footprints[index]))).collect();
    for &index in &touched {
        if !moving.iter().zip(&kept).any(|(&kept_index, by)| kept_index == index && by.is_some()) {
            cached.board.footprints[index] = source.footprints[index].clone();
        }
    }
    for (&index, by) in moving.iter().zip(&kept) {
        move_footprint(&mut cached.board.footprints[index], offset - by.unwrap_or(V2::ZERO));
    }
    let state = cached.state.take().expect("the cache holds the rule state");
    let mut expr = ExprBoard::with_state(&cached.board, &cached.design, &cached.net_settings, &cached.connectivity, state);
    for &index in &touched {
        expr.footprint_changed(index, Courtyard::build(&cached.board.footprints[index], cached.design.max_error));
    }
    let mut footprint_bboxes = cached.footprint_bboxes.clone();
    for &index in &moving {
        footprint_bboxes[index] = expr.bounding_box(ItemId::Footprint(index as u32));
    }
    let found = courtyard_conflicts_of(&expr, &moving, cached.largest, &footprint_bboxes);
    let mut conflicts = Vec::new();
    for item in found {
        match item {
            ItemId::Footprint(index) if highlight_moved || !moving.contains(&(index as usize)) => {
                let outlines: Vec<Vec<V2>> = [F_CRTYD, B_CRTYD]
                    .into_iter()
                    .flat_map(|layer| {
                        let courtyard = expr.courtyard(index as usize, layer);
                        (0..courtyard.outline_count()).map(|outline| courtyard.coutline(outline).cpoints().to_vec()).collect::<Vec<_>>()
                    })
                    .collect();
                conflicts.push(Conflict { item: cached.board.footprints[index as usize].uuid, kind: "footprint", outlines });
            }
            ItemId::Zone(index) => {
                let outline = expr.zone_outline(item);
                let outlines = if outline.outline_count() > 0 { vec![outline.coutline(0).cpoints().to_vec()] } else { Vec::new() };
                conflicts.push(Conflict { item: cached.board.zones[index as usize].uuid, kind: "zone", outlines });
            }
            _ => {}
        }
    }
    cached.state = Some(expr.into_state());
    cached.shifted = if distinct { moving.iter().map(|&index| (index, offset)).collect() } else { Vec::new() };
    cached.displaced = moving;
    cached.last = Some((items.to_vec(), offset, highlight_moved, conflicts.clone()));
    conflicts
}

fn points(chain: &[V2]) -> Vec<[i32; 2]> {
    chain.iter().map(|point| [point.x, point.y]).collect()
}
