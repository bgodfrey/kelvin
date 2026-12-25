use crate::geom::V2;

use super::super::pns_algo_base::AlgoCtx;
use super::super::pns_item::{ItemRef, ANY_T};
use super::super::pns_node::World;
use super::frame::{Frame, Heading};
use super::{Aim, RibbonBlocked, RibbonPlacer};

const RINGS: i64 = 16;
const RING: i64 = 400_000;
const SITES_IN_HAND: usize = 2;
const SITES_AT_REST: usize = 24;

impl RibbonPlacer {
    fn has_room_for_vias(&self, world: &World<'_>, order: &[usize], at: V2) -> bool {
        let free = |strand: usize, at: V2| world.check_colliding(self.stop().node, ItemRef::from(&self.via(strand, at)), ANY_T).is_none();
        self.via_banks(world, order, at).iter().any(|bank| bank.order.iter().zip(&bank.strands).all(|(&strand, points)| free(strand, points[0])))
    }

    pub(super) fn show_vias_near(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2) -> bool {
        let order: Vec<usize> = (0..self.strands.len()).collect();
        let tried = if self.at_rest { SITES_AT_REST } else { SITES_IN_HAND };
        for centre in [p, self.current_end()] {
            let ring = |ring: i64| Heading::all().map(move |heading| Frame { origin: centre, heading }).map(move |frame| frame.point(frame.steps_for((ring * RING) as f64), 0));
            let sites: Vec<V2> = (1..=RINGS).flat_map(ring).filter(|at| self.has_room_for_vias(ctx.world, &order, *at)).take(tried).collect();
            if sites.into_iter().any(|at| self.show(ctx, at, Aim::Vias)) {
                return true;
            }
        }
        self.rest_waits |= !self.at_rest;
        self.blocked = Some(RibbonBlocked::NoRoomForVias);
        false
    }
}
