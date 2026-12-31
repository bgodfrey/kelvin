use std::collections::{BTreeMap, BTreeSet};

use crate::core::pcb_route_intent::NetRole;
use crate::core::pcb_route_limits::{CopperIds, ViaBan, apart, replaced, written};
use crate::core::pcb_route_verify::{PLACEMENT, SIZES, board_with, is_clean, window::Window};
use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::{Item, ItemRef};
use crate::pcb::connectivity::{ConnectivityData, UnconnectedEdge};
use crate::pcb::layer::F_CU;
use crate::pcb::track::{BoardTrack, Track, Via};
use crate::router::pns_kicad_iface::{BoardChange, net_handle};
use crate::router::router_tool::RouterTool;
use serde_json::{Value, json};

use super::{BaseFills, Entry, Job, Plan, RouterInputs, Spec, settle};

fn neck_down(board: &Board, track: &Track, item: ItemRef, floor: i32) -> Option<(Track, Track)> {
    let ItemRef::Pad { footprint, pad } = item else { return None };
    let pads = &board.footprints[footprint as usize].pads;
    let source = &pads[pad as usize];
    if track.mid.is_some() || track.net != source.net || !source.is_on_layer(track.layer) {
        return None;
    }
    let from = source.pos;
    if track.start != from && track.end != from {
        return None;
    }
    let size = source.size(track.layer);
    let width = size.x.min(size.y).max(floor);
    if width >= track.width {
        return None;
    }
    let pitch = pads.iter().filter(|other| other.pos != from).map(|other| apart(from, other.pos)).min_by(f64::total_cmp).unwrap_or(1_200_000.0);
    split_entry(track,from,width,2.0 * pitch)
}

pub(super) fn split_entry(track: &Track, from:V2, width:i32, span:f64) -> Option<(Track, Track)> {
    let to = if track.start == from { track.end } else { track.start };
    let length = apart(from, to);
    if length <= span {
        return None;
    }
    let scale = span / length;
    let point = |start: i32, end: i32| (f64::from(start) + (f64::from(end) - f64::from(start)) * scale).round() as i32;
    let cut = V2::new(point(from.x, to.x), point(from.y, to.y));
    if cut == from || cut == to {
        return None;
    }
    let neck = Track { start: from, end: cut, width, uuid: Kiid::NIL, ..track.clone() };
    let trunk = Track { start: cut, end: to, ..track.clone() };
    Some((neck, trunk))
}

fn add(ids: &mut CopperIds, mut item: BoardTrack) -> BoardChange {
    ids.assign(&mut item);
    BoardChange::Add { item, group: None }
}

fn via_array(ids: &mut CopperIds, tool: &mut RouterTool, board: &Board, via: &Via, wanted: u32, gap: i32) -> (Vec<BoardChange>, u32) {
    let mut arrival = BTreeMap::new();
    for item in board.tracks.iter() {
        if let BoardTrack::Track(track) = item
            && track.net == via.net
            && track.mid.is_none()
        {
            let other = if track.start == via.pos {
                track.end
            } else if track.end == via.pos {
                track.start
            } else {
                continue;
            };
            if other != via.pos {
                arrival.insert(track.layer, (track, other));
            }
        }
    }
    if arrival.len() < 2 {
        return (Vec::new(), 1);
    }
    let (_, (_, end)) = arrival.last_key_value().unwrap();
    let axis = *end - via.pos;
    let length = apart(via.pos, *end);
    let diameter = via.width(F_CU);
    let drill = via.padstack.drill.size.x;
    let pitch = diameter.saturating_add(gap);
    let ban = ViaBan::of(board, &[], diameter, drill, tool.hole_to_hole_min());
    let mut changes = Vec::new();
    let mut got = 1;
    let mut last = [via.pos; 2];
    for step in 1..=wanted.min(16) {
        for (side, sign) in [-1.0, 1.0].into_iter().enumerate() {
            if got == wanted {
                return (changes, got);
            }
            let offset = sign * f64::from(step) * f64::from(pitch) / length;
            let Some(x) = via.pos.x.checked_add((-f64::from(axis.y) * offset).round() as i32) else { continue };
            let Some(y) = via.pos.y.checked_add((f64::from(axis.x) * offset).round() as i32) else { continue };
            let pos = V2::new(x, y);
            if !ban.clear(pos)
                || !tool.via_free(pos, net_handle(via.net), diameter, drill)
                || !arrival.values().all(|(track, _)| tool.segment_free(last[side], pos, track.layer, net_handle(via.net), track.width))
            {
                continue;
            }
            let copy = Via { pos, uuid: Kiid::NIL, ..via.clone() };
            changes.push(add(ids, BoardTrack::Via(copy)));
            for &(track, _) in arrival.values() {
                changes.push(add(ids, BoardTrack::Track(Track { start: last[side], end: pos, uuid: Kiid::NIL, ..track.clone() })));
            }
            last[side] = pos;
            got += 1;
        }
    }
    (changes, got)
}

pub(super) fn finish(
    plan: &Plan,
    base: &Board,
    inputs: &RouterInputs,
    log: &mut Vec<Entry>,
    spec: &mut Spec,
    fills: &mut BaseFills,
    job: &Job,
) -> Result<(bool, Vec<Value>), super::CommandError> {
    if job.cancelled() || log.is_empty() || plan.intent.is_none() {
        return Ok((false, Vec::new()));
    }
    let mut ids = CopperIds::new(base, log.iter().flat_map(|e| &e.changes));
    let mut trial = log.clone();
    let mut arrays = Vec::new();
    let mut touched = BTreeSet::new();
    let mut area = Box2I::default();
    let removed: BTreeSet<_> = log.iter().flat_map(|e| e.changes.iter()).filter_map(replaced).collect();
    for entry in &mut trial {
        if job.cancelled() {
            return Ok((false, Vec::new()));
        }
        let [index] = entry.of[..] else { continue };
        let connection = &plan.connections[index];
        let net = connection.net;
        let Some(intent) = plan.net_intent(net) else { continue };
        if !matches!(intent.role, NetRole::Ground | NetRole::Power | NetRole::SwitchNode) || spec.net(net).is_some_and(|n| n.skew.is_some() || !n.length.is_empty())
        {
            continue;
        }
        let mut extra = Vec::new();
        for change in &mut entry.changes {
            let BoardChange::Add { item, group: None } = change else { continue };
            if removed.contains(&item.uuid()) || item.net() != net {
                continue;
            }
            match item {
                BoardTrack::Track(track) if intent.width_nm.is_none() => {
                    for end in [connection.source, connection.target] {
                        let sizes = spec.sizes(net, track.layer, track.start);
                        if sizes.explicit_width {
                            continue;
                        }
                        if let Some((neck, trunk)) = neck_down(base, track, end, intent.width(sizes.width)) {
                            area.merge_point(neck.start);
                            area.merge_point(neck.end);
                            area.merge_point(trunk.end);
                            let neck = add(&mut ids, BoardTrack::Track(neck));
                            touched.insert(written(&neck).unwrap().uuid());
                            touched.insert(trunk.uuid);
                            extra.push(neck);
                            *track = trunk;
                        }
                    }
                }
                BoardTrack::Via(via) if intent.vias() > 1 => {
                    let gap = spec.sizes(net, F_CU, via.pos).clearance;
                    let board = board_with(base, log);
                    let mut tool = inputs.build(&board)?;
                    let (more, got) = via_array(&mut ids, &mut tool, &board, via, intent.vias(), gap);
                    arrays.push((net, intent.vias(), got));
                    for track in more.iter().filter_map(written) {
                        touched.insert(track.uuid());
                        area.merge_point(match track {
                            BoardTrack::Via(v) => v.pos,
                            BoardTrack::Track(t) => t.start,
                        });
                    }
                    extra.extend(more);
                }
                _ => {}
            }
        }
        entry.changes.extend(extra);
    }
    let mut kept = false;
    if !touched.is_empty() && !job.cancelled() {
        let board = board_with(base, &trial);
        let codes: Vec<_> = PLACEMENT.into_iter().chain(SIZES).collect();
        let checked = Window::new(&board, inputs).check_edit(area, &codes, job);
        if checked.is_ok_and(|found| !found.iter().any(|v| v.items.iter().any(|id| touched.contains(id))))
            && !job.cancelled()
            && is_clean(plan, base, inputs, &trial, fills, job)
        {
            let read = settle(plan, base, inputs, &mut trial, &mut BTreeMap::new(), job);
            if read.unjoined == 0 && read.dangling_removed == 0 && !job.cancelled() {
                *log = trial;
                kept = true;
            }
        }
    }
    let short = arrays
        .into_iter()
        .filter_map(|(net, wanted, placed)| {
            let got = if kept { placed } else { 1 };
            (got < wanted).then(|| json!({"net":base.net_name(net),"wanted":wanted,"got":got}))
        })
        .collect();
    Ok((kept, short))
}

pub(super) fn island_contact(board: &Board, data: &ConnectivityData, edge: &UnconnectedEdge, zone: ItemRef) -> Option<(ItemRef, V2)> {
    let ItemRef::Zone(index) = zone else { return None };
    if board.zones[index as usize].is_teardrop_area() { return None; }
    let (at, pin) = if edge.source == zone { (edge.source_pos, edge.target_pos) } else { (edge.target_pos, edge.source_pos) };
    let items = &data.algo.list.items;
    let mut islands = data.algo.item_entry(zone).iter().map(|&id| &items[id])
        .filter(|item| item.valid() && item.zone.as_ref().is_some_and(|fill| fill.contains_point(at)));
    let island = islands.next()?;
    if islands.next().is_some() { return None; }
    island.connected_items().iter().filter_map(|&id| {
        let item = &items[id];
        if !item.valid() || board.item_net(item.parent) != edge.net { return None; }
        let pos = match board.item(item.parent) {
            Item::Pad(pad) => pad.pos,
            Item::Via(via) => via.pos,
            _ => return None,
        };
        Some((item.parent, pos))
    }).min_by_key(|&(id, pos)| {
        let dx = i128::from(pos.x) - i128::from(pin.x);
        let dy = i128::from(pos.y) - i128::from(pin.y);
        (dx * dx + dy * dy, pos.x, pos.y, id)
    })
}

pub(super) fn pair_zone_edges(
    board: &Board,
    connectivity: &ConnectivityData,
    intent: Option<&super::DesignIntent>,
    retry: bool,
    edges: &mut [UnconnectedEdge],
) {
    for edge in edges {
        let (pin, zone) = match (edge.source, edge.target) {
            (pin @ ItemRef::Pad { .. }, zone @ ItemRef::Zone(_)) | (zone @ ItemRef::Zone(_), pin @ ItemRef::Pad { .. }) => (pin, zone),
            _ => continue,
        };
        if super::planes::drop_ends(board, pin, zone).is_some() { continue; }
        let pad_ref = |(fp, pad): (usize,usize)| ItemRef::Pad { footprint: fp as u32, pad: pad as u32 };
        let capacitor = intent.and_then(|intent| intent.decoupling.iter().find(|p| p.rail == edge.net && pad_ref(p.ic_pad) == pin))
            .filter(|pair| connectivity.connected_items_clean(board, pad_ref(pair.cap_pad), false, false).contains(&zone))
            .map(|pair| (pad_ref(pair.cap_pad), board.footprints[pair.cap_pad.0].pads[pair.cap_pad.1].pos));
        let Some((contact, pos)) = capacitor.or_else(|| if retry { island_contact(board, connectivity, edge, zone) } else { None }) else { continue };
        if edge.source == zone {
            edge.source = contact;
            edge.source_pos = pos;
        } else {
            edge.target = contact;
            edge.target_pos = pos;
        }
    }
}

mod returns;
pub(super) use returns::{complete, fill_necks};

#[cfg(test)]
mod tests;
