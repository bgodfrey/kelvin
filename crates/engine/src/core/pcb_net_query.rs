// Port of KiCad 10.0.8 pcbnew/connectivity/connectivity_data.cpp (GetPadCount, GetNodeCount, GetNetItems,
// GetRatsnestForNet, GetRatsnestForComponent, RunOnUnconnectedEdges) as queries.

use crate::core::ReadScope;
use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value as Json, json};

use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::connectivity::{ConnectivityData, UnconnectedEdge};
use crate::pcb::item::{PCB_ARC_T, PCB_PAD_T, PCB_SHAPE_T, PCB_TRACE_T, PCB_VIA_T, PCB_ZONE_T};

use super::args::{ArgDef, ArgKind, Args};
use super::queries::QueryDef;
use super::{CommandError, Engine};

pub(super) const NETS: QueryDef = QueryDef {
    name: "board.nets",
    effects: &[],
    scope: ReadScope::Board,
    title: "Nets",
    description: "Lists the board's nets with code, name, the number of pads, the number of ratsnest nodes, and the \
                  number of unconnected edges.",
    args: &[],
    run: nets,
};

pub(super) const NET_ITEMS: QueryDef = QueryDef {
    name: "board.net_items",
    effects: &[],
    scope: ReadScope::Board,
    title: "Net items",
    description: "Lists the connected items of one net: pads, tracks, arcs, vias, zones and copper shapes, with id and \
                  kind.",
    args: &[ArgDef::new("net", ArgKind::Text, "The net name; an empty name is the unconnected net 0.").required()],
    run: net_items,
};

pub(super) const RATSNEST: QueryDef = QueryDef {
    name: "board.ratsnest",
    effects: &[],
    scope: ReadScope::Board,
    title: "Ratsnest",
    description: "Lists the unconnected edges of the ratsnest, as DRC reports them: for each edge its net, the ids of \
                  the two items, pad names where available, their anchor positions in nanometres, and whether the ratsnest shows it. Without \
                  arguments it lists every net. Pass limit:0 for counts only or a positive limit for a page with total and counts by net.",
    args: &[
        ArgDef::new("net", ArgKind::Text, "Only edges of this net name. Omit for every net."),
        ArgDef::new("nets", ArgKind::Texts, "Only edges on these exact net names, in board order. Use net or nets, never both."),
        ArgDef::new("footprint", ArgKind::Id, "Only the edges at the pads of this footprint id. Omit for every footprint."),
        ArgDef::new("limit", ArgKind::Integer, "Page size from 0 to 100. Zero returns counts only. Omit for all edges."),
        ArgDef::new("from", ArgKind::Integer, "Zero-based offset in the filtered edges. Requires limit. Continue with next_from."),
    ],
    run: ratsnest,
};

pub(super) fn board_of(engine: &Engine) -> Result<(&Board, &ConnectivityData), CommandError> {
    Ok((engine.design().open_board()?, engine.design().open_connectivity()?))
}

pub(super) fn named_net(board: &Board, name: &str) -> Option<i32> {
    board.find_net_by_name(name).or_else(|| shown_net(&board.nets, name))
}

pub(super) fn shown_net(nets: &[String], name: &str) -> Option<i32> {
    let mut shown = (1i32..).zip(nets.iter().skip(1)).filter(|(_, net)| crate::font::strings::unescape_string(net) == name);
    let (code, _) = shown.next()?;
    shown.next().is_none().then_some(code)
}

pub(super) fn missing_net(board: &Board, key: &str, name: &str) -> CommandError {
    let leaf = name.rsplit('/').next().unwrap_or(name);
    let matches = (1..board.net_count() as i32)
        .map(|code| board.net_name(code))
        .filter(|net| !leaf.is_empty() && net.rsplit('/').next().is_some_and(|end| end.eq_ignore_ascii_case(leaf)))
        .take(5)
        .collect::<Vec<_>>();
    let hint = if matches.is_empty() {
        "Read the exact names with kelvin.query(\"board.nets\", {}).".to_owned()
    } else {
        format!("Use the full name, including its sheet path. Matching names include {matches:?}.")
    };
    CommandError::argument(key, format!("the board has no net {name:?}. {hint}"))
}

pub(super) fn net_code(board: &Board, name: &str) -> Result<i32, CommandError> {
    named_net(board, name).ok_or_else(|| missing_net(board, "net", name))
}

fn kind_name(type_: i32) -> &'static str {
    match type_ {
        PCB_PAD_T => "pad",
        PCB_TRACE_T => "segment",
        PCB_ARC_T => "arc",
        PCB_VIA_T => "via",
        PCB_ZONE_T => "zone",
        PCB_SHAPE_T => "shape",
        _ => unreachable!("a connected item is a pad, track, arc, via, zone or shape"),
    }
}

fn nets(engine: &Engine, _: &Args) -> Result<Json, CommandError> {
    let (board, data) = board_of(engine)?;
    let items = &data.algo.list.items;
    let mut pads: BTreeMap<i32, usize> = BTreeMap::new();
    for &id in &data.algo.list.order {
        let item = &items[id];
        if item.valid() && item.kicad_type == PCB_PAD_T {
            *pads.entry(board.item_net(item.parent)).or_default() += 1;
        }
    }
    let mut unconnected: BTreeMap<i32, usize> = BTreeMap::new();
    for edge in data.unconnected_edges() {
        *unconnected.entry(edge.net).or_default() += 1;
    }
    let list: Vec<Json> = (0..board.net_count() as i32)
        .map(|code| {
            json!({
                "code": code,
                "name": board.net_name(code),
                "pads": pads.get(&code).copied().unwrap_or(0),
                "nodes": data.node_count(code),
                "unconnected": unconnected.get(&code).copied().unwrap_or(0),
            })
        })
        .collect();
    Ok(json!({ "nets": list }))
}

fn net_items(engine: &Engine, args: &Args) -> Result<Json, CommandError> {
    let (board, data) = board_of(engine)?;
    let net = net_code(board, args.text("net"))?;
    let types = [PCB_PAD_T, PCB_TRACE_T, PCB_ARC_T, PCB_VIA_T, PCB_ZONE_T, PCB_SHAPE_T];
    let list: Vec<Json> = data
        .net_items(net, &types)
        .into_iter()
        .map(|item| json!({ "id": board.item_uuid(item), "kind": kind_name(board.item_type(item)) }))
        .collect();
    Ok(json!({ "net": board.net_name(net), "items": list }))
}

fn edge_json(board: &Board, edge: &UnconnectedEdge) -> Json {
    let end = |item: ItemRef, at: crate::geom::V2| {
        let mut row = json!({ "id": board.item_uuid(item), "at": [at.x, at.y] });
        if let ItemRef::Pad { footprint, pad } = item {
            let fp = board.footprint(footprint);
            row["pad"] = json!(format!("{}.{}", fp.reference(), fp.pads[pad as usize].number));
        }
        row
    };
    json!({
        "net": board.net_name(edge.net),
        "source": end(edge.source, edge.source_pos),
        "target": end(edge.target, edge.target_pos),
        "visible": edge.visible,
    })
}

fn ratsnest(engine: &Engine, args: &Args) -> Result<Json, CommandError> {
    let (board, data) = board_of(engine)?;
    let from = args.opt_int("from");
    let limit = args.opt_int("limit");
    if from.is_some_and(|n| n < 0 || limit.is_none()) {
        return Err(CommandError::bad_argument("from", "use a nonnegative offset together with limit"));
    }
    if limit.is_some_and(|n| !(0..=100).contains(&n)) {
        return Err(CommandError::bad_argument("limit", "use 0 for counts or 1 to 100 for a page"));
    }
    let nets = match (args.opt_text("net"), args.opt_texts("nets")) {
        (Some(_), Some(_)) => return Err(CommandError::bad_argument("nets", "pass only one of net and nets")),
        (None, Some(names)) if names.is_empty() => return Err(CommandError::bad_argument("nets", "name at least one net or omit nets")),
        (None, Some(names)) => Some(names.iter().map(|name| {
            named_net(board, name).ok_or_else(|| missing_net(board, "nets", name))
        }).collect::<Result<BTreeSet<_>, _>>()?),
        (Some(name), None) => Some(BTreeSet::from([net_code(board, name)?])),
        _ => None,
    };
    let mut edges = match args.opt_id("footprint") {
        Some(id) => {
            let index = board
                .footprints
                .iter()
                .position(|footprint| footprint.uuid == id)
                .ok_or_else(|| CommandError::argument("footprint", format!("{id} is not a footprint of the board")))?;
            data.ratsnest_for_component(board, index)
        }
        None => data.unconnected_edges(),
    };
    if let Some(nets) = nets {
        edges.retain(|edge| nets.contains(&edge.net));
    }
    let mut reply = json!({});
    let page = if let Some(limit) = limit {
        let mut counts = BTreeMap::new();
        for edge in &edges {
            *counts.entry(board.net_name(edge.net)).or_insert(0usize) += 1;
        }
        reply["total"] = json!(edges.len());
        reply["nets"] = json!(counts);
        let start = (from.unwrap_or(0) as usize).min(edges.len());
        let end = (start + limit as usize).min(edges.len());
        if limit > 0 && end < edges.len() {
            reply["next_from"] = json!(end);
        }
        &edges[start..end]
    } else {
        &edges[..]
    };
    reply["edges"] = page.iter().map(|edge| edge_json(board, edge)).collect();
    Ok(reply)
}
