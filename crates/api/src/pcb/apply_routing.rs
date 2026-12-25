use std::collections::BTreeMap;
use std::path::Path;

use kelvin_engine::core::pcb_item::BoardItem;
use kelvin_engine::core::typed_items::ADD_TYPED;
use kelvin_engine::core::{Call, Engine};
use kelvin_engine::fab::bundle;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::layer::F_CU;
use kelvin_engine::pcb::track::BoardTrack;
use serde_json::json;

use super::info::validate_document;
use super::{board, PcbHandler};
use crate::kiapi::backplane as bp;
use crate::kiapi::common::ApiResponseStatus;
use crate::server::bad_request;

type Copper = BTreeMap<String, Vec<BoardItem>>;

fn pads(board: &Board) -> Vec<String> {
    let pads = board.footprints.iter().flat_map(|footprint| &footprint.pads);
    let mut keys: Vec<String> = pads
        .map(|pad| {
            let stack = &pad.padstack;
            format!("{:?}", (board.net_name(pad.net), &pad.number, pad.pos, stack.copper_layer(F_CU).shape.size, stack.drill.size))
        })
        .collect();
    keys.sort();
    keys
}

fn track_key(board: &Board, track: &BoardTrack) -> String {
    match track {
        BoardTrack::Track(track) => {
            let (start, end) = ((track.start.x, track.start.y), (track.end.x, track.end.y));
            format!("{:?}", (board.net_name(track.net), track.layer, start.min(end), start.max(end), track.mid, track.width))
        }
        BoardTrack::Via(via) => {
            let stack = &via.padstack;
            format!("{:?}", (board.net_name(via.net), via.via_type, via.pos, stack.copper_layer(F_CU).shape.size, stack.drill.size, stack.drill.start, stack.drill.end))
        }
    }
}

fn copper(board: &Board) -> Copper {
    let mut copper = Copper::new();
    for track in board.tracks.iter() {
        copper.entry(track_key(board, track)).or_default().push(BoardItem::Track(track.clone()));
    }
    for zone in &board.zones {
        let outline: Vec<_> = zone.outline.iter().map(|chain| &chain.points).collect();
        let key = format!("{:?}", (board.net_name(zone.net), zone.layers, zone.priority, zone.is_rule_area, outline));
        copper.entry(key).or_default().push(BoardItem::Zone((**zone).clone()));
    }
    copper
}

fn only_in(these: &Copper, those: &Copper) -> Vec<BoardItem> {
    let known = |key: &String| those.get(key).map_or(0, Vec::len);
    these.iter().flat_map(|(key, items)| items.iter().skip(known(key))).cloned().collect()
}

fn identity(item: &BoardItem) -> Option<(Kiid, bool)> {
    match item {
        BoardItem::Track(BoardTrack::Track(track)) => Some((track.uuid, track.locked)),
        BoardItem::Track(BoardTrack::Via(via)) => Some((via.uuid, via.locked)),
        BoardItem::Zone(zone) => Some((zone.uuid, zone.locked)),
        _ => None,
    }
}

fn counts(items: &[BoardItem]) -> [i32; 3] {
    let count = |wanted: fn(&BoardItem) -> bool| items.iter().filter(|item| wanted(item)).count() as i32;
    [
        count(|item| matches!(item, BoardItem::Track(BoardTrack::Track(_)))),
        count(|item| matches!(item, BoardItem::Track(BoardTrack::Via(_)))),
        count(|item| matches!(item, BoardItem::Zone(_))),
    ]
}

fn onto(target: &Board, source: &Board, mut item: BoardItem) -> Result<BoardItem, ApiResponseStatus> {
    let (net, uuid) = match &mut item {
        BoardItem::Track(BoardTrack::Track(track)) => (&mut track.net, &mut track.uuid),
        BoardItem::Track(BoardTrack::Via(via)) => (&mut via.net, &mut via.uuid),
        BoardItem::Zone(zone) => {
            zone.un_fill();
            (&mut zone.net, &mut zone.uuid)
        }
        _ => return Ok(item),
    };
    let name = source.net_name(*net);
    let code = target.nets.iter().position(|known| known == name).ok_or_else(|| bad_request(format!("the board has no net {name}")))?;
    *net = code as i32;
    *uuid = Kiid::random();
    Ok(item)
}

fn load(path: &str) -> Result<Board, ApiResponseStatus> {
    bundle::load(Path::new(path)).map_err(|error| bad_request(format!("cannot read {path}: {error}")))
}

impl PcbHandler {
    pub(super) fn apply_routing(&mut self, engine: &mut Engine, connection: u64, client: &str, request: &bp::KelvinApplyRouting) -> Result<bp::KelvinApplyRoutingResponse, ApiResponseStatus> {
        validate_document(engine, request.board.as_ref())?;
        if self.commits.is_active(connection, client) {
            return Err(bad_request("a routing is a change of its own: end the open commit first"));
        }
        let (base, routed) = (load(&request.base_path)?, load(&request.routed_path)?);
        let (_, live) = board(engine)?;
        let (now, then, wanted) = (copper(live), copper(&base), copper(&routed));
        if pads(live) != pads(&base) || !only_in(&now, &then).is_empty() || !only_in(&then, &now).is_empty() {
            return Err(bad_request("the pads, tracks, vias or zones of the board have changed since the copy was made: route a new copy"));
        }
        if pads(&base) != pads(&routed) {
            return Err(bad_request("the routed copy has moved or changed pads"));
        }
        let (mut added, mut removed) = (only_in(&wanted, &now), only_in(&now, &wanted));
        if request.keep_zones {
            [&mut added, &mut removed].into_iter().for_each(|items| items.retain(|item| !matches!(item, BoardItem::Zone(_))));
        }
        let (ids, locks): (Vec<String>, Vec<bool>) = removed.iter().filter_map(identity).map(|(id, locked)| (id.to_string(), locked)).unzip();
        if locks.contains(&true) {
            return Err(bad_request("the routing would take off a locked track, via or zone"));
        }
        let ([tracks_added, vias_added, zones_added], [tracks_removed, vias_removed, zones_removed]) = (counts(&added), counts(&removed));
        let added = added.into_iter().map(|item| onto(live, &routed, item)).collect::<Result<Vec<_>, _>>()?;
        let pending = self.commits.current(connection, client);
        if !removed.is_empty() {
            pending.calls.push(Call { command: "item.delete".to_string(), args: json!({ "ids": ids }) });
        }
        for item in added {
            pending.calls.push(Call { command: ADD_TYPED.to_string(), args: json!({ "index": pending.typed.len() }) });
            pending.typed.push(item);
        }
        self.commits.push(engine, connection, client, "Applied routing via API")?;
        Ok(bp::KelvinApplyRoutingResponse { tracks_added, vias_added, zones_added, tracks_removed, vias_removed, zones_removed })
    }
}
