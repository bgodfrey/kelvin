pub(super) mod high_voltage;
pub(super) mod window;

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use serde::Serialize;

use crate::kiid::Kiid;
use crate::libeval::drc_rule::{ConstraintOption, DrcConstraintType, Severity};
use crate::libeval::units::EdaUnits;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::Item;
use crate::pcb::pad::PadAttrib;
use crate::router::pns_kicad_iface::BoardChange;
use crate::pcb::board_bbox::zone_bbox;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::drc::cache::RunCaches;
use crate::pcb::drc::code::DrcCode;
use crate::pcb::drc::dp_suffix::match_dp_suffix;
use crate::pcb::drc::job::DrcBoard;
use crate::pcb::drc::matched_length::matched_rules;
use crate::pcb::drc::provider::{for_each_geometry_item, RunOptions};
use crate::pcb::drc::report::{MarkerLayer, MeasuredBound, Violation};
use crate::pcb::drc::run::run_tests;
use crate::pcb::item::{PCB_ARC_T, PCB_PAD_T, PCB_TRACE_T, PCB_VIA_T};
use crate::pcb::item_bbox::track_bbox;
use crate::pcb::layer::Lset;
use crate::pcb::shared::Shared;
use crate::pcb::text_vars;
use crate::pcb::track::BoardTrack;
use crate::pcb::zone::{TeardropType, Zone};
use crate::pcb::zone_fill::fill_board_zones_subset_with_progress;
use crate::project::project_file::ProjectFile;

use super::pcb_route_check::Joins;
use super::design::RulesText;
use super::job::{Job, Stop};
use super::pcb_route::RouterInputs;
use super::pcb_route_auto::{Entry, Plan};
use super::pcb_route_limits::{apart, apply_to_board, written};

const PAIRED: [DrcCode; 2] = [DrcCode::DiffPairGapOutOfRange, DrcCode::DiffPairUncoupledLengthTooLong];
pub(super) const PLACEMENT: [DrcCode; 9] = [
    DrcCode::AllowedItems,
    DrcCode::Clearance,
    DrcCode::DrilledHolesColocated,
    DrcCode::DrilledHolesTooClose,
    DrcCode::EdgeClearance,
    DrcCode::HoleClearance,
    DrcCode::ShortingItems,
    DrcCode::SoldermaskBridge,
    DrcCode::TracksCrossing,
];
pub(super) const SIZES: [DrcCode; 5] = [DrcCode::TrackWidth, DrcCode::ViaDiameter, DrcCode::DrillOutOfRange, DrcCode::AnnularWidth, DrcCode::TrackSegmentLength];
const VIA_SIZES: [DrcCode; 3] = [DrcCode::ViaDiameter, DrcCode::DrillOutOfRange, DrcCode::AnnularWidth];
const MEASURED: [DrcCode; 3] = [DrcCode::LengthOutOfRange, DrcCode::SkewOutOfRange, DrcCode::ViaCountOutOfRange];
const FILL_REACH: i32 = 5_000_000;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Remedy {
    Elsewhere,
    AroundPour(i32),
    ChangeSide,
    NoVias,
    Refuse,
    Discarded,
}

pub(super) struct Breach {
    pub(super) reason: String,
    pub(super) items: Vec<Kiid>,
    pub(super) remedy: Remedy,
}

impl Breach {
    fn of(violation: Violation, remedy: Remedy) -> Breach {
        let what = if violation.message.is_empty() { violation.code.title() } else { violation.message.as_str() };
        Breach { reason: format!("the route would break a design rule: {what}"), remedy, items: violation.items }
    }
}

pub(super) fn violations(file: &Path, project: Option<&ProjectFile>, rules: Option<&RulesText>, mut board: Board, codes: Option<&[DrcCode]>, filled: &[u32], job: &Job) -> Vec<Violation> {
    text_vars::set_project(&mut board, file);
    board.synchronize_properties();
    if codes.is_none_or(|codes| codes.contains(&DrcCode::LengthOutOfRange) || codes.contains(&DrcCode::SkewOutOfRange)) {
        crate::pcb::sort::stable_sort_by_less(&mut board.tracks, &|a, b| crate::pcb::track::cmp_tracks(&a, &b));
    }
    let mut drc = DrcBoard::new(file, board, project.cloned());
    if codes.is_none_or(|codes| codes.contains(&DrcCode::StarvedThermal)) {
        drc.finish_connectivity();
    }
    let fills_are_stale = drc.board.zones.iter().enumerate().map(|(index, zone)| !zone.is_rule_area && !filled.contains(&(index as u32))).collect();
    run_violations(drc, rules, codes, fills_are_stale, None, job)
}

fn run_violations(mut drc: DrcBoard, rules: Option<&RulesText>, codes: Option<&[DrcCode]>, hidden: Vec<bool>, caches: Option<Arc<RunCaches>>, job: &Job) -> Vec<Violation> {
    for &code in DrcCode::all() {
        if codes.is_some_and(|codes| !codes.contains(&code)) {
            drc.design.set_severity(code, Severity::Ignore);
        }
    }
    let mut expr = drc.expr_board();
    expr.hide_zones(hidden);
    let mut checker = match rules {
        Some(rules) => drc.engine_with_rules(&expr, rules.text.as_deref(), &rules.name),
        None => drc.engine(&expr),
    };
    if let Some(caches) = caches {
        checker.share_run_caches(caches);
    }
    checker.report_every_error();
    checker.skip_ignored_providers();
    let options = RunOptions { units: EdaUnits::Mm, report_all_track_errors: true, test_footprints: false };
    let reporter = job.reporter_until(Stop::Finish);
    let mut found = run_tests(&checker, &expr, &drc.state, options, Some(&reporter));
    if job.stop() != Stop::Run {
        return Vec::new();
    }
    let board_marker = drc.state.board_uuid;
    for violation in &mut found {
        violation.items.retain(|&item| item != board_marker);
    }
    found.into_iter().filter(|violation| codes.is_none_or(|codes| codes.contains(&violation.code))).collect()
}

pub(super) fn new_items(log: &[Entry]) -> HashSet<Kiid> {
    log.iter().flat_map(|entry| &entry.changes).filter_map(written).map(BoardTrack::uuid).collect()
}

pub(super) fn board_with(base_board: &Board, log: &[Entry]) -> Board {
    let mut board = base_board.clone();
    for entry in log {
        apply_to_board(&mut board, &entry.changes);
    }
    board
}

fn names(entry: &Entry, items: &[Kiid]) -> bool {
    entry.changes.iter().filter_map(written).any(|item| items.contains(&item.uuid()))
}

fn cut_remedy(plan: &Plan, board: &Board, entry: &Entry, net: i32) -> Remedy {
    let [index] = entry.of.as_slice() else { return Remedy::Elsewhere };
    let layers = &plan.layers_for[*index];
    if !plan.field || !plan.plane_cost || layers.source != layers.target {
        return Remedy::Elsewhere;
    }
    if let [side] = layers.source.as_slice() {
        if entry.changes.iter().filter_map(written).all(|item| matches!(item, BoardTrack::Track(t) if t.layer == *side && t.net != net)) {
            return Remedy::AroundPour(net);
        }
    }
    let connection = &plan.connections[*index];
    if layers.vias && layers.source.len() == 2 && connection.net != net
        && [connection.source, connection.target].into_iter().all(|end| matches!(board.item(end), Item::Pad(pad) if pad.attribute == PadAttrib::Pth))
        && entry.changes.iter().all(|change| matches!(change, BoardChange::Add { item, .. } if item.net() == connection.net))
    {
        if let Some(via) = entry.changes.iter().filter_map(written).find_map(|item| match item {
            BoardTrack::Via(v) => Some(v.pos),
            _ => None,
        }) {
            let reach = apart(connection.from, connection.to) / 3.0;
            if apart(via, connection.from).min(apart(via, connection.to)) <= reach {
                return Remedy::Elsewhere;
            }
        }
        return Remedy::ChangeSide;
    }
    Remedy::Elsewhere
}

fn first_prefix(len: usize, mut broken: impl FnMut(usize) -> bool) -> usize {
    let (mut whole, mut first) = (0, len);
    while first - whole > 1 {
        let middle = (whole + first) / 2;
        if broken(middle) {
            first = middle;
        } else {
            whole = middle;
        }
    }
    first
}

fn missing_connections(file: &Path, mut board: Board, zones: &[u32], project: Option<&ProjectFile>, rules: Option<&RulesText>, job: &Job) -> (BTreeMap<i32, usize>, Board) {
    let (text, name) = rules.map_or((None, ""), |rules| (rules.text.as_deref(), rules.name.as_str()));
    fill_board_zones_subset_with_progress(&mut board, file, project, zones, &job.reporter_until(Stop::Finish), text, name);
    let mut missing = BTreeMap::new();
    if job.stop() != Stop::Run {
        return (missing, board);
    }
    for edge in ConnectivityData::build(&mut board).unconnected_edges() {
        *missing.entry(edge.net).or_insert(0) += 1;
    }
    (missing, board)
}

type Identity = (DrcCode, Vec<Kiid>);

fn identity(violation: &Violation) -> Identity {
    let mut items = violation.items.clone();
    items.sort_unstable();
    (violation.code, items)
}

fn rule_name(violation: &Violation) -> Option<&str> {
    violation.rule.as_ref().map(|rule| rule.name.as_str())
}

struct After<'a> {
    log: &'a [Entry],
    board: Board,
    net_of: BTreeMap<Kiid, i32>,
    open: BTreeSet<i32>,
    routed: BTreeMap<i32, usize>,
    moved: BTreeMap<i32, usize>,
}

impl<'a> After<'a> {
    fn of(plan: &Plan, mut board: Board, log: &'a [Entry]) -> After<'a> {
        let mut routed: BTreeMap<i32, usize> = BTreeMap::new();
        let mut moved: BTreeMap<i32, usize> = BTreeMap::new();
        for (slot, entry) in log.iter().enumerate() {
            let own: BTreeSet<i32> = entry.of.iter().map(|&index| plan.connections[index].net).collect();
            for &net in &own {
                routed.entry(net).or_insert(slot);
            }
            for net in entry.changes.iter().filter_map(written).map(BoardTrack::net).filter(|net| !own.contains(net)) {
                moved.entry(net).or_insert(slot);
            }
        }
        let pads = board.footprints.iter().flat_map(|footprint| footprint.pads.iter()).map(|pad| (pad.uuid, pad.net));
        let net_of: BTreeMap<Kiid, i32> = board.tracks.iter().map(|track| (track.uuid(), track.net())).chain(pads).collect();
        let open = ConnectivityData::build(&mut board).unconnected_edges().iter().map(|edge| edge.net).collect();
        After { log, board, net_of, open, routed, moved }
    }

    fn nets(&self, violation: &Violation) -> BTreeSet<i32> {
        violation.items.iter().filter_map(|id| self.net_of.get(id)).copied().collect()
    }

    fn slot_of(&self, net: i32) -> Option<usize> {
        self.routed.get(&net).or_else(|| self.moved.get(&net)).copied()
    }

    fn outside_lengths(&self, before: &[Violation], found: &[Violation]) -> Vec<(usize, Breach)> {
        let had: BTreeSet<Identity> = before.iter().map(identity).collect();
        let mut refused = Vec::new();
        for violation in found.iter().filter(|violation| violation.code == DrcCode::LengthOutOfRange) {
            for net in self.nets(violation) {
                let Some(at) = self.slot_of(net) else { continue };
                if !self.routed.contains_key(&net) && had.contains(&identity(violation)) {
                    continue;
                }
                if !self.open.contains(&net) || violation.measured_bound == Some(MeasuredBound::Max) {
                    let reason = format!("the length rule cannot be met: {}", violation.message);
                    refused.push((at, Breach { reason, items: violation.items.clone(), remedy: Remedy::Refuse }));
                }
            }
        }
        refused
    }

    fn added(&self, file: &Path, project: Option<&ProjectFile>, rules: Option<&RulesText>, before: &[Violation], found: &[Violation]) -> Vec<(usize, Breach)> {
        let had: BTreeSet<Identity> = before.iter().map(identity).collect();
        let flagged: BTreeSet<(DrcCode, Option<&str>, i32)> = before.iter().flat_map(|violation| self.nets(violation).into_iter().map(move |net| (violation.code, rule_name(violation), net))).collect();
        let mut refused = Vec::new();
        for violation in found.iter().filter(|violation| violation.code != DrcCode::LengthOutOfRange && (MEASURED.contains(&violation.code) || PAIRED.contains(&violation.code))) {
            if had.contains(&identity(violation)) {
                continue;
            }
            let named = self.nets(violation);
            let few = violation.measured_bound == Some(MeasuredBound::Min);
            let still_unfinished = named.iter().all(|&net| self.open.contains(&net) && flagged.contains(&(violation.code, rule_name(violation), net)));
            if still_unfinished && violation.measured_bound != Some(MeasuredBound::Max) {
                continue;
            }
            let targets = match violation.code {
                DrcCode::SkewOutOfRange => self.in_skew_rule(file, project, rules, rule_name(violation), &named),
                _ => named,
            };
            for net in targets {
                let Some(first) = self.slot_of(net) else { continue };
                if violation.code == DrcCode::ViaCountOutOfRange && few && self.open.contains(&net) {
                    continue;
                }
                let (at, remedy) = if violation.code == DrcCode::ViaCountOutOfRange && !few { (self.last_via(net).unwrap_or(first), Remedy::NoVias) } else { (first, Remedy::Refuse) };
                let reason = format!("the route would break a design rule: {}", violation.message);
                refused.push((at, Breach { reason, items: violation.items.clone(), remedy }));
            }
        }
        refused
    }

    fn last_via(&self, net: i32) -> Option<usize> {
        self.log.iter().rposition(|entry| entry.changes.iter().filter_map(written).any(|item| matches!(item, BoardTrack::Via(via) if via.net == net)))
    }

    fn in_skew_rule(&self, file: &Path, project: Option<&ProjectFile>, rules: Option<&RulesText>, rule: Option<&str>, named: &BTreeSet<i32>) -> BTreeSet<i32> {
        let mut board = self.board.clone();
        text_vars::set_project(&mut board, file);
        board.synchronize_properties();
        let drc = DrcBoard::new(file, board, project.cloned());
        let expr = drc.expr_board();
        let engine = match rules {
            Some(rules) => drc.engine_with_rules(&expr, rules.text.as_deref(), &rules.name),
            None => drc.engine(&expr),
        };
        expr.rebuild_from_to_cache();
        let within_pairs = engine.rules.iter().filter(|found| Some(found.name.as_str()) == rule).filter_map(|found| found.find_constraint(DrcConstraintType::Skew)).any(|skew| skew.options() >> ConstraintOption::SkewWithinDiffPairs as u8 & 1 == 1);
        if within_pairs {
            let partners = named.iter().filter_map(|&net| {
                let (polarity, partner, _) = match_dp_suffix(&drc.board.nets[net as usize]);
                (polarity != 0).then(|| drc.board.find_net_by_name(&partner)).flatten()
            });
            return named.iter().copied().chain(partners).collect();
        }
        let mut members = named.clone();
        let copper = Lset::all_cu_mask(drc.board.copper_layer_count);
        for_each_geometry_item(&expr, &[PCB_TRACE_T, PCB_ARC_T, PCB_VIA_T, PCB_PAD_T], copper, &mut |item| {
            if let Some(net) = item.net(&drc.board).filter(|&net| self.slot_of(net).is_some() && !members.contains(&net)) {
                if matched_rules(&engine, &expr, item).iter().any(|&index| Some(engine.rules[index].name.as_str()) == rule) {
                    members.insert(net);
                }
            }
            true
        });
        members
    }
}

#[derive(Default, Serialize)]
pub(super) struct VerifyTiming {
    calls: usize,
    refills: usize,
    bisections: usize,
    island_cuts: usize,
    island_cuts_by_net: BTreeMap<String, usize>,
    checkpoint_cuts_by_net: BTreeMap<String, usize>,
    consecutive_checkpoint_cuts: usize,
    repair_candidates_by_net: BTreeMap<String, BTreeMap<&'static str, usize>>,
    refill_s: f64,
    violations_s: f64,
    pours_s: f64,
    bisection_s: f64,
    fill_issue_bisection_s: f64,
    cut_bisection_s: f64,
    pub(super) checkpoint_s: f64,
}

impl VerifyTiming {
    fn refill(&mut self, file: &Path, board: Board, zones: &[u32], inputs: &RouterInputs, job:&Job) -> (BTreeMap<i32,usize>,Board) {
        let start = Instant::now();
        let result = missing_connections(file,board,zones,inputs.project_file(),inputs.rules(),job);
        if !zones.is_empty() {
            self.refills += 1;
            self.refill_s += start.elapsed().as_secs_f64();
        }
        result
    }
}

struct FilledNet {
    copper: Vec<BoardTrack>,
    missing: BTreeMap<i32, usize>,
}

#[derive(Default)]
pub(super) struct BaseFills {
    fills: BTreeMap<(Vec<u32>, Vec<Kiid>), FilledNet>,
    pub(super) timing: VerifyTiming,
    violations: Option<Vec<Violation>>,
    connectivity: BTreeMap<Vec<u32>, BTreeSet<FillIssue>>,
    refilled: bool,
    repair_pour: Option<(Vec<Entry>, Board, Vec<u32>)>,
    original: Option<Box<BaseFills>>,
    previous_checkpoint_cuts: BTreeSet<String>,
    cut_log: Vec<Entry>,
    prefix_cuts: BTreeMap<usize, Vec<i32>>,
    dfm_fill: Option<(Shared<Vec<BoardTrack>>, Vec<Shared<Zone>>)>,
}

impl BaseFills {
    pub(super) fn checkpoint_clean(&mut self, plan: &Plan, board: &Board, inputs: &RouterInputs, log: &[Entry], job: &Job) -> bool {
        let before = plan.timing.then(|| self.timing.island_cuts_by_net.clone());
        let clean = is_clean(plan, board, inputs, log, self, job);
        if let Some(before) = before {
            let mut current = BTreeSet::new();
            for (net, count) in &self.timing.island_cuts_by_net {
                if before.get(net) != Some(count) {
                    *self.timing.checkpoint_cuts_by_net.entry(net.clone()).or_default() += 1;
                    self.timing.consecutive_checkpoint_cuts += usize::from(self.previous_checkpoint_cuts.contains(net));
                    current.insert(net.clone());
                }
            }
            self.previous_checkpoint_cuts = current;
        }
        clean
    }

    pub(super) fn use_verified_fill(&mut self, board: &mut Board) {
        if let Some((tracks, zones)) = self.dfm_fill.take() && tracks == board.tracks {
            board.zones = zones;
        }
    }

    pub(super) fn refilled(&self) -> bool {
        self.refilled
    }

    fn missing(&mut self, file: &Path, base_board: &Board, zones: &[u32], own: Vec<BoardTrack>, inputs: &RouterInputs, job: &Job) -> &BTreeMap<i32, usize> {
        let mut ids: Vec<_> = own.iter().map(BoardTrack::uuid).collect();
        ids.sort_unstable();
        let cached = self.fills.entry((zones.to_vec(), ids));
        let mut compute = |copper: Vec<BoardTrack>| {
            let mut board = base_board.clone();
            board.tracks.extend_from_slice(&copper);
            FilledNet { copper, missing: self.timing.refill(file, board, zones, inputs, job).0 }
        };
        let filled = match cached {
            std::collections::btree_map::Entry::Vacant(slot) => slot.insert(compute(own)),
            std::collections::btree_map::Entry::Occupied(slot) => {
                let filled = slot.into_mut();
                if filled.copper != own {
                    *filled = compute(own);
                }
                filled
            }
        };
        &filled.missing
    }
}

fn pours(zone: &Zone) -> bool {
    !zone.is_rule_area && zone.teardrop_type == TeardropType::None
}

struct Pours {
    cut: Vec<(i32, Vec<Kiid>)>,
    filled: Board,
    zones: Vec<u32>,
}

fn pours_of(file: &Path, base_board: &Board, log: &[Entry], fills: &mut BaseFills, inputs: &RouterInputs, job: &Job) -> Option<Pours> {
    let new = new_items(log);
    let after = board_with(base_board, log);
    let laid: Vec<_> = after.tracks.iter().filter(|track| new.contains(&track.uuid())).map(|track| (track.clone(), track_bbox(&after, track))).collect();
    let near = |zone: &Zone| -> Vec<Kiid> {
        let mut area = zone_bbox(zone);
        area.inflate_by(FILL_REACH);
        laid.iter()
            .filter(|(track, bbox)| (track.net() != zone.net || matches!(track,BoardTrack::Via(_))) && area.intersects(bbox))
            .filter(|(track, _)| match track {
                BoardTrack::Track(track) => zone.layers.contains(track.layer),
                BoardTrack::Via(_) => true,
            })
            .map(|(track, _)| track.uuid())
            .collect()
    };
    let touched: Vec<(u32, Vec<Kiid>)> = base_board.zones.iter().enumerate().filter(|(_, zone)| pours(zone)).map(|(index, zone)| (index as u32, near(zone))).filter(|(_, items)| !items.is_empty()).collect();
    if touched.is_empty() {
        return None;
    }
    let mut zones: Vec<u32> = touched.iter().map(|&(zone, _)| zone).collect();
    loop {
        let above: Vec<u32> = base_board
            .zones
            .iter()
            .enumerate()
            .filter(|(index, zone)| pours(zone) && !zones.contains(&(*index as u32)))
            .filter(|(_, zone)| zones.iter().any(|&below| zone.priority > base_board.zones[below as usize].priority && zone_bbox(zone).intersects(&zone_bbox(&base_board.zones[below as usize]))))
            .map(|(index, _)| index as u32)
            .collect();
        if above.is_empty() {
            break;
        }
        zones.extend(above);
    }
    zones.sort_unstable();
    fills.refilled = true;
    let (is, filled) = fills.timing.refill(file, after, &zones, inputs, job);
    let nets: BTreeSet<i32> = touched.iter().map(|&(zone, _)| base_board.zones[zone as usize].net).filter(|&net| net > 0).collect();
    let of = |counts: &BTreeMap<i32, usize>, net: i32| counts.get(&net).copied().unwrap_or(0);
    let cut = nets
        .into_iter()
        .filter(|&net| of(&is, net) > 0)
        .filter(|&net| {
            let own: Vec<BoardTrack> = laid.iter().filter(|(track, _)| track.net() == net).map(|(track, _)| (*track).clone()).collect();
            of(&is, net) > of(fills.missing(file, base_board, &zones, own, inputs, job), net)
        })
        .map(|net| (net, touched.iter().filter(|&&(zone, _)| base_board.zones[zone as usize].net == net).flat_map(|(_, items)| items.iter().copied()).collect()))
        .collect();
    Some(Pours { cut, filled, zones })
}

type FillIssue = (Identity, Option<crate::pcb::layer::PcbLayerId>);

fn fill_issue(violation: &Violation) -> FillIssue {
    let layer = match violation.layer {
        MarkerLayer::Board(layer) => Some(layer),
        MarkerLayer::DrawingSheet => None,
    };
    (identity(violation), layer)
}

pub(super) fn check_retained(file: &Path, inputs: &RouterInputs, mut before: Board, after: &Board) -> Result<usize, super::CommandError> {
    let job = Job::default();
    super::pcb_route_auto::planes::refill(&mut before, inputs, &job, false).map_err(super::CommandError::Refused)?;
    let was = Joins::new(&before);
    let now = Joins::new(after);
    if let Some(pad) = was.lost_pad(&now) {
        return Err(super::CommandError::Refused(format!("Keeping this selection would disconnect {}", before.net_name(before.item_net(pad)))));
    }
    check_refilled(file, inputs, before, after, was, now, &job)
}

pub(super) fn check_refilled(file: &Path, inputs: &RouterInputs, before: Board, after: &Board, was: Joins, now: Joins, job: &Job) -> Result<usize, super::CommandError> {
    let zones: Vec<_> = before.zones.iter().enumerate().filter(|(_, zone)| !zone.is_rule_area).map(|(i, _)| i as u32).collect();
    let mut remaining = BTreeMap::<i32, usize>::new();
    for net in was.unconnected_nets() {
        *remaining.entry(net).or_default() += 1;
    }
    for net in now.unconnected_nets() {
        let count = remaining.entry(net).or_default();
        if *count == 0 {
            return Err(super::CommandError::Refused(format!("Keeping this selection would disconnect {}", after.net_name(net))));
        }
        *count -= 1;
    }
    drop((was, now));
    let check = |board| violations(file, inputs.project_file(), inputs.rules(), board, None, &zones, job);
    let mut allowed = BTreeMap::<FillIssue, usize>::new();
    for issue in check(before) {
        *allowed.entry(fill_issue(&issue)).or_default() += 1;
    }
    for issue in check(after.clone()) {
        if issue.code == DrcCode::UnconnectedItems {
            continue;
        }
        let count = allowed.entry(fill_issue(&issue)).or_default();
        if *count == 0 {
            return Err(super::CommandError::Refused(format!("Keeping this selection would add a design rule violation: {}", issue.code.title())));
        }
        *count -= 1;
    }
    if job.stop() != Stop::Run {
        return Err(super::CommandError::Refused("routing checks stopped".into()));
    }
    Ok(remaining.values().sum())
}

fn fill_breaches(plan: &Plan, base: &Board, inputs: &RouterInputs, log: &[Entry], fills: &mut BaseFills, job: &Job, filled: Board, zones: &[u32], locate: bool) -> Assessment {
    let (file, project, rules) = (plan.file.as_path(), inputs.project_file(), inputs.rules());
    let codes = [DrcCode::DanglingVia, DrcCode::StarvedThermal, DrcCode::SoldermaskBridge];
    let final_codes: Vec<_> = codes.iter().chain(&MEASURED).chain(&PAIRED).copied().collect();
    let check = |board| violations(&plan.file, inputs.project_file(), inputs.rules(), board, Some(&codes), zones, job);
    let refill = |timing:&mut VerifyTiming, board| timing.refill(&plan.file, board, zones, inputs, job).1;
    let start = Instant::now();
    let mut found = violations(file, project, rules, filled.clone(), Some(&final_codes), zones, job);
    if job.stop() != Stop::Run {
        fills.timing.violations_s += start.elapsed().as_secs_f64();
        return Some(Vec::new());
    }
    if found.iter().any(|v| MEASURED.contains(&v.code) || PAIRED.contains(&v.code)) {
        let between: Vec<_> = MEASURED.iter().chain(&PAIRED).copied().collect();
        let before = fills.violations.get_or_insert_with(|| violations(file, project, rules, base.clone(), Some(&between), &[], job));
        if job.stop() != Stop::Run {
            fills.timing.violations_s += start.elapsed().as_secs_f64();
            return Some(Vec::new());
        }
        let after = After::of(plan, filled, log);
        let mut refused = after.outside_lengths(before, &found);
        refused.extend(after.added(file, project, rules, before, &found));
        if !refused.is_empty() || job.stop() != Stop::Run {
            fills.timing.violations_s += start.elapsed().as_secs_f64();
            return Some(refused);
        }
        found.retain(|v| codes.contains(&v.code));
    }
    found.retain(|v| v.code != DrcCode::SoldermaskBridge || log.iter().any(|entry| names(entry, &v.items)));
    if found.iter().any(|v| v.code != DrcCode::SoldermaskBridge) {
        let before = fills.connectivity.entry(zones.to_vec()).or_insert_with(|| check(refill(&mut fills.timing, base.clone())).iter().map(fill_issue).collect());
        found.retain(|v| !before.contains(&fill_issue(v)));
    }
    fills.timing.violations_s += start.elapsed().as_secs_f64();
    if !locate && !found.is_empty() {
        return None;
    }
    let mut prefixes = BTreeMap::<usize, BTreeSet<FillIssue>>::new();
    let mut refused = Vec::new();
    for violation in found {
        if job.stop() != Stop::Run {
            break;
        }
        if let Some(at) = log.iter().rposition(|entry| names(entry, &violation.items)) {
            let remedy = if violation.code == DrcCode::SoldermaskBridge { Remedy::Elsewhere } else { Remedy::Refuse };
            refused.push((at, Breach::of(violation, remedy)));
        } else {
            let issue = fill_issue(&violation);
            fills.timing.bisections += 1;
            let start = Instant::now();
            let first = first_prefix(log.len(), |len| {
                job.stop() != Stop::Run || prefixes.entry(len).or_insert_with(|| check(refill(&mut fills.timing, board_with(base, &log[..len]))).iter().map(fill_issue).collect()).contains(&issue)
            });
            let seconds = start.elapsed().as_secs_f64();
            fills.timing.fill_issue_bisection_s += seconds;
            fills.timing.bisection_s += seconds;
            refused.push((first - 1, Breach::of(violation, Remedy::Refuse)));
        }
    }
    Some(refused)
}

type Assessment = Option<Vec<(usize, Breach)>>;

pub(super) fn is_clean(plan: &Plan, base_board: &Board, inputs: &RouterInputs, log: &[Entry], fills: &mut BaseFills, job: &Job) -> bool {
    assess(plan, base_board, inputs, log, fills, job, false).is_some_and(|found| found.is_empty())
}

pub(super) fn breaches(plan: &Plan, base_board: &Board, inputs: &RouterInputs, log: &[Entry], fills: &mut BaseFills, job: &Job) -> Vec<(usize, Breach)> {
    assess(plan, base_board, inputs, log, fills, job, true).expect("repair checks locate every breach")
}

fn assess(plan: &Plan, base_board: &Board, inputs: &RouterInputs, log: &[Entry], fills: &mut BaseFills, job: &Job, locate: bool) -> Assessment {
    fills.timing.calls += 1;
    let mut found = breaches_of(plan, base_board, inputs, log, fills, job, locate);
    if found.as_ref().is_some_and(Vec::is_empty) && job.stop() == Stop::Run && inputs.original_rules.is_some() {
        let original = inputs.with_board_rules();
        let baseline = fills.original.get_or_insert_with(Box::default);
        std::mem::swap(&mut fills.timing, &mut baseline.timing);
        found = breaches_of(plan, base_board, &original, log, baseline, job, locate);
        std::mem::swap(&mut fills.timing, &mut baseline.timing);
        fills.refilled |= baseline.refilled;
    }
    if job.stop() != Stop::Run {
        return Some(vec![(0, Breach { reason: String::new(), items: Vec::new(), remedy: Remedy::Discarded })]);
    }
    found
}

fn breaches_of(plan: &Plan, base_board: &Board, inputs: &RouterInputs, log: &[Entry], fills: &mut BaseFills, job: &Job, locate: bool) -> Assessment {
    let new = new_items(log);
    if new.is_empty() {
        return Some(Vec::new());
    }
    let (file, project, rules) = (plan.file.as_path(), inputs.project_file(), inputs.rules());
    let of_new = |violation: &Violation| violation.items.iter().any(|id| new.contains(id));
    let attributed = |found: Vec<Violation>| -> Vec<(usize, Breach)> {
        found
            .into_iter()
            .filter_map(|violation| {
                let remedy = match violation.code {
                    DrcCode::DiffPairUncoupledLengthTooLong => Remedy::Refuse,
                    code if VIA_SIZES.contains(&code) => Remedy::NoVias,
                    _ => Remedy::Elsewhere,
                };
                Some((log.iter().rposition(|entry| names(entry, &violation.items))?, Breach::of(violation, remedy)))
            })
            .collect()
    };
    let codes: Vec<DrcCode> = PLACEMENT.iter().chain(&PAIRED).chain(&SIZES).copied().collect();
    let start = Instant::now();
    let board = board_with(base_board, log);
    let found = violations(file, project, rules, board, Some(&codes), &[], job);
    fills.timing.violations_s += start.elapsed().as_secs_f64();
    if job.stop() != Stop::Run {
        return Some(Vec::new());
    }
    let placed: Vec<Violation> = found.iter().filter(|violation| (PLACEMENT.contains(&violation.code) || PAIRED.contains(&violation.code) || SIZES.contains(&violation.code)) && of_new(violation)).cloned().collect();
    if !placed.is_empty() {
        return Some(attributed(placed));
    }
    let start = Instant::now();
    let poured = pours_of(file, base_board, log, fills, inputs, job);
    fills.timing.pours_s += start.elapsed().as_secs_f64();
    let Some(poured) = poured else {
        return fill_breaches(plan, base_board, inputs, log, fills, job, board_with(base_board, log), &[], locate);
    };
    if job.stop() != Stop::Run {
        return Some(Vec::new());
    }
    if poured.cut.is_empty() {
        let geometry = plan.dfm.then(|| (poured.filled.tracks.clone(), poured.filled.zones.clone()));
        let repair = (plan.repair.is_some() && plan.full_check).then(|| poured.filled.clone());
        let found = fill_breaches(plan, base_board, inputs, log, fills, job, poured.filled, &poured.zones, locate);
        if found.as_ref().is_some_and(Vec::is_empty) && !job.cancelled() {
            fills.dfm_fill = geometry;
            fills.repair_pour = repair.map(|board| (log.to_vec(), board, poured.zones));
        }
        return found;
    }
    fills.timing.island_cuts += poured.cut.len();
    if plan.timing {
        for &(net, _) in &poured.cut {
            *fills.timing.island_cuts_by_net.entry(base_board.nets[net as usize].clone()).or_default() += 1;
        }
    }
    if !locate {
        return None;
    }
    let common = log.iter().zip(&fills.cut_log).take_while(|(a, b)| a == b).count();
    fills.prefix_cuts.retain(|len, _| *len <= common);
    fills.cut_log.truncate(common);
    fills.cut_log.extend_from_slice(&log[common..]);
    Some(poured
        .cut
        .into_iter()
        .filter_map(|(net, items)| {
            fills.timing.bisections += 1;
            let start = Instant::now();
            let first = first_prefix(log.len(), |len| {
                if job.stop() != Stop::Run {
                    return true;
                }
                if let Some(cuts) = fills.prefix_cuts.get(&len) {
                    return cuts.contains(&net);
                }
                let poured = pours_of(file, base_board, &log[..len], fills, inputs, job);
                if job.stop() != Stop::Run {
                    return true;
                }
                let cuts = poured.map_or_else(Vec::new, |p| p.cut.into_iter().map(|(other, _)| other).collect());
                fills.prefix_cuts.entry(len).or_insert(cuts).contains(&net)
            });
            let seconds = start.elapsed().as_secs_f64();
            fills.timing.cut_bisection_s += seconds;
            fills.timing.bisection_s += seconds;
            let at = log[..first].iter().rposition(|entry| names(entry, &items))?;
            if plan.timing {
                let mut track = false;
                let mut via = false;
                for item in log[at].changes.iter().filter_map(written).filter(|item| items.contains(&item.uuid())) {
                    match item {
                        BoardTrack::Track(_) => track = true,
                        BoardTrack::Via(_) => via = true,
                    }
                }
                let kind = if track && via { "mixed" } else if track { "same_layer_track" } else { "via" };
                let counts = fills.timing.repair_candidates_by_net.entry(base_board.nets[net as usize].clone()).or_default();
                *counts.entry(kind).or_default() += 1;
            }
            let reason = format!("PlaneSplit: the route would cut a zone of {} off from its net", base_board.nets[net as usize]);
            let remedy = cut_remedy(plan, base_board, &log[at], net);
            Some((at, Breach { reason, items, remedy }))
        })
        .collect())
}

pub(super) fn guaranteed_codes() -> BTreeSet<DrcCode> {
    PLACEMENT.iter().chain(&PAIRED).chain(&SIZES).chain(&MEASURED).copied().collect()
}

#[derive(Serialize)]
pub(super) struct Warning {
    code: &'static str,
    count: usize,
    at: [i32; 2],
    items: Vec<String>,
}

pub(super) fn warnings(plan: &Plan, base_board: &Board, inputs: &RouterInputs, log: &[Entry], fills: &mut BaseFills, job: &Job) -> Vec<Warning> {
    if new_items(log).is_empty() {
        return Vec::new();
    }
    let (file, project, rules) = (plan.file.as_path(), inputs.project_file(), inputs.rules());
    let (after, zones) = match fills.repair_pour.take() {
        Some((checked, board, zones)) if checked == log => (board, zones),
        _ => pours_of(file, base_board, log, fills, inputs, job)
            .map_or_else(|| (board_with(base_board, log), Vec::new()), |poured| (poured.filled, poured.zones)),
    };
    let check = |board| violations(file, project, rules, board, None, &zones, job);
    let mut check_before = || check(fills.timing.refill(file, base_board.clone(), &zones, inputs, job).1);
    let (prior, current) = if plan.repair.is_some() {
        rayon::join(check_before, || check(after))
    } else {
        (check_before(), check(after))
    };
    let mut excess: BTreeMap<Identity, usize> = BTreeMap::new();
    for violation in prior {
        *excess.entry(identity(&violation)).or_insert(0) += 1;
    }
    let guaranteed = guaranteed_codes();
    let mut found: BTreeMap<DrcCode, Warning> = BTreeMap::new();
    for violation in current {
        if violation.code == DrcCode::UnconnectedItems || guaranteed.contains(&violation.code) {
            continue;
        }
        if let Some(left) = excess.get_mut(&identity(&violation)).filter(|left| **left > 0) {
            *left -= 1;
            continue;
        }
        let warning = found.entry(violation.code).or_insert_with(|| Warning { code: violation.code.settings_key(), count: 0, at: [violation.position.x, violation.position.y], items: Vec::new() });
        warning.count += 1;
        for id in violation.items {
            let id = id.to_string();
            if !warning.items.contains(&id) {
                warning.items.push(id);
            }
        }
    }
    found.into_values().collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::core::design::DocId;
    use crate::core::job::Job;
    use crate::core::pcb_tests::{board, call};
    use crate::pcb::drc::code::DrcCode;

    use super::{missing_connections, violations};

    const ZONE: &str = "(zone (net \"GND\") (layer \"F.Cu\") (uuid \"eeeeeeee-0000-4000-8000-000000000402\") (hatch edge 0.5) (connect_pads yes (clearance 0.2)) (min_thickness 0.2) (filled_areas_thickness no) (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3)) (polygon (pts (xy 100 100) (xy 120 100) (xy 120 110) (xy 100 110)))) ";

    fn pad(index: u32, at: (f64, f64), net: &str) -> String {
        format!(
            "(footprint \"P\" (layer \"F.Cu\") (uuid \"eeeeeeee-0000-4000-8000-0000000001{index:02}\") (at {} {}) \
             (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net \"{net}\") (uuid \"eeeeeeee-0000-4000-8000-0000000002{index:02}\"))) ",
            at.0, at.1
        )
    }

    fn segment(index: u32, a: (f64, f64), b: (f64, f64)) -> String {
        format!(
            "(segment (start {} {}) (end {} {}) (width 0.2) (layer \"F.Cu\") (net \"A\") (uuid \"eeeeeeee-0000-4000-8000-0000000003{index:02}\")) ",
            a.0, a.1, b.0, b.1
        )
    }

    #[test]
    fn a_checkpoint_rejects_a_cut_without_locating_the_culprit_but_repair_finds_it() {
        use crate::core::args::Args;
        use crate::core::pcb_route_auto::AUTOROUTE;
        use crate::core::route_safety_tests::zone_board;
        use crate::router::pns_kicad_iface::BoardChange;
        use super::{BaseFills, Entry, Plan, RouterInputs, breaches};

        for (tag, end, clean) in [("cut", 112., false), ("whole", 105., true), ("original", 108., false)] {
            let parts = [segment(1, (110., 98.), (110., 100.)), segment(2, (110., 100.), (110., end))];
            let (mut engine, file) = zone_board(&format!("checkpoint-{tag}"), (110., end), &parts);
            if tag == "original" {
                let text = r#"(version 1)
(rule "project" (constraint clearance (min 3mm)))"#;
                engine.apply_batch(&[call("drc_rules.set", json!({"text": text}))]).unwrap();
            }
            let mut base = engine.design().pcb().clone();
            let mut tracks = std::mem::take(&mut base.tracks).into_inner();
            tracks.sort_by_key(|item| match item {
                super::BoardTrack::Track(t) => t.start.y.min(t.end.y),
                super::BoardTrack::Via(_) => unreachable!(),
            });
            let mut inputs = RouterInputs::of(engine.design(), engine.project.as_ref(), None, None);
            if tag == "original" {
                inputs.add_clearance_rules(r#"
(rule "trial" (constraint clearance (min 0.2mm)))"#);
            }
            let args = Args::parse(AUTOROUTE.args, &json!({"nets":["A"],"vias":false,"timing":true})).unwrap();
            let plan = Plan::read(&base, &file, &args).unwrap();
            let log: Vec<_> = tracks.into_iter().map(|item| Entry {
                changes: vec![BoardChange::Add { item, group: None }], of: vec![0], narrowed: None,
            }).collect();
            assert_eq!(log.len(), 2);
            let job = Job::default();
            let mut fills = BaseFills::default();
            for _ in 0..2 {
                assert_eq!(fills.checkpoint_clean(&plan, &base, &inputs, &log, &job), clean);
            }
            assert_eq!(fills.timing.consecutive_checkpoint_cuts, usize::from(!clean));
            assert_eq!(fills.timing.checkpoint_cuts_by_net.get("GND").copied(), (!clean).then_some(2));
            assert_eq!(fills.timing.bisections, 0);
            assert_eq!(fills.original.is_some(), tag == "original");
            let found = breaches(&plan, &base, &inputs, &log, &mut fills, &job);
            assert_eq!(found.is_empty(), clean);
            if !clean {
                assert_eq!(found[0].0, 1, "{tag}: {}", found[0].1.reason);
                assert_eq!(fills.timing.bisections, 1);
                assert_eq!(fills.timing.repair_candidates_by_net["GND"]["same_layer_track"], 1);
                assert_eq!(fills.timing.island_cuts_by_net["GND"], 3);
            }
            if tag == "cut" {
                let before = fills.timing.refills;
                assert_eq!(breaches(&plan, &base, &inputs, &log, &mut fills, &job)[0].0, 1);
                assert_eq!(fills.timing.refills - before, 1, "the whole board must be rechecked, the identical prefix already cleared the plane");
                let mut shifted = log.clone();
                for (index, entry) in shifted.iter_mut().enumerate() {
                    let BoardChange::Add { item: super::BoardTrack::Track(track), .. } = &mut entry.changes[0] else { unreachable!() };
                    let join = if index == 0 { &mut track.end } else { &mut track.start };
                    join.y = 111_000_000;
                }
                assert_eq!(breaches(&plan, &base, &inputs, &shifted, &mut fills, &job)[0].0, 0, "same track ids, but now the first segment cuts the pour");
            }
        }
    }

    #[test]
    fn zone_fill_uses_an_unsaved_clearance_rule() {
        let items = format!("{ZONE}{}", pad(1, (110.0, 105.0), "A"));
        let mut engine = board("verify-zone-fill", &items);
        engine.apply_batch(&[call("drc_rules.set", json!({"text": "(version 1)\n(rule \"wide\" (constraint clearance (min 2mm)))\n"}))]).unwrap();
        engine.apply_batch(&[call("zone.fill", json!({}))]).unwrap();
        let zone = &engine.design().pcb().zones[0];
        let fill = zone.fills.values().next().expect("the zone filled on its layer");
        assert!(!fill.outlines.is_empty());
        let near = fill
            .outlines
            .iter()
            .flat_map(|chain| &chain.points)
            .map(|point| {
                let dx = (point.x - 110_000_000).abs().saturating_sub(500_000) as f64;
                let dy = (point.y - 105_000_000).abs().saturating_sub(500_000) as f64;
                dx.hypot(dy) as i32
            })
            .min()
            .unwrap();
        assert!(near >= 1_900_000, "the fill came within {near} nm of the foreign pad");
    }

    #[test]
    fn stale_window_fill_connects_ground_until_an_unsaved_clearance_cuts_it() {
        use crate::geom::V2;
        use crate::geom::box2::Box2I;

        let items = format!("{ZONE}{}{}{}", pad(1, (103.0, 105.0), "GND"), pad(2, (117.0, 105.0), "GND"), segment(3, (110.0, 100.0), (110.0, 108.0)));
        let mut engine = board("window-stale-ground", &items);
        let mut candidate = engine.design().pcb().clone();
        candidate.zones[0].un_fill();
        let rect = Box2I::by_corners(V2::new(100_000_000, 100_000_000), V2::new(120_000_000, 110_000_000));
        let codes = [DrcCode::Clearance, DrcCode::StarvedThermal, DrcCode::UnconnectedItems];
        let missing = |engine: &crate::core::Engine| {
            let inputs = super::RouterInputs::of(engine.design(), engine.project.as_ref(), None, None);
            let window = super::window::Window::new(&candidate, &inputs);
            let found = window.check_edit(rect, &codes, &Job::default()).unwrap();
            found.iter().filter(|issue| issue.code == DrcCode::UnconnectedItems).count()
        };
        assert_eq!(missing(&engine), 0);
        engine.apply_batch(&[call("drc_rules.set", json!({"text": "(version 1)\n(rule \"wide\" (constraint clearance (min 5mm)))\n"}))]).unwrap();
        assert_eq!(missing(&engine), 1);
        assert!(!candidate.zones[0].is_filled);
    }

    #[test]
    fn verification_fill_uses_an_unsaved_clearance_rule() {
        let items = format!("{ZONE}{}{}{}", pad(1, (103.0, 105.0), "GND"), pad(2, (117.0, 105.0), "GND"), segment(3, (110.0, 100.0), (110.0, 108.0)));
        let mut engine = board("verify-missing-connections", &items);
        engine.apply_batch(&[call("drc_rules.set", json!({"text": "(version 1)\n(rule \"wide\" (constraint clearance (min 5mm)))\n"}))]).unwrap();
        let file = engine.design().file(DocId::Board).to_path_buf();
        let rules = engine.design().rules_source().to_owned();
        let (missing, _) = missing_connections(&file, engine.design().pcb().clone(), &[0], None, Some(&rules), &Job::default());
        let gnd = engine.design().pcb().nets.iter().position(|net| net == "GND").unwrap() as i32;
        assert!(missing.get(&gnd).copied().unwrap_or(0) >= 1, "GND still connects around the track: {missing:?}");
    }

    #[test]
    fn verification_drc_uses_an_unsaved_length_rule() {
        let items = format!("{}{}{}", pad(1, (100.0, 105.0), "A"), pad(2, (125.0, 105.0), "A"), segment(3, (100.0, 105.0), (125.0, 105.0)));
        let mut engine = board("verify-length", &items);
        engine.apply_batch(&[call("drc_rules.set", json!({"text": "(version 1)\n(rule \"short\" (constraint length (max 10mm)))\n"}))]).unwrap();
        let file = engine.design().file(DocId::Board).to_path_buf();
        let rules = engine.design().rules_source().to_owned();
        let found = violations(&file, None, Some(&rules), engine.design().pcb().clone(), Some(&[DrcCode::LengthOutOfRange]), &[], &Job::default());
        assert!(found.iter().any(|violation| violation.code == DrcCode::LengthOutOfRange), "{:?}", found.iter().map(|violation| violation.code).collect::<Vec<_>>());
    }
}
