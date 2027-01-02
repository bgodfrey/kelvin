use std::cell::OnceCell;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;

use crate::geom::V2;
use crate::geom::seg::Seg;
use crate::kiid::Kiid;
use crate::libeval::drc_rule::Severity;
use crate::libeval::units::EdaUnits;
use crate::pcb::drc::describe::track_length;
use crate::pcb::board::Board;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::drc::code::DrcCode;
use crate::pcb::drc::engine::DrcEngine;
use crate::pcb::drc::job::DrcBoard;
use crate::pcb::drc::matched_length::{connection, length_records, matched_rules};
use crate::pcb::drc::provider::{for_each_geometry_item, RunOptions};
use crate::pcb::drc::run::run_tests;
use crate::pcb::expr::ExprBoard;
use crate::pcb::expr::item::ItemId;
use crate::pcb::generator::TuningMode;
use crate::pcb::item::{PCB_ARC_T, PCB_PAD_T, PCB_TRACE_T, PCB_VIA_T};
use crate::pcb::layer::{Lset, PcbLayerId};
use crate::pcb::text_vars;
use crate::pcb::track::{BoardTrack, Track};
use crate::project::project_file::ProjectFile;
use crate::router::pcb_tuning_pattern::{self, PatternChange, PlaceOptions};
use crate::router::pns_kicad_iface::BoardChange;
use crate::router::time_limit;

use super::design::RulesSource;
use super::job::Job;
use super::pcb_route::RouterInputs;
use super::pcb_route_limits::apart;
use super::pcb_route_spec::Window;

mod folds;
mod paths;

const PLACEMENT: [DrcCode; 14] = [
    DrcCode::AllowedItems,
    DrcCode::Clearance,
    DrcCode::DiffPairGapOutOfRange,
    DrcCode::DiffPairUncoupledLengthTooLong,
    DrcCode::DrilledHolesColocated,
    DrcCode::DrilledHolesTooClose,
    DrcCode::EdgeClearance,
    DrcCode::HoleClearance,
    DrcCode::ShortingItems,
    DrcCode::SoldermaskBridge,
    DrcCode::TracksCrossing,
    DrcCode::TrackWidth,
    DrcCode::TrackAngle,
    DrcCode::TrackSegmentLength,
];
const PATTERNS: usize = 12;
const STRETCHES: usize = 6;
const AIMS: usize = 4;
const AMPLITUDES: [Option<i32>; 3] = [None, Some(2_000_000), Some(4_000_000)];
const MIN_STRETCH: i64 = 1_000_000;
const END_INSET: f64 = 50_000.0;
const SIDE_OFFSET: f64 = 20_000.0;
pub(super) const MIN_GAIN: i64 = 100_000;
const CLOSE: i64 = 500_000;
const REACH: i32 = 10_000_000;

pub(super) enum Tuned {
    Reached { changes: Vec<BoardChange> },
    Short { reason: String },
    Long { reason: String },
}

pub(super) struct Measured {
    pub(super) length: i64,
    pub(super) items: HashSet<Kiid>,
}

struct Sheet<'a> {
    file: &'a Path,
    project: Option<&'a ProjectFile>,
    rules: RulesSource<'a>,
}

impl<'a> Sheet<'a> {
    fn of(inputs: &'a RouterInputs) -> Sheet<'a> {
        let rules = inputs.rules().map_or_else(|| RulesSource { text: None, name: String::new() }, |rules| rules.source());
        Sheet { file: inputs.board_file(), project: inputs.project_file(), rules }
    }

    fn load(&self, mut board: Board) -> DrcBoard {
        text_vars::set_project_from(&mut board, self.file, self.project);
        board.synchronize_properties();
        DrcBoard::new(self.file, board, self.project.cloned())
    }

    fn whole(&self, board: &Board, net: i32) -> i64 {
        let drc = self.load(of_net(board, net));
        let expr = drc.expr_board();
        let items = items_of(&expr, net);
        if items.is_empty() {
            return 0;
        }
        let records = length_records(&expr, items.iter());
        connection(&expr, &drc.state.length_calculation, &records, net, items).total as i64
    }

    fn lengths(&self, board: &Board, net: i32, windows: &[Window]) -> Result<Vec<Measured>, String> {
        if !board.tracks.iter().any(|track| track.net() == net) {
            return Err("the net has no copper to measure".to_string());
        }
        let drc = self.routed_net(board, net);
        let expr = drc.expr_board();
        let engine = DrcEngine::with_rules_text(&expr, self.rules.text, &self.rules.name).0;
        expr.rebuild_from_to_cache();
        Self::measure(&drc, &expr, &engine, net, windows)
    }

    fn routed_net(&self, board: &Board, net: i32) -> DrcBoard {
        let mut own = of_net(board, net);
        crate::pcb::sort::stable_sort_by_less(&mut own.tracks, &|a, b| crate::pcb::track::cmp_tracks(&a, &b));
        self.load(own)
    }

    fn measure(drc: &DrcBoard, expr: &ExprBoard, engine: &DrcEngine, net: i32, windows: &[Window]) -> Result<Vec<Measured>, String> {
        let mut by_rule: BTreeMap<usize, BTreeSet<ItemId>> = BTreeMap::new();
        for item in items_of(expr, net) {
            for matched in matched_rules(engine, expr, item) {
                by_rule.entry(matched).or_default().insert(item);
            }
        }
        windows
            .iter()
            .map(|window| {
                if window.rule.is_empty() {
                    let own: Vec<&Track> = drc.board.tracks.iter().filter_map(|track| match track {
                        BoardTrack::Track(track) if track.net == net => Some(track),
                        _ => None,
                    }).collect();
                    let length = own.iter().map(|track| track_length(track)).sum::<f64>().round() as i64;
                    return Ok(Measured { length, items: own.iter().map(|track| track.uuid).collect() });
                }
                let ruled = by_rule.iter().find(|&(&index, _)| engine.rules[index].name == window.rule);
                let Some((_, found)) = ruled else { return Err(format!("rule '{}' matches no copper of the net", window.rule)) };
                let measured: Vec<ItemId> = found.iter().copied().collect();
                let records = length_records(expr, measured.iter());
                let items = measured.iter().filter_map(|&item| match item {
                    ItemId::Track(index) => Some(drc.board.tracks[index as usize].uuid()),
                    _ => None,
                });
                let items = items.collect();
                let length = connection(expr, &drc.state.length_calculation, &records, net, measured).total as i64;
                Ok(Measured { length, items })
            })
            .collect()
    }

    fn violations(&self, board: &Board, new: &HashSet<Kiid>) -> BTreeMap<DrcCode, usize> {
        let mut drc = self.load(around(board, new));
        for &code in DrcCode::all() {
            if !PLACEMENT.contains(&code) {
                drc.design.set_severity(code, Severity::Ignore);
            }
        }
        let stale = drc.board.zones.iter().map(|zone| !zone.is_rule_area).collect();
        let mut expr = drc.expr_board();
        expr.hide_zones(stale);
        let mut checker = DrcEngine::with_rules_text(&expr, self.rules.text, &self.rules.name).0;
        checker.report_every_error();
        checker.skip_ignored_providers();
        let options = RunOptions { units: EdaUnits::Mm, report_all_track_errors: true, test_footprints: false };
        let mut found = BTreeMap::new();
        for violation in run_tests(&checker, &expr, &drc.state, options, None) {
            if PLACEMENT.contains(&violation.code) && violation.items.iter().any(|id| new.contains(id)) {
                *found.entry(violation.code).or_insert(0) += 1;
            }
        }
        found
    }
}

fn items_of(expr: &ExprBoard, net: i32) -> Vec<ItemId> {
    let copper = Lset::all_cu_mask(expr.board.copper_layer_count);
    let mut items = Vec::new();
    for_each_geometry_item(expr, &[PCB_TRACE_T, PCB_ARC_T, PCB_VIA_T, PCB_PAD_T], copper, &mut |item| {
        if item.net(expr.board) == Some(net) {
            items.push(item);
        }
        true
    });
    items
}

fn of_net(board: &Board, net: i32) -> Board {
    let mut own = board.clone();
    own.tracks = board.tracks.iter().filter(|track| track.net() == net).cloned().collect::<Vec<_>>().into();
    for zone in &mut own.zones {
        if zone.net != net && !zone.is_rule_area {
            zone.un_fill();
        }
    }
    own
}

fn corners(track: &BoardTrack) -> [V2; 3] {
    match track {
        BoardTrack::Track(track) => [track.start, track.mid.unwrap_or(track.start), track.end],
        BoardTrack::Via(via) => [via.pos; 3],
    }
}

fn span(points: &[V2]) -> Option<(V2, V2)> {
    let first = *points.first()?;
    Some(points.iter().fold((first, first), |(low, high), point| (V2::new(low.x.min(point.x), low.y.min(point.y)), V2::new(high.x.max(point.x), high.y.max(point.y)))))
}

fn around(board: &Board, new: &HashSet<Kiid>) -> Board {
    let mut near = board.clone();
    let points: Vec<V2> = board.tracks.iter().filter(|track| new.contains(&track.uuid())).flat_map(corners).collect();
    let Some((low, high)) = span(&points) else { return near };
    near.tracks.retain(|track| {
        span(&corners(track)).is_some_and(|(first, last)| {
            last.x >= low.x.saturating_sub(REACH) && first.x <= high.x.saturating_add(REACH) && last.y >= low.y.saturating_sub(REACH) && first.y <= high.y.saturating_add(REACH)
        })
    });
    near
}

#[cfg(test)]
fn measure(board: &Board, file: &Path, project: Option<&ProjectFile>, rules: &RulesSource, net: i32, window: &Window) -> Result<i64, String> {
    let sheet = Sheet { file, project, rules: rules.clone() };
    Ok(sheet.lengths(board, net, std::slice::from_ref(window))?[0].length)
}

pub(super) fn whole_length(board: &Board, inputs: &RouterInputs, net: i32) -> i64 {
    Sheet::of(inputs).whole(board, net)
}

pub(super) fn measured(board: &Board, inputs: &RouterInputs, net: i32, window: &Window) -> Option<Measured> {
    Sheet::of(inputs).lengths(board, net, std::slice::from_ref(window)).ok()?.pop()
}

fn added(change: &BoardChange) -> Option<&BoardTrack> {
    match change {
        BoardChange::Add { item, .. } => Some(item),
        _ => None,
    }
}

fn applied(board: &Board, changes: &[BoardChange]) -> Board {
    let mut result = board.clone();
    result.tracks.extend(changes.iter().filter_map(added).cloned());
    result
}

pub(super) fn open_edges(board: &Board, net: i32) -> usize {
    ConnectivityData::build(&mut of_net(board, net)).unconnected_edges().iter().filter(|edge| edge.net == net).count()
}

fn ids(changes: &[BoardChange]) -> HashSet<Kiid> {
    changes.iter().filter_map(added).map(BoardTrack::uuid).collect()
}

fn run_of(track: &Track) -> i64 {
    f64::from(track.end.x - track.start.x).hypot(f64::from(track.end.y - track.start.y)) as i64
}

struct Copper {
    layer: Option<PcbLayerId>,
    ends: [V2; 2],
    width: i32,
}

fn own_copper(board: &Board, net: i32) -> Vec<Copper> {
    let mut copper = Vec::new();
    for item in board.tracks.iter().filter(|track| track.net() == net) {
        match item {
            BoardTrack::Track(track) => {
                let points = [Some(track.start), track.mid, Some(track.end)];
                let points: Vec<V2> = points.into_iter().flatten().collect();
                copper.extend(points.windows(2).map(|pair| Copper { layer: Some(track.layer), ends: [pair[0], pair[1]], width: track.width }));
            }
            BoardTrack::Via(via) => copper.push(Copper { layer: None, ends: [via.pos; 2], width: via.width(via.padstack.drill.start) }),
        }
    }
    for pad in board.footprints.iter().flat_map(|footprint| footprint.pads.iter()).filter(|pad| pad.net == net) {
        let layers = pad.padstack.layer_set.cu_stack();
        let Some(&first) = layers.first() else { continue };
        let size = pad.padstack.copper_layer(first).shape.size;
        copper.push(Copper { layer: (layers.len() == 1).then_some(first), ends: [pad.pos; 2], width: size.x.min(size.y) });
    }
    copper
}

fn joined(copper: &[Copper], from: usize, to: usize) -> bool {
    let limit = 4.0 * f64::from(copper[from].width.min(copper[to].width));
    let mut frontier: Vec<(V2, f64)> = copper[from].ends.iter().map(|&end| (end, 0.0)).collect();
    let mut walked: Vec<(V2, f64)> = Vec::new();
    while let Some((at, so_far)) = frontier.pop() {
        let [a, b] = copper[to].ends;
        if copper[to].ends.contains(&at) || a == b && apart(at, a) <= f64::from(copper[to].width) / 2.0 {
            return true;
        }
        if walked.iter().any(|&(point, shorter)| point == at && shorter <= so_far) {
            continue;
        }
        walked.push((at, so_far));
        for piece in copper {
            let [a, b] = piece.ends;
            let next = if a == at { b } else if b == at { a } else { continue };
            let reached = so_far + apart(a, b);
            if next != at && reached <= limit {
                frontier.push((next, reached));
            }
        }
    }
    false
}

fn self_touches(board: &Board, net: i32) -> usize {
    let copper = own_copper(board, net);
    let mut found = 0;
    for (index, one) in copper.iter().enumerate() {
        for (other, two) in copper.iter().enumerate().skip(index + 1) {
            let level = one.layer.is_none() || two.layer.is_none() || one.layer == two.layer;
            let reach = i64::from(one.width + two.width) / 2;
            if level && Seg::new(one.ends[0], one.ends[1]).squared_distance_seg(&Seg::new(two.ends[0], two.ends[1])) < reach * reach && !joined(&copper, index, other) {
                found += 1;
            }
        }
    }
    found
}

fn on_routed(track: &Track, routed: &[BoardChange]) -> bool {
    routed.iter().filter_map(added).any(|item| match item {
        BoardTrack::Track(base) if base.mid.is_none() && base.layer == track.layer => {
            [track.start, track.end].iter().all(|&point| Seg::new(base.start, base.end).distance(point) <= 2)
        }
        _ => false,
    })
}

fn stretches(changes: &[BoardChange], routed: &[BoardChange], net: i32, measured: &HashSet<Kiid>) -> Vec<Track> {
    let mut found: Vec<Track> = changes
        .iter()
        .filter_map(added)
        .filter_map(|item| match item {
            BoardTrack::Track(track) if track.net == net && track.mid.is_none() && run_of(track) >= MIN_STRETCH && measured.contains(&track.uuid) && on_routed(track, routed) => Some(track.clone()),
            _ => None,
        })
        .collect();
    found.sort_by_key(|track| (Reverse(run_of(track)), track.layer.0, track.start.x, track.start.y, track.end.x, track.end.y));
    found.truncate(STRETCHES);
    found
}

fn same_copper(a: &BoardTrack, b: &BoardTrack) -> bool {
    match (a, b) {
        (BoardTrack::Track(a), BoardTrack::Track(b)) => {
            let ends = (a.start == b.start && a.end == b.end) || (a.start == b.end && a.end == b.start);
            ends && a.mid == b.mid && a.width == b.width && a.layer == b.layer && a.net == b.net
        }
        (BoardTrack::Via(a), BoardTrack::Via(b)) => a.pos == b.pos && a.net == b.net && a.padstack == b.padstack,
        _ => false,
    }
}

struct Attempt<'a> {
    board: &'a Board,
    inputs: &'a RouterInputs,
    stretch: &'a Track,
    side: f64,
    amplitude: Option<i32>,
}

impl Attempt<'_> {
    fn place(&self, scratch: &Board, current: &[BoardChange], ask: i64) -> Result<(Vec<BoardChange>, i64), String> {
        let (start, end) = (self.stretch.start, self.stretch.end);
        let (dx, dy) = (f64::from(end.x - start.x), f64::from(end.y - start.y));
        let length = dx.hypot(dy);
        let (ux, uy) = (dx / length, dy / length);
        let along = |distance: f64, sideways: f64| {
            V2::new((f64::from(start.x) + ux * distance - uy * sideways).round() as i32, (f64::from(start.y) + uy * distance + ux * sideways).round() as i32)
        };
        let options = PlaceOptions { override_custom_rules: Some(true), target_length: Some(ask), max_amplitude: self.amplitude, ..PlaceOptions::default() };
        let placed = pcb_tuning_pattern::place(
            scratch,
            self.inputs.project_file(),
            self.inputs.rules(),
            self.inputs.auto_track_width(),
            self.stretch,
            TuningMode::Single,
            along(END_INSET, 0.0),
            along(length - END_INSET, self.side * SIDE_OFFSET),
            &options,
        )?;
        let reported = placed.generator.pattern.tuning_length;

        let mut next = current.to_vec();
        let mut taken = Vec::new();
        for change in placed.changes {
            match change {
                PatternChange::Remove(id) => match next.iter().position(|change| added(change).is_some_and(|item| item.uuid() == id)) {
                    Some(at) => {
                        next.remove(at);
                    }
                    None => taken.push(id),
                },
                PatternChange::Add { item, .. } => next.push(BoardChange::Add { item, group: None }),
            }
        }
        for id in taken {
            let original = self.board.tracks.iter().find(|track| track.uuid() == id);
            let restored = original.and_then(|original| next.iter().position(|change| added(change).is_some_and(|item| same_copper(item, original))));
            match restored {
                Some(at) => {
                    next.remove(at);
                }
                None => return Err("the meander would change a track that was there".to_string()),
            }
        }
        Ok((next, reported))
    }
}

fn mm(length: i64) -> String {
    format!("{:.3} mm", length as f64 / 1e6)
}

fn too_long<'a>(windows: &'a [Window], found: &[Measured]) -> Option<(&'a Window, i64, i64)> {
    windows.iter().zip(found).find_map(|(window, found)| window.max.filter(|&max| found.length > max).map(|max| (window, found.length, max)))
}

fn too_short(windows: &[Window], found: &[Measured]) -> Option<(usize, i64)> {
    windows.iter().zip(found).enumerate().find_map(|(at, (window, found))| window.min.filter(|&min| found.length < min).map(|min| (at, min)))
}

pub(super) fn tune(board: &Board, inputs: &RouterInputs, laid: &[BoardChange], net: i32, windows: &[Window], job: &Job) -> Result<Tuned, String> {
    if laid.iter().any(|change| added(change).is_none()) {
        return Err("tuning takes only the copper that the run added".to_string());
    }
    if windows.is_empty() {
        return Err("tuning needs a length window".to_string());
    }
    let _deterministic = time_limit::deterministic();
    let sheet = Sheet::of(inputs);
    let routed = applied(board, laid);
    let (windows, mut found): (Vec<_>, Vec<_>) = match sheet.lengths(&routed, net, windows) {
        Ok(found) => (windows.to_vec(), found),
        Err(_) => windows.iter().filter_map(|window| {
            let measured = sheet.lengths(&routed, net, std::slice::from_ref(window)).ok()?.pop()?;
            Some((window.clone(), measured))
        }).unzip(),
    };
    if windows.is_empty() {
        return Err("no length rule matches the copper of the net".to_string());
    }
    let windows = windows.as_slice();
    let measurement_base = OnceCell::new();
    let measured = |changes: &[BoardChange]| {
        let base = measurement_base.get_or_init(|| of_net(board, net));
        sheet.lengths(&applied(base, changes), net, windows)
    };

    let mut current = laid.to_vec();
    if let Some((window, length, max)) = too_long(windows, &found) {
        return Ok(Tuned::Long { reason: format!("the routed length is {} and rule '{}' allows at most {}", mm(length), window.rule, mm(max)) });
    }
    let open = OnceCell::new();
    let before = OnceCell::new();
    let touched = OnceCell::new();
    let mut reason = format!("no straight stretch of at least {} was laid", mm(MIN_STRETCH));
    let clean = |changes: &[BoardChange]| -> Result<(), String> {
        let result = applied(board, changes);
        let remaining = open_edges(&result, net);
        if remaining > 0 && remaining > *open.get_or_init(|| open_edges(&routed, net)) {
            return Err("the meander would break the connection".to_string());
        }
        if self_touches(&result, net) > *touched.get_or_init(|| self_touches(&routed, net)) {
            return Err("the meander would cross copper of its own net".to_string());
        }
        let violations = sheet.violations(&result, &ids(changes));
        if violations.is_empty() {
            return Ok(());
        }
        let baseline = before.get_or_init(|| sheet.violations(&routed, &ids(laid)));
        match violations.into_iter().find(|(code, count)| *count > baseline.get(code).copied().unwrap_or(0)) {
            Some((code, _)) => Err(format!("the meander would break a design rule: {}", code.title())),
            None => Ok(()),
        }
    };

    let reached = |mut changes: Vec<BoardChange>| {
        crate::pcb::sort::stable_sort_by_less(&mut changes, &|a, b| {
            crate::pcb::track::cmp_tracks(&added(a).expect("tuned track"), &added(b).expect("tuned track"))
        });
        let fits = |changes: &[BoardChange]| paths::within_limits(&sheet, board, changes, net, windows, job);
        if fits(&changes) || !job.cancelled() && paths::separate_at_pads(board, &mut changes, net) && fits(&changes) && clean(&changes).is_ok() {
            Tuned::Reached { changes }
        } else {
            Tuned::Short { reason: "could not verify the length for every path through the track junctions".to_string() }
        }
    };
    if too_short(windows, &found).is_none() {
        return Ok(reached(current));
    }
    let clearance = BoardDesignSettings::load(inputs.project_file(), board).min_clearance;
    'pattern: for _ in 0..PATTERNS * windows.len() {
        if job.cancelled() {
            break;
        }
        let Some((target, min)) = too_short(windows, &found) else { break };
        let window = &windows[target];
        let aim = window.max.map_or(min + MIN_GAIN, |max| min + (max - min) / 2);
        let length = found[target].length;
        if !window.rule.is_empty() {
            for margin in [0, clearance] {
                let Some(next) = folds::propose(board, &current, laid, net, &found[target], min..=aim, margin, job) else { break };
                let Ok(after) = measured(&next) else { break };
                if after[target].length < min || too_long(windows, &after).is_some()
                    || found.iter().zip(&after).any(|(was, is)| is.length + MIN_GAIN < was.length)
                {
                    break;
                }
                if clean(&next).is_ok() {
                    current = next;
                    found = after;
                    continue 'pattern;
                }
            }
        }
        let scratch = OnceCell::new();
        let mut best: Option<(Vec<BoardChange>, Vec<Measured>)> = None;
        'search: for stretch in stretches(&current, laid, net, &found[target].items) {
            for side in [1.0, -1.0] {
                for amplitude in AMPLITUDES {
                    if job.cancelled() {
                        break 'search;
                    }
                    let scratch = scratch.get_or_init(|| {
                        let mut scratch = board.clone();
                        scratch.tracks = current.iter().filter_map(added).chain(board.tracks.iter()).cloned().collect::<Vec<_>>().into();
                        scratch
                    });
                    let attempt = Attempt { board, inputs, stretch: &stretch, side, amplitude };
                    let mut ask = aim;
                    for _ in 0..AIMS {
                        let (next, reported) = match attempt.place(scratch, &current, ask) {
                            Ok(placed) => placed,
                            Err(why) => {
                                reason = why;
                                break;
                            }
                        };
                        let after = match measured(&next) {
                            Ok(after) => after,
                            Err(why) => {
                                reason = why;
                                break;
                            }
                        };
                        let reached = after[target].length;
                        let corrected = aim + reported - reached;
                        let over = window.max.is_some_and(|max| reached > max);
                        if over || reached < length + MIN_GAIN {
                            reason = if over { format!("the shortest meander that fits makes {}", mm(reached)) } else { format!("a meander adds under {}", mm(MIN_GAIN)) };
                            if (corrected - ask).abs() < MIN_GAIN {
                                break;
                            }
                            ask = corrected;
                            continue;
                        }
                        if let Some((other, ..)) = too_long(windows, &after) {
                            reason = format!("the meander would make rule '{}' too long", other.rule);
                            break;
                        }
                        if let Some((other, ..)) = windows.iter().zip(found.iter().zip(&after)).find(|(_, (was, is))| is.length + MIN_GAIN < was.length) {
                            reason = format!("the meander would take length from rule '{}'", other.rule);
                            break;
                        }
                        if let Err(why) = clean(&next) {
                            reason = why;
                            break;
                        }
                        if reached >= min {
                            best = Some((next, after));
                            break 'search;
                        }
                        let nearly = min - reached <= CLOSE;
                        if best.as_ref().is_none_or(|(_, kept)| reached > kept[target].length) {
                            best = Some((next, after));
                        }
                        if !nearly {
                            break;
                        }
                        ask = corrected;
                    }
                }
                if best.is_some() {
                    break 'search;
                }
            }
        }
        let Some((next, after)) = best else { break };
        current = next;
        found = after;
    }
    Ok(match too_short(windows, &found) {
        None => reached(current),
        Some((target, _)) if windows[target].rule.is_empty() => Tuned::Short { reason },
        Some((target, min)) => {
            let length = found[target].length;
            Tuned::Short { reason: format!("{} short of rule '{}': {reason}", mm(min - length), windows[target].rule) }
        }
    })
}

#[cfg(test)]
mod tests;
