use std::collections::BTreeSet;

use crate::geom::V2;

use super::super::pns_item::{ItemId, ItemRef, ARC_T, SEGMENT_T, VIA_T};
use super::super::pns_line::Line;
use super::super::pns_node::{NodeId, World};
use super::super::pns_via::Via;
use super::mend::loose;
use super::pieces::lift;
use super::{tether, Attempt, Blocked, PartDragger};

const RINGS: i32 = 24;
const PUSHES_WITHIN: i64 = 4;
const COMPASS: [(i32, i32); 16] = [(2, 0), (0, 2), (-2, 0), (0, -2), (2, 1), (1, 2), (-1, 2), (-2, 1), (-2, -1), (-1, -2), (1, -2), (2, -1), (1, 1), (-1, 1), (-1, -1), (1, -1)];

pub(super) struct Plucked {
    via: Via,
    lines: Vec<Line>,
    pub(super) gone: BTreeSet<ItemId>,
}

impl Plucked {
    pub(super) fn lead(&self, line: &mut Line, to: V2) {
        let from = self.via.pos;
        let ends_there = line.clast_point() == from;
        if line.base.net != self.via.base.net || !line.base.layers.overlaps(&self.via.base.layers) || !ends_there && line.cpoint(0) != from {
            return;
        }
        let chain = if ends_there { line.line.reverse() } else { line.line.clone() };
        if let Some(way) = tether::rerouted(&chain, to, line.width(), false).into_iter().next() {
            line.set_shape(if ends_there { way.reverse() } else { way });
        }
    }

    pub(super) fn lines_to(&self, to: V2) -> impl Iterator<Item = Line> + '_ {
        self.lines.iter().map(move |line| {
            let mut led = line.clone();
            self.lead(&mut led, to);
            led
        })
    }
}

impl PartDragger {
    pub(super) fn move_vias(&self, world: &mut World<'_>, attempt: &mut Attempt, pressed: BTreeSet<ItemId>) -> Result<(), Blocked> {
        for id in pressed {
            if !world.item(id).of_kind(VIA_T) {
                continue;
            }
            let via = self.pluck(world, attempt.node, id).ok_or(Blocked::NoRoom)?;
            let (id, spot) = self.replant(world, attempt.node, &via).ok_or(Blocked::NoRoom)?;
            attempt.waiting.iter_mut().for_each(|line| via.lead(line, spot));
            attempt.waiting.extend(via.lines_to(spot));
            attempt.moved.push(id);
        }
        Ok(())
    }

    pub(super) fn pluck(&self, world: &mut World<'_>, node: NodeId, id: ItemId) -> Option<Plucked> {
        loose(world, node, world.item(id))?;
        let via = world.item(id).as_via()?.clone_item();
        let links = world.find_joint_for(node, via.pos, &world.item(id))?.link_list().to_vec();
        let mut plucked = Plucked { via, lines: Vec::new(), gone: BTreeSet::from([id]) };
        for link in links {
            plucked.lines.extend(lift(world, node, link, &mut plucked.gone)?);
        }
        world.remove(node, id);
        Some(plucked)
    }

    pub(super) fn replant(&self, world: &mut World<'_>, node: NodeId, plucked: &Plucked) -> Option<(ItemId, V2)> {
        let mut via = plucked.via.clone_item();
        let spot = self.spot_for(world, node, &via)?;
        via.set_pos(spot);
        Some((world.add_via(node, via), spot))
    }

    fn spot_for(&self, world: &World<'_>, node: NodeId, via: &Via) -> Option<V2> {
        let step = via.diameter(via.base.layers.start()) / 8;
        let mut spots: Vec<(i64, V2)> = (1..=RINGS).flat_map(|ring| COMPASS.map(|(x, y)| V2::new(x * ring * step, y * ring * step))).map(|offset| (offset.squared_euclidean_norm(), offset)).collect();
        spots.sort_by_key(|(far, offset)| (*far, offset.x, offset.y));
        let mut beside_traces: Option<(i64, V2)> = None;
        for (far, offset) in spots {
            if beside_traces.is_some_and(|(nearest, _)| far > PUSHES_WITHIN * nearest) || self.budget.is_spent() {
                break;
            }
            let mut moved = via.clone_item();
            moved.set_pos(via.pos + offset);
            let hits = self.collisions(world, node, ItemRef::from(&moved));
            if hits.is_empty() {
                return Some(moved.pos);
            }
            let traces_only = || hits.iter().all(|hit| hit.item.stored().is_some_and(|id| world.item(id).of_kind(SEGMENT_T | ARC_T) && loose(world, node, world.item(id)).is_some()));
            if beside_traces.is_none() && traces_only() {
                beside_traces = Some((far, moved.pos));
            }
        }
        beside_traces.map(|(_, spot)| spot)
    }
}
