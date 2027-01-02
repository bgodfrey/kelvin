use crate::geom::direction45::Direction45;
use crate::geom::V2;

use super::super::clean::stays_clear;
use super::super::pns_algo_base::AlgoCtx;
use super::super::pns_item::{ItemRef, ANY_T, VIA_T};
use super::super::pns_line_placer::hug::HUG_DETOUR_PITCHES;
use super::super::pns_router::{DM_ARC, DM_CORNER, DM_SEGMENT, DM_VIA};
use super::Dragger;

impl Dragger {
    pub(super) fn drag_hug(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2) -> bool {
        self.slide(ctx, p, None) || self.drag_shove(ctx, p)
    }

    pub(in crate::router) fn follow_hug(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2) -> Option<bool> {
        if self.free_angle_mode || self.force_mark_obstacles_mode || self.last_node.is_none() || (self.mode == DM_VIA && self.initial_vias.len() != 1) {
            return None;
        }
        self.mouse_trail_tracer.add_trail_point(p);
        let previous = self.last_node.take();
        let items = std::mem::take(&mut self.dragged_items);
        let valid = self.drag_status;
        if self.slide(ctx, p, previous) {
            self.last_valid_point = p;
        } else {
            if let Some(branch) = self.last_node.take() {
                ctx.world.delete_node(branch);
            }
            self.last_node = previous;
            self.dragged_items = items;
            self.drag_status = valid;
        }
        Some(self.drag_status)
    }

    fn slide(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2, previous: Option<super::NodeId>) -> bool {
        let mut plain = self.dragged_line.clone();
        match self.mode {
            DM_ARC => plain.drag_arc(p, self.dragged_segment_index),
            DM_SEGMENT => plain.drag_segment(p, self.dragged_segment_index, false, false, false),
            DM_CORNER => plain.drag_corner(p, self.dragged_segment_index, self.free_angle_mode, Direction45::default()),
            _ => {}
        }

        let moved = if previous.is_some() && self.mode == DM_VIA {
            let node = self.replace_last_node(ctx.world, self.pre_drag_node);
            self.drag_vias_mark_obstacles(ctx, &self.initial_vias.clone(), node, p)
        } else {
            if previous.is_some() && ctx.world.check_colliding(self.world, ItemRef::from(&plain), ANY_T).is_some() {
                return false;
            }
            self.drag_walkaround(ctx, p)
        };
        if !moved || self.dragged_items.empty() {
            return false;
        }

        let node = self.current_node();
        let clear = self.dragged_items.items.iter().all(|entry| stays_clear(ctx.world, node, entry.get(ctx.world), &self.close_at_start));
        if !clear {
            return false;
        }

        let resolver = ctx.world.get_rule_resolver().expect("dragger needs a rule resolver");
        let width = i64::from(self.dragged_line.width());
        let clearance = i64::from(resolver.clearance(ItemRef::from(&self.dragged_line), None, false));

        let near = match self.mode {
            DM_SEGMENT | DM_CORNER | DM_ARC => {
                let walked = self
                    .dragged_items
                    .items
                    .iter()
                    .find_map(|entry| entry.get(ctx.world).as_line().map(|line| (line.line.nearest_point(p, true), line.line.length())));
                match walked {
                    Some((nearest, walked_len)) => {
                        let reach = clearance + width / 2;
                        let detour_limit = HUG_DETOUR_PITCHES * (width + clearance);
                        i64::from((nearest - p).euclidean_norm()) <= reach && walked_len - plain.line.length() <= detour_limit
                    }
                    None => false,
                }
            }
            DM_VIA => {
                let vias: Vec<(V2, i64)> = self
                    .dragged_items
                    .items
                    .iter()
                    .filter_map(|entry| {
                        let item = entry.get(ctx.world);
                        if !item.of_kind(VIA_T) {
                            return None;
                        }
                        let via = item.as_via()?;
                        Some((via.pos, i64::from(via.diameter(0))))
                    })
                    .collect();
                vias.len() == self.initial_vias.len()
                    && !vias.is_empty()
                    && vias.iter().enumerate().all(|(i, (pos, diameter))| {
                        i64::from((*pos - self.via_target(i, p)).euclidean_norm()) <= clearance + diameter / 2
                    })
            }
            _ => false,
        };

        if !near {
            return false;
        }

        if self.mode != DM_VIA {
            let Some(line) = self.dragged_items.items.iter().find_map(|entry| entry.get(ctx.world).as_line()) else {
                return false;
            };
            self.last_drag_solution = line.clone();
        }
        if let Some(previous) = previous {
            ctx.world.delete_node(previous);
        }
        if let Some(shove) = self.shove.as_mut() {
            shove.release(ctx.world);
        }
        self.dragged_vias = self.initial_vias.clone();
        self.drag_status = true;
        true
    }
}
