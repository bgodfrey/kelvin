use crate::geom::V2;

use super::super::pns_algo_base::AlgoCtx;
use super::super::pns_item::{ItemRef, ANY_T};
use super::super::pns_line::Line;
use super::super::pns_node::{NodeId, World};
use super::super::pns_optimizer::{Optimizer, MERGE_SEGMENTS};
use super::super::pns_walkaround::{WalkPolicy, Walkaround, WalkaroundStatus};

const STRETCH: f64 = 1.5;

fn free(world: &World<'_>, node: NodeId, line: &Line) -> bool {
    world.check_colliding(node, ItemRef::from(line), ANY_T).is_none()
}

fn around(ctx: &AlgoCtx<'_, '_>, node: NodeId, line: Line) -> Line {
    if free(ctx.world, node, &line) {
        return line;
    }
    let mut walkaround = Walkaround::new(node, ctx.settings);
    walkaround.set_allowed_policies(&[WalkPolicy::Shortest]);
    walkaround.set_length_limit(true, STRETCH);
    let mut result = walkaround.route(ctx.world, ctx.settings, &line);
    let shortest = WalkPolicy::Shortest as usize;
    if result.status[shortest] == WalkaroundStatus::Done { std::mem::take(&mut result.lines[shortest]) } else { line }
}

pub(in crate::router) fn tidied(ctx: &mut AlgoCtx<'_, '_>, node: NodeId, line: Line) -> Line {
    let line = around(ctx, node, line);
    let mut tidy = line.clone();
    Optimizer::optimize_line(&mut tidy, MERGE_SEGMENTS, ctx.world, node, ctx.settings.get_corner_mode(), V2::ZERO);
    if free(ctx.world, node, &tidy) { tidy } else { line }
}
