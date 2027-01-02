// Port of KiCad 10.0.8 pcbnew/router/pns_line_placer.h and pns_line_placer.cpp.

pub(crate) mod hug;
mod route;

use std::collections::BTreeSet;

use crate::geom::direction45::{CornerMode, Direction45, Directions};
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::V2;
use crate::settings::layer_ids::{B_CU, F_CU};

use super::pns_algo_base::AlgoCtx;
use super::pns_arc::Arc;
use super::pns_item::{ItemId, ItemRef, NetHandle, ANY_T, ARC_T, MK_LOCKED, SEGMENT_T, SOLID_T, VIA_T};
use super::pns_itemset::ItemSet;
use super::pns_layerset::PnsLayerRange;
use super::pns_line::Line;
use super::pns_link_holder::LinkHolder;
use super::pns_mouse_trail_tracer::MouseTrailTracer;
use super::pns_node::{NodeId, World};
use super::pns_optimizer::{Optimizer, MERGE_COLINEAR};
use super::pns_router::commit_routing;
use super::pns_routing_settings::{PnsMode, RoutingSettings};
use super::pns_segment::Segment;
use super::pns_shove::Shove;
use super::pns_sizes_settings::SizesSettings;
use super::pns_topology::Topology;
use super::pns_via::{Via, ViaType};

#[derive(Clone, Copy, Debug)]
pub struct FixPoint {
    pub layer: i32,
    pub placing_vias: bool,
    pub p: V2,
    pub direction: Direction45,
}

#[derive(Clone, Debug)]
pub struct Stage {
    pub commit: NodeId,
    pub pts: Vec<FixPoint>,
}

#[derive(Clone, Debug, Default)]
pub struct FixedTail {
    stages: Vec<Stage>,
}

impl FixedTail {
    pub fn clear(&mut self) {
        self.stages.clear();
    }

    pub fn add_stage(&mut self, start: V2, layer: i32, placing_vias: bool, direction: Direction45, node: NodeId) {
        let pt = FixPoint { layer, placing_vias, p: start, direction };
        self.stages.push(Stage { commit: node, pts: vec![pt] });
    }

    pub fn pop_stage(&mut self) -> Option<Stage> {
        let stage = self.stages.last()?.clone();
        if self.stages.len() > 1 {
            self.stages.pop();
        }
        Some(stage)
    }

    pub fn stage_count(&self) -> i32 {
        self.stages.len() as i32
    }
}

pub struct LinePlacer {
    direction: Direction45,
    initial_direction: Direction45,
    head: Line,
    tail: Line,
    world: Option<NodeId>,
    p_start: V2,
    fix_start: V2,
    last_p_end: Option<V2>,
    shove: Option<Shove>,
    current_node: Option<NodeId>,
    last_node: Option<NodeId>,
    sizes: SizesSettings,
    placing_via: bool,
    current_net: NetHandle,
    current_layer: i32,
    current_end: V2,
    current_start: V2,
    current_trace: Line,
    start_item: Option<ItemId>,
    end_item: Option<ItemId>,
    route_start: V2,
    route_start_item: Option<ItemId>,
    shaped_trace: Option<(Vec<V2>, Line)>,
    idle: bool,
    chained_placement: bool,
    ortho_mode: bool,
    placement_correct: bool,
    fixed_tail: FixedTail,
    mouse_trail_tracer: MouseTrailTracer,
}

impl Default for LinePlacer {
    fn default() -> LinePlacer {
        LinePlacer::new()
    }
}

impl LinePlacer {
    pub fn new() -> LinePlacer {
        LinePlacer {
            direction: Direction45::default(),
            initial_direction: Direction45::new(Directions::N),
            head: Line::default(),
            tail: Line::default(),
            world: None,
            p_start: V2::ZERO,
            fix_start: V2::ZERO,
            last_p_end: None,
            shove: None,
            current_node: None,
            last_node: None,
            sizes: SizesSettings::default(),
            placing_via: false,
            current_net: NetHandle::NULL,
            current_layer: 0,
            current_end: V2::ZERO,
            current_start: V2::ZERO,
            current_trace: Line::default(),
            start_item: None,
            end_item: None,
            route_start: V2::ZERO,
            route_start_item: None,
            shaped_trace: None,
            idle: true,
            chained_placement: false,
            ortho_mode: false,
            placement_correct: false,
            fixed_tail: FixedTail::default(),
            mouse_trail_tracer: MouseTrailTracer::new(),
        }
    }

    fn shove(&self) -> &Shove {
        self.shove.as_ref().expect("line placer has no shove")
    }

    fn shove_mut(&mut self) -> &mut Shove {
        self.shove.as_mut().expect("line placer has no shove")
    }

    fn node(&self) -> NodeId {
        self.current_node.expect("line placer has no current node")
    }

    pub fn head(&self) -> &Line {
        &self.head
    }

    pub fn tail(&self) -> &Line {
        &self.tail
    }

    pub fn current_start(&self) -> V2 {
        self.current_start
    }

    pub fn current_end(&self) -> V2 {
        self.current_end
    }

    pub fn current_nets(&self) -> Vec<NetHandle> {
        vec![self.current_net]
    }

    pub fn current_layer(&self) -> i32 {
        self.current_layer
    }

    pub fn is_placing_via(&self) -> bool {
        self.placing_via
    }

    pub fn set_ortho_mode(&mut self, ortho_mode: bool) {
        self.ortho_mode = ortho_mode;
    }

    pub fn get_modified_nets(&self, nets: &mut Vec<NetHandle>) {
        nets.push(self.current_net);
    }

    fn make_via(&self, world: &World<'_>, p: V2) -> Via {
        let iface = world.iface().expect("line placer needs a router interface");
        let through = self.sizes.via_type == ViaType::Through;
        let start = if through { iface.get_pns_layer_from_board_layer(F_CU) } else { self.sizes.get_layer_top() };
        let end = if through { iface.get_pns_layer_from_board_layer(B_CU) } else { self.sizes.get_layer_bottom() };

        Via::new(p, PnsLayerRange::new(start, end), self.sizes.via_diameter, self.sizes.via_drill, NetHandle::NULL, self.sizes.via_type)
    }

    pub fn toggle_via(&mut self, enabled: bool) -> bool {
        self.placing_via = enabled;
        if !enabled {
            self.head.remove_via();
        }
        true
    }

    fn set_initial_direction(&mut self, direction: Direction45) {
        self.initial_direction = direction;
        if self.tail.segment_count() == 0 {
            self.direction = direction;
        }
    }

    pub fn trace(&self) -> Line {
        let raw = self.raw_trace();
        match &self.shaped_trace {
            Some((key, shaped)) if key.as_slice() == raw.line.cpoints() => shaped.clone(),
            _ => raw,
        }
    }

    fn shaped_trace(&mut self, world: &World<'_>, settings: &RoutingSettings) -> Line {
        let raw = self.raw_trace();
        self.shaped_trace = None;

        if !settings.orthogonal_pad_entry {
            return raw;
        }

        let mut shaped = raw.clone();
        let exit_pad = self.ortho_exit_pad(world);
        let allow_colliding = settings.mode() == PnsMode::MarkObstacles;

        if !self.apply_orthogonal_pad_entry(world, settings, &mut shaped, exit_pad, allow_colliding) {
            return raw;
        }

        self.shaped_trace = Some((raw.line.cpoints().to_vec(), shaped.clone()));
        shaped
    }

    fn raw_trace(&self) -> Line {
        let mut l = self.tail.line.clone();
        l.append_chain(&self.head.line);

        if l.point_count() > 2 {
            l.simplify(0);
        }

        let mut tmp = self.head.clone();
        tmp.set_shape(l);
        tmp
    }

    pub fn traces(&mut self) -> ItemSet {
        self.current_trace = self.trace();
        let mut set = ItemSet::new();
        set.add_line(&self.current_trace);
        set
    }

    pub fn flip_posture(&mut self) {
        if !self.mouse_trail_tracer.is_manually_forced() && self.current_trace.segment_count() > 0 {
            let first_direction = Direction45::from_seg(&self.current_trace.csegment(0), false);
            self.mouse_trail_tracer.set_default_directions(first_direction, Direction45::new(Directions::Undefined));
        }
        self.mouse_trail_tracer.flip_posture();
    }

    pub fn current_node(&self, loops_removed: bool) -> Option<NodeId> {
        if loops_removed && self.last_node.is_some() {
            return self.last_node;
        }
        self.current_node
    }

    pub fn split_adjacent_segments(&self, world: &mut World<'_>, node: NodeId, seg: Option<ItemId>, p: V2) -> bool {
        let Some(seg) = seg else { return false };
        let item = world.item(seg);

        if !item.of_kind(SEGMENT_T) {
            return false;
        }
        if world.find_joint_for(node, p, &item).is_some_and(|jt| jt.link_count(world, -1) >= 1) {
            return false;
        }

        let s_old = item.as_segment().expect("segment").clone();
        let mut s_new0 = s_old.clone();
        let mut s_new1 = s_old.clone();
        s_new0.set_ends(s_old.seg().a, p);
        s_new1.set_ends(p, s_old.seg().b);

        world.remove(node, seg);
        world.add_segment(node, s_new0, true);
        world.add_segment(node, s_new1, true);
        true
    }

    pub fn split_adjacent_arcs(&self, world: &mut World<'_>, node: NodeId, arc: Option<ItemId>, p: V2) -> bool {
        let Some(arc) = arc else { return false };
        let item = world.item(arc);

        if !item.of_kind(ARC_T) {
            return false;
        }
        if world.find_joint_for(node, p, &item).is_some_and(|jt| jt.link_count(world, -1) >= 1) {
            return false;
        }

        let a_old = item.as_arc().expect("arc");
        let o_arc = a_old.arc.clone();
        let mut a_new0 = a_old.clone_item();
        let mut a_new1 = a_old.clone_item();

        a_new0.arc.construct_from_start_end_center(o_arc.p0(), p, o_arc.center(), o_arc.is_clockwise(), o_arc.width() as f64);
        a_new1.arc.construct_from_start_end_center(p, o_arc.p1(), o_arc.center(), o_arc.is_clockwise(), o_arc.width() as f64);

        world.remove(node, arc);
        world.add_arc(node, a_new0, true);
        world.add_arc(node, a_new1, true);
        true
    }

    pub fn set_layer(&mut self, ctx: &mut AlgoCtx<'_, '_>, layer: i32) -> bool {
        if self.idle {
            self.current_layer = layer;
            return true;
        } else if self.chained_placement {
            return false;
        }

        let start_ok = match self.start_item {
            None => true,
            Some(id) => {
                let item = ctx.world.item(id);
                (item.of_kind(VIA_T) && item.layers().overlaps_layer(layer))
                    || (item.of_kind(SOLID_T) && item.layers().overlaps_layer(layer))
            }
        };

        if start_ok {
            self.current_layer = layer;
            self.p_start = self.current_start;
            self.direction = self.initial_direction;
            self.mouse_trail_tracer.clear();
            self.head.line.clear();
            self.tail.line.clear();
            self.head.remove_via();
            self.tail.remove_via();
            self.head.base.set_layer(self.current_layer);
            self.tail.base.set_layer(self.current_layer);
            let end = self.current_end;
            self.move_to(ctx, end, None);
            return true;
        }
        false
    }

    pub fn start(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2, start_item: Option<ItemId>) -> bool {
        self.placement_correct = false;
        self.current_start = p;
        self.fix_start = p;
        self.current_end = p;
        self.current_net = match start_item {
            Some(id) => ctx.world.item(id).net(),
            None => ctx.world.iface().expect("line placer needs a router interface").get_orphaned_net_handle(),
        };
        self.start_item = start_item;
        self.route_start = p;
        self.route_start_item = start_item;
        self.shaped_trace = None;
        self.placing_via = false;
        self.chained_placement = false;
        self.fixed_tail.clear();
        self.end_item = None;

        self.set_initial_direction(ctx.settings.initial_direction());
        self.init_placement(ctx);

        self.mouse_trail_tracer.clear();
        self.mouse_trail_tracer.add_trail_point(p);
        self.mouse_trail_tracer.set_tolerance(self.head.width());
        self.mouse_trail_tracer.set_default_directions(self.initial_direction, Direction45::new(Directions::Undefined));
        self.mouse_trail_tracer.set_mouse_disabled(!ctx.settings.auto_posture);

        let n = if ctx.settings.mode().can_shove() { self.shove().current_node() } else { self.node() };

        self.fixed_tail.add_stage(self.fix_start, self.current_layer, self.placing_via, self.direction, n);
        true
    }

    fn init_placement(&mut self, ctx: &mut AlgoCtx<'_, '_>) {
        self.idle = false;

        self.head.line.clear();
        self.tail.line.clear();
        self.head.base.net = self.current_net;
        self.tail.base.net = self.current_net;
        self.head.base.set_layer(self.current_layer);
        self.tail.base.set_layer(self.current_layer);
        self.head.set_width(self.sizes.track_width);
        self.tail.set_width(self.sizes.track_width);
        self.head.remove_via();
        self.tail.remove_via();

        self.last_p_end = None;
        self.p_start = self.current_start;
        self.direction = self.initial_direction;

        ctx.world.kill_children(World::ROOT);
        let root_node = ctx.world.branch(World::ROOT);

        self.split_adjacent_segments(ctx.world, root_node, self.start_item, self.current_start);

        self.world = Some(root_node);
        self.last_node = None;
        self.current_node = Some(root_node);

        let shove_root = ctx.world.branch(root_node);
        self.shove = Some(Shove::new(shove_root));
    }

    pub fn move_to(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2, end_item: Option<ItemId>) -> bool {
        let ei_depth = match end_item.and_then(|e| ctx.world.owner(e)) {
            Some(owner) => ctx.world.depth(owner),
            None => -1,
        };

        if let Some(last) = self.last_node.take() {
            ctx.world.delete_node(last);
        }

        self.end_item = end_item;

        let reaches_end = self.route(ctx, p);

        if self.placing_via && p == self.p_start && !self.head.ends_with_via() {
            let mut fallback_via = self.make_via(ctx.world, p);
            fallback_via.base.net = self.current_net;
            self.head.append_via(&fallback_via);
        }

        let mut current = self.shaped_trace(ctx.world, ctx.settings);
        let mut split_point = if current.point_count() > 0 { current.line.clast_point() } else { self.p_start };

        if let Some(end) = end_item.filter(|_| reaches_end && current.segment_count() > 0) {
            if let Some(target) = ctx.world.item(end).as_segment() {
                let last_seg = current.line.csegment(current.segment_count() - 1);
                let target_seg = *target.seg();

                if last_seg.collinear(&target_seg) && target_seg.overlaps(&last_seg) {
                    split_point = target_seg.nearest_point(last_seg.a);
                    current.line.set_point(current.point_count() - 1, split_point);
                    let head_last = self.head.point_count() - 1;
                    self.head.line.set_point(head_last, split_point);
                }
            }
        }

        self.current_end = if current.point_count() == 0 { self.p_start } else { split_point };

        let latest_node = self.node();
        let last_node = ctx.world.branch(latest_node);
        self.last_node = Some(last_node);

        if let Some(end) = end_item {
            if reaches_end && ei_depth >= 0 && ctx.world.depth(latest_node) >= ei_depth && current.segment_count() > 0 {
                if ctx.world.item(end).net() == self.current_net {
                    self.split_adjacent_segments(ctx.world, last_node, end_item, split_point);
                }
                if ctx.settings.remove_loops {
                    self.remove_loops(ctx.world, last_node, &mut current);
                }
            }
        }

        self.update_leading_rat_line(ctx.world);
        self.mouse_trail_tracer.add_trail_point(p);
        true
    }

    pub fn fix_route(&mut self, ctx: &mut AlgoCtx<'_, '_>, _p: V2, end_item: Option<ItemId>, force_finish: bool) -> bool {
        let settings = ctx.settings;
        let mut fix_all = settings.fix_all_segments;
        let mut real_end = false;

        let mut pl = self.shaped_trace(ctx.world, settings);

        if settings.mode() == PnsMode::MarkObstacles {
            if let Some(end) = end_item {
                let iface = ctx.world.iface().expect("line placer needs a router interface");
                if iface.get_net_code(self.current_net) <= 0 {
                    self.current_net = ctx.world.item(end).net();
                    pl.base.net = self.current_net;
                } else if iface.get_net_code(ctx.world.item(end).net()) <= 0 {
                    ctx.world.base_mut(end).net = self.current_net;
                }
            }
        }

        if !settings.allow_drc_violations() {
            let check_node = if settings.mode().can_shove() {
                self.shove().current_node()
            } else {
                self.world.expect("line placer has no world")
            };

            if let Some(obs) = ctx.world.check_colliding(check_node, ItemRef::from(&pl), ANY_T) {
                let obs_is_solid = ctx.world.resolve(obs.item, ItemRef::from(&pl)).of_kind(SOLID_T);
                if !settings.mode().can_shove() || obs_is_solid {
                    return false;
                }
            }
        }

        let corner_mode = settings.get_corner_mode();
        let l = pl.line.clone();

        if l.segment_count() == 0 {
            if let Some(last) = self.last_node {
                let (_removed, added) = ctx.world.get_updated_items(last);
                if let Some(&back) = added.last().filter(|back| ctx.world.item(**back).kind() == SEGMENT_T) {
                    self.simplify_new_line(ctx.world, last, back, corner_mode);
                }
            }

            if !pl.ends_with_via() {
                return false;
            }

            if let Some(last) = self.last_node {
                let mut new_via = pl.via().clone_item();
                new_via.uid = 0;
                ctx.world.add_via(last, new_via);
                self.shove_mut().add_locked_springback_node(last);
            }

            self.current_node = None;
            self.idle = true;
            self.placement_correct = true;
            return true;
        }

        let mut p_pre_last = l.clast_point();
        let p_last = l.clast_point();

        if l.point_count() > 2 {
            p_pre_last = l.cpoint(l.point_count() - 2);
        }

        if let Some(end) = end_item {
            if !self.current_net.is_null() && self.current_net == ctx.world.item(end).net() {
                real_end = true;
            }
        }

        if force_finish {
            real_end = true;
        }

        if !fix_all && l.arc_count() > 0 {
            fix_all = true;
        }

        let last_dir_seg = if !fix_all && l.segment_count() > 1 { l.csegment(-2) } else { l.csegment(-1) };
        let d_last = Direction45::from_seg(&last_dir_seg, false);

        let last_v = if real_end || self.placing_via || fix_all { l.segment_count() } else { 1.max(l.segment_count() - 1) };

        let last_node = self.last_node.expect("line placer has no last node");
        let mut last_item: Option<ItemId> = None;
        let mut last_arc: isize = -1;

        for i in 0..last_v {
            let arc_index = l.arc_index(i as usize);

            if arc_index < 0 || (last_arc >= 0 && i == last_v - 1 && !l.is_pt_on_arc(last_v as usize)) {
                let mut seg = Segment::new(pl.csegment(i), self.current_net);
                seg.set_width(pl.width());
                seg.base.set_layer(self.current_layer);
                last_item = ctx.world.add_segment(last_node, seg, false);
            } else {
                if arc_index == last_arc {
                    continue;
                }

                let mut arc = Arc::new(l.arc(arc_index as usize).clone(), self.current_net);
                arc.set_width(pl.width());
                arc.base.set_layer(self.current_layer);
                last_item = ctx.world.add_arc(last_node, arc, false);
                last_arc = arc_index;
            }
        }

        if pl.ends_with_via() {
            let mut new_via = pl.via().clone_item();
            new_via.uid = 0;
            ctx.world.add_via(last_node, new_via);
        }

        if let Some(last_item) = last_item {
            self.simplify_new_line(ctx.world, last_node, last_item, corner_mode);
        }

        if !real_end {
            self.set_initial_direction(d_last);
            self.current_start = if self.placing_via || fix_all { p_last } else { p_pre_last };

            let current_node = self.node();
            self.fixed_tail.add_stage(self.fix_start, self.current_layer, self.placing_via, self.direction, current_node);

            self.fix_start = self.current_start;
            self.start_item = None;
            self.placing_via = false;
            self.chained_placement = !pl.ends_with_via();

            self.p_start = self.current_start;
            self.direction = self.initial_direction;

            self.head.line.clear();
            self.tail.line.clear();
            self.head.remove_via();
            self.tail.remove_via();
            self.current_node = Some(last_node);
            self.last_node = Some(ctx.world.branch(last_node));

            self.shove_mut().add_locked_springback_node(last_node);

            let last_seg_dir = if pl.ends_with_via() { Direction45::new(Directions::Undefined) } else { d_last };

            self.mouse_trail_tracer.clear();
            self.mouse_trail_tracer.set_tolerance(self.head.width());
            self.mouse_trail_tracer.add_trail_point(self.current_start);
            self.mouse_trail_tracer.set_default_directions(last_seg_dir, last_seg_dir);

            self.placement_correct = true;
        } else {
            self.shove_mut().add_locked_springback_node(last_node);
            self.placement_correct = true;
            self.idle = true;
        }

        real_end
    }

    pub fn unfix_route(&mut self, ctx: &mut AlgoCtx<'_, '_>) -> Option<V2> {
        let st = self.fixed_tail.pop_stage()?;
        let mut ret = None;

        if self.head.line.point_count() > 0 {
            ret = Some(self.head.line.cpoint(0));
        }

        self.head.line.clear();
        self.tail.line.clear();
        self.start_item = None;
        self.p_start = st.pts[0].p;
        self.fix_start = self.p_start;
        self.direction = st.pts[0].direction;
        self.placing_via = st.pts[0].placing_vias;
        self.current_node = Some(st.commit);
        self.current_layer = st.pts[0].layer;
        self.current_start = self.p_start;
        self.head.base.set_layer(self.current_layer);
        self.tail.base.set_layer(self.current_layer);
        self.head.remove_via();
        self.tail.remove_via();

        self.mouse_trail_tracer.clear();
        self.mouse_trail_tracer.set_default_directions(self.initial_direction, self.direction);
        self.mouse_trail_tracer.add_trail_point(self.p_start);

        let commit = st.commit;
        self.shove_mut().rewind_springback_to(ctx.world, commit);
        self.shove_mut().unlock_springback_node(commit);

        if ctx.settings.mode().can_shove() {
            let node = self.shove().current_node();
            self.current_node = Some(node);
            ctx.world.kill_children(node);
        }

        self.last_node = Some(ctx.world.branch(self.node()));
        ret
    }

    pub fn has_placed_anything(&self) -> bool {
        self.placement_correct || self.fixed_tail.stage_count() > 1
    }

    pub fn commit_placement(&mut self, ctx: &mut AlgoCtx<'_, '_>) -> bool {
        if ctx.settings.mode().can_shove() {
            self.shove_mut().rewind_to_last_locked_node();
            let node = self.shove().current_node();
            self.last_node = Some(node);
            ctx.world.kill_children(node);
        }

        if let Some(last) = self.last_node {
            if self.has_placed_anything() {
                commit_routing(ctx.world, last);
            }
        }

        self.last_node = None;
        self.current_node = None;
        true
    }

    pub fn abort_placement(&mut self, ctx: &mut AlgoCtx<'_, '_>) -> bool {
        ctx.world.kill_children(self.world.expect("line placer has no world"));
        self.last_node = None;
        true
    }

    fn remove_loops(&self, world: &mut World<'_>, node: NodeId, latest: &mut Line) {
        if latest.segment_count() == 0 {
            return;
        }
        if latest.line.cpoint(0) == latest.line.clast_point() {
            return;
        }

        let mut to_erase = BTreeSet::new();
        latest.clear_links();
        world.add_line(node, latest, true);

        for s in 0..latest.link_count() {
            let seg = latest.get_link(s);
            let our_line = world.assemble_line(node, seg);
            let (mut a, mut b) = world.find_line_ends(node, &our_line);

            if a.tag == b.tag {
                (a, b) = world.find_line_ends(node, latest);
            }

            let mut lines = Vec::new();
            world.find_lines_between_joints(node, &a, &b, &mut lines);

            for line in &lines {
                if !line.contains_link(seg) && line.segment_count() > 0 {
                    let has_locked_segment = line.links.iter().any(|ss| world.item(*ss).base().marker & MK_LOCKED != 0);
                    if !has_locked_segment {
                        to_erase.extend(line.links.iter().copied());
                    }
                }
            }
        }

        for s in to_erase {
            world.remove(node, s);
        }

        world.remove_line(node, latest);
    }

    fn simplify_new_line(&self, world: &mut World<'_>, node: NodeId, latest: ItemId, corner_mode: CornerMode) {
        let (_removed, added) = world.get_updated_items(node);
        let mut cleanup: BTreeSet<ItemId> = BTreeSet::new();

        for item in added {
            if !world.item(item).of_kind(SEGMENT_T) || cleanup.contains(&item) {
                continue;
            }
            let item_ref = world.item(item);
            for anchor in 0..2 {
                if let Some(joint) = world.find_joint_for(node, item_ref.anchor(anchor), &item_ref) {
                    process_joint(world, node, joint, item, &mut cleanup);
                }
            }
        }

        for seg in cleanup {
            world.remove(node, seg);
        }

        let mut l_orig = world.assemble_line_ex(node, latest, None, false, false, false);
        let mut l = l_orig.clone();

        let optimized = Optimizer::optimize_line(&mut l, MERGE_COLINEAR, world, node, corner_mode, V2::ZERO);

        let mut simplified = l.line.clone();
        simplified.simplify(0);

        if optimized || simplified.point_count() != l.point_count() {
            world.remove_line(node, &mut l_orig);
            l.set_shape(simplified);
            world.add_line(node, &mut l, false);
        }
    }

    pub fn update_sizes(&mut self, world: &World<'_>, sizes: &SizesSettings) {
        self.sizes = sizes.clone();

        if !self.idle {
            let start_is_segment = self.start_item.is_some_and(|id| world.item(id).kind() == SEGMENT_T);
            if self.sizes.track_width_is_explicit || (!self.has_placed_anything() && !start_is_segment) {
                self.head.set_width(self.sizes.track_width);
                self.tail.set_width(self.sizes.track_width);
                self.current_trace.set_width(self.sizes.track_width);
            }

            if self.head.ends_with_via() {
                self.head.set_via_diameter(self.sizes.via_diameter);
                self.head.set_via_drill(self.sizes.via_drill);
            }
        }
    }

    fn update_leading_rat_line(&self, world: &mut World<'_>) {
        let current = self.trace();
        let mut rat_line = ShapeLineChain::new();
        let topo = Topology::new(self.last_node.expect("line placer has no last node"), world.iface());

        if topo.leading_rat_line(world, &current, &mut rat_line) {
            world.iface().expect("line placer needs a router interface").display_ratline(&rat_line, self.current_net);
        }
    }
}

fn process_joint(world: &World<'_>, node: NodeId, joint: &super::pns_joint::Joint, item: ItemId, cleanup: &mut BTreeSet<ItemId>) {
    if joint.is_line_corner(world, false) {
        return;
    }

    let item_ref = world.item(item);
    let ref_seg = *item_ref.as_segment().expect("segment").seg();

    for &neighbor in joint.link_list() {
        let neighbor_ref = world.item(neighbor);
        if neighbor == item || !neighbor_ref.of_kind(SEGMENT_T | ARC_T) || !neighbor_ref.layers_overlap(&item_ref) {
            continue;
        }
        if neighbor_ref.width() != item_ref.width() {
            continue;
        }
        let Some(neighbor_seg) = neighbor_ref.as_segment() else { continue };
        let test_seg = *neighbor_seg.seg();

        if ref_seg.contains_seg(&test_seg) {
            let n_a = world.find_joint_for(node, neighbor_ref.anchor(0), &neighbor_ref).expect("joint");
            let n_b = world.find_joint_for(node, neighbor_ref.anchor(1), &neighbor_ref).expect("joint");

            if (std::ptr::eq(n_a, joint) && n_b.link_count(world, -1) == 1)
                || (std::ptr::eq(n_b, joint) && n_a.link_count(world, -1) == 1)
            {
                cleanup.insert(neighbor);
            }
        } else if test_seg.contains_seg(&ref_seg) {
            let a_a = world.find_joint_for(node, item_ref.anchor(0), &item_ref).expect("joint");
            let a_b = world.find_joint_for(node, item_ref.anchor(1), &item_ref).expect("joint");

            if (std::ptr::eq(a_a, joint) && a_b.link_count(world, -1) == 1)
                || (std::ptr::eq(a_b, joint) && a_a.link_count(world, -1) == 1)
            {
                cleanup.insert(item);
                return;
            }
        }
    }
}
