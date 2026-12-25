use std::collections::BTreeMap;

use crate::geom::convex_hull::build_convex_hull;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::footprint::Footprint;
use crate::pcb::footprint_courtyard::courtyard;
use crate::pcb::item::Drawing;
use crate::pcb::layer::{B_CRTYD, EDGE_CUTS, F_CRTYD, MARGIN};

use super::super::part_dragger::{Blocked, PartBody};
use super::super::pns_item::ItemId;
use super::super::pns_kicad_iface::KicadIface;
use super::super::pns_node::World;
use super::RouterTool;

pub(super) fn copper_of(footprint: &Footprint) -> impl Iterator<Item = Kiid> + '_ {
    let drawn = |drawing: &&Drawing| matches!(drawing.layer(), EDGE_CUTS | MARGIN) || drawing.layer().is_copper();
    let pads = footprint.pads.iter().map(|pad| pad.uuid);
    pads.chain(footprint.zones.iter().map(|zone| zone.uuid)).chain(footprint.drawings.iter().filter(drawn).map(Drawing::uuid))
}

pub(super) fn bodies<'f>(world: &World<'_>, footprints: impl Iterator<Item = &'f Footprint>) -> Vec<PartBody> {
    let mut owned: BTreeMap<Kiid, Vec<ItemId>> = BTreeMap::new();
    for id in world.index_items(World::ROOT) {
        let item = world.item(id);
        if let (Some(_), Some(parent)) = (item.as_solid(), item.parent()) {
            owned.entry(parent.uuid).or_default().push(id);
        }
    }
    footprints
        .map(|footprint| {
            let solids = copper_of(footprint).flat_map(|uuid| owned.get(&uuid).cloned().unwrap_or_default()).collect();
            let outlines = [F_CRTYD, B_CRTYD].map(|layer| {
                let area = courtyard(footprint, layer);
                let corners: Vec<V2> = (0..area.outline_count()).flat_map(|index| area.coutline(index).cpoints().to_vec()).collect();
                let mut hull = Vec::new();
                if corners.len() > 2 {
                    build_convex_hull(&mut hull, &corners);
                }
                hull
            });
            PartBody { uuid: footprint.uuid, solids, outlines, locked: footprint.locked }
        })
        .collect()
}

impl RouterTool {
    pub fn push_parts(&mut self, push: bool) {
        self.with(|iface, router, _| {
            let Some(dragger) = router.part_dragger_mut() else { return };
            let others = (push && !dragger.knows_neighbours()).then(|| dragger.dragged_parts());
            let others = others.map(|dragged| bodies(router.get_world(), iface.board().footprints.iter().map(|footprint| &**footprint).filter(|footprint| !dragged.contains(&footprint.uuid))));
            let dragger = router.part_dragger_mut().expect("the part drag goes on");
            dragger.set_push_parts(push, others);
        });
    }

    pub fn moved_parts(&self) -> Vec<(Kiid, V2)> {
        match (&self.state.moved_parts, self.footprint_drag()) {
            (Some(moved), _) => moved.clone(),
            (None, Some((parts, offset))) => parts.iter().map(|&part| (part, offset)).collect(),
            (None, None) => Vec::new(),
        }
    }

    pub fn drag_blocked_by(&mut self) -> Option<Blocked> {
        self.with(|_, router, _| router.drag_blocked())
    }

    pub fn could_push_part(&mut self) -> bool {
        let locked = |iface: &KicadIface<'_>, uuid| iface.board().footprints.iter().any(|footprint| footprint.uuid == uuid && footprint.locked);
        self.with(|iface, router, _| match router.part_dragger_mut().filter(|dragger| !dragger.pushes_parts()).and_then(|dragger| dragger.blocked()) {
            Some(Blocked::ByPart(uuid)) => !locked(iface, uuid),
            _ => false,
        })
    }

    pub fn is_unfinished(&mut self) -> bool {
        self.with(|_, router, _| router.is_unfinished())
    }

    pub fn settle(&mut self) {
        self.with(|_, router, state| {
            router.settle(&state.patience);
            state.moved_parts = router.part_dragger_mut().map(|dragger| dragger.offsets());
        });
    }
}
