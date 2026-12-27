// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/api/api_pcb_sketch_route.cpp.

use std::collections::BTreeSet;
use std::time::Duration;

use kelvin_engine::core::design::RulesText;
use kelvin_engine::core::pcb_item::BoardItem;
use kelvin_engine::core::typed_items::{Typed, ADD_TYPED};
use kelvin_engine::core::{Call, Engine};
use kelvin_engine::geom::direction45::CornerMode;
use kelvin_engine::geom::shape_line_chain::ShapeLineChain;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::layer::{PcbLayerId, UNDEFINED_LAYER};
use kelvin_engine::router::sketch::route_board::{route_on_board, RouteFailure, RouteRequest, RouteResult};
use serde_json::json;

use super::info::validate_document;
use super::{board, resolve_item, ItemRef, PcbHandler};
use crate::enums::layer_from_proto;
use crate::kiapi::backplane as bp;
use crate::kiapi::common::types as ct;
use crate::kiapi::common::ApiResponseStatus;
use crate::server::bad_request;
use crate::utils::{pack_vector2, unpack_poly_line};

fn add_routable(item: ItemRef<'_>, id: Kiid, items: &mut BTreeSet<Kiid>) {
    match item {
        ItemRef::Footprint(footprint) => items.extend(footprint.pads.iter().map(|pad| pad.uuid)),
        ItemRef::Track(_) | ItemRef::Pad(..) | ItemRef::Zone(..) | ItemRef::Drawing(Drawing::Shape(_), _) => {
            items.insert(id);
        }
        _ => {}
    }
}

fn corner_mode(mode: bp::SketchRouteCornerMode) -> CornerMode {
    match mode {
        bp::SketchRouteCornerMode::SrcmRounded45 => CornerMode::Rounded45,
        bp::SketchRouteCornerMode::SrcmMitered90 => CornerMode::Mitered90,
        bp::SketchRouteCornerMode::SrcmRounded90 => CornerMode::Rounded90,
        _ => CornerMode::Mitered45,
    }
}

fn width(distance: Option<&ct::Distance>, name: &str) -> Result<i32, ApiResponseStatus> {
    let width = distance.map_or(0, |distance| distance.value_nm);
    i32::try_from(width).ok().filter(|width| *width >= 0).ok_or_else(|| bad_request(format!("{name} is out of range")))
}

fn kiid(id: Kiid) -> ct::Kiid {
    ct::Kiid { value: id.to_string() }
}

fn pack_failure(failure: RouteFailure) -> bp::SketchRouteFailure {
    bp::SketchRouteFailure {
        net: failure.net,
        start: failure.start.map(kiid),
        end: failure.end.map(kiid),
        start_pos: pack_vector2(failure.start_pos),
        end_pos: pack_vector2(failure.end_pos),
        reason: failure.reason.to_string(),
    }
}

pub(super) fn route_request(items: BTreeSet<Kiid>, time_limit_ms: u32) -> RouteRequest<'static> {
    RouteRequest {
        items,
        guide: ShapeLineChain::new(),
        preferred_layer: None,
        layers: Vec::new(),
        corner_mode: CornerMode::Mitered45,
        allow_vias: true,
        time_limit: (time_limit_ms > 0).then(|| Duration::from_millis(time_limit_ms.into())),
        track_width: 0,
        min_track_width: 0,
        connected_track_width: false,
        progress: None,
    }
}

pub(super) fn route(engine: &Engine, board: &Board, rules: &RulesText, mut request: RouteRequest<'_>) -> Result<RouteResult, ApiResponseStatus> {
    let settings = engine.project.as_ref().and_then(|project| project.local_settings.as_ref());
    request.connected_track_width = settings.is_none_or(|settings| settings.board().auto_track_width);
    let project = engine.project.as_ref().map(|project| &project.file);
    route_on_board(board, project, Some(rules), request).map_err(|error| bad_request(error.to_string()))
}

pub(super) fn is_routable_layer(board: &Board, layer: PcbLayerId) -> bool {
    layer.is_copper() && board.enabled_layers.contains(layer)
}

impl PcbHandler {
    fn board_with_open_commit(&mut self, engine: &mut Engine, connection: u64, client: &str) -> Result<(Board, RulesText), ApiResponseStatus> {
        board(engine)?;
        let look = |design: &kelvin_engine::core::design::Design| (design.pcb().clone(), design.rules_source().to_owned());
        if !self.commits.is_active(connection, client) {
            return Ok(look(engine.design()));
        }
        let pending = self.commits.current(connection, client);
        let typed = Typed { nets: pending.nets.clone(), items: pending.typed.clone(), ..Typed::default() };
        engine.preview_typed_with(&pending.calls, typed, look).map_err(|error| bad_request(error.to_string()))
    }

    pub(super) fn sketch_route(&mut self, engine: &mut Engine, connection: u64, client: &str, request: &bp::SketchRoute) -> Result<bp::SketchRouteResponse, ApiResponseStatus> {
        if request.board.is_none() {
            return Err(bad_request("SketchRoute needs `board` (the board's DocumentSpecifier)"));
        }
        validate_document(engine, request.board.as_ref())?;
        let (board, rules) = self.board_with_open_commit(engine, connection, client)?;

        let mut items = BTreeSet::new();
        for id in &request.items {
            let found = Kiid::parse(&id.value).and_then(|uuid| Some((uuid, resolve_item(&board, self.board_uuid, uuid)?)));
            let (uuid, item) = found.ok_or_else(|| bad_request(format!("item {} is not on the board", id.value)))?;
            add_routable(item, uuid, &mut items);
        }
        if request.items.is_empty() {
            for uuid in self.selection() {
                if let Some(item) = resolve_item(&board, self.board_uuid, uuid) {
                    add_routable(item, uuid, &mut items);
                }
            }
        }
        if items.is_empty() {
            return Err(bad_request("no pads, footprints, tracks or vias to route"));
        }

        let mut wanted = route_request(items, request.time_limit_ms);
        wanted.corner_mode = corner_mode(request.corner_mode());
        wanted.allow_vias = !request.disallow_vias;
        wanted.track_width = width(request.track_width.as_ref(), "track_width")?;
        wanted.min_track_width = width(request.min_track_width.as_ref(), "min_track_width")?;
        if let Some(guide) = &request.guide {
            let chain = unpack_poly_line(guide).map_err(|error| bad_request(error.to_string()))?;
            for point in &chain.points {
                wanted.guide.append(*point, false);
            }
            wanted.guide.set_closed(chain.closed);
        }
        let preferred = layer_from_proto(request.preferred_layer);
        if preferred != UNDEFINED_LAYER {
            if !is_routable_layer(&board, preferred) {
                return Err(bad_request("the preferred layer is not an enabled copper layer"));
            }
            wanted.preferred_layer = Some(preferred);
        }
        wanted.layers = request.layers.iter().map(|layer| layer_from_proto(*layer)).collect();
        if let Some(wrong) = request.layers.iter().zip(&wanted.layers).find(|(_, layer)| !is_routable_layer(&board, **layer)) {
            return Err(bad_request(format!("layer {} of `layers` is not an enabled copper layer", wrong.0)));
        }
        if !wanted.layers.is_empty() && wanted.preferred_layer.is_some_and(|layer| !wanted.layers.contains(&layer)) {
            return Err(bad_request("the preferred layer is not one of `layers`"));
        }

        let RouteResult { stats, connections, added, failures } = route(engine, &board, &rules, wanted)?;
        let created_items = added.iter().map(|item| kiid(item.uuid())).collect();
        let pending = self.commits.current(connection, client);
        for item in added {
            pending.calls.push(Call { command: ADD_TYPED.to_string(), args: json!({ "index": pending.typed.len() }) });
            pending.typed.push(BoardItem::Track(item));
        }
        if !self.commits.is_active(connection, client) {
            self.commits.push(engine, connection, client, "Sketch route via API")?;
        }
        Ok(bp::SketchRouteResponse {
            connections: connections as i32,
            routed: stats.routed as i32,
            failed: connections.saturating_sub(stats.routed) as i32,
            vias: stats.vias as i32,
            length_nm: stats.length,
            timed_out: stats.timed_out,
            elapsed_ms: stats.elapsed.as_secs_f64() * 1e3,
            created_items,
            failures: failures.into_iter().map(pack_failure).collect(),
            narrowed: stats.narrowed as i32,
        })
    }
}
