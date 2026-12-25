use std::cell::Cell;

use super::super::maze::Patience;
use super::super::pns_algo_base::AlgoCtx;
use super::super::pns_line::Line;
use super::{Aim, From, Reach, RibbonPlacer, HOMEWARD_EFFORT};

impl RibbonPlacer {
    pub(in crate::router) fn find_ghost(&mut self, ctx: &mut AlgoCtx<'_, '_>, patience: &Patience) {
        let Some(mut shown) = self.shown.take_if(|shown| shown.aim == Aim::Cursor && shown.ghost.is_none()) else { return };
        let strands = self.strands.clone();
        let loom = self.loom.take();
        self.strands = shown.order.iter().map(|strand| strands[*strand].clone()).collect();
        (self.patience, self.allowed) = (patience.clone(), Cell::new(HOMEWARD_EFFORT));
        let node = self.with_heads(ctx.world, &shown);
        self.push_stop(ctx.world, node, From::Scattered(shown.heads.iter().map(|head| (head.clast_point(), Reach::default())).collect()));
        let mut found = self.ghost_loom.take().filter(|(order, stops, _)| *order == shown.order && *stops == self.stops.len()).map(|(_, _, loom)| loom);
        shown.ghost = self.homeward(ctx, &mut found).map(|ghost| ghost.heads);
        self.ghost_loom = found.map(|loom| (shown.order.clone(), self.stops.len(), loom));
        self.stops.pop();
        ctx.world.kill_children(node);
        ctx.world.delete_node(node);
        (self.strands, self.loom, self.shown) = (strands, loom, Some(shown));
    }

    pub(in crate::router) fn ghost(&self) -> &[Line] {
        self.shown.as_ref().and_then(|shown| shown.ghost.as_deref()).unwrap_or_default()
    }

    pub(in crate::router) fn take_ghost(&mut self, ctx: &mut AlgoCtx<'_, '_>) -> bool {
        let Some(ghost) = self.shown.as_mut().and_then(|shown| shown.ghost.take()) else { return false };
        self.fix_route(ctx);
        let node = self.stop().node;
        for mut line in ghost {
            ctx.world.add_line(node, &mut line, false);
        }
        self.commit_placement(ctx)
    }
}
