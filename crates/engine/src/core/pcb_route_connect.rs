use std::collections::BTreeMap;

use serde_json::{json, Value};

use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::{Item, ItemRef};
use crate::pcb::layer::PcbLayerId;
use crate::pcb::track::BoardTrack;
use crate::router::pns_kicad_iface::{net_handle, BoardChange};
use crate::router::pns_routing_settings::PnsMode;
use crate::router::pns_via::ViaType;
use crate::router::router_tool::{LayerEvent, RouterTool};

use super::pcb_route_auto::{Connection, Layers, Plan, Worlds, PAD_ERROR};
use super::pcb_route_field::{self as field, OwnEnds, Waypoint};
use super::pcb_route_limits::{Crossing, ViaBan, apart, replaced, written};
use super::pcb_route_plan::end_name;

pub(super) const STOPPED: &str = "stopped";
const END_TRIM: i64 = 400_000;
const EXIT_PROBE: i32 = 1_000;
const EXIT_MARGIN: i32 = 10_000;
const WIDTH_STEP: i32 = 50_000;
const SHORT_LINK: f64 = 5_000_000.0;
const PINCH_ROUNDS: usize = 4;

fn in_the_way(nets: &[String], failure: &crate::router::router_tool::RouteFailure) -> String {
    use crate::router::pns_item::BoardItemKind;
    failure.blocking.map_or_else(String::new, |item| {
        let kind = match item.kind {
            BoardItemKind::Pad { .. } => "a pad",
            BoardItemKind::Zone { .. } => "a zone",
            BoardItemKind::Text => "a text",
            BoardItemKind::Other => "a track, via or shape",
        };
        let net = item.net.and_then(|net| net.0.checked_sub(2)).and_then(|code| nets.get(code)).filter(|name| !name.is_empty()).map_or("no net", |name| name.as_str());
        format!("; in the way: {kind} of {net} ({})", item.uuid)
    })
}

fn size_via(tool: &mut RouterTool, size: Option<(i32, i32)>, plain: (i32, i32)) {
    let Some((diameter, drill)) = size else { return };
    tool.keep_vias_at_board_minimum((diameter, drill) == plain);
    let width = tool.route_sizes().0;
    tool.change_sizes(|choice| {
        choice.use_custom_sizes(Some(width), Some(diameter), Some(drill));
        choice.use_connected_track_width = false;
    });
}

#[allow(clippy::too_many_arguments)]
fn follow(tool: &mut RouterTool, nets: &[String], connection: &Connection, start_layer: PcbLayerId, points: &[Waypoint], width: Option<i32>, end_width: Option<i32>, plain_via: (i32, i32), on_target: &dyn Fn(V2) -> bool, snap_first: bool, stuck: &mut Option<V2>) -> Result<(), String> {
    tool.set_active_layer(start_layer);
    tool.start(connection.from, net_handle(connection.net)).map_err(|failure| failure.reason)?;
    if width.is_some_and(|width| tool.route_sizes().0 != width) {
        return Err("the router did not take the narrower track width".to_string());
    }
    let snap = |tool: &mut RouterTool, on: bool| {
        tool.change_settings(|settings| {
            settings.snap_to_pads = on;
            settings.snap_to_tracks = on;
        });
    };
    snap(tool, snap_first);
    let mut last_via = None;
    for point in points {
        if let Some(width) = point.width {
            tool.set_track_width(width);
        }
        tool.move_to(point.at);
        if let Some(failure) = tool.head_failure() {
            snap(tool, true);
            stuck.get_or_insert(last_via.unwrap_or(point.at));
            return Err(format!("{} at ({:.3}, {:.3}) mm, on the way to ({:.3}, {:.3}) mm{}", failure.reason, f64::from(failure.at.x) / 1e6, f64::from(failure.at.y) / 1e6, f64::from(point.at.x) / 1e6, f64::from(point.at.y) / 1e6, in_the_way(nets, &failure)));
        }
        if let Some(to) = point.via_to {
            last_via = Some(point.at);
            size_via(tool, point.via_size, plain_via);
            tool.layer_event(LayerEvent::Via { via_type: ViaType::Through, select_layer: Some(to) }).map_err(|failure| failure.reason)?;
        }
        if tool.fix(point.at) {
            snap(tool, true);
            return if on_target(point.at) { Ok(()) } else { Err("the route ended before its end point".to_string()) };
        }
    }
    snap(tool, true);
    if let Some(width) = end_width {
        tool.set_track_width(width);
    }
    tool.route_to(connection.to).map_err(|failure| format!("{} at ({:.3}, {:.3}) mm, on the way to the end{}", failure.reason, f64::from(failure.at.x) / 1e6, f64::from(failure.at.y) / 1e6, in_the_way(nets, &failure)))
}

fn field_layers(layers: &Layers) -> Vec<PcbLayerId> {
    let mut found = layers.middle.clone();
    for end in [&layers.source, &layers.target] {
        if let [only] = end.as_slice() {
            if !found.contains(only) {
                found.push(*only);
            }
        }
    }
    found.sort_by_key(|layer| layer.0);
    found
}

type Ends = (i32, ItemRef, ItemRef);
type PathKey = (Ends, Option<Ends>);

fn path_ends(c: &Connection) -> Ends {
    (c.net, c.source.min(c.target), c.source.max(c.target))
}

#[derive(Default)]
struct Lay {
    first_paths: BTreeMap<PathKey, (usize, bool)>,
    single_misses: usize,
    pair_misses: usize,
    discard_ns: u64,
    discards: usize,
    found: usize,
    accepted: usize,
    first: usize,
    tries: usize,
    rounds: usize,
    pairs: BTreeMap<String, [usize; 2]>,
    failures: BTreeMap<String, usize>,
    per_connection: Vec<u64>,
    pair_ns: u64,
}

impl Lay {
    fn found_path(&mut self, key: PathKey) {
        self.found += 1;
        self.first_paths.entry(key).or_insert((self.found, false));
    }

    fn accepted_first(&mut self, key: PathKey) {
        self.first += 1;
        let (ordinal, accepted) = self.first_paths.get_mut(&key).expect("an accepted path was found");
        if *ordinal == self.found {
            *accepted = true;
        }
    }

    fn discard(&mut self, worlds: &mut Worlds) -> Result<(), String> {
        let start = std::time::Instant::now();
        worlds.discard()?;
        self.discards += 1;
        self.discard_ns += start.elapsed().as_nanos() as u64;
        Ok(())
    }

    fn reject(&mut self, reason: &str) {
        let kind = reason.split(" at (").next().unwrap_or(reason);
        *self.failures.entry(kind.to_string()).or_default() += 1;
    }

    fn json(&self, timing: bool) -> Value {
        let pair_found = self.pairs.values().map(|p|p[0]).sum::<usize>();
        let pair_accepted = self.pairs.values().map(|p|p[1]).sum::<usize>();
        let pairs: BTreeMap<_,_> = self.pairs.iter().map(|(name, &[found, accepted])| (name, json!({"found":found, "accepted":accepted}))).collect();
        let distinct = |paired: bool, no_path: usize| {
            let records = self.first_paths.iter().filter(|((_, other), _)| other.is_some() == paired);
            let found = records.clone().count();
            let first = records.filter(|(_, (_, accepted))| *accepted).count();
            json!({"found":found, "accepted_first_try":first,"no_path_searches":no_path})
        };
        let mut result = json!({
            "distinct_singles":distinct(false,self.single_misses), "distinct_pairs":distinct(true,self.pair_misses),
            "found":self.found, "tries":self.tries, "accepted_first_try":self.first, "accepted":self.accepted,
            "rejected_after_all_trims":self.found - self.accepted, "rounds":self.rounds, "trim_failures":self.failures,
            "single_found":self.found-pair_found, "single_accepted":self.accepted-pair_accepted, "single_first":self.first-pair_accepted,
            "pair_found":pair_found, "pair_accepted":pair_accepted, "pairs":pairs,
        });
        if timing {
            result["discard_ms"] = json!(self.discard_ns as f64 / 1e6);
            result["discards"] = json!(self.discards);
        }
        if timing && !self.per_connection.is_empty() {
            let mut times = self.per_connection.clone();
            times.sort_unstable();
            let ms = |percent: usize| times[(times.len() * percent).div_ceil(100) - 1] as f64 / 1e6;
            result["per_connection_ms"] = json!({"count":times.len(),"median":ms(50),"p95":ms(95),"max":ms(100)});
        }
        result
    }
}

#[derive(Default)]
pub(super) struct FieldStats {
    pub(super) forced_rebuilds: usize,
    searched: usize,
    found: usize,
    laid: usize,
    vias: usize,
    tight: usize,
    pub(super) ripped: usize,
    lay_ns: u64,
    widened: bool,
    rung: u8,
    ladder_ns: u64,
    ladder_attempts: usize,
    attempt_width: i32,
    pub(super) relaxed: BTreeMap<crate::kiid::Kiid, Value>,
    lay: Lay,
    pub(super) neck: Option<Value>,
    pub(super) narrowing: Option<Value>,
    pub(super) narrow: Option<(Option<PcbLayerId>, V2)>,
    pub(super) rips: Vec<Value>,
    work: field::Work,
    tiles: field::TileStore,
}

impl FieldStats {
    pub(super) fn pair_landing(&mut self, pair: &str, landed: bool, vias: usize, p: &Connection, n: &Connection) {
        if landed {
            self.lay.pairs.get_mut(pair).expect("the field found a pair path")[1] += 1;
            self.lay.accepted += 1;
            self.lay.accepted_first((path_ends(p), Some(path_ends(n))));
            self.laid += 1;
            self.vias += vias;
        } else {
            self.lay.reject("the pair did not land on all four endpoints");
        }
    }

    pub(super) fn json(&self, timing: bool) -> Value {
        json!({
            "lay": self.lay.json(timing), "forced_rebuilds": self.forced_rebuilds,
            "searched": self.searched, "found": self.found, "laid": self.laid, "vias_planned": self.vias, "through_tight_cells": self.tight, "ripped": self.ripped, "rips": self.rips,
            "cells_expanded": self.work.expanded, "rule_border_tiles": self.work.rule_border_tiles, "tiles": self.work.tiles, "tile_hits": self.work.tile_hits, "tile_misses": self.work.tile_misses, "obstacles": self.work.obstacles, "cells_stamped": self.work.stamped,
        })
    }

    pub(super) fn times(&self) -> Value {
        json!({ "stamp_ms": self.work.stamp_ns as f64 / 1e6, "search_ms": self.work.search_ns as f64 / 1e6, "lay_ms": self.lay_ns as f64 / 1e6, "pair_lay_ms": self.lay.pair_ns as f64 / 1e6, "single_lay_ms": (self.lay_ns - self.lay.pair_ns) as f64 / 1e6, "ladder_ms": self.ladder_ns as f64 / 1e6, "ladder_attempts": self.ladder_attempts })
    }
}

pub(super) fn field_route(worlds: &mut Worlds, board: &Board, connection: &Connection, layers: &Layers, plan: &Plan, stats: &mut FieldStats) -> Result<Vec<BoardChange>, String> {
    let before = stats.lay_ns;
    stats.widened = false;
    stats.neck = None;
    let mut result = field_attempt(worlds, board, connection, layers, plan, stats);
    let split = plan.plane_cost && plan.net_intent(connection.net).is_some_and(|i| i.forbid_plane_split && i.inferred_role());
    let neck = |stats: &FieldStats| stats.neck.as_ref().is_some_and(|n| n["short_nm"].as_i64().is_some_and(|s| s > 0));
    if let Err(why) = &result && (stats.widened && neck(stats) || split) && !worlds.job.cancelled() {
        let first_width = stats.attempt_width;
        let begin = if stats.widened && neck(stats) { 1 } else { 2 };
        let first_neck = stats.neck.clone();
        let reason = why.clone();
        for rung in begin..=2 {
            worlds.clean()?;
            let start = std::time::Instant::now();
            stats.rung = rung;
            let retry = field_attempt(worlds, board, connection, layers, plan, stats);
            stats.rung = 0;
            stats.ladder_attempts += 1;
            stats.ladder_ns += start.elapsed().as_nanos() as u64;
            if let Ok(changes) = retry {
                if let Some(track) = changes.iter().find_map(written) {
                    let what = if split && rung == 2 {
                        "inferred plane split constraint".to_string()
                    } else {
                        format!("inferred width {} to {} nm", first_width, stats.attempt_width)
                    };
                    stats.relaxed.insert(track.uuid(), json!({"net":board.net_name(connection.net), "what":what, "why":reason}));
                }
                result = Ok(changes);
                break;
            }
            let advance = split || neck(stats);
            stats.neck = first_neck.clone();
            if !advance {
                break;
            }
            if worlds.job.cancelled() {
                return Err(STOPPED.to_string());
            }
        }
    }
    if stats.lay_ns > before {
        stats.lay.per_connection.push(stats.lay_ns - before);
    }
    result
}

fn field_attempt(worlds: &mut Worlds, board: &Board, connection: &Connection, layers: &Layers, plan: &Plan, stats: &mut FieldStats) -> Result<Vec<BoardChange>, String> {
    let mut every = field_layers(layers);
    let quiet: Vec<PcbLayerId> = every.iter().copied().filter(|layer| !layers.planes.contains(layer) || layers.source == [*layer] || layers.target == [*layer]).collect();
    let shared: Vec<PcbLayerId> = layers.source.iter().copied().filter(|layer| layers.target.contains(layer) && !every.contains(layer)).collect();
    every.extend(shared);
    every.sort_by_key(|layer| layer.0);
    if every != quiet && !layers.source.iter().any(|layer| quiet.contains(layer)) {
        return route_on(worlds, board, connection, layers, every, plan, stats, None);
    }
    let first = route_on(worlds, board, connection, layers, quiet.clone(), plan, stats, None);
    if first.is_ok() || every == quiet || worlds.job.cancelled() {
        return first;
    }
    let neck = stats.neck.clone();
    let second = route_on(worlds, board, connection, layers, every, plan, stats, None);
    if second.is_ok() {
        return second;
    }
    stats.neck = neck;
    first
}

fn repair_via_entry(board: &Board, connection: &Connection, points: &[Waypoint]) -> Option<Vec<Waypoint>> {
    let via = points.last()?;
    let layer = via.via_to?;
    let Item::Track(track) = board.item(connection.target) else { return None };
    let end = connection.to;
    if track.layer != layer || track.mid.is_some() || (end != track.start && end != track.end) {
        return None;
    }
    let delta = via.at - end;
    let offset = match delta.x.abs().cmp(&delta.y.abs()) {
        std::cmp::Ordering::Less => V2::new(0, delta.y - delta.y.signum() * delta.x.abs()),
        std::cmp::Ordering::Greater => V2::new(delta.x - delta.x.signum() * delta.y.abs(), 0),
        std::cmp::Ordering::Equal => return None,
    };
    let mut sharp = false;
    for item in &board.tracks {
        let BoardTrack::Track(t) = item else { continue };
        if t.net != connection.net || t.layer != layer || (t.start != end && t.end != end) {
            continue;
        }
        let leg = t.mid.unwrap_or(if end == t.start { t.end } else { t.start }) - end;
        if leg.dot(offset) > 0 {
            return None;
        }
        sharp |= leg.dot(delta - offset) > 0;
    }
    if !sharp {
        return None;
    }
    let mut path = points.to_vec();
    path.push(Waypoint { at: end + offset, via_to: None, via_size: None, width: None });
    Some(path)
}

fn repair_pour_bends(board: &Board, plan: &Plan, edge: &Connection, tool: &mut RouterTool, width: i32) -> Option<[Waypoint; 2]> {
    let region = plan.repair.as_ref()?.region;
    let (Item::Track(source), Item::Track(target)) = (board.item(edge.source), board.item(edge.target)) else { return None };
    if source.layer != target.layer || source.mid.is_some() || target.mid.is_some() {
        return None;
    }
    let shared = |item| item == edge.source || item == edge.target;
    if !plan.connections.iter().any(|other| other.net == edge.net && (
        matches!(other.source, ItemRef::Pad { .. }) && shared(other.target)
        || matches!(other.target, ItemRef::Pad { .. }) && shared(other.source)
    )) {
        return None;
    }
    let (a, b) = (edge.from, edge.to);
    let vertical = a.y.abs_diff(b.y) > a.x.abs_diff(b.x);
    let axes = |p: V2| if vertical { p } else { V2::new(p.y, p.x) };
    let (a, b) = (axes(a), axes(b));
    let mut side = 0;
    for (track, end) in [(source, a), (target, b)] {
        let (p, q) = (axes(track.start), axes(track.end));
        let other = if p == end { q } else if q == end { p } else { return None };
        let direction = end.x.checked_sub(other.x)?.signum();
        if direction == 0 || side != 0 && side != direction {
            return None;
        }
        side = direction;
    }
    let mid = axes(V2::new(a.x.midpoint(b.x), a.y.midpoint(b.y)));
    let layer = source.layer;
    let pad = board.footprints.iter().flat_map(|fp| &fp.pads)
        .find(|p| p.net > 0 && p.net != edge.net && p.hit_test_on_layer(mid, 0, layer, PAD_ERROR))?;
    let bbox = crate::pcb::item_bbox::pad_bbox(pad, board.design.max_error);
    let (lo, hi) = if vertical { (bbox.left(), bbox.right()) } else { (bbox.top(), bbox.bottom()) };
    let (near, far) = if side > 0 { (lo, hi) } else { (hi, lo) };
    let zone = board.zones.iter().find(|z| {
        if z.is_rule_area || !z.is_filled || z.net != pad.net || !z.layers.contains(layer) {
            return false;
        }
        let reach = i64::from(z.thermal_gap) + i64::from(z.min_thickness / 2);
        i32::try_from(i64::from(near) - i64::from(side) * reach)
            .is_ok_and(|x| z.hit_test_filled_area(layer, axes(V2::new(x, axes(pad.pos).y)), 0))
    })?;
    let reach = [zone.thermal_gap, zone.min_thickness, zone.clearance, width / 2].map(i64::from).into_iter().sum::<i64>();
    let offset = i32::try_from(i64::from(far) + i64::from(side) * reach).ok()?;
    if (side > 0 && offset <= a.x.max(b.x)) || (side < 0 && offset >= a.x.min(b.x)) {
        return None;
    }
    let path = [edge.from, axes(V2::new(offset, a.y)), axes(V2::new(offset, b.y)), edge.to];
    if path.iter().any(|&at| !region.contains(at))
        || path.windows(2).any(|leg| !tool.segment_free(leg[0], leg[1], layer, net_handle(edge.net), width))
    {
        return None;
    }
    Some([path[1], path[2]].map(|at| Waypoint { at, via_to: None, via_size: None, width: None }))
}

fn repair_bends(board: &Board, connection: &Connection, points: &[Waypoint]) -> Option<[Waypoint; 2]> {
    if !matches!((connection.source, connection.target), (ItemRef::Track(_), ItemRef::Track(_)))
        || points.iter().any(|p| p.via_to.is_some() || p.width.is_some())
    {
        return None;
    }
    let (a, b) = (connection.from, connection.to);
    let vertical = a.y.abs_diff(b.y) > a.x.abs_diff(b.x);
    let axes = |p: V2| if vertical { p } else { V2::new(p.y, p.x) };
    let (a, b) = (axes(a), axes(b));
    let offset = points.iter().map(|p| axes(p.at).x)
        .filter(|&x| x < a.x.min(b.x) || x > a.x.max(b.x))
        .max_by_key(|&x| x.abs_diff(a.x).min(x.abs_diff(b.x)))?;
    let faces_away = |anchor: ItemRef, end: V2| {
        let Item::Track(t) = board.item(anchor) else { return false };
        let (p, q) = (axes(t.start), axes(t.end));
        let other = if p == end { q } else if q == end { p } else { return false };
        t.mid.is_none() && other.x.abs_diff(end.x) == other.y.abs_diff(end.y)
            && other.x.cmp(&end.x) == end.x.cmp(&offset)
    };
    if a.x == b.x && a.y != b.y && faces_away(connection.source, a) && faces_away(connection.target, b) {
        return Some([a.y, b.y].map(|y| Waypoint { at: axes(V2::new(offset, y)), via_to: None, via_size: None, width: None }));
    }
    let direction = b.y.checked_sub(a.y)?.signum();
    let bend = |anchor: ItemRef, end: V2, near: V2, sign: i32| {
        if let Item::Track(track) = board.item(anchor) && track.mid.is_none() {
            let (p, q) = (axes(track.start), axes(track.end));
            let (tip, other) = if p == end { (p, q) } else { (q, p) };
            if tip == end && other.y == end.y && other.x.cmp(&end.x) == end.x.cmp(&offset) {
                return Some(end.y);
            }
        }
        let run = if axes(near).y == end.y { 0 } else { offset.abs_diff(end.x) };
        end.y.checked_add(sign * i32::try_from(run).ok()?)
    };
    let first = bend(connection.source, a, points.first()?.at, direction)?;
    let last = bend(connection.target, b, points.last()?.at, -direction)?;
    if first == last || first.cmp(&last) != a.y.cmp(&b.y) {
        return None;
    }
    Some([first, last].map(|y| Waypoint { at: axes(V2::new(offset, y)), via_to: None, via_size: None, width: None }))
}

fn repair_tee(board: &Board, plan: &Plan, edge: &Connection, layers: &Layers, kept: &[BoardChange]) -> Option<V2> {
    let region = plan.repair.as_ref()?.region;
    let (Item::Pad(_), Item::Track(target)) = (board.item(edge.source), board.item(edge.target)) else { return None };
    let [.., first, middle, last] = kept else { return None };
    let track = |change: &BoardChange| match change {
        BoardChange::Add { item: BoardTrack::Track(t), .. }
            if t.net == edge.net && t.layer == target.layer && t.mid.is_none() => Some((t.start, t.end)),
        _ => None,
    };
    let (a, b) = track(first)?;
    let (c, d) = track(middle)?;
    let (e, f) = track(last)?;
    if !layers.source.contains(&target.layer) || b != c || d != e || (edge.to != a && edge.to != f) {
        return None;
    }
    let axes = |p: V2| if c.x == d.x { p } else { V2::new(p.y, p.x) };
    let [a, c, d, f, pad] = [a, c, d, f, edge.from].map(axes);
    let between = |x, l: i32, r: i32| l.min(r) < x && x < l.max(r);
    if c.x != d.x || a.y != c.y || f.y != d.y || !between(pad.y, c.y, d.y)
        || !between(c.x, a.x, pad.x) || !between(c.x, f.x, pad.x)
    {
        return None;
    }
    let at = axes(V2::new(c.x, pad.y));
    region.contains(at).then_some(at)
}

pub(super) fn change_side(worlds: &mut Worlds, board: &Board, plan: &Plan, index: usize, crossing: Crossing, stats: &mut FieldStats, reason: String) -> Result<Vec<BoardChange>, String> {
    let mut layers = plan.layers_for[index].clone();
    let sides = layers.source.clone();
    let neck = stats.neck.take();
    let bridge = (!crossing.short && plan.repair.is_none() && sides.contains(&crossing.side)).then_some((crossing.side, crossing.side));
    for (source, target) in [(sides[0], sides[1]), (sides[1], sides[0])].into_iter().chain(bridge) {
        if worlds.job.cancelled() {
            return Err(STOPPED.to_string());
        }
        worlds.clean()?;
        layers.source = vec![source];
        layers.target = vec![target];
        match route_on(worlds, board, &plan.connections[index], &layers, sides.clone(), plan, stats, Some(crossing)) {
            Err(why) if why != STOPPED && source == target => {
                stats.neck = neck;
                return Err(format!("{reason}; neither single-via direction worked at the original width; two-via bridge: {why}"));
            }
            Err(why) if why != STOPPED => continue,
            result => return result,
        }
    }
    stats.neck = neck;
    Err(format!("{reason}; neither single-via direction worked at the original width"))
}

fn route_on(worlds: &mut Worlds, board: &Board, connection: &Connection, layers: &Layers, route_layers: Vec<PcbLayerId>, plan: &Plan, stats: &mut FieldStats, crossing: Option<Crossing>) -> Result<Vec<BoardChange>, String> {
    let mut branch = *connection;
    if let Some(at) = repair_tee(board, plan, connection, layers, &worlds.kept) {
        branch.to = at;
    }
    let connection = &branch;
    let Some(&first) = layers.source.iter().find(|layer| route_layers.contains(layer)) else { return Err("the start pad is on no signal layer".to_string()) };
    let tool = &mut worlds.tool;
    tool.reset_sizes();
    tool.set_mode(PnsMode::Walkaround);
    tool.set_active_layer(first);
    let _ = tool.start(connection.from, net_handle(connection.net));
    let at_source = tool.route_sizes();
    let board_min = tool.board_min_track_width();
    tool.abort();
    worlds.clean()?;
    let at_target = target_sizes(&mut worlds.tool, connection, layers, &route_layers);
    worlds.clean()?;
    let rule = worlds.rules.map(|rules| rules.borrow_mut().sizes(connection.net, first, connection.from));
    let class_width = at_target.map_or(at_source.0, |sizes| at_source.0.min(sizes.0));
    let class_width = rule.filter(|rule| rule.single).map_or(class_width, |rule| class_width.max(rule.width));
    let (diameter, drill) = at_target.filter(|sizes| sizes.1 < at_source.1).map_or((at_source.1, at_source.2), |sizes| (sizes.1, sizes.2));
    let intent = plan.net_intent(connection.net);
    let base_width = intent.map_or(class_width, |i| i.width(class_width)).max(board_min);
    let prefer = intent.filter(|i| stats.rung != 2 && i.preferred(first, base_width) > base_width);
    let preferred = prefer.filter(|_| !rule.is_some_and(|rule| rule.explicit_width));
    let class_width = preferred.map_or(base_width, |i| i.preferred(first, base_width));
    let class_width = if stats.rung == 1 { base_width + (class_width - base_width) / 2 } else { class_width };
    stats.attempt_width = class_width;
    stats.widened |= class_width > base_width;
    let floor = intent.map_or(board_min, |i| i.width(board_min)).max(board_min);
    let crossing_width = crossing.map(|c| c.width);
    let narrow = if crossing_width.is_some() { None } else { exit_width(&mut worlds.tool, connection, layers, &route_layers, class_width, floor.max(class_width / most_narrowed(connection))) };
    let width = crossing_width.or(narrow.map(|(width, _)| width)).unwrap_or(class_width);
    let sizes = ((width, diameter, drill) != at_source).then_some((width, diameter, drill));
    let pad_of = |item: ItemRef| match board.item(item) {
        Item::Pad(pad) => Some(pad.hit_tester(PAD_ERROR)),
        _ => None,
    };
    let pads = [pad_of(connection.source), pad_of(connection.target)];
    let source_pad = pads[0].as_ref().filter(|hit| hit(connection.from, 0));
    let target_pad = pads[1].as_ref().filter(|hit| hit(connection.to, 0));
    let ban = ViaBan::of(board, &worlds.kept, diameter, drill, worlds.tool.hole_to_hole_min());
    let bridge = crossing.is_some() && layers.source == layers.target;
    let reach = if bridge { apart(connection.from, connection.to) / 3.0 } else { 0.0 };
    let tile_diagonal = f64::from(field::TILE * field::PITCH) * std::f64::consts::SQRT_2;
    let tile_reach = (reach + tile_diagonal).min(reach * 1.5 - 1.0);
    let bridge_end = |at| {
        if apart(connection.from, at) <= reach {
            Some(0_usize)
        } else if apart(connection.to, at) <= reach {
            Some(1)
        } else {
            None
        }
    };
    let cut_end = crossing.filter(|_| !bridge).map(|c| {
        let end = if first == c.side { connection.from } else { connection.to };
        let reach = apart(connection.from, connection.to) / if c.short { 3.0 } else { 2.0 };
        (end, reach)
    });
    let no_via = |at: V2| (bridge && bridge_end(at).is_none()) || cut_end.is_some_and(|(end, reach)| apart(end, at) > reach) || !ban.clear(at) || pads.iter().flatten().any(|hit| hit(at, diameter / 2));
    let on_source = |at: V2| source_pad.is_some_and(|hit| hit(at, 0));
    let on_target = |at: V2| target_pad.is_some_and(|hit| hit(at, 0));
    let by_the_end = |at: V2| on_target(at) || i64::from(at.x - connection.to.x).abs().max(i64::from(at.y - connection.to.y).abs()) < END_TRIM;
    let at_end = |at: V2| on_source(at) || by_the_end(at);
    stats.tiles.sync(board, &worlds.kept, worlds.tool.clearances_read_only_item_classes());
    let job = worlds.job;
    let gap = worlds.tool.min_clearance();
    let rules = worlds.rules;
    let sized = rules.filter(|rules| rules.borrow().sizes_vary()).map(|rules| (rules, rules.borrow_mut().reference(connection.net, first, connection.from)));
    let area = |layer: PcbLayerId, at: V2| {
        let (width, diameter, drill) = sized.map_or((width, diameter, drill), |(rules, reference)| rules.borrow_mut().fit(connection.net, layer, at, reference, (width, diameter, drill)));
        let width = intent.map_or(width, |i| i.width(width)).max(board_min);
        field::Fit { width, diameter, drill, via: (diameter, drill) }
    };
    let banning = rules.filter(|rules| rules.borrow().has_disallows());
    let allows = |layer: Option<PcbLayerId>, at: V2| {
        (!bridge || layer != Some(first) || apart(connection.from, at).min(apart(connection.to, at)) <= tile_reach)
            && banning.is_none_or(|rules| layer.map_or_else(|| rules.borrow_mut().allows_via(connection.net, at), |layer| rules.borrow_mut().allows_track(connection.net, layer, at)))
    };
    let end_pads = [source_pad.map(|_| connection.source), target_pad.map(|_| connection.target)];
    let own = OwnEnds::of(board, &worlds.kept, connection.net, [connection.from, connection.to], end_pads, gap, width, END_TRIM);
    let own_free = |at: V2| at_end(at) || own.as_ref().is_some_and(|own| own.free(at));
    let guard = plan.intent.as_ref().and_then(|intent| {
        intent.guard(connection.net, width, || {
            let gone: std::collections::HashSet<_> = worlds.kept.iter().filter_map(replaced).collect();
            board.tracks.iter().filter(move |track| !gone.contains(&track.uuid())).chain(worlds.kept.iter().filter_map(written))
        })
    });
    let request = field::Request { retry_max: plan.retry_max, keepouts:plan.dfm.then_some(&plan.keepouts), experiment: plan.experiment, plane:plan.map.penalty(plan,connection.net,stats.rung == 2 && intent.is_some_and(|i| i.inferred_role()),layers.avoid_pour.map(|net| (first, net))), job, no_via: &no_via, partner: None, net: net_handle(connection.net), from: connection.from, to: connection.to, source: layers.source.clone(), target: layers.target.clone(), layers: route_layers, width, diameter, drill, vias: layers.vias, via_cost: plan.via_cost, at_end: &at_end, own: own.as_ref().map(|own| own.probe(&own_free)), area: sized.is_some().then_some(&area), allows: (bridge || banning.is_some()).then_some(&allows), bias: layers.bias.as_ref(), guard: guard.as_ref() };
    stats.searched += 1;
    stats.neck = None;
    stats.narrowing = None;
    let mut reasons: Vec<String> = Vec::new();
    let mut closed = Vec::new();
    let mut widest: Option<field::Neck> = None;
    let mut stuck = None;
    let (mut strict, mut rounds, mut guessed) = (false, 0, false);
    loop {
        let search = field::search(&mut worlds.tool, &request, strict, &closed, &mut stats.tiles);
        if search.as_ref().is_err_and(|blocked| !blocked.cancelled) {
            stats.lay.single_misses += 1;
        }
        let found = match search {
            Ok(found) => found,
            Err(blocked) if blocked.cancelled => {
                stats.work.add(blocked.work);
                return Err(STOPPED.to_string());
            }
            Err(blocked) if !strict && !guessed => {
                stats.work.add(blocked.work);
                let Some(neck) = widest.or(blocked.neck) else { return Err(blocked.reason) };
                let fit = area(neck.layer.unwrap_or(first), neck.at);
                return Err(neck_report(board, &neck, (fit.width, fit.diameter, fit.drill), floor, stats));
            }
            Err(blocked) if !strict => {
                stats.work.add(blocked.work);
                strict = true;
                continue;
            }
            Err(blocked) => {
                stats.work.add(blocked.work);
                let short = blocked.neck.map_or_else(String::new, |neck| format!(": the widest way is {} um short at ({:.3}, {:.3}) mm", (999 - neck.slack) / 1000, f64::from(neck.at.x) / 1e6, f64::from(neck.at.y) / 1e6));
                reasons.push(format!("with margin: no path{short}"));
                break;
            }
        };
        stats.work.add(found.work);
        stats.lay.found_path((path_ends(connection), None));
        stats.lay.rounds += usize::from(strict || rounds > 0);
        let near_end = |point: &Waypoint| point.via_to.is_none() && by_the_end(point.at);
        let first = found.points.iter().take_while(|point| point.via_to.is_none() && on_source(point.at)).count();
        let kept = found.points.len() - found.points[first..].iter().rev().take_while(|point| near_end(point)).count();
        let started = std::time::Instant::now();
        let bends = plan.repair.as_ref().filter(|_| !plan.experiment.shove_first && found.vias == 0 && kept - first >= 2)
            .and_then(|_| {
                if plan.plane_cost && layers.avoid_pour.is_none() && !strict && rounds == 0 && sized.is_none()
                    && let Some(bends) = repair_pour_bends(board, plan, connection, &mut worlds.tool, width)
                {
                    return Some(bends);
                }
                repair_bends(board, connection, &found.points[first..kept])
            })
            .filter(|p| p.as_slice() != &found.points[first..kept]);
        let trims = [&found.points[first..kept], &found.points[first..], &found.points[..]];
        let entry = plan.repair.as_ref().filter(|_| !plan.experiment.shove_first)
            .and_then(|_| repair_via_entry(board, connection, trims[0]));
        let direct = plan.repair.is_some() && !plan.experiment.shove_first && !trims[0].is_empty()
            && (connection.from.x == connection.to.x || connection.from.y == connection.to.y)
            && matches!((connection.source, connection.target),
                (ItemRef::Pad { .. }, ItemRef::Track(_)) | (ItemRef::Track(_), ItemRef::Pad { .. }))
            && layers.target.contains(&found.start_layer)
            && found.points.iter().all(|p| p.via_to.is_none() && p.width.is_none())
            && worlds.tool.segment_free(connection.from, connection.to, found.start_layer, net_handle(connection.net), width);
        let shortcut = bends.as_ref().map(|p| p.as_slice()).or_else(|| direct.then_some(&[][..]));
        let guarded = guard.as_ref().and_then(|_| {
            let (last, before) = trims[1].split_last()?;
            (last.at == connection.to && last.via_to.is_none() && last.width.is_none() && before.len() > trims[0].len()).then_some(before)
        });
        for (trim, points) in shortcut.into_iter().chain(entry.as_deref()).chain(guarded).chain(trims).enumerate() {
            if job.cancelled() {
                return Err(STOPPED.to_string());
            }
            stats.lay.tries += 1;
            worlds.tool.reset_sizes();
            let shove_first = plan.experiment.shove_first && trim == 0;
            worlds.tool.set_mode(if shove_first { PnsMode::Shove } else { PnsMode::Walkaround });
            let chosen = (sizes.is_some() || sized.is_some()).then(|| worlds.tool.size_choice());
            if let Some((width, diameter, drill)) = sizes {
                worlds.tool.change_sizes(|choice| {
                    choice.use_custom_sizes(Some(width), Some(diameter), Some(drill));
                    choice.use_connected_track_width = false;
                });
            }
            let outcome = follow(&mut worlds.tool, &board.nets, connection, found.start_layer, points, sizes.map(|sizes| sizes.0), found.points.last().and_then(|point| point.width), (diameter, drill), &on_target, shove_first, &mut stuck);
            if let Some(chosen) = chosen {
                worlds.tool.change_sizes(|choice| *choice = chosen);
                worlds.tool.keep_vias_at_board_minimum(true);
            }
            worlds.tool.change_settings(|settings| {
                settings.snap_to_pads = true;
                settings.snap_to_tracks = true;
            });
            match outcome {
                Ok(()) => {
                    let changes = worlds.tool.take_changes();
                    if trim == 0 && shortcut.is_some() && let Some(scope) = &plan.repair {
                        let fits = changes.iter().all(|change| {
                            let BoardChange::Add { item, .. } = change else { return false };
                            matches!(item, BoardTrack::Track(t) if t.net == connection.net && t.layer == found.start_layer && t.width == width)
                                && scope.region.contains_box(&crate::pcb::item_bbox::track_bbox(board, item))
                        });
                        if !fits || !(1..=3).contains(&changes.len()) {
                            stats.lay.reject("the local detour did not fit in three tracks");
                            stats.lay.discard(worlds)?;
                            continue;
                        }
                    }
                    if let Some(original) = crossing_width {
                        let mut vias = [0; 2];
                        let valid = changes.iter().all(|change| match change {
                            BoardChange::Add { item: BoardTrack::Track(t), .. } => {
                                t.net == connection.net && t.width == original
                                    && (!bridge || t.layer != found.start_layer || bridge_end(t.start).is_some_and(|end| bridge_end(t.end) == Some(end)))
                            }
                            BoardChange::Add { item: BoardTrack::Via(v), .. } => {
                                let end = if bridge { bridge_end(v.pos) } else { Some(0) };
                                let Some(end) = end else { return false };
                                vias[end] += 1;
                                v.net == connection.net
                            }
                            _ => false,
                        });
                        if bridge && (!valid || vias != [1, 1]) {
                            stats.lay.discard(worlds)?;
                            return Err("PlaneSplit: the bridge needs the original width and one via near each end".into());
                        }
                        if !bridge && (!valid || vias != [1, 0]) {
                            stats.lay.discard(worlds)?;
                            return Err("PlaneSplit: the detour changed width or did not use exactly one via".to_string());
                        }
                    }
                    if changes.iter().filter_map(written).any(|item| matches!(item, BoardTrack::Via(via) if no_via(via.pos))) {
                        stats.lay.reject("the router moved a via to a place that takes none");
                        reasons.push("the router moved a via to a place that takes none".to_string());
                        stats.lay.discard(worlds)?;
                        continue;
                    }
                    if request.plane.as_ref().is_some_and(|plane| plane.crosses(&changes,connection.net)) {
                        stats.lay.reject("PlaneSplit");
                        reasons.push("PlaneSplit: the laid track crosses a gap in the reference plane".into());
                        stats.lay.discard(worlds)?;
                        continue;
                    }
                    worlds.keep(&changes)?;
                    stats.lay.accepted += 1;
                    if trim == 0 {
                        stats.lay.accepted_first((path_ends(connection), None));
                    }
                    stats.found += 1;
                    stats.laid += 1;
                    stats.vias += found.vias;
                    stats.tight += found.tight;
                    stats.lay_ns += started.elapsed().as_nanos() as u64;
                    stats.narrowing = narrow.map(|(width, because)| {
                        let because = format!("{} has room for {} mm", end_name(board, because), f64::from(width) / 1e6);
                        json!({ "net": board.nets[connection.net as usize], "from": end_name(board, connection.source), "to": end_name(board, connection.target), "width_nm": width, "class_width_nm": class_width, "because": because })
                    });
                    return Ok(changes);
                }
                Err(why) => {
                    stats.lay.reject(&why);
                    reasons.push(if strict { format!("with margin: {why}") } else { why });
                    worlds.clean()?;
                }
            }
        }
        stats.lay_ns += started.elapsed().as_nanos() as u64;
        if strict {
            break;
        }
        if job.cancelled() {
            return Err(STOPPED.to_string());
        }
        rounds += 1;
        if found.band.is_empty() || rounds > PINCH_ROUNDS {
            strict = true;
            continue;
        }
        if found.pinches.is_empty() {
            guessed = true;
            closed.extend_from_slice(&found.band);
        }
        closed.extend(found.pinches.iter().map(|pinch| pinch.cell));
        if let Some(tightest) = found.pinches.iter().min_by_key(|pinch| pinch.neck.slack)
            && widest.is_none_or(|neck| tightest.neck.slack > neck.slack)
        {
            widest = Some(tightest.neck);
        }
    }
    stats.found += 1;
    stats.narrow = stuck.map(|at| (None, at));
    reasons.dedup();
    Err(format!("the router could not lay the path of the field search: {}", reasons.join("; ")))
}

fn target_sizes(tool: &mut RouterTool, connection: &Connection, layers: &Layers, route_layers: &[PcbLayerId]) -> Option<(i32, i32, i32)> {
    let &layer = layers.target.iter().find(|layer| route_layers.contains(layer))?;
    tool.reset_sizes();
    tool.set_mode(PnsMode::Walkaround);
    tool.set_active_layer(layer);
    let started = tool.start(connection.to, net_handle(connection.net));
    let sizes = tool.route_sizes();
    tool.abort();
    started.ok().map(|()| sizes)
}

fn most_narrowed(connection: &Connection) -> i32 {
    if crate::backplane::compatible() && apart(connection.from, connection.to) <= SHORT_LINK { 4 } else { 2 }
}

fn exit_width(tool: &mut RouterTool, connection: &Connection, layers: &Layers, route_layers: &[PcbLayerId], class_width: i32, floor: i32) -> Option<(i32, ItemRef)> {
    let ends = [(connection.from, connection.to, connection.source, &layers.source), (connection.to, connection.from, connection.target, &layers.target)];
    let floor = ends
        .iter()
        .flat_map(|&(at, _, _, end_layers)| end_layers.iter().filter(|layer| route_layers.contains(layer)).map(move |&layer| (at, layer)))
        .filter_map(|(at, layer)| tool.width_rule_min(at, net_handle(connection.net), layer))
        .fold(floor, i32::max);
    let mut narrowest: Option<(i32, ItemRef)> = None;
    for (at, other, item, end_layers) in ends {
        let along = f64::from(other.x - at.x).hypot(f64::from(other.y - at.y)).max(1.0);
        let step = |from: i32, to: i32| (f64::from(to - from) / along * f64::from(EXIT_PROBE)).round() as i32;
        let toward = V2::new(at.x + step(at.x, other.x), at.y + step(at.y, other.y));
        for &layer in end_layers.iter().filter(|layer| route_layers.contains(layer)) {
            let widest = std::iter::successors(Some(class_width), |width| Some(width - WIDTH_STEP))
                .take_while(|&width| width >= floor)
                .find(|&width| tool.segment_free(at, toward, layer, net_handle(connection.net), width + EXIT_MARGIN));
            if let Some(width) = widest.filter(|&width| width < narrowest.map_or(class_width, |(narrow, _)| narrow)) {
                narrowest = Some((width, item));
            }
        }
    }
    narrowest
}

fn neck_report(board: &Board, neck: &field::Neck, (width, diameter, drill): (i32, i32, i32), floor: i32, stats: &mut FieldStats) -> String {
    let what = if neck.layer.is_some() { format!("a {} um track", width / 1000) } else { format!("a via of {} um with a {} um hole", diameter / 1000, drill / 1000) };
    let place = neck.layer.map_or_else(String::new, |layer| format!(" on {}", board.layer_name(layer)));
    let short = (999 - neck.slack) / 1000;
    let by = neck.blocker.map_or_else(String::new, |blocker| {
        let name = usize::try_from(blocker.net).ok().and_then(|net| board.nets.get(net)).map_or("an item without a net", |name| name.as_str());
        format!(": {name} is {} um away and the rules need {} um", blocker.gap / 1000, blocker.needed / 1000)
    });
    stats.narrow = Some((neck.layer, neck.at));
    stats.neck = Some(json!({
        "at": [neck.at.x, neck.at.y], "layer": neck.layer.map(|layer| board.layer_name(layer)), "via": neck.layer.is_none(), "short_nm": -neck.slack, "proven": neck.proven,
        "width_nm": if neck.layer.is_some() { width } else { diameter }, "min_width_nm": floor,
        "blocker_uuid": neck.blocker.and_then(|b| b.uuid).map(|id| id.to_string()),
        "blocker_net": neck.blocker.and_then(|blocker| usize::try_from(blocker.net).ok()).and_then(|net| board.nets.get(net)), "gap_nm": neck.blocker.map(|blocker| blocker.gap), "needed_nm": neck.blocker.map(|blocker| blocker.needed),
    }));
    format!(
        "no path: the widest way to the end is {short} um too narrow for {what} at ({:.3}, {:.3}) mm{place}{by}{}",
        f64::from(neck.at.x) / 1e6,
        f64::from(neck.at.y) / 1e6,
        if neck.proven { "" } else { "; not proven at this search pitch" }
    )
}

const PAIR_TRIM: i64 = 1_000_000;

fn follow_pair(tool: &mut RouterTool, from: V2, to: V2, start_layer: PcbLayerId, points: &[Waypoint], plain_via: (i32, i32), shove_first: bool) -> Result<(), String> {
    tool.reset_sizes();
    tool.set_mode(if shove_first { PnsMode::Shove } else { PnsMode::Walkaround });
    tool.set_diff_pair(true);
    tool.set_active_layer(start_layer);
    tool.start(from, crate::router::pns_item::NetHandle::NULL).map_err(|failure| failure.reason)?;
    let stopped = |tool: &mut RouterTool, at: V2| {
        let why = tool.head_failure().map_or("the pair does not fit".to_string(), |failure| format!("{} at ({:.3}, {:.3}) mm", failure.reason, f64::from(failure.at.x) / 1e6, f64::from(failure.at.y) / 1e6));
        format!("{why}, on the way to ({:.3}, {:.3}) mm", f64::from(at.x) / 1e6, f64::from(at.y) / 1e6)
    };
    for point in points {
        tool.move_to(point.at);
        if let Some(layer) = point.via_to {
            size_via(tool, point.via_size, plain_via);
            tool.layer_event(LayerEvent::Via { via_type: ViaType::Through, select_layer: Some(layer) }).map_err(|failure| failure.reason)?;
        }
        if !tool.pair_head_fixable() {
            return Err(stopped(tool, point.at));
        }
        if tool.fix(point.at) {
            return Err("the pair ended before its end".to_string());
        }
    }
    tool.move_to(to);
    if !tool.pair_head_fixable() {
        return Err(stopped(tool, to));
    }
    if !tool.fix(to) {
        return Err("the pair ends on no item of its two nets".to_string());
    }
    Ok(())
}

pub(super) fn field_leg(worlds: &mut Worlds, board: &Board, plan: &Plan, leg: &super::pcb_route_pairs::PairLeg, stats: &mut FieldStats) -> Result<(Vec<BoardChange>, usize), String> {
    let (p, n) = (&plan.connections[leg.p], &plan.connections[leg.n]);
    let layers = &plan.layers_for[leg.p];
    let route_layers = field_layers(layers);
    let Some(&first) = layers.source.iter().find(|layer| route_layers.contains(layer)) else { return Err("the start pads are on no signal layer".to_string()) };
    let tool = &mut worlds.tool;
    tool.reset_sizes();
    tool.set_mode(PnsMode::Walkaround);
    tool.set_diff_pair(true);
    tool.set_active_layer(first);
    let started = tool.start(p.from, crate::router::pns_item::NetHandle::NULL);
    let (_, via, drill) = tool.route_sizes();
    let (width, gap, via_gap) = tool.pair_sizes();
    tool.abort();
    tool.set_diff_pair(false);
    worlds.clean()?;
    started.map_err(|failure| failure.reason)?;
    let middle = |a: V2, b: V2| V2::new(((i64::from(a.x) + i64::from(b.x)) / 2) as i32, ((i64::from(a.y) + i64::from(b.y)) / 2) as i32);
    let (from, to) = (middle(p.from, leg.n_from), middle(p.to, leg.n_to));
    let ends: Vec<_> = [p.source, p.target, n.source, n.target]
        .into_iter()
        .filter_map(|item| match board.item(item) {
            Item::Pad(pad) => Some(pad.hit_tester(PAD_ERROR)),
            _ => None,
        })
        .collect();
    let pair_via = 2 * via + via_gap;
    let ban = ViaBan::of(board, &worlds.kept, pair_via, via + via_gap + drill, worlds.tool.hole_to_hole_min());
    let no_via = |at: V2| !ban.clear(at) || ends.iter().any(|hit| hit(at, pair_via / 2));
    stats.tiles.sync(board, &worlds.kept, worlds.tool.clearances_read_only_item_classes());
    let sized = worlds.rules.filter(|rules| rules.borrow().sizes_vary()).map(|rules| (rules, rules.borrow_mut().reference(p.net, first, from)));
    let area = |layer: PcbLayerId, at: V2| {
        let (single, spacing) = sized.map_or(((width, via, drill), gap), |(rules, reference)| {
            let mut rules = rules.borrow_mut();
            (rules.fit(p.net, layer, at, reference, (width, via, drill)), rules.pair_gap(p.net, layer, at, reference, gap))
        });
        let (width, via, drill) = single;
        field::Fit { width: 2 * width + spacing, diameter: 2 * via + via_gap, drill: via + via_gap + drill, via: (via, drill) }
    };
    let banning = worlds.rules.filter(|rules| rules.borrow().has_disallows());
    let allows = |layer: Option<PcbLayerId>, at: V2| banning.is_none_or(|rules| {
        let mut rules = rules.borrow_mut();
        [p.net, n.net].into_iter().all(|net| match layer {
            Some(layer) => rules.allows_track(net, layer, at),
            None => rules.allows_via(net, at),
        })
    });
    let request = field::Request { retry_max: plan.retry_max, keepouts:plan.dfm.then_some(&plan.keepouts), experiment: plan.experiment, plane:plan.map.penalty(plan,p.net,false,None), job: worlds.job, no_via: &no_via, net: net_handle(p.net), partner: Some(net_handle(n.net)), from, to, source: layers.source.clone(), target: layers.target.clone(), layers: route_layers, width: 2 * width + gap, diameter: pair_via, drill: via + via_gap + drill, vias: plan.vias, via_cost: plan.via_cost, at_end: &|_| true, own: None, area: sized.is_some().then_some(&area), allows: banning.is_some().then_some(&allows), bias: None, guard: None };
    stats.searched += 1;
    let found = match field::search(&mut worlds.tool, &request, false, &[], &mut stats.tiles) {
        Ok(found) => found,
        Err(blocked) => {
            stats.lay.pair_misses += usize::from(!blocked.cancelled);
            stats.work.add(blocked.work);
            return Err(match blocked.neck {
                Some(neck) => format!(
                    "no way for the pair as one track of {} um{}: {} um too narrow at ({:.3}, {:.3}) mm{}",
                    (2 * width + gap) / 1000,
                    if neck.layer.is_some() { String::new() } else { format!(", a via pair needs {} um", pair_via / 1000) },
                    (999 - neck.slack) / 1000,
                    f64::from(neck.at.x) / 1e6,
                    f64::from(neck.at.y) / 1e6,
                    neck.layer.map_or_else(String::new, |layer| format!(" on {}", board.layer_name(layer)))
                ),
                None => blocked.reason,
            });
        }
    };
    stats.work.add(found.work);
    stats.found += 1;
    stats.lay.found_path((path_ends(p), Some(path_ends(n))));
    stats.lay.tries += 1;
    let pair = board.net_name(p.net).to_string();
    stats.lay.pairs.entry(pair).or_default()[0] += 1;
    let far = |point: &Waypoint, end: V2| point.via_to.is_some() || i64::from(point.at.x - end.x).abs().max(i64::from(point.at.y - end.y).abs()) >= PAIR_TRIM;
    let first_kept = found.points.iter().take_while(|point| !far(point, from)).count();
    let last_kept = found.points.len() - found.points[first_kept..].iter().rev().take_while(|point| !far(point, to)).count();
    let started = std::time::Instant::now();
    let chosen = sized.is_some().then(|| worlds.tool.size_choice());
    let prior = plan.experiment.shove_first.then(|| worlds.tool.settings());
    if prior.is_some() {
        worlds.tool.change_settings(|settings| {
            settings.snap_to_pads = true;
            settings.snap_to_tracks = true;
        });
    }
    let outcome = follow_pair(&mut worlds.tool, p.from, p.to, found.start_layer, &found.points[first_kept..last_kept], (via, drill), plan.experiment.shove_first);
    if let Some(chosen) = chosen {
        worlds.tool.change_sizes(|choice| *choice = chosen);
        worlds.tool.keep_vias_at_board_minimum(true);
    }
    if let Some(settings) = prior {
        worlds.tool.change_settings(|s| *s = settings);
    }
    worlds.tool.set_diff_pair(false);
    let elapsed = started.elapsed().as_nanos() as u64;
    stats.lay_ns += elapsed;
    stats.lay.pair_ns += elapsed;
    stats.lay.per_connection.push(elapsed);
    match outcome {
        Ok(()) => {
            let changes = worlds.tool.take_changes();
            worlds.keep(&changes)?;
            Ok((changes,found.vias))
        }
        Err(why) => {
            stats.lay.reject(&why);
            worlds.clean()?;
            Err(format!("the pair router could not lay the centre line of the field search: {why}"))
        }
    }
}
