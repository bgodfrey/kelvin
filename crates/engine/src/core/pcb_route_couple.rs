use std::collections::{BTreeSet, HashSet};

use serde_json::{Value, json};

use crate::geom::V2;
use crate::geom::seg::Seg;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::drc::describe::track_length;
use crate::pcb::drc::dp_suffix::match_dp_suffix;
use crate::pcb::layer::{B_CU, F_CU, PcbLayerId};
use crate::pcb::track::BoardTrack;
use crate::router::pns_item::NetHandle;
use crate::router::pns_kicad_iface::BoardChange;
use crate::router::router_tool::RouterTool;

use super::job::Job;
use super::pcb_route::RouterInputs;
use super::pcb_route_auto::{Connection, Entry, Layers, Plan, Worlds, lands};
use super::pcb_route_connect::{FieldStats, field_leg, field_route};
use super::pcb_route_field::Bias;
use super::pcb_route_limits::{apply_to_board, built_on, written};
use super::pcb_route_verify::{BaseFills, Breach, breaches};
use super::pcb_route_pairs::{PairLeg, match_pairs};
use super::pcb_route_spec::{Spec, Window};
use super::pcb_route_tune::{MIN_GAIN, Tuned, tune};

const ATTEMPTS: usize = 8;
const ROUNDS: usize = 3;
const SAME_NECK: i32 = 100_000;
const GOOD_SHARE: f64 = 0.55;
const DEFAULT_SKEW: i64 = 150_000;
const VIA_COSTS: [i64; 2] = [3_000_000, 12_000_000];
const SAMPLE: f64 = 50_000.0;
const COUPLED_PITCHES: i32 = 2;

pub(super) struct Group {
    pub(super) nets: [i32; 2],
    pub(super) connections: Vec<usize>,
}

pub(super) fn groups(plan: &Plan) -> Vec<Group> {
    let connections = &plan.connections;
    let names = &plan.net_names;
    let wanted: BTreeSet<i32> = connections.iter().map(|connection| connection.net).collect();
    let mut found = Vec::new();
    let mut taken = BTreeSet::new();
    for &net in &wanted {
        let (polarity, partner, _) = match_dp_suffix(&names[net as usize]);
        if polarity == 0 || taken.contains(&net) {
            continue;
        }
        let Some(other) = names.iter().position(|name| *name == partner).map(|code| code as i32) else { continue };
        if plan.intent.is_some() && (!wanted.contains(&other) && !plan.fixed_mates.contains(&other) || plan.net_intent(net).and_then(|i| i.pair_mate) != Some(other) || plan.net_intent(other).and_then(|i| i.pair_mate) != Some(net)) {
            continue;
        }
        let nets = if polarity == 1 { [net, other] } else { [other, net] };
        taken.extend(nets);
        let connections = (0..connections.len()).filter(|&index| nets.contains(&connections[index].net)).collect();
        found.push(Group { nets, connections });
    }
    found
}

fn tracks_of<'a>(board: &'a Board, kept: &'a [BoardChange], net: i32) -> impl Iterator<Item = &'a BoardTrack> {
    board.tracks.iter().chain(kept.iter().filter_map(written)).filter(move |track| track.net() == net)
}

fn pieces(track: &BoardTrack) -> Vec<Seg> {
    match track {
        BoardTrack::Track(track) => {
            let points: Vec<V2> = [Some(track.start), track.mid, Some(track.end)].into_iter().flatten().collect();
            points.windows(2).map(|pair| Seg::new(pair[0], pair[1])).collect()
        }
        BoardTrack::Via(via) => vec![Seg::new(via.pos, via.pos)],
    }
}

fn run(seg: Seg) -> f64 {
    f64::from(seg.b.x - seg.a.x).hypot(f64::from(seg.b.y - seg.a.y))
}

pub(super) fn length_of(board: &Board, kept: &[BoardChange], net: i32) -> i64 {
    let run = |track: &BoardTrack| match track {
        BoardTrack::Track(track) => track_length(track),
        BoardTrack::Via(_) => 0.0,
    };
    tracks_of(board, kept, net).map(run).sum::<f64>().round() as i64
}

fn lengths<'a>(tracks: impl Iterator<Item = &'a BoardTrack> + Clone, net: i32, partner: i32, reach: i32) -> (f64, f64) {
    let beside: Vec<_> = tracks.clone().filter(|t| t.net() == partner)
        .filter_map(|track| match track {
            BoardTrack::Track(track) => Some((track.layer, Seg::new(track.start, track.end))),
            BoardTrack::Via(_) => None,
        })
        .collect();
    let (mut total, mut coupled) = (0.0, 0.0);
    for track in tracks.filter(|t| t.net() == net) {
        let BoardTrack::Track(own) = track else { continue };
        for seg in pieces(track) {
            let length = run(seg);
            let steps = (length / SAMPLE).ceil().max(1.0);
            for step in 0..steps as usize {
                let along = (step as f64 + 0.5) / steps;
                let at = V2::new(seg.a.x + (f64::from(seg.b.x - seg.a.x) * along) as i32, seg.a.y + (f64::from(seg.b.y - seg.a.y) * along) as i32);
                total += length / steps;
                if beside.iter().any(|&(layer, other)| layer == own.layer && other.squared_distance(at) <= i64::from(reach) * i64::from(reach)) {
                    coupled += length / steps;
                }
            }
        }
    }
    (total, coupled)
}

pub(super) fn paired_lengths(tracks: &[BoardTrack], [a, b]: [i32; 2], reach: i32) -> (f64, f64) {
    let (first, one) = lengths(tracks.iter(), a, b, reach);
    let (second, two) = lengths(tracks.iter(), b, a, reach);
    (first + second, one + two)
}

fn coupled_share(board: &Board, kept: &[BoardChange], net: i32, partner: i32, reach: i32) -> f64 {
    let tracks = board.tracks.iter().chain(kept.iter().filter_map(written));
    let (total, coupled) = lengths(tracks, net, partner, reach);
    if total > 0.0 { coupled / total } else { 0.0 }
}

pub fn share_of(board: &Board, kept: &[BoardChange], nets: [i32; 2], pitch: i32) -> f64 {
    let reach = COUPLED_PITCHES * pitch;
    coupled_share(board, kept, nets[0], nets[1], reach).min(coupled_share(board, kept, nets[1], nets[0], reach))
}

fn pitch_at(tool: &mut RouterTool, connection: &Connection, layers: &Layers) -> Result<i32, String> {
    let Some(&first) = layers.source.first() else { return Err("the start pad is on no copper layer".to_string()) };
    tool.reset_sizes();
    tool.set_diff_pair(true);
    tool.set_active_layer(first);
    let started = tool.start(connection.from, NetHandle::NULL);
    let (width, gap, _) = tool.pair_sizes();
    tool.abort();
    tool.set_diff_pair(false);
    started.map_err(|failure| failure.reason)?;
    Ok(width + gap)
}

fn order(legs: &[PairLeg], group: &Group, connections: &[Connection], leader: i32, reversed: bool) -> Vec<usize> {
    let mut found: Vec<usize> = Vec::new();
    for slot in 0..legs.len() {
        let leg = &legs[if reversed { legs.len() - 1 - slot } else { slot }];
        let mut pair = [leg.p, leg.n];
        if connections[pair[0]].net != leader {
            pair.reverse();
        }
        found.extend(pair);
    }
    let unmatched: Vec<usize> = group.connections.iter().copied().filter(|index| !found.contains(index)).collect();
    found.extend(unmatched);
    found
}

fn legs_of(connections: &[Connection], names: &[String], group: &Group) -> Vec<PairLeg> {
    let own: Vec<Connection> = group.connections.iter().map(|&index| connections[index]).collect();
    let mut legs = match_pairs(&own, names);
    for leg in &mut legs {
        (leg.p, leg.n) = (group.connections[leg.p], group.connections[leg.n]);
    }
    legs
}

fn shapes<'a>(tracks: impl Iterator<Item = &'a BoardTrack>) -> Vec<(Option<PcbLayerId>, Seg)> {
    tracks
        .flat_map(|track| {
            let layer = match track {
                BoardTrack::Track(track) => Some(track.layer),
                BoardTrack::Via(_) => None,
            };
            pieces(track).into_iter().map(move |seg| (layer, seg))
        })
        .collect()
}

struct Trial {
    entries: Vec<Entry>,
    share: f64,
    vias: usize,
}

fn trunks(worlds: &mut Worlds, board: &Board, plan: &Plan, legs: &[PairLeg], stats: &mut FieldStats) -> (Vec<Entry>, Vec<usize>) {
    let (mut entries, mut done) = (Vec::new(), Vec::new());
    for leg in legs {
        let before = worlds.kept.len();
        let Ok((changes, vias)) = field_leg(worlds, board, plan, leg, stats) else { continue };
        let landed = lands(&changes, &plan.connections[leg.p], &plan.connections[leg.n], leg);
        stats.pair_landing(board.net_name(plan.connections[leg.p].net), landed, vias, &plan.connections[leg.p], &plan.connections[leg.n]);
        if landed {
            done.extend([leg.p, leg.n]);
            entries.push(Entry { of: vec![leg.p, leg.n], changes, narrowed: None });
        } else if worlds.kept.len() > before && worlds.forget(&changes).is_err() {
            break;
        }
    }
    (entries, done)
}

struct Duet<'a> {
    board: &'a Board,
    plan: &'a Plan,
    layers: &'a [Layers],
    nets: [i32; 2],
    pitch: i32,
}

impl Duet<'_> {
    fn joined(&self, index: usize, laid: &[Entry]) -> Option<(Connection, Layers)> {
        let mut connection = self.plan.connections[index];
        let mut layers = self.layers[index].clone();
        let through: Vec<PcbLayerId> = [F_CU, B_CU].into_iter().filter(|&layer| self.plan.allows(connection.net, layer)).chain(layers.middle.iter().copied()).collect();
        let mut moved = false;
        for (end, end_layers) in [(&mut connection.from, &mut layers.source), (&mut connection.to, &mut layers.target)] {
            let meets = |entry: &&Entry| entry.of.iter().map(|&other| &self.plan.connections[other]).any(|other| other.net == connection.net && (other.from == *end || other.to == *end));
            let vias = laid.iter().filter(meets).flat_map(|entry| &entry.changes).filter_map(written).filter_map(|track| match track {
                BoardTrack::Via(via) if via.net == connection.net => Some(via.pos),
                _ => None,
            });
            if let Some(via) = vias.min_by_key(|&via| (via - *end).squared_euclidean_norm()) {
                *end = via;
                end_layers.clone_from(&through);
                moved = true;
            }
        }
        moved.then_some((connection, layers))
    }

    fn lay(&self, worlds: &mut Worlds, index: usize, necks: &[(Option<PcbLayerId>, V2)], laid: &[Entry], stats: &mut FieldStats) -> Result<Vec<BoardChange>, String> {
        if let Some((connection, layers)) = self.joined(index, laid)
            && let Ok(changes) = self.search(worlds, &connection, layers, necks, stats)
        {
            return Ok(changes);
        }
        self.search(worlds, &self.plan.connections[index], self.layers[index].clone(), necks, stats)
    }

    fn search(&self, worlds: &mut Worlds, connection: &Connection, mut layers: Layers, necks: &[(Option<PcbLayerId>, V2)], stats: &mut FieldStats) -> Result<Vec<BoardChange>, String> {
        let partner = self.nets[usize::from(connection.net == self.nets[0])];
        let beside = shapes(tracks_of(self.board, &worlds.kept, partner));
        layers.bias = Some(Bias { partner: beside, necks: necks.to_vec(), pitch: self.pitch });
        field_route(worlds, self.board, connection, &layers, self.plan, stats)
    }

    fn both(&self, worlds: &mut Worlds, first: usize, second: usize, laid: &[Entry], stats: &mut FieldStats) -> Result<[Entry; 2], String> {
        let mut necks: Vec<(Option<PcbLayerId>, V2)> = Vec::new();
        loop {
            let ahead = self.lay(worlds, first, &necks, laid, stats)?;
            stats.narrow = None;
            let why = match self.lay(worlds, second, &[], laid, stats) {
                Ok(behind) => return Ok([Entry { of: vec![first], changes: ahead, narrowed: None }, Entry { of: vec![second], changes: behind, narrowed: None }]),
                Err(why) => why,
            };
            let Some(neck) = stats.narrow.take() else { return Err(why) };
            let again = necks.iter().any(|&(layer, at)| layer == neck.0 && (at.x - neck.1.x).abs().max((at.y - neck.1.y).abs()) < SAME_NECK);
            if again || necks.len() >= ROUNDS {
                return Err(why);
            }
            necks.push(neck);
            worlds.forget(&ahead)?;
        }
    }
}

pub(super) fn route_group(worlds: &mut Worlds, board: &Board, plan: &Plan, layers: &[Layers], group: &Group, stats: &mut FieldStats) -> Result<Vec<Entry>, String> {
    let start = worlds.kept.clone();
    let first = group.connections[0];
    let pitch = pitch_at(&mut worlds.tool, &plan.connections[first], &layers[first]);
    worlds.clean()?;
    let pitch = pitch?;
    let legs = legs_of(&plan.connections, &board.nets, group);
    let mut best: Option<Trial> = None;
    let mut reason = "the pair has no connection to route".to_string();
    let fixed = group.nets.into_iter().find(|net| plan.fixed_mates.contains(net));
    let attempts = if fixed.is_some() { 1 } else { ATTEMPTS };
    for attempt in 0..attempts {
        worlds.reset(start.clone())?;
        let leader = group.nets[attempt % 2];
        let mut cheap = plan.clone();
        if let Some(mate) = fixed {
            let target = length_of(board, &start, mate).saturating_add(plan.skew.unwrap_or(DEFAULT_SKEW));
            cheap.retry_max = Some(target.saturating_sub(length_of(board, &start, plan.connections[first].net)).max(0));
        }
        cheap.cap_via_cost(VIA_COSTS[(attempt / 4) % 2]);
        let duet = Duet { board, plan: &cheap, layers, nets: group.nets, pitch };
        let (mut entries, mut done) = if attempt == 0 && plan.field { trunks(worlds, board, plan, &legs, stats) } else { (Vec::new(), Vec::new()) };
        let mut complete = true;
        for index in order(&legs, group, &plan.connections, leader, attempt / 2 % 2 == 1) {
            if done.contains(&index) {
                continue;
            }
            let mate = legs.iter().find_map(|leg| match index {
                _ if leg.p == index => Some(leg.n),
                _ if leg.n == index => Some(leg.p),
                _ => None,
            });
            let outcome = match mate.filter(|mate| !done.contains(mate)) {
                Some(mate) => duet.both(worlds, index, mate, &entries, stats).map(|both| {
                    done.extend([index, mate]);
                    entries.extend(both);
                }),
                None => duet.lay(worlds, index, &[], &entries, stats).map(|changes| {
                    done.push(index);
                    entries.push(Entry { of: vec![index], changes, narrowed: None });
                }),
            };
            if let Err(why) = outcome {
                reason = why;
                complete = false;
                break;
            }
        }
        if !complete {
            continue;
        }
        let share = share_of(board, &worlds.kept, group.nets, pitch);
        let vias = entries.iter().flat_map(|entry| &entry.changes).filter(|change| matches!(change, BoardChange::Add { item: BoardTrack::Via(_), .. })).count();
        if best.as_ref().is_none_or(|kept| (share.min(GOOD_SHARE), std::cmp::Reverse(vias)) > (kept.share.min(GOOD_SHARE), std::cmp::Reverse(kept.vias))) {
            best = Some(Trial { entries, share, vias });
        }
        if best.as_ref().is_some_and(|kept| kept.share >= GOOD_SHARE) {
            break;
        }
    }
    let Some(best) = best else {
        worlds.reset(start)?;
        return Err(reason);
    };
    let mut kept = start;
    kept.extend(best.entries.iter().flat_map(|entry| entry.changes.clone()));
    worlds.reset(kept)?;
    Ok(best.entries)
}

struct Pair {
    nets: [i32; 2],
    connection: usize,
    limit: i64,
    tuned: Vec<usize>,
    unmet: Option<String>,
}

pub(super) fn match_lengths(plan: &Plan, board: &Board, inputs: &RouterInputs, spec: &Spec, log: &mut [Entry], fills: &mut BaseFills, job: &Job) -> Vec<Value> {
    let before = log.to_vec();
    let mut pairs = tune_pairs(plan, board, inputs, spec, log, job);
    while pairs.iter().any(|pair| !pair.tuned.is_empty()) {
        let found = breaches(plan, board, inputs, log, fills, job);
        let tuned: Vec<&[usize]> = pairs.iter().map(|pair| pair.tuned.as_slice()).collect();
        let restored = settle_tuned(log, &before, &tuned, &found);
        if restored.is_empty() {
            break;
        }
        for (pair, reason) in restored {
            pairs[pair].tuned.clear();
            pairs[pair].unmet = Some(reason);
        }
    }
    let mut tool = inputs.build(board).ok();
    let kept: Vec<BoardChange> = log.iter().flat_map(|entry| entry.changes.clone()).collect();
    pairs
        .into_iter()
        .map(|pair| {
            let after = pair.nets.map(|net| length_of(board, &kept, net));
            let vias = pair.nets.map(|net| tracks_of(board, &kept, net).filter(|track| matches!(track, BoardTrack::Via(_))).count());
            let mut row = json!({
                "pair": pair.nets.map(|net| board.nets[net as usize].clone()),
                "length_nm": after,
                "skew_nm": (after[0] - after[1]).abs(),
                "skew_limit_nm": pair.limit,
                "vias": vias,
            });
            if let Some(Ok(pitch)) = tool.as_mut().map(|tool| pitch_at(tool, &plan.connections[pair.connection], &plan.layers_for[pair.connection])) {
                row["coupled_share"] = json!((share_of(board, &kept, pair.nets, pitch) * 100.0).round() / 100.0);
            }
            if let Some(reason) = pair.unmet {
                row["skew_unmet"] = json!(reason);
            }
            row
        })
        .collect()
}

fn tune_pairs(plan: &Plan, board: &Board, inputs: &RouterInputs, spec: &Spec, log: &mut [Entry], job: &Job) -> Vec<Pair> {
    let mut pairs = Vec::new();
    for group in groups(plan) {
        let slots: Vec<usize> = (0..log.len()).filter(|&slot| log[slot].of.iter().any(|index| group.connections.contains(index))).collect();
        let routed: usize = slots.iter().map(|&slot| log[slot].of.len()).sum();
        if routed < group.connections.len() {
            continue;
        }
        let kept: Vec<BoardChange> = log.iter().flat_map(|entry| entry.changes.clone()).collect();
        let limit = plan.skew.or_else(|| group.nets.iter().find_map(|&net| spec.net(net)?.skew.as_ref()?.window.max)).or_else(|| group.nets.iter().filter_map(|&net| plan.net_intent(net)?.max_skew_nm).min()).unwrap_or(DEFAULT_SKEW);
        let before = group.nets.map(|net| length_of(board, &kept, net));
        let mut pair = Pair { nets: group.nets, connection: group.connections[0], limit, tuned: Vec::new(), unmet: None };
        if (before[0] - before[1]).abs() > limit {
            let short = group.nets[usize::from(before[1] < before[0])];
            if plan.fixed_mates.contains(&short) {
                pair.unmet = Some("the shorter trace is already connected and was left unchanged".to_string());
                pairs.push(pair);
                continue;
            }
            let long = before[0].max(before[1]);
            let shorter = |change: &BoardChange| matches!(change, BoardChange::Add { item, .. } if item.net() == short);
            let single = |entry: &Entry| entry.of.iter().all(|&index| plan.connections[index].net == short);
            let own: Vec<usize> = slots.iter().copied().filter(|&slot| {
                let entry = &log[slot];
                single(entry) || entry.changes.iter().all(|c| matches!(c, BoardChange::Add { .. })) && entry.changes.iter().any(shorter)
            }).collect();
            let shortest = before[0].min(before[1]) + MIN_GAIN;
            let window = Window { min: Some((long - limit).max(shortest)), max: Some(long + limit), rule: String::new() };
            let mut rest = board.clone();
            let mut laid = Vec::new();
            for (slot, entry) in log.iter().enumerate() {
                for change in &entry.changes {
                    if own.contains(&slot) && (single(entry) || shorter(change)) {
                        laid.push(change.clone());
                    } else {
                        apply_to_board(&mut rest, std::slice::from_ref(change));
                    }
                }
            }
            match own.last().filter(|_| !built_on(log, &own)).ok_or_else(|| "the shorter net has no track of its own to tune".to_string()).and_then(|&last| tune(&rest, inputs, &laid, short, &[window], job).map(|tuned| (last, tuned))) {
                Ok((last, Tuned::Reached { changes, .. })) => {
                    for &slot in &own {
                        let all = single(&log[slot]);
                        log[slot].changes.retain(|change| !all && !shorter(change));
                    }
                    log[last].changes.extend(changes);
                    pair.tuned = own;
                }
                Ok((_, Tuned::Short { reason, .. } | Tuned::Long { reason, .. })) => pair.unmet = Some(reason),
                Err(reason) => pair.unmet = Some(reason),
            }
        }
        pairs.push(pair);
    }
    pairs
}

pub(super) fn settle_tuned(log: &mut [Entry], before: &[Entry], tuned: &[&[usize]], found: &[(usize, Breach)]) -> Vec<(usize, String)> {
    let mut restored = Vec::new();
    for (pair, slots) in tuned.iter().enumerate() {
        let copper: HashSet<Kiid> = slots.iter().flat_map(|&slot| &log[slot].changes).filter_map(written).map(BoardTrack::uuid).collect();
        let Some((_, breach)) = found.iter().find(|(at, breach)| slots.contains(at) || breach.items.iter().any(|item| copper.contains(item))) else { continue };
        for &slot in *slots {
            log[slot] = before[slot].clone();
        }
        restored.push((pair, breach.reason.clone()));
    }
    restored
}

#[cfg(test)]
mod tests;
