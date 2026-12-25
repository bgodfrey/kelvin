use super::clean::is_clean;
use super::pns_algo_base::AlgoCtx;
use super::pns_item::{ItemRef, ANY_T};
use super::pns_line::Line;
use super::pns_node::{NodeId, World};
use super::pns_shove::{Shove, ShoveStatus, SHP_SHOVE};

pub(super) struct Room {
    pub(super) top: NodeId,
    pub(super) node: NodeId,
}

pub(super) fn drop_branch(world: &mut World<'_>, top: NodeId) {
    world.kill_children(top);
    world.delete_node(top);
}

pub(super) fn shoved_aside(ctx: &mut AlgoCtx<'_, '_>, from: NodeId, heads: &[Line]) -> Option<Room> {
    let top = ctx.world.branch(from);
    let mut shove = Shove::new(top);
    for head in heads {
        shove.add_heads_line(ctx.world, head, SHP_SHOVE);
    }
    let ran = shove.run(ctx) == ShoveStatus::Ok;
    let node = shove.current_node();
    let kept = |index: usize| !shove.heads_modified(index as i32) || shove.get_modified_head(index).line.cpoints() == heads[index].line.cpoints();
    if ran && (0..heads.len()).all(kept) && heads.iter().all(|head| ctx.world.check_colliding(node, ItemRef::from(head), ANY_T).is_none()) && is_clean(ctx.world, from, node) {
        return Some(Room { top, node });
    }
    drop_branch(ctx.world, top);
    None
}
