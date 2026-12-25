use std::collections::{BTreeMap, BTreeSet};

use super::part_dragger::pieces::{holds, touching};
use super::pns_item::{ItemId, ItemRef, ANY_T, ARC_T, HOLE_T, SEGMENT_T, SOLID_T, VIA_T};
use super::pns_layerset::PnsLayerRange;
use super::pns_node::{CollisionSearchOptions, NodeId, Obstacle, World};
use super::pns_segment::Segment;

const ROUNDING: i32 = 100;
const TRACES: i32 = SEGMENT_T | ARC_T;
const COPPER: i32 = SOLID_T | VIA_T | TRACES;

fn owners(world: &World<'_>, found: &BTreeSet<Obstacle>) -> BTreeSet<ItemId> {
    let owner = |id: ItemId| if world.item(id).of_kind(HOLE_T) { ItemId(id.0 - 1) } else { id };
    found.iter().filter_map(|obstacle| obstacle.item.stored()).map(owner).collect()
}

fn full_clearance() -> CollisionSearchOptions<'static> {
    CollisionSearchOptions { use_clearance_epsilon: false, rounding: ROUNDING, ..CollisionSearchOptions::default() }
}

fn hits(world: &World<'_>, node: NodeId, id: ItemId) -> BTreeSet<ItemId> {
    let mut found = BTreeSet::new();
    world.query_colliding(node, world.item(id), &mut found, &full_clearance());
    let mut found = owners(world, &found);
    found.remove(&id);
    found
}

fn changes(world: &World<'_>, base: NodeId, node: NodeId) -> (BTreeSet<ItemId>, BTreeSet<ItemId>) {
    let [(gone_before, own_before), (gone, own)] = [base, node].map(|node| world.get_updated_items(node)).map(|(gone, own)| (BTreeSet::from_iter(gone), BTreeSet::from_iter(own)));
    let copper = |id: &ItemId| world.item(*id).of_kind(VIA_T | TRACES) && !world.item(*id).is_virtual();
    let lifted = gone.difference(&gone_before).chain(own_before.difference(&own)).copied().filter(copper).collect();
    let laid = own.difference(&own_before).copied().filter(copper).collect();
    (lifted, laid)
}

fn keeps_the_rules(world: &World<'_>, base: NodeId, node: NodeId, lifted: &BTreeSet<ItemId>, laid: &BTreeSet<ItemId>) -> bool {
    let mut before: BTreeMap<ItemId, BTreeSet<ItemId>> = BTreeMap::new();
    laid.iter().all(|id| {
        let net = world.item(*id).net();
        hits(world, node, *id).into_iter().all(|hit| {
            lifted.iter().filter(|old| world.item(**old).net() == net).any(|old| {
                let old_hits = before.entry(*old).or_insert_with(|| hits(world, base, *old));
                old_hits.contains(&hit) || laid.contains(&hit) && old_hits.iter().any(|old_hit| world.item(*old_hit).net() == world.item(hit).net())
            })
        })
    })
}

fn joined(a: &ItemRef<'_>, b: &ItemRef<'_>) -> bool {
    let shared: PnsLayerRange = a.layers().intersection(&b.layers());
    let ends_in = |a: &ItemRef<'_>, b: &ItemRef<'_>| (0..a.anchor_count()).any(|end| holds(b, shared.start(), a.anchor(end)));
    a.layers().overlaps(&b.layers()) && (ends_in(a, b) || ends_in(b, a))
}

fn joints_of(world: &World<'_>, node: NodeId, ids: &BTreeSet<ItemId>, links: &mut BTreeMap<ItemId, BTreeSet<ItemId>>) {
    for id in ids {
        let item = world.item(*id);
        let near = touching(world, node, item, COPPER).into_iter().filter(|other| other != id && world.item(*other).of_kind(COPPER) && joined(&item, &world.item(*other)));
        for other in near.collect::<Vec<_>>() {
            links.entry(*id).or_default().insert(other);
            links.entry(other).or_default().insert(*id);
        }
    }
}

fn reached(links: &BTreeMap<ItemId, BTreeSet<ItemId>>, from: ItemId) -> BTreeSet<ItemId> {
    let mut seen = BTreeSet::from([from]);
    let mut open = vec![from];
    while let Some(id) = open.pop() {
        open.extend(links.get(&id).into_iter().flatten().filter(|next| seen.insert(**next)));
    }
    seen
}

fn keeps_the_nets(world: &World<'_>, base: NodeId, node: NodeId, lifted: &BTreeSet<ItemId>, laid: &BTreeSet<ItemId>) -> bool {
    let (mut before, mut after) = (BTreeMap::new(), BTreeMap::new());
    joints_of(world, base, lifted, &mut before);
    let kept: BTreeSet<ItemId> = before.keys().copied().filter(|id| !lifted.contains(id)).collect();
    joints_of(world, node, laid, &mut after);
    joints_of(world, node, &kept, &mut after);
    let still_met = |id: &ItemId| {
        let item = world.item(*id);
        let met = |from: NodeId, end: i32, others: &BTreeSet<ItemId>| world.find_joint_for(from, item.anchor(end), &item).is_some_and(|joint| joint.link_list().iter().any(|link| others.contains(link)));
        !item.of_kind(TRACES) || (0..2).all(|end| !met(base, end, lifted) || met(node, end, laid))
    };
    let mut left = kept.clone();
    while let Some(first) = left.pop_first() {
        let group = reached(&before, first);
        let now = reached(&after, first);
        if now.is_disjoint(laid) || group.iter().any(|id| kept.contains(id) && !now.contains(id)) {
            return false;
        }
        left.retain(|id| !group.contains(id));
    }
    kept.iter().all(still_met)
}

pub(super) fn is_clean(world: &World<'_>, base: NodeId, node: NodeId) -> bool {
    let (lifted, laid) = changes(world, base, node);
    keeps_the_rules(world, base, node, &lifted, &laid) && keeps_the_nets(world, base, node, &lifted, &laid)
}

pub(super) fn too_close(world: &World<'_>, node: NodeId, item: ItemRef<'_>) -> BTreeSet<ItemId> {
    let mut found = BTreeSet::new();
    let mut look = |item: ItemRef<'_>| world.query_colliding(node, item, &mut found, &full_clearance());
    match item.as_line() {
        Some(line) => (0..line.line.segment_count()).for_each(|side| { look(ItemRef::from(&Segment::from_line(world, line, line.line.csegment(side)))); }),
        None => { look(item); }
    }
    owners(world, &found)
}

pub(super) fn stays_clear(world: &World<'_>, node: NodeId, item: ItemRef<'_>, close_at_start: &BTreeSet<ItemId>) -> bool {
    let close = too_close(world, node, item);
    close.is_empty() || close.is_subset(close_at_start) && world.check_colliding(node, item, ANY_T).is_none()
}
