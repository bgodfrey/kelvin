use std::collections::BTreeSet;

use crate::geom::seg::Seg;
use crate::geom::shape::ShapeRef;
use crate::geom::V2;
use crate::pcb::layer::{PcbLayerId, B_CU, F_CU};
use crate::router::pns_item::{ItemKey, ItemRef, NetHandle, ARC_T, SEGMENT_T, VIA_T};
use crate::router::pns_kicad_iface::net_code;
use crate::router::pns_layerset::PnsLayerRange;
use crate::router::pns_node::{CollisionSearchOptions, World};
use crate::router::pns_router::RouterIface;
use crate::router::pns_segment::Segment;
use crate::router::pns_via::{StackMode, Via, ViaType};

use super::RouterTool;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FieldProbe {
    Track { layer: PcbLayerId, width: i32 },
    Via { diameter: i32, drill: i32 },
    Blind { ends: [PcbLayerId; 2], diameter: i32, drill: i32 },
}

impl RouterTool {
    pub fn pair_sizes(&mut self) -> (i32, i32, i32) {
        self.with(|_, router, _| {
            let sizes = router.sizes();
            (sizes.diff_pair_width, sizes.diff_pair_gap, sizes.diff_pair_via_gap())
        })
    }

    pub fn clearances_read_only_item_classes(&self) -> bool {
        self.iface().rules().class_only_clearances
    }

    pub fn visit_obstacles(&mut self, net: NetHandle, partner: Option<NetHandle>, own_gap: Option<i32>, probe: FieldProbe, centre: V2, radius: i32, visit: &mut dyn FnMut(ShapeRef<'_>, i32, i32)) {
        self.visit_obstacle_items(net, partner, None, own_gap, probe, centre, radius, &mut |shape, reach, net, _| visit(shape, reach, net));
    }

    pub(crate) fn visit_obstacle_items(&mut self, net: NetHandle, partner: Option<NetHandle>, only: Option<NetHandle>, own_gap: Option<i32>, probe: FieldProbe, centre: V2, radius: i32, visit: &mut dyn FnMut(ShapeRef<'_>, i32, i32, Option<crate::kiid::Kiid>)) {
        self.with(|iface, router, _| {
            let world = router.get_world();
            let foreign = |item: ItemRef<'_>| partner != Some(item.net()) && only.is_none_or(|only| only == item.net());
            let own = |item: ItemRef<'_>| item.net() == net && matches!(item.kind(), SEGMENT_T | ARC_T | VIA_T);
            let options = match own_gap {
                None => CollisionSearchOptions { filter: Some(&foreign), ..CollisionSearchOptions::default() },
                Some(_) => CollisionSearchOptions { filter: Some(&own), different_nets_only: false, override_clearance: 0, ..CollisionSearchOptions::default() },
            };
            let mut found = BTreeSet::new();
            match probe {
                FieldProbe::Track { layer, width } => {
                    let pns_layer = iface.get_pns_layer_from_board_layer(layer.0);
                    let mut segment = Segment::new(Seg::new(centre, centre), net);
                    segment.set_width(2 * radius);
                    segment.base.set_layer(pns_layer);
                    let head = ItemRef::from(&segment);
                    world.query_colliding(World::ROOT, head, &mut found, &options);
                    for obstacle in &found {
                        let item = world.resolve(obstacle.item, head);
                        if let Some(shape) = item.shape(pns_layer) {
                            visit(shape, own_gap.unwrap_or(obstacle.clearance) + width / 2, net_code(item.net()), item.board_item().map(|parent| parent.uuid));
                        }
                    }
                }
                FieldProbe::Via { diameter, drill } | FieldProbe::Blind { diameter, drill, .. } => {
                    let (ends, kind) = if let FieldProbe::Blind { ends, .. } = probe { (ends, ViaType::Blind) } else { ([F_CU, B_CU], ViaType::Through) };
                    let [first, last] = ends.map(|end| iface.get_pns_layer_from_board_layer(end.0));
                    let layers = PnsLayerRange::new(first, last);
                    let via = Via::new(centre, layers, 2 * radius, 2 * radius, net, kind);
                    let head = ItemRef::from(&via);
                    world.query_field_via(&via, &mut found, &options);
                    for obstacle in &found {
                        let item = world.resolve(obstacle.item, head);
                        let part = if obstacle.head == ItemKey::HeadHole { drill } else { diameter };
                        let reach = own_gap.unwrap_or(obstacle.clearance) + part / 2;
                        match item.as_via().filter(|other| other.stack_mode != StackMode::Normal) {
                            Some(other) => {
                                for shape in other.shapes.keys().filter_map(|&layer| item.shape(layer)) {
                                    visit(shape, reach, net_code(item.net()), item.board_item().map(|parent| parent.uuid));
                                }
                            }
                            None => {
                                if let Some(shape) = item.shape(item.layers().start()) {
                                    visit(shape, reach, net_code(item.net()), item.board_item().map(|parent| parent.uuid));
                                }
                            }
                        }
                    }
                }
            }
        });
    }
}
