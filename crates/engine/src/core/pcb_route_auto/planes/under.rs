use crate::core::pcb_route_auto::Plan;
use crate::core::pcb_route_field::PITCH;
use crate::geom::V2;
use crate::pcb::layer::PcbLayerId;

use super::{CELL, PlaneMap, shade};

const OTHER_COPPER: u32 = 100;
const NO_COPPER: u32 = 2 * (CELL / PITCH) as u32;
const EDGE: i32 = 1_000_000;

pub(in crate::core) fn returns(plan: &Plan, net: i32) -> bool {
    crate::backplane::compatible() && plan.plane_cost && plan.net_intent(net).is_some_and(|intent| shade::needs_its_return_path(intent.role))
}

impl PlaneMap {
    pub(in crate::core) fn has_gap(&self, layer: PcbLayerId, at: V2) -> bool {
        under(self, layer, at) == -1
    }

    pub(in crate::core) fn poured(&self, layer: PcbLayerId, at: V2) -> i32 {
        self.copper.get(&layer).map_or(0, |copper| copper.covers(at))
    }

    pub(in crate::core) fn carries_no_return(&self, layer: PcbLayerId, at: V2) -> bool {
        let here = under(self, layer, at);
        here == -1 || here > 0 && [(EDGE, 0), (-EDGE, 0), (0, EDGE), (0, -EDGE)].into_iter().any(|(x, y)| under(self, layer, at + V2::new(x, y)) != here)
    }
}

fn under(map: &PlaneMap, layer: PcbLayerId, at: V2) -> i32 {
    match (map.reference(layer, at), map.partial.get(&layer)) {
        (0, Some(beside)) => beside.iter().map(|key| map.copper[key].covers(at)).find(|&net| net > 0).unwrap_or(-1),
        (net, _) => net,
    }
}

pub(super) fn along(map: &PlaneMap, layer: PcbLayerId, from: V2, to: V2) -> u32 {
    let (before, now) = (under(map, layer, from), under(map, layer, to));
    let border = if before != now { OTHER_COPPER } else { 0 };
    border + if now == -1 { NO_COPPER } else { 0 }
}

pub(super) fn across(map: &PlaneMap, from: PcbLayerId, to: PcbLayerId, at: V2) -> u32 {
    if under(map, from, at) == under(map, to, at) { 0 } else { OTHER_COPPER }
}
