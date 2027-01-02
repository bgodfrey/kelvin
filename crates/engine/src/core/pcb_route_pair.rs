// Port of KiCad 10.0.8 pcbnew/router/router_tool.cpp (Route Differential Pair: a click at the start, a click at
// each waypoint, the via key at a waypoint and a click at the end, as one call) on the placer of
// pcbnew/router/pns_diff_pair_placer.cpp.

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::footprint::Footprint;
use crate::pcb::board::Board;
use crate::router::pns_kicad_iface::DiffPairSize;
use crate::router::pns_via::ViaType;
use crate::router::router_tool::{LayerEvent, RouterTool};

use super::args::{Anchor, ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::pcb_route::{added_copper, apply, copper_layer, mode, net, router_tool, size};
use super::pcb_route_why::{item_name, mm, refusal};
use super::CommandError;

pub(super) const ROUTE_DIFF_PAIR: CommandDef = CommandDef {
    name: "board.route_diff_pair",
    effects: &[],
    title: "Route a differential pair",
    description: "Routes a differential pair with KiCad's diff pair router, as Route Differential Pair does with a \
                  click at `from`, a click at each waypoint and a click at `to`: the route starts on the pad, via or \
                  track of either net of the pair at `from` and takes its partner net (names ending in +/-, P/N or \
                  _P/_N), and it is committed only when both tracks reach items of their nets at `to`. At a waypoint \
                  named in `vias` the pair drops a via pair and goes on on the other layer of the layer pair. Width \
                  and gap are the net class's pair values unless given. A route that cannot be completed is refused \
                  with the point where it stops and the item that blocks it, and nothing changes. Example: {\"from\":\"J1:3\",\"to\":\"U1:8\"}.",
    args: &[
        ArgDef::new("from", ArgKind::Anchor, "The start: a pad of either net of the pair as REF:PIN such as \"J1:3\", or [x, y] in nanometres on an item of the pair.").required(),
        ArgDef::new("to", ArgKind::Anchor, "The end: a pad of the pair as REF:PIN such as \"U1:8\", or [x, y] in nanometres on an item of the pair.").required(),
        ArgDef::new("waypoints", ArgKind::Anchors, "Points the pair passes on the way, in order: each [x, y] in nanometres or REF:PIN. Omit to go straight from `from` to `to`; an empty list is refused."),
        ArgDef::new("vias", ArgKind::Anchors, "The waypoints at which the pair drops a via pair and changes layer; each must also be listed in `waypoints`. Omit for no layer change."),
        ArgDef::new("net", ArgKind::Text, "A net of the pair: only an item of this net starts the route. Omit to accept either net of the pair at `from`."),
        ArgDef::new("layer", ArgKind::Text, "The layer to start on when the start item is on several, such as F.Cu.").default("\"F.Cu\""),
        ArgDef::new("width", ArgKind::Integer, "The track width of each track of the pair in nanometres, positive. Give it with gap; omit both to use the net class pair values."),
        ArgDef::new("gap", ArgKind::Integer, "The gap between the two tracks in nanometres, positive; also used as the via gap. Give it with width; omit both to use the net class pair values."),
        ArgDef::new("mode", ArgKind::Text, "How obstacles are handled: walkaround goes around them, shove may move other tracks and vias, mark_obstacles keeps the path and marks collisions. hug slides along obstacles first and pushes tracks and vias only when that does not fit.").default("\"walkaround\"").values(&["walkaround", "shove", "hug", "mark_obstacles"]),
    ],
    kicad_actions: &["pcbnew.InteractiveRouter.DiffPair"],
    run: route_diff_pair,
};

pub(super) fn named_footprint<'a>(board: &'a Board, name: &str, symbol: &str) -> Result<&'a Footprint, CommandError> {
    let uuid = Kiid::parse(symbol).filter(|_| symbol.len() == 36);
    let named: Vec<&Footprint> = board.footprints.iter().map(|footprint| &**footprint).filter(|footprint| footprint.reference() == symbol || Some(footprint.uuid) == uuid).collect();
    match named.as_slice() {
        [one] => Ok(one),
        [] => Err(CommandError::argument(name, format!("the board has no footprint {symbol}"))),
        many => {
            let uuids: Vec<String> = many.iter().map(|footprint| footprint.uuid.to_string()).collect();
            Err(CommandError::argument(name, format!("{} footprints have the reference {symbol} ({}): name one by its uuid, such as \"{}\"", many.len(), uuids.join(", "), uuids[0])))
        }
    }
}

pub(super) fn anchor_point(board: &Board, name: &str, anchor: &Anchor) -> Result<V2, CommandError> {
    match anchor {
        Anchor::Point([x, y]) => match (i32::try_from(*x), i32::try_from(*y)) {
            (Ok(x), Ok(y)) => Ok(V2::new(x, y)),
            _ => Err(CommandError::argument(name, format!("[{x}, {y}] is outside the board coordinate range"))),
        },
        Anchor::Pin { symbol, pin } => {
            let footprint = named_footprint(board, name, symbol)?;
            footprint.pads.iter().find(|pad| pad.number == *pin).map(|pad| pad.pos).ok_or_else(|| CommandError::argument(name, format!("{symbol} has no pad {pin}")))
        }
    }
}

fn stopped(tool: &mut RouterTool, board: &Board, fixed_to: V2, target: V2) -> CommandError {
    let blocking = tool.head_failure().and_then(|failure| failure.blocking);
    let heading = tool.pair_fixed_end().filter(|(p, n)| heads_along_x_equals_y(*p - *n));
    tool.cancel();
    let blocked = blocking.map_or(String::new(), |item| format!(", blocked by {}", item_name(board, item.uuid)));
    let why = match heading {
        Some(_) => "; the pair reaches it heading diagonally down-right or up-left, and from that heading KiCad's diff pair router adds no turning gateways (buildDpContinuation in pns_diff_pair.cpp checks only the other diagonal), so no turn fits: put the waypoint where the pair arrives horizontally, vertically, or heading up-right or down-left",
        None => "; next: add a waypoint that goes around the blocking item, or drop a via pair there (`vias`) and go on on the other layer",
    };
    CommandError::Refused(format!("the pair does not fit from {} to {}{blocked}{why}. Route the pair with `board.autoroute` and `pairs: true`.", mm(fixed_to), mm(target)))
}

fn heads_along_x_equals_y(p_to_n: V2) -> bool {
    p_to_n.x != 0 && (p_to_n.x + p_to_n.y).abs() < 5
}

fn route_diff_pair(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let board = commit.design().pcb();
    let from = anchor_point(board, "from", args.anchor("from"))?;
    let to = anchor_point(board, "to", args.anchor("to"))?;
    let waypoints = args.opt_anchors("waypoints").iter().map(|anchor| anchor_point(board, "waypoints", anchor)).collect::<Result<Vec<_>, _>>()?;
    let vias = args.opt_anchors("vias").iter().map(|anchor| anchor_point(board, "vias", anchor)).collect::<Result<Vec<_>, _>>()?;
    if let Some(stray) = vias.iter().find(|via| !waypoints.contains(via)) {
        return Err(CommandError::argument("vias", format!("{} is not one of the waypoints", mm(*stray))));
    }
    let layer = copper_layer(board, args.text("layer"))?;
    let net = net(board, args.opt_text("net"))?;
    let sized = match (size(args, "width")?, size(args, "gap")?) {
        (Some(width), Some(gap)) => Some(DiffPairSize { width, gap, via_gap: gap }),
        (None, None) => None,
        _ => return Err(CommandError::argument("gap", "width and gap are given together".to_string())),
    };
    let mut tool = router_tool(commit.design(), commit.staged_project().as_deref(), None, None)?;
    tool.set_mode(mode(args.text("mode")));
    tool.set_diff_pair(true);
    tool.set_active_layer(layer);
    if let Err(failure) = tool.start(from, net) {
        let obstacle = failure.blocking.or_else(|| tool.start_obstacle(from, net));
        return Err(refusal(commit.design().pcb(), &failure, obstacle));
    }
    if let Some(sized) = sized {
        tool.change_sizes(|choice| choice.use_custom_diff_pair_sizes(sized));
    }
    let mut fixed_to = from;
    for waypoint in waypoints {
        tool.move_to(waypoint);
        if vias.contains(&waypoint) {
            if let Err(failure) = tool.layer_event(LayerEvent::Via { via_type: ViaType::Through, select_layer: None }) {
                tool.cancel();
                return Err(refusal(commit.design().pcb(), &failure, failure.blocking));
            }
        }
        if !tool.pair_head_fixable() {
            return Err(stopped(&mut tool, commit.design().pcb(), fixed_to, waypoint));
        }
        if tool.fix(waypoint) {
            return Err(CommandError::Refused(format!("the pair ended at the waypoint {}, before `to`", mm(waypoint))));
        }
        fixed_to = waypoint;
    }
    tool.move_to(to);
    if !tool.pair_head_fixable() {
        return Err(stopped(&mut tool, commit.design().pcb(), fixed_to, to));
    }
    if !tool.fix(to) {
        tool.cancel();
        return Err(CommandError::Refused(format!("the pair reaches {} but ends on no pad, via or track of its two nets there", mm(to))));
    }
    let changes = tool.take_changes();
    let (length, vias) = added_copper(&changes);
    drop(tool);
    apply(commit, changes)?;
    commit.output(serde_json::json!({ "length_mm": crate::ax::mm(length.round() as i64), "vias": vias }));
    Ok(())
}
