use crate::geom::V2;
use crate::kiid::Kiid;

use super::super::pns_item::{ItemRef, MK_LOCKED, SEGMENT_T, VIA_T};
use super::super::pns_node::World;
use super::super::pns_router::RouterIface;
use super::RouterTool;

const WIDTHS_APART: i64 = 4;
const PARALLEL: f64 = 0.01;

fn runs_beside(one: &ItemRef<'_>, other: &ItemRef<'_>) -> bool {
    let (Some(one), Some(other)) = (one.as_segment(), other.as_segment()) else { return true };
    let (a, b) = (*one.seg(), *other.seg());
    let exact = |from: V2, to: V2| (f64::from(to.x) - f64::from(from.x), f64::from(to.y) - f64::from(from.y));
    let (along, beside) = (exact(a.a, a.b), exact(b.a, b.b));
    let length = along.0.hypot(along.1);
    let across = (along.0 * beside.1 - along.1 * beside.0).abs();
    let place = |p: V2| {
        let (x, y) = exact(a.a, p);
        (x * along.0 + y * along.1) / length
    };
    let (first, last) = (place(b.a).min(place(b.b)), place(b.a).max(place(b.b)));
    across <= PARALLEL * length * beside.0.hypot(beside.1) && first < length && last > 0.0
}

impl RouterTool {
    pub fn other_of_pair(&mut self, uuid: Kiid, at: V2) -> Option<Kiid> {
        self.with(|iface, router, _| {
            let world = router.get_world();
            let id = world.find_items_by_uuid(World::ROOT, uuid).into_iter().find(|id| world.item(*id).of_kind(SEGMENT_T | VIA_T))?;
            let item = world.item(id);
            let layer = item.layers().start();
            let width = item.as_segment().map_or_else(|| item.as_via().map(|via| via.diameter(layer)), |segment| Some(segment.width()))?;
            let coupled = iface.get_rule_resolver()?.dp_coupled_net(item.net());
            if coupled.is_null() {
                return None;
            }
            let kind = if item.of_kind(VIA_T) { VIA_T } else { SEGMENT_T };
            let near = if kind == VIA_T { item.anchor(0) } else { at };
            let away = |id| world.item(id).shape(layer).map(|shape| shape.squared_distance(near, false));
            let reach = (i64::from(width) * WIDTHS_APART).pow(2);
            let beside = world.all_items_in_net(World::ROOT, coupled, kind).into_iter().filter(|id| {
                let other = world.item(*id);
                other.layers() == item.layers() && other.marker() & MK_LOCKED == 0 && runs_beside(&item, &other)
            });
            let (_, other) = beside.filter_map(|id| Some((away(id)?, id))).filter(|(away, _)| *away <= reach).min()?;
            world.item(other).parent().map(|parent| parent.uuid)
        })
    }
}
