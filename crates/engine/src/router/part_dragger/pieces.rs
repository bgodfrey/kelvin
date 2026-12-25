use std::collections::BTreeSet;

use crate::geom::V2;

use super::super::pns_item::{ItemId, ItemRef, ARC_T, SEGMENT_T, SOLID_T, VIA_T};
use super::super::pns_line::Line;
use super::super::pns_link_holder::LinkHolder;
use super::super::pns_node::{CollisionSearchOptions, NodeId, World};

pub(in crate::router) fn holds(item: &ItemRef<'_>, layer: i32, at: V2) -> bool {
    item.layers().overlaps_layer(layer) && (item.anchor(0) == at || item.shape(layer).is_some_and(|shape| shape.collide_point(at, 0, None, None)))
}

pub(in crate::router) fn touching(world: &World<'_>, node: NodeId, item: ItemRef<'_>, kinds: i32) -> BTreeSet<ItemId> {
    let net = item.net();
    let same_net = |other: ItemRef<'_>| other.net() == net;
    let options = CollisionSearchOptions { different_nets_only: false, override_clearance: 0, kind_mask: kinds, filter: Some(&same_net), ..CollisionSearchOptions::default() };
    let mut found = BTreeSet::new();
    world.query_colliding(node, item, &mut found, &options);
    found.iter().filter_map(|obstacle| obstacle.item.stored()).collect()
}

pub(super) fn pieces(world: &World<'_>, node: NodeId, line: &Line) -> Vec<Line> {
    let ends = [line.cpoint(0), line.clast_point()];
    let layer = line.base.layers.start();
    let mut cuts: Vec<V2> = Vec::new();
    for id in touching(world, node, ItemRef::from(line), SOLID_T | VIA_T | SEGMENT_T | ARC_T) {
        let item = world.item(id);
        if item.of_kind(SEGMENT_T | ARC_T) {
            let tips = [item.anchor(0), item.anchor(1)].into_iter().filter(|tip| !line.links().contains(&id) && !ends.contains(tip));
            cuts.extend(tips.filter(|tip| line.line.distance(*tip, true) <= line.width() / 2).map(|tip| line.line.nearest_point(tip, true)));
        } else if item.is_routable() && !ends.iter().any(|end| holds(&item, layer, *end)) {
            let corners = line.line.cpoints().iter().copied().filter(|corner| holds(&item, layer, *corner));
            let nearest = corners.min_by_key(|corner| (*corner - item.anchor(0)).squared_euclidean_norm());
            cuts.push(nearest.unwrap_or_else(|| line.line.nearest_point(item.anchor(0), true)));
        }
    }
    let mut rest = line.clone();
    rest.clear_links();
    if cuts.is_empty() {
        return vec![rest];
    }
    let mut chain = line.line.clone();
    let mut at: Vec<i32> = Vec::new();
    for cut in &cuts {
        chain.split_at(*cut, true);
    }
    at.extend(cuts.iter().map(|cut| chain.find(*cut, 0)).filter(|index| *index > 0 && *index < chain.point_count() - 1));
    at.extend([0, chain.point_count() - 1]);
    at.sort_unstable();
    at.dedup();
    at.windows(2)
        .map(|pair| {
            let mut piece = rest.clone();
            piece.set_shape(chain.slice(pair[0], pair[1]));
            piece
        })
        .collect()
}

pub(super) fn lift(world: &mut World<'_>, node: NodeId, id: ItemId, gone: &mut BTreeSet<ItemId>) -> Option<Vec<Line>> {
    if gone.contains(&id) {
        return Some(Vec::new());
    }
    let mut line = world.assemble_line(node, id);
    if line.has_locked_segments(world) {
        return None;
    }
    gone.extend(line.links().iter().copied());
    let pieces = pieces(world, node, &line);
    world.remove_line(node, &mut line);
    Some(pieces)
}
