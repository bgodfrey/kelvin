use std::collections::BTreeSet;

use serde_json::json;

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::router::pns_kicad_iface::BoardChange;
use crate::router::pns_via::ViaType;
use crate::router::router_tool::{LayerEvent, RouterTool};

use super::args::{Anchor, ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::pcb_route::{added_copper, command_tool, copper_layer, finish_command, mode};
use super::pcb_route_pair::{anchor_point, named_footprint};
use super::pcb_route_why::{mm, refusal};
use super::CommandError;

pub(super) const ROUTE_RIBBON: CommandDef = CommandDef {
    name: "board.route_ribbon",
    effects: &[],
    title: "Route several nets as a ribbon",
    description: "Routes 2 to 64 nets side by side, one track each, as a hand route of a ribbon does: the tracks \
                  gather from their start pads in an order in which none crosses another, run along `path` at the \
                  clearance of the design rules, turn together, and fan out onto the pads at the other ends. Name \
                  the start pads in `pads`, or the nets in `nets`: each net then starts at its pad nearest the first \
                  point of `path`. At a point named in `vias` every track drops one via and goes on on the other \
                  layer of the layer pair. The ribbon is committed only when every track reaches its end; else it is \
                  refused with the point where it stops, and nothing changes. Example: \
                  {\"nets\":[\"D0\",\"D1\",\"D2\"],\"path\":[[120000000,80000000]]}.",
    args: &[
        ArgDef::new("pads", ArgKind::Anchors, "The start pads, one for each net, each as REF:PIN such as \"U1:12\"."),
        ArgDef::new("nets", ArgKind::Texts, "Net names. Each net starts at its pad nearest the first point of `path`."),
        ArgDef::new("path", ArgKind::Anchors, "Points that the middle of the ribbon passes, in order: each [x, y] in nanometres or REF:PIN. Omit to let the router choose the way from `pads`."),
        ArgDef::new("vias", ArgKind::Anchors, "The points of `path` at which the ribbon changes layer; each must also be listed in `path`. Omit for no layer change."),
        ArgDef::new("layer", ArgKind::Text, "The copper layer to start on, such as F.Cu. A ribbon whose pads are not on it starts on the first layer that they share.").default("\"F.Cu\""),
        ArgDef::new("mode", ArgKind::Text, "How obstacles are handled: walkaround leads the ribbon around them, shove may move other tracks and vias. hug slides along obstacles first and pushes tracks and vias only when that does not fit.").default("\"walkaround\"").values(&["walkaround", "shove", "hug"]),
    ],
    kicad_actions: &[],
    run: route_ribbon,
};

fn pad_of(board: &Board, anchor: &Anchor) -> Result<Kiid, CommandError> {
    let Anchor::Pin { symbol, pin } = anchor else {
        return Err(CommandError::argument("pads", "a start pad is named as REF:PIN, such as \"U1:12\"".to_string()));
    };
    named_footprint(board, "pads", symbol)?.pads.iter().find(|pad| pad.number == *pin).map(|pad| pad.uuid).ok_or_else(|| CommandError::argument("pads", format!("{symbol} has no pad {pin}")))
}

fn points(board: &Board, args: &Args, name: &str) -> Result<Vec<V2>, CommandError> {
    args.opt_anchors(name).iter().map(|anchor| anchor_point(board, name, anchor)).collect()
}

fn along(tool: &mut RouterTool, board: &Board, path: &[V2], vias: &[V2]) -> Result<(), CommandError> {
    for &point in path {
        tool.move_to(point);
        tool.settle();
        if vias.contains(&point) {
            tool.layer_event(LayerEvent::Via { via_type: ViaType::Through, select_layer: None }).map_err(|failure| refusal(board, &failure, failure.blocking))?;
        }
        if let Some(blocked) = tool.ribbon_blocked() {
            return Err(CommandError::Refused(format!("{blocked}, on the way to {}; next: move that point of `path`, change the layer before it (`vias`), or try `mode` shove", mm(point))));
        }
        if tool.fix(point) {
            return Ok(());
        }
    }
    match tool.attempt_finish() {
        Ok(true) => Ok(()),
        Err(failure) if !failure.reason.is_empty() => Err(refusal(board, &failure, failure.blocking)),
        _ => {
            let why = tool.ribbon_blocked().map_or_else(|| "The ribbon finds no way to the pads at the other end".to_string(), |blocked| blocked.to_string());
            Err(CommandError::Refused(format!("{why}, on the last stretch to the pads; next: add points to `path` that lead it closer to them, or change the layer on the way (`vias`)")))
        }
    }
}

fn route_ribbon(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let board = commit.design().pcb();
    let pads = args.opt_anchors("pads").iter().map(|anchor| pad_of(board, anchor)).collect::<Result<Vec<_>, _>>()?;
    let nets = args.opt_texts("nets").unwrap_or_default().iter().map(|name| board.find_net_by_name(name).ok_or_else(|| super::pcb_net_query::missing_net(board, "nets", name))).collect::<Result<Vec<_>, _>>()?;
    let (path, vias) = (points(board, args, "path")?, points(board, args, "vias")?);
    if let Some(stray) = vias.iter().find(|via| !path.contains(via)) {
        return Err(CommandError::argument("vias", format!("{} is not one of the points of `path`", mm(*stray))));
    }
    let at = match (path.first(), args.opt_anchors("pads").first()) {
        (Some(first), _) => *first,
        (None, Some(pad)) if nets.is_empty() => anchor_point(board, "pads", pad)?,
        _ => return Err(CommandError::argument("path", "give `pads`, or `nets` with a first point of `path` near the ends to start from".to_string())),
    };
    let layer = copper_layer(board, args.text("layer"))?;

    let mut tool = command_tool(commit)?;
    let board = commit.design().pcb();
    tool.set_mode(mode(args.text("mode")));
    tool.set_active_layer(layer);
    tool.start_ribbon(at, &pads, &nets).map_err(|failure| refusal(board, &failure, failure.blocking))?;
    if let Err(refused) = along(&mut tool, board, &path, &vias) {
        tool.cancel();
        return Err(refused);
    }
    let changes = tool.take_changes();
    let (length, vias) = added_copper(&changes);
    let laid: BTreeSet<i32> = changes.iter().filter_map(|change| if let BoardChange::Add { item, .. } = change { Some(item.net()) } else { None }).collect();
    finish_command(commit, tool, changes)?;
    commit.output(json!({ "tracks": laid.len(), "length_mm": crate::ax::mm(length.round() as i64), "vias": vias }));
    Ok(())
}
