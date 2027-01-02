use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use super::pcb_route_intent::DesignIntent;
use super::pcb_route_fix::{FailureKind, kind_of};
use serde_json::{json, Value};

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::{Item, ItemRef};
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::pad::Pad;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::track::BoardTrack;
use crate::router::pns_counters::{self, Counter};
use crate::router::pns_kicad_iface::{net_handle, BoardChange};
use crate::router::pns_routing_settings::PnsMode;
use crate::router::pns_via::ViaType;
use crate::router::router_tool::{LayerEvent, RouterTool};
use crate::router::time_limit;

use super::args::Args;
pub(super) use super::pcb_route_contract::AUTOROUTE;
use super::job::{Job, Phase, Stop};

mod checkpoint;
mod quality;
mod costs;
pub(super) mod contact_width;
pub(in crate::core) mod draft;
pub(super) mod dfm;
mod one_by_one;
mod power;
mod pocket;
mod escapes;
mod promote;
mod retry;
mod reroute;
pub(in crate::core) mod rejoin;
mod stitch;
pub(super) mod planes;
pub(super) use {checkpoint::{Checked, Checkpoints}, planes::ClockRoom};
use one_by_one::joined;
use super::pcb_route_mesh::blind::Blind;
use super::pcb_autoroute::selected_items;
use super::pcb_route_close::{close_lengths, length_windows, lowered, read_spec};
use super::pcb_route_connect::{field_route, FieldStats, STOPPED};
use super::pcb_route_couple::{Group, groups, match_lengths, route_group};
use super::pcb_route_field::Bias;
use super::pcb_route_pairs::PairLeg;
use super::pcb_route_check::{ReadBack, settle};
use super::pcb_route_report::{AutorouteReport, Verified, added_length, not_tried, phase_times, vias_in};
use super::pcb_route_plan::{Skipped, end_name, skipped};
use super::pcb_route_spec::{Spec, Window};
use super::pcb_route_explain::explain;
use super::pcb_route_limits::{Limit, ViaBan, apart, apply_to_board, built_on, limit, narrowed, refuse, written};
use super::pcb_route_verify::{BaseFills, Breach, Remedy, breaches, warnings};
use super::pcb_route::RouterInputs;
use super::CommandError;

pub(super) struct Worlds<'a> {
    pub(super) tool: RouterTool,
    inputs: &'a RouterInputs,
    base: Board,
    pub(super) job: &'a Job,
    pub(super) kept: Vec<BoardChange>,
    untouchable: HashSet<Kiid>,
    force_rebuild: bool,
    forced_rebuilds: usize,
    pub(super) rebuilt: bool,
    pub(super) rules: Option<&'a RefCell<Spec>>,
}

impl<'a> Worlds<'a> {
    pub(super) fn new(mut tool: RouterTool, inputs: &'a RouterInputs, base: Board, job: &'a Job) -> Worlds<'a> {
        tool.keep_vias_at_board_minimum(true);
        Worlds { tool, inputs, base, job, kept: Vec::new(), untouchable: HashSet::new(), force_rebuild: false, forced_rebuilds: 0, rebuilt: false, rules: None }
    }

    pub(super) fn keep(&mut self, changes: &[BoardChange]) -> Result<(), String> {
        if changes.iter().any(|change| replaces(change, &self.untouchable)) {
            self.tool.abort();
            self.rebuild()?;
            return Err("it would change a track that was there".to_string());
        }
        self.kept.extend_from_slice(changes);
        if self.force_rebuild && !changes.is_empty() {
            self.rebuild()?;
            self.forced_rebuilds += 1;
            return Ok(());
        }
        if self.tool.committed(changes) {
            return Ok(());
        }
        self.rebuild()
    }

    pub(super) fn clean(&mut self) -> Result<(), String> {
        self.tool.abort();
        if self.tool.idle() || self.tool.discard_commits() {
            return Ok(());
        }
        self.rebuild()
    }

    pub(super) fn forget(&mut self, changes: &[BoardChange]) -> Result<(), String> {
        self.tool.abort();
        self.kept.truncate(self.kept.len().saturating_sub(changes.len()));
        self.rebuild()
    }

    pub(super) fn reset(&mut self, kept: Vec<BoardChange>) -> Result<(), String> {
        self.tool.abort();
        self.kept = kept;
        self.rebuild()
    }

    pub(super) fn discard(&mut self) -> Result<(), String> {
        self.tool.abort();
        self.rebuild()
    }

    pub(super) fn rebuild(&mut self) -> Result<(), String> {
        let mut board = self.base.clone();
        apply_to_board(&mut board, &self.kept);
        self.tool = self.inputs.build(&board).map_err(|error| error.to_string())?;
        self.tool.use_command_settings();
        self.tool.keep_vias_at_board_minimum(true);
        self.rebuilt = true;
        Ok(())
    }
}

const WORK_PER_CONNECTION: u64 = 1_500_000;
const RIP_REACH: f64 = 1_000_000.0;
const RIPS_PER_NECK: usize = 2;
const LONG_CONNECTION: i64 = 20_000_000;
pub(super) const PAD_ERROR: i32 = 5_000;
const SITE_GRID: i32 = 250_000;
const SITE_STEPS: i32 = 8;
const SITE_SPACING: i32 = 750_000;
const SITES_PER_END: usize = 3;

#[derive(Clone, Copy)]
pub(super) struct Connection {
    pub(super) net: i32,
    pub(super) source: ItemRef,
    pub(super) target: ItemRef,
    pub(super) from: V2,
    pub(super) to: V2,
    pub(super) length: i64,
}

#[derive(Clone, Copy)]
struct Hop {
    at: V2,
    to: PcbLayerId,
}

#[derive(Clone, Copy)]
struct Variant {
    layer: PcbLayerId,
    hops: [Option<Hop>; 2],
}

#[derive(Clone)]
pub(super) struct Layers {
    pub(super) source: Vec<PcbLayerId>,
    pub(super) target: Vec<PcbLayerId>,
    pub(super) middle: Vec<PcbLayerId>,
    pub(super) planes: Vec<PcbLayerId>,
    pub(super) vias: bool,
    pub(super) bias: Option<Bias>,
    pub(super) avoid_pour: Option<i32>,
}

#[derive(Clone, PartialEq)]
pub(super) struct Entry {
    pub(super) of: Vec<usize>,
    pub(super) changes: Vec<BoardChange>,
    pub(super) narrowed: Option<Value>,
}

fn replaces(change: &BoardChange, existing: &HashSet<Kiid>) -> bool {
    match change {
        BoardChange::Remove(uuid) => existing.contains(uuid),
        BoardChange::Modify(item) => existing.contains(&item.uuid()),
        _ => false,
    }
}

fn near(changes: &[BoardChange], at: V2) -> bool {
    changes.iter().any(|change| match change {
        BoardChange::Add { item: BoardTrack::Track(track), .. } => (crate::geom::seg::Seg::new(track.start, track.end).squared_distance(at) as f64).sqrt() < RIP_REACH + f64::from(track.width),
        BoardChange::Add { item: BoardTrack::Via(via), .. } => f64::from(via.pos.x - at.x).hypot(f64::from(via.pos.y - at.y)) < RIP_REACH + f64::from(via.width(crate::pcb::layer::F_CU)),
        _ => false,
    })
}

fn neck_point(neck: &Value) -> Option<V2> {
    Some(V2::new(neck["at"][0].as_i64()? as i32, neck["at"][1].as_i64()? as i32))
}

pub(super) fn rippable(log: &[Entry], neck: V2) -> Vec<usize> {
    let mut ripped = Vec::new();
    for (slot, entry) in log.iter().enumerate().rev() {
        if ripped.len() == RIPS_PER_NECK {
            break;
        }
        if entry.of.len() == 1 && near(&entry.changes, neck) {
            ripped.push(slot);
            if built_on(log, &ripped) {
                ripped.pop();
            }
        }
    }
    ripped
}

#[allow(clippy::too_many_arguments)]
fn reroute_around(worlds: &mut Worlds, board: &Board, plan: &Plan, layers: &[Layers], index: usize, neck: V2, log: &mut Vec<Entry>, stats: &mut FieldStats) -> Result<bool, String> {
    let ripped = rippable(log, neck);
    if ripped.is_empty() {
        return Ok(false);
    }
    let all = |log: &[Entry]| log.iter().flat_map(|entry| entry.changes.clone()).collect::<Vec<_>>();
    let before = all(log);
    let mut trial: Vec<Entry> = Vec::new();
    let mut again: Vec<usize> = Vec::new();
    for (slot, entry) in log.iter().enumerate() {
        if ripped.contains(&slot) {
            again.extend(&entry.of);
        } else {
            trial.push(Entry { of: entry.of.clone(), changes: entry.changes.clone(), narrowed: entry.narrowed.clone() });
        }
    }
    worlds.reset(all(&trial))?;
    let name = |index: usize| plan.net_names[plan.connections[index].net as usize].clone();
    for next in std::iter::once(index).chain(again.clone()) {
        if worlds.job.cancelled() {
            worlds.reset(before)?;
            return Ok(false);
        }
        match try_connection(worlds, board, &plan.connections[next], &layers[next], plan, PnsMode::Walkaround, stats) {
            Ok(changes) => trial.push(Entry { of: vec![next], changes, narrowed: stats.narrowing.take() }),
            Err(why) => {
                stats.rips.push(json!({ "for": name(index), "ripped": again.iter().map(|&index| name(index)).collect::<Vec<_>>(), "kept": false, "stopped_at": name(next), "reason": why }));
                worlds.reset(before)?;
                return Ok(false);
            }
        }
    }
    stats.rips.push(json!({ "for": name(index), "ripped": again.iter().map(|&index| name(index)).collect::<Vec<_>>(), "kept": true }));
    stats.ripped += ripped.len();
    *log = trial;
    Ok(true)
}

fn connections(board: &Board, edges: &[crate::pcb::connectivity::UnconnectedEdge], nets: &Option<BTreeSet<i32>>, items: &[ItemRef]) -> Vec<Connection> {
    let mut found: Vec<Connection> = edges
        .iter()
        .filter(|edge| planes::drop_ends(board,edge.source,edge.target).is_some() || (!matches!(edge.source, ItemRef::Zone(_) | ItemRef::Shape(_)) && !matches!(edge.target, ItemRef::Zone(_) | ItemRef::Shape(_))))
        .filter(|edge| nets.as_ref().is_none_or(|nets| nets.contains(&edge.net)))
        .filter(|edge| items.is_empty() || items.contains(&edge.source) || items.contains(&edge.target))
        .map(|edge| {
            if let Some((source,index)) = planes::drop_ends(board,edge.source,edge.target) {
                let (from,to) = if edge.source == source {(edge.source_pos,edge.target_pos)} else {(edge.target_pos,edge.source_pos)};
                return Connection { net:edge.net,source,target:ItemRef::Zone(index),from,to,length:(to-from).euclidean_norm().min(1_500_000) as i64 };
            }
            let delta = edge.target_pos - edge.source_pos;
            let length = i64::from(delta.x).abs() + i64::from(delta.y).abs();
            Connection { net: edge.net, source: edge.source, target: edge.target, from: edge.source_pos, to: edge.target_pos, length }
        })
        .collect();
    let key = |c: &Connection| (c.length, c.net, c.from.x, c.from.y, c.to.x, c.to.y);
    found.sort_by_key(key);
    found
}

pub(super) fn layers_of(board: &Board, item: ItemRef) -> Vec<PcbLayerId> {
    let set = board.item_layer_set(item);
    board.enabled_layers.cu_stack().into_iter().filter(|layer| set.contains(*layer)).collect()
}

pub(super) fn search_layers(board: &Board) -> Vec<PcbLayerId> {
    let mut found: Vec<(usize, PcbLayerId)> = board
        .enabled_layers
        .cu_stack()
        .into_iter()
        .map(|layer| (board.tracks.iter().filter(|track| matches!(track, BoardTrack::Track(track) if track.layer == layer)).count(), layer))
        .collect();
    found.sort_by_key(|&(tracks, layer)| (tracks, layer.0));
    found.into_iter().map(|(_, layer)| layer).collect()
}

fn direct_variants(layers: &Layers) -> impl Iterator<Item = Variant> + '_ {
    layers.source.iter().filter(|layer| layers.target.contains(layer)).map(|&layer| Variant { layer, hops: [None, None] })
}

fn free_sites(plan:&Plan, tool: &mut RouterTool, ban: &ViaBan, near: V2, toward: V2, net: i32, diameter: i32, drill: i32, ends: &[&Pad]) -> Vec<V2> {
    let mut sites = Vec::new();
    for dx in -SITE_STEPS..=SITE_STEPS {
        for dy in -SITE_STEPS..=SITE_STEPS {
            let at = V2::new(near.x + dx * SITE_GRID, near.y + dy * SITE_GRID);
            let cost = f64::from(at.x - toward.x).hypot(f64::from(at.y - toward.y)) + f64::from(dx * SITE_GRID).hypot(f64::from(dy * SITE_GRID));
            sites.push((cost.round() as i64 + if plan.dfm { i64::from(plan.keepouts.extra(at)) * 50_000 } else { 0 }, at.x, at.y));
        }
    }
    sites.sort_unstable();
    let mut taken: Vec<V2> = Vec::new();
    for (_, x, y) in sites {
        let at = V2::new(x, y);
        let in_a_pad = ends.iter().any(|pad| pad.hit_test(at, diameter / 2, PAD_ERROR));
        if in_a_pad || taken.iter().any(|before| (before.x - at.x).abs().max((before.y - at.y).abs()) < SITE_SPACING) || !ban.clear(at) || !tool.via_free(at, net_handle(net), diameter, drill) {
            continue;
        }
        taken.push(at);
        if taken.len() == SITES_PER_END {
            break;
        }
    }
    taken
}

fn hop_variants(plan:&Plan, tool: &mut RouterTool, laid: &[BoardChange], board: &Board, connection: &Connection, layers: &Layers) -> Vec<Variant> {
    let (Some(&from_layer), Some(&to_layer)) = (layers.source.first(), layers.target.first()) else { return Vec::new() };
    tool.reset_sizes();
    tool.set_active_layer(from_layer);
    if tool.start(connection.from, net_handle(connection.net)).is_err() {
        tool.abort();
        return Vec::new();
    }
    let (_, diameter, drill) = tool.route_sizes();
    tool.abort();
    let ban = ViaBan::of(board, laid, diameter, drill, tool.hole_to_hole_min());
    let ends: Vec<&Pad> = [connection.source, connection.target]
        .into_iter()
        .filter_map(|item| match board.item(item) {
            Item::Pad(pad) => Some(pad),
            _ => None,
        })
        .collect();
    let near_end = free_sites(plan,tool, &ban, connection.to, connection.from, connection.net, diameter, drill, &ends);
    let near_start = free_sites(plan,tool, &ban, connection.from, connection.to, connection.net, diameter, drill, &ends);
    let mut found = Vec::new();
    if direct_variants(layers).next().is_none() {
        found.extend(near_end.iter().chain(&near_start).map(|&at| Variant { layer: from_layer, hops: [Some(Hop { at, to: to_layer }), None] }));
    }
    for (first, second) in [(0, 0), (1, 1), (0, 1), (1, 0)] {
        let (Some(&a), Some(&b)) = (near_start.get(first), near_end.get(second)) else { continue };
        if apart(a, b) < f64::from(drill + ban.gap) {
            continue;
        }
        found.extend(layers.middle.iter().filter(|&&middle| middle != from_layer && middle != to_layer).map(|&middle| Variant { layer: from_layer, hops: [Some(Hop { at: a, to: middle }), Some(Hop { at: b, to: to_layer })] }));
    }
    if connection.length > LONG_CONNECTION {
        found.sort_by_key(|variant| variant.hops[1].is_none());
    }
    found
}

fn start_variant(tool: &mut RouterTool, connection: &Connection, variant: &Variant) -> Result<(), String> {
    tool.set_active_layer(variant.layer);
    tool.start(connection.from, net_handle(connection.net)).map_err(|failure| failure.reason)
}

fn finish_variant(tool: &mut RouterTool, connection: &Connection, variant: &Variant) -> Result<(), String> {
    for hop in variant.hops.iter().flatten() {
        tool.move_to(hop.at);
        if let Some(failure) = tool.head_failure() {
            return Err(failure.reason);
        }
        tool.layer_event(LayerEvent::Via { via_type: ViaType::Through, select_layer: Some(hop.to) }).map_err(|failure| failure.reason)?;
        tool.fix(hop.at);
    }
    tool.route_to(connection.to).map_err(|failure| failure.reason)
}

fn no_pad_layer(board: &Board, connection: &Connection, layers: &Layers, plan: &Plan) -> Option<String> {
    [(connection.source, &layers.source), (connection.target, &layers.target)].into_iter().find_map(|(item, left)| {
        let own = layers_of(board, item);
        if !left.is_empty() || own.is_empty() || own.iter().any(|&layer| plan.allows(connection.net, layer)) {
            return None;
        }
        let why = if plan.protect.off_power(&own).is_some() { "layers leaves out every copper layer of" } else { "tracks may not go on a power layer, and no other layer has copper of" };
        Some(format!("NoPadLayer: {why} {}", end_name(board, item)))
    })
}

fn try_connection(worlds: &mut Worlds, board: &Board, connection: &Connection, layers: &Layers, plan: &Plan, mode: PnsMode, stats: &mut FieldStats) -> Result<Vec<BoardChange>, String> {
    if let Some(reason) = no_pad_layer(board, connection, layers, plan) {
        return Err(reason);
    }
    if planes::is_drop(connection) {
        return planes::drop_to_plane(worlds, board, connection, layers, plan, None);
    }
    let vias = layers.vias;
    let work_start = pns_counters::get(Counter::CollisionPairs);
    let mut reason = "the connection has no layer to route on".to_string();
    let mut by_field = None;
    if worlds.job.cancelled() {
        return Err(STOPPED.to_string());
    }
    if plan.field && mode == PnsMode::Walkaround {
        match field_route(worlds, board, connection, layers, plan, stats) {
            Ok(changes) => return Ok(changes),
            Err(why) if why == STOPPED => return Err(why),
            Err(why) => by_field = Some(why),
        }
    }
    if !plan.variants || layers.avoid_pour.is_some() {
        return Err(by_field.unwrap_or(reason));
    }
    let mut queue: VecDeque<Variant> = direct_variants(layers).collect();
    let mut hops_left = vias;
    loop {
        if worlds.job.cancelled() {
            return Err(STOPPED.to_string());
        }
        let Some(variant) = queue.pop_front() else {
            if !std::mem::take(&mut hops_left) {
                break;
            }
            queue.extend(hop_variants(plan,&mut worlds.tool, &worlds.kept, board, connection, layers));
            worlds.clean()?;
            continue;
        };
        if pns_counters::get(Counter::CollisionPairs) - work_start > WORK_PER_CONNECTION {
            return Err(by_field.unwrap_or_else(|| format!("{reason}; the search budget is spent")));
        }
        worlds.tool.reset_sizes();
        worlds.tool.set_mode(mode);
        let chosen = worlds.tool.size_choice();
        if let Some(intent) = plan.net_intent(connection.net).filter(|i| i.min_width_nm.is_some() || i.width_nm.is_some()) {
            let sizes = worlds.rules.expect("a planned connection has a spec").borrow_mut().sizes(connection.net, variant.layer, connection.from);
            let width = intent.width(sizes.width).max(worlds.tool.board_min_track_width());
            worlds.tool.change_sizes(|choice| {
                choice.use_custom_sizes(Some(width), None, None);
                choice.use_connected_track_width = false;
            });
        }
        let attempt = start_variant(&mut worlds.tool, connection, &variant).and_then(|()| finish_variant(&mut worlds.tool, connection, &variant));
        worlds.tool.change_sizes(|choice| *choice = chosen);
        match attempt {
            Ok(()) => {
                let changes = worlds.tool.take_changes();
                if plan.map.penalty(plan,connection.net,false,None).is_some_and(|plane| plane.crosses(&changes,connection.net)) {
                    reason = "PlaneSplit: crossing a gap in the reference plane".into();
                    worlds.discard()?;
                    continue;
                }
                worlds.keep(&changes)?;
                return Ok(changes);
            }
            Err(why) => {
                reason = why;
                worlds.clean()?;
            }
        }
    }
    Err(by_field.unwrap_or(reason))
}

fn octile_length(from: V2, to: V2) -> i64 {
    let (dx, dy) = (i64::from((to.x - from.x).abs()), i64::from((to.y - from.y).abs()));
    dx.max(dy) + dx.min(dy) * 41_421 / 100_000
}

#[derive(Clone)]
pub(super) struct Plan {
    pub(super) repair: Option<super::pcb_route_repair::Scope>,
    pub(super) experiment: super::pcb_route_field::Experiment,
    pub(super) directions: crate::pcb::layer_direction::TrackDirections,
    pub(super) windows: BTreeMap<i32, Vec<Window>>,
    pub(super) intent: Option<Arc<DesignIntent>>,
    pub(super) map: Arc<planes::PlaneMap>,
    pub(super) keepouts: Arc<dfm::keepouts::Keepouts>,
    pub(super) dfm: bool,
    pub(super) plane_cost: bool, pub(super) clock_room: ClockRoom,
    pub(super) prepared: usize,
    pub(super) connections: Vec<Connection>,
    pub(super) layers_for: Vec<Layers>,
    pub(super) searched: Vec<PcbLayerId>,
    pub(super) net_names: Vec<String>,
    pub(super) vias: bool, pub(super) blinds: Vec<Blind>,
    pub(super) pairs: bool,
    pub(super) fixed_mates: BTreeSet<i32>,
    pub(super) shove: bool,
    pub(super) second_pass: bool,
    pub(super) first_nets: BTreeSet<i32>,
    retry: bool,
    pub(super) protect: super::pcb_route_protect::Protect,
    pub(super) plane_nets: BTreeSet<i32>,
    explain: bool,
    pub(super) timing: bool,
    pub(super) field: bool,
    variants: bool,
    pub(super) via_cost: i64,
    pub(super) pair_via_cost: i64,
    pub(super) retry_max: Option<i64>,
    pub(super) skew: Option<i64>,
    pub(super) file: PathBuf,
    pub(super) skipped: Vec<Skipped>,
    pub(super) full_check: bool,
    pub(super) whole: bool,
}

impl Plan {
    fn in_order(&self, order: &[usize]) -> Plan {
        Plan { connections: order.iter().map(|&index| self.connections[index]).collect(), layers_for: order.iter().map(|&index| self.layers_for[index].clone()).collect(), ..self.clone() }
    }

    #[cfg(test)]
    pub(super) fn read(board: &Board, file: &std::path::Path, args: &Args) -> Result<Plan, CommandError> {
        Self::read_with_cuts(board, file, args, None, None)
    }

    pub(super) fn read_with_cuts(board: &Board, file: &std::path::Path, args: &Args, repair: Option<(&super::pcb_route_repair::Scope, &Board)>, intent: Option<&DesignIntent>) -> Result<Plan, CommandError> {
        let nets = args.opt_texts("nets").map(|_| super::pcb_route_protect::nets(board, args, "nets")).transpose()?;
        let protect = super::pcb_route_protect::Protect::read(board, args)?;
        let items = selected_items(board, args.opt_ids("items").unwrap_or(&[]))?;
        let full_check = match args.opt_text("check") {
            None | Some("full") => true,
            Some("fast") => false,
            Some(other) => return Err(CommandError::argument("check", format!("{other:?} is not a check: use full or fast"))),
        };
        let connectivity = ConnectivityData::build(&mut board.clone());
        let mut edges = connectivity.unconnected_edges();
        planes::isolated_pad_edges(board, &mut edges);
        if repair.is_none() && items.is_empty() && args.opt_json("region_mm").is_none() && (intent.is_some() || args.bool("retry")) {
            power::pair_zone_edges(board, &connectivity, intent, args.bool("retry"), &mut edges);
        }
        if let Some((scope, before)) = repair {
            scope.add_cut_edges(before, board, &connectivity, &mut edges);
        }
        if let Some(region) = args.opt_json("region_mm") {
            let bounds = super::pcb_route_protect::region(region, "region_mm")?;
            edges.retain(|edge| bounds.contains(edge.source_pos) || bounds.contains(edge.target_pos));
        }
        let connections = connections(board, &edges, &nets, &items);
        let fixed_mates = super::pcb_route_plan::fixed_mates(board, &edges, &connections, intent, args.bool("pairs") && nets.is_some());
        let skipped = skipped(board, &edges, &nets, &items);
        let middle = search_layers(board);
        let map = Arc::new(planes::PlaneMap::new(board));
        let planes = &map.planes;
        let layers_for = connections.iter().map(|connection| Layers { source: layers_of(board, connection.source), target: layers_of(board, connection.target), middle: middle.clone(), planes: planes.clone(), vias: args.bool("vias"), bias: None, avoid_pour: None }).collect();
        let plane_nets = board.zones.iter().filter(|z| items.is_empty() && args.opt_json("region_mm").is_none()
            && z.net > 0 && z.is_filled && !z.is_rule_area && nets.as_ref().is_none_or(|selected| selected.contains(&z.net))).map(|z| z.net).collect();
        Ok(Plan { fixed_mates, retry: args.bool("retry"), second_pass: false, first_nets: BTreeSet::new(), retry_max: None, plane_nets, repair: None, keepouts:Arc::new(dfm::keepouts::Keepouts::new(board)), dfm:args.bool("dfm"), windows: BTreeMap::new(), experiment: Default::default(), directions: Default::default(), intent: None, map, plane_cost:args.bool("plane_cost"), clock_room: ClockRoom::Wide, prepared:0, connections, layers_for, searched: middle, net_names: board.nets.clone(), vias: args.bool("vias"), blinds: if args.bool("vias") { Blind::read(board, args)? } else { Vec::new() }, pairs: args.bool("pairs"), shove: protect.shove_mode(), protect, explain: args.bool("explain"), timing: args.bool("timing"), field: args.bool("field"), variants: args.bool("variants"), via_cost: costs::via_cost(args), pair_via_cost: costs::via_cost(args), skew: args.opt_int("skew").map(|skew| skew.max(0)), file: file.to_path_buf(), skipped, full_check, whole: items.is_empty() && nets.is_none() && args.opt_json("region_mm").is_none() })
    }
}

#[derive(Debug, Clone)]
pub struct RoutedNet {
    pub net: i32,
    pub net_name: String,
    pub connections: usize,
    pub changes: Vec<BoardChange>,
}

#[derive(Debug, Clone)]
pub(super) struct Routed {
    pub(super) open: super::pcb_route_auto_job::Open,
    pub(super) repair: Option<crate::geom::box2::Box2I>,
    pub(super) changes: Vec<BoardChange>,
    pub(super) entries: Vec<RoutedNet>,
    pub(super) shoved: bool,
    pub(super) output: Value,
}

pub(super) struct Laid {
    pub(super) log: Vec<Entry>,
    failed: BTreeMap<usize, String>,
    passes: Vec<Value>,
    spent: BTreeMap<usize, [u64; 2]>,
    stages: BTreeMap<usize, Vec<String>>,
    necks: BTreeMap<usize, Value>,
    field: FieldStats,
    per_connection: Value,
    cut: BTreeSet<usize>,
    rebuilt: bool,
    tool: Option<RouterTool>,
}

pub(super) fn lay(plan: &Plan, base_board: &Board, inputs: &RouterInputs, tool: Option<RouterTool>, limits: &BTreeMap<usize, Limit>, before: Option<Laid>, checkpoints: &mut Checkpoints, job: &Job, rules: &RefCell<Spec>) -> Result<Laid, CommandError> {
    if before.is_none() && job.cancelled() {
        return Ok(Laid { tool, ..Laid::of(Vec::new()) });
    }
    let Plan { connections, net_names, pairs, shove, .. } = plan;
    let layers = narrowed(plan, limits);
    let mut field_stats = FieldStats::default();
    let mut necks: BTreeMap<usize, Value> = BTreeMap::new();
    let cancelled = || job.cancelled();
    let mut check = |log: &[Entry]| if !plan.second_pass { checkpoints.consider(plan, base_board, inputs, log, job) };

    let (tool, world_board) = match tool {
        Some(tool) => (tool, base_board.clone()),
        None => {
            let board = plan.world_board(base_board);
            let mut tool = inputs.build(&board)?;
            tool.use_command_settings();
            (tool, board)
        }
    };
    let mut main = Worlds::new(tool, inputs, world_board, job);
    main.rules = Some(rules);
    main.force_rebuild = plan.experiment.force_rebuild;
    main.untouchable = base_board.tracks.iter().filter(|track| !plan.movable(base_board, track)).map(BoardTrack::uuid).collect();
    let mut log: Vec<Entry> = Vec::new();
    let mut failed: BTreeMap<usize, String> = BTreeMap::new();
    let mut passes = Vec::new();
    let mut spent: BTreeMap<usize, [u64; 2]> = BTreeMap::new();
    let mut stages: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    if let Some(before) = before {
        (log, failed, spent, stages, necks, field_stats) = (before.log, before.failed, before.spent, before.stages, before.necks, before.field);
        main.reset(log.iter().flat_map(|entry| entry.changes.clone()).collect()).map_err(CommandError::Refused)?;
    }

    let mut done: BTreeSet<usize> = log.iter().flat_map(|entry| entry.of.iter().copied()).chain(failed.keys().copied()).collect();
    let mut times: Vec<u64> = Vec::new();
    let mut pair_notes = Vec::new();
    if *pairs {
        for group in groups(plan) {
            if cancelled() {
                break;
            }
            let open: Vec<usize> = group.connections.iter().copied().filter(|index| !done.contains(index) && !planes::is_drop(&connections[*index]) && !limits.get(index).is_some_and(|limit| limit.refused || limit.no_pair) && !layers[*index].source.is_empty() && !layers[*index].target.is_empty()).collect();
            if open.is_empty() || open.len() > 1 && group.nets.iter().any(|net| plan.fixed_mates.contains(net)) {
                continue;
            }
            let pair = group.nets.map(|net| net_names[net as usize].clone());
            match route_group(&mut main, base_board, plan, &layers, &Group { nets: group.nets, connections: open }, &mut field_stats) {
                Ok(entries) => {
                    for entry in entries {
                        done.extend(entry.of.iter().copied());
                        log.push(entry);
                        job.step();
                        check(&log);
                    }
                }
                Err(reason) => pair_notes.push(json!({ "pair": pair, "reason": reason })),
            }
            field_stats.neck = None;
        }
    }
    for index in (0..connections.len()).filter(|index| !done.contains(index)) {
        if cancelled() {
            break;
        }
        let limit = limits.get(&index);
        let before = pns_counters::get(Counter::CollisionPairs);
        let started = std::time::Instant::now();
        let routed = match limit {
            Some(limit) if limit.refused || layers[index].source.is_empty() || layers[index].target.is_empty() => Err(limit.because.clone()),
            _ => try_connection(&mut main, base_board, &connections[index], &layers[index], plan, PnsMode::Walkaround, &mut field_stats)
                .or_else(|reason| match limit.filter(|limit| limit.banned.len() == 1).and_then(|limit| limit.crossing) {
                    Some(crossing) if reason != STOPPED && layers[index].vias => {
                        super::pcb_route_connect::change_side(&mut main, base_board, plan, index, crossing, &mut field_stats, reason)
                    }
                    _ => Err(reason),
                })
                .map_err(|reason| match limit {
                    Some(limit) if reason != STOPPED => format!("{}; {reason}", limit.because),
                    _ => reason,
                }),
        };
        spent.entry(index).or_default()[0] += pns_counters::get(Counter::CollisionPairs) - before;
        match routed {
            Ok(changes) => log.push(Entry { of: vec![index], changes, narrowed: field_stats.narrowing.take() }),
            Err(reason) if reason == STOPPED => break,
            Err(reason) => {
                let neck = field_stats.neck.take();
                let rerouted = match neck.as_ref().and_then(neck_point) {
                    Some(at) if limit.is_none() => reroute_around(&mut main, base_board, plan, &layers, index, at, &mut log, &mut field_stats).map_err(CommandError::Refused)?,
                    _ => false,
                };
                if !rerouted {
                    stages.entry(index).or_default().push(format!("walkaround: {reason}"));
                    failed.insert(index, reason);
                    if let Some(neck) = neck {
                        necks.insert(index, neck);
                    }
                }
            }
        }
        times.push(started.elapsed().as_nanos() as u64);
        job.step();
        check(&log);
    }
    times.sort_unstable();
    let quantile = |part: usize| times.get((times.len() * part / 100).min(times.len().saturating_sub(1))).map_or(0.0, |&ns| ns as f64 / 1e6);
    let per_connection = json!({ "median_ms": quantile(50), "p95_ms": quantile(95), "max_ms": quantile(100) });
    passes.push(json!({ "pass": "walkaround", "routed": log.iter().map(|entry| entry.of.len()).sum::<usize>(), "failed": failed.len(), "pairs": pair_notes }));

    let mut cut: BTreeSet<usize> = BTreeSet::new();
    if *shove && !failed.is_empty() {
        let waiting: Vec<usize> = failed.keys().copied().filter(|index| !limits.get(index).is_some_and(|limit| limit.refused)).collect();
        let mut routed = 0;
        for (turn, &index) in waiting.iter().enumerate() {
            if cancelled() {
                cut.extend(&waiting[turn..]);
                break;
            }
            let before = pns_counters::get(Counter::CollisionPairs);
            let tried = try_connection(&mut main, base_board, &connections[index], &layers[index], plan, PnsMode::Shove, &mut field_stats);
            spent.entry(index).or_default()[1] += pns_counters::get(Counter::CollisionPairs) - before;
            match tried {
                Ok(changes) => {
                    log.push(Entry { of: vec![index], changes, narrowed: field_stats.narrowing.take() });
                    failed.remove(&index);
                    necks.remove(&index);
                    routed += 1;
                    check(&log);
                }
                Err(reason) if reason == STOPPED => {
                    cut.extend(&waiting[turn..]);
                    break;
                }
                Err(reason) => stages.entry(index).or_default().push(format!("shove: {reason}")),
            }
        }
        passes.push(json!({ "pass": "shove", "routed": routed }));
    }
    field_stats.forced_rebuilds += main.forced_rebuilds;
    let keeps_its_world = *shove && !main.rebuilt;
    let rebuilt = main.rebuilt;
    let tool = keeps_its_world.then_some(main.tool).and_then(|mut tool| tool.idle().then_some(tool));
    Ok(Laid { log, failed, passes, spent, stages, necks, field: field_stats, per_connection, rebuilt, cut, tool })
}

pub(super) fn route(plan: &Plan, base_board: &Board, inputs: &RouterInputs, tool: Option<RouterTool>, job: &Job) -> Result<(Routed, Option<RouterTool>), CommandError> {
    let _deterministic = time_limit::deterministic();
    if !plan.second_pass {
        job.clear_checkpoint();
    }
    super::pcb_route_verify::high_voltage::check(plan, base_board, &[], inputs, job)?;
    let rules = RefCell::new(read_spec(plan, base_board, inputs, Some(job)));
    let mut ordered = if job.cancelled() {
        plan.clone()
    } else {
        let spec = rules.borrow();
        let ranked = spec.order(&plan.connections, plan.intent.as_deref());
        plan.in_order(&promote::promote(&plan.first_nets, &spec, plan.intent.as_deref(), &plan.connections, ranked))
    };
    ordered.windows = length_windows(&ordered, &rules.borrow());
    let plan = &ordered;
    let connections = &plan.connections;
    job.begin_phase(Phase::Routing, connections.len());
    let mut checkpoints = Checkpoints::default();
    let by_mesh = plan.whole && plan.field && plan.vias && plan.repair.is_none() && !plan.second_pass && !connections.is_empty();
    #[cfg(test)]
    let by_mesh = by_mesh && job.stop_at_checkpoint.is_none();
    if by_mesh {
        let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| super::pcb_route_mesh::route(plan, base_board, inputs, &rules, job, &mut checkpoints)));
        match ended {
            Ok(Err(error)) if checkpoints.held_open().is_none() => return Err(error),
            _ => {}
        }
    }
    checkpoints.strict = by_mesh;
    let mesh_log = checkpoints.clean.clone();
    let mut closed = BTreeSet::new();
    let mut search = one_by_one::Search { plan, base_board, inputs, rules: &rules, job, checkpoints: &mut checkpoints, closed: &mut closed };
    let laid = if mesh_log.is_empty() { search.run(tool, None)? } else { search.after_mesh(&mesh_log) };
    let from_mesh = !mesh_log.is_empty() && laid.log == mesh_log;
    let Laid { mut log, mut failed, passes, spent, stages, necks, field: mut field_stats, per_connection, rebuilt, cut, mut tool } = laid;
    let mut fills = std::mem::take(&mut checkpoints.fills);
    let mut pairs = if plan.pairs && !job.cancelled() {
        job.set_phase(Phase::Tuning);
        match_lengths(plan, base_board, inputs, &rules.borrow(), &mut log, &mut fills, job)
    } else {
        Vec::new()
    };
    let (power_changed, mut vias_short) = match power::finish(plan,base_board,inputs,&mut log,&mut rules.borrow_mut(),&mut fills,job) {
        Err(_) if from_mesh => {
            log = mesh_log;
            (false, Vec::new())
        }
        finished => finished?,
    };
    let (reshaped, dfm) = if plan.dfm && !from_mesh && !job.cancelled() && !log.is_empty() {
        dfm::run(plan,base_board,inputs,&mut log,&mut rules.borrow_mut(),&mut fills,job)
    } else { (false,Value::Null) };
    let completed = !from_mesh && power::complete(plan, base_board, inputs, &mut log, &mut failed, &field_stats.relaxed, &rules, &mut fills, job)?;
    let stitched = !from_mesh && stitch::recover(plan, base_board, inputs, &mut log, &mut failed, &rules, &mut fills, job)?;
    let rerouted = !from_mesh && reroute::recover(plan, base_board, inputs, &mut log, &mut failed, &rules, &mut fills, job)?;
    let escaped = !from_mesh && pocket::recover(plan, base_board, inputs, &mut log, &mut failed, &rules, &mut fills, job)?;
    let mut bridged = if from_mesh { None } else { escapes::recover(&mut stitch::Pass { plan, base: base_board, inputs, rules: &rules, fills: &mut fills, job }, &mut log, &mut failed)? };
    if power_changed || reshaped || completed || stitched || rerouted || escaped || bridged.is_some() {
        tool = None;
    }
    let mut read_back = ReadBack::default();
    let mut warnings_found = Vec::new();
    let mut final_joins = None;
    if job.stop() == Stop::Run {
        if job.stopped_because().is_none() {
            job.set_phase(Phase::Finishing);
        }
        while !from_mesh {
            let checked = settle(plan, base_board, inputs, &mut log, &mut failed, job);
            if checked.unjoined == 0 && checked.dangling_removed == 0 {
                break;
            }
            tool = None;
            pairs.clear();
            read_back.unjoined += checked.unjoined;
            read_back.dangling_removed += checked.dangling_removed;
            while job.stop() == Stop::Run {
                let mut found = breaches(plan, base_board, inputs, &log, &mut fills, job);
                if found.is_empty() || job.stop() != Stop::Run {
                    break;
                }
                for (_, breach) in &mut found {
                    breach.remedy = Remedy::Refuse;
                }
                refuse(&mut log, &mut failed, connections, &closed, &found);
            }
            if job.stop() != Stop::Run {
                break;
            }
        }
        if !log.is_empty() && log != checkpoints.clean {
            super::pcb_route_verify::high_voltage::check(plan, base_board, &log, inputs, job)?;
        }
    }
    if by_mesh && job.stop() == Stop::Run {
        let before = log.len();
        log = checkpoints.finish(plan, base_board, inputs, log, &mut failed, job);
        if log.len() != before {
            tool = None;
            pairs.clear();
        }
    }
    if from_mesh && log == checkpoints.clean && checkpoints.missing_area() && job.stop() == Stop::Run {
        let mut pass = stitch::Pass { plan, base: base_board, inputs, rules: &rules, fills: &mut fills, job };
        bridged = planes::bridge(&mut pass, &mut log, &mut failed)?;
        if bridged.is_some() {
            super::pcb_route_verify::high_voltage::check(plan, base_board, &log, inputs, job)?;
            tool = None;
        }
    }
    if from_mesh && power::fill_necks(plan, base_board, inputs, &mut log, &rules, &mut fills, job)? { tool = None; }
    let verified = job.stop();
    if plan.full_check && verified == Stop::Run {
        let read = bridged.is_some() || plan.whole && (!failed.is_empty() || !plan.skipped.is_empty());
        let repair;
        (warnings_found, final_joins, repair) = warnings(
            plan, base_board, inputs, &log, &mut fills, job, read, &mut rules.borrow_mut(),
            |trial, fills| super::pcb_route_verify::is_clean(plan, base_board, inputs, trial, fills, job),
        );
        if let Some(updated) = repair {
            log = updated;
            tool = None;
        }
    }
    let checked_whole = plan.full_check && job.stop() == Stop::Run;
    if !checked_whole {
        warnings_found.clear();
    }
    let stop = if job.discarded() { Stop::Discard } else { verified };
    if stop != Stop::Run {
        log = if stop == Stop::Finish { checkpoints.clean } else { Vec::new() };
        tool = None;
        pairs.clear();
        if stop == Stop::Finish {
            failed.retain(|index, _| !log.iter().any(|entry| entry.of.contains(index)));
        } else {
            failed.clear();
        }
        warnings_found.clear();
        vias_short.clear();
        read_back = ReadBack::default();
    }

    let mut skipped = plan.skipped.clone();
    if checked_whole && stop == Stop::Run && let Some(joins) = final_joins {
        let open: BTreeSet<i32> = joins.unconnected_nets().collect();
        skipped.retain(|row| row.copper_area.is_none_or(|net| open.contains(&net)));
        let mut indirect = Vec::new();
        failed.retain(|&index, _| {
            let c = &connections[index];
            let made = matches!((c.source, c.target), (ItemRef::Pad { .. }, ItemRef::Pad { .. })) && joins.joined(c.source, c.target);
            if made {
                indirect.push(index);
            }
            !made
        });
        if !indirect.is_empty() {
            log.push(Entry { of: indirect, changes: Vec::new(), narrowed: None });
        }
    }

    let untuned = if pairs.is_empty() && !log.is_empty() {
        let joined: BTreeSet<_> = log.iter().flat_map(|entry| &entry.of).map(|&index| connections[index].net).collect();
        groups(plan).iter().filter(|group| group.nets.iter().all(|net| joined.contains(net) || plan.fixed_mates.contains(net))).count()
    } else {
        0
    };
    let vias_placed = vias_in(&log);
    let routed: usize = log.iter().map(|entry| entry.of.len()).sum();
    let narrowed: Vec<Value> = log.iter().filter_map(|entry| entry.narrowed.clone()).collect();
    let route_order: Vec<_> = log.iter().flat_map(|e|&e.of).map(|&i| plan.net_names[connections[i].net as usize].as_str()).collect();
    let unreached = not_tried(base_board, &plan.net_names, connections, &log, &failed, job.stopped_because());
    let (changes, entries) = super::pcb_route_auto_job::changes_by_net(plan, base_board, log);
    if stop == Stop::Run && plan.repair.is_none() && !plan.second_pass && !changes.is_empty() {
        job.keep_draft(base_board, &changes, routed);
    }
    let explained = if plan.explain && !failed.is_empty() && job.stop() == Stop::Run { explain(inputs, base_board, &changes, connections, &failed, job) } else { BTreeMap::new() };
    let failures: Vec<Value> = failed
        .iter()
        .map(|(&index, reason)| {
            let connection = &connections[index];
            let work = spent.get(&index).copied().unwrap_or_default();
            let mut entry = json!({ "net": plan.net_names[connection.net as usize], "from_name": end_name(base_board, connection.source), "to_name": end_name(base_board, connection.target), "at": [connection.from.x, connection.from.y], "to": [connection.to.x, connection.to.y], "reason": reason });
            if let Some(neck) = necks.get(&index)
                && matches!(kind_of(reason, neck), FailureKind::ViaTooLarge | FailureKind::BlockedChannel | FailureKind::Unknown)
            {
                entry["neck"] = neck.clone();
            }
            super::pcb_route_explain::diagnose(base_board, plan, index, &mut rules.borrow_mut(), &mut entry);
            if plan.explain {
                entry["stages"] = json!(stages.get(&index).cloned().unwrap_or_default());
                entry["collision_pairs"] = json!({ "walkaround": work[0], "shove": work[1] });
                entry["escape"] = explained.get(&index).cloned().unwrap_or(Value::Null);
            }
            entry
        })
        .collect();
    let open = super::pcb_route_auto_job::Open::of(base_board, connections, &unreached, &failed, &failures, &cut);
    let floor_length: i64 = connections.iter().map(|connection| octile_length(connection.from, connection.to)).sum();
    let floor_vias = plan.layers_for.iter().filter(|layers| !layers.source.iter().any(|layer| layers.target.contains(layer))).count();
    let stopped = job.stopped_because();
    let report = AutorouteReport {
        routed,
        connections: connections.len(),
        vias: vias_placed,
        failed: failures,
        passes,
        field: field_stats.json(plan.timing),
        floor: json!({ "length_nm": floor_length, "vias": floor_vias }),
        cancelled: stopped.is_some(),
        spec: rules.borrow().json(),
        pairs,
        timing: plan.timing.then(|| json!({ "stages": field_stats.times(), "per_connection": per_connection, "rebuilt": rebuilt, "phases": phase_times(job), "verify": fills.timing })),
        elapsed_ms: u64::try_from(job.elapsed().as_millis()).unwrap_or(u64::MAX),
        stopped,
        length_nm: added_length(&changes),
        skipped,
        narrowed,
        read_back,
        not_tried_count: unreached.len(),
        not_tried: unreached,
        verified: Verified::of(base_board, inputs.project_file(), fills.refilled(), checked_whole && stop == Stop::Run, stop == Stop::Finish),
        warnings: warnings_found,
    };
    let mut output = serde_json::to_value(report).map_err(|error| CommandError::Refused(error.to_string()))?;
    if plan.timing {
        output["timing"]["route_order"] = json!(route_order);
        output["timing"]["plane_layers"] = json!(plan.planes().iter().map(|layer| layer.name()).collect::<Vec<_>>());
    }
    if stop == Stop::Run && !dfm.is_null() {
        output["dfm"] = dfm;
    }
    if !vias_short.is_empty() {
        output["vias_short"] = Value::Array(vias_short);
    }
    if plan.prepared > 0 {
        output["warnings"].as_array_mut().expect("warnings array").push(json!({"code":"zones_filled_before_search","count":plan.prepared,"items":[]}));
    }
    if untuned > 0 {
        let code = if plan.pairs && job.cancelled() { "pair_lengths_not_tuned" } else { "pair_skew_unchecked" };
        output["warnings"].as_array_mut().expect("warnings array").push(json!({"code":code,"count":untuned,"items":[]}));
    }
    if let Some(intent) = &plan.intent {
        output["intent"] = intent.summary();
        output["intent"]["relaxed"] = Value::Array(changes.iter().filter_map(super::pcb_route_limits::written)
            .filter_map(|track| field_stats.relaxed.remove(&track.uuid())).collect());
        output["intent"]["analog_close"] = intent.analog_close(base_board, &changes);
    }
    let mut routed = Routed { open, repair: plan.repair.as_ref().map(|s|s.region), changes, entries, shoved: plan.shove, output };
    if let Some(scope) = &plan.repair { scope.finish(base_board,&mut routed,job)?; }
    Ok((routed, tool))
}

pub(super) fn lands(changes: &[BoardChange], p: &Connection, n: &Connection, leg: &PairLeg) -> bool {
    let ends = |net: i32, a: V2, b: V2| {
        let points: Vec<V2> = changes
            .iter()
            .filter_map(|change| match change {
                BoardChange::Add { item: BoardTrack::Track(track), .. } if track.net == net => Some([track.start, track.end]),
                _ => None,
            })
            .flatten()
            .collect();
        points.contains(&a) && points.contains(&b)
    };
    ends(p.net, p.from, p.to) && ends(n.net, leg.n_from, leg.n_to)
}
