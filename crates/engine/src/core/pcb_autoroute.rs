// Port of KiCad 10.0.8 pcbnew/router/router_tool.cpp (ROUTER_TOOL::RouteSelected: the anchors of the selected items, and the Autoroute variant as one call).

use crate::core::ReadScope;
use std::collections::BTreeSet;

use serde_json::{json, Value};

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::connectivity::UnconnectedEdge;
use crate::pcb::track::BoardTrack;
use crate::router::pns_kicad_iface::net_handle;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::pcb_route::{command_tool, copper_layer, finish_command, mode};
use super::queries::QueryDef;
use super::Engine;
use super::CommandError;

pub(super) const AUTOROUTE_SELECTED: CommandDef = CommandDef {
    name: "board.autoroute_selected",
    effects: &[],
    title: "Autoroute selected items",
    description: "Attempts to finish the unrouted connections of the given pads, footprints, tracks and vias, one after \
                  the other, as Attempt Finish Selected (Autoroute) does: each connection starts at the item and the router \
                  tries to complete it to the other end of the ratsnest line. A connection that completes is kept; one that \
                  does not is left unrouted and listed. All kept connections are one undo step. The output gives the number \
                  routed and, for each that failed, the net, the start point and the reason.",
    args: &[
        ArgDef::new("items", ArgKind::Ids, "The pads, footprints, tracks and vias, in selection order.").required(),
        ArgDef::new("layer", ArgKind::Text, "The active copper layer, such as F.Cu.").default("\"F.Cu\""),
        ArgDef::new("mode", ArgKind::Text, "The router mode.").default("\"walkaround\"").values(&["walkaround", "shove", "mark_obstacles"]),
        ArgDef::new("at", ArgKind::Point, "Only the connection that starts at this point, in nanometres; left out, every connection of the items."),
    ],
    kicad_actions: &["pcbnew.InteractiveRouter.Autoroute"],
    run: autoroute_selected,
};

pub(super) const ROUTE_SELECTED_ANCHORS: QueryDef = QueryDef {
    name: "board.route_selected_anchors",
    effects: &[],
    scope: ReadScope::Board,
    title: "Anchors for routing the selected items",
    description: "Lists where Route Selected and Route Selected From Other End start: for each pad, footprint pad, track and via                   of the selection, in selection order, each end of an unrouted connection that lies on it. The output                   has one entry per anchor with the item it lies on, the net, the point at which the route starts (at) and                   the point of the other end of the connection (other). The caller starts a route at each point with                   route.start, and with route.continue_from_end for the other-end variant. Nothing on the board changes.",
    args: &[ArgDef::new("items", ArgKind::Ids, "The pads, footprints, tracks and vias, in selection order.").required()],
    run: route_selected_anchors,
};

fn anchors_of(edges: &[UnconnectedEdge], item: ItemRef) -> Vec<(usize, V2)> {
    edges
        .iter()
        .enumerate()
        .filter_map(|(index, edge)| match (edge.source == item, edge.target == item) {
            (true, _) => Some((index, edge.source_pos)),
            (_, true) => Some((index, edge.target_pos)),
            _ => None,
        })
        .collect()
}

fn uuid_of(board: &Board, item: ItemRef) -> Kiid {
    match item {
        ItemRef::Pad { footprint, pad } => board.footprints[footprint as usize].pads[pad as usize].uuid,
        ItemRef::Track(index) => match &board.tracks[index as usize] {
            BoardTrack::Track(track) => track.uuid,
            BoardTrack::Via(via) => via.uuid,
        },
        ItemRef::Zone(index) => board.zones[index as usize].uuid,
        ItemRef::Shape(_) => unreachable!("a ratsnest edge joins pads, tracks, vias and zones"),
    }
}

fn route_selected_anchors(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let board = engine.design().pcb();
    let items = selected_items(board, args.ids("items"))?;
    let edges = engine.design().connectivity().ok_or_else(|| CommandError::Refused("the design has no board".to_string()))?.unconnected_edges();
    let mut anchors = Vec::new();
    for item in items {
        for (index, at) in anchors_of(&edges, item) {
            let edge = &edges[index];
            let (other_item, other) = if edge.source == item { (edge.target, edge.target_pos) } else { (edge.source, edge.source_pos) };
            anchors.push(json!({
                "item": uuid_of(board, item).to_string(),
                "net": board.nets[edge.net as usize],
                "at": [at.x, at.y],
                "other_item": uuid_of(board, other_item).to_string(),
                "other": [other.x, other.y],
            }));
        }
    }
    Ok(json!({ "anchors": anchors }))
}

pub(super) fn selected_items(board: &Board, ids: &[Kiid]) -> Result<Vec<ItemRef>, CommandError> {
    let mut items = Vec::new();
    for &id in ids {
        if let Some((footprint, owner)) = board.footprints.iter().enumerate().find(|(_, footprint)| footprint.uuid == id) {
            items.extend((0..owner.pads.len()).map(|pad| ItemRef::Pad { footprint: footprint as u32, pad: pad as u32 }));
            continue;
        }
        let pad = board.footprints.iter().enumerate().find_map(|(footprint, owner)| {
            owner.pads.iter().position(|pad| pad.uuid == id).map(|pad| ItemRef::Pad { footprint: footprint as u32, pad: pad as u32 })
        });
        let track = board.tracks.iter().position(|track| match track {
            BoardTrack::Track(track) => track.uuid == id,
            BoardTrack::Via(via) => via.uuid == id,
        });
        match (pad, track) {
            (Some(pad), _) => items.push(pad),
            (None, Some(track)) => items.push(ItemRef::Track(track as u32)),
            (None, None) => return Err(CommandError::argument("items", format!("{id} is not a pad, footprint, track or via of the board"))),
        }
    }
    Ok(items)
}

fn autoroute_selected(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let board = commit.design().pcb();
    let layer = copper_layer(board, args.text("layer"))?;
    let items = selected_items(board, args.ids("items"))?;
    let edges = commit.design().connectivity().ok_or_else(|| CommandError::Refused("the design has no board".to_string()))?.unconnected_edges();

    let nets = board.nets.clone();
    let mut tool = command_tool(commit)?;
    tool.set_mode(mode(args.text("mode")));
    let only = args.opt_v2("at");
    let mut routed_edges = BTreeSet::new();
    let (mut routed, mut failed) = (0, Vec::new());

    for item in items {
        for (index, at) in anchors_of(&edges, item) {
            if routed_edges.contains(&index) || only.is_some_and(|only| only != at) {
                continue;
            }
            tool.set_active_layer(layer);
            let reason = match tool.start(at, net_handle(edges[index].net)) {
                Err(failure) => Some(failure.reason),
                Ok(()) => match tool.attempt_finish() {
                    Ok(true) => None,
                    Ok(false) => Some("no route is in progress".to_string()),
                    Err(failure) => Some(failure.reason),
                },
            };
            match reason {
                None => {
                    routed_edges.insert(index);
                    routed += 1;
                }
                Some(reason) => {
                    tool.cancel();
                    failed.push(json!({ "net": nets[edges[index].net as usize], "at": [at.x, at.y], "reason": reason }));
                }
            }
        }
    }

    let changes = tool.take_changes();
    finish_command(commit, tool, changes)?;
    commit.output(json!({ "routed": routed, "failed": failed }));
    Ok(())
}

pub(super) const AUTOROUTE_INTENT: QueryDef = QueryDef {
    name: "board.autoroute_intent",
    effects: &[],
    scope: ReadScope::Board,
    title: "Inspect routing intent",
    description: "Read net roles, evidence, routing order and constraints before routing. Results are ordered by net name.",
    args: &[
        ArgDef::new("nets", ArgKind::Texts, "Restrict the table to these net names; unknown names are refused. Omit for every net."),
        ArgDef::new("intent_overrides", ArgKind::Json, "Array of per-net overrides such as [{\"net\":\"GND\",\"role\":\"ground\",\"width_mm\":0.5}]. Keys: net (required, must exist, once), role (ground, power, diff_pair, clock, high_speed_bus, reset_strap, signal, analog_sensitive, switch_node, high_voltage or rf_protected), width_mm, min_width_mm (not above width_mm), max_skew_mm (0 allowed), current_a (positive), layers (copper layer names for the new tracks of the net), protect, skip, soft. Unknown keys are refused. Omit to use the inferred values."),
        ArgDef::new("only_non_signal", ArgKind::Bool, "Omit plain signals.").default("true"),
        ArgDef::new("limit", ArgKind::Integer, "Maximum nets per page, at least 1; the byte limit can end a page sooner.").default("50"),
        ArgDef::new("cursor", ArgKind::Text, "The next_cursor of the previous page. Omit to start at the first entry."),
        ArgDef::new("scope", ArgKind::Text, "Only \"board\" exists; omit it.").values(&["board"]),
        ArgDef::new("full", ArgKind::Bool, "Raise the page size from 8 to 32 KiB.").default("false"),
    ],
    run: autoroute_intent,
};

fn autoroute_intent(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let design = engine.design();
    if design.board.is_none() {
        return Err(CommandError::Refused("the design has no board".into()));
    }
    let inputs = super::pcb_route::RouterInputs::of(design, engine.project.as_ref(), None, None);
    let intent = super::pcb_route_intent::DesignIntent::read(design, &inputs, args)?.expect("intent is enabled for its query");
    intent.page(design.pcb(), args)
}
