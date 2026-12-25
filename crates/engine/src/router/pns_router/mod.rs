// Port of KiCad 10.0.8 pcbnew/router/pns_router.h and pns_router.cpp.

use std::collections::BTreeSet;

use crate::geom::box2::Box2I;
use crate::geom::direction45::CornerMode;
use crate::geom::seg::Seg;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::V2;
use crate::settings::layer_ids::EDGE_CUTS;

use super::pns_algo_base::AlgoCtx;
use super::pns_component_dragger::ComponentDragger;
use super::pns_diff_pair::DpPrimitivePair;
use super::pns_diff_pair_placer::DiffPairPlacer;
use super::pns_dp_meander_placer::DpMeanderPlacer;
use super::pns_drag_algo::DragAlgo;
use super::pns_dragger::Dragger;
use super::pns_item::{
    BoardItemKind, Item, ItemId, ItemKey, ItemRef, ItemView, NetHandle, ANY_T, ARC_T, MK_HEAD,
    MK_VIOLATION, SEGMENT_T, SOLID_T, VIA_T,
};
use super::pns_itemset::ItemSet;
use super::pns_layerset::PnsLayerRange;
use super::pns_line::Line;
use super::pns_line_placer::LinePlacer;
use super::pns_logger::{EventType, Logger};
use super::pns_meander_placer::MeanderPlacer;
use super::pns_meander_skew_placer::MeanderSkewPlacer;
use super::pns_multi_dragger::MultiDragger;
use super::pns_node::{CollisionSearchOptions, NodeId, RuleResolver, World};
use super::pns_placement_algo::Placer;
use super::pns_routing_settings::RoutingSettings;
use super::pns_segment::Segment;
use super::pns_sizes_settings::SizesSettings;
use super::pns_topology::Topology;

#[macro_use]
mod hand;
mod router_iface;

pub use router_iface::RouterIface;

pub(crate) const PNS_HEAD_TRACE: i32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouterMode {
    RouteSingle = 1,
    RouteDiffPair,
    TuneSingle,
    TuneDiffPair,
    TuneDiffPairSkew,
}

pub const DM_CORNER: i32 = 0x1;
pub const DM_SEGMENT: i32 = 0x2;
pub const DM_VIA: i32 = 0x4;
pub const DM_FREE_ANGLE: i32 = 0x8;
pub const DM_ARC: i32 = 0x10;
pub const DM_ANY: i32 = 0x17;
pub const DM_COMPONENT: i32 = 0x20;

pub fn commit_routing(world: &mut World<'_>, node: NodeId) {
    let (removed, mut added) = world.get_updated_items(node);
    let mut changed = Vec::new();
    let iface = world.iface().expect("router needs an interface");

    for item in removed {
        let mut is_changed = false;
        let parent = world.item(item).parent();

        if parent.is_some() {
            if let Some(pos) = added.iter().position(|a| world.item(*a).parent().is_some() && world.item(*a).parent() == parent) {
                changed.push(added.remove(pos));
                is_changed = true;
            }
        }

        if !is_changed && !world.item(item).is_virtual() {
            iface.remove_item(world.item(item));
        }
    }

    let mut parents = Vec::new();
    for item in &added {
        if !world.item(*item).is_virtual() {
            if let Some(parent) = iface.add_item(world.item(*item)) {
                parents.push((*item, parent));
            }
        }
    }

    for item in &changed {
        if !world.item(*item).is_virtual() {
            iface.update_item(world.item(*item));
        }
    }

    iface.commit();
    for (item, parent) in parents {
        world.base_mut(item).set_parent(Some(parent));
    }
    world.commit(World::ROOT, node);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouterState {
    Idle,
    DragSegment,
    DragComponent,
    RouteTrack,
}

pub struct Router<'r> {
    visible_view_area: Box2I,
    state: RouterState,
    world: World<'r>,
    placer: Option<Placer>,
    dragger: Option<DragAlgo>,
    leader_segments: Vec<ItemId>,
    iface: &'r dyn RouterIface,
    settings: RoutingSettings,
    sizes: SizesSettings,
    mode: RouterMode,
    logger: Option<Logger>,
    failure_reason: String,
    in_hand: bool,
    drag_waits: Option<V2>,
    drag_from: Option<(V2, ItemSet, i32)>,
}

impl<'r> Router<'r> {
    pub fn new(iface: &'r dyn RouterIface) -> Router<'r> {
        let mut visible_view_area = Box2I::default();
        visible_view_area.set_maximum();

        Router {
            visible_view_area,
            state: RouterState::Idle,
            world: Router::new_world(iface),
            placer: None,
            dragger: None,
            leader_segments: Vec::new(),
            iface,
            settings: RoutingSettings::default(),
            sizes: SizesSettings::default(),
            mode: RouterMode::RouteSingle,
            logger: None,
            failure_reason: String::new(),
            in_hand: false,
            drag_waits: None,
            drag_from: None,
        }
    }

    fn new_world(iface: &'r dyn RouterIface) -> World<'r> {
        let mut world = World::new();
        world.set_iface(iface);

        if let Some(resolver) = iface.get_rule_resolver() {
            world.set_rule_resolver(resolver);
        }

        world
    }

    pub fn enable_router_dump(&mut self) {
        self.logger = Some(Logger::new());
    }

    pub fn set_mode(&mut self, mode: RouterMode) {
        self.mode = mode;
    }

    pub fn mode(&self) -> RouterMode {
        self.mode
    }

    pub fn get_state(&self) -> RouterState {
        self.state
    }

    pub fn get_dragger(&self) -> Option<&DragAlgo> {
        self.dragger.as_ref()
    }

    pub fn sync_world(&mut self) {
        super::pns_counters::bump(super::pns_counters::Counter::WorldBuilds);
        self.clear_world();

        let mut world = Router::new_world(self.iface);
        self.iface.sync_world(&mut world, World::ROOT);
        world.fixup_virtual_vias(World::ROOT);
        self.world = world;
    }

    pub fn clear_world(&mut self) {
        self.world.kill_children(World::ROOT);
        self.world = World::new();
        self.placer = None;
    }

    pub fn routing_in_progress(&self) -> bool {
        self.state != RouterState::Idle
    }

    pub fn query_hover_items(&self, p: V2, slop_radius: i32) -> ItemSet {
        let node = match &self.placer {
            Some(placer) => placer.current_node(false),
            None => Some(World::ROOT),
        };

        let Some(node) = node else {
            return ItemSet::new();
        };

        if slop_radius <= 0 {
            return self.world.hit_test(node, p);
        }

        let mut obs = BTreeSet::new();
        let mut test = Segment::new(Seg::new(p, p), NetHandle::NULL);
        test.set_width(1);
        test.base.layers = PnsLayerRange::all();

        let opts =
            CollisionSearchOptions { different_nets_only: false, override_clearance: slop_radius, ..Default::default() };

        self.world.query_colliding(node, ItemRef::from(&test), &mut obs, &opts);

        let mut ret = ItemSet::new();

        for obstacle in obs {
            if let ItemKey::Stored(id) = obstacle.item {
                ret.add(id);
            }
        }

        ret
    }

    pub fn start_dragging(&mut self, p: V2, item: ItemId, drag_mode: i32) -> bool {
        self.start_dragging_set(p, ItemSet::from_stored(item), drag_mode)
    }

    pub fn start_dragging_set(&mut self, p: V2, start_items: ItemSet, drag_mode: i32) -> bool {
        self.leader_segments.clear();
        self.failure_reason.clear();
        if start_items.empty() {
            return false;
        }
        self.drag_from = self.in_hand.then(|| (p, start_items.clone(), drag_mode));

        if let Some(resolver) = self.iface.get_rule_resolver() {
            resolver.clear_caches();
        }
        let vias = start_items.count(&self.world, VIA_T);
        let via_group = drag_mode != 0 && start_items.size() > 1 && vias > 0;
        if via_group && (vias != start_items.size() || drag_mode & DM_FREE_ANGLE != 0) {
            self.failure_reason = "Select only vias and use a constrained drag to move them together.".into();
            return false;
        }
        let (state, mut dragger) = if start_items.count(&self.world, SOLID_T) == start_items.size() {
            (RouterState::DragComponent, DragAlgo::Component(ComponentDragger::new(World::ROOT)))
        } else if (via_group && !MultiDragger::vias_walk(&self.world, &start_items, self.settings.mode())) || start_items.count(&self.world, SEGMENT_T | ARC_T) > 1 {
            (RouterState::DragSegment, DragAlgo::Multi(MultiDragger::new(World::ROOT)))
        } else {
            (RouterState::DragSegment, DragAlgo::Dragger(Dragger::new(World::ROOT)))
        };
        self.state = state;
        dragger.set_mode(drag_mode);
        dragger.set_world(World::ROOT);

        if let Some(logger) = &mut self.logger {
            logger.clear();
            if start_items.size() == 1 {
                logger.log(EventType::StartDrag, p, Some(start_items.get(&self.world, 0)), None, 0);
            } else {
                let items: Vec<Option<ItemRef<'_>>> = start_items.items.iter().map(|e| Some(e.get(&self.world))).collect();
                logger.log_m(EventType::StartMultidrag, p, &items, None, 0);
            }
        }

        if dragger.start(&mut algo_ctx!(self), p, &start_items) {
            self.dragger = Some(dragger);
            true
        } else {
            if via_group {
                self.failure_reason = "The selected vias and their attached tracks cannot all move together.".into();
            }
            self.dragger = None;
            self.state = RouterState::Idle;
            false
        }
    }

    fn is_starting_point_routable(&mut self, where_: V2, start_item: Option<ItemId>, layer: i32) -> bool {
        if self.settings.allow_drc_violations() {
            return true;
        }

        if self.mode == RouterMode::RouteDiffPair && self.sizes.diff_pair_gap < self.sizes.min_clearance {
            self.set_failure_reason("Diff pair gap is less than board minimum clearance.");
            return false;
        }

        let candidates = self.query_hover_items(where_, 0);
        let mut failure_reason = String::new();

        for entry in &candidates.items {
            let item = entry.get(&self.world);

            if item.board_item().is_some_and(|b| b.layer == EDGE_CUTS) {
                continue;
            }

            if !item.layers().overlaps_layer(layer) {
                continue;
            }

            if item.is_routable() {
                failure_reason.clear();
                break;
            }

            let Some(parent) = item.board_item() else { continue };

            match parent.kind {
                BoardItemKind::Pad { npth: true } => {
                    failure_reason = "Cannot start routing from a non-plated hole.".to_string();
                }
                BoardItemKind::Zone { keepout: true } => {
                    let zone_name = self.iface.get_zone_name(&parent);

                    failure_reason = if zone_name.is_empty() {
                        "Rule area disallows tracks.".to_string()
                    } else {
                        format!("Rule area '{zone_name}' disallows tracks.")
                    };
                }
                BoardItemKind::Text => {
                    failure_reason = "Cannot start routing from a text item.".to_string();
                }
                _ => {}
            }
        }

        if !failure_reason.is_empty() {
            self.failure_reason = failure_reason;
            return false;
        }

        match self.mode {
            RouterMode::RouteSingle => {
                let mut dummy_start_seg = ShapeLineChain::new();
                let mut dummy_start_line = Line::default();

                dummy_start_seg.append(where_, false);
                dummy_start_seg.append(where_, true);

                dummy_start_line.set_shape(dummy_start_seg);
                dummy_start_line.base.set_layer(layer);
                dummy_start_line.base.net = start_item.map_or(NetHandle::NULL, |id| self.world.item(id).net());
                dummy_start_line.set_width(self.sizes.track_width);

                if self.world.check_colliding(World::ROOT, ItemRef::from(&dummy_start_line), ANY_T).is_some() {
                    dummy_start_line.set_width(self.sizes.board_min_track_width);

                    if self.world.check_colliding(World::ROOT, ItemRef::from(&dummy_start_line), ANY_T).is_some() {
                        let mut dummy_start_set = ItemSet::new();
                        dummy_start_set.add_line(&dummy_start_line);
                        let mut highlighted_items = Vec::new();

                        self.mark_violations(World::ROOT, &dummy_start_set, &mut highlighted_items);

                        for item in highlighted_items {
                            self.iface.hide_item(self.world.item(item));
                        }

                        self.set_failure_reason("The routing start point violates DRC.");
                        return false;
                    }
                }
            }
            RouterMode::RouteDiffPair => {
                if start_item.is_none() {
                    self.set_failure_reason("Cannot start a differential pair in the middle of nowhere.");
                    return false;
                }

                let mut dp_pair = DpPrimitivePair::default();
                let mut error_msg = String::new();

                let start_ref = start_item.map(|id| self.world.item(id));
                if !DiffPairPlacer::find_dp_primitive_pair(&self.world, World::ROOT, where_, start_ref, &mut dp_pair, Some(&mut error_msg))
                {
                    self.set_failure_reason(&error_msg);
                    return false;
                }

                let mut dummy_start_seg_a = ShapeLineChain::new();
                let mut dummy_start_seg_b = ShapeLineChain::new();
                let mut dummy_start_line_a = Line::default();
                let mut dummy_start_line_b = Line::default();

                dummy_start_seg_a.append(dp_pair.anchor_n(), false);
                dummy_start_seg_a.append(dp_pair.anchor_n(), true);

                dummy_start_seg_b.append(dp_pair.anchor_p(), false);
                dummy_start_seg_b.append(dp_pair.anchor_p(), true);

                dummy_start_line_a.set_shape(dummy_start_seg_a);
                dummy_start_line_a.base.set_layer(layer);
                dummy_start_line_a.base.net = dp_pair.prim_n().expect("primitive pair has an N item").net();
                dummy_start_line_a.set_width(self.sizes.diff_pair_width);

                dummy_start_line_b.set_shape(dummy_start_seg_b);
                dummy_start_line_b.base.set_layer(layer);
                dummy_start_line_b.base.net = dp_pair.prim_p().expect("primitive pair has a P item").net();
                dummy_start_line_b.set_width(self.sizes.diff_pair_width);

                let collides = |world: &World<'_>, a: &Line, b: &Line| {
                    world.check_colliding(World::ROOT, ItemRef::from(a), ANY_T).is_some()
                        || world.check_colliding(World::ROOT, ItemRef::from(b), ANY_T).is_some()
                };

                if collides(&self.world, &dummy_start_line_a, &dummy_start_line_b) {
                    dummy_start_line_a.set_width(self.sizes.board_min_track_width);
                    dummy_start_line_b.set_width(self.sizes.board_min_track_width);

                    if collides(&self.world, &dummy_start_line_a, &dummy_start_line_b) {
                        let mut dummy_start_set = ItemSet::new();
                        let mut highlighted_items = Vec::new();

                        dummy_start_set.add_line(&dummy_start_line_a);
                        dummy_start_set.add_line(&dummy_start_line_b);
                        self.mark_violations(World::ROOT, &dummy_start_set, &mut highlighted_items);

                        for item in highlighted_items {
                            self.iface.hide_item(self.world.item(item));
                        }

                        self.set_failure_reason("The routing start point violates DRC.");
                        return false;
                    }
                }
            }
            _ => {}
        }

        true
    }

    pub fn start_routing(&mut self, p: V2, start_item: Option<ItemId>, layer: i32) -> bool {
        if let Some(resolver) = self.iface.get_rule_resolver() {
            resolver.clear_caches();
        }

        if !self.is_starting_point_routable(p, start_item, layer) {
            return false;
        }

        let mut placer = match self.mode {
            RouterMode::RouteSingle => Placer::Line(LinePlacer::new()),
            RouterMode::RouteDiffPair => Placer::DiffPair(DiffPairPlacer::new()),
            RouterMode::TuneSingle => Placer::Meander(MeanderPlacer::new()),
            RouterMode::TuneDiffPair => Placer::DpMeander(DpMeanderPlacer::new()),
            RouterMode::TuneDiffPairSkew => Placer::MeanderSkew(MeanderSkewPlacer::new()),
        };

        placer.update_sizes(&self.world, &self.sizes);

        let mut ctx = algo_ctx!(self);
        placer.set_layer(&mut ctx, layer);

        if !placer.start(&mut ctx, p, start_item) {
            self.state = RouterState::Idle;
            self.placer = None;
            return false;
        }

        self.state = RouterState::RouteTrack;

        if let Some(logger) = &mut self.logger {
            logger.clear();
            let item = start_item.map(|id| self.world.item(id));
            logger.log(EventType::StartRoute, p, item, Some(&self.sizes), placer.current_layer(&self.world));
        }

        self.placer = Some(placer);
        true
    }

    pub fn move_to(&mut self, p: V2, end_item: Option<ItemId>) -> bool {
        if let Some(logger) = &mut self.logger {
            logger.log(EventType::Move, p, end_item.map(|id| self.world.item(id)), None, 0);
        }

        match self.state {
            RouterState::RouteTrack => return self.move_placing(p, end_item),
            RouterState::DragSegment | RouterState::DragComponent => return self.move_dragging(p),
            RouterState::Idle => {}
        }

        if let Some(resolver) = self.iface.get_rule_resolver() {
            resolver.clear_temporary_caches();
        }

        false
    }

    pub fn get_nearest_ratnest_anchor(&mut self) -> Option<(V2, PnsLayerRange, ItemId)> {
        if self.get_current_nets().is_empty() {
            return None;
        }

        let placer = self.placer.as_mut()?;
        let traces = placer.traces();

        if traces.size() == 0 {
            return None;
        }

        let trace = traces.get(&self.world, 0).as_line()?.clone();
        let last_node = placer.current_node(true)?;
        let topo = Topology::new(last_node, Some(self.iface));

        if trace.segment_count() > 0 {
            return topo.nearest_unconnected_anchor_point(&mut self.world, &trace);
        }

        let start = placer.current_start();
        let layer = placer.current_layer(&self.world);
        let net = placer.current_nets()[0];
        let jt = self.world.find_joint(last_node, start, layer, net)?;
        let (it, anchor) = topo.nearest_unconnected_item(&self.world, jt, ANY_T)?;
        let item = self.world.item(it);

        Some((item.anchor(anchor), item.layers(), it))
    }

    fn current_trace_is_line(&mut self) -> bool {
        let Some(placer) = self.placer.as_mut() else { return false };
        let traces = placer.traces();

        traces.size() != 0 && traces.get(&self.world, 0).as_line().is_some()
    }

    pub fn finish(&mut self) -> bool {
        if matches!(self.placer, Some(Placer::Ribbon(_))) {
            return self.finish_ribbon();
        }
        if self.state != RouterState::RouteTrack || !self.current_trace_is_line() {
            return false;
        }

        let Some((other_end, other_end_layers, other_end_item)) = self.get_nearest_ratnest_anchor() else {
            return false;
        };

        let mut tries_left = 5;
        let mut move_result_point;

        loop {
            move_result_point = self.placer.as_ref().expect("a placer while routing").current_end();
            self.move_to(other_end, Some(other_end_item));
            tries_left -= 1;

            let current_end = self.placer.as_ref().expect("a placer while routing").current_end();

            if current_end == move_result_point || tries_left == 0 {
                break;
            }
        }

        if move_result_point == other_end && other_end_layers.overlaps_layer(self.get_current_layer()) {
            return self.fix_route(other_end, Some(other_end_item), false, false);
        }

        false
    }

    pub fn continue_from_end(&mut self) -> Option<ItemId> {
        if !self.current_trace_is_line() {
            return None;
        }

        let current_layer = self.get_current_layer();
        let current_end = self.placer.as_ref()?.current_end();

        let (other_end, other_end_layers, other_end_item) = self.get_nearest_ratnest_anchor()?;

        self.commit_routing();

        let next_layer =
            if other_end_layers.overlaps_layer(current_layer) { current_layer } else { other_end_layers.start() };

        if !self.start_routing(other_end, Some(other_end_item), next_layer) {
            return None;
        }

        self.move_to(current_end, None);

        Some(other_end_item)
    }

    fn display_violation(&self, current: ItemRef<'_>, mark_id: ItemId, removed: &mut Vec<ItemId>) {
        let item_to_mark = self.world.item(mark_id);
        let clearance = self.world.get_clearance(current, item_to_mark, true);

        let relayer = item_to_mark.layers().is_multilayer()
            && !current.layers().is_multilayer()
            && !item_to_mark.has_unique_shape_layers();

        match (item_to_mark.to_item(), item_to_mark.view) {
            (Some(mut tmp), _) => {
                if relayer {
                    tmp.base_mut().set_layer(current.layer());
                }

                self.iface.display_item(tmp.as_ref(), clearance, false, 0);
            }
            (None, ItemView::Hole(hole, parent)) => {
                let mut tmp = hole.clone();

                if relayer {
                    tmp.base.set_layer(current.layer());
                }

                self.iface.display_item(ItemRef { id: None, view: ItemView::Hole(&tmp, parent) }, clearance, false, 0);
            }
            (None, _) => {}
        }

        if !item_to_mark.is_compound_shape_primitive() {
            removed.push(mark_id);
        }
    }

    fn mark_violations(&mut self, node: NodeId, current: &ItemSet, removed: &mut Vec<ItemId>) {
        let dragged_items = self.dragger.as_ref().map(|d| d.traces()).unwrap_or_default();

        for entry in &current.items {
            let mut obstacles = BTreeSet::new();
            let opts = CollisionSearchOptions::default();
            let item = entry.get(&self.world);

            self.world.query_colliding(node, item, &mut obstacles, &opts);

            if let Some(l) = item.as_line() {
                if l.ends_with_via() {
                    let v = l.via().clone();
                    self.world.query_colliding(node, ItemRef::from(&v), &mut obstacles, &opts);
                }
            }

            for obs in &obstacles {
                let ItemKey::Stored(id) = obs.item else { continue };

                if dragged_items.contains(id) {
                    continue;
                }

                let marker = self.world.item(id).base().marker;
                self.world.base_mut(id).mark(marker | MK_VIOLATION);
                self.display_violation(entry.get(&self.world), id, removed);
            }

            let item = entry.get(&self.world);

            if let Some(ItemKey::Stored(blocking)) = item.as_line().and_then(|l| l.get_blocking_obstacle()) {
                self.display_violation(item, blocking, removed);
            }
        }
    }

    fn update_view(&mut self, node: NodeId, current: &ItemSet, dragging: bool) {
        let mut removed = Vec::new();

        let checked = matches!(self.dragger, Some(DragAlgo::Part(_) | DragAlgo::Bundle(_))) || matches!(self.placer, Some(Placer::Ribbon(_)));
        if !checked && (self.mode == RouterMode::RouteSingle || self.mode == RouterMode::RouteDiffPair) {
            self.mark_violations(node, current, &mut removed);
        }

        let (node_removed, added) = self.world.get_updated_items(node);
        removed.extend(node_removed);

        let resolver = self.iface.get_rule_resolver().expect("the router needs a rule resolver");
        resolver.clear_cache_for_items(&added);

        for &item in &added {
            let clearance = resolver.clearance(self.world.item(item), None, true);
            self.iface.display_item(self.world.item(item), clearance, dragging, 0);
        }

        for &item in &removed {
            self.iface.hide_item(self.world.item(item));
        }
    }

    pub fn update_sizes(&mut self, sizes: &SizesSettings) {
        self.sizes = sizes.clone();

        if self.state == RouterState::RouteTrack {
            if let Some(placer) = self.placer.as_mut() {
                placer.update_sizes(&self.world, &self.sizes);
            }
        }
    }

    fn move_placing(&mut self, p: V2, end_item: Option<ItemId>) -> bool {
        self.iface.erase_view();

        let placer = self.placer.as_mut().expect("a placer while routing");
        let mut ctx = algo_ctx!(self);
        let ret = placer.move_to(&mut ctx, p, end_item);
        self.show_placing();
        ret
    }

    pub fn get_updated_items(&mut self) -> (Vec<ItemId>, Vec<ItemId>, Vec<Item>) {
        let (node, current) = match self.state {
            RouterState::RouteTrack => {
                let placer = self.placer.as_mut().expect("a placer while routing");
                (placer.current_node(true), placer.traces())
            }
            RouterState::DragSegment => {
                let dragger = self.dragger.as_ref().expect("a dragger while dragging");
                (Some(dragger.current_node()), dragger.traces())
            }
            _ => (None, ItemSet::new()),
        };

        let Some(node) = node else {
            return (Vec::new(), Vec::new(), Vec::new());
        };

        let (removed, added) = self.world.get_updated_items(node);
        let heads = current.items.iter().filter_map(|e| e.get(&self.world).to_item()).collect();

        (removed, added, heads)
    }

    pub fn commit_routing_node(&mut self, node: NodeId) {
        if self.state == RouterState::RouteTrack && !self.placer.as_ref().is_some_and(|p| p.has_placed_anything()) {
            return;
        }

        commit_routing(&mut self.world, node);
    }

    pub fn fix_route(&mut self, p: V2, end_item: Option<ItemId>, force_finish: bool, force_commit: bool) -> bool {
        if let Some(logger) = &mut self.logger {
            logger.log(EventType::Fix, p, end_item.map(|id| self.world.item(id)), None, 0);
        }

        if !self.drag_is_clean() {
            return false;
        }

        let mut ctx = algo_ctx!(self);

        match self.state {
            RouterState::RouteTrack => {
                self.placer.as_mut().expect("a placer while routing").fix_route(&mut ctx, p, end_item, force_finish)
            }
            RouterState::DragSegment | RouterState::DragComponent => {
                self.dragger.as_mut().expect("a dragger while dragging").fix_route(&mut ctx, force_commit)
            }
            RouterState::Idle => false,
        }
    }

    pub fn get_last_committed_leader_segments(&self) -> Vec<ItemId> {
        self.leader_segments.clone()
    }

    pub fn undo_last_segment(&mut self) -> Option<V2> {
        if !self.routing_in_progress() {
            return None;
        }

        if let Some(logger) = &mut self.logger {
            logger.log(EventType::Unfix, V2::ZERO, None, None, 0);
        }

        let mut ctx = algo_ctx!(self);
        self.placer.as_mut()?.unfix_route(&mut ctx)
    }

    pub fn commit_routing(&mut self) {
        if self.state == RouterState::RouteTrack {
            let mut ctx = algo_ctx!(self);
            self.placer.as_mut().expect("a placer while routing").commit_placement(&mut ctx);
        }

        self.stop_routing();
    }

    pub fn stop_routing(&mut self) {
        if let Some(placer) = &self.placer {
            let mut nets = Vec::new();
            placer.get_modified_nets(&mut nets);

            for n in nets {
                self.iface.update_net(n);
            }
        }

        if !self.routing_in_progress() {
            return;
        }

        self.placer = None;
        self.dragger = None;
        self.drag_waits = None;

        self.iface.erase_view();

        self.state = RouterState::Idle;
        self.world.kill_children(World::ROOT);
        self.world.clear_ranks(World::ROOT, MK_HEAD | MK_VIOLATION);
    }

    pub fn clear_view_decorations(&self) {
        self.iface.erase_view();
    }

    pub fn flip_posture(&mut self) {
        if self.state == RouterState::RouteTrack {
            let mut ctx = algo_ctx!(self);
            if let Some(placer) = self.placer.as_mut() {
                placer.flip_posture(&mut ctx);
            }
        }
    }

    pub fn switch_layer(&mut self, layer: i32) -> bool {
        if self.state != RouterState::RouteTrack {
            return false;
        }

        let mut ctx = algo_ctx!(self);
        self.placer.as_mut().expect("a placer while routing").set_layer(&mut ctx, layer)
    }

    pub fn toggle_via_placement(&mut self) {
        if self.state != RouterState::RouteTrack {
            return;
        }

        let mut ctx = algo_ctx!(self);
        let placer = self.placer.as_mut().expect("a placer while routing");
        let toggle = !placer.is_placing_via();
        placer.toggle_via(&mut ctx, toggle);

        if let Some(logger) = &mut self.logger {
            logger.log(EventType::ToggleVia, V2::ZERO, None, Some(&self.sizes), 0);
        }
    }

    pub fn get_current_nets(&self) -> Vec<NetHandle> {
        if let Some(placer) = &self.placer {
            placer.current_nets()
        } else if let Some(dragger) = &self.dragger {
            dragger.current_nets()
        } else {
            Vec::new()
        }
    }

    pub fn get_current_layer(&self) -> i32 {
        if let Some(placer) = &self.placer {
            placer.current_layer(&self.world)
        } else if let Some(dragger) = &self.dragger {
            dragger.current_layer()
        } else {
            -1
        }
    }

    pub fn logger(&self) -> Option<&Logger> {
        self.logger.as_ref()
    }

    pub fn is_placing_via(&self) -> bool {
        self.placer.as_ref().is_some_and(|p| p.is_placing_via())
    }

    pub fn toggle_corner_mode(&mut self) {
        let mode = match self.settings.get_corner_mode() {
            CornerMode::Mitered45 => CornerMode::Rounded45,
            CornerMode::Rounded45 => CornerMode::Mitered90,
            CornerMode::Mitered90 => CornerMode::Rounded90,
            CornerMode::Rounded90 => CornerMode::Mitered45,
        };

        self.settings.set_corner_mode(mode);
    }

    pub fn set_ortho_mode(&mut self, enable: bool) {
        let mut ctx = algo_ctx!(self);
        if let Some(placer) = self.placer.as_mut() {
            placer.set_ortho_mode(&mut ctx, enable);
        }
    }

    pub fn break_segment_or_arc(&mut self, item: ItemId, p: V2) {
        let node = self.world.branch(World::ROOT);
        let placer = LinePlacer::new();
        let kind = self.world.item(item).kind();

        let ret = if kind & SEGMENT_T != 0 {
            placer.split_adjacent_segments(&mut self.world, node, Some(item), p)
        } else if kind & ARC_T != 0 {
            placer.split_adjacent_arcs(&mut self.world, node, Some(item), p)
        } else {
            false
        };

        if ret {
            self.commit_routing_node(node);
        } else {
            self.world.delete_node(node);
        }
    }

    pub fn get_world(&self) -> &World<'r> {
        &self.world
    }

    pub fn get_world_mut(&mut self) -> &mut World<'r> {
        &mut self.world
    }

    pub fn get_rule_resolver(&self) -> Option<&'r dyn RuleResolver> {
        self.iface.get_rule_resolver()
    }

    pub fn settings(&self) -> &RoutingSettings {
        &self.settings
    }

    pub fn settings_mut(&mut self) -> &mut RoutingSettings {
        &mut self.settings
    }

    pub fn load_settings(&mut self, settings: RoutingSettings) {
        self.settings = settings;
    }

    pub fn sizes(&self) -> &SizesSettings {
        &self.sizes
    }

    pub fn set_failure_reason(&mut self, reason: &str) {
        self.failure_reason = reason.to_string();
    }

    pub fn failure_reason(&self) -> &str {
        &self.failure_reason
    }

    pub fn placer(&self) -> Option<&Placer> {
        self.placer.as_ref()
    }

    pub fn spacing_step(&mut self, sign: i32) {
        if let Some(placer) = self.placer.as_mut() {
            placer.spacing_step(&self.world, sign);
        }
    }

    pub fn amplitude_step(&mut self, sign: i32) {
        if let Some(placer) = self.placer.as_mut() {
            placer.amplitude_step(sign);
        }
    }

    pub fn placer_mut(&mut self) -> Option<&mut Placer> {
        self.placer.as_mut()
    }

    pub fn get_interface(&self) -> &'r dyn RouterIface {
        self.iface
    }

    pub fn set_visible_view_area(&mut self, extents: Box2I) {
        self.visible_view_area = extents;
    }

    pub fn visible_view_area(&self) -> &Box2I {
        &self.visible_view_area
    }
}
