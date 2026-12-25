use std::collections::BTreeMap;

use crate::geom::vector2d::V2D;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::layer::{PcbLayerId, B_CU, F_CU};

use super::super::pns_item::{ItemId, NetHandle, SOLID_T, VIA_T};
use super::super::pns_kicad_iface::{net_handle, KicadIface};
use super::super::pns_layerset::PnsLayerRange;
use super::super::pns_node::World;
use super::super::pns_placement_algo::Placer;
use super::super::pns_router::{Router, RouterIface};
use super::super::pns_topology::Topology;
use super::super::ribbon::{Reach, RibbonBlocked, RibbonPlacer, Strand, StrandSize, Target};
use super::{RouteFailure, RouterTool};

const MOST_STRANDS: usize = 64;

fn strand_size(iface: &KicadIface<'_>, router: &Router<'_>, layer: i32, item: ItemId, at: V2) -> StrandSize {
    let mut sizes = router.sizes().clone();
    iface.set_start_layer_from_pcbnew(PcbLayerId(iface.get_board_layer_from_pns_layer(layer)));
    iface.import_sizes(router.get_world(), &mut sizes, Some(router.get_world().item(item)), V2D::from(at));
    StrandSize { width: sizes.track_width, via_diameter: sizes.via_diameter, via_drill: sizes.via_drill }
}

impl RouterTool {
    pub fn start_ribbon(&mut self, at: V2, items: &[Kiid], nets: &[i32]) -> Result<(), RouteFailure> {
        self.with(|iface, router, state| {
            let world = router.get_world();
            let mut offers: BTreeMap<NetHandle, Vec<(ItemId, V2)>> = BTreeMap::new();
            let mut offer = |id: ItemId| {
                let item = world.item(id);
                if item.net().is_null() || !item.is_routable() {
                    return;
                }
                let is_free = |end: V2| world.find_joint_for(World::ROOT, end, &item).is_some_and(|joint| joint.link_list().len() == 1);
                let ends = if item.of_kind(SOLID_T | VIA_T) { vec![item.anchor(0)] } else { (0..item.anchor_count()).map(|index| item.anchor(index)).filter(|end| is_free(*end)).collect() };
                if !ends.is_empty() {
                    offers.entry(item.net()).or_default().extend(ends.into_iter().map(|end| (id, end)));
                }
            };
            items.iter().flat_map(|uuid| world.find_items_by_uuid(World::ROOT, *uuid)).for_each(&mut offer);
            for net in nets.iter().map(|net| net_handle(*net)) {
                world.all_items_in_net(World::ROOT, net, SOLID_T | VIA_T).into_iter().for_each(&mut offer);
            }
            let away = |from: V2| move |(_, end): &&(ItemId, V2)| (*end - from).squared_euclidean_norm();
            let side = offers.values().flatten().min_by_key(away(at)).map_or(at, |(_, end)| *end);
            let starts: BTreeMap<NetHandle, (ItemId, V2)> = offers.iter().filter_map(|(net, ends)| Some((*net, *ends.iter().min_by_key(away(side))?))).collect();
            if starts.len() < 2 {
                return Err(RouteFailure::new("A ribbon needs pads of at least two nets", at));
            }
            if starts.len() > MOST_STRANDS {
                return Err(RouteFailure::new(format!("A ribbon holds at most {MOST_STRANDS} traces; {} are selected", starts.len()), at));
            }
            let through = PnsLayerRange::new(iface.get_pns_layer_from_board_layer(F_CU.0), iface.get_pns_layer_from_board_layer(B_CU.0));
            let active = iface.get_pns_layer_from_board_layer(state.active_layer.0);
            let shared = |layer: &i32| starts.values().all(|(id, _)| world.item(*id).layers().overlaps_layer(*layer));
            let Some(layer) = std::iter::once(active).chain(through.start()..=through.end()).find(shared) else {
                return Err(RouteFailure::new("The selected pads share no copper layer", at));
            };
            let topology = Topology::new(World::ROOT, Some(iface));
            let strands: Vec<Strand> = starts
                .into_iter()
                .map(|(net, (id, start))| {
                    let item = world.item(id);
                    let joint = world.find_joint_for(World::ROOT, start, &item);
                    let target = joint.and_then(|joint| topology.nearest_unconnected_item(world, joint, SOLID_T | VIA_T)).map(|(target, anchor)| {
                        let target = world.item(target);
                        let at = target.anchor(anchor);
                        Target { at, layers: target.layers(), reach: Reach::of(&target, at, layer) }
                    });
                    Strand { net, start, reach: Reach::of(&item, start, layer), layers: item.layers(), size: strand_size(iface, router, layer, id, start), target }
                })
                .collect();
            state.highlight = strands.iter().map(|strand| strand.net).collect();
            state.active_layer = PcbLayerId(iface.get_board_layer_from_pns_layer(layer));
            state.original_active_layer = state.active_layer;
            (state.start_item, state.start_snap, state.end_item, state.end_snap) = (None, at, None, at);
            let pair = state.layer_pairs.current_layer_pair();
            let mut sizes = router.sizes().clone();
            sizes.add_layer_pair(iface.get_pns_layer_from_board_layer(pair.layer_a.0), iface.get_pns_layer_from_board_layer(pair.layer_b.0));
            router.update_sizes(&sizes);
            if !router.start_ribbon(RibbonPlacer::new(strands, layer, through)) {
                return Err(RouteFailure::new("These pads cannot start a ribbon", at));
            }
            Ok(())
        })
    }

    pub fn ribbon_blocked(&mut self) -> Option<RibbonBlocked> {
        self.with(|_, router, _| match router.placer() {
            Some(Placer::Ribbon(ribbon)) => ribbon.blocked(),
            _ => None,
        })
    }
}
