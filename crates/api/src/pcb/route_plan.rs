// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/api/api_pcb_plan.cpp (handleRoutePlan): routes the
// approved plan one step at a time, a few nets of a corridor per call, then pours the approved planes.

use std::collections::{BTreeMap, BTreeSet};

use kelvin_engine::core::pcb_item::BoardItem;
use kelvin_engine::core::typed_items::{Typed, ADD_TYPED, REPLACE_TYPED};
use kelvin_engine::core::{Call, Engine};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::board_connected_item::ItemRef;
use kelvin_engine::pcb::layer::{Lset, PcbLayerId};
use kelvin_engine::pcb::plan::{BoardPlan, Corridor, Plane, Status};
use kelvin_engine::pcb::polyline::LineChain;
use kelvin_engine::pcb::zone::Zone;
use serde_json::json;

use super::plan::{audit, plan, Change};
use super::sketch_route::{is_routable_layer, route, route_request};
use super::{board, PcbHandler};
use crate::editor::apply_typed_as;
use crate::kiapi::backplane::plan as bp;
use crate::kiapi::common::ApiResponseStatus;

#[derive(Default)]
pub(super) struct PlanRouting {
    corridor: String,
    tried: BTreeMap<String, BTreeSet<String>>,
}

type NetPads = BTreeMap<String, Vec<(Kiid, ItemRef)>>;

fn layer_id(board: &Board, name: &str) -> Option<PcbLayerId> {
    board.enabled_layers.seq().into_iter().find(|layer| board.layer_name(*layer) == name || layer.standard_name() == name)
}

fn next_corridor(plan: &BoardPlan, only: &BTreeSet<&str>) -> Option<usize> {
    let wanted = |corridor: &Corridor| (only.is_empty() || only.contains(corridor.id.as_str())) && matches!(corridor.status, Status::Routing | Status::Approved) && plan.corridor_allowed(corridor);
    let candidates = plan.corridors.iter().enumerate().filter(|(_, corridor)| wanted(corridor));
    candidates.min_by_key(|(_, corridor)| (corridor.status != Status::Routing, corridor.order)).map(|(index, _)| index)
}

fn group_pads(board: &Board, plan: &BoardPlan, corridor: &Corridor) -> NetPads {
    let mut pads = NetPads::new();
    let Some(group) = plan.group(&corridor.group) else { return pads };
    let parts: BTreeSet<&str> = corridor.from.iter().chain(&corridor.to).map(String::as_str).collect();
    for (index, footprint) in board.footprints.iter().enumerate().filter(|(_, footprint)| parts.is_empty() || parts.contains(footprint.reference())) {
        for (pad_index, pad) in footprint.pads.iter().enumerate() {
            let net = usize::try_from(pad.net).ok().and_then(|code| board.nets.get(code));
            if let Some(net) = net.filter(|net| group.nets.contains(net)) {
                pads.entry(net.clone()).or_default().push((pad.uuid, ItemRef::Pad { footprint: index as u32, pad: pad_index as u32 }));
            }
        }
    }
    pads
}

fn open_nets(engine: &Engine, pads: &NetPads) -> BTreeSet<String> {
    let edges = engine.design().connectivity().map(|connectivity| connectivity.unconnected_edges()).unwrap_or_default();
    let open: BTreeSet<ItemRef> = edges.iter().flat_map(|edge| [edge.source, edge.target]).collect();
    pads.iter().filter(|(_, pads)| pads.len() >= 2 && pads.iter().any(|(_, pad)| open.contains(pad))).map(|(net, _)| net.clone()).collect()
}

fn plane_zone(board: &Board, blank: Zone, plane: &Plane) -> Option<(Zone, bool)> {
    let net = board.find_net_by_name(&plane.net)?;
    let mut layers = Lset::EMPTY;
    layers.set(layer_id(board, &plane.layer)?);
    let ring = |points: &Vec<_>| {
        let mut chain = LineChain::default();
        for point in points {
            chain.append(*point);
        }
        chain.set_closed(true);
        chain
    };
    let outline = plane.outline.iter().map(ring).collect();
    let name = format!("plan:{}", plane.id);
    let poured = board.zones.iter().find(|zone| zone.name == name && zone.net == net && zone.layers == layers);
    let mut zone = Zone { net, name, priority: plane.priority.max(0) as u32, outline, ..poured.map_or(blank, |zone| Zone::clone(zone)) };
    zone.un_fill();
    zone.set_layer_set(layers);
    Some((zone, poured.is_some()))
}

fn add_items(items: Vec<BoardItem>) -> (Vec<Call>, Typed) {
    let calls = (0..items.len()).map(|index| Call { command: ADD_TYPED.to_string(), args: json!({ "index": index }) }).collect();
    (calls, Typed { items, ..Typed::default() })
}

impl PcbHandler {
    fn pour_planes(&mut self, engine: &mut Engine, client: &str, mut next: BoardPlan, only: &BTreeSet<&str>) -> Result<bp::RoutePlanResponse, ApiResponseStatus> {
        let mut zones = Vec::new();
        for index in 0..next.planes.len() {
            let plane = &next.planes[index];
            if (!only.is_empty() && !only.contains(plane.id.as_str())) || !next.plane_approved(plane) {
                continue;
            }
            let zone = plane_zone(board(engine)?.1, engine.new_zone(), plane);
            next.planes[index].status = if zone.is_some() { Status::Routed } else { Status::Failed };
            zones.extend(zone);
        }
        let created: Vec<String> = zones.iter().map(|(zone, _)| zone.uuid.to_string()).collect();
        if !zones.is_empty() {
            let command = |poured: bool| if poured { REPLACE_TYPED } else { ADD_TYPED };
            let mut calls: Vec<Call> = zones.iter().enumerate().map(|(index, (_, poured))| Call { command: command(*poured).to_string(), args: json!({ "index": index }) }).collect();
            let typed = Typed { items: zones.into_iter().map(|(zone, _)| BoardItem::Zone(zone)).collect(), ..Typed::default() };
            calls.push(Call { command: "zone.fill_selected".to_string(), args: json!({ "zones": created }) });
            apply_typed_as(engine, &format!("{client}#plan"), "Plan: plane regions", calls, typed)?;
        }
        self.commit_plan(engine, next, Change { client, label: "Routing plan: planes poured", op: "route", items: Vec::new() })?;
        self.plan_routing = PlanRouting::default();
        Ok(bp::RoutePlanResponse { done: true, created, ..bp::RoutePlanResponse::default() })
    }

    fn route_nets(&self, engine: &mut Engine, client: &str, next: &BoardPlan, corridor: &Corridor, items: BTreeSet<Kiid>, time_limit_ms: u32) -> Result<Vec<String>, ApiResponseStatus> {
        let mut request = route_request(items, time_limit_ms);
        for point in &corridor.path {
            request.guide.append(*point, false);
        }
        let added = {
            let design = engine.design();
            let board = design.pcb();
            request.preferred_layer = layer_id(board, &corridor.layer).filter(|layer| is_routable_layer(board, *layer));
            route(engine, board, &design.rules_source().to_owned(), request)?.added
        };
        let created = added.iter().map(|item| item.uuid().to_string()).collect();
        if !added.is_empty() {
            let name = next.group(&corridor.group).map_or(&corridor.id, |group| &group.name);
            let (calls, typed) = add_items(added.into_iter().map(BoardItem::Track).collect());
            apply_typed_as(engine, &format!("{client}#plan"), &format!("Plan: route {name}"), calls, typed)?;
        }
        Ok(created)
    }

    pub(super) fn route_plan(&mut self, engine: &mut Engine, client: &str, request: &bp::RoutePlan) -> Result<bp::RoutePlanResponse, ApiResponseStatus> {
        let mut next = (*plan(engine)?).clone();
        let only: BTreeSet<&str> = request.ids.iter().map(String::as_str).collect();
        let max_nets = usize::try_from(request.max_nets).ok().filter(|nets| *nets > 0).unwrap_or(4);

        if next.corridor(&self.plan_routing.corridor).is_some_and(|corridor| corridor.status == Status::Proposed) {
            self.plan_routing = PlanRouting::default();
            return Ok(bp::RoutePlanResponse { stopped: true, done: true, ..bp::RoutePlanResponse::default() });
        }
        let Some(index) = next_corridor(&next, &only) else {
            return self.pour_planes(engine, client, next, &only);
        };
        let mut corridor = next.corridors[index].clone();
        self.plan_routing.corridor.clone_from(&corridor.id);

        let pads = group_pads(board(engine)?.1, &next, &corridor);
        let mut open = open_nets(engine, &pads);
        let tried = self.plan_routing.tried.entry(corridor.id.clone()).or_default();
        let batch: Vec<String> = open.iter().filter(|net| !tried.contains(*net)).take(max_nets).cloned().collect();
        tried.extend(batch.iter().cloned());

        let mut created = Vec::new();
        if !batch.is_empty() {
            let items = batch.iter().flat_map(|net| &pads[net]).map(|(uuid, _)| *uuid).collect();
            created = self.route_nets(engine, client, &next, &corridor, items, request.time_limit_ms)?;
            open = open_nets(engine, &pads);
        }

        let tried = &self.plan_routing.tried[&corridor.id];
        corridor.total = pads.len() as i32;
        corridor.routed = (pads.len() - open.len()) as i32;
        corridor.failed = open.intersection(tried).count() as i32;
        corridor.status = if open.iter().any(|net| !tried.contains(net)) {
            Status::Routing
        } else {
            self.plan_routing.tried.remove(&corridor.id);
            if corridor.failed > 0 { Status::Failed } else { Status::Routed }
        };
        next.corridors[index] = corridor.clone();
        self.commit_plan(engine, next, Change { client, label: "Routing plan progress", op: "progress", items: vec![corridor.id.clone()] })?;

        let (_, progress) = audit(engine, &*plan(engine)?)?;
        Ok(bp::RoutePlanResponse {
            done: false,
            stopped: false,
            corridor: corridor.id,
            routed: corridor.routed,
            total: corridor.total,
            failed: corridor.failed,
            created,
            report: progress.items_json().to_string(),
        })
    }
}
