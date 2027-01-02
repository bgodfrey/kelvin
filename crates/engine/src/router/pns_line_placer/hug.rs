use crate::geom::V2;

use super::super::pns_algo_base::AlgoCtx;
use super::super::pns_line::Line;
use super::super::pns_routing_settings::PnsMode;
use super::LinePlacer;

pub(crate) const HUG_DETOUR_PITCHES: i64 = 10;

pub(crate) fn octilinear_distance(a: V2, b: V2) -> i64 {
    let dx = i64::from(a.x.abs_diff(b.x));
    let dy = i64::from(a.y.abs_diff(b.y));
    let (long, short) = if dx > dy { (dx, dy) } else { (dy, dx) };
    long + (short as f64 * (std::f64::consts::SQRT_2 - 1.0)) as i64
}

impl LinePlacer {
    pub(super) fn rh_hug_then_shove(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2, new_head: &mut Line, new_tail: &mut Line) -> bool {
        if let Some(end) = self.end_item
            && let Some(owner) = ctx.world.owner(end)
            && self.shove().is_unlocked_tag(owner)
        {
            return self.rh_shove_only(ctx, p, new_head, new_tail);
        }
        let settled = self.shove().settled_node();
        let saved_node = self.current_node;
        let saved_head = self.head.clone();
        let saved_tail = self.tail.clone();
        let old_tail_len = self.tail.line.length();
        let p_start = self.p_start;

        self.current_node = Some(settled);

        let mut walk_settings = ctx.settings.clone();
        walk_settings.set_mode(PnsMode::Walkaround);

        let walked = {
            let mut walk_ctx =
                AlgoCtx { world: &mut *ctx.world, settings: &walk_settings, visible_view_area: ctx.visible_view_area, failure_reason: &mut *ctx.failure_reason };
            self.rh_walk_only(&mut walk_ctx, p, new_head, new_tail)
        };

        if walked {
            let width = i64::from(new_head.width());
            let clearance = i64::from(self.sizes.clearance);
            let reach = if new_head.ends_with_via() { clearance + i64::from(self.sizes.via_diameter) / 2 } else { clearance + width / 2 };
            let near = i64::from((new_head.clast_point() - p).euclidean_norm()) <= reach;

            let direct = octilinear_distance(p_start, p);
            let extra = new_tail.line.length() + new_head.line.length() - (old_tail_len + direct);
            let detour_limit = (direct / 2).max(HUG_DETOUR_PITCHES * (width + clearance));

            if near && extra <= detour_limit {
                self.shove_mut().release(ctx.world);
                self.current_node = Some(settled);
                return true;
            }
        }

        self.head = saved_head;
        self.tail = saved_tail;
        self.current_node = saved_node;
        self.rh_shove_only(ctx, p, new_head, new_tail)
    }
}
