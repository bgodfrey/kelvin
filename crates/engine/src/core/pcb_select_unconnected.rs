// Port of KiCad 10.0.8 pcbnew/tools/pcb_selection_tool.cpp (selectUnconnected, grabUnconnected) as queries.

use crate::core::ReadScope;
use serde_json::{Value as Json, json};

use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::connectivity::UnconnectedEdge;

use super::args::{ArgDef, ArgKind, Args};
use super::pcb_net_query::board_of;
use super::queries::QueryDef;
use super::{CommandError, Engine};

const SELECTION: ArgDef = ArgDef::new("ids", ArgKind::Ids, "The selected items: footprints and pads count, other items are ignored.");

pub(super) const SELECT_UNCONNECTED: QueryDef = QueryDef {
    name: "board.select_unconnected",
    effects: &[],
    scope: ReadScope::Board,
    title: "Select unconnected footprints",
    description: "Returns the footprints at the other end of each ratsnest line of each pad of the selected footprints \
                  and pads, as KiCad's Select All Unconnected Footprints does, in the order that the ratsnest gives them.",
    args: &[SELECTION.required()],
    run: select_unconnected,
};

pub(super) const GRAB_UNCONNECTED: QueryDef = QueryDef {
    name: "board.grab_unconnected",
    effects: &[],
    scope: ReadScope::Board,
    title: "Grab the nearest unconnected footprints",
    description: "Returns, for each pad of the selected footprints and pads, the footprint at the nearest end of its \
                  ratsnest lines, as KiCad's Grab Nearest Unconnected Footprints does: a line that stays on one \
                  footprint or that ends on something other than a pad does not count.",
    args: &[SELECTION.required()],
    run: grab_unconnected,
};

fn pads_of(board: &Board, ids: &[Kiid]) -> Vec<ItemRef> {
    let mut pads = Vec::new();
    for (footprint, holder) in (0..).zip(board.footprints.iter()) {
        let whole = ids.contains(&holder.uuid);
        for (pad, item) in (0..).zip(holder.pads.iter()) {
            if whole || ids.contains(&item.uuid) {
                pads.push(ItemRef::Pad { footprint, pad });
            }
        }
    }
    pads
}

fn other_end(edge: &UnconnectedEdge, pad: ItemRef) -> ItemRef {
    if edge.source == pad { edge.target } else { edge.source }
}

fn footprint_of(item: ItemRef) -> Option<u32> {
    match item {
        ItemRef::Pad { footprint, .. } => Some(footprint),
        _ => None,
    }
}

fn listed(board: &Board, footprints: &[u32]) -> Json {
    json!({ "items": footprints.iter().map(|&at| board.footprint(at).uuid).collect::<Vec<_>>() })
}

fn select_unconnected(engine: &Engine, args: &Args) -> Result<Json, CommandError> {
    let (board, data) = board_of(engine)?;
    let mut found: Vec<u32> = Vec::new();
    let pads = pads_of(board, args.ids("ids"));
    for (pad, edges) in pads.iter().copied().zip(data.ratsnest_for_pads(board, &pads)) {
        for edge in &edges {
            if let Some(footprint) = footprint_of(other_end(edge, pad)).filter(|footprint| !found.contains(footprint)) {
                found.push(footprint);
            }
        }
    }
    Ok(listed(board, &found))
}

fn grab_unconnected(engine: &Engine, args: &Args) -> Result<Json, CommandError> {
    let (board, data) = board_of(engine)?;
    let mut found: Vec<u32> = Vec::new();
    let pads = pads_of(board, args.ids("ids"));
    for (pad, edges) in pads.iter().copied().zip(data.ratsnest_for_pads(board, &pads)) {
        let mut nearest: Option<(i32, u32)> = None;
        for edge in &edges {
            let other = other_end(edge, pad);
            let own = footprint_of(pad);
            let Some(footprint) = footprint_of(other) else { continue };
            if Some(footprint) == own {
                continue;
            }
            let length = (edge.target_pos - edge.source_pos).euclidean_norm();
            if nearest.is_none_or(|(best, _)| length < best) {
                nearest = Some((length, footprint));
            }
        }
        if let Some((_, footprint)) = nearest.filter(|(_, footprint)| !found.contains(footprint)) {
            found.push(footprint);
        }
    }
    Ok(listed(board, &found))
}
