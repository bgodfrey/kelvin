// Port of KiCad 10.0.8 pcbnew/router/router_tool.cpp (ROUTER_TOOL: getStartLayer, prepareInteractive,
// finishInteractive, switchLayerOnViaPlacement, updateSizesAfterRouterEvent, handleLayerSwitch, onViaCommand,
// CustomTrackWidthDialog, onTrackViaSizeChanged, and the events of MainLoop and performRouting) and
// pcbnew/router/pns_tool_base.cpp (TOOL_BASE: Reset, updateStartItem, updateEndItem), without the event loop: each
// public method of `RouterTool` is one event of an interactive route.

use crate::core::design::RulesText;
use crate::geom::direction45::CornerMode;
use crate::geom::seg::Seg;
use crate::geom::vector2d::V2D;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::libeval::drc_rule::DrcConstraintType;
use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;
use crate::pcb::layer::{Lset, PcbLayerId, B_CU, F_CU};
use crate::pcb::track::ViaType as BoardViaType;
use crate::project::layer_pairs::{LayerPair, LayerPairSettings};
use crate::project::project_file::ProjectFile;

use super::ghost::GhostFinder;
use super::maze::Patience;
use super::part_dragger::PartDragger;
use super::pns_router::{DM_ANY, DM_FREE_ANGLE, RouterState};
use super::pns_item::{BoardItemRef, ItemId, ItemKey, ItemRef, NetHandle, ANY_T, ARC_T, MK_LOCKED, SEGMENT_T, SOLID_T, VIA_T};
use super::pns_drag_algo::DragAlgo;
use super::pns_placement_algo::Placer;
use super::pns_itemset::ItemSet;
use super::pns_link_holder::LinkHolder;
use super::pns_kicad_iface::{net_code, BoardChange, KicadIface, KicadIfaceError, Preview, SizeChoice, ToolItem};
use super::pns_layerset::PnsLayerRange;
use super::pns_router::{Router, RouterIface, RouterMode};
use super::pns_routing_settings::PnsMode;
use super::pns_segment::Segment;
use super::pns_tool_base::{pick_single_item, snap_to_item, ToolBase};
use super::pns_via::ViaType;

mod events;
mod field;
mod ghost;
mod meter;
mod optimize;
mod pair;
mod parts;
mod ribbon;

use events::{idle_layer_event, prepare_interactive, update_end_item, on_track_via_size_changed, switch_layer_on_via_placement, update_sizes_after_router_event, handle_layer_switch, blocking_item};

pub use super::ghost::GhostEffort;
pub use super::maze::Patience as RoutePatience;
pub use field::FieldProbe;
pub use meter::{RouteMeter, RouteNear, RouteNet, RouteVia};
pub use optimize::{OptimizeEffort, OptimizeOptions, OptimizeReport};

#[derive(Clone, Debug, PartialEq)]
pub struct RouteFailure {
    pub reason: String,
    pub at: V2,
    pub blocking: Option<BoardItemRef>,
}

impl RouteFailure {
    fn new(reason: impl Into<String>, at: V2) -> RouteFailure {
        RouteFailure { reason: reason.into(), at, blocking: None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerEvent {
    Next,
    Prev,
    Toggle,
    Direct(PcbLayerId),
    Via { via_type: ViaType, select_layer: Option<PcbLayerId> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToolStatus {
    pub routing: bool,
    pub corner_mode: CornerMode,
    pub active_layer: PcbLayerId,
    pub start: V2,
    pub end: V2,
    pub placing_via: bool,
}

#[derive(Clone, Copy)]
pub struct RoutePointer {
    pub grid: V2,
    pub mouse: Option<V2>,
}

impl From<V2> for RoutePointer {
    fn from(point: V2) -> Self {
        Self { grid: point, mouse: Some(point) }
    }
}

struct ToolState {
    start_item: Option<ItemId>,
    start_snap: V2,
    end_item: Option<ItemId>,
    end_snap: V2,
    pointer: RoutePointer,
    active_layer: PcbLayerId,
    original_active_layer: PcbLayerId,
    start_with_via: bool,
    layer_pairs: LayerPairSettings,
    highlight: Vec<NetHandle>,
    dragged_footprints: Vec<Kiid>,
    drag_start: V2,
    moved_parts: Option<Vec<(Kiid, V2)>>,
    dirty: bool,
    vias_at_least_board_minimum: bool,
    ghosts: GhostFinder,
    patience: Patience,
}

pub struct RouterTool {
    base: ToolBase,
    state: ToolState,
}

impl RouterTool {
    pub fn new(
        board: &Board,
        project: Option<&ProjectFile>,
        rules: Option<&RulesText>,
        use_connected_track_width: bool,
        size_choice: Option<SizeChoice>,
        layer_pairs: LayerPairSettings,
    ) -> Result<RouterTool, KicadIfaceError> {
        let base = ToolBase::new(board, project, rules, |board, rules| {
            let iface = KicadIface::new(board, rules, project, use_connected_track_width)?;
            if let Some(choice) = size_choice {
                *iface.size_choice() = choice;
            }
            Ok(iface)
        })?;
        let state = ToolState {
            start_item: None,
            start_snap: V2::default(),
            end_item: None,
            end_snap: V2::default(),
            pointer: V2::default().into(),
            active_layer: F_CU,
            original_active_layer: F_CU,
            dirty: false,
            vias_at_least_board_minimum: false,
            ghosts: GhostFinder::of(board, project),
            patience: Patience::default(),
            start_with_via: false,
            layer_pairs,
            highlight: Vec::new(),
            dragged_footprints: Vec::new(),
            drag_start: V2::default(),
            moved_parts: None,
        };
        let mut tool = RouterTool { base, state };
        tool.change_settings(|settings| {
            settings.snap_to_pads = true;
            settings.snap_to_tracks = true;
        });
        Ok(tool)
    }

    fn with<R: Send>(&mut self, f: impl for<'a> FnOnce(&'a KicadIface<'a>, &mut Router<'a>, &mut ToolState) -> R) -> R {
        let state = &mut self.state;
        self.base.with(|iface, router| f(iface, router, state))
    }

    fn iface(&self) -> &KicadIface<'_> {
        self.base.iface()
    }

    pub fn set_mode(&mut self, mode: PnsMode) {
        self.with(|_, router, _| router.settings_mut().set_mode(mode));
    }

    pub fn change_settings(&mut self, change: impl FnOnce(&mut super::pns_routing_settings::RoutingSettings)) {
        self.with(|_, router, _| change(router.settings_mut()));
    }

    pub fn settings(&mut self) -> super::pns_routing_settings::RoutingSettings {
        self.with(|_, router, _| router.settings().clone())
    }

    pub fn set_diff_pair(&mut self, diff_pair: bool) {
        let mode = if diff_pair { RouterMode::RouteDiffPair } else { RouterMode::RouteSingle };
        self.with(|_, router, _| router.set_mode(mode));
    }

    pub fn highlight(&self) -> Vec<i32> {
        self.state.highlight.iter().map(|net| net_code(*net)).collect()
    }

    pub fn size_choice(&self) -> SizeChoice {
        self.iface().size_choice().clone()
    }

    pub fn set_track_width(&mut self, width: i32) {
        self.with(|_, router, _| {
            let mut sizes = router.sizes().clone();
            (sizes.track_width, sizes.track_width_is_explicit) = (width, true);
            router.update_sizes(&sizes);
        });
    }

    pub fn layer_pairs(&self) -> LayerPairSettings {
        self.state.layer_pairs.clone()
    }

    pub fn set_layer_pairs(&mut self, pairs: &[crate::project::layer_pairs::LayerPairInfo]) {
        self.state.layer_pairs.set_layer_pairs(pairs);
    }

    pub fn set_layer_pair(&mut self, pair: LayerPair) {
        self.state.layer_pairs.set_current_layer_pair(pair);
    }

    pub fn preview(&self) -> Preview {
        self.iface().preview()
    }

    pub fn routing_in_progress(&mut self) -> bool {
        self.with(|_, router, _| router.routing_in_progress())
    }

    pub fn status(&mut self) -> ToolStatus {
        self.with(|_, router, state| {
            let routing = router.routing_in_progress();
            let (start, end) = match router.placer() {
                Some(placer) if routing => (placer.current_start(), placer.current_end()),
                _ => (state.start_snap, state.end_snap),
            };
            ToolStatus { routing, corner_mode: router.settings().get_corner_mode(), active_layer: state.active_layer, start, end, placing_via: router.is_placing_via() }
        })
    }

    pub fn take_changes(&self) -> Vec<BoardChange> {
        self.iface().take_commits().into_iter().flatten().collect()
    }

    #[cfg(test)]
    pub fn world_digest(&mut self) -> u64 {
        self.with(|_, router, _| router.get_world().digest(super::pns_node::World::ROOT))
    }

    pub fn discard_commits(&mut self) -> bool {
        let changes = self.take_changes();
        let mut added = Vec::new();
        for change in &changes {
            match change {
                BoardChange::Add { item, .. } => added.push(match item {
                    crate::pcb::track::BoardTrack::Track(track) => track.uuid,
                    crate::pcb::track::BoardTrack::Via(via) => via.uuid,
                }),
                _ => return false,
            }
        }
        self.with(|_, router, _| {
            let world = router.get_world_mut();
            for uuid in added {
                for id in world.find_items_by_uuid(super::pns_node::World::ROOT, uuid) {
                    world.remove(super::pns_node::World::ROOT, id);
                }
            }
        });
        true
    }

    pub fn committed(&mut self, changes: &[BoardChange]) -> bool {
        self.iface().committed(changes)
    }

    pub fn idle(&mut self) -> bool {
        !self.routing_in_progress() && !self.iface().has_commits() && !self.state.dirty
    }

    pub fn dirty(&self) -> bool {
        self.state.dirty
    }

    pub(crate) fn retire_when_idle(&mut self) {
        self.state.dirty = true;
    }

    pub fn use_command_settings(&mut self) {
        self.change_settings(|current| *current = RouterTool::command_settings());
    }

    pub fn route_sizes(&mut self) -> (i32, i32, i32) {
        self.with(|_, router, _| {
            let sizes = router.sizes();
            (sizes.track_width, sizes.via_diameter, sizes.via_drill)
        })
    }

    pub(crate) fn copper_depth(&self, layer: PcbLayerId) -> i32 {
        let iface = self.iface();
        iface.stackup_height(iface.get_pns_layer_from_board_layer(F_CU.0), iface.get_pns_layer_from_board_layer(layer.0))
    }

    pub fn board_min_track_width(&mut self) -> i32 {
        self.with(|_, router, _| router.sizes().board_min_track_width)
    }

    pub fn width_rule_min(&mut self, at: V2, net: NetHandle, layer: PcbLayerId) -> Option<i32> {
        self.with(|iface, _, _| iface.width_rule_min(net, at, iface.get_pns_layer_from_board_layer(layer.0)))
    }

    pub fn via_free(&mut self, at: V2, net: NetHandle, diameter: i32, drill: i32) -> bool {
        self.hole_free(at, net, [F_CU, B_CU], diameter, drill)
    }

    pub fn hole_free(&mut self, at: V2, net: NetHandle, ends: [PcbLayerId; 2], diameter: i32, drill: i32) -> bool {
        self.with(|iface, router, _| {
            let [first, last] = ends.map(|end| iface.get_pns_layer_from_board_layer(end.0));
            let kind = if ends == [F_CU, B_CU] { ViaType::Through } else { ViaType::Blind };
            let via = super::pns_via::Via::new(at, PnsLayerRange::new(first, last), diameter, drill, net, kind);
            router.get_world().check_colliding(super::pns_node::World::ROOT, ItemRef::from(&via), ANY_T).is_none()
        })
    }

    #[cfg(test)]
    pub(crate) fn rules_include_track(&self, uuid: Kiid) -> bool {
        self.iface().rules().appended_track(uuid).is_some()
    }

    #[cfg(test)]
    pub(crate) fn clearance_between(&mut self, a: Kiid, b: Kiid) -> Option<i32> {
        self.with(|_, router, _| {
            let world = router.get_world();
            let item = |uuid: Kiid| world.find_items_by_uuid(super::pns_node::World::ROOT, uuid).into_iter().next().map(|id| world.item(id));
            let (Some(a), Some(b)) = (item(a), item(b)) else { return None };
            Some(world.get_clearance(a, b, false))
        })
    }

    pub fn segment_free(&mut self, from: V2, to: V2, layer: PcbLayerId, net: NetHandle, width: i32) -> bool {
        self.with(|iface, router, _| {
            let mut segment = Segment::new(Seg::new(from, to), net);
            segment.set_width(width);
            segment.base.set_layer(iface.get_pns_layer_from_board_layer(layer.0));
            router.get_world().check_colliding(super::pns_node::World::ROOT, ItemRef::from(&segment), ANY_T).is_none()
        })
    }

    pub fn start_obstacle(&mut self, at: V2, net: NetHandle) -> Option<BoardItemRef> {
        self.with(|iface, router, state| {
            let top_layer = iface.get_pns_layer_from_board_layer(state.active_layer.0);
            let start = pick_single_item(router, at, net, -1, top_layer, false, &[]);
            let snapped = snap_to_item(router, start, at);
            let world = router.get_world();
            let layer = start.map(|id| world.item(id).layers()).filter(|layers| !layers.overlaps_layer(top_layer)).map_or(top_layer, |layers| layers.start());
            let mut probe = Segment::new(Seg::new(snapped, snapped), start.map_or(net, |id| world.item(id).net()));
            probe.set_width(router.sizes().board_min_track_width);
            probe.base.layers = PnsLayerRange::new(layer, layer);
            match world.check_colliding(super::pns_node::World::ROOT, ItemRef::from(&probe), ANY_T)?.item {
                ItemKey::Stored(id) => world.item(id).parent(),
                _ => None,
            }
        })
    }

    pub fn hole_to_hole_min(&mut self) -> i32 {
        self.with(|iface, _, _| iface.hole_to_hole_min())
    }

    pub fn max_clearance(&mut self) -> i32 {
        self.with(|_, router, _| router.get_world().max_clearance(super::pns_node::World::ROOT))
    }

    pub fn min_clearance(&mut self) -> i32 {
        self.with(|iface, _, _| iface.min_clearance())
    }

    pub fn reset_sizes(&mut self) {
        self.with(|_, router, _| router.update_sizes(&super::pns_sizes_settings::SizesSettings::default()));
    }

    pub fn keep_vias_at_board_minimum(&mut self, keep: bool) {
        self.with(|_, _, state| state.vias_at_least_board_minimum = keep);
    }

    pub fn reset_session(&mut self, size_choice: SizeChoice, layer_pairs: LayerPairSettings, settings: super::pns_routing_settings::RoutingSettings) {
        self.reset_sizes();
        self.with(|_, _, state| state.vias_at_least_board_minimum = false);
        *self.iface().size_choice() = size_choice;
        self.state.layer_pairs = layer_pairs;
        self.change_settings(|current| *current = settings);
        self.set_diff_pair(false);
    }

    pub fn command_settings() -> super::pns_routing_settings::RoutingSettings {
        let mut settings = super::pns_routing_settings::RoutingSettings::default();
        settings.snap_to_pads = true;
        settings.snap_to_tracks = true;
        settings
    }

    pub fn set_active_layer(&mut self, layer: PcbLayerId) {
        self.with(|_, _, state| state.active_layer = layer);
    }

    pub fn start(&mut self, pointer: impl Into<RoutePointer>, net: NetHandle) -> Result<(), RouteFailure> {
        let pointer = pointer.into();
        self.with(|iface, router, state| {
            state.pointer = pointer;
            let at = pointer.mouse.unwrap_or(pointer.grid);
            let top_layer = iface.get_pns_layer_from_board_layer(state.active_layer.0);
            state.start_item = pointer.mouse.and_then(|mouse| pick_single_item(router, mouse, net, -1, top_layer, false, &[]));
            state.start_snap = if state.start_item.is_some() { snap_to_item(router, state.start_item, at) } else { pointer.grid };
            let start_with_via = std::mem::take(&mut state.start_with_via);
            prepare_interactive(iface, router, state, at)?;

            let via_target_layer = iface.get_pns_layer_from_board_layer(state.original_active_layer.0);
            let start_reaches_via_target =
                state.start_item.is_some_and(|id| router.get_world().item(id).layers().overlaps_layer(via_target_layer));
            if start_with_via && !start_reaches_via_target {
                handle_layer_switch(iface, router, state, LayerEvent::Via { via_type: ViaType::Through, select_layer: None }, true)?;
            }
            Ok(())
        })
    }

    pub fn start_drag(&mut self, at: V2, items: &[Kiid], free_angle: bool, warp_cursor: bool, together: bool) -> Result<(), RouteFailure> {
        self.with(|iface, router, state| {
            let board = iface.board();
            let Some(first) = items.first() else {
                return Err(RouteFailure::new("Nothing to drag.", at));
            };
            let footprints: Vec<&Footprint> = items.iter().filter_map(|uuid| board.footprints.iter().find(|f| f.uuid == *uuid).map(|f| &**f)).collect();
            let first_is_footprint = footprints.first().is_some_and(|footprint| footprint.uuid == *first);
            if !first_is_footprint && !iface.knows_track(*first) {
                return Err(RouteFailure::new("Only tracks, vias and footprints can be dragged.", at));
            }
            state.dirty = true;
            state.original_active_layer = state.active_layer;
            router.follow_a_hand();
            for id in router.get_world().find_items_by_uuid(super::pns_node::World::ROOT, *first) {
                router.get_world_mut().base_mut(id).unmark(MK_LOCKED);
            }
            let mut to_drag = ItemSet::new();
            if !first_is_footprint {
                for uuid in items {
                    for id in router.get_world().find_items_by_uuid(super::pns_node::World::ROOT, *uuid) {
                        if router.get_world().item(id).of_kind(SEGMENT_T | VIA_T | ARC_T) {
                            to_drag.add(id);
                        }
                    }
                }
            } else {
                if footprints.len() != items.len() {
                    return Err(RouteFailure::new("Footprints can be dragged only with other footprints.", at));
                }
                for footprint in &footprints {
                    for uuid in parts::copper_of(footprint) {
                        for id in router.get_world().find_items_by_uuid(super::pns_node::World::ROOT, uuid) {
                            to_drag.add(id);
                        }
                    }
                }
            }
            if to_drag.empty() {
                return Err(RouteFailure::new("Nothing to drag.", at));
            }

            let layer = iface.get_pns_layer_from_board_layer(state.active_layer.0);
            let closest = to_drag
                .items
                .iter()
                .filter_map(|entry| {
                    let item = entry.get(router.get_world());
                    item.shape(layer).map(|shape| (shape.squared_distance(at, false), entry.stored()))
                })
                .min_by_key(|(distance, _)| *distance)
                .and_then(|(_, id)| id);
            let mut start = at;
            state.start_item = closest;
            match footprints.as_slice() {
                [footprint] if first_is_footprint => {
                    if warp_cursor {
                        start = footprint.pos;
                    }
                }
                _ if closest.is_some() => start = snap_to_item(router, closest, at),
                _ => {}
            }

            state.pointer = at.into();
            let mode = if free_angle { DM_ANY | DM_FREE_ANGLE } else { DM_ANY };
            let tidy = first_is_footprint && router.settings().mode() != PnsMode::MarkObstacles;
            let started = if tidy {
                let bodies = parts::bodies(router.get_world(), footprints.iter().copied());
                let dragged = bodies.len();
                router.start_dragging_parts(start, PartDragger::new(super::pns_node::World::ROOT, bodies, dragged))
            } else {
                together && router.start_dragging_bundle(start, &to_drag) || router.start_dragging_set(start, to_drag, mode)
            };
            state.moved_parts = tidy.then(Vec::new);
            if !started {
                state.start_item = None;
                return Err(RouteFailure::new(router.failure_reason(), start));
            }
            state.dragged_footprints = if first_is_footprint { footprints.iter().map(|footprint| footprint.uuid).collect() } else { Vec::new() };
            state.drag_start = start;
            let bundled = matches!(router.get_dragger(), Some(DragAlgo::Bundle(_))).then(|| router.get_current_nets());
            state.highlight = bundled.unwrap_or_else(|| closest.map(|id| router.get_world().item(id).net()).filter(|net| !net.is_null()).into_iter().collect());
            router.move_to(start, None);
            Ok(())
        })
    }

    pub fn fix_drag(&mut self, at: V2, force_commit: bool) -> bool {
        let fixed = self.with(|iface, router, state| {
            if !router.routing_in_progress() {
                return false;
            }
            state.pointer = at.into();
            update_end_item(iface, router, state);
            router.settle(&RoutePatience::default());
            router.fix_route(state.end_snap, state.end_item, false, force_commit)
        });
        self.commit_and_finish();
        fixed
    }

    pub fn break_track(&mut self, at: V2, item: Kiid) -> Result<bool, RouteFailure> {
        self.with(|iface, router, state| {
            let found = router
                .get_world()
                .find_items_by_uuid(super::pns_node::World::ROOT, item)
                .into_iter()
                .find(|id| router.get_world().item(*id).of_kind(SEGMENT_T | ARC_T));
            let Some(id) = found else { return Err(RouteFailure::new("Nothing to break.", at)) };
            state.start_item = Some(id);
            state.start_snap = snap_to_item(router, Some(id), at);
            router.break_segment_or_arc(id, state.start_snap);
            state.start_item = None;
            Ok(iface.has_commits())
        })
    }

    pub fn move_to(&mut self, to: impl Into<RoutePointer>) {
        self.move_head(to.into(), false);
    }

    pub(crate) fn move_head(&mut self, to: RoutePointer, quick: bool) {
        self.with(|iface, router, state| {
            if !router.routing_in_progress() {
                return;
            }
            state.pointer = to;
            update_end_item(iface, router, state);
            if quick {
                router.move_pointer(state.end_snap, state.end_item);
            } else {
                router.move_to(state.end_snap, state.end_item);
            }
            state.moved_parts = router.part_dragger_mut().map(|dragger| dragger.offsets());
        });
    }

    pub fn fix(&mut self, at: impl Into<RoutePointer>) -> bool {
        let pointer = at.into();
        let finished = self.with(|iface, router, state| {
            if !router.routing_in_progress() {
                return false;
            }
            state.pointer = pointer;
            update_end_item(iface, router, state);
            let need_layer_switch = router.is_placing_via();
            if router.fix_route(state.end_snap, state.end_item, false, false) {
                return true;
            }
            if need_layer_switch {
                switch_layer_on_via_placement(iface, router, state);
            } else {
                update_sizes_after_router_event(iface, router, router.get_current_layer(), state.end_snap);
            }
            state.active_layer = PcbLayerId(iface.get_board_layer_from_pns_layer(router.get_current_layer()));
            update_end_item(iface, router, state);
            router.move_to(state.end_snap, state.end_item);
            state.start_item = None;
            false
        });
        if finished {
            self.commit_and_finish();
        }
        finished
    }

    pub fn finish(&mut self) {
        self.with(|_, router, state| {
            if router.routing_in_progress() {
                router.fix_route(state.end_snap, state.end_item, true, false);
            }
        });
        self.commit_and_finish();
    }

    pub fn cancel(&mut self) {
        self.commit_and_finish();
    }

    pub fn attempt_finish(&mut self) -> Result<bool, RouteFailure> {
        let finished = self.with(|_, router, _| {
            if !router.routing_in_progress() {
                return Ok(false);
            }
            if router.finish() {
                return Ok(true);
            }
            let end = router.placer().map_or(V2::default(), |placer| placer.current_end());
            Err(RouteFailure::new(router.failure_reason(), end))
        })?;
        if finished {
            self.commit_and_finish();
        }
        Ok(finished)
    }

    pub fn continue_from_end(&mut self) -> Result<(), RouteFailure> {
        self.with(|iface, router, state| {
            if !router.routing_in_progress() {
                return Ok(());
            }
            match router.continue_from_end() {
                Some(start_item) => {
                    state.start_item = Some(start_item);
                    state.active_layer = PcbLayerId(iface.get_board_layer_from_pns_layer(router.get_current_layer()));
                    state.start_snap = router.placer().map_or(state.start_snap, |placer| placer.current_start());
                    update_end_item(iface, router, state);
                    Ok(())
                }
                None => Err(RouteFailure::new(router.failure_reason(), state.end_snap)),
            }
        })
    }

    fn commit_and_finish(&mut self) {
        self.with(|_, router, state| {
            router.commit_routing();
            router.stop_routing();
            state.start_item = None;
            state.end_item = None;
            state.highlight.clear();
            state.dragged_footprints.clear();
            state.moved_parts = None;
            state.active_layer = state.original_active_layer;
        });
    }

    pub fn footprint_drag(&self) -> Option<(&[Kiid], V2)> {
        let state = &self.state;
        let first = state.dragged_footprints.first()?;
        let offset = match &state.moved_parts {
            Some(moved) => moved.iter().find(|(uuid, _)| uuid == first).map_or(V2::ZERO, |(_, offset)| *offset),
            None => state.end_snap - state.drag_start,
        };
        Some((state.dragged_footprints.as_slice(), offset))
    }

    pub fn undo_segment(&mut self) -> Option<V2> {
        self.with(|iface, router, state| {
            if !router.routing_in_progress() {
                return None;
            }
            let last = router.undo_last_segment();
            if let Some(last) = last {
                state.pointer = last.into();
            }
            update_end_item(iface, router, state);
            router.move_to(state.end_snap, state.end_item);
            last
        })
    }

    pub fn flip_posture(&mut self) {
        self.with(|iface, router, state| {
            if !router.routing_in_progress() {
                return;
            }
            router.flip_posture();
            update_end_item(iface, router, state);
            router.move_to(state.end_snap, state.end_item);
        });
    }

    pub fn set_corner_mode(&mut self, mode: Option<CornerMode>) {
        self.with(|iface, router, state| {
            let next = match mode {
                Some(mode) => mode,
                None => match router.settings().get_corner_mode() {
                    CornerMode::Mitered45 => CornerMode::Rounded45,
                    CornerMode::Rounded45 => CornerMode::Mitered90,
                    CornerMode::Mitered90 => CornerMode::Rounded90,
                    CornerMode::Rounded90 => CornerMode::Mitered45,
                },
            };
            router.settings_mut().set_corner_mode(next);
            if router.routing_in_progress() {
                update_end_item(iface, router, state);
                router.move_to(state.end_snap, state.end_item);
            }
        });
    }

    pub fn layer_event(&mut self, event: LayerEvent) -> Result<(), RouteFailure> {
        self.with(|iface, router, state| {
            if !router.routing_in_progress() {
                idle_layer_event(iface, state, event);
                return Ok(());
            }
            match event {
                LayerEvent::Via { .. } if router.is_placing_via() => {
                    router.toggle_via_placement();
                    state.active_layer = PcbLayerId(iface.get_board_layer_from_pns_layer(router.get_current_layer()));
                    update_end_item(iface, router, state);
                    router.move_to(state.end_snap, state.end_item);
                    Ok(())
                }
                LayerEvent::Via { .. } => handle_layer_switch(iface, router, state, event, true),
                _ => handle_layer_switch(iface, router, state, event, false),
            }
        })
    }

    pub fn change_sizes(&mut self, change: impl FnOnce(&mut SizeChoice)) {
        self.with(|iface, router, state| {
            change(&mut iface.size_choice());
            on_track_via_size_changed(iface, router, state);
        });
    }

    pub fn step_sizes(&mut self, via: bool, forward: bool) -> String {
        self.with(|iface, router, state| {
            let routing_track = router.get_state() == RouterState::RouteTrack;
            if via {
                iface.size_choice().step_via_size(forward);
            } else if router.mode() == RouterMode::RouteDiffPair {
                iface.size_choice().step_diff_pair(forward);
            } else {
                iface.size_choice().step_track_width(forward, routing_track);
            }
            on_track_via_size_changed(iface, router, state);
            iface.size_choice().describe()
        })
    }

    pub fn pair_head_fixable(&mut self) -> bool {
        self.with(|_, router, _| matches!(router.placer(), Some(Placer::DiffPair(placer)) if placer.head_fixable()))
    }

    pub fn pair_fixed_end(&mut self) -> Option<(V2, V2)> {
        self.with(|_, router, _| match router.placer() {
            Some(Placer::DiffPair(placer)) => placer.fixed_end(),
            _ => None,
        })
    }

    pub fn head_failure(&mut self) -> Option<RouteFailure> {
        self.with(|_, router, state| {
            let trace = router.placer_mut()?.traces();
            let world = router.get_world();
            let line = (trace.size() > 0).then(|| trace.get(world, 0).as_line().cloned()).flatten();
            let trace_end = line.as_ref().filter(|l| l.line.point_count() > 0).map_or(state.start_snap, |l| l.line.clast_point());
            if trace_end == state.end_snap {
                return None;
            }
            let blocking = line.as_ref().and_then(|l| blocking_item(router, l.blocking_obstacle, trace_end, state.end_snap, l.width));
            let reason = match router.failure_reason() {
                "" => "the route does not reach its end point",
                reason => reason,
            };
            Some(RouteFailure { reason: reason.to_string(), at: trace_end, blocking })
        })
    }

    pub fn route_to(&mut self, to: V2) -> Result<(), RouteFailure> {
        self.move_to(to);
        if let Some(failure) = self.head_failure() {
            self.abort();
            return Err(failure);
        }
        if !self.fix(to) {
            let at = self.with(|_, router, _| router.placer().map(|placer| placer.current_start()).unwrap_or(to));
            self.abort();
            return Err(RouteFailure::new("the route ends on no item of its net, or collides with a pad", at));
        }
        Ok(())
    }

    pub fn abort(&mut self) {
        self.with(|_, router, state| {
            router.stop_routing();
            state.start_item = None;
            state.end_item = None;
            state.highlight.clear();
            state.active_layer = state.original_active_layer;
        });
    }
}
