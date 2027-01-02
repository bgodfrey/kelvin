// Port of KiCad 10.0.8 pcbnew/router/pns_line_placer.cpp.

use crate::geom::direction45::{AngleType, CornerMode, Direction45};
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::V2;

use super::super::pns_algo_base::AlgoCtx;
use super::super::pns_item::{ItemId, ItemRef, ANY_T, SOLID_T};
use super::super::pns_line::Line;
use super::super::pns_node::{CollisionSearchOptions, SidesSeen, World};
use super::super::pns_optimizer::{Optimizer, FANOUT_CLEANUP, MERGE_SEGMENTS, ORTHO_PAD_EXITS, SMART_PADS};
use super::super::pns_pad_entry::{applies_to, ExitRequest};
use super::super::pns_routing_settings::{PnsMode, PnsOptimizationEffort, RoutingSettings};
use super::super::pns_shove::{ShoveStatus, SHP_SHOVE};
use super::super::pns_walkaround::{WalkPolicy, Walkaround, WalkaroundStatus};
use super::LinePlacer;

fn chain_direction(chain: &ShapeLineChain, seg_index: i32, point_index: i32) -> Direction45 {
    if !chain.is_pt_on_arc(point_index as usize) {
        Direction45::from_seg(&chain.csegment(seg_index), false)
    } else {
        Direction45::from_arc(&chain.carcs()[chain.arc_index(point_index as usize) as usize], false)
    }
}

impl LinePlacer {
    fn handle_self_intersections(&mut self) -> bool {
        let head = &mut self.head.line;
        let tail = &mut self.tail.line;

        if tail.point_count() < 2 {
            return false;
        }
        if head.point_count() < 2 {
            return false;
        }

        if tail.cpoint(0) == head.cpoint(0) {
            self.direction = self.initial_direction;
            tail.clear();
            return true;
        }

        let mut ips = Vec::new();
        tail.intersect_chain(head, &mut ips, false, None);

        if ips.is_empty() {
            return false;
        }

        let mut n = i32::MAX;
        let mut ipoint = V2::ZERO;

        for i in &ips {
            if i.index_our < n {
                n = i.index_our;
                ipoint = i.p;
            }
        }

        if ipoint == head.cpoint(0) || ipoint == tail.clast_point() {
            return false;
        }

        if n < 2 {
            self.direction = self.initial_direction;
            tail.clear();
            head.clear();
            true
        } else {
            let last = tail.csegment(n - 1);
            self.direction = Direction45::from_seg(&last, false);
            tail.remove(n, -1);
            true
        }
    }

    fn handle_pullback(&mut self) -> bool {
        let head = &self.head.line;
        let tail = &mut self.tail.line;

        if head.point_count() < 2 {
            return false;
        }

        let n = tail.point_count();

        if n == 0 {
            return false;
        } else if n == 1 {
            tail.clear();
            return true;
        }

        let first_head = chain_direction(head, 0, 0);
        let last_seg_idx = tail.point_count() - 2;
        let last_tail = chain_direction(tail, last_seg_idx, last_seg_idx);

        let angle = first_head.angle(&last_tail);
        let pullback_2 = angle == AngleType::Right || angle == AngleType::Acute;

        if pullback_2 {
            if !tail.is_arc_segment(last_seg_idx as usize) {
                self.direction = Direction45::from_seg(&tail.csegment(last_seg_idx), false);
            } else {
                let arc = &tail.carcs()[tail.arc_index(last_seg_idx as usize) as usize];
                self.direction = Direction45::from_arc(arc, false);
            }

            if n < 2 {
                tail.clear();
            } else {
                tail.remove_shape(-1);
            }

            if tail.segment_count() == 0 {
                self.direction = self.initial_direction;
            }
            return true;
        }
        false
    }

    fn reduce_tail(&mut self, world: &World<'_>, end: V2) -> bool {
        let node = self.node();
        let n = self.tail.line.segment_count();

        if self.head.line.segment_count() < 1 {
            return false;
        }
        if n < 2 {
            return false;
        }

        let mut new_direction = Direction45::default();
        let mut reduce_index = -1;

        for i in (0..self.tail.line.segment_count()).rev() {
            let s = self.tail.line.csegment(i);
            let dir = Direction45::from_seg(&s, false);

            let replacement = dir.build_initial_trace(s.a, end, false, CornerMode::Mitered45);

            if replacement.segment_count() < 1 {
                continue;
            }

            let tmp = Line::from_base(&self.tail, replacement.clone());

            if world.check_colliding(node, ItemRef::from(&tmp), ANY_T).is_some() {
                break;
            }

            if Direction45::from_seg(&replacement.csegment(0), false) == dir {
                new_direction = dir;
                reduce_index = i;
            }
        }

        if reduce_index >= 0 {
            self.direction = new_direction;
            self.tail.line.remove(reduce_index + 1, -1);
            self.head.line.clear();
            return true;
        }

        if self.tail.line.segment_count() == 0 {
            self.direction = self.initial_direction;
        }
        false
    }

    fn merge_head(&mut self) -> bool {
        let forbidden_angles = AngleType::Acute as i32 | AngleType::HalfFull as i32 | AngleType::Undefined as i32;

        self.head.line.simplify(0);
        self.tail.line.simplify(0);

        let n_head = self.head.line.shape_count();
        let n_tail = self.tail.line.shape_count();

        if n_head < 3 {
            return false;
        }

        if n_tail != 0 && self.head.line.cpoint(0) != self.tail.line.clast_point() {
            return false;
        }

        if self.head.count_corners(forbidden_angles) != 0 {
            return false;
        }

        let dir_head = chain_direction(&self.head.line, 0, 0);

        if n_tail != 0 {
            let last_seg_idx = self.tail.line.point_count() - 2;
            let dir_tail = chain_direction(&self.tail.line, -1, last_seg_idx);

            if dir_head.angle(&dir_tail) as i32 & forbidden_angles != 0 {
                return false;
            }
        }

        let head = &mut self.head.line;
        let tail = &mut self.tail.line;

        tail.append_chain(head);
        tail.simplify(0);

        let last_seg_idx = tail.point_count() - 2;

        if !tail.is_arc_segment(last_seg_idx as usize) {
            self.direction = Direction45::from_seg(&tail.csegment(-1), false);
        } else {
            self.direction = Direction45::from_arc(&tail.carcs()[tail.arc_index(last_seg_idx as usize) as usize], false);
        }

        head.remove(0, -1);
        head.simplify(0);
        tail.simplify(0);
        true
    }

    fn clip_and_check_collisions(&self, world: &World<'_>, p: V2, l: &ShapeLineChain, out: &mut ShapeLineChain, threshold_dist: &mut i32) -> bool {
        let mut l = l.clone();
        let idx = l.split_at(p, false);

        if idx < 0 {
            return false;
        }

        let mut rv = true;
        let l2 = l.slice(0, idx);
        let dist = l2.length() as i32;

        if dist < *threshold_dist {
            rv = false;
        }

        let ctest = Line::from_base(&self.head, l2.clone());

        if world.check_colliding(self.node(), ItemRef::from(&ctest), ANY_T).is_some() {
            rv = false;
        }

        if rv {
            *out = l2;
            *threshold_dist = dist;
        }
        rv
    }

    fn cursor_dist_minimum(&self, world: &World<'_>, l: &ShapeLineChain, cursor: V2, length_threshold: f64, out: &mut ShapeLineChain) -> bool {
        let mut dists = Vec::new();
        let mut pts = Vec::new();

        if l.point_count() == 0 {
            return false;
        }

        let mut last_p = l.clast_point();
        let mut accumulated_dist = 0;

        for i in 0..l.segment_count() {
            let s = l.csegment(i);

            dists.push((cursor - s.a).euclidean_norm());
            pts.push(s.a);
            let pn = s.nearest_point(cursor);

            if pn != s.a && pn != s.b {
                dists.push((pn - cursor).euclidean_norm());
                pts.push(pn);
            }

            accumulated_dist += s.length();

            if accumulated_dist as f64 > length_threshold {
                last_p = s.b;
                break;
            }
        }

        dists.push((cursor - last_p).euclidean_norm());
        pts.push(last_p);

        let mut min_dist_glob = i32::MAX;
        let mut min_p_glob = 0;

        for (i, d) in dists.iter().enumerate() {
            if *d < min_dist_glob {
                min_dist_glob = *d;
                min_p_glob = i;
            }
        }

        let mut threshold_dist = 0;

        if self.clip_and_check_collisions(world, pts[min_p_glob], l, out, &mut threshold_dist) {
            return true;
        }

        threshold_dist = 0;
        let mut ok = false;

        for pt in &pts {
            ok |= self.clip_and_check_collisions(world, *pt, l, out, &mut threshold_dist);
        }
        ok
    }

    fn rh_walk_base(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2, walk_line: &mut Line, collision_mask: i32, mode: PnsMode, via_ok: &mut bool) -> bool {
        let settings = ctx.settings;
        let corner_mode = settings.get_corner_mode();
        let node = self.node();
        let mut walk_full = self.head.clone();
        let mut l1 = self.head.clone();
        let mut walk_p = p;

        let mut walkaround = Walkaround::new(node, settings);
        walkaround.set_solids_only(false);
        walkaround.set_iteration_limit(settings.walkaround_iteration_limit);
        walkaround.set_item_mask(collision_mask);
        walkaround.set_allowed_policies(&[WalkPolicy::Ccw, WalkPolicy::Cw]);

        let cw = WalkPolicy::Cw as usize;
        let ccw = WalkPolicy::Ccw as usize;
        let mut round = 0;

        loop {
            'round: {
                l1.clear();
                round += 1;

                *via_ok = self.build_initial_line(ctx, walk_p, &mut l1, mode, round == 0);

                if settings.orthogonal_pad_entry && !l1.ends_with_via() {
                    let exit_pad = if self.tail.point_count() > 0 { None } else { self.ortho_exit_pad(ctx.world) };
                    self.apply_orthogonal_pad_entry(ctx.world, settings, &mut l1, exit_pad, true);
                }

                let mut init_track = self.tail.clone();
                init_track.line.append_chain(&l1.line);
                init_track.line.simplify(0);

                let initial_length = init_track.line.length() as f64;
                let hug_threshold_length = initial_length * settings.walkaround_hug_length_threshold;
                let hug_threshold_length_complete = 2.0 * initial_length * settings.walkaround_hug_length_threshold;

                let mut wr = walkaround.route(ctx.world, settings, &init_track);
                let mut best_line: Option<Line> = None;

                let mut len_cw = if wr.status[cw] != WalkaroundStatus::Stuck { wr.lines[cw].line.length() as i32 } else { i32::MAX };
                let mut len_ccw = if wr.status[ccw] != WalkaroundStatus::Stuck { wr.lines[ccw].line.length() as i32 } else { i32::MAX };

                if wr.status[cw] == WalkaroundStatus::Done {
                    Optimizer::optimize_line(&mut wr.lines[cw], MERGE_SEGMENTS, ctx.world, node, corner_mode, V2::ZERO);
                    self.rejoin_head_tail(&mut wr.lines[cw]);
                    len_cw = wr.lines[cw].line.length() as i32;
                    best_line = Some(wr.lines[cw].clone());
                }

                if wr.status[ccw] == WalkaroundStatus::Done {
                    Optimizer::optimize_line(&mut wr.lines[ccw], MERGE_SEGMENTS, ctx.world, node, corner_mode, V2::ZERO);
                    self.rejoin_head_tail(&mut wr.lines[ccw]);
                    len_ccw = wr.lines[ccw].line.length() as i32;

                    if len_ccw < len_cw {
                        best_line = Some(wr.lines[ccw].clone());
                    }
                }

                let best_length = if len_cw < len_ccw { len_cw } else { len_ccw };

                if (best_length as f64) < hug_threshold_length_complete {
                    if let Some(best) = &best_line {
                        walk_full.set_shape(best.line.clone());
                        walk_p = walk_full.line.clast_point();
                        break 'round;
                    }
                }

                let mut valid_cw = false;
                let mut valid_ccw = false;
                let mut dist_ccw = i32::MAX;
                let mut dist_cw = i32::MAX;
                let mut l_cw = ShapeLineChain::new();
                let mut l_ccw = ShapeLineChain::new();

                if wr.status[cw] != WalkaroundStatus::Stuck {
                    valid_cw = self.cursor_dist_minimum(ctx.world, &wr.lines[cw].line, p, hug_threshold_length, &mut l_cw);
                    if valid_cw {
                        dist_cw = (p - l_cw.clast_point()).euclidean_norm();
                    }
                }

                if wr.status[ccw] != WalkaroundStatus::Stuck {
                    valid_ccw = self.cursor_dist_minimum(ctx.world, &wr.lines[ccw].line, p, hug_threshold_length, &mut l_ccw);
                    if valid_ccw {
                        dist_ccw = (p - l_ccw.clast_point()).euclidean_norm();
                    }
                }

                if dist_cw < dist_ccw && valid_cw {
                    walk_p = l_cw.clast_point();
                    walk_full.set_shape(l_cw);
                } else if valid_ccw {
                    walk_p = l_ccw.clast_point();
                    walk_full.set_shape(l_ccw);
                } else {
                    return false;
                }
            }

            if !(round < 2 && self.placing_via) {
                break;
            }
        }

        if l1.ends_with_via() {
            let mut v = l1.via().clone();
            v.set_pos(walk_full.clast_point());
            walk_full.append_via(&v);
        }

        let ends_with_via = walk_full.ends_with_via();
        *walk_line = walk_full;
        !ends_with_via || *via_ok
    }

    fn rejoin_head_tail(&self, line: &mut Line) {
        let mut tmp_head = Line::default();
        let mut tmp_tail = Line::default();

        if self.split_head_tail(line, &self.tail, &mut tmp_head, &mut tmp_tail) {
            line.set_shape(tmp_tail.line.clone());
            line.line.append_chain(&tmp_head.line);
        }
    }

    fn optimizer_effort(&self, settings: &RoutingSettings) -> i32 {
        let mut effort = match settings.get_optimizer_effort() {
            PnsOptimizationEffort::Low => 0,
            PnsOptimizationEffort::Medium | PnsOptimizationEffort::Full => MERGE_SEGMENTS,
        };

        let corner_mode = settings.get_corner_mode();

        if settings.smart_pads
            && (corner_mode == CornerMode::Mitered45 || corner_mode == CornerMode::Rounded45)
            && !self.mouse_trail_tracer.is_manually_forced()
        {
            effort |= SMART_PADS;

            if settings.orthogonal_pad_entry {
                effort |= ORTHO_PAD_EXITS;
            }
        }
        effort
    }

    pub(super) fn ortho_exit_pad(&self, world: &World<'_>) -> Option<ItemId> {
        let id = self.route_start_item?;

        if self.current_start != self.route_start {
            return None;
        }

        applies_to(world.try_item(id)?, self.current_layer).then_some(id)
    }

    fn ortho_entry_pad(&self, world: &World<'_>, line: &Line) -> Option<ItemId> {
        let id = self.end_item?;

        if self.placing_via || line.point_count() < 2 || line.ends_with_via() {
            return None;
        }

        let item = world.try_item(id)?;
        let layer = line.base.layers.start();

        if item.net() != self.current_net || !applies_to(item, layer) || !item.layers().overlaps_layer(layer) {
            return None;
        }

        item.shape(layer)?.collide_point(line.clast_point(), 0, None, None).then_some(id)
    }

    pub(super) fn apply_orthogonal_pad_entry(
        &self,
        world: &World<'_>,
        settings: &RoutingSettings,
        line: &mut Line,
        exit_pad: Option<ItemId>,
        allow_colliding: bool,
    ) -> bool {
        if self.ortho_mode || (settings.free_angle_mode && settings.mode() == PnsMode::MarkObstacles) {
            return false;
        }

        if line.point_count() < 2 {
            return false;
        }

        let entry_pad = self.ortho_entry_pad(world, line);

        if exit_pad.is_none() && entry_pad.is_none() {
            return false;
        }

        let layer = line.base.layers.start();
        let start = line.cpoint(0);
        let exit_pad = exit_pad.filter(|id| {
            let pad = world.item(*id);
            applies_to(pad, layer) && pad.shape(layer).is_some_and(|shape| shape.collide_point(start, 0, None, None))
        });

        ExitRequest { world, node: self.current_node, allow_colliding, corner_mode: settings.get_corner_mode() }
            .enforce(line, exit_pad, entry_pad)
    }

    pub(super) fn rh_walk_only(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2, new_head: &mut Line, new_tail: &mut Line) -> bool {
        let mut walk_full = Line::default();
        let mut via_ok = false;

        if !self.rh_walk_base(ctx, p, &mut walk_full, ANY_T, PnsMode::Walkaround, &mut via_ok) {
            return false;
        }

        let effort = self.optimizer_effort(ctx.settings);
        let node = self.node();

        if ctx.world.check_colliding(node, ItemRef::from(&walk_full), ANY_T).is_some() {
            return false;
        }

        if !self.split_head_tail(&walk_full, &self.tail, new_head, new_tail) {
            return false;
        }

        if self.placing_via && via_ok {
            let via = self.make_via(ctx.world, new_head.clast_point());
            new_head.append_via(&via);
        }

        Optimizer::optimize_line(new_head, effort, ctx.world, node, ctx.settings.get_corner_mode(), V2::ZERO);
        true
    }

    fn rh_mark_obstacles(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2, new_head: &mut Line, new_tail: &mut Line) -> bool {
        let mut head = std::mem::take(&mut self.head);
        self.build_initial_line(ctx, p, &mut head, PnsMode::MarkObstacles, false);
        head.set_blocking_obstacle(None);

        let node = self.node();
        let corner_mode = ctx.settings.get_corner_mode();
        let obs = ctx.world.nearest_obstacle(node, &head, &CollisionSearchOptions::default(), corner_mode, &mut SidesSeen::default());

        if let Some(obs) = obs {
            let nearest = {
                let world = &*ctx.world;
                let head_ref = ItemRef::from(&head);
                let obs_item = world.resolve(obs.item, head_ref);
                let clearance = world.get_clearance(obs_item, head_ref, false);
                let resolver = world.get_rule_resolver().expect("line placer needs a rule resolver");
                let hull = resolver.hull_cache(obs_item, clearance, head.width(), head.base.layers.start(), world.iface());

                if corner_mode == CornerMode::Mitered90 || corner_mode == CornerMode::Rounded90 {
                    hull.bbox(0).nearest_point(p)
                } else {
                    hull.nearest_point(p, true)
                }
            };

            if (nearest - p).euclidean_norm() < head.width() / 2 {
                self.build_initial_line(ctx, nearest, &mut head, PnsMode::MarkObstacles, false);
            }
        }

        self.head = head;
        *new_head = self.head.clone();
        *new_tail = self.tail.clone();
        true
    }

    pub(super) fn split_head_tail(&self, new_line: &Line, old_tail: &Line, new_head: &mut Line, new_tail: &mut Line) -> bool {
        let mut tail = old_tail.clone();
        let mut head = old_tail.clone();
        let mut l2 = new_line.clone();

        tail.remove_via();
        head.clear();

        let n = l2.point_count();

        if n > 1 && old_tail.point_count() > 1 {
            if l2.line.point_on_edge(old_tail.clast_point(), 0) {
                l2.line.split_at(old_tail.clast_point(), false);
            }

            let mut i = 0;
            let mut found = false;

            while i < old_tail.point_count() {
                if l2.line.find(old_tail.cpoint(i), 0) < 0 {
                    found = true;
                    break;
                }
                i += 1;
            }

            if !found {
                i -= 1;
            }

            if i >= l2.point_count() {
                i = l2.point_count() - 1;
            }

            head.clear();

            if i == 0 {
                tail.clear();
            } else {
                tail.set_shape(l2.line.slice(0, i));
            }

            head.set_shape(l2.line.slice(i, -1));
        } else {
            tail.clear();
            head = l2;
        }

        *new_head = head;
        *new_tail = tail;
        true
    }

    pub(super) fn rh_shove_only(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2, new_head: &mut Line, new_tail: &mut Line) -> bool {
        let mut walk_solids = Line::default();
        let mut via_ok = false;

        if !self.rh_walk_base(ctx, p, &mut walk_solids, SOLID_T, PnsMode::Shove, &mut via_ok) {
            return false;
        }

        self.current_node = Some(self.shove().current_node());

        if let Some(end) = self.end_item {
            let owner = ctx.world.owner(end);
            self.shove_mut().set_springback_do_not_touch_node(owner);
        }

        let mut head = walk_solids.clone();

        if self.placing_via && via_ok {
            let via = self.make_via(ctx.world, head.clast_point());
            head.append_via(&via);
        }

        let shove = self.shove.as_mut().expect("line placer has no shove");
        shove.clear_heads();
        shove.add_heads_line(ctx.world, &head, SHP_SHOVE);
        let shove_ok = shove.run(ctx) == ShoveStatus::Ok;

        self.current_node = Some(self.shove().current_node());

        let effort = self.optimizer_effort(ctx.settings);

        if shove_ok {
            if self.shove().heads_modified(-1) {
                head = self.shove().get_modified_head(0);
            }

            if !self.split_head_tail(&head, &self.tail, new_head, new_tail) {
                return false;
            }

            if head.ends_with_via() {
                new_head.append_via(head.via());
            }

            Optimizer::optimize_line(new_head, effort, ctx.world, self.node(), ctx.settings.get_corner_mode(), V2::ZERO);
            true
        } else {
            self.rh_walk_only(ctx, p, new_head, new_tail)
        }
    }

    fn route_head(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2, new_head: &mut Line, new_tail: &mut Line) -> bool {
        match ctx.settings.mode() {
            PnsMode::MarkObstacles => self.rh_mark_obstacles(ctx, p, new_head, new_tail),
            PnsMode::Walkaround => self.rh_walk_only(ctx, p, new_head, new_tail),
            PnsMode::HugThenShove => self.rh_hug_then_shove(ctx, p, new_head, new_tail),
            PnsMode::Shove => self.rh_shove_only(ctx, p, new_head, new_tail),
        }
    }

    fn optimize_tail_head_transition(&mut self, ctx: &mut AlgoCtx<'_, '_>) -> bool {
        let mut linetmp = self.shaped_trace(ctx.world, ctx.settings);
        let node = self.node();
        let corner_mode = ctx.settings.get_corner_mode();

        if !self.mouse_trail_tracer.is_manually_forced()
            && Optimizer::optimize_line(&mut linetmp, FANOUT_CLEANUP, ctx.world, node, corner_mode, V2::ZERO)
        {
            if linetmp.segment_count() < 1 {
                return false;
            }

            self.direction = Direction45::from_seg(&linetmp.csegment(0), false);
            self.head = linetmp;
            self.tail.line.clear();
            return true;
        }

        let tail_lookback_segments = 3;
        let threshold = self.tail.line.point_count().min(tail_lookback_segments + 1);

        if self.tail.line.shape_count() < 3 {
            return false;
        }

        let mut opt_line = self.tail.line.slice(-threshold, -1);
        let end = 2.min(self.head.line.point_count() - 1);
        opt_line.append_chain(&self.head.line.slice(0, end));

        let mut new_head = Line::from_base(&self.tail, opt_line);

        if Optimizer::optimize_line(&mut new_head, MERGE_SEGMENTS, ctx.world, node, corner_mode, V2::ZERO) {
            self.head.line.clear();
            self.tail.line.replace(-threshold, -1, &new_head.line);
            self.tail.line.simplify(0);

            self.direction = Direction45::from_seg(&new_head.csegment(-1), false);
            return true;
        }
        false
    }

    fn update_p_start(&mut self) {
        if self.tail.line.point_count() > 0 {
            self.p_start = self.tail.line.clast_point();
        } else {
            self.p_start = self.current_start;
        }
    }

    fn route_step(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2) {
        let mut fail = false;
        let mut go_back = false;
        let mut n_iter = 1;
        let mut i = 0;

        while i < n_iter {
            let prev_tail = self.tail.clone();
            let prev_head = self.head.clone();
            let mut new_head = Line::default();
            let mut new_tail = Line::default();

            if !go_back && ctx.settings.follow_mouse() {
                self.reduce_tail(ctx.world, p);
            }

            go_back = false;
            self.update_p_start();

            if !self.route_head(ctx, p, &mut new_head, &mut new_tail) {
                self.tail = prev_tail;
                self.head = prev_head;

                if self.tail.point_count() == 0 {
                    self.tail.line.append(self.p_start, false);
                    self.tail.line.append(self.p_start, true);
                }

                fail = true;
            }

            self.update_p_start();

            if fail {
                break;
            }

            self.head = new_head;
            self.tail = new_tail;

            if self.handle_self_intersections() {
                n_iter += 1;
                go_back = true;
            }

            if !go_back && self.handle_pullback() {
                n_iter += 1;
                self.head.clear();
                go_back = true;
            }

            i += 1;
        }

        if !fail && ctx.settings.follow_mouse() && !self.optimize_tail_head_transition(ctx) {
            self.merge_head();
        }

        self.last_p_end = Some(p);
    }

    pub(super) fn route(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2) -> bool {
        self.route_step(ctx, p);

        if self.head.point_count() == 0 {
            return false;
        }
        self.head.clast_point() == p
    }

    fn build_initial_line(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2, head: &mut Line, mode: PnsMode, force_no_via: bool) -> bool {
        let settings = ctx.settings;
        let guessed_dir = self.mouse_trail_tracer.get_posture(p);
        let mut corner_mode = settings.get_corner_mode();

        if self.ortho_mode {
            corner_mode = CornerMode::Mitered45;
        }

        let mut l = ShapeLineChain::new();

        if self.p_start != p {
            if settings.free_angle_mode && settings.mode() == PnsMode::MarkObstacles {
                l = ShapeLineChain::from_points(&[self.p_start, p], false);
            } else if self.tail.point_count() == 0 {
                l = guessed_dir.build_initial_trace(self.p_start, p, false, corner_mode);
            } else {
                l = self.direction.build_initial_trace(self.p_start, p, false, corner_mode);
            }

            if l.segment_count() > 1 && self.ortho_mode {
                let new_last = l.csegment(0).line_project(l.clast_point());
                l.remove(-1, -1);
                l.set_point(1, new_last);
            }
        }

        head.base.set_layer(self.current_layer);
        head.set_shape(l);

        if !self.placing_via || force_no_via {
            return true;
        }

        let mut v = self.make_via(ctx.world, p);
        v.base.net = head.base.net;

        if mode == PnsMode::MarkObstacles {
            head.append_via(&v);
            return true;
        }

        let coll_mask = if mode == PnsMode::Walkaround { ANY_T } else { SOLID_T };
        let iter_limit = settings.via_force_prop_iteration_limit;
        let node = self.node();

        for attempt in 0..2 {
            let mut lead = p - self.p_start;
            let mut force = V2::ZERO;

            if attempt == 1 {
                if let Some(last) = self.last_p_end {
                    lead = p - last;
                }
            }

            if v.pushout_force(ctx.world, node, lead, &mut force, coll_mask, iter_limit) {
                let line = guessed_dir.build_initial_trace(self.p_start, p + force, false, corner_mode);
                *head = Line::from_base(head, line);

                let pos = v.pos + force;
                v.set_pos(pos);
                head.append_via(&v);
                return true;
            }
        }
        false
    }
}
