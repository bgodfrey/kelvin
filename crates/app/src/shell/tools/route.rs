// Port of KiCad 10.0.8 pcbnew/router/router_tool.cpp (ROUTER_TOOL::MainLoop and performRouting: a click starts a route,
// motion moves the head, a click fixes it, a double click or the finish key ends it, escape ends it with what is fixed)
// over the routing steps of the engine, and of pcbnew/router/router_preview_item.cpp (the preview of the head, its
// clearance and its vias).

use std::collections::VecDeque;

use kelvin_engine::core::{Call, CommandError};
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::layer::PcbLayerId;
use kelvin_engine::pcb::track::BoardTrack;
use kelvin_engine::router::pns_kicad_iface::{Preview, PreviewItem, PreviewShape};
use rune::{Color, Drag, El, LineCap, Mods, Phase, Shape, canvas};
use serde_json::{Value, json};

use super::super::keymap::Action;
use super::super::{BOARD, State};
use super::super::model::LayerId;
use super::grid::{self, Anchor, Snapper};
use super::{Active, editor, route_hud, screen, world};
use crate::shell::feedback::Kind;

mod autoroute;
mod bodies;
pub(in crate::shell) mod nudge;
pub(super) use autoroute::{apply_autoroute, commit_routes};
mod ghost;
mod pointer;
use pointer::{drag_fix_args, move_args, pointer_args, snapped};
mod ribbon;
mod inspector;
mod loan;
mod scenes;
mod tour;
mod worker;
#[cfg(test)]
mod action_tests;
#[cfg(test)]
mod worker_tests;

pub use autoroute::{AutorouteRun, finish_by_hand, finished, forget as forget_autoroute, hand_over, stop as stop_autoroute, take as take_autoroute};
pub use inspector::{inspector, routed_nets};
use tour::off_tour_pad;
pub use tour::{tour_fix_at, tour_head_at, tour_move_to};
pub use loan::{give_back_now, keep_warm, run_pending_move, take_moved};
use loan::{Waiting, cancel_lent, deferred, fix_lent, forget_ended, lent, send_move, start_lent, wait};
pub use scenes::{first_long_track, pair_dimensions_scene, scene, settings_scene};
#[cfg(test)]
use scenes::unrouted_pad;
pub use worker::Worker;
use crate::shell::palette::form::Creating;

#[derive(Clone, Copy, Default, PartialEq)]
pub enum Mode {
    MarkObstacles,
    Shove,
    HugPush,
    #[default]
    Walkaround,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Mode::MarkObstacles => "Highlight collisions",
            Mode::Shove => "Shove",
            Mode::HugPush => "Hug and push",
            Mode::Walkaround => "Walk around",
        }
    }

    fn of_name(name: &str) -> Mode {
        match name {
            "mark_obstacles" => Mode::MarkObstacles,
            "shove" => Mode::Shove,
            "hug" => Mode::HugPush,
            _ => Mode::Walkaround,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Mode::MarkObstacles => "mark_obstacles",
            Mode::Shove => "shove",
            Mode::HugPush => "hug",
            Mode::Walkaround => "walkaround",
        }
    }

    fn next(self) -> Mode {
        match self {
            Mode::MarkObstacles => Mode::Shove,
            Mode::Shove => Mode::HugPush,
            Mode::HugPush => Mode::Walkaround,
            Mode::Walkaround => Mode::MarkObstacles,
        }
    }
}

#[derive(Default)]
pub struct Route {
    snapper: Snapper,
    cursor: Option<(V2, Option<Anchor>)>,
    routing: bool,
    dragging: bool,
    free_angle: bool,
    diff_pair: bool,
    moved: bool,
    prior_net: Option<i32>,
    highlighting: bool,
    start_with_via: bool,
    placing_via: bool,
    start: Option<V2>,
    queue: VecDeque<V2>,
    looping: bool,
    from_end: bool,
    original_layer: Option<LayerId>,
    preview: Preview,
    pub(super) hud: route_hud::Hud,
    corner_mode: String,
    drag_footprints: Vec<Kiid>,
    drag_ids: Vec<Kiid>,
    contacts: std::sync::OnceLock<Vec<measure::Contact>>,
    drag_origin: V2,
    shaded_at: V2,
    dynamic_ratsnest: super::inline_drag::Lines,
    pub(super) shades: Vec<Vec<V2>>,
    pending: Option<Value>,
    sent_at: f64,
    starting: Option<(V2, std::time::Instant)>,
    warmed: Option<u64>,
    waiting: VecDeque<Waiting>,
    replay_at: Option<usize>,
    dropping: bool,
    closing: Option<&'static str>,
    generation: Option<u64>,
    bridge: Option<Preview>,
    blocked: Option<String>,
    ghost: Preview,
    seeking: bool,
    sought: bool,
}

impl Route {

    pub fn drag_footprints(&self) -> &[Kiid] {
        &self.drag_footprints
    }

    pub fn routing(&self) -> bool {
        self.routing
    }

    pub fn gesturing(&self) -> bool {
        self.routing || self.dragging || self.starting.is_some()
    }

    pub fn placing_via(&self) -> bool {
        self.placing_via
    }

    pub fn start_point(&self) -> Option<V2> {
        self.start
    }

    pub fn hud_shown(&self) -> bool {
        self.routing && !self.dragging && self.hud.shown()
    }

    pub fn dragging(&self) -> bool {
        self.dragging
    }

    pub fn free_angle(&self) -> bool {
        self.free_angle
    }

    pub fn diff_pair(&self) -> bool {
        self.diff_pair
    }

    pub fn looping(&self) -> bool {
        self.looping
    }

    pub fn blocked(&self) -> Option<&str> {
        self.blocked.as_deref().filter(|_| self.routing)
    }

    pub fn from_end(&self) -> bool {
        self.from_end
    }
}

pub fn start(s: &mut State, diff_pair: bool) {
    if !matches!(s.ui.view, super::super::View::Board) || s.engine.is_none() {
        return;
    }
    if s.refused_while_autorouting() {
        return;
    }
    if !s.tour_may_route() {
        return;
    }
    if !matches!(s.tools.active, Some(Active::Route(_))) {
        super::end_active(s);
        s.tools.select.cancel();
        s.tools.active = Some(Active::Route(Route::default()));
    }
    if route(s).is_some_and(|r| r.routing) {
        return;
    }
    if let Some(r) = route(s) {
        r.diff_pair = diff_pair;
    }
    if s.tour.is_some() {
        return;
    }
    let Some(point) = s.ui.pointer else { return };
    moved(s, point, Mods::default());
    if diff_pair || !ribbon::begin(s) {
        begin(s, Some((point, Mods::default())));
    }
}

pub fn route_selected(s: &mut State, from_end: bool) {
    if !matches!(s.ui.view, super::super::View::Board) || s.engine.is_none() || s.tools.active.as_ref().is_some_and(|active| super::same_tool(active, "route")) {
        return;
    }
    super::end_active(s);
    let mut shown = s.shown_selection();
    shown.sort_by_key(|id| s.selection_order.iter().position(|other| other == id).unwrap_or(usize::MAX));
    let items: Vec<String> = shown.iter().map(Kiid::to_string).collect();
    if items.is_empty() {
        return;
    }
    let Some(engine) = s.engine.as_ref() else { return };
    let answer = match engine.query("board.route_selected_anchors", &json!({ "items": items })) {
        Ok(answer) => answer,
        Err(error) => {
            let words = s.command_error_words("board.route_selected_anchors", &error);
            s.say(Kind::Refusal { near: None }, "Not done", words);
            return;
        }
    };
    let queue: VecDeque<V2> = answer["anchors"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|anchor| Some(V2::new(i32::try_from(anchor["at"][0].as_i64()?).ok()?, i32::try_from(anchor["at"][1].as_i64()?).ok()?)))
        .collect();
    if queue.is_empty() {
        s.say(Kind::Info, "Route Selected", "The selection has no unrouted connection.");
        return;
    }
    s.tools.select.cancel();
    s.set_selection(Default::default());
    s.tools.active = Some(Active::Route(Route { queue, looping: true, from_end, original_layer: Some(s.doc.active_layer), ..Route::default() }));
    advance(s);
}

pub fn route_from_pad(s: &mut State, pad: Kiid) {
    if !matches!(s.ui.view, super::super::View::Board) || s.engine.is_none() || s.refused_while_autorouting() {
        return;
    }
    let at = s.board().and_then(|board| board.footprints.iter().flat_map(|footprint| footprint.pads.iter()).find(|found| found.uuid == pad).map(|found| found.pos));
    let Some(at) = at else {
        s.say(Kind::Info, "Route", "The pad is no longer on the board.");
        return;
    };
    super::end_active(s);
    s.tools.select.cancel();
    s.set_selection(Default::default());
    s.tools.active = Some(Active::Route(Route { queue: VecDeque::from([at]), original_layer: Some(s.doc.active_layer), ..Route::default() }));
    advance(s);
}

fn advance(s: &mut State) {
    loop {
        let Some(r) = route(s) else { return };
        let Some(next) = r.queue.pop_front() else {
            r.looping = false;
            s.tools.active = None;
            return;
        };
        let (original, from_end) = (r.original_layer, r.from_end);
        let cursor = editor(s).mirror(s, next);
        if let Some(r) = route(s) {
            r.cursor = Some((cursor, None));
        }
        if let Some(layer) = original {
            s.doc.active_layer = layer;
        }
        begin(s, None);
        if route(s).is_some_and(|r| r.starting.is_some()) {
            return;
        }
        if route(s).is_some_and(|r| r.routing) {
            if from_end {
                step(s, "route.continue_from_end", json!({}));
            }
            return;
        }
    }
}

pub fn cancel_current_item(s: &mut State) {
    if route(s).is_some_and(|r| r.looping && r.routing) {
        step(s, "route.cancel", json!({}));
    }
}

pub fn routable(s: &State, ids: &[Kiid]) -> bool {
    let Some(board) = s.board() else { return false };
    let items: Vec<&BoardTrack> = ids.iter().filter_map(|id| board.tracks.iter().find(|t| t.uuid() == *id)).collect();
    if items.is_empty() || items.len() != ids.len() {
        return false;
    }
    items.len() == 1
        || items.iter().all(|item| matches!(item, BoardTrack::Track(track) if track.mid.is_none()))
        || items.iter().all(|item| matches!(item, BoardTrack::Via(_)))
}

fn only_footprints(s: &State, ids: &[Kiid]) -> bool {
    let Some(board) = s.board() else { return false };
    !ids.is_empty() && ids.iter().all(|id| board.footprints.iter().any(|footprint| footprint.uuid == *id))
}

fn break_target(s: &State) -> Option<Kiid> {
    let board = s.board()?;
    let plain = |id: Kiid| matches!(board.tracks.iter().find(|t| t.uuid() == id), Some(BoardTrack::Track(_)));
    let ids: Vec<Kiid> = s.selected.iter().copied().collect();
    match ids[..] {
        [id] if plain(id) => Some(id),
        [] => s.ui.pointer.and_then(|point| super::meander::track_at(s, editor(s).mirror(s, world(s, point)))).filter(|id| plain(*id)),
        _ => None,
    }
}

pub fn steppable(s: &State) -> Option<Vec<Kiid>> {
    if s.ui.view != super::super::View::Board || s.tools.active.is_some() {
        return None;
    }
    let board = s.board()?;
    let selection = s.shown_selection();
    (!selection.is_empty() && selection.iter().all(|id| board.tracks.iter().any(|track| track.uuid() == *id))).then_some(selection)
}

fn step_selection(s: &mut State, a: Action) {
    let Some(selection) = steppable(s) else { return };
    let (what, direction) = match a {
        Action::RouteWidthNext => ("track_width", "up"),
        Action::RouteWidthPrev => ("track_width", "down"),
        Action::RouteViaSizeNext => ("via_size", "up"),
        _ => ("via_size", "down"),
    };
    s.run_command("board.step_sizes", json!({ "selection": selection.iter().map(Kiid::to_string).collect::<Vec<_>>(), "what": what, "direction": direction }));
}

pub fn breakable(s: &State) -> bool {
    break_target(s).is_some()
}

pub fn break_track(s: &mut State) {
    let Some(point) = s.ui.pointer else { return };
    if !matches!(s.ui.view, super::super::View::Board) || s.engine.is_none() || s.tools.active.as_ref().is_some_and(|active| super::same_tool(active, "route")) {
        return;
    }
    super::end_active(s);
    let Some(id) = break_target(s) else { return };
    if track_locked(s, id) {
        super::break_card::ask(s, id, point);
        return;
    }
    break_at(s, id, point);
}

fn track_locked(s: &State, id: Kiid) -> bool {
    let board = s.board();
    board.is_some_and(|board| board.tracks.iter().any(|t| t.uuid() == id && matches!(t, BoardTrack::Track(t) if t.locked)))
}

pub fn break_at(s: &mut State, id: Kiid, point: [f32; 2]) {
    if s.refused_while_autorouting() {
        return;
    }
    s.tools.select.cancel();
    s.tools.active = Some(Active::Route(Route::default()));
    moved(s, point, Mods::default());
    let cursor = route(s).and_then(|r| r.cursor).map(|(cursor, _)| cursor);
    if let Some(cursor) = cursor {
        step(s, "route.break_track", json!({ "at": self::at(s, cursor), "item": id.to_string() }));
    }
    s.tools.active = None;
}

pub fn drag(s: &mut State, point: [f32; 2], free_angle: bool) -> bool {
    if s.tour.is_some() {
        return false;
    }
    if !matches!(s.ui.view, super::super::View::Board) || s.engine.is_none() || s.tools.active.as_ref().is_some_and(|active| super::same_tool(active, "route")) {
        return false;
    }
    if s.refused_while_autorouting() {
        return false;
    }
    let carried = super::edit::release_for_drag(s);
    if matches!(s.tools.active, Some(Active::Move(_))) {
        return false;
    }
    let from = carried.map_or(point, |origin| screen(s, origin));
    super::end_active(s);
    let hover = s.shown_selection().is_empty();
    if hover {
        super::select::select_point_trimmed(s, point, super::select::Modifiers::default(), super::edit::drag_candidate, super::inline_drag::neighboring_segment);
        if s.tools.select.clarify.is_some() {
            return false;
        }
    }
    let ids: Vec<Kiid> = s.selected.iter().copied().collect();
    let shown = s.shown_selection();
    let ids = if only_footprints(s, &shown) && !routable(s, &ids) { shown } else { ids };
    let started = (routable(s, &ids) || only_footprints(s, &ids)) && {
        s.tools.select.cancel();
        s.tools.active = Some(Active::Route(Route { dragging: true, free_angle, ..Route::default() }));
        moved(s, from, Mods::default());
        let at = route(s).and_then(|r| r.cursor).map(|(cursor, _)| cursor);
        let layer = s.doc.layer(s.doc.active_layer).map(|l| l.name.clone());
        match (at, layer) {
            (Some(at), Some(layer)) => {
                let items: Vec<String> = ids.iter().map(Kiid::to_string).collect();
                let mode = s.tools.router_mode.name();
                let footprints = if only_footprints(s, &ids) { ids.clone() } else { Vec::new() };
                let warp = carried.is_none() && s.ui.common.input_warp_mouse_on_move;
                let anchor = footprints.first().filter(|_| warp && footprints.len() == 1).and_then(|id| s.engine.as_ref()?.design().pcb().footprints.iter().find(|f| f.uuid == *id)).map(|f| f.pos);
                let grab = anchor.map_or(at, |anchor| editor(s).mirror(s, anchor));
                if let Some(r) = route(s) {
                    r.drag_footprints = footprints;
                    r.drag_ids = ids.clone();
                    r.drag_origin = anchor.unwrap_or(at);
                    r.start = Some(grab);
                }
                step(s, "route.drag", json!({ "at": self::at(s, at), "items": items, "layer": layer, "free_angle": free_angle, "mode": mode, "warp_cursor": warp, "pair": !free_angle }))
            }
            _ => false,
        }
    };
    if !started {
        if matches!(s.tools.active, Some(Active::Route(_))) {
            s.tools.active = None;
        }
        if hover {
            s.set_selection(Default::default());
        }
        return false;
    }
    if let Some(r) = route(s) {
        r.moved = false;
    }
    super::inline_drag::sync_block(s);
    if carried.is_some() {
        moved(s, point, Mods::default());
    }
    true
}

pub fn release_to_move(s: &mut State) -> Option<(V2, Vec<Kiid>)> {
    let r = route(s).filter(|r| r.dragging && !r.drag_footprints.is_empty())?;
    let held = (r.start?, r.drag_footprints.clone());
    cancel(s);
    Some(held)
}

pub fn open_settings(s: &mut State) {
    if lent(s) {
        wait(s, Waiting::Action(Action::RouteSettings));
        return;
    }
    let Some(current) = s.engine.as_mut().and_then(|engine| engine.route_settings().ok()) else { return };
    let creating = Creating { command: "route.set_settings", base: json!({}), layer: PcbLayerId(0), net: 0, flat: true };
    crate::dialogs::open_new(s, &crate::dialogs::pcb::ROUTER_SETTINGS, creating);
    s.fill_form(|form| {
        crate::dialogs::pcb::fill_router_settings(form, &current);
    });
}

fn toggle_pad_entry(s: &mut State) {
    let Some(on) = s.engine.as_mut().and_then(|engine| engine.route_settings().ok()).and_then(|current| current["orthogonal_pad_entry"].as_bool()) else { return };
    if let Err(error) = session_step(s, "route.set_settings", json!({ "orthogonal_pad_entry": !on }), "Router settings") {
        let words = s.command_error_words("route.set_settings", &error);
        s.say(Kind::Refusal { near: None }, "Router settings", words);
    }
}

pub fn settings_settled(s: &mut State, command: &str, settings: Value) {
    if let Some(mode) = settings["mode"].as_str() {
        s.tools.router_mode = Mode::of_name(mode);
    }
    if route(s).is_some_and(|r| r.routing) || lent(s) {
        step(s, command, settings);
    } else if let Some(Err(error)) = s.engine.as_mut().map(|engine| engine.route_step(command, &settings)) {
        let words = s.command_error_words(command, &error);
        s.say(Kind::Refusal { near: None }, "Router settings", words);
    }
}

pub fn open_pair_dimensions(s: &mut State) {
    let Some(sizes) = s.engine.as_ref().map(|engine| engine.route_sizes().custom_diff_pair) else { return };
    let creating = Creating { command: "route.set_sizes", base: crate::dialogs::pcb::pair_dimensions_base(), layer: PcbLayerId(0), net: 0, flat: true };
    crate::dialogs::open_new(s, &crate::dialogs::pcb::PAIR_DIMENSIONS, creating);
    s.fill_form(|form| {
        crate::dialogs::pcb::fill_pair_dimensions(form, sizes.width, sizes.gap, sizes.via_gap);
    });
}

pub fn action(s: &mut State, a: Action) -> bool {
    if deferred(s, a) {
        return true;
    }
    if a == Action::RouteAutoWidth {
        if let Err(error) = session_step(s, "route.set_sizes", json!({ "choice": "auto_toggle" }), "Track and via sizes") {
            let words = s.command_error_words("route.set_sizes", &error);
            s.say(Kind::Refusal { near: None }, "Track and via sizes", words);
        }
        return true;
    }
    if matches!(a, Action::RouteWidthNext | Action::RouteWidthPrev | Action::RouteViaSizeNext | Action::RouteViaSizePrev) && s.tools.active.is_none() {
        step_selection(s, a);
        return true;
    }
    if autoroute::action(s, a) {
        return true;
    }
    let routing = route(s).is_some_and(|r| r.routing);
    let (name, args) = match a {
        Action::RouteSingleTrack | Action::RouteDiffPair => {
            start(s, a == Action::RouteDiffPair);
            return true;
        }
        Action::DragTrack45 | Action::DragTrackFree => {
            if let Some(point) = s.ui.pointer {
                drag(s, point, a == Action::DragTrackFree);
            }
            return true;
        }
        Action::BreakTrack => {
            break_track(s);
            return true;
        }
        Action::RouteSelected | Action::RouteSelectedFromEnd => {
            route_selected(s, a == Action::RouteSelectedFromEnd);
            return true;
        }
        Action::RouteCancelItem => {
            cancel_current_item(s);
            return true;
        }
        Action::RouteSettings => {
            open_settings(s);
            return true;
        }
        Action::RouteOrthogonalPadEntry => {
            toggle_pad_entry(s);
            return true;
        }
        Action::RoutePairDimensions => {
            open_pair_dimensions(s);
            return true;
        }
        Action::RoutePlaceVia if !routing => {
            if let Some(r) = route(s) {
                r.start_with_via = true;
            }
            s.run(Action::LayerToggle);
            return true;
        }
        Action::RoutePlaceBlindVia | Action::RoutePlaceMicroVia if !routing && route(s).is_some() => {
            s.run(Action::LayerToggle);
            ("route.place_via", json!({ "type": "through" }))
        }
        Action::RoutePlaceVia => ("route.place_via", json!({ "type": "through" })),
        Action::RoutePlaceBlindVia => ("route.place_via", json!({ "type": "blind" })),
        Action::RoutePlaceMicroVia => ("route.place_via", json!({ "type": "micro" })),
        Action::RouteSwitchPosture => ("route.flip_posture", json!({})),
        Action::RouteCornerNext => ("route.corner_mode", json!({ "mode": "next" })),
        Action::RouteCorner45 => ("route.corner_mode", json!({ "mode": "mitered_45" })),
        Action::RouteCorner90 => ("route.corner_mode", json!({ "mode": "mitered_90" })),
        Action::RouteCornerArc45 => ("route.corner_mode", json!({ "mode": "rounded_45" })),
        Action::RouteCornerArc90 => ("route.corner_mode", json!({ "mode": "rounded_90" })),
        Action::RouteUndoSegment => ("route.undo_segment", json!({})),
        Action::Undo if route(s).is_some_and(|r| r.dragging) => {
            cancel(s);
            return true;
        }
        Action::Undo if routing => ("route.undo_segment", json!({})),
        Action::RouteAttemptFinish if ghost::is_shown(s) => {
            ghost::take(s);
            return true;
        }
        Action::RouteAttemptFinish => ("route.attempt_finish", json!({})),
        Action::RouteContinueFromEnd => ("route.continue_from_end", json!({})),
        Action::RouteFinish => ("route.finish", json!({})),
        Action::RouteCustomSize => {
            super::size_card::open(s);
            return true;
        }
        Action::RouteSelectLayerVia | Action::RouteSelectLayerBlindVia | Action::RouteSelectLayerMicroVia => {
            super::via_card::open(s, match a {
                Action::RouteSelectLayerVia => "through",
                Action::RouteSelectLayerBlindVia => "blind",
                _ => "micro",
            });
            return true;
        }
        Action::RouteLayerPair => {
            super::pair_card::open(s);
            s.tools.sizes = None;
            return true;
        }
        Action::RouteLayerPairCycle => {
            super::pair_card::cycle(s);
            return true;
        }
        Action::RouteWidthNext => ("route.set_sizes", json!({ "choice": "track_width_next" })),
        Action::RouteWidthPrev => ("route.set_sizes", json!({ "choice": "track_width_prev" })),
        Action::RouteViaSizeNext => ("route.set_sizes", json!({ "choice": "via_size_next" })),
        Action::RouteViaSizePrev => ("route.set_sizes", json!({ "choice": "via_size_prev" })),
        Action::RouteModeShove | Action::RouteModeHug | Action::RouteModeWalkaround | Action::RouteModeHighlight | Action::RouteModeCycle => {
            let mode = match a {
                Action::RouteModeShove => Mode::Shove,
                Action::RouteModeHug => Mode::HugPush,
                Action::RouteModeWalkaround => Mode::Walkaround,
                Action::RouteModeHighlight => Mode::MarkObstacles,
                _ => s.tools.router_mode.next(),
            };
            s.tools.router_mode = mode;
            if !routing {
                return true;
            }
            ("route.set_mode", json!({ "mode": mode.name() }))
        }
        Action::LayerNext if routing => ("route.switch_layer", json!({ "direction": "next" })),
        Action::LayerPrev if routing => ("route.switch_layer", json!({ "direction": "prev" })),
        Action::LayerTop if routing => ("route.switch_layer", json!({ "layer": "F.Cu" })),
        Action::LayerBottom if routing => ("route.switch_layer", json!({ "layer": "B.Cu" })),
        Action::LayerToggle if routing => ("route.switch_layer", json!({ "direction": "toggle" })),
        _ => return false,
    };
    if route(s).is_some() {
        step(s, name, args);
    }
    true
}

pub fn corner_mode(s: &State) -> Option<String> {
    match &s.tools.active {
        Some(Active::Route(r)) if !r.corner_mode.is_empty() => Some(r.corner_mode.clone()),
        Some(Active::Route(_)) => Some("mitered_45".to_owned()),
        _ => None,
    }
}

pub fn head_end(s: &State) -> Option<V2> {
    match &s.tools.active {
        Some(Active::Route(r)) if r.routing => r.cursor.map(|(cursor, _)| cursor),
        _ => None,
    }
}

pub fn routing_now(s: &State) -> bool {
    matches!(&s.tools.active, Some(Active::Route(r)) if r.routing)
}

pub fn place_via_on(s: &mut State, via_type: &str, layer: &str) {
    step(s, "route.place_via", json!({ "type": via_type, "layer": layer }));
}

pub fn session_step(s: &mut State, name: &str, args: Value, title: &str) -> Result<(), CommandError> {
    if lent(s) && route(s).is_some() {
        wait(s, Waiting::Session(name.to_owned(), args, title.to_owned()));
        return Ok(());
    }
    run_pending_move(s);
    let engine = s.engine.as_mut().ok_or_else(|| CommandError::Refused("no board is open".to_owned()))?;
    let step = engine.route_step(name, &args)?;
    let preview = engine.route_preview().unwrap_or_default();
    if route(s).is_some_and(|r| r.routing) {
        if let Some(pcb) = s.pcb.as_mut() {
            pcb.hide(&mut s.canvases[BOARD].scene, &preview.hidden);
        }
        if let Some(r) = route(s) {
            (r.preview, r.ghost, r.sought) = (preview, Preview::default(), false);
        }
    }
    ghost::seek(s);
    refresh_hud(s);
    let shown_in_card = s.tools.pair_card && name == "route.set_layer_pair";
    if let Some(note) = step.note.filter(|_| !shown_in_card) {
        s.say(Kind::Info, title.to_owned(), note);
    }
    Ok(())
}

fn route(s: &mut State) -> Option<&mut Route> {
    match &mut s.tools.active {
        Some(Active::Route(r)) => Some(r),
        _ => None,
    }
}

fn at(s: &State, point: V2) -> Value {
    let p = editor(s).mirror(s, point);
    json!([p.x, p.y])
}

fn magnetic(s: &State) -> Value {
    json!({ "pads": s.ui.pcbnew.editing_magnetic_pads != grid::NO_EFFECT, "tracks": s.ui.pcbnew.editing_magnetic_tracks != grid::NO_EFFECT })
}

fn step(s: &mut State, name: &str, args: Value) -> bool {
    if lent(s) && route(s).is_some() {
        wait(s, Waiting::Step(name.to_owned(), args));
        return true;
    }
    if name == "route.cancel" {
        if let Some(r) = route(s) {
            r.pending = None;
        }
    } else if name != "route.move" {
        run_pending_move(s);
    }
    let magnetic = magnetic(s);
    let Some(engine) = s.engine.as_mut() else { return false };
    if matches!(name, "route.start" | "route.drag") {
        let _ = engine.route_step("route.set_magnetic", &magnetic);
    }
    let result = engine.route_step(name, &args);
    let preview = engine.route_preview().unwrap_or_default();
    let generation = engine.route_generation();
    if let Some(r) = route(s) {
        r.generation = Some(generation);
    }
    let done = shown(s, name, result, preview);
    bodies::follow(s);
    ghost::seek(s);
    done
}

fn shown(s: &mut State, name: &str, result: Result<kelvin_engine::core::RouteStep, CommandError>, preview: Preview) -> bool {
    let applied = result.as_ref().is_ok_and(|step| step.applied.is_some());
    let mut hidden = preview.hidden.clone();
    if let Some(before) = route(s).filter(|_| applied).map(|r| &r.preview) {
        hidden.extend(before.hidden.iter().copied());
    }
    if let Some(pcb) = s.pcb.as_mut() {
        pcb.hide(&mut s.canvases[BOARD].scene, &hidden);
    }
    match result {
        Ok(step) => {
            if (step.routing || routing_now(s))
                && let Some(row) = s.doc.layers.iter().find(|l| l.name == step.layer)
            {
                s.doc.active_layer = row.id;
            }
            if route(s).is_some_and(|r| r.routing) && !step.routing {
                super::close_cards(s);
            }
            if let Some(r) = route(s) {
                r.routing = step.routing;
                r.placing_via = step.placing_via;
                r.corner_mode = step.corner_mode.to_owned();
                let before = std::mem::replace(&mut r.preview, preview);
                if applied {
                    r.bridge = Some(before);
                }
            }
            highlight(s, &step.nets);
            if let Some(applied) = &step.applied {
                s.refresh_after(&applied.diff);
                if !s.rebuilding_board() {
                    board_installed(s, true);
                }
            }
            let pushes = s.engine.as_mut().is_some_and(|engine| engine.route_part_could_move());
            let blocked = step.note.map(|note| if pushes { format!("{note} Hold {} to push it aside.", crate::shell::keymap::alt_name()) } else { note }).filter(|note| {
                let moves = matches!(name, "route.move" | "route.drag");
                if !moves {
                    s.say(Kind::Info, "Routing", note.clone());
                }
                moves
            });
            if let Some(r) = route(s) {
                r.blocked = blocked;
                (r.ghost, r.sought) = (Preview::default(), false);
            }
            if !step.routing && route(s).is_some_and(|r| r.dragging) {
                s.tools.active = None;
            }
            if !step.routing && route(s).is_some_and(|r| r.looping) {
                advance(s);
            }
            refresh_hud(s);
            if applied && !step.routing && route(s).is_none_or(|r| !r.routing && r.starting.is_none()) {
                s.refill_after_route();
            }
            true
        }
        Err(error) => {
            if let Some(r) = route(s) {
                (r.preview, r.ghost, r.sought) = (preview, Preview::default(), false);
            }
            refresh_hud(s);
            let words = s.command_error_words(name, &error);
            s.say(Kind::Refusal { near: None }, "Not routed", words);
            false
        }
    }
}

fn refresh_hud(s: &mut State) {
    let Some(r) = route(s) else { return };
    let mut hud = std::mem::take(&mut r.hud);
    hud.refresh(s);
    if let Some(r) = route(s) {
        r.hud = hud;
    }
}

fn highlight(s: &mut State, nets: &[i32]) {
    let current = s.net;
    let Some(r) = route(s) else { return };
    match nets.first().copied() {
        Some(net) => {
            if !r.highlighting {
                r.prior_net = (current == Some(net)).then_some(net);
                r.highlighting = true;
            }
            if current != Some(net) || s.also_nets != nets[1..] {
                s.set_net(Some(net));
                if nets.len() > 1 {
                    s.also_nets.extend_from_slice(&nets[1..]);
                    s.emphasize();
                }
            }
        }
        None if r.highlighting => {
            r.highlighting = false;
            let prior = r.prior_net.take();
            s.set_net(prior);
        }
        None => {}
    }
}

fn begin(s: &mut State, source: Option<([f32; 2], Mods)>) {
    let Some(&(cursor, _)) = route(s).and_then(|r| r.cursor.as_ref()) else { return };
    let Some(layer) = s.doc.layer(s.doc.active_layer).map(|l| l.name.clone()) else { return };
    let copper = s.doc.active_layer.is_copper();
    let via = route(s).is_some_and(|r| std::mem::take(&mut r.start_with_via) && copper).then(|| ("route.place_via", json!({})));
    let diff_pair = route(s).is_some_and(|r| r.diff_pair);
    let mode = s.tools.router_mode.name();
    let mut args = source.map_or_else(|| json!({ "at": at(s, cursor) }), |(point, mods)| pointer_args(s, cursor, point, mods));
    args["layer"] = json!(layer);
    args["mode"] = json!(mode);
    args["diff_pair"] = json!(diff_pair);
    if start_lent(s, via.iter().cloned().chain([("route.start", args.clone())]).collect(), cursor) {
        return;
    }
    if let (Some((name, args)), Some(engine)) = (via, s.engine.as_mut())
        && let Err(error) = engine.route_step(name, &args)
    {
        shown(s, name, Err(error), Preview::default());
        return;
    }
    if step(s, "route.start", args)
        && let Some(r) = route(s)
    {
        r.start = r.routing.then_some(cursor);
    }
}

pub fn prime(s: &mut State, point: [f32; 2], mods: Mods) {
    if off_tour_pad(s, point) {
        return;
    }
    if lent(s) {
        wait(s, Waiting::Prime(point, mods));
        return;
    }
    if route(s).is_some_and(|r| r.routing || r.starting.is_some()) {
        return;
    }
    moved(s, point, mods);
    begin(s, Some((point, mods)));
}

pub fn moved(s: &mut State, point: [f32; 2], mods: Mods) -> bool {
    if s.tour_keyboard_holds(point) {
        return false;
    }
    moved_to(s, point, mods, true)
}

fn moved_to(s: &mut State, point: [f32; 2], mods: Mods, lending: bool) -> bool {
    forget_ended(s);
    let Some(cursor) = snapped(s, point, mods) else { return false };
    let Some(r) = route(s) else { return false };
    if r.routing || r.starting.is_some() {
        let args = move_args(pointer_args(s, cursor, point, mods), mods);
        if lending && s.waker.is_some() && !s.loads_wait {
            send_move(s, args);
        } else {
            step(s, "route.move", args);
            refresh_shades(s, cursor);
        }
    }
    true
}

pub fn primary(s: &mut State, d: &Drag, mods: Mods) {
    let clicks = if s.tour.is_some() { 1 } else { d.clicks };
    match d.phase {
        Phase::Down => s.tour_pointer_takes_over(),
        Phase::Move => {
            moved(s, [d.x, d.y], mods);
        }
        Phase::Up if d.cancelled() => {
            if route(s).is_some_and(|r| r.dragging) {
                cancel(s);
            }
        }
        Phase::Up if off_tour_pad(s, [d.x, d.y]) => {}
        Phase::Up if lent(s) => wait(s, Waiting::Release(*d, mods)),
        Phase::Up if fix_lent(s, [d.x, d.y], mods, clicks) => {}
        Phase::Up => {
            moved_to(s, [d.x, d.y], mods, false);
            let Some(r) = route(s) else { return };
            let Some(&(cursor, _)) = r.cursor.as_ref() else { return };
            if r.dragging {
                if r.moved {
                    step(s, "route.drag_fix", drag_fix_args(at(s, cursor), mods));
                }
            } else if !r.routing {
                begin(s, Some(([d.x, d.y], mods)));
            } else if clicks >= 2 {
                step(s, "route.finish", json!({}));
            } else {
                step(s, "route.fix", pointer_args(s, cursor, [d.x, d.y], mods));
            }
        }
    }
}

pub fn cancel(s: &mut State) {
    forget_ended(s);
    if lent(s) {
        cancel_lent(s);
        return;
    }
    if let Some(r) = route(s).filter(|r| r.looping) {
        r.queue.clear();
        r.looping = false;
        if r.routing {
            step(s, "route.cancel", json!({}));
        }
        s.tools.active = None;
        return;
    }
    if route(s).is_some_and(|r| r.routing) {
        step(s, "route.cancel", json!({}));
        if route(s).is_some_and(|r| r.dragging) {
            s.tools.active = None;
        }
    } else {
        s.tools.active = None;
    }
}

pub fn rebuilds_beside(s: &State) -> bool {
    matches!(&s.tools.active, Some(Active::Route(r)) if !r.dragging && !r.looping)
}

pub fn board_installed(s: &mut State, settled: bool) {
    let Some(r) = route(s) else { return };
    if settled {
        r.bridge = None;
    }
    let hidden: Vec<Kiid> = r.bridge.iter().flat_map(|bridge| &bridge.hidden).chain(&r.preview.hidden).copied().collect();
    if let Some(pcb) = s.pcb.as_mut() {
        pcb.hide(&mut s.canvases[BOARD].scene, &hidden);
    }
}

pub(super) mod measure;
mod overlay;
use bodies::refresh_shades;
pub(super) use bodies::reshade;
pub use bodies::{Carried, put_back};
pub use overlay::{marks, overlay, tour_rim, track_item};
