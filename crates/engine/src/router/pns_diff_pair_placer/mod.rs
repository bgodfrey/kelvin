// Port of KiCad 10.0.8 pcbnew/router/pns_diff_pair_placer.h and pns_diff_pair_placer.cpp.

mod hug;

use std::collections::BTreeSet;

use crate::geom::direction45::{AngleType, Direction45};
use crate::geom::seg::Seg;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::V2;
use crate::settings::layer_ids::{B_CU, F_CU};

use super::pns_algo_base::AlgoCtx;
use super::pns_diff_pair::{DiffPair, DpGateways, DpPrimitivePair};
use super::pns_item::{ItemId, ItemKey, ItemRef, NetHandle, ANY_T, ARC_T, LINE_T, SEGMENT_T, SOLID_T, VIA_T};
use super::pns_itemset::ItemSet;
use super::pns_layerset::PnsLayerRange;
use super::pns_node::{NodeId, World};
use super::pns_optimizer::Optimizer;
use super::pns_router::commit_routing;
use super::pns_routing_settings::{PnsMode, RoutingSettings};
use super::pns_shove::{Shove, ShoveStatus, SHP_DEFAULT};
use super::pns_sizes_settings::SizesSettings;
use super::pns_topology::Topology;
use super::pns_utils::HULL_MARGIN;
use super::pns_via::{Via, ViaType};
use super::pns_walkaround::{WalkPolicy, Walkaround, WalkaroundStatus};

pub struct DiffPairPlacer {
    chained_placement: bool,
    initial_diagonal: bool,
    start_diagonal: bool,
    fit_ok: bool,
    net_p: NetHandle,
    net_n: NetHandle,
    start: DpPrimitivePair,
    prev_pair: Option<DpPrimitivePair>,
    world: Option<NodeId>,
    shove: Option<Shove>,
    current_node: Option<NodeId>,
    last_node: Option<NodeId>,
    last_fix_node: Option<NodeId>,
    sizes: SizesSettings,
    placing_via: bool,
    current_layer: i32,
    ortho_mode: bool,
    snap_on_target: bool,
    current_end: V2,
    current_start: V2,
    current_trace: DiffPair,
    current_trace_ok: bool,
    head_fitted: bool,
    pending_hug: bool,
    current_end_item: Option<ItemId>,
    idle: bool,
    has_fixed_anything: bool,
}

impl Default for DiffPairPlacer {
    fn default() -> DiffPairPlacer {
        DiffPairPlacer::new()
    }
}

impl DiffPairPlacer {
    pub fn new() -> DiffPairPlacer {
        DiffPairPlacer {
            chained_placement: false,
            initial_diagonal: false,
            start_diagonal: false,
            fit_ok: false,
            net_p: NetHandle::NULL,
            net_n: NetHandle::NULL,
            start: DpPrimitivePair::default(),
            prev_pair: None,
            world: None,
            shove: None,
            current_node: None,
            last_node: None,
            last_fix_node: None,
            sizes: SizesSettings::default(),
            placing_via: false,
            current_layer: 0,
            ortho_mode: false,
            snap_on_target: false,
            current_end: V2::ZERO,
            current_start: V2::ZERO,
            current_trace: DiffPair::default(),
            current_trace_ok: false,
            head_fitted: false,
            pending_hug: false,
            current_end_item: None,
            idle: true,
            has_fixed_anything: false,
        }
    }

    fn node(&self) -> NodeId {
        self.current_node.expect("diff pair placer has no current node")
    }

    fn shove(&mut self) -> &mut Shove {
        self.shove.as_mut().expect("diff pair placer has no shove")
    }

    fn make_via(&self, world: &World<'_>, p: V2, net: NetHandle) -> Via {
        let iface = world.iface().expect("diff pair placer needs a router interface");
        let through = self.sizes.via_type == ViaType::Through;
        let start = if through { iface.get_pns_layer_from_board_layer(F_CU) } else { self.sizes.get_layer_top() };
        let end = if through { iface.get_pns_layer_from_board_layer(B_CU) } else { self.sizes.get_layer_bottom() };

        let layers = PnsLayerRange::new(start, end);
        Via::new(p, layers, self.sizes.via_diameter, self.sizes.via_drill, net, self.sizes.via_type)
    }

    pub fn set_ortho_mode(&mut self, ctx: &mut AlgoCtx<'_, '_>, ortho_mode: bool) {
        self.ortho_mode = ortho_mode;
        if !self.idle {
            self.move_to(ctx, self.current_end, None);
        }
    }

    pub fn toggle_via(&mut self, ctx: &mut AlgoCtx<'_, '_>, enabled: bool) -> bool {
        self.placing_via = enabled;
        if !self.idle {
            self.move_to(ctx, self.current_end, None);
        }
        true
    }

    fn rh_mark_obstacles(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2) -> bool {
        if !self.route_head(ctx, p) {
            return false;
        }

        let node = self.node();
        let line_p = self.current_trace.pline().clone();
        let line_n = self.current_trace.nline().clone();
        let coll_p = ctx.world.check_colliding(node, ItemRef::from(&line_p), ANY_T).is_some();
        let coll_n = ctx.world.check_colliding(node, ItemRef::from(&line_n), ANY_T).is_some();

        self.fit_ok = !(coll_p || coll_n);
        self.fit_ok
    }

    fn propagate_dp_head_forces(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2) -> Option<V2> {
        let world: &World<'_> = ctx.world;
        let mut virt_head = self.make_via(world, p, NetHandle::NULL);

        if self.placing_via {
            let diameter = self.via_gap() + 2 * virt_head.diameter(0);
            virt_head.set_diameter(0, diameter);
        } else {
            virt_head.base.set_layer(self.current_layer);
            virt_head.set_diameter(0, self.sizes.diff_pair_gap + 2 * self.sizes.diff_pair_width);
        }

        let mut solids_only = true;

        if ctx.settings.mode() == PnsMode::MarkObstacles {
            return Some(p);
        } else if ctx.settings.mode() == PnsMode::Walkaround {
            solids_only = false;
        }

        let max_iter = 40;
        let mut iter = 0;
        let mut collided = false;
        let mut force = V2::ZERO;
        let mut handled: BTreeSet<ItemKey> = BTreeSet::new();
        let node = self.node();
        let line_p = self.current_trace.pline().clone();

        while iter < max_iter {
            let virt_ref = ItemRef::from(&virt_head);
            let Some(obs) = world.check_colliding(node, virt_ref, if solids_only { SOLID_T } else { ANY_T }) else {
                break;
            };
            if handled.contains(&obs.item) {
                break;
            }

            let obs_item = world.resolve(obs.item, virt_ref);
            let clearance = world.get_clearance(obs_item, ItemRef::from(&line_p), false);
            let mut layer_force = V2::ZERO;
            collided = false;

            for via_layer in virt_ref.relevant_shape_layers(&obs_item) {
                let obs_shape = obs_item.shape(via_layer).expect("obstacle shape");
                let virt_shape = virt_ref.shape(via_layer).expect("virtual via shape");
                collided |= obs_shape.collide_mtv(&virt_shape, clearance, Some(&mut layer_force));

                if layer_force.squared_euclidean_norm() > force.squared_euclidean_norm() {
                    force = layer_force;
                }
            }

            if collided {
                let pos = virt_head.pos;
                virt_head.set_pos(pos + force);
            }

            handled.insert(obs.item);
            iter += 1;
        }

        let succeeded = !collided || iter != max_iter;

        if succeeded {
            return Some(p + force);
        }

        None
    }

    fn attempt_walk(
        &self,
        world: &World<'_>,
        settings: &RoutingSettings,
        node: NodeId,
        current: &mut DiffPair,
        walk: &mut DiffPair,
        p_first: bool,
        _wind_cw: bool,
        solids_only: bool,
    ) -> bool {
        let mut walkaround = Walkaround::new(node, settings);
        walkaround.set_solids_only(solids_only);
        walkaround.set_iteration_limit(settings.walkaround_iteration_limit);
        walkaround.set_allowed_policies(&[WalkPolicy::Shortest]);

        let mut shove = Shove::new(node);

        walk.assign(current);

        let mut iter = 0;
        let mut cur = DiffPair::default();
        cur.assign(current);

        let mut current_is_p = p_first;
        let mask = if solids_only { SOLID_T } else { ANY_T };
        let shortest = WalkPolicy::Shortest as usize;

        loop {
            let pre_walk = if current_is_p { cur.pline().clone() } else { cur.nline().clone() };
            let pre_shove = if current_is_p { cur.nline().clone() } else { cur.pline().clone() };

            if world.check_colliding(node, ItemRef::from(&pre_walk), mask).is_none() {
                current_is_p = !current_is_p;

                if world.check_colliding(node, ItemRef::from(&pre_shove), mask).is_none() {
                    break;
                }
                if iter < 3 {
                    continue;
                }
                break;
            }

            let wf1 = walkaround.route(world, settings, &pre_walk);

            if wf1.status[shortest] != WalkaroundStatus::Done {
                return false;
            }

            let mut post_walk = wf1.lines[shortest].clone();

            let mut post_shove = pre_shove.clone();

            shove.force_clearance(true, cur.gap() - 2 * HULL_MARGIN);

            let sh1 = shove.shove_obstacle_line(world, &post_walk, &pre_shove, &mut post_shove);

            if !sh1 {
                return false;
            }

            post_walk.line.simplify(0);
            post_shove.line.simplify(0);

            cur.set_shape(post_walk.line.clone(), post_shove.line.clone(), !current_is_p);

            current_is_p = !current_is_p;

            if world.check_colliding(node, ItemRef::from(&post_shove), mask).is_none() {
                break;
            }

            iter += 1;
            if iter >= 3 {
                break;
            }
        }

        if iter == 3 {
            return false;
        }

        walk.set_shape(cur.cp().clone(), cur.cn().clone(), false);
        true
    }

    fn try_walk_dp(&self, ctx: &mut AlgoCtx<'_, '_>, node: NodeId, pair: &mut DiffPair, solids_only: bool) -> bool {
        let mut best = None;
        let mut best_score = 100000000000000.0_f64;

        for attempt in 0..=3 {
            let mut p = DiffPair::default();
            let tmp = ctx.world.branch(self.node());

            let pfirst = attempt & 1 != 0;
            let wind_cw = attempt & 2 != 0;

            if self.attempt_walk(ctx.world, ctx.settings, tmp, pair, &mut p, pfirst, wind_cw, solids_only) {
                let cl = 1.0 + p.coupled_length();
                let skew = p.skew();

                let score = cl + skew.abs() * 3.0;

                if score < best_score {
                    best_score = score;
                    best = Some(p);
                }
            }

            ctx.world.delete_node(tmp);
        }

        if let Some(best) = best {
            let optimizer = Optimizer::new(node, ctx.settings.get_corner_mode());

            pair.set_shape_from(&best);
            optimizer.optimize_diff_pair(ctx.world, pair);

            return true;
        }

        false
    }

    fn rh_walk_only(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2) -> bool {
        if !self.route_head(ctx, p) {
            return false;
        }

        let node = self.node();
        let mut trace = std::mem::take(&mut self.current_trace);
        self.fit_ok = self.try_walk_dp(ctx, node, &mut trace, false);
        self.current_trace = trace;

        self.fit_ok
    }

    fn route(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2) -> bool {
        match ctx.settings.mode() {
            PnsMode::MarkObstacles => self.rh_mark_obstacles(ctx, p),
            PnsMode::Walkaround => self.rh_walk_only(ctx, p),
            PnsMode::HugThenShove => self.rh_hug_then_shove(ctx, p),
            PnsMode::Shove => self.rh_shove_only(ctx, p),
        }
    }

    fn rh_shove_only(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2) -> bool {
        self.current_node = Some(self.shove().current_node());

        let ok = self.route_head(ctx, p);

        self.fit_ok = false;

        if !ok {
            return false;
        }

        let node = self.node();
        let mut trace = std::mem::take(&mut self.current_trace);
        let walked = self.try_walk_dp(ctx, node, &mut trace, true);
        self.current_trace = trace;
        if !walked {
            return false;
        }

        let mut p_line = self.current_trace.pline().clone();
        let mut n_line = self.current_trace.nline().clone();

        let shove = self.shove.as_mut().expect("diff pair placer has no shove");
        shove.clear_heads();
        shove.add_heads_line(ctx.world, &p_line, SHP_DEFAULT);
        shove.add_heads_line(ctx.world, &n_line, SHP_DEFAULT);

        let status = shove.run(ctx);

        self.current_node = Some(self.shove().current_node());

        if status == ShoveStatus::Ok {
            self.current_node = Some(self.shove().current_node());

            if self.shove().heads_modified(0) {
                p_line = self.shove().get_modified_head(0);
            }

            if self.shove().heads_modified(1) {
                n_line = self.shove().get_modified_head(1);
            }

            self.current_trace.set_shape(p_line.line.clone(), n_line.line.clone(), false);

            let node = self.node();
            if ctx.world.check_colliding(node, ItemRef::from(&p_line), ANY_T).is_none()
                && ctx.world.check_colliding(node, ItemRef::from(&n_line), ANY_T).is_none()
            {
                self.fit_ok = true;
            }
        } else {
            self.current_trace.set_shape(p_line.line.clone(), n_line.line.clone(), false);
        }

        self.fit_ok
    }

    pub fn traces(&mut self) -> ItemSet {
        let mut t = ItemSet::new();
        t.add_line(self.current_trace.pline());
        t.add_line(self.current_trace.nline());
        t
    }

    pub fn flip_posture(&mut self, ctx: &mut AlgoCtx<'_, '_>) {
        self.start_diagonal = !self.start_diagonal;

        if !self.idle {
            self.move_to(ctx, self.current_end, None);
        }
    }

    pub fn current_node(&self, _loops_removed: bool) -> Option<NodeId> {
        if self.last_node.is_some() {
            return self.last_node;
        }
        self.current_node
    }

    pub fn set_layer(&mut self, ctx: &mut AlgoCtx<'_, '_>, layer: i32) -> bool {
        if self.idle {
            self.current_layer = layer;
            return true;
        } else if self.chained_placement || self.prev_pair.is_none() {
            return false;
        }

        let prev_pair = self.prev_pair.as_ref().expect("checked above");
        let restart = match prev_pair.prim_p() {
            None => true,
            Some(prim_p) => prim_p.of_kind(VIA_T) && prim_p.layers().overlaps_layer(layer),
        };

        if restart {
            self.current_layer = layer;
            self.start = prev_pair.clone();
            self.init_placement(ctx);
            self.move_to(ctx, self.current_end, None);
            return true;
        }

        false
    }

    pub fn find_dp_primitive_pair(
        world: &World<'_>,
        node: NodeId,
        _p: V2,
        item: Option<ItemRef<'_>>,
        pair: &mut DpPrimitivePair,
        error_msg: Option<&mut String>,
    ) -> bool {
        let resolver = world.get_rule_resolver().expect("diff pair placer needs a rule resolver");
        let mut net_p = NetHandle::NULL;
        let mut net_n = NetHandle::NULL;

        let result = item.is_some_and(|item| resolver.dp_net_pair(item, &mut net_p, &mut net_n));

        let Some(item) = item.filter(|_| result) else {
            if let Some(msg) = error_msg {
                *msg = "Unable to find complementary differential pair nets. Make sure the names of the nets belonging to \
                        a differential pair end with either N/P or +/-."
                    .to_string();
            }
            return false;
        };

        let ref_net = item.net();
        let coupled_net = if ref_net == net_p { net_n } else { net_p };

        let ref_anchor = get_dangling_anchor(world, node, item);
        let prim_ref = item;

        let Some(ref_anchor) = ref_anchor else {
            if let Some(msg) = error_msg {
                *msg = "Can't find a suitable starting point.  If starting from an existing differential pair make sure \
                        you are at the end."
                    .to_string();
            }
            return false;
        };

        let coupled_items = world.all_items_in_net(node, coupled_net, ANY_T);
        let mut best_dist = f64::MAX;
        let mut found = false;

        for id in coupled_items {
            let candidate = world.item(id);
            if candidate.kind() != item.kind() {
                continue;
            }

            let Some(anchor) = get_dangling_anchor(world, node, candidate) else {
                continue;
            };

            let dist = (anchor - ref_anchor).euclidean_norm() as f64;

            let mut shape_matches = true;

            if candidate.of_kind(SOLID_T | VIA_T) && candidate.layers() != item.layers() {
                shape_matches = false;
            }

            if dist < best_dist && shape_matches {
                found = true;
                best_dist = dist;

                if ref_net != net_p {
                    *pair = DpPrimitivePair::from_items(candidate, prim_ref);
                    pair.set_anchors(anchor, ref_anchor);
                } else {
                    *pair = DpPrimitivePair::from_items(prim_ref, candidate);
                    pair.set_anchors(ref_anchor, anchor);
                }
            }
        }

        if !found {
            if let Some(msg) = error_msg {
                *msg = format!("Can't find a suitable starting point for coupled net \"{}\".", resolver.net_name(coupled_net));
            }
            return false;
        }

        true
    }

    fn via_gap(&self) -> i32 {
        self.sizes.effective_diff_pair_via_gap()
    }

    fn gap(&self) -> i32 {
        self.sizes.diff_pair_gap + self.sizes.diff_pair_width
    }

    pub fn start(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2, start_item: Option<ItemId>) -> bool {
        self.world = Some(World::ROOT);
        self.current_node = self.world;

        let mut err_msg = String::new();
        let item = start_item.map(|id| ctx.world.item(id));

        let mut start = DpPrimitivePair::default();
        if !DiffPairPlacer::find_dp_primitive_pair(ctx.world, self.node(), p, item, &mut start, Some(&mut err_msg)) {
            ctx.set_failure_reason(&err_msg);
            return false;
        }
        self.start = start;

        self.net_p = self.start.prim_p().expect("primitive pair has a P item").net();
        self.net_n = self.start.prim_n().expect("primitive pair has an N item").net();

        self.current_start = p;
        self.current_end = p;
        self.placing_via = false;
        self.chained_placement = false;
        self.has_fixed_anything = false;
        self.current_trace_ok = false;
        self.current_trace = DiffPair::default();
        self.current_trace.set_nets(self.net_p, self.net_n);
        self.last_fix_node = None;

        self.init_placement(ctx);

        true
    }

    fn init_placement(&mut self, ctx: &mut AlgoCtx<'_, '_>) {
        self.idle = false;
        self.ortho_mode = false;
        self.current_end_item = None;
        self.start_diagonal = self.initial_diagonal;

        ctx.world.kill_children(World::ROOT);
        let root_node = ctx.world.branch(World::ROOT);

        self.world = Some(root_node);
        self.last_node = None;
        self.current_node = Some(root_node);

        self.shove = Some(Shove::new(root_node));
    }

    fn route_head(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2) -> bool {
        self.fit_ok = false;
        self.head_fitted = false;

        let mut gws_entry = DpGateways::new(self.gap());
        let mut gws_target = DpGateways::new(self.gap());

        if self.prev_pair.is_none() {
            self.prev_pair = Some(self.start.clone());
        }

        gws_entry.build_from_primitive_pair(self.prev_pair.as_ref().expect("set above"), self.start_diagonal);

        let mut target = DpPrimitivePair::default();
        let end_item = self.current_end_item.map(|id| ctx.world.item(id));

        if DiffPairPlacer::find_dp_primitive_pair(ctx.world, self.node(), p, end_item, &mut target, None) {
            gws_target.build_from_primitive_pair(&target, self.start_diagonal);
            self.snap_on_target = true;
        } else {
            let Some(fp) = self.propagate_dp_head_forces(ctx, p) else {
                return false;
            };

            let (midp, dir_v) = self.prev_pair.as_ref().expect("set above").cursor_orientation(fp);

            let fp_proj = Seg::new(midp, midp + dir_v).line_project(fp);

            let lead_dist = (fp_proj - fp).euclidean_norm();

            gws_target.set_fit_vias(self.placing_via, self.sizes.via_diameter, self.via_gap());

            if lead_dist > (self.sizes.diff_pair_gap + self.sizes.diff_pair_width) / 2 {
                gws_target.build_for_cursor(fp);
            } else {
                gws_target.build_for_cursor(fp_proj);
                gws_target.filter_by_orientation(
                    AngleType::Straight as i32 | AngleType::HalfFull as i32,
                    Direction45::from_vector(dir_v, false),
                );
            }

            self.snap_on_target = false;
        }

        self.current_trace.set_gap(self.gap());
        self.current_trace.base.set_layer(self.current_layer);

        let result = gws_entry.fit_gateways(&gws_entry, &gws_target, self.start_diagonal, &mut self.current_trace);

        if result {
            self.current_trace_ok = true;
            self.head_fitted = true;
            self.current_trace.set_nets(self.net_p, self.net_n);
            self.current_trace.set_width(self.sizes.diff_pair_width);
            self.current_trace.set_gap(self.sizes.diff_pair_gap);

            if self.placing_via {
                let via_p = self.make_via(ctx.world, self.current_trace.cp().clast_point(), self.net_p);
                let via_n = self.make_via(ctx.world, self.current_trace.cn().clast_point(), self.net_n);
                self.current_trace.append_vias(&via_p, &via_n);
            } else {
                self.current_trace.remove_vias();
            }

            return true;
        }

        self.current_trace_ok
    }

    pub fn move_to(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2, end_item: Option<ItemId>) -> bool {
        self.move_head(ctx, p, end_item, false)
    }

    pub(in crate::router) fn move_head(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2, end_item: Option<ItemId>, quick: bool) -> bool {
        self.pending_hug = false;
        self.current_end_item = end_item;
        self.fit_ok = false;

        if let Some(last) = self.last_node.take() {
            ctx.world.delete_node(last);
        }

        let retval = if quick && ctx.settings.mode() == PnsMode::HugThenShove {
            self.preview_hug(ctx, p)
        } else {
            self.route(ctx, p)
        };

        let latest_node = self.node();
        self.last_node = Some(ctx.world.branch(latest_node));

        self.current_end = p;
        self.update_leading_rat_line(ctx.world);
        retval
    }

    pub fn update_sizes(&mut self, sizes: &SizesSettings) {
        let prev_diff_pair_width = self.sizes.diff_pair_width;
        self.sizes = sizes.clone();

        if !self.idle {
            if !self.sizes.track_width_is_explicit && self.has_fixed_anything {
                self.sizes.diff_pair_width = prev_diff_pair_width;
            }

            self.current_trace.set_width(self.sizes.diff_pair_width);
            self.current_trace.set_gap(self.sizes.diff_pair_gap);

            if self.current_trace.ends_with_vias() {
                self.current_trace.set_via_diameter(self.sizes.via_diameter);
                self.current_trace.set_via_drill(self.sizes.via_drill);
            }
        }
    }

    pub fn fix_route(&mut self, ctx: &mut AlgoCtx<'_, '_>, _p: V2, _end_item: Option<ItemId>, force_finish: bool) -> bool {
        if self.pending_hug && !self.settle_hug(ctx) {
            return false;
        }
        if !self.fit_ok && !ctx.settings.allow_drc_violations() {
            return false;
        }

        if self.current_trace.cp().segment_count() < 1 || self.current_trace.cn().segment_count() < 1 {
            return false;
        }

        if self.current_trace.cp().segment_count() > 1 {
            self.initial_diagonal = !Direction45::from_seg(&self.current_trace.cp().csegment(-2), false).is_diagonal();
        }

        let last_node = self.last_node.expect("diff pair placer has no last node");
        let topo = Topology::new(last_node, ctx.world.iface());

        if !self.snap_on_target && !self.current_trace.ends_with_vias() && !force_finish && !ctx.settings.fix_all_segments {
            let mut new_p = self.current_trace.cp().clone();
            let mut new_n = self.current_trace.cn().clone();

            if new_p.segment_count() > 1 && new_n.segment_count() > 1 {
                new_p.remove(-1, -1);
                new_n.remove(-1, -1);
            }

            self.current_trace.set_shape(new_p, new_n, false);
        }

        if self.current_trace.ends_with_vias() {
            let via_p = self.current_trace.pline().via().clone_item();
            let via_n = self.current_trace.nline().via().clone_item();
            ctx.world.add_via(last_node, via_p);
            ctx.world.add_via(last_node, via_n);
            self.chained_placement = false;
        } else {
            self.chained_placement = !self.snap_on_target && !force_finish;
        }

        let mut line_p = self.current_trace.pline().clone();
        let mut line_n = self.current_trace.nline().clone();

        ctx.world.add_line(last_node, &mut line_p, false);
        ctx.world.add_line(last_node, &mut line_n, false);

        topo.simplify_line(ctx.world, &line_p);
        topo.simplify_line(ctx.world, &line_n);

        self.prev_pair = Some(self.current_trace.ending_primitives(ctx.world));

        self.last_fix_node = Some(last_node);

        if ctx.settings.mode().can_shove() {
            self.shove = Some(Shove::new(self.world.expect("diff pair placer has no world")));
        }

        self.commit_placement(ctx);
        self.placing_via = false;
        self.last_fix_node = None;

        if self.snap_on_target || force_finish {
            self.idle = true;
            true
        } else {
            self.has_fixed_anything = true;
            self.init_placement(ctx);
            false
        }
    }

    pub fn abort_placement(&mut self, ctx: &mut AlgoCtx<'_, '_>) -> bool {
        ctx.world.kill_children(self.world.expect("diff pair placer has no world"));
        self.last_node = None;
        true
    }

    pub fn has_placed_anything(&self) -> bool {
        self.current_trace.cp().segment_count() > 0 || self.current_trace.cn().segment_count() > 0
    }

    pub fn commit_placement(&mut self, ctx: &mut AlgoCtx<'_, '_>) -> bool {
        if let Some(node) = self.last_fix_node {
            if self.has_placed_anything() {
                commit_routing(ctx.world, node);
            }
        }

        self.last_fix_node = None;
        self.last_node = None;
        self.current_node = None;
        true
    }

    pub fn get_modified_nets(&self, nets: &mut Vec<NetHandle>) {
        nets.push(self.net_p);
        nets.push(self.net_n);
    }

    fn update_leading_rat_line(&mut self, world: &mut World<'_>) {
        let mut rat_line_n = ShapeLineChain::new();
        let mut rat_line_p = ShapeLineChain::new();
        let topo = Topology::new(self.last_node.expect("diff pair placer has no last node"), world.iface());

        let line_p = self.current_trace.pline().clone();
        if topo.leading_rat_line(world, &line_p, &mut rat_line_p) {
            world.iface().expect("diff pair placer needs a router interface").display_ratline(&rat_line_p, self.net_p);
        }

        let line_n = self.current_trace.nline().clone();
        if topo.leading_rat_line(world, &line_n, &mut rat_line_n) {
            world.iface().expect("diff pair placer needs a router interface").display_ratline(&rat_line_n, self.net_n);
        }
    }

    pub fn current_nets(&self) -> Vec<NetHandle> {
        vec![self.net_p, self.net_n]
    }

    pub fn current_layer(&self) -> i32 {
        self.current_layer
    }

    pub fn current_start(&self) -> V2 {
        self.current_start
    }

    pub fn current_end(&self) -> V2 {
        self.current_end
    }

    pub fn is_placing_via(&self) -> bool {
        self.placing_via
    }

    pub fn head_fixable(&self) -> bool {
        self.fit_ok && self.head_fitted && self.current_trace.cp().segment_count() >= 1 && self.current_trace.cn().segment_count() >= 1
    }

    pub fn fixed_end(&self) -> Option<(V2, V2)> {
        self.prev_pair.as_ref().map(|pair| (pair.anchor_p(), pair.anchor_n()))
    }

}

fn get_dangling_anchor(world: &World<'_>, node: NodeId, item: ItemRef<'_>) -> Option<V2> {
    match item.kind() {
        LINE_T => {
            let l = item.as_line().expect("a line item");
            if l.point_count() == 0 { None } else { Some(l.cpoint(0)) }
        }
        VIA_T | SOLID_T => Some(item.anchor(0)),
        ARC_T => {
            let a = item.as_arc().expect("an arc item");
            let j_a = world.find_joint_for(node, item.anchor(0), &item);
            let j_b = world.find_joint_for(node, item.anchor(1), &item);

            if j_a.is_some_and(|j| j.link_count(world, -1) == 1) {
                Some(a.arc.p0())
            } else if j_b.is_some_and(|j| j.link_count(world, -1) == 1) {
                Some(a.arc.p1())
            } else {
                None
            }
        }
        SEGMENT_T => {
            let s = item.as_segment().expect("a segment item");
            let j_a = world.find_joint_for(node, item.anchor(0), &item);
            let j_b = world.find_joint_for(node, item.anchor(1), &item);

            if j_a.is_some_and(|j| j.link_count(world, -1) == 1) {
                Some(s.seg().a)
            } else if j_b.is_some_and(|j| j.link_count(world, -1) == 1) {
                Some(s.seg().b)
            } else {
                None
            }
        }
        _ => None,
    }
}
