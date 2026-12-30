use crate::pcb::layer::{B_CU, F_CU, PcbLayerId};

use super::super::ghost::{GhostEffort, Head, Quest};
use super::super::maze::Patience;
use super::super::pns_item::{ItemRef, NetHandle};
use super::super::pns_kicad_iface::Preview;
use super::super::pns_placement_algo::Placer;
use super::super::pns_layerset::PnsLayerRange;
use super::super::pns_router::{commit_routing, Router, RouterIface};
use super::RouterTool;

fn at_the_head(router: &mut Router<'_>) -> Option<Head> {
    let layer = router.get_current_layer();
    let placer = router.placer()?;
    Some(Head { end: placer.current_end(), layer, node: placer.current_node(true)? })
}

impl RouterTool {
    pub fn patience(&self) -> Patience {
        self.state.patience.clone()
    }

    pub fn find_ghost(&mut self, effort: GhostEffort) -> Option<(i64, usize)> {
        self.with(|iface, router, state| {
            state.ghosts.ghost = None;
            if matches!(router.placer(), Some(Placer::Ribbon(_))) {
                if effort == GhostEffort::Full {
                    router.ghost_of_ribbon(&state.patience);
                }
                let Some(Placer::Ribbon(ribbon)) = router.placer() else { return None };
                let longest = ribbon.ghost().iter().map(|line| line.line.length()).max()?;
                return Some((longest, 0));
            }
            if !router.routing_in_progress() || router.is_placing_via() || router.current_line().is_none() {
                return None;
            }
            let Some((goal, goal_layers, target)) = router.get_nearest_ratnest_anchor() else { return None };
            let head = at_the_head(router)?;
            let net = router.get_current_nets()[0];
            let through = PnsLayerRange::new(iface.get_pns_layer_from_board_layer(F_CU.0), iface.get_pns_layer_from_board_layer(B_CU.0));
            let sizes = router.sizes().clone();
            let paired = router.get_rule_resolver().is_some_and(|rules| rules.dp_coupled_net(net) != NetHandle::NULL);
            let ways: Vec<_> = (through.start()..=through.end()).map(|layer| state.ghosts.ways(PcbLayerId(iface.get_board_layer_from_pns_layer(layer)), paired)).collect();
            state.ghosts.find(&mut router.algo_ctx(), &sizes, Quest { net, target, goal, goal_layers, through, paired }, &head, &ways, effort, &state.patience);
            let ghost = state.ghosts.ghost.as_ref()?;
            Some((ghost.lines.iter().map(|line| line.line.length()).sum(), ghost.vias.len()))
        })
    }

    pub fn ghost_preview(&mut self) -> Preview {
        self.with(|iface, router, state| {
            if let Some(Placer::Ribbon(ribbon)) = router.placer() {
                return iface.drawn(ribbon.ghost().iter().map(ItemRef::from));
            }
            let Some(ghost) = &state.ghosts.ghost else { return Preview::default() };
            iface.drawn(ghost.lines.iter().map(ItemRef::from).chain(ghost.vias.iter().map(ItemRef::from)))
        })
    }

    pub fn take_ghost(&mut self) -> bool {
        let taken = self.with(|_, router, state| {
            if matches!(router.placer(), Some(Placer::Ribbon(_))) {
                return router.take_ribbon_ghost();
            }
            let Some(ghost) = state.ghosts.ghost.take() else { return false };
            if at_the_head(router).is_none_or(|head| head.node != ghost.node) {
                return false;
            }
            let end = router.placer().map(|placer| placer.current_end());
            if router.current_line().is_some_and(|line| line.segment_count() > 0) && !end.is_some_and(|end| router.fix_route(end, None, true, false)) {
                return false;
            }
            let Some(node) = router.placer().and_then(|placer| placer.current_node(true)) else { return false };
            let world = router.get_world_mut();
            world.kill_children(node);
            for mut line in ghost.lines {
                world.add_line(node, &mut line, false);
            }
            for via in ghost.vias {
                world.add_via(node, via);
            }
            commit_routing(world, node);
            router.stop_routing();
            true
        });
        if taken {
            self.commit_and_finish();
        }
        taken
    }
}
