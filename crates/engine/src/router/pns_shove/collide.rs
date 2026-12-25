// Port of KiCad 10.0.8 pcbnew/router/pns_shove.cpp.

use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_line_chain::{PointInsideTracker, ShapeLineChain};
use crate::geom::V2;

use super::super::pns_algo_base::AlgoCtx;
use super::super::pns_item::{
    Item, ItemId, ItemKey, ItemRef, NetHandle, ANY_T, ARC_T, HOLE_T, MK_LOCKED, SEGMENT_T, SOLID_T, VIA_T,
};
use super::super::pns_line::Line;
use super::super::pns_link_holder::LinkHolder;
use super::super::pns_node::{CollisionSearchOptions, Obstacle, SidesSeen, World};
use super::super::pns_segment::Segment;
use super::super::pns_topology::Topology;
use super::super::pns_via::{Via, ViaHandle};
use super::super::pns_walkaround::{WalkPolicy, Walkaround, WalkaroundStatus};
use super::{Shove, ShoveStatus, SHP_IGNORE, SHP_REVERSED};

#[derive(Clone, Copy)]
enum Pusher<'l> {
    Line(&'l Line),
    Item(ItemId),
}

fn layer_of(line: &Line) -> i32 {
    line.base.layers.start()
}

impl Shove {
    fn check_shove_direction(&self, world: &World<'_>, cur_line: &Line, obstacle_line: &Line, shoved_line: &Line) -> bool {
        let root = self.find_root_line(world, cur_line);
        let lone_via = cur_line.point_count() == 0 && cur_line.ends_with_via();
        let mut cp = if lone_via { cur_line.via().pos } else { cur_line.cpoint(0) };

        if root.is_some_and(|r| self.root_entries[r].policy & SHP_REVERSED != 0) && !lone_via {
            cp = cur_line.cpoint(-1);
        }

        let mut checker = PointInsideTracker::new(cp);
        checker.add_polyline(&obstacle_line.line);
        checker.add_polyline(&shoved_line.line.reverse());
        !checker.is_inside()
    }

    fn via_hull_clearance(&self, world: &World<'_>, cur_line: &Line, obstacle_line: &Line, layer: i32) -> i32 {
        let via = cur_line.via();
        let mut clearance = self.get_clearance(world, cur_line.via_item(), ItemRef::from(obstacle_line));
        let via_hole = cur_line.via_item().hole().expect("via has a hole");
        let hole_clearance = self.get_clearance(world, via_hole, ItemRef::from(obstacle_line));

        if hole_clearance + via.drill / 2 > clearance + via.diameter(layer) / 2 {
            clearance = hole_clearance + via.drill / 2 - via.diameter(layer) / 2;
        }
        clearance
    }

    fn shove_line_from_lone_via(&self, world: &World<'_>, cur_line: &Line, obstacle_line: &Line, result_line: &mut Line) -> bool {
        let obstacle_line_width = obstacle_line.width();
        let clearance = self.via_hull_clearance(world, cur_line, obstacle_line, layer_of(obstacle_line));

        let hull = cur_line.via().hull(clearance, obstacle_line_width, layer_of(cur_line), world.iface());
        let mut path_cw = ShapeLineChain::new();
        let mut path_ccw = ShapeLineChain::new();

        if !obstacle_line.walkaround(&hull, &mut path_cw, true) {
            return false;
        }
        if !obstacle_line.walkaround(&hull, &mut path_ccw, false) {
            return false;
        }

        result_line.set_shape(path_cw);

        if !self.check_shove_direction(world, cur_line, obstacle_line, result_line) {
            result_line.set_shape(path_ccw);
        }

        if result_line.line.point_count() < 2 {
            return false;
        }
        if obstacle_line.clast_point() != result_line.line.clast_point() {
            return false;
        }
        if obstacle_line.cpoint(0) != result_line.line.cpoint(0) {
            return false;
        }
        if ItemRef::from(&*result_line).collide(ItemRef::from(cur_line), world, self.current_node, layer_of(result_line)) {
            return false;
        }
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn shove_line_to_hull_set(
        &self,
        world: &World<'_>,
        cur_line: &Line,
        obstacle_line: &Line,
        result_line: &mut Line,
        hulls: &[ShapeLineChain],
        permit_adjusting_start: bool,
        permit_adjusting_end: bool,
    ) -> bool {
        const ENDPOINT_ON_HULL_THRESHOLD: i32 = 1000;
        let permit_adjusting_endpoints = permit_adjusting_start || permit_adjusting_end;

        for attempt in 0..4 {
            let invert_traversal = attempt >= 2;
            let clockwise = attempt % 2 == 1;
            let hull_at = |i: usize| &hulls[if invert_traversal { hulls.len() - 1 - i } else { i }];
            let mut v_first = -1;
            let mut v_last = -1;
            let mut obs = obstacle_line.line.clone();
            let mut l = obstacle_line.clone();
            let mut path = l.line.clone();

            if permit_adjusting_endpoints && l.segment_count() >= 1 {
                let min_dist_p = |pref: V2| -> (V2, i32) {
                    let mut min_dist = i32::MAX;
                    let mut nearest_p = V2::ZERO;
                    for i in 0..hulls.len() {
                        let hull = hull_at(i);
                        let p = hull.nearest_point(pref, true);
                        let dist = if hull.point_inside(pref, 0, false) { 0 } else { (p - pref).euclidean_norm() };
                        if dist < ENDPOINT_ON_HULL_THRESHOLD && dist < min_dist {
                            min_dist = dist;
                            nearest_p = p;
                        }
                    }
                    (nearest_p, min_dist)
                };

                let (p0, min_dist0) = min_dist_p(l.cpoint(0));
                let (p1, min_dist1) = min_dist_p(l.clast_point());

                if min_dist1 < ENDPOINT_ON_HULL_THRESHOLD && permit_adjusting_end {
                    l.line.append(p1, false);
                    obs = l.line.clone();
                    path = l.line.clone();
                }
                if min_dist0 < ENDPOINT_ON_HULL_THRESHOLD && permit_adjusting_start {
                    l.line.insert(0, p0);
                    obs = l.line.clone();
                    path = l.line.clone();
                }
            }

            let mut fail_walk = false;
            for i in 0..hulls.len() {
                if !l.walkaround(hull_at(i), &mut path, clockwise) {
                    fail_walk = true;
                    break;
                }
                path.simplify2(true);
                l.set_shape(path.clone());
            }
            if fail_walk {
                continue;
            }

            for i in 0..path.point_count().min(obs.point_count()) {
                if path.cpoint(i) != obs.cpoint(i) {
                    v_first = i;
                    break;
                }
            }

            let mut k = obs.point_count() - 1;
            let mut i = path.point_count() - 1;
            while i >= 0 && k >= 0 {
                if path.cpoint(i) != obs.cpoint(k) {
                    v_last = i;
                    break;
                }
                i -= 1;
                k -= 1;
            }

            if (v_first < 0 || v_last < 0) && !path.compare_geometry(&obs, false, 0) {
                continue;
            }
            if path.clast_point() != obs.clast_point() || path.cpoint(0) != obs.cpoint(0) {
                continue;
            }
            if !self.check_shove_direction(world, cur_line, obstacle_line, &l) {
                result_line.set_shape(l.line.clone());
                continue;
            }
            if path.self_intersecting().is_some() {
                continue;
            }
            if ItemRef::from(&l).collide(ItemRef::from(cur_line), world, self.current_node, layer_of(&l)) {
                continue;
            }

            result_line.set_shape(l.line.clone());
            return true;
        }
        false
    }

    pub fn shove_obstacle_line(&self, world: &World<'_>, cur_line: &Line, obstacle_line: &Line, result_line: &mut Line) -> bool {
        const HULL_FAILURE_EXPANSION_FACTOR: i32 = 1000;
        let mut extra_hull_expansion = 0;
        let mut voe_start = false;
        let mut voe_end = false;

        if obstacle_line.point_count() >= 2 {
            let obstacle_ref = ItemRef::from(obstacle_line);
            if let Some(jt) = world.find_joint_for(self.current_node, obstacle_line.cpoint(0), &obstacle_ref) {
                voe_start = jt.via(world).is_some();
            }
            if let Some(jt) = world.find_joint_for(self.current_node, obstacle_line.clast_point(), &obstacle_ref) {
                voe_end = jt.via(world).is_some();
            }
        }

        result_line.clear_links();
        let via_on_end = cur_line.ends_with_via();

        let mut obstacle = obstacle_line.clone();
        let mut obs_via: Option<Via> = None;
        if obstacle.ends_with_via() {
            obs_via = Some(obstacle_line.via().clone());
            obstacle.remove_via();
        }

        if via_on_end && (!ItemRef::from(cur_line).layers_overlap(&ItemRef::from(&obstacle)) || cur_line.segment_count() == 0) {
            return self.shove_line_from_lone_via(world, cur_line, &obstacle, result_line);
        }

        let obstacle_line_width = obstacle.width();
        let mut clearance = self.get_clearance(world, ItemRef::from(cur_line), ItemRef::from(&obstacle));
        let current_line_segment_count = cur_line.segment_count();

        for attempt in 0..3 {
            let mut hulls = Vec::with_capacity(current_line_segment_count as usize + 1);

            for i in 0..current_line_segment_count {
                let seg = Segment::from_line(world, cur_line, cur_line.csegment(i));
                if cur_line.line.is_arc_segment(i as usize) {
                    clearance += ShapeArc::default_accuracy_for_pcb();
                }
                hulls.push(seg.hull(clearance + extra_hull_expansion, obstacle_line_width));
            }

            if via_on_end {
                let layer = layer_of(obstacle_line);
                let via_clearance = self.via_hull_clearance(world, cur_line, &obstacle, layer);
                hulls.push(cur_line.via().hull(via_clearance, obstacle_line_width, layer, world.iface()));
            }

            let permit_moving_start = attempt >= 2 && !voe_start;
            let permit_moving_end = attempt >= 2 && !voe_end;

            if self.shove_line_to_hull_set(world, cur_line, &obstacle, result_line, &hulls, permit_moving_start, permit_moving_end) {
                if let Some(via) = &obs_via {
                    result_line.append_via(via);
                }
                return true;
            }

            extra_hull_expansion += HULL_FAILURE_EXPANSION_FACTOR;
        }
        false
    }

    fn on_colliding_segment(&mut self, world: &mut World<'_>, current: &Line, obstacle_seg: ItemId) -> ShoveStatus {
        let mut seg_index = 0;
        let mut obstacle_line = self.assemble_line(world, obstacle_seg, Some(&mut seg_index), true);
        let mut shoved_line = obstacle_line.clone();

        if obstacle_line.has_locked_segments(world) {
            return ShoveStatus::TryWalk;
        }

        if self.shove_obstacle_line(world, current, &obstacle_line, &mut shoved_line) {
            let rank = current.rank(world);
            shoved_line.set_rank(world, rank - 1);
            shoved_line.line.simplify2(true);

            self.unwind_line_stack_line(world, &obstacle_line);
            self.replace_line(world, &mut obstacle_line, &mut shoved_line, true, false);

            if !self.push_line_stack(world, &shoved_line) {
                return ShoveStatus::Incomplete;
            }
            return ShoveStatus::Ok;
        }
        ShoveStatus::Incomplete
    }

    fn on_colliding_arc(&mut self, world: &mut World<'_>, current: &Line, obstacle_arc: ItemId) -> ShoveStatus {
        const EXTENSION_WALK_THRESHOLD: f64 = 1.0;
        let mut seg_index = 0;
        let mut obstacle_line = self.assemble_line(world, obstacle_arc, Some(&mut seg_index), false);
        let mut shoved_line = obstacle_line.clone();

        if obstacle_line.has_locked_segments(world) {
            return ShoveStatus::TryWalk;
        }

        let shove_ok = self.shove_obstacle_line(world, current, &obstacle_line, &mut shoved_line);

        let obs_len = obstacle_line.line.length() as f64;
        let shoved_len = shoved_line.line.length() as f64;
        let mut extension_factor = 0.0;
        if obs_len != 0.0 {
            extension_factor = shoved_len / obs_len - 1.0;
        }
        if extension_factor > EXTENSION_WALK_THRESHOLD {
            return ShoveStatus::TryWalk;
        }

        if shove_ok {
            let rank = current.rank(world);
            shoved_line.set_rank(world, rank - 1);
            self.replace_line(world, &mut obstacle_line, &mut shoved_line, true, false);
            if !self.push_line_stack(world, &shoved_line) {
                return ShoveStatus::Incomplete;
            }
        }
        ShoveStatus::Ok
    }

    fn on_colliding_line(&mut self, world: &mut World<'_>, current: &Line, obstacle: &mut Line, next_rank: i32) -> ShoveStatus {
        let mut shoved_line = obstacle.clone();

        if self.shove_obstacle_line(world, current, obstacle, &mut shoved_line) {
            self.replace_line(world, obstacle, &mut shoved_line, true, false);
            shoved_line.set_rank(world, next_rank);
            if !self.push_line_stack(world, &shoved_line) {
                return ShoveStatus::Incomplete;
            }
            return ShoveStatus::Ok;
        }
        ShoveStatus::Incomplete
    }

    fn on_colliding_solid(&mut self, ctx: &mut AlgoCtx<'_, '_>, current: &mut Line, obstacle: ItemId, obstacle_info: &Obstacle) -> ShoveStatus {
        let settings = ctx.settings;
        let node = self.current_node;

        if current.ends_with_via() {
            let world = &*ctx.world;
            let Some(jt_start) = world.find_joint_for(node, current.via().pos, &ItemRef::from(&*current)) else {
                return ShoveStatus::Incomplete;
            };
            let via = jt_start.link_list().iter().copied().find(|l| world.item(*l).of_kind(VIA_T));
            if let Some(via) = via {
                let obs = world.item(obstacle);
                if world.item(via).collide(obs, world, node, obs.layer()) {
                    let next_rank = obs.base().rank - 1;
                    return self.on_colliding_via(ctx, Pusher::Item(obstacle), via, obstacle_info, next_rank);
                }
            }
        }

        let world = &mut *ctx.world;
        let topo = Topology::new(node, world.iface());
        let cluster = topo.assemble_cluster(world, obstacle, current.base.layers.start(), 10.0, NetHandle::NULL);

        let mut walkaround = Walkaround::new(node, settings);
        walkaround.set_solids_only(false);
        walkaround.restrict_to_cluster(world, true, &cluster);
        walkaround.set_allowed_policies(&[WalkPolicy::Shortest]);
        walkaround.set_iteration_limit(settings.walkaround_iteration_limit);

        let current_rank = current.rank(world);
        let mut next_rank = current_rank;
        let mut walkaround_line = current.clone();
        let mut success = false;

        for attempt in 0..2 {
            next_rank = if attempt == 1 || settings.jump_over_obstacles { current_rank - 1 } else { current_rank + 10000 };

            let status = walkaround.route(world, settings, current);
            if status.status[WalkPolicy::Shortest as usize] != WalkaroundStatus::Done {
                continue;
            }

            walkaround_line = status.lines[WalkPolicy::Shortest as usize].clone();
            walkaround_line.clear_links();
            walkaround_line.unmark(world, -1);
            walkaround_line.line.simplify2(true);

            if walkaround_line.has_loops() {
                continue;
            }

            if let Some(last_line) = self.line_stack.first() {
                if ItemRef::from(last_line).collide(ItemRef::from(&walkaround_line), world, node, layer_of(last_line)) {
                    let mut dummy = last_line.clone();
                    if self.shove_obstacle_line(world, &walkaround_line, last_line, &mut dummy) {
                        success = true;
                        break;
                    }
                } else {
                    success = true;
                    break;
                }
            }
        }

        if !success {
            return ShoveStatus::Incomplete;
        }

        self.replace_line(world, current, &mut walkaround_line, true, false);
        walkaround_line.set_rank(world, next_rank);

        self.pop_line_stack(world);

        if !self.push_line_stack(world, &walkaround_line) {
            return ShoveStatus::Incomplete;
        }
        ShoveStatus::Ok
    }

    pub(super) fn push_or_shove_via(
        &mut self,
        ctx: &mut AlgoCtx<'_, '_>,
        via: ItemId,
        force: V2,
        new_rank: i32,
        dont_unwind_stack: bool,
    ) -> ShoveStatus {
        let node = self.current_node;
        let world = &mut *ctx.world;
        let via_ref = world.item(via);
        let p0 = via_ref.as_via().expect("via").pos;
        let mut p0_pushed = p0 + force;

        if force.x == 0 && force.y == 0 {
            return ShoveStatus::Ok;
        }

        let Some(jt) = world.find_joint_for(node, p0, &via_ref) else {
            return ShoveStatus::Incomplete;
        };

        if !ctx.settings.shove_vias || via_ref.base().marker & MK_LOCKED != 0 {
            return ShoveStatus::TryWalk;
        }
        if jt.is_locked() {
            return ShoveStatus::Incomplete;
        }
        let jt_links = jt.link_list().to_vec();

        while world.find_joint_for(node, p0_pushed, &via_ref).is_some() {
            p0_pushed += force.resize(2);
        }

        let mut pushed_via = via_ref.as_via().expect("via").clone_item();
        pushed_via.set_pos(p0_pushed);
        pushed_via.base.mark(via_ref.base().marker);

        let mut dragged_lines: Vec<(Line, Line)> = Vec::new();
        for item in jt_links {
            if !world.item(item).of_kind(SEGMENT_T | ARC_T) {
                continue;
            }
            let mut seg_index = 0;
            let mut first = self.assemble_line(world, item, Some(&mut seg_index), false);

            if first.has_locked_segments(world) {
                return ShoveStatus::TryWalk;
            }

            debug_assert!(seg_index == 0 || seg_index == first.segment_count() - 1);

            if seg_index == 0 {
                first.reverse();
            }

            let mut second = first.clone();
            second.clear_links();
            let index = second.line.find(p0, 0);
            second.drag_corner(p0_pushed, index, false, Default::default());
            second.line.simplify2(true);
            dragged_lines.push((first, second));
        }

        pushed_via.base.rank = new_rank;

        if !dont_unwind_stack {
            self.unwind_line_stack_linked(world, via);
        }

        let v2 = self.replace_items(world, via, Item::Via(pushed_via));

        if dragged_lines.is_empty() {
            let mut tmp_line = Line::default();
            tmp_line.link_via(world, v2);
            if !self.push_line_stack(world, &tmp_line) {
                return ShoveStatus::Incomplete;
            }
        }

        for (mut first, mut second) in dragged_lines {
            if !dont_unwind_stack {
                self.unwind_line_stack_line(world, &first);
            }

            if second.segment_count() > 0 {
                second.clear_links();
                let root_entry = self.replace_line(world, &mut first, &mut second, true, true);

                second.link_via(world, v2);

                if !dont_unwind_stack {
                    self.unwind_line_stack_line(world, &second);
                }

                second.set_rank(world, new_rank);
                self.root_entries[root_entry].new_line = Some(second.clone());

                if !self.push_line_stack(world, &second) {
                    return ShoveStatus::Incomplete;
                }
            } else {
                world.remove_line(node, &mut first);
            }
        }

        ShoveStatus::Ok
    }

    fn on_colliding_via(
        &mut self,
        ctx: &mut AlgoCtx<'_, '_>,
        current: Pusher<'_>,
        obstacle_via: ItemId,
        obstacle_info: &Obstacle,
        next_rank: i32,
    ) -> ShoveStatus {
        let force = {
            let world = &*ctx.world;
            let via_ref = world.item(obstacle_via);
            let obstacle = via_ref.as_via().expect("via");
            let current_ref = match current {
                Pusher::Line(line) => ItemRef::from(line),
                Pusher::Item(id) => world.item(id),
            };
            let clearance = self.get_clearance(world, current_ref, via_ref);

            let mut line_collision = false;
            let mut via_collision = false;
            let mut solid_collision = false;
            let mut mtv_line = V2::ZERO;
            let mut mtv_via = V2::ZERO;
            let mut mtv_solid = V2::ZERO;

            if let Pusher::Line(current_line) = current {
                let mut vtmp = obstacle.clone();
                let layer = layer_of(current_line);

                if obstacle_info.max_fanout_width > 0 && obstacle_info.max_fanout_width > obstacle.diameter(layer) {
                    vtmp.set_diameter(layer, obstacle_info.max_fanout_width);
                }

                let line_shape = current_ref.shape(-1).expect("line shape");
                line_collision = vtmp.shape(layer).expect("via shape").collide_mtv(
                    &line_shape,
                    clearance + current_line.width() / 2,
                    Some(&mut mtv_line),
                );

                if current_line.ends_with_via() {
                    let current_via = current_line.via();
                    let vtmp_ref = ItemRef::from(&vtmp);
                    let via_clearance = self.get_clearance(world, current_line.via_item(), vtmp_ref);
                    let mut layer_mtv = V2::ZERO;

                    for via_layer in current_line.via_item().relevant_shape_layers(&vtmp_ref) {
                        via_collision |= current_via.shape(via_layer).expect("via shape").collide_mtv(
                            &vtmp.shape(via_layer).expect("via shape"),
                            via_clearance,
                            Some(&mut layer_mtv),
                        );
                        if layer_mtv.squared_euclidean_norm() > mtv_via.squared_euclidean_norm() {
                            mtv_via = layer_mtv;
                        }
                    }
                }
            } else if current_ref.of_kind(SOLID_T) {
                solid_collision = current_ref.shape(-1).expect("solid shape").collide_mtv(
                    &via_ref.shape(-1).expect("via shape"),
                    clearance,
                    Some(&mut mtv_solid),
                );
            }

            if via_collision {
                mtv_via
            } else if line_collision {
                mtv_line
            } else if solid_collision {
                mtv_solid
            } else {
                V2::ZERO
            }
        };

        self.push_or_shove_via(ctx, obstacle_via, force, next_rank, false)
    }

    fn on_reverse_colliding_via(&mut self, ctx: &mut AlgoCtx<'_, '_>, current: &mut Line, obstacle_via: ItemId, obstacle_info: &Obstacle) -> ShoveStatus {
        let node = self.current_node;

        if current.ends_with_via() {
            let world = &*ctx.world;
            let obstacle_ref = world.item(obstacle_via);
            let obstacle = obstacle_ref.as_via().expect("via");
            let clearance = self.get_clearance(world, current.via_item(), obstacle_ref);
            let mut via_collision = false;

            for via_layer in current.via_item().relevant_shape_layers(&obstacle_ref) {
                via_collision |= current.via().shape(via_layer).expect("via shape").collide(
                    &obstacle.shape(via_layer).expect("via shape"),
                    clearance,
                    None,
                    None,
                );
            }

            if via_collision {
                let next_rank = current.rank(world) - 1;
                return self.on_colliding_via(ctx, Pusher::Line(current), obstacle_via, obstacle_info, next_rank);
            }
        }

        let world = &mut *ctx.world;
        let mut cur = current.clone();
        cur.clear_links();

        let obstacle = world.item(obstacle_via).as_via().expect("via").clone();
        let jt_links = world
            .find_joint_for(node, obstacle.pos, &world.item(obstacle_via))
            .expect("via joint")
            .link_list()
            .to_vec();
        let mut shoved = current.clone();
        shoved.clear_links();

        cur.remove_via();
        self.unwind_line_stack_line(world, current);

        let mut n = 0;
        for item in jt_links {
            let item_ref = world.item(item);
            if item_ref.of_kind(SEGMENT_T | ARC_T) && item_ref.layers_overlap(&ItemRef::from(&*current)) {
                let mut head = self.assemble_line(world, item, None, false);
                head.append_via(&obstacle);

                if !self.shove_obstacle_line(world, &head, &cur, &mut shoved) {
                    return ShoveStatus::Incomplete;
                }

                cur.set_shape(shoved.line.clone());
                n += 1;
            }
        }

        if n == 0 {
            let mut head = current.clone();
            head.line.clear();
            head.append_via(&obstacle);
            head.clear_links();

            if !self.shove_obstacle_line(world, &head, current, &mut shoved) {
                return ShoveStatus::Incomplete;
            }

            cur.set_shape(shoved.line.clone());
        }

        if current.ends_with_via() {
            shoved.append_via(current.via());
        }

        let current_rank = current.rank(world);
        self.unwind_line_stack_line(world, current);
        self.replace_line(world, current, &mut shoved, true, false);

        if !self.push_line_stack(world, &shoved) {
            return ShoveStatus::Incomplete;
        }

        shoved.set_rank(world, current_rank);
        ShoveStatus::Ok
    }

    pub(super) fn unwind_line_stack_linked(&mut self, world: &World<'_>, seg: ItemId) {
        let seg_is_via = world.item(seg).of_kind(VIA_T);
        let mut i = 0;
        while i < self.line_stack.len() {
            if !self.line_stack[i].contains_link(seg) {
                i += 1;
                continue;
            }
            if self.line_stack[i].ends_with_via() && !seg_is_via {
                let via = self.line_stack[i].links.iter().copied().filter(|l| world.item(*l).of_kind(VIA_T)).last();
                if let Some(via) = via {
                    let line = &mut self.line_stack[i];
                    line.clear_links();
                    line.line.clear();
                    line.link_via(world, via);
                }
                i += 1;
            } else {
                self.line_stack.remove(i);
            }
        }

        self.optimizer_queue.retain(|l| !(l.contains_link(seg) && !seg_is_via));
    }

    fn unwind_line_stack_item(&mut self, world: &World<'_>, item: ItemId) {
        if world.item(item).of_kind(SEGMENT_T | ARC_T) {
            self.unwind_line_stack_linked(world, item);
        }
    }

    fn unwind_line_stack_line(&mut self, world: &World<'_>, line: &Line) {
        for seg in &line.links {
            self.unwind_line_stack_linked(world, *seg);
        }
    }

    pub(super) fn push_line_stack(&mut self, world: &World<'_>, line: &Line) -> bool {
        if !line.is_linked() && line.segment_count() != 0 {
            return false;
        }
        self.line_stack.push(line.clone());
        self.prune_line_from_optimizer_queue(world, line);
        self.optimizer_queue.push(line.clone());
        true
    }

    fn prune_line_from_optimizer_queue(&mut self, world: &World<'_>, line: &Line) {
        self.optimizer_queue
            .retain(|queued| !line.links.iter().any(|s| queued.contains_link(*s) && !world.item(*s).of_kind(VIA_T)));
    }

    fn pop_line_stack(&mut self, world: &World<'_>) {
        let line = self.line_stack.pop().expect("line stack is not empty");
        self.prune_line_from_optimizer_queue(world, &line);
    }

    fn fixup_via_collisions(&self, world: &World<'_>, current: &Line, obs: &mut Obstacle) -> bool {
        let layer = layer_of(current);
        let item_id = obs.item.stored().expect("shove obstacle is a stored item");
        let item = world.item(item_id);

        if let Some(v) = item.as_via() {
            let jv = world.find_joint_for(self.current_node, v.pos, &item).expect("via joint");
            let mut maxw = 0;
            for link in jv.link_list() {
                let link = world.item(*link);
                if link.of_kind(SEGMENT_T | ARC_T) {
                    maxw = maxw.max(link.width());
                }
            }

            obs.max_fanout_width = 0;

            if maxw > 0 && maxw >= v.diameter(layer) {
                obs.max_fanout_width = maxw + 1;
                return true;
            }
            return false;
        }

        let Some(s) = item.as_segment() else { return false };
        let sl = item.layer();

        let ja = world.find_joint_for(self.current_node, s.seg().a, &item).expect("segment joint");
        let jb = world.find_joint_for(self.current_node, s.seg().b, &item).expect("segment joint");
        let vias = [ja.via(world), jb.via(world)];

        for v in vias.into_iter().flatten() {
            let via = world.item(v).as_via().expect("via");
            if via.diameter(sl) > s.width() {
                continue;
            }

            let mut vtest = via.clone();
            vtest.set_diameter(sl, s.width());

            if ItemRef::from(&vtest).collide(ItemRef::from(current), world, self.current_node, layer) {
                obs.item = ItemKey::Stored(v);
                obs.max_fanout_width = s.width() + 1;
                return true;
            }
        }
        false
    }

    fn patch_tadpole_via(&self, world: &World<'_>, current: &mut Line) -> bool {
        if current.line.point_count() < 1 {
            return false;
        }
        let Some(jt_via_end) = world.find_joint_for(self.current_node, current.line.clast_point(), &ItemRef::from(&*current)) else {
            return false;
        };
        let Some(via_end) = jt_via_end.via(world) else { return false };

        let colliding = world.check_colliding(self.current_node, world.item(via_end), ANY_T).is_some();

        if !current.ends_with_via() && colliding {
            current.link_via(world, via_end);
        }
        false
    }

    fn shove_iteration(&mut self, ctx: &mut AlgoCtx<'_, '_>) -> ShoveStatus {
        crate::router::pns_counters::bump(crate::router::pns_counters::Counter::ShoveIterations);
        let mut current_line = self.line_stack.last().expect("line stack is not empty").clone();
        let node = self.current_node;
        let corner_mode = ctx.settings.get_corner_mode();
        let mut st = ShoveStatus::Null;

        let mut nearest = None;
        {
            let world = &*ctx.world;
            let filter = |item: ItemRef<'_>| -> bool {
                if item.of_kind(SEGMENT_T | ARC_T | VIA_T | SOLID_T | HOLE_T) {
                    match self.find_root_line_item(item.uid()) {
                        None => self.default_policy & SHP_IGNORE == 0,
                        Some(e) => self.root_entries[e].policy & SHP_IGNORE == 0,
                    }
                } else {
                    self.default_policy & SHP_IGNORE == 0
                }
            };

            for search_order in [SOLID_T, VIA_T, SEGMENT_T, HOLE_T] {
                let opts = CollisionSearchOptions { kind_mask: search_order, filter: Some(&filter), ..CollisionSearchOptions::default() };
                nearest = world.nearest_obstacle(node, &current_line, &opts, corner_mode, &mut SidesSeen::default());
                if nearest.is_some() {
                    break;
                }
            }
        }

        let Some(mut nearest) = nearest else {
            self.line_stack.pop();
            return ShoveStatus::Ok;
        };

        self.fixup_via_collisions(ctx.world, &current_line, &mut nearest);

        let ni = nearest.item.stored().expect("shove obstacle is a stored item");
        self.unwind_line_stack_item(ctx.world, ni);

        let (ni_kind, ni_rank) = {
            let ni_ref = ctx.world.item(ni);
            (ni_ref.kind(), ni_ref.base().rank)
        };

        if ni_kind != SOLID_T && ni_rank >= 0 && ni_rank > current_line.rank(ctx.world) {
            match ni_kind {
                VIA_T => {
                    self.patch_tadpole_via(ctx.world, &mut current_line);

                    let via_collides = current_line.ends_with_via() && {
                        let world = &*ctx.world;
                        let ni_ref = world.item(ni);
                        ni_ref.collide(current_line.via_item(), world, node, ni_ref.layer())
                    };

                    st = if via_collides {
                        self.on_colliding_via(ctx, Pusher::Line(&current_line), ni, &nearest, ni_rank + 1)
                    } else {
                        self.on_reverse_colliding_via(ctx, &mut current_line, ni, &nearest)
                    };
                }
                SEGMENT_T => {
                    let rev_line = self.assemble_line(ctx.world, ni, None, false);

                    self.pop_line_stack(ctx.world);
                    self.unwind_line_stack_line(ctx.world, &rev_line);
                    self.patch_tadpole_via(ctx.world, &mut current_line);

                    let via_collides = current_line.ends_with_via() && {
                        let world = &*ctx.world;
                        current_line.via_item().collide(world.item(ni), world, node, layer_of(&current_line))
                    };

                    if via_collides {
                        let via = current_line.via();
                        let vh = ViaHandle { valid: true, pos: via.pos, layers: via.base.layers, net: via.base.net };
                        st = match ctx.world.find_via_by_handle(node, &vh) {
                            None => ShoveStatus::Incomplete,
                            Some(rvia) => {
                                let next_rank = rev_line.rank(ctx.world) + 1;
                                self.on_colliding_via(ctx, Pusher::Line(&rev_line), rvia, &nearest, next_rank)
                            }
                        };
                    } else {
                        let next_rank = rev_line.rank(ctx.world) + 1;
                        st = self.on_colliding_line(ctx.world, &rev_line, &mut current_line, next_rank);
                    }

                    if !self.push_line_stack(ctx.world, &rev_line) {
                        return ShoveStatus::Incomplete;
                    }
                }
                ARC_T => {
                    let rev_line = self.assemble_line(ctx.world, ni, None, false);

                    self.pop_line_stack(ctx.world);
                    let next_rank = rev_line.rank(ctx.world) - 1;
                    st = self.on_colliding_line(ctx.world, &rev_line, &mut current_line, next_rank);

                    if !self.push_line_stack(ctx.world, &rev_line) {
                        return ShoveStatus::Incomplete;
                    }
                }
                _ => {}
            }
        } else {
            match ni_kind {
                SEGMENT_T => {
                    st = self.on_colliding_segment(ctx.world, &current_line, ni);
                    if st == ShoveStatus::TryWalk {
                        st = self.on_colliding_solid(ctx, &mut current_line, ni, &nearest);
                    }
                }
                ARC_T => {
                    st = self.on_colliding_arc(ctx.world, &current_line, ni);
                    if st == ShoveStatus::TryWalk {
                        st = self.on_colliding_solid(ctx, &mut current_line, ni, &nearest);
                    }
                }
                VIA_T => {
                    let next_rank = current_line.rank(ctx.world) - 1;
                    st = self.on_colliding_via(ctx, Pusher::Line(&current_line), ni, &nearest, next_rank);
                    if st == ShoveStatus::TryWalk {
                        st = self.on_colliding_solid(ctx, &mut current_line, ni, &nearest);
                    }
                }
                HOLE_T | SOLID_T => {
                    st = self.on_colliding_solid(ctx, &mut current_line, ni, &nearest);
                }
                _ => {}
            }
        }

        st
    }

    pub(super) fn shove_main_loop(&mut self, ctx: &mut AlgoCtx<'_, '_>) -> ShoveStatus {
        let mut st = ShoveStatus::Ok;
        self.affected_area = None;

        let iter_limit = ctx.settings.shove_iteration_limit;
        let mut time_limit = ctx.settings.shove_time_limit();

        self.iter = 0;
        time_limit.restart();

        while !self.line_stack.is_empty() {
            st = self.shove_iteration(ctx);
            self.iter += 1;

            if st == ShoveStatus::Incomplete || time_limit.expired() || self.iter >= iter_limit {
                st = ShoveStatus::Incomplete;
                break;
            }
        }
        st
    }
}
