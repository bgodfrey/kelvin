use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use serde_json::{Value, json};

use super::CommandError;
use super::args::Args;
use super::job::{Job, Stop};
use super::pcb_route::RouterInputs;
use super::pcb_route_auto::{Connection, Plan, Routed, planes};
use super::pcb_route_intent::DesignIntent;
use super::pcb_route_limits::CopperIds;
use super::pcb_route_protect::Protect;
use super::pcb_route_verify::{PLACEMENT, window::Window};
use crate::geom::box2::Box2I;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::{Item, ItemRef};
use crate::pcb::connectivity::{ConnectivityData, UnconnectedEdge};
use crate::pcb::item_bbox::{footprint_bbox, track_bbox};
use crate::pcb::track::{BoardTrack, Track};
use crate::router::pns_kicad_iface::BoardChange;

#[derive(Clone)]
struct RemoteAnchor {
    net: i32,
    pad: V2,
    tip: V2,
    bounds: Box2I,
}

#[derive(Clone)]
pub(super) struct Scope {
    pub(super) region: Box2I,
    reach: Vec<RemoteAnchor>,
    deferred: usize,
    ripped: Vec<Kiid>,
    trims: Vec<BoardChange>,
    conflicts_only: bool,
    nets: BTreeSet<i32>,
    kept: usize,
    scope_ms: f64,
    window_ms: f64,
}

fn crosses_pad_row(fp: &crate::pcb::footprint::Footprint, track: &Track, end: V2, tip: V2, width: i32) -> bool {
    let start = if track.start == end { track.end } else { track.start };
    let across = |a: i32, b: i32, p: i32| a.min(b) < p && p < a.max(b);
    fp.pads.iter().any(|pad| {
        pad.net != track.net && pad.hit_test_on_layer(tip, width / 2, track.layer, super::pcb_route_auto::PAD_ERROR)
            && fp.pads.iter().any(|other| {
                start.y == end.y && other.pos.y == pad.pos.y && across(start.x, tip.x, other.pos.x)
                    || start.x == end.x && other.pos.x == pad.pos.x && across(start.y, tip.y, other.pos.y)
            })
    })
}

fn turn_stubs(board: &Board, inputs: &RouterInputs, region: Box2I, turns: &[(u32, V2, V2)], job: &Job) -> Result<Vec<(u32, BoardTrack)>, CommandError> {
    let mut trial = board.clone();
    trial.zones.retain(|zone| zone.is_rule_area);
    let mut stubs = Vec::new();
    let mut ids = CopperIds::new(board, []);
    let mut area = Box2I::default();
    for &(index, tip, pad) in turns {
        let BoardTrack::Track(track) = &board.tracks[index as usize] else { continue };
        let mut stub = BoardTrack::Track(Track { start: tip, mid: None, end: pad, locked: false, ..track.clone() });
        let bbox = track_bbox(board, &stub);
        if !region.contains_box(&bbox) {
            continue;
        }
        ids.assign(&mut stub);
        area.merge(&bbox);
        trial.tracks.push(stub.clone());
        stubs.push((index, stub));
    }
    if stubs.is_empty() {
        return Ok(stubs);
    }
    let added: BTreeSet<_> = stubs.iter().map(|(_, stub)| stub.uuid()).collect();
    let Ok(window) = Window::for_edit(&trial, inputs, Some(&added)) else { return Ok(Vec::new()) };
    let found = window.check_edit(area, &PLACEMENT, job).map_err(CommandError::Refused)?;
    Ok(stubs.into_iter().filter(|(_, stub)| !found.iter().any(|v| v.items.contains(&stub.uuid()))).collect())
}

impl Scope {
    fn read(board: &Board, args: &Args, inputs: &RouterInputs, intent: Option<&DesignIntent>, job: &Job) -> Result<Option<Self>, CommandError> {
        let Some(names) = args.opt_texts("moved") else { return Ok(None) };
        let start = Instant::now();
        if names.is_empty()
            || args.opt_texts("nets").is_some()
            || args.opt_ids("items").is_some()
            || args.opt_texts("unlock_nets").is_some()
            || args.opt_json("unlock_regions_mm").is_some()
        {
            return Err(CommandError::argument(
                "moved",
                "select one or more references without nets, items or unlock arguments".into(),
            ));
        }
        let mut region = Box2I::default();
        let mut owners = HashSet::new();
        let mut items = HashSet::new();
        let mut nets = BTreeSet::new();
        for name in names {
            let mut matches = board.footprints.iter().enumerate().filter(|(_, fp)| fp.reference() == name);
            let Some((index, fp)) = matches.next() else {
                return Err(CommandError::argument("moved", format!("no footprint {name}")));
            };
            if matches.next().is_some() {
                return Err(CommandError::argument("moved", format!("more than one footprint named {name}")));
            }
            owners.insert(index as u32);
            items.insert(fp.uuid);
            region.merge(&footprint_bbox(board, fp, false).ok_or_else(|| CommandError::argument("moved", format!("no geometry for {name}")))?);
            for pad in fp.pads.iter() {
                items.insert(pad.uuid);
                if pad.net > 0 {
                    nets.insert(pad.net);
                }
            }
        }
        let halo = (((region.width() as f64).hypot(region.height() as f64) / 2.).round() as i32).max(3_000_000);
        region.inflate_by(halo);
        let window = Instant::now();
        let findings = Window::new(board, inputs).check_edit(region, &PLACEMENT, job).map_err(CommandError::Refused)?;
        let conflicts: HashSet<_> = findings
            .iter()
            .filter(|v| v.items.iter().any(|id| items.contains(id)))
            .flat_map(|v| v.items.iter().copied())
            .collect();
        let mut window_ms = window.elapsed().as_secs_f64() * 1000.;
        let touches = |item| matches!(item,ItemRef::Pad { footprint, .. } if owners.contains(&footprint));
        let connectivity = ConnectivityData::build(&mut board.clone());
        let edges = connectivity.unconnected_edges();
        let mut damaged = BTreeSet::new();
        let mut detached = HashSet::new();
        let mut reach = Vec::new();
        let mut deferred = 0;
        let mut turns: Vec<(u32, V2, V2)> = Vec::new();
        let protect = Protect::read(board, args)?;
        for edge in edges {
            if !nets.contains(&edge.net) || (!touches(edge.source) && !touches(edge.target)) {
                continue;
            }
            damaged.insert(edge.net);
            let ends = [
                (edge.source, edge.target, edge.source_pos, edge.target_pos),
                (edge.target, edge.source, edge.target_pos, edge.source_pos),
            ];
            for (item, other, pos, pad) in ends {
                let ItemRef::Track(index) = item else { continue };
                if !region.contains(pos) && touches(other) {
                    if args.bool("retry") {
                        let mut bounds = region;
                        bounds.merge_point(pos).inflate_by(halo);
                        reach.push(RemoteAnchor { net: edge.net, pad, tip: pos, bounds });
                    } else {
                        deferred += 1;
                    }
                    continue;
                }
                if let Some(tip) = connectivity.test_track_endpoint_dangling(board, item, true) {
                    if let (Item::Track(track), Item::Pad(pad)) = (board.item(item), board.item(other))
                        && track.mid.is_none() && board.item_layer_set(other).contains(track.layer)
                        && region.contains(tip) && region.contains(pad.pos)
                        && tip == pos
                    {
                        let leg = tip - if track.start == tip { track.end } else { track.start };
                        let gap = pad.pos - tip;
                        if leg.cross(gap) == 0 && leg.dot(gap) > 0 {
                            continue;
                        }
                        if leg.dot(gap) >= 0 && (gap.x == 0 || gap.y == 0) && protect.allows(intent, edge.net, track.layer) {
                            if !turns.iter().any(|&(turn, ..)| turn == index) {
                                turns.push((index, tip, pad.pos));
                            }
                            continue;
                        }
                    }
                    detached.insert(board.tracks[index as usize].uuid());
                }
            }
        }
        let mut stubs = Vec::new();
        if !turns.is_empty() {
            let window = Instant::now();
            stubs = turn_stubs(board, inputs, region, &turns, job)?;
            window_ms += window.elapsed().as_secs_f64() * 1000.;
            for &(index, ..) in &turns {
                if !stubs.iter().any(|&(stub, _)| stub == index) {
                    detached.insert(board.tracks[index as usize].uuid());
                }
            }
        }
        let mut ripped = Vec::new();
        let mut trims = Vec::new();
        let mut candidates = Vec::new();
        let mut kept = 0;
        let can_edit = |item: &BoardTrack| !protect.kept(board, item) && !intent.and_then(|i| i.get(item.net())).is_some_and(|i| i.protect || i.skip);
        for (index, item) in board.tracks.iter().enumerate() {
            if !region.contains_box(&track_bbox(board, item)) {
                continue;
            }
            let net = item.net();
            let editable = can_edit(item);
            if editable && (detached.contains(&item.uuid()) || conflicts.contains(&item.uuid())) {
                ripped.push(item.uuid());
                if net > 0 {
                    damaged.insert(net);
                }
            } else {
                if editable {
                    candidates.push((index, item));
                }
                kept += 1;
            }
        }
        stubs.retain(|(index, _)| {
            let item = &board.tracks[*index as usize];
            can_edit(item) && !ripped.contains(&item.uuid())
        });
        let anchored: HashSet<_> = stubs.iter().map(|&(index, _)| board.tracks[index as usize].uuid()).collect();
        let conflicts_only = stubs.is_empty() && ripped.iter().all(|id| conflicts.contains(id));
        if conflicts_only && !ripped.is_empty() {
            let mut removed: HashSet<_> = ripped.iter().copied().collect();
            let mut cut = board.clone();
            cut.tracks.retain(|item| !removed.contains(&item.uuid()));
            let reconnect: BTreeSet<_> = ConnectivityData::build(&mut cut)
                .unconnected_edges()
                .into_iter()
                .filter(|edge| region.contains(edge.source_pos) && region.contains(edge.target_pos))
                .map(|edge| edge.net)
                .collect();
            candidates.retain(|(index, item)| {
                damaged.contains(&item.net())
                    && !reconnect.contains(&item.net())
                    && connectivity
                        .test_track_endpoint_dangling(board, ItemRef::Track(*index as u32), true)
                        .is_none()
            });
            loop {
                let before = ripped.len();
                candidates.retain(|(index, item)| {
                    let deleted = |other| matches!(other,ItemRef::Track(i) if removed.contains(&board.tracks[i as usize].uuid()));
                    if connectivity
                        .test_track_endpoint_dangling_without(board, ItemRef::Track(*index as u32), true, &deleted)
                        .is_none()
                    {
                        return true;
                    }
                    removed.insert(item.uuid());
                    ripped.push(item.uuid());
                    kept -= 1;
                    false
                });
                if before == ripped.len() {
                    break;
                }
            }
        }
        if !conflicts_only {
            let removed: HashSet<_> = ripped.iter().copied().collect();
            let editable: HashSet<_> = candidates.iter().map(|(_, item)| item.uuid()).collect();
            for (index, item) in candidates {
                let BoardTrack::Track(track) = item else { continue };
                if ripped.contains(&track.uuid) || anchored.contains(&track.uuid) || track.mid.is_some() || !damaged.contains(&track.net) {
                    continue;
                }
                let id = ItemRef::Track(index as u32);
                let deleted = |other| matches!(board.item(other), Item::Track(t) if removed.contains(&t.uuid));
                if connectivity.connected_pads(id).is_empty()
                    && let [a, b] = connectivity.connected_tracks(id).as_slice()
                    && deleted(*a) != deleted(*b)
                    && let Item::Track(bend) = board.item(if deleted(*a) { *a } else { *b })
                    && bend.net == track.net && bend.layer == track.layer && bend.mid.is_none() && bend.width > track.width
                    && bend.start.x.abs_diff(bend.end.x) == bend.start.y.abs_diff(bend.end.y)
                    && let Some(end) = connectivity.test_track_endpoint_dangling_without(board, id, true, &deleted)
                    && let Some((_, tip)) = [(bend.start, bend.end), (bend.end, bend.start)].into_iter().find(|&(p, _)| p == end)
                    && owners.iter().any(|&i| crosses_pad_row(&board.footprints[i as usize], track, end, tip, bend.width))
                {
                    ripped.push(track.uuid);
                    kept -= 1;
                    let far = connectivity.connected_tracks(if deleted(*a) { *a } else { *b });
                    for run in far.into_iter().filter(|&n| deleted(n)) {
                        let Item::Track(run_track) = board.item(run) else { continue };
                        if run_track.mid.is_some() || run_track.net != track.net || run_track.layer != track.layer
                            || (run_track.start != tip && run_track.end != tip)
                        {
                            continue;
                        }
                        for tail in connectivity.connected_tracks(run) {
                            let Item::Track(t) = board.item(tail) else { continue };
                            if t.net == track.net && editable.contains(&t.uuid) && !ripped.contains(&t.uuid)
                                && t.mid.is_none() && t.layer == track.layer && t.start.x.abs_diff(t.end.x) == t.start.y.abs_diff(t.end.y)
                                && [t.start, t.end].iter().any(|&p| p == run_track.start || p == run_track.end)
                                && connectivity.connected_tracks(tail).len() == 2 && connectivity.connected_pads(tail).is_empty()
                            {
                                ripped.push(t.uuid);
                                kept -= 1;
                            }
                        }
                    }
                    continue;
                }
                let Some(free) = connectivity.test_track_endpoint_dangling(board, id, true) else { continue };
                let joint = if free == track.start { track.end } else { track.start };
                let pads = connectivity.connected_pads(id);
                let neighbors = connectivity.connected_tracks(id);
                if let ([pad], [other]) = (pads.as_slice(), neighbors.as_slice())
                    && touches(*pad)
                    && let Item::Pad(p) = board.item(*pad)
                    && p.net == track.net
                    && let Item::Track(neighbor) = board.item(*other)
                    && (neighbor.start == joint || neighbor.end == joint)
                    && p.pos != joint && p.pos != free
                    && !p.hit_test(joint, 0, super::pcb_route_auto::PAD_ERROR)
                    && crate::geom::seg::Seg::new(free, joint).contains(p.pos)
                    && !p.hit_test(free, track.width / 2, super::pcb_route_auto::PAD_ERROR)
                {
                    let mut shortened = track.clone();
                    if free == track.start {
                        shortened.start = p.pos;
                    } else {
                        shortened.end = p.pos;
                    }
                    trims.push(BoardChange::Modify(BoardTrack::Track(shortened)));
                    kept -= 1;
                    continue;
                }
                if let ([pad], [other]) = (pads.as_slice(), neighbors.as_slice())
                    && touches(*pad)
                    && let Item::Pad(p) = board.item(*pad)
                    && p.net == track.net && p.hit_test(joint, 0, super::pcb_route_auto::PAD_ERROR)
                    && let Item::Track(next) = board.item(*other)
                    && next.net == track.net && (next.start == joint || next.end == joint)
                    && !ripped.contains(&next.uuid) && connectivity.connected_pads(*other).contains(pad)
                    && connectivity.connected_tracks(*other).iter().any(|neighbor| {
                        matches!(board.item(*neighbor), Item::Track(t) if t.net == track.net && ripped.contains(&t.uuid))
                    })
                {
                    ripped.push(track.uuid);
                    kept -= 1;
                    if editable.contains(&next.uuid) && next.mid.is_none()
                        && board.tracks.iter().filter(|t| t.net() == track.net && removed.contains(&t.uuid())).nth(1).is_some()
                        && connectivity.connected_pads(*other) == [*pad]
                        && connectivity.connected_tracks(*other).iter().all(|&n| n == id || deleted(n))
                    {
                        ripped.push(next.uuid);
                        kept -= 1;
                    }
                }
            }
        }
        trims.extend(stubs.into_iter().map(|(_, item)| BoardChange::Add { item, group: None }));
        if job.stop() != Stop::Run {
            return Err(CommandError::Refused("repair stopped before routing".into()));
        }
        Ok(Some(Self {
            region,
            reach,
            deferred,
            conflicts_only,
            ripped,
            trims,
            nets: damaged,
            kept,
            scope_ms: start.elapsed().as_secs_f64() * 1000. - window_ms,
            window_ms,
        }))
    }

    fn reconnect_branch(&self, after: &Board, connectivity: &ConnectivityData, edges: &mut [UnconnectedEdge], net: i32, ends: &[(ItemRef, V2)]) {
        let mut unused = ends.iter().copied().filter(|&(item, point)| {
            connectivity.test_track_endpoint_dangling(after, item, true) == Some(point)
                && !edges.iter().any(|e| e.net == net && (e.source_pos == point || e.target_pos == point))
        });
        if let Some((item, point)) = unused.next() && unused.next().is_none() {
            let cluster = connectivity.connected_items_clean(after, item, false, true);
            let mut best = None;
            for (index, edge) in edges.iter().enumerate().filter(|(_, e)| e.net == net) {
                let (anchor, pos, pad) = match (edge.source, edge.target) {
                    (ItemRef::Pad { .. }, ItemRef::Track(_)) => (edge.target, edge.target_pos, edge.source_pos),
                    (ItemRef::Track(_), ItemRef::Pad { .. }) => (edge.source, edge.source_pos, edge.target_pos),
                    _ => continue,
                };
                if !ends.contains(&(anchor, pos)) || !self.region.contains(pad) {
                    continue;
                }
                let bridge = edges.iter().any(|e| e.net == net
                    && matches!((e.source, e.target), (ItemRef::Track(_), ItemRef::Track(_)))
                    && self.region.contains(e.source_pos) && self.region.contains(e.target_pos) &&
                    (e.source == anchor && cluster.contains(&e.target) || e.target == anchor && cluster.contains(&e.source)));
                if bridge || cluster.contains(&anchor) && edges.iter().filter(|e| e.net == net && self.region.contains(e.source_pos) && self.region.contains(e.target_pos) &&
                    (e.source_pos == pos || e.target_pos == pos)).count() > 1
                {
                    let key = ((pad - point).euclidean_norm(), index, bridge);
                    if best.is_none_or(|prior| key < prior) { best = Some(key); }
                }
            }
            if let Some((_, index, bridge)) = best {
                let edge = &mut edges[index];
                if matches!(edge.source, ItemRef::Pad { .. }) {
                    (edge.target, edge.target_pos) = (item, point);
                    if bridge {
                        std::mem::swap(&mut edge.source, &mut edge.target);
                        std::mem::swap(&mut edge.source_pos, &mut edge.target_pos);
                    }
                } else {
                    (edge.source, edge.source_pos) = (item, point);
                }
            }
        }
    }

    pub(super) fn add_cut_edges(&self, before: &Board, after: &Board, connectivity: &ConnectivityData, edges: &mut Vec<UnconnectedEdge>) {
        let removed: HashSet<_> = self.ripped.iter().copied().collect();
        let mut cuts = HashSet::new();
        for item in before.tracks.iter().filter(|item| removed.contains(&item.uuid())) {
            if let BoardTrack::Track(t) = item {
                for point in [t.start, t.end] {
                    cuts.insert((t.net, t.layer, point));
                }
            }
        }
        let mut ends = std::collections::BTreeMap::<_, Vec<_>>::new();
        for (index, item) in after.tracks.iter().enumerate() {
            if let BoardTrack::Track(t) = item {
                for point in [t.start, t.end] {
                    if cuts.remove(&(t.net, t.layer, point)) {
                        ends.entry(t.net).or_default().push((ItemRef::Track(index as u32), point));
                    }
                }
            }
        }
        for (net, ends) in ends {
            if ends.len() >= 2 {
                self.reconnect_branch(after, connectivity, edges, net, &ends);
            }
            let [(source, source_pos), (target, target_pos)] = ends.as_slice() else { continue };
            if source == target || source_pos == target_pos {
                continue;
            }
            let mut existing = edges.iter().filter(|edge| edge.net == net);
            if let Some(edge) = existing.next() {
                let anchor = match (edge.source, edge.target) {
                    (ItemRef::Pad { .. }, ItemRef::Track(_)) => (edge.target, edge.target_pos),
                    (ItemRef::Track(_), ItemRef::Pad { .. }) => (edge.source, edge.source_pos),
                    _ => continue,
                };
                if self.conflicts_only || existing.next().is_some() || !ends.contains(&anchor)
                    || !self.region.contains(edge.source_pos) || !self.region.contains(edge.target_pos)
                    || !ends.iter().all(|&(item, point)| connectivity.test_track_endpoint_dangling(after, item, true) == Some(point))
                {
                    continue;
                }
            } else if !self.conflicts_only {
                continue;
            }
            edges.push(UnconnectedEdge {
                net,
                source: *source,
                target: *target,
                source_pos: *source_pos,
                target_pos: *target_pos,
                visible: true,
            });
        }
    }

    fn includes(&self, edge: &Connection) -> bool {
        self.nets.contains(&edge.net) && (
            (self.region.contains(edge.from) && self.region.contains(edge.to)) ||
            self.reach.iter().any(|end| end.net == edge.net &&
                ((edge.from == end.pad && edge.to == end.tip) || (edge.from == end.tip && edge.to == end.pad)))
        )
    }

    pub(super) fn report(&self) -> Value {
        let r = self.region;
        let mut report = json!({"region":[r.left(),r.top(),r.right(),r.bottom()],"ripped":self.ripped.len(),"kept_in_region":self.kept,
            "scope_ms":self.scope_ms,"window_ms":self.window_ms,"status":if self.nets.is_empty() {"nothing to repair"} else {"planned"}});
        if self.deferred > 0 {
            report["outside"] = json!(self.deferred);
            report["hint"] = json!("Use moved with retry:true to reconnect these pads to existing copper outside the local area.");
        }
        report
    }

    pub(super) fn finish(&self, original: &Board, result: &mut Routed, job: &Job) -> Result<(), CommandError> {
        let mut filled_area = self.region;
        let was_outside = |id| original.tracks.iter().find(|t| t.uuid() == id)
            .is_some_and(|t| !self.region.contains_box(&track_bbox(original, t)));
        let outside = result.changes.iter().any(|change| match change {
            BoardChange::Add { item, .. } => {
                let bounds = track_bbox(original, item);
                filled_area.merge(&bounds);
                !self.region.contains_box(&bounds) && !self.reach.iter().any(|end| end.net == item.net() && end.bounds.contains_box(&bounds))
            }
            BoardChange::Modify(item) => was_outside(item.uuid()) || !self.region.contains_box(&track_bbox(original, item)),
            BoardChange::Remove(id) => was_outside(*id),
            BoardChange::MoveFootprint { .. } => true,
        });
        if outside {
            return Err(CommandError::Refused(
                "the repair would extend beyond the local area; the board was left unchanged".into(),
            ));
        }
        if job.stop() != Stop::Run {
            return Err(CommandError::Refused("Repair stopped before verification".into()));
        }
        let removal_only = !self.ripped.is_empty() && result.changes.is_empty();
        if !self.ripped.is_empty() && result.output["failed"].as_array().is_some_and(|rows| !rows.is_empty()) {
            return Err(CommandError::Refused(format!(
                "the repair could not replace all removed copper: {}",
                result.output["failed"]
            )));
        }
        if removal_only
            && (!self.conflicts_only
                || ConnectivityData::build(&mut original.clone())
                    .unconnected_edges()
                    .iter()
                    .any(|edge| self.nets.contains(&edge.net)))
        {
            return Err(CommandError::Refused(
                "the repair could not reconnect removed copper inside the repair area".into(),
            ));
        }
        result.shoved |= !self.ripped.is_empty();
        result.changes.splice(..0, self.ripped.iter().copied().map(BoardChange::Remove).chain(self.trims.iter().cloned()));
        result.output["repair"] = self.report();
        if filled_area != self.region {
            result.repair = Some(filled_area);
            result.output["repair"]["added_within_nm"] = json!([filled_area.left(),filled_area.top(),filled_area.right(),filled_area.bottom()]);
        }
        result.output["repair"]["route_ms"] = json!(job.elapsed().as_secs_f64() * 1000. - self.scope_ms - self.window_ms);
        if !self.nets.is_empty() {
            result.output["repair"]["status"] = json!(if removal_only {
                "removed conflicting copper"
            } else if result.changes.is_empty() {
                "no local route"
            } else {
                "routed"
            });
        }
        Ok(())
    }
}

pub(super) fn prepare(
    board: &Board,
    file: &Path,
    args: &Args,
    inputs: &RouterInputs,
    intent: Option<Arc<DesignIntent>>,
    job: &Job,
) -> Result<(Board, Plan), CommandError> {
    let scope = Scope::read(board, args, inputs, intent.as_deref(), job)?;
    let mut stripped;
    let source = if let Some(scope) = &scope {
        stripped = board.clone();
        super::pcb_route_limits::apply_to_board(&mut stripped, &scope.trims);
        let removed: HashSet<_> = scope.ripped.iter().copied().collect();
        stripped.tracks.retain(|item| !removed.contains(&item.uuid()));
        if !removed.is_empty() {
            for zone in &mut stripped.zones {
                if !zone.is_rule_area && scope.region.intersects(&crate::pcb::board_bbox::zone_bbox(zone)) {
                    zone.un_fill();
                }
            }
        }
        &stripped
    } else {
        board
    };
    let (base, prepared) = if scope.is_none() {
        planes::prepare_plan(source, inputs, job, args.bool("retry"))
    } else {
        planes::prepare(source, inputs, job)
    }.map_err(CommandError::Refused)?;
    let repair = scope.as_ref().filter(|scope| !scope.ripped.is_empty()).map(|scope| (scope, board));
    let mut plan = Plan::read_with_cuts(&base, file, args, repair, intent.as_deref())?;
    plan.prepared = prepared;
    plan.follow_project(args, inputs.project_file());
    plan.set_intent(&base, intent);
    if let Some(scope) = scope {
        let mut index = 0;
        plan.layers_for.retain(|_| {
            let edge = &plan.connections[index];
            index += 1;
            scope.includes(edge)
        });
        plan.connections.retain(|edge| scope.includes(edge));
        plan.skipped
            .retain(|skip| board.find_net_by_name(&skip.net).is_some_and(|net| scope.nets.contains(&net)));
        for edge in &mut plan.connections {
            if let (Item::Track(a), Item::Track(b)) = (base.item(edge.source), base.item(edge.target))
                && a.mid.is_none() && b.mid.is_none() && a.layer == b.layer && a.width == b.width
                && a.start.x != a.end.x && a.start.y != a.end.y && (b.start.x == b.end.x || b.start.y == b.end.y)
                && scope.trims.iter().any(|change| matches!(change, BoardChange::Modify(t) if t.net() == edge.net))
            {
                std::mem::swap(&mut edge.source, &mut edge.target);
                std::mem::swap(&mut edge.from, &mut edge.to);
            }
        }
        for (edge, layers) in plan.connections.iter().zip(&mut plan.layers_for) {
            if let (Item::Track(track), Item::Pad(_)) = (base.item(edge.source), base.item(edge.target))
                && layers.vias && layers.target.len() == 2 && layers.target.contains(&track.layer)
                && board.tracks.iter().any(|t| matches!(t, BoardTrack::Track(t) if t.net == edge.net && scope.ripped.contains(&t.uuid)
                    && t.width < track.width && (t.start == edge.from || t.end == edge.from)))
                && plan.connections.iter().any(|other| other.net == edge.net && matches!((other.source, other.target), (ItemRef::Track(_), ItemRef::Track(_))))
            {
                layers.target.retain(|&layer| layer != track.layer);
            }
            for (at, choices) in [(edge.from, &mut layers.source), (edge.to, &mut layers.target)] {
                if let Some(via) = base.tracks.iter().find_map(|t| match t {
                    BoardTrack::Via(v) if v.net == edge.net && v.pos == at => Some(v),
                    _ => None,
                }) {
                    let mut cut = board.tracks.iter().filter_map(|item| match item {
                        BoardTrack::Track(t) if t.net == via.net && (t.start == via.pos || t.end == via.pos)
                            && scope.ripped.contains(&t.uuid) => Some(t.layer),
                        _ => None,
                    });
                    if let Some(layer) = cut.next() && cut.next().is_none() && base.enabled_layers.contains(layer) {
                        *choices = vec![layer];
                    }
                }
            }
        }
        plan.repair = Some(scope);
    }
    plan.limit_layers();
    Ok((base, plan))
}

pub(super) fn apply_repair(commit: &mut super::commit::Commit, mut routed: Routed) -> Result<(), CommandError> {
    let before = commit.design().pcb().clone();
    let file = commit.design().file(super::design::DocId::Board).to_owned();
    let bounds = routed.repair.expect("repair bounds");
    let changed = !routed.changes.is_empty();
    super::pcb_route::apply(commit, routed.changes)?;
    let start = Instant::now();
    let board = commit.design().pcb();
    let zones: Vec<_> = board
        .zones
        .iter()
        .enumerate()
        .filter(|(_, z)| !z.is_rule_area && (!z.is_filled || bounds.intersects(&crate::pcb::board_bbox::zone_bbox(z))))
        .map(|(i, _)| i as u32)
        .collect();
    if changed && !zones.is_empty() {
        let mut filled = board.clone();
        let rules = commit.design().rules_source();
        let progress = crate::progress_reporter::ProgressReporter::new(1);
        let report = crate::pcb::zone_fill::fill_board_zones_subset_with_progress(&mut filled, &file, commit.project_file().ok(), &zones, &progress, rules.text, &rules.name);
        if let Some(message) = report.rules_refusal("the repair area was not refilled") {
            return Err(CommandError::Refused(format!("{message}. The board was left unchanged.")));
        }
        if !report.refill_converged || !report.refused.is_empty() || progress.is_cancelled() {
            return Err(CommandError::Refused(
                "Could not refill the repair area. The board was left unchanged.".into(),
            ));
        }
        super::commands::merge_filled(commit, &filled)?;
    }
    routed.output["repair"]["fill_ms"] = json!(start.elapsed().as_secs_f64() * 1000.);
    let start = Instant::now();
    let closed = if changed {
        let inputs = RouterInputs::of(commit.design(), commit.staged_project().as_deref(), None, None);
        super::pcb_route_verify::check_retained(&file, &inputs, before, commit.design().pcb())?
    } else {
        0
    };
    routed.output["repair"]["connections_closed"] = json!(closed);
    routed.output["repair"]["verify_ms"] = json!(start.elapsed().as_secs_f64() * 1000.);
    routed.output["repair"]["drc_new"] = json!(0);
    commit.output(routed.output);
    Ok(())
}

impl Scope {
    pub(super) fn publish(&self, log: &[super::pcb_route_auto::Entry], job: &Job) {
        if log.is_empty() || job.stop() != Stop::Run {
            return;
        }
        let changes: Vec<_> = self
            .ripped
            .iter()
            .copied()
            .map(BoardChange::Remove)
            .chain(self.trims.iter().cloned())
            .chain(log.iter().flat_map(|entry| entry.changes.iter().cloned()))
            .collect();
        job.publish(Arc::new(super::job::Checkpoint {
            unfilled: true,
            clean_len: 0,
            routed: log.iter().map(|entry| entry.of.len()).sum(),
            vias: super::pcb_route_report::vias_in(log),
            length_nm: super::pcb_route_report::added_length(&changes),
            elapsed_ms: job.elapsed().as_millis() as u64,
            changes: Arc::new(changes),
        }));
    }
}
