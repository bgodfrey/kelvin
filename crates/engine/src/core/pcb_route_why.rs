use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::expr::item::{ItemId, find_by_uuid};
use crate::pcb::layer::{B_CU, EDGE_CUTS, F_CU, PcbLayerId};
use crate::project::Project;
use crate::router::pns_item::{BoardItemRef, NetHandle};
use crate::router::pns_kicad_iface::{net_code, net_handle};
use crate::router::pns_routing_settings::PnsMode;
use crate::router::router_tool::{RouteFailure, RouterTool};

use super::CommandError;
use super::args::Anchor;
use super::design::Design;
use super::pcb_route::router_tool;
use super::pcb_route_pair::named_footprint;

const FREE_STEP: i32 = 250_000;
const FREE_STEPS: i32 = 16;

pub(super) struct Request {
    pub(super) from: V2,
    pub(super) to: V2,
    pub(super) layer: PcbLayerId,
    pub(super) net: NetHandle,
    pub(super) width: Option<i32>,
    pub(super) mode: PnsMode,
    pub(super) ends: [Anchor; 2],
}

impl Request {
    pub(super) fn run(&self, tool: &mut RouterTool) -> Result<(), RouteFailure> {
        self.run_as(tool, self.from, self.to, self.layer, self.mode)
    }

    fn run_as(&self, tool: &mut RouterTool, from: V2, to: V2, layer: PcbLayerId, mode: PnsMode) -> Result<(), RouteFailure> {
        tool.set_mode(mode);
        tool.set_active_layer(layer);
        tool.start(from, self.net)?;
        if let Some(width) = self.width {
            tool.change_sizes(|choice| choice.use_custom_sizes(Some(width), None, None));
        }
        tool.route_to(to)
    }
}

pub(super) fn mm(at: V2) -> String {
    format!("[{}, {}] mm", f64::from(at.x) / 1e6, f64::from(at.y) / 1e6)
}

fn of_net(board: &Board, net: i32) -> String {
    match board.net_name(net) {
        "" => "(no net)".to_string(),
        name => format!("of net {name}"),
    }
}

pub(super) fn item_name(board: &Board, uuid: Kiid) -> String {
    let found = find_by_uuid(board, &uuid);
    let reference = |footprint: u32| board.footprints[footprint as usize].reference().to_string();
    match found {
        Some(ItemId::Pad { footprint, pad }) => {
            let pad = &board.footprints[footprint as usize].pads[pad as usize];
            let net = match board.net_name(pad.net) {
                "" => "no net".to_string(),
                name => format!("net {name}"),
            };
            format!("pad {}.{} ({net}) at {}", reference(footprint), pad.number, mm(pad.pos))
        }
        Some(ItemId::Footprint(footprint)) => format!("footprint {}", reference(footprint)),
        Some(item @ ItemId::Track(index)) => {
            let track = &board.tracks[index as usize];
            let kind = if matches!(item.view(board), crate::properties::ItemRef::Via(_)) { "via" } else { "track" };
            format!("{kind} {} on {}", of_net(board, track.net()), board.layer_name(item.layer(board)))
        }
        Some(ItemId::Zone(index)) => {
            let zone = &board.zones[index as usize];
            if zone.is_rule_area { format!("rule area {:?}", zone.name) } else { format!("zone {}", of_net(board, zone.net)) }
        }
        Some(item @ ItemId::Drawing(_)) if item.layer(board) == EDGE_CUTS => "the board edge".to_string(),
        Some(item) => match item.parent_footprint() {
            Some(footprint) => format!("a graphic item of {}", reference(footprint as u32)),
            None => format!("a drawing on {}", board.layer_name(item.layer(board))),
        },
        None => format!("item {uuid}"),
    }
}

pub(super) fn refusal(board: &Board, failure: &RouteFailure, obstacle: Option<BoardItemRef>) -> CommandError {
    CommandError::Refused(stopped(board, failure, obstacle, "the route"))
}

fn stopped(board: &Board, failure: &RouteFailure, obstacle: Option<BoardItemRef>, route: &str) -> String {
    let blocked = obstacle.map_or(String::new(), |item| format!(", blocked by {}", item_name(board, item.uuid)));
    format!("{}: {route} stops at {}{blocked}", failure.reason.trim_end_matches('.'), mm(failure.at))
}

fn pad_of<'a>(board: &'a Board, end: &Anchor, at: V2) -> Option<(String, &'a crate::pcb::pad::Pad)> {
    match end {
        Anchor::Pin { symbol, pin } => {
            let footprint = named_footprint(board, "from", symbol).ok()?;
            footprint.pads.iter().find(|pad| pad.number == *pin).map(|pad| (format!("{}.{pin}", footprint.reference()), pad))
        }
        Anchor::Point(_) => board.footprints.iter().find_map(|footprint| footprint.pads.iter().find(|pad| pad.pos == at).map(|pad| (format!("{}.{}", footprint.reference(), pad.number), pad))),
    }
}

fn free_point(tool: &mut RouterTool, from: V2, layer: PcbLayerId, net: NetHandle, width: i32) -> Option<V2> {
    let mut steps: Vec<(i32, i32, i32)> = (-FREE_STEPS..=FREE_STEPS).flat_map(|y| (-FREE_STEPS..=FREE_STEPS).map(move |x| (x * x + y * y, y, x))).collect();
    steps.sort_unstable();
    steps.into_iter().map(|(_, y, x)| V2::new(from.x + x * FREE_STEP, from.y + y * FREE_STEP)).find(|&at| tool.segment_free(at, at, layer, net, width))
}

fn working_change(design: &Design, project: Option<&Project>, request: &Request) -> Option<String> {
    let mut tries: Vec<(V2, V2, PcbLayerId, PnsMode, String)> = Vec::new();
    for layer in [F_CU, B_CU].into_iter().filter(|&layer| layer != request.layer && design.pcb().enabled_layers.contains(layer)) {
        tries.push((request.from, request.to, layer, request.mode, format!("pass layer:{:?}", design.pcb().layer_name(layer))));
    }
    tries.push((request.to, request.from, request.layer, request.mode, "swap from and to".to_string()));
    if !request.mode.can_shove() {
        tries.push((request.from, request.to, request.layer, PnsMode::Shove, "pass mode:\"shove\" (it moves other tracks)".to_string()));
    }
    tries.into_iter().find_map(|(from, to, layer, mode, change)| {
        let mut tool = router_tool(design, project, None, None).ok()?;
        request.run_as(&mut tool, from, to, layer, mode).is_ok().then_some(change)
    })
}

pub(super) fn route(design: &Design, project: Option<&Project>, tool: &mut RouterTool, request: &Request, failure: RouteFailure) -> CommandError {
    let board = design.pcb();
    let at_start = failure.reason.contains("start");
    let obstacle = failure.blocking.or_else(|| {
        if !at_start {
            return None;
        }
        tool.set_active_layer(request.layer);
        tool.start_obstacle(request.from, request.net)
    });
    let mut message = stopped(board, &failure, obstacle, &format!("the route on {}", board.layer_name(request.layer)));
    let from = pad_of(board, &request.ends[0], request.from);
    let to = pad_of(board, &request.ends[1], request.to);
    if let (Some((from_name, from)), Some((to_name, to))) = (&from, &to)
        && from.net != to.net
    {
        let named = |net: i32| match board.net_name(net) {
            "" => "no net".to_string(),
            name => format!("net {name}"),
        };
        message.push_str(&format!("; {from_name} is on {} and {to_name} on {}: join two pads of one net", named(from.net), named(to.net)));
        return CommandError::Refused(message);
    }
    if let Some(change) = working_change(design, project, request) {
        message.push_str(&format!("; next: {change}, tried and it routes"));
        return CommandError::Refused(message);
    }
    let part = from.as_ref().map_or_else(|| "the part at `from`".to_string(), |(name, _)| name.split('.').next().unwrap_or(name).to_string());
    let end = to.map_or_else(|| mm(request.to), |(name, _)| name);
    if at_start {
        let net = from.as_ref().map_or(request.net, |(_, pad)| net_handle(pad.net));
        let width = request.width.unwrap_or_else(|| tool.route_sizes().0);
        message.push_str(&format!("; next: move {part} clear, or place it with board.place_footprint near:\"{end}\" in place of `at`, which keeps its pads clear"));
        if let Some(free) = free_point(tool, request.from, request.layer, net, width) {
            message.push_str(&format!("; the nearest point where a track of this net fits is {}", mm(free)));
        }
    } else {
        let code = from.as_ref().map_or_else(|| net_code(request.net), |(_, pad)| pad.net);
        let name = board.net_name(code);
        message.push_str(&format!("; no single-layer attempt reached {end}"));
        if !name.is_empty() && request.width.is_none() && (request.net == NetHandle::NULL || request.net == net_handle(code)) {
            let args = serde_json::json!({"nets": [name], "retry": true, "max_seconds": 30});
            message.push_str(&format!("; next: if vias are allowed and you want to route all opens on this net, try board.autoroute {args}"));
        } else {
            message.push_str(&format!("; next: inspect the path from {part} to {end} for a legal via or a different endpoint on the same net"));
        }
    }
    CommandError::Refused(message)
}
