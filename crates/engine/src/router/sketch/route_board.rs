// Port of Backplane KiCad bp.17.3 pcbnew/router/sketch_route_board.h and sketch_route_board.cpp.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

use crate::core::design::RulesText;
use crate::geom::direction45::CornerMode;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::vector2d::V2;
use crate::kiid::Kiid;
use crate::libeval::drc_rule::{DrcConstraintType, Severity};
use crate::pcb::board::Board;
use crate::pcb::board_bbox::board_edges_bbox;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::layer::{PcbLayerId, B_CU, F_CU, UNDEFINED_LAYER};
use crate::pcb::padstack::PadstackMode;
use crate::pcb::track::{BoardTrack, Via, ViaType};
use crate::project::project_file::ProjectFile;
use crate::router::pns_item::{ItemRef, NetHandle};
use crate::router::pns_kicad_iface::{board_via_type, net_code, BoardRules, KicadIface, KicadIfaceError};
use crate::router::pns_router::{Router, RouterIface};
use crate::router::pns_tool_base::ToolBase;

use super::{board_conventions, collect_connections, Connection, ProgressCallback, SketchOptions, SketchRouter, SketchStats, SketchViaKind};

pub struct RouteRequest<'a> {
    pub items: BTreeSet<Kiid>,
    pub guide: ShapeLineChain,
    pub preferred_layer: Option<PcbLayerId>,
    pub layers: Vec<PcbLayerId>,
    pub corner_mode: CornerMode,
    pub allow_vias: bool,
    pub time_limit: Option<Duration>,
    pub track_width: i32,
    pub min_track_width: i32,
    pub connected_track_width: bool,
    pub progress: Option<ProgressCallback<'a>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RouteFailure {
    pub net: String,
    pub start: Option<Kiid>,
    pub end: Option<Kiid>,
    pub start_pos: V2,
    pub end_pos: V2,
    pub reason: &'static str,
}

#[derive(Default)]
pub struct RouteResult {
    pub stats: SketchStats,
    pub connections: usize,
    pub added: Vec<BoardTrack>,
    pub failures: Vec<RouteFailure>,
}

fn is_ghost_layer(via: &Via, layer: PcbLayerId, copper_count: i32) -> bool {
    if via.via_type == ViaType::Through || via.padstack.mode != PadstackMode::FrontInnerBack {
        return false;
    }
    match layer {
        F_CU => via.top_layer() != F_CU,
        B_CU => via.bottom_layer() != B_CU,
        _ => copper_count == 2,
    }
}

fn via_like(board: &Board, kind: &SketchViaKind) -> Option<Via> {
    board.tracks.iter().find_map(|track| match track {
        BoardTrack::Via(via) if Some(via.uuid) == kind.like => Some(via.clone()),
        _ => None,
    })
}

fn rules_allow(rules: &BoardRules, via: &Via, kind: &SketchViaKind, copper_count: i32) -> bool {
    let ignored = |severity: Severity| severity == Severity::Ignore;
    let within = |ty: DrcConstraintType, layer: PcbLayerId, value: i32| {
        let found = rules.eval_via(ty, via, layer);
        let range = &found.value;
        found.is_null()
            || ignored(found.severity(rules.engine()))
            || (!range.has_min() || value >= range.min()) && (!range.has_max() || value <= range.max())
    };
    if !within(DrcConstraintType::HoleSize, UNDEFINED_LAYER, kind.drill) {
        return false;
    }
    let sizes_ok = via.padstack.for_each_unique_layer().into_iter().filter(|layer| !is_ghost_layer(via, *layer, copper_count)).all(|layer| {
        let width = via.width(layer);
        within(DrcConstraintType::ViaDiameter, layer, width) && within(DrcConstraintType::AnnularWidth, layer, (width - kind.drill) / 2)
    });
    if !sizes_ok {
        return false;
    }
    let disallow = rules.eval_via(DrcConstraintType::Disallow, via, UNDEFINED_LAYER);
    disallow.disallow_flags == 0 || ignored(disallow.severity(rules.engine()))
}

fn new_item(board: &Board, iface: &KicadIface<'_>, kinds: &[SketchViaKind], item: ItemRef<'_>) -> Option<BoardTrack> {
    let made = iface.create_board_item(item)?;
    let (BoardTrack::Via(made), Some(via)) = (&made, item.as_via()) else { return Some(made) };
    let layers = via.base.layers;
    let same = |kind: &&SketchViaKind| {
        kind.via_type == via.via_type
            && kind.layers == (layers.start(), layers.end())
            && kind.diameter == via.diameter(layers.start())
            && kind.drill == via.drill
    };
    let like = kinds.iter().filter(same).find_map(|kind| via_like(board, kind));
    Some(BoardTrack::Via(match like {
        Some(like) => Via { pos: made.pos, net: made.net, is_free: made.is_free, uuid: made.uuid, locked: false, ..like },
        None => made.clone(),
    }))
}

fn failure(router: &Router<'_>, board: &Board, conn: &Connection, reason: &'static str) -> RouteFailure {
    let parent = |id| router.get_world().item(id).parent().map(|parent| parent.uuid);
    let net = usize::try_from(net_code(conn.net)).ok().and_then(|code| board.nets.get(code));
    RouteFailure {
        net: net.cloned().unwrap_or_default(),
        start: parent(conn.start),
        end: parent(conn.end),
        start_pos: conn.start_pos,
        end_pos: conn.end_pos,
        reason,
    }
}

fn route<'a>(iface: &'a KicadIface<'a>, router: &mut Router<'a>, connectivity: &ConnectivityData, request: RouteRequest<'_>) -> RouteResult {
    let board = iface.board();
    let rules = iface.rules();
    let connections = collect_connections(board, connectivity, router.get_world(), &request.items);
    let mut result = RouteResult { connections: connections.len(), ..RouteResult::default() };
    if connections.is_empty() {
        return result;
    }

    let probes: RefCell<HashMap<(Option<Kiid>, i32, i32), Via>> = RefCell::default();
    let mut options = SketchOptions {
        corner_mode: request.corner_mode,
        boundary: board_edges_bbox(board),
        guide: request.guide,
        allow_vias: request.allow_vias,
        track_width: request.track_width,
        min_track_width: request.min_track_width,
        preferred_layer: request.preferred_layer.map(|layer| iface.get_pns_layer_from_board_layer(layer.0)),
        layers: request.layers.iter().map(|layer| iface.get_pns_layer_from_board_layer(layer.0)).collect(),
        ..SketchOptions::default()
    };
    if let Some(limit) = request.time_limit {
        options.time_limit = limit;
    }
    board_conventions(board, iface, &mut options);
    options.via_allowed = Some(Box::new(|kind: &SketchViaKind, net: NetHandle, pos: V2| {
        let mut probes = probes.borrow_mut();
        let probe = probes.entry((kind.like, kind.diameter, kind.drill)).or_insert_with(|| {
            via_like(board, kind).unwrap_or_else(|| {
                let mut via = Via::new();
                via.via_type = board_via_type(kind.via_type);
                via.padstack.drill.start = PcbLayerId(iface.get_board_layer_from_pns_layer(kind.layers.0));
                via.padstack.drill.end = PcbLayerId(iface.get_board_layer_from_pns_layer(kind.layers.1));
                via.padstack.drill.size = V2::new(kind.drill, kind.drill);
                via.padstack.copper_layer_mut(F_CU).shape.size = V2::new(kind.diameter, kind.diameter);
                via
            })
        });
        probe.pos = pos;
        probe.net = net_code(net).max(0);
        rules_allow(rules, probe, kind, board.copper_layer_count)
    }));

    let kinds = options.via_kinds.clone();
    let mut sketch = SketchRouter::new(board, options, request.progress);
    let node = sketch.route(router.get_world_mut(), &connections);
    result.stats = sketch.stats().clone();

    let reason = if result.stats.cancelled {
        "cancelled before it was routed"
    } else if result.stats.timed_out {
        "the time limit ran out before a route was found"
    } else if !request.allow_vias {
        "no path keeps every clearance on one layer (vias not allowed)"
    } else {
        "no path keeps every clearance, after rip-up and retry"
    };
    result.failures = result.stats.failed.iter().map(|index| failure(router, board, &connections[*index], reason)).collect();

    if let Some(node) = node {
        let world = router.get_world();
        let (_, added) = world.get_updated_items(node);
        result.added = added.into_iter().filter_map(|id| new_item(board, iface, &kinds, world.item(id))).collect();
    }
    result
}

pub fn route_on_board(board: &Board, project: Option<&ProjectFile>, rules: Option<&RulesText>, request: RouteRequest<'_>) -> Result<RouteResult, KicadIfaceError> {
    let mut board = board.clone();
    let connectivity = ConnectivityData::build(&mut board);
    let connected = request.connected_track_width;
    let mut tool = ToolBase::new(&board, project, rules, |board, rules| KicadIface::new(board, rules, project, connected))?;
    Ok(tool.with(|iface, router| route(iface, router, &connectivity, request)))
}
