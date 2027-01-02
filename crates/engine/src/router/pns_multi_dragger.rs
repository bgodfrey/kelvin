// Port of KiCad 10.0.8 pcbnew/router/pns_multi_dragger.h and pns_multi_dragger.cpp.

use std::collections::BTreeSet;

use crate::geom::direction45::{AngleType, Direction45};
use crate::geom::seg::Seg;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::util::sign;
use crate::geom::V2;

use super::pns_algo_base::AlgoCtx;
use super::pns_item::{ItemId, ItemRef, NetHandle, ANY_T, ARC_T, SEGMENT_T, VIA_T};
use super::pns_itemset::ItemSet;
use super::pns_line::Line;
use super::pns_link_holder::LinkHolder;
use super::pns_node::{CollisionSearchContext, CollisionSearchOptions, NodeId, World};
use super::pns_router::{commit_routing, DM_CORNER, DM_SEGMENT};
use super::pns_routing_settings::{PnsMode, RoutingSettings};
use super::pns_shove::{Shove, ShoveStatus, SHP_DONT_LOCK_ENDPOINTS, SHP_DONT_OPTIMIZE, SHP_SHOVE};
use super::pns_via_group::ViaGroup;
use super::pns_walkaround::{WalkPolicy, Walkaround, WalkaroundStatus};

#[derive(Clone, Default)]
struct MDragLine {
    is_strict: bool,
    is_corner: bool,
    is_draggable: bool,
    leader_seg_index: i32,
    corner_is_last: bool,
    original_line: Line,
    pre_drag_line: Line,
    dragged_line: Line,
    drag_ok: bool,
    is_primary_line: bool,
    mid_seg: Seg,
    drag_dist: i32,
    corner_distance: i32,
    leader_seg_distance: i32,
    mdrag_index: i32,
    loose_start: bool,
    loose_end: bool,
}

#[derive(Default)]
struct PostureState {
    primary_pre_drag: Option<Line>,
    primary_dragged: Option<Line>,
    last_pre_drag: Seg,
    primary_dir: Direction45,
    perp: V2,
    primary_last_seg_dir: Direction45,
    completed: Vec<MDragLine>,
}

struct WalkState {
    node: NodeId,
    total_length: i32,
    splits: usize,
    post_walk_lines: Vec<Line>,
    fail: bool,
}

pub struct MultiDragger {
    world: NodeId,
    drag_status: bool,
    drag_mode: i32,
    via_group: Option<ViaGroup>,
    mdrag_lines: Vec<MDragLine>,
    leader_segments: Vec<ItemId>,
    last_node: Option<NodeId>,
    orig_dragged_items: ItemSet,
    dragged_items: ItemSet,
    drag_start_point: V2,
    guide: Seg,
    shove: Option<Shove>,
}

fn clip_to_other_line(world: &World<'_>, node: NodeId, reference: &Line, clipped: &mut Line) -> bool {
    const CLIP_LENGTH_THRESHOLD: i32 = 100;

    let mut obstacles = BTreeSet::new();
    let options = CollisionSearchOptions::default();
    let mut ctx = CollisionSearchContext { obstacles: &mut obstacles, options: &options };

    let mut l = clipped.clone();
    let mut tightest = ShapeLineChain::new();

    let mut did_clip = false;
    let mut cur_l = l.line.length() as i32;
    let mut step = cur_l / 2 - 1;

    while step > CLIP_LENGTH_THRESHOLD {
        let mut sl_tmp = clipped.line.clone();
        let pclip = sl_tmp.point_along(cur_l);
        let idx = sl_tmp.split_at(pclip, false);
        sl_tmp = sl_tmp.slice(0, idx);

        l.set_shape(sl_tmp.clone());

        let probe = ItemRef::from(&l);

        if probe.collide_ctx(ItemRef::from(reference), world, node, probe.layer(), &mut ctx) {
            did_clip = true;
            cur_l -= step;
            step /= 2;
        } else {
            tightest = sl_tmp;

            if did_clip {
                cur_l += step;
                step /= 2;
            } else {
                break;
            }
        }
    }

    clipped.set_shape(tightest);

    did_clip
}

impl MultiDragger {
    pub fn vias_walk(world: &World<'_>, primitives: &ItemSet, mode: PnsMode) -> bool {
        mode != PnsMode::MarkObstacles && ViaGroup::collect(world, World::ROOT, primitives).is_some()
    }

    pub fn new(world: NodeId) -> MultiDragger {
        MultiDragger {
            world,
            drag_status: false,
            drag_mode: DM_CORNER,
            via_group: None,
            mdrag_lines: Vec::new(),
            leader_segments: Vec::new(),
            last_node: None,
            orig_dragged_items: ItemSet::new(),
            dragged_items: ItemSet::new(),
            drag_start_point: V2::ZERO,
            guide: Seg::default(),
            shove: None,
        }
    }

    pub fn set_world(&mut self, world: NodeId) {
        self.world = world;
    }

    pub fn start(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2, primitives: &ItemSet) -> bool {
        self.last_node = None;
        self.drag_status = false;
        self.drag_start_point = p;

        if primitives.empty() {
            return false;
        }

        if primitives.count(ctx.world, VIA_T) == primitives.size() {
            self.via_group = ViaGroup::collect(ctx.world, self.world, primitives);
            return self.via_group.is_some();
        }

        self.mdrag_lines.clear();

        for litem in primitives.items.iter().filter_map(|e| e.stored()) {
            if self.mdrag_lines.iter().any(|l| l.original_line.contains_link(litem)) {
                continue;
            }

            let l = MDragLine {
                original_line: ctx.world.assemble_line(self.world, litem),
                is_draggable: true,
                leader_seg_index: -1,
                mdrag_index: self.mdrag_lines.len() as i32,
                ..MDragLine::default()
            };
            self.mdrag_lines.push(l);
        }

        let mut any_strict_corners_found = false;
        let mut any_strict_mid_segs_found = false;

        for l in &mut self.mdrag_lines {
            let thr = l.original_line.width() / 2;

            let orig_first = l.original_line.line.cpoint(0);
            let dist_first = (orig_first - p).euclidean_norm();

            let orig_last = l.original_line.line.clast_point();
            let dist_last = (orig_last - p).euclidean_norm();

            l.corner_distance = dist_first.min(dist_last);

            let ilast = primitives.find_vertex(ctx.world, orig_last).is_some();
            let ifirst = primitives.find_vertex(ctx.world, orig_first).is_some();

            let take_first = if ilast && ifirst { dist_first < dist_last } else { ifirst };

            if ifirst || ilast {
                l.is_corner = true;

                if take_first {
                    l.corner_is_last = false;
                    l.leader_seg_index = 0;
                    l.corner_distance = dist_first;
                } else {
                    l.corner_is_last = true;
                    l.leader_seg_index = l.original_line.segment_count() - 1;
                    l.corner_distance = dist_last;
                }

                if (if take_first { dist_first } else { dist_last }) <= thr {
                    l.is_strict = true;
                    l.corner_distance = 0;
                }
            }

            for (lidx, &link) in l.original_line.links().iter().enumerate() {
                let item = ctx.world.item(link);

                if item.kind() != SEGMENT_T || !primitives.contains(link) {
                    continue;
                }

                let seg = *item.as_segment().expect("a segment link").seg();
                let d = seg.distance(p);

                l.mid_seg = seg;
                l.leader_seg_index = lidx as i32;
                l.leader_seg_distance = d + thr;

                if d < thr && !l.is_strict {
                    l.is_corner = false;
                    l.is_strict = true;
                    l.leader_seg_distance = 0;
                }
            }

            if l.is_strict {
                any_strict_corners_found |= l.is_corner;
                any_strict_mid_segs_found |= !l.is_corner;
            }
        }

        if any_strict_corners_found {
            self.drag_mode = DM_CORNER;
        } else if any_strict_mid_segs_found {
            self.drag_mode = DM_SEGMENT;
        } else {
            let mut min_lead_seg_dist = i32::MAX;
            let mut min_corner_dist = i32::MAX;
            let mut best_seg = None;
            let mut best_corner = None;

            for (i, l) in self.mdrag_lines.iter().enumerate() {
                if l.corner_distance < min_corner_dist {
                    min_corner_dist = l.corner_distance;
                    best_corner = Some(i);
                }

                if l.leader_seg_distance < min_lead_seg_dist {
                    min_lead_seg_dist = l.leader_seg_distance;
                    best_seg = Some(i);
                }
            }

            let primary = match (best_corner, best_seg) {
                (Some(corner), Some(_)) if min_corner_dist < min_lead_seg_dist => {
                    self.drag_mode = DM_CORNER;
                    corner
                }
                (_, Some(seg)) => {
                    self.drag_mode = DM_SEGMENT;
                    seg
                }
                (Some(corner), None) => {
                    self.drag_mode = DM_CORNER;
                    corner
                }
                (None, None) => return false,
            };

            self.mdrag_lines[primary].is_primary_line = true;
        }

        if self.drag_mode == DM_CORNER {
            for l in &mut self.mdrag_lines {
                if !l.corner_is_last {
                    l.original_line.reverse();
                    l.corner_is_last = true;
                }

                let Some(jt) =
                    ctx.world.find_joint_for(self.world, l.original_line.clast_point(), &ItemRef::from(&l.original_line))
                else {
                    self.drag_mode = DM_SEGMENT;
                    break;
                };

                if !jt.is_trivial_endpoint(ctx.world) {
                    self.drag_mode = DM_SEGMENT;
                }
            }
        }

        for l in &mut self.mdrag_lines {
            l.loose_start = Self::is_loose_end(ctx.world, self.world, &l.original_line, l.original_line.cpoint(0));
            l.loose_end = Self::is_loose_end(ctx.world, self.world, &l.original_line, l.original_line.clast_point());
        }

        if any_strict_corners_found || any_strict_mid_segs_found {
            if let Some(l) = self.mdrag_lines.iter_mut().find(|l| l.is_strict) {
                l.is_primary_line = true;
            }
        }

        self.orig_dragged_items = primitives.clone();

        if ctx.settings.mode().can_shove() {
            let pre_shove_node = ctx.world.branch(self.world);

            for l in &mut self.mdrag_lines {
                ctx.world.remove_line(pre_shove_node, &mut l.original_line);
            }

            let mut shove = Shove::new(pre_shove_node);
            shove.set_default_shove_policy(SHP_SHOVE | SHP_DONT_LOCK_ENDPOINTS);
            self.shove = Some(shove);
        }

        true
    }

    pub fn set_mode(&mut self, _mode: i32) {}

    pub fn mode(&self) -> i32 {
        DM_CORNER
    }

    pub fn get_last_committed_leader_segments(&self) -> Vec<ItemId> {
        self.leader_segments.clone()
    }

    pub fn get_force_mark_obstacles_mode(&self, _drag_status: &mut bool) -> bool {
        false
    }

    pub fn current_nets(&self) -> Vec<NetHandle> {
        if let Some(group) = &self.via_group {
            return group.vias.iter().map(|(_, via)| via.net).filter(|net| !net.is_null()).collect::<BTreeSet<_>>().into_iter().collect();
        }
        let unique_nets: BTreeSet<NetHandle> =
            self.mdrag_lines.iter().map(|l| l.dragged_line.base.net).filter(|net| !net.is_null()).collect();

        unique_nets.into_iter().collect()
    }

    pub fn fix_route(&mut self, ctx: &mut AlgoCtx<'_, '_>, _force_commit: bool) -> bool {
        let node = self.current_node();

        if !self.drag_status && (self.via_group.is_some() || !ctx.settings.allow_drc_violations()) {
            return false;
        }

        commit_routing(ctx.world, node);
        true
    }

    fn try_walkaround(ctx: &AlgoCtx<'_, '_>, node: NodeId, orig: &Line, policy: WalkPolicy) -> Option<Line> {
        let mut walkaround = Walkaround::new(node, ctx.settings);
        walkaround.set_solids_only(false);
        walkaround.set_iteration_limit(ctx.settings.walkaround_iteration_limit);
        walkaround.set_length_limit(true, 3.0);
        walkaround.set_allowed_policies(&[policy]);

        let wr = walkaround.route(ctx.world, ctx.settings, orig);
        let policy = policy as usize;

        (wr.status[policy] == WalkaroundStatus::Done).then(|| wr.lines[policy].clone())
    }

    fn is_loose_end(world: &World<'_>, node: NodeId, line: &Line, p: V2) -> bool {
        let Some(jt) = world.find_joint_for(node, p, &ItemRef::from(line)) else {
            return false;
        };

        if !jt.is_trivial_endpoint(world) {
            return false;
        }

        for id in world.hit_test(node, p).items.iter().filter_map(|e| e.stored()) {
            let item = world.item(id);

            if !item.layers().overlaps(&line.base.layers) {
                continue;
            }

            if item.of_kind(SEGMENT_T | ARC_T) && line.contains_link(id) {
                continue;
            }

            return false;
        }

        true
    }

    fn find_new_leader_segment(&self, l: &MDragLine) -> i32 {
        let orig_leader = l.pre_drag_line.csegment(l.leader_seg_index);
        let orig_leader_dir = Direction45::from_seg(&orig_leader, false);

        for i in 0..l.dragged_line.segment_count() {
            let cur_seg = l.dragged_line.csegment(i);
            let cur_dir = Direction45::from_seg(&cur_seg, false);

            if let Some(ip) = cur_seg.intersect_lines(&self.guide) {
                if cur_seg.contains(ip) && (cur_dir == orig_leader_dir || cur_dir == orig_leader_dir.opposite()) {
                    return i;
                }
            }
        }

        -1
    }

    fn restore_leader_segments(&mut self, completed: &[MDragLine]) {
        self.leader_segments.clear();

        for l in completed.iter().filter(|l| l.drag_ok) {
            if self.drag_mode == DM_CORNER {
                if l.dragged_line.link_count() > 0 {
                    self.leader_segments.push(l.dragged_line.get_link(-1));
                }
            } else {
                let new_leader_idx = self.find_new_leader_segment(l);

                if new_leader_idx >= 0 && new_leader_idx < l.dragged_line.link_count() {
                    self.leader_segments.push(l.dragged_line.get_link(new_leader_idx));
                }
            }
        }
    }

    fn runs_backwards(completed: &[MDragLine], drag_mode: i32, idx: usize) -> bool {
        let direction = |l: &MDragLine| -> V2 {
            let chain = &l.pre_drag_line.line;
            let seg = if drag_mode == DM_CORNER { chain.segment_count() - 1 } else { l.leader_seg_index };

            if seg < 0 || seg >= chain.segment_count() {
                return chain.clast_point() - chain.cpoint(0);
            }

            let seg = chain.csegment(seg);

            seg.b - seg.a
        };

        let a = direction(&completed[idx]);
        let b = direction(&completed[0]);

        let dot = a.x as i64 * b.x as i64 + a.y as i64 * b.y as i64;

        dot < 0
    }

    fn items_between(
        world: &World<'_>,
        node: NodeId,
        completed: &[MDragLine],
        drag_mode: i32,
        first: &Line,
        second: &Line,
    ) -> BTreeSet<(i32, i32)> {
        let mut area = first.line.clone();

        if Self::runs_backwards(completed, drag_mode, 1) {
            area.append_chain(&second.line);
        } else {
            area.append_chain(&second.line.reverse());
        }

        area.set_closed(true);

        let net_first = first.base.net;
        let net_second = second.base.net;

        world
            .query_joints(node, &area.bbox(0), first.base.layers, ANY_T)
            .into_iter()
            .filter(|jt| jt.net() != net_first && jt.net() != net_second)
            .filter(|jt| area.point_inside(jt.pos(), 0, false) && !area.point_on_edge(jt.pos(), 1))
            .map(|jt| (jt.pos().x, jt.pos().y))
            .collect()
    }

    fn consider(ctx: &mut AlgoCtx<'_, '_>, best: &mut Option<WalkState>, state: WalkState) {
        let better =
            !state.fail && best.as_ref().is_none_or(|b| (state.splits, state.total_length) < (b.splits, b.total_length));

        if better {
            if let Some(previous) = best.replace(state) {
                ctx.world.delete_node(previous.node);
            }
        } else {
            ctx.world.delete_node(state.node);
        }
    }

    fn walk_all(
        ctx: &mut AlgoCtx<'_, '_>,
        pre_walk_node: NodeId,
        completed: &[MDragLine],
        drag_mode: i32,
        between_before: Option<&BTreeSet<(i32, i32)>>,
        reverse_order: bool,
        same_side: i32,
    ) -> WalkState {
        let n = completed.len();
        let mut state = WalkState {
            node: ctx.world.branch(pre_walk_node),
            total_length: 0,
            splits: 0,
            post_walk_lines: vec![Line::default(); n],
            fail: false,
        };

        for i in 0..n {
            let lidx = if reverse_order { n - 1 - i } else { i };
            let l = &completed[lidx];

            let mut policy = WalkPolicy::Shortest;

            if same_side != 0 {
                let cw = (same_side > 0) != Self::runs_backwards(completed, drag_mode, lidx);
                policy = if cw { WalkPolicy::Cw } else { WalkPolicy::Ccw };
            }

            let Some(mut walk) = MultiDragger::try_walkaround(ctx, state.node, &l.dragged_line, policy) else {
                state.fail = true;
                return state;
            };

            ctx.world.add_line(state.node, &mut walk, false);
            state.total_length = (state.total_length as i64 + walk.line.length() - l.dragged_line.line.length()) as i32;
            state.post_walk_lines[lidx] = walk;
        }

        if let Some(before) = between_before {
            let now = Self::items_between(
                ctx.world,
                state.node,
                completed,
                drag_mode,
                &state.post_walk_lines[0],
                &state.post_walk_lines[1],
            );

            state.splits = now.iter().filter(|pos| !before.contains(*pos)).count();
        }

        state
    }

    fn multidrag_walkaround(&mut self, ctx: &mut AlgoCtx<'_, '_>, completed: &mut [MDragLine]) -> bool {
        if let Some(last) = self.last_node.take() {
            ctx.world.delete_node(last);
        }

        completed.sort_by_key(|l| l.drag_dist);

        let pre_walk_node = ctx.world.branch(self.world);

        for l in completed.iter_mut() {
            ctx.world.remove_line(pre_walk_node, &mut l.original_line);
        }

        let is_diff_pair = completed.len() == 2
            && !completed[0].dragged_line.base.net.is_null()
            && ctx
                .world
                .get_rule_resolver()
                .is_some_and(|resolver| resolver.dp_coupled_net(completed[0].dragged_line.base.net) == completed[1].dragged_line.base.net);

        let between_before = is_diff_pair.then(|| {
            Self::items_between(
                ctx.world,
                self.world,
                completed,
                self.drag_mode,
                &completed[0].original_line,
                &completed[1].original_line,
            )
        });

        let mut best: Option<WalkState> = None;

        if is_diff_pair {
            for side in [1, -1] {
                for reverse_order in [false, true] {
                    let state = Self::walk_all(ctx, pre_walk_node, completed, self.drag_mode, between_before.as_ref(), reverse_order, side);
                    Self::consider(ctx, &mut best, state);
                }
            }
        }

        if best.as_ref().is_none_or(|b| b.splits > 0) {
            for reverse_order in [true, false] {
                let state = Self::walk_all(ctx, pre_walk_node, completed, self.drag_mode, between_before.as_ref(), reverse_order, 0);
                Self::consider(ctx, &mut best, state);
            }
        }

        let Some(mut best) = best else {
            return false;
        };

        for (l, walk) in completed.iter_mut().zip(best.post_walk_lines.drain(..)) {
            l.dragged_line = walk;
        }

        self.last_node = Some(best.node);

        self.restore_leader_segments(completed);

        true
    }

    fn multidrag_mark_obstacles(&mut self, ctx: &mut AlgoCtx<'_, '_>, completed: &mut [MDragLine]) -> bool {
        if let Some(last) = self.last_node.take() {
            ctx.world.delete_node(last);
        }

        let last = ctx.world.branch(self.world);
        self.last_node = Some(last);

        for l1 in 0..completed.len() {
            for l2 in l1 + 1..completed.len() {
                let mut l2l = completed[l2].dragged_line.clone();

                if clip_to_other_line(ctx.world, last, &completed[l1].dragged_line, &mut l2l) {
                    completed[l2].dragged_line = l2l;
                }
            }
        }

        for l in completed.iter_mut() {
            ctx.world.remove_line(last, &mut l.original_line);
            ctx.world.add_line(last, &mut l.dragged_line, false);
        }

        self.restore_leader_segments(completed);

        true
    }

    fn multidrag_shove(&mut self, ctx: &mut AlgoCtx<'_, '_>, completed: &mut [MDragLine]) -> bool {
        if let Some(last) = self.last_node.take() {
            ctx.world.delete_node(last);
        }

        let Some(shove) = self.shove.as_mut() else {
            return false;
        };

        completed.sort_by_key(|l| l.drag_dist);

        shove.set_default_shove_policy(SHP_SHOVE);
        shove.clear_heads();

        for l in completed.iter() {
            shove.add_heads_line(ctx.world, &l.dragged_line, SHP_SHOVE | SHP_DONT_OPTIMIZE);
        }

        let status = shove.run(ctx);

        let last = ctx.world.branch(shove.current_node());
        self.last_node = Some(last);

        let completed_indices: BTreeSet<i32> = completed.iter().map(|cl| cl.mdrag_index).collect();

        for ml in self.mdrag_lines.iter().filter(|ml| !completed_indices.contains(&ml.mdrag_index)) {
            let mut preserved = ml.original_line.clone();
            preserved.clear_links();
            ctx.world.add_line(last, &mut preserved, false);
        }

        if status != ShoveStatus::Ok {
            return false;
        }

        for (i, l) in completed.iter_mut().enumerate() {
            if shove.heads_modified(i as i32) {
                l.dragged_line = shove.get_modified_head(i);
            }

            l.dragged_line.clear_links();

            ctx.world.add_line(last, &mut l.dragged_line, false);
        }

        self.restore_leader_segments(completed);

        true
    }

    fn try_posture(&mut self, settings: &RoutingSettings, variant: i32, p: V2, st: &mut PostureState) -> bool {
        let mut primary_line = None;

        for (i, l) in self.mdrag_lines.iter_mut().enumerate() {
            l.drag_ok = false;
            l.pre_drag_line = l.original_line.clone();

            if l.is_primary_line {
                let mut dragged = l.original_line.clone();
                dragged.clear_links();
                st.primary_dragged = Some(dragged);
                st.primary_pre_drag = Some(l.original_line.clone());
                primary_line = Some(i);
            }
        }

        let primary_line = primary_line.expect("a multidrag has a primary line");
        let primary_pre_drag = st.primary_pre_drag.as_mut().expect("a primary pre-drag line");
        let primary_dragged = st.primary_dragged.as_mut().expect("a primary dragged line");

        if variant == 1 && primary_pre_drag.point_count() > 2 {
            primary_pre_drag.line.remove(-1, -1);
            primary_dragged.line.remove(-1, -1);

            for l in &mut self.mdrag_lines {
                l.pre_drag_line.line.remove(-1, -1);
            }
        }

        st.completed.clear();

        let snap_threshold = if settings.smooth_dragged_segments { primary_dragged.width() / 4 } else { 0 };

        if self.drag_mode == DM_CORNER {
            st.last_pre_drag = primary_pre_drag.csegment(-1);
            st.primary_dir = Direction45::from_seg(&st.last_pre_drag, false);

            primary_dragged.set_snap_threshhold(snap_threshold);
            let corner = primary_dragged.point_count() - 1;
            primary_dragged.drag_corner(p, corner, false, Direction45::default());

            if primary_dragged.segment_count() == 0 {
                return false;
            }

            let mut last_prim_drag = primary_dragged.csegment(-1);

            if variant == 2 {
                last_prim_drag = st.last_pre_drag;
            }

            let last_seg = primary_dragged.csegment(-1);

            if Direction45::from_seg(&last_seg, false) != st.primary_dir && last_seg.length() < primary_dragged.width() {
                last_prim_drag = st.last_pre_drag;
            }

            st.perp = (last_prim_drag.b - last_prim_drag.a).perpendicular();
            st.primary_last_seg_dir = Direction45::from_seg(&last_prim_drag, false);
        } else {
            let leader_seg_index = self.mdrag_lines[primary_line].leader_seg_index;
            let mid_seg = self.mdrag_lines[primary_line].mid_seg;

            st.last_pre_drag = primary_dragged.csegment(leader_seg_index);
            primary_dragged.set_snap_threshhold(snap_threshold);
            let (loose_start, loose_end) = (self.mdrag_lines[primary_line].loose_start, self.mdrag_lines[primary_line].loose_end);
            primary_dragged.drag_segment(p, leader_seg_index, false, loose_start, loose_end);
            st.perp = (mid_seg.b - mid_seg.a).perpendicular();
            self.guide = Seg::new(p, p + st.perp);
        }

        let primary_dragged = primary_dragged.clone();

        self.leader_segments = self.orig_dragged_items.items.iter().filter_map(|e| e.stored()).collect();
        self.dragged_items.clear();

        for l in &mut self.mdrag_lines {
            if l.is_draggable {
                l.drag_ok = false;

                if l.pre_drag_line.segment_count() >= 1 {
                    if self.drag_mode == DM_CORNER {
                        let parallel_dir = Direction45::from_seg(&l.pre_drag_line.csegment(-1), false);
                        let lead_angle = st.primary_dir.angle(&parallel_dir);

                        if matches!(lead_angle, AngleType::Obtuse | AngleType::Right | AngleType::Straight) {
                            let dist = st.last_pre_drag.line_distance(l.pre_drag_line.clast_point(), true);
                            let projected = p + st.perp.resize(dist);

                            let mut parallel_dragged = l.pre_drag_line.clone();
                            parallel_dragged.clear_links();

                            let corner = parallel_dragged.point_count() - 1;
                            parallel_dragged.drag_corner(projected, corner, false, st.primary_last_seg_dir);

                            if parallel_dragged.segment_count() < 1 {
                                continue;
                            }

                            l.drag_ok = true;

                            if !l.is_primary_line {
                                l.dragged_line = parallel_dragged.clone();
                                st.completed.push(l.clone());
                                self.dragged_items.add_line(&parallel_dragged);
                            }
                        }
                    } else if self.drag_mode == DM_SEGMENT {
                        let ref_dir = Direction45::from_seg(&st.last_pre_drag, false);
                        let cur_dir = Direction45::from_seg(&l.mid_seg, false);
                        let ang = ref_dir.angle(&cur_dir) as i32;

                        if ang & (AngleType::HalfFull as i32 | AngleType::Straight as i32) != 0 {
                            let dist =
                                st.last_pre_drag.line_distance(l.pre_drag_line.cpoint(l.leader_seg_index), true);
                            let projected = p + st.perp.resize(dist);

                            let sperp = Seg::new(p, p + st.perp.resize(10000000));
                            let start_proj = sperp.line_project(self.drag_start_point);

                            let v = projected - start_proj;
                            l.drag_dist = v.euclidean_norm() * sign(v.dot(st.perp));
                            l.drag_ok = true;

                            if !l.is_primary_line {
                                l.dragged_line = l.pre_drag_line.clone();
                                l.dragged_line.clear_links();
                                l.dragged_line.set_snap_threshhold(snap_threshold);
                                l.dragged_line.drag_segment(projected, l.leader_seg_index, false, l.loose_start, l.loose_end);
                                st.completed.push(l.clone());
                            }
                        }
                    }
                }
            }

            if l.is_primary_line {
                l.dragged_line = primary_dragged.clone();
                l.drag_ok = true;
                st.completed.push(l.clone());
            }
        }

        if self.drag_mode == DM_SEGMENT {
            return true;
        }

        for l in &st.completed {
            if !l.drag_ok && variant < 2 {
                return false;
            }

            if l.is_primary_line {
                continue;
            }

            if l.dragged_line.segment_count() < 1 {
                return false;
            }

            if Direction45::from_seg(&l.dragged_line.csegment(-1), false) != st.primary_last_seg_dir {
                return false;
            }
        }

        true
    }

    pub fn drag(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2) -> bool {
        if let Some(group) = &self.via_group {
            self.dragged_items.clear();
            self.drag_status = false;
            if let Some(previous) = self.last_node.take() {
                ctx.world.delete_node(previous);
            }
            if p == self.drag_start_point {
                return true;
            }
            let node = ctx.world.branch(self.world);
            let Some(moved) = group.place(ctx.world, node, p - self.drag_start_point) else {
                ctx.world.delete_node(node);
                return false;
            };
            self.dragged_items = moved;
            self.last_node = Some(node);
            self.drag_status = true;
            return true;
        }

        let mut st = PostureState::default();

        for variant in 0..3 {
            if self.try_posture(ctx.settings, variant, p, &mut st) {
                break;
            }
        }

        let mut completed = std::mem::take(&mut st.completed);

        self.drag_status = match ctx.settings.mode() {
            PnsMode::Walkaround => self.multidrag_walkaround(ctx, &mut completed),
            PnsMode::Shove | PnsMode::HugThenShove => self.multidrag_shove(ctx, &mut completed),
            PnsMode::MarkObstacles => self.multidrag_mark_obstacles(ctx, &mut completed),
        };

        self.drag_status
    }

    pub fn current_node(&self) -> NodeId {
        self.last_node.unwrap_or(self.world)
    }

    pub fn traces(&self) -> ItemSet {
        self.dragged_items.clone()
    }

    pub fn current_layer(&self) -> i32 {
        0
    }
}
