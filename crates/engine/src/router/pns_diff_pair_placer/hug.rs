use crate::geom::V2;

use super::super::pns_algo_base::AlgoCtx;
use super::super::pns_item::{ItemRef, ANY_T};
use super::super::pns_line_placer::hug::{octilinear_distance, HUG_DETOUR_PITCHES};
use super::super::pns_routing_settings::PnsMode;
use super::DiffPairPlacer;

impl DiffPairPlacer {
    pub(in crate::router) fn pending_hug(&self) -> bool {
        self.pending_hug
    }

    pub(in crate::router) fn settle_hug(&mut self, ctx: &mut AlgoCtx<'_, '_>) -> bool {
        self.move_to(ctx, self.current_end, self.current_end_item)
    }

    pub(super) fn preview_hug(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2) -> bool {
        let previous = self.current_node;
        let trace = self.current_trace.clone();
        let valid = self.current_trace_ok;
        let snap = self.snap_on_target;
        self.current_node = Some(self.shove().settled_node());
        if self.rh_mark_obstacles(ctx, p) && self.head_fixable() {
            self.shove().release(ctx.world);
            return true;
        }
        self.current_trace = trace;
        self.current_trace_ok = valid;
        self.current_node = previous;
        self.snap_on_target = snap;
        self.fit_ok = false;
        self.head_fitted = false;
        self.pending_hug = true;
        false
    }

    pub(super) fn rh_hug_then_shove(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2) -> bool {
        let settled = self.shove().settled_node();
        let saved_node = self.current_node;
        let saved_trace = self.current_trace.clone();
        let saved_fit_ok = self.fit_ok;
        let saved_trace_ok = self.current_trace_ok;
        let saved_head_fitted = self.head_fitted;
        let saved_snap = self.snap_on_target;
        let saved_prev_pair = self.prev_pair.clone();

        self.current_node = Some(settled);

        let mut walk_settings = ctx.settings.clone();
        walk_settings.set_mode(PnsMode::Walkaround);

        let walked = {
            let mut walk_ctx =
                AlgoCtx { world: &mut *ctx.world, settings: &walk_settings, visible_view_area: ctx.visible_view_area, failure_reason: &mut *ctx.failure_reason };
            self.rh_walk_only(&mut walk_ctx, p)
        };

        if walked && self.head_fixable() {
            let node = self.node();
            let line_p = self.current_trace.pline().clone();
            let line_n = self.current_trace.nline().clone();
            let clear_p = ctx.world.check_colliding(node, ItemRef::from(&line_p), ANY_T).is_none();
            let clear_n = ctx.world.check_colliding(node, ItemRef::from(&line_n), ANY_T).is_none();

            if clear_p && clear_n {
                let width = i64::from(self.sizes.diff_pair_width);
                let gap = i64::from(self.sizes.diff_pair_gap);
                let clearance = i64::from(self.sizes.clearance);

                let end_p = self.current_trace.cp().clast_point();
                let end_n = self.current_trace.cn().clast_point();
                let mid = V2::new(end_p.x.midpoint(end_n.x), end_p.y.midpoint(end_n.y));

                let mut reach = clearance + (gap + 2 * width) / 2;
                if self.current_trace.ends_with_vias() {
                    reach += i64::from(self.sizes.via_diameter) / 2;
                }
                let near = i64::from((mid - p).euclidean_norm()) <= reach;

                let accepted = if near {
                    match &self.prev_pair {
                        Some(prev) => {
                            let prev_mid = V2::new(prev.anchor_p().x.midpoint(prev.anchor_n().x), prev.anchor_p().y.midpoint(prev.anchor_n().y));
                            let direct = octilinear_distance(prev_mid, p);
                            let longer = line_p.line.length().max(line_n.line.length());
                            let detour_limit = (direct / 2).max(HUG_DETOUR_PITCHES * (width + clearance));
                            longer - direct <= detour_limit
                        }
                        None => false,
                    }
                } else {
                    false
                };

                if accepted {
                    self.shove().release(ctx.world);
                    self.current_node = Some(settled);
                    return true;
                }
            }
        }

        self.current_trace = saved_trace;
        self.fit_ok = saved_fit_ok;
        self.current_trace_ok = saved_trace_ok;
        self.head_fitted = saved_head_fitted;
        self.snap_on_target = saved_snap;
        self.prev_pair = saved_prev_pair;
        self.current_node = saved_node;
        self.rh_shove_only(ctx, p)
    }
}
