use std::collections::{HashMap, HashSet};

use crate::core::pcb_item::{BoardRef, each_child_id, ids};
use crate::geom::box2::Box2I;
use crate::kiid::Kiid;

use super::super::super::board::Board;
use super::super::super::board_bbox::zone_bbox;
use super::super::super::footprint::Footprint;
use super::super::super::footprint_bbox::{BoardVisibility, footprint_bbox};
use super::super::super::item::Drawing;
use super::super::super::item_bbox::{drawing_bbox, track_bbox};
use super::super::super::layer::{EDGE_CUTS, Lset, MARGIN, PcbLayerId};
use super::super::super::shared::Shared;
use super::super::super::track::BoardTrack;
use super::super::super::zone::Zone;

#[derive(Debug, Default)]
pub(super) struct Changes {
    pub(super) items: HashSet<Kiid>,
    pub(super) boxes: Vec<Box2I>,
    pub(super) solid_boxes: Vec<Box2I>,
    pub(super) nets: HashSet<i32>,
    pub(super) zones: HashSet<Kiid>,
    pub(super) copper: Vec<(Box2I, Lset)>,
    pub(super) copper_nets: HashSet<i32>,
}

impl Changes {
    fn take(&mut self, uuids: Vec<Kiid>, bbox: Box2I, net: impl IntoIterator<Item = i32>) {
        self.items.extend(uuids);
        self.boxes.push(bbox);
        self.nets.extend(net);
    }
}

fn copper_alike(a: &Footprint, b: &Footprint) -> bool {
    let strip = |footprint: &Footprint| {
        let mut copy = footprint.clone();
        copy.fields.retain(|field| field.text.layer.is_copper());
        copy.drawings.retain(|drawing| drawing.layer().is_copper());
        copy
    };
    let named = |footprint: &Footprint| footprint.fields.iter().map(|field| (field.name.clone(), field.text.base.text.clone())).collect::<Vec<_>>();
    named(a) == named(b) && strip(a) == strip(b)
}

fn outline_layer(layer: PcbLayerId) -> bool {
    layer == EDGE_CUTS || layer == MARGIN
}

fn reaches_outline(footprint: &Footprint) -> bool {
    footprint.drawings.iter().any(|drawing| outline_layer(drawing.layer())) || footprint.zones.iter().any(|zone| zone.is_rule_area)
}

fn zone_reaches_outline(zone: &Zone) -> bool {
    zone.is_rule_area || zone.layers.seq().into_iter().any(outline_layer)
}

pub(super) fn track_copper_layers(board: &Board, track: &BoardTrack) -> Lset {
    track.layer_set(board.copper_layer_count, board.design.tent_vias_front, board.design.tent_vias_back).and(Lset::all_cu_mask(board.copper_layer_count))
}

pub(super) fn track_net(track: &BoardTrack) -> i32 {
    match track {
        BoardTrack::Track(segment) => segment.net,
        BoardTrack::Via(via) => via.net,
    }
}

fn shape_net(drawing: &Drawing) -> Option<i32> {
    match drawing {
        Drawing::Shape(shape) => Some(shape.net),
        _ => None,
    }
}

type Pairs<'a, T> = Vec<(Option<&'a T>, Option<&'a T>)>;

fn paired<'a, T>(old: &'a [T], new: &'a [T], uuid: impl Fn(&T) -> Kiid, same: impl Fn(&T, &T) -> bool) -> Option<Pairs<'a, T>> {
    if old.len() == new.len() && old.iter().zip(new).all(|(was, now)| uuid(was) == uuid(now)) {
        return Some(old.iter().zip(new).filter(|(was, now)| !same(was, now)).map(|(was, now)| (Some(was), Some(now))).collect());
    }
    let before: HashMap<Kiid, &T> = old.iter().map(|item| (uuid(item), item)).collect();
    let after: HashMap<Kiid, &T> = new.iter().map(|item| (uuid(item), item)).collect();
    if before.len() != old.len() || after.len() != new.len() {
        return None;
    }
    let kept_old = old.iter().map(&uuid).filter(|id| after.contains_key(id));
    let kept_new = new.iter().map(&uuid).filter(|id| before.contains_key(id));
    if !kept_old.eq(kept_new) {
        return None;
    }
    let mut pairs: Pairs<'a, T> = new.iter().filter_map(|item| match before.get(&uuid(item)) {
        Some(&was) if same(was, item) => None,
        Some(&was) => Some((Some(was), Some(item))),
        None => Some((None, Some(item))),
    }).collect();
    pairs.extend(old.iter().filter(|item| !after.contains_key(&uuid(item))).map(|item| (Some(item), None)));
    Some(pairs)
}

fn sides<'a, T>(old: &'a Board, new: &'a Board, was: Option<&'a T>, now: Option<&'a T>) -> [(&'a Board, Option<&'a T>); 2] {
    [(old, was), (new, now)]
}

pub(super) fn changes(old: &Board, new: &Board, same_zones: &HashSet<Kiid>, duplicated: &HashSet<Kiid>) -> Option<Changes> {
    if !same_frame(old, new) {
        return None;
    }
    let mut changes = Changes::default();
    for (was, now) in paired(&old.footprints, &new.footprints, |footprint| footprint.uuid, |a, b| std::ptr::eq(&**a, &**b) || **a == **b)? {
        let copper = !matches!((was, now), (Some(a), Some(b)) if copper_alike(a, b));
        for (board, footprint) in sides(old, new, was, now) {
            let Some(footprint) = footprint else { continue };
            if reaches_outline(footprint) {
                return None;
            }
            let bbox = footprint_bbox(board, &BoardVisibility::default(), footprint, true);
            if copper {
                changes.copper.push((bbox, Lset::all_cu_mask(board.copper_layer_count)));
                changes.copper_nets.extend(footprint.pads.iter().map(|pad| pad.net).chain(footprint.drawings.iter().filter_map(shape_net)));
            }
            changes.solid_boxes.push(bbox);
            changes.take(ids(BoardRef::Footprint(footprint)), bbox, footprint.pads.iter().map(|pad| pad.net));
        }
    }
    if !std::ptr::eq(&*old.tracks, &*new.tracks) {
        for (was, now) in paired(&old.tracks, &new.tracks, BoardTrack::uuid, |a, b| a == b)? {
            for (board, track) in sides(old, new, was, now) {
                let Some(track) = track else { continue };
                let bbox = track_bbox(board, track);
                let layers = track_copper_layers(board, track);
                changes.copper.push((bbox, layers));
                changes.copper_nets.insert(track_net(track));
                changes.solid_boxes.push(bbox);
                changes.take(vec![track.uuid()], bbox, [track_net(track)]);
            }
        }
    }
    if !Shared::all_ptr_eq(&old.zones, &new.zones) {
        for (was, now) in paired(&old.zones, &new.zones, |zone| zone.uuid, |a, b| Shared::ptr_eq(a, b) || same_zones.contains(&a.uuid) || a == b)? {
            for (_, zone) in sides(old, new, was, now) {
                let Some(zone) = zone else { continue };
                if zone_reaches_outline(zone) {
                    return None;
                }
                changes.zones.insert(zone.uuid);
                changes.copper.push((zone_bbox(zone), zone.layers));
                changes.copper_nets.insert(zone.net);
                changes.take(vec![zone.uuid], zone_bbox(zone), [zone.net]);
            }
        }
    }
    if !std::ptr::eq(&*old.drawings, &*new.drawings) {
        for (was, now) in paired(&old.drawings, &new.drawings, Drawing::uuid, |a, b| a == b)? {
            for (board, drawing) in sides(old, new, was, now) {
                let Some(drawing) = drawing else { continue };
                if outline_layer(drawing.layer()) {
                    return None;
                }
                let bbox = drawing_bbox(board, None, drawing)?;
                if drawing.layer().is_copper() {
                    changes.copper.push((bbox, Lset::of(&[drawing.layer()])));
                    changes.copper_nets.extend(shape_net(drawing));
                }
                changes.solid_boxes.push(bbox);
                changes.take(ids(BoardRef::Drawing(drawing)), bbox, shape_net(drawing));
            }
        }
    }
    changes.items.is_disjoint(duplicated).then_some(changes)
}

fn each_board_id(board: &Board, mut push: impl FnMut(Kiid)) {
    for footprint in board.footprints.iter() {
        push(footprint.uuid);
        each_child_id(BoardRef::Footprint(footprint), &mut push);
    }
    board.tracks.iter().for_each(|track| push(track.uuid()));
    board.zones.iter().for_each(|zone| push(zone.uuid));
    for drawing in board.drawings.iter() {
        push(drawing.uuid());
        each_child_id(BoardRef::Drawing(drawing), &mut push);
    }
}

fn copper_shapes(board: &Board) -> Vec<(usize, &Drawing)> {
    board.drawings.iter().enumerate().filter(|(_, drawing)| matches!(drawing, Drawing::Shape(shape) if shape.layer.is_copper())).collect()
}

pub(super) fn same_copper_but_tracks(a: &Board, b: &Board) -> bool {
    Shared::all_ptr_eq(&a.footprints, &b.footprints) && Shared::all_ptr_eq(&a.zones, &b.zones) && copper_shapes(a) == copper_shapes(b)
}

pub(super) fn duplicated_uuids(board: &Board) -> HashSet<Kiid> {
    let mut all: Vec<u128> = Vec::new();
    each_board_id(board, |id| all.push(u128::from_be_bytes(id.0)));
    all.sort_unstable();
    all.windows(2).filter(|pair| pair[0] == pair[1]).map(|pair| Kiid(pair[0].to_be_bytes())).collect()
}

pub(super) fn duplicates_any(board: &Board, ids: &HashSet<Kiid>) -> bool {
    if ids.is_empty() {
        return false;
    }
    let mut wanted: Vec<(u128, bool)> = ids.iter().map(|id| (u128::from_be_bytes(id.0), false)).collect();
    wanted.sort_unstable();
    let mut twice = false;
    each_board_id(board, |id| {
        if let Ok(at) = wanted.binary_search_by_key(&u128::from_be_bytes(id.0), |&(wanted, _)| wanted) {
            twice |= std::mem::replace(&mut wanted[at].1, true);
        }
    });
    twice
}

pub fn same_frame(a: &Board, b: &Board) -> bool {
    let Board {
        kicad11: _,
        file_format_version_at_load,
        generator,
        legacy_teardrops,
        page,
        title_block,
        layers,
        enabled_layers,
        copper_layer_count,
        design,
        plot_params,
        properties,
        variants,
        current_variant,
        nets,
        footprints: _,
        drawings: _,
        tracks: _,
        embedded_fonts,
        embedded_files,
        points,
        zones: _,
        groups,
        generators,
        markers,
        legacy,
        file_name,
        project: _,
        zone_triangulations: _,
        plan: _,
    } = a;
    *file_format_version_at_load == b.file_format_version_at_load
        && *generator == b.generator
        && *legacy_teardrops == b.legacy_teardrops
        && *page == b.page
        && *title_block == b.title_block
        && *layers == b.layers
        && *enabled_layers == b.enabled_layers
        && *copper_layer_count == b.copper_layer_count
        && *design == b.design
        && *plot_params == b.plot_params
        && *properties == b.properties
        && *variants == b.variants
        && *current_variant == b.current_variant
        && *nets == b.nets
        && *embedded_fonts == b.embedded_fonts
        && *embedded_files == b.embedded_files
        && *points == b.points
        && *groups == b.groups
        && *generators == b.generators
        && *markers == b.markers
        && *legacy == b.legacy
        && *file_name == b.file_name
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ax::tests::narrow::Dice;

    fn give_id(board: &mut Board, dice: &mut Dice, id: Kiid) {
        match dice.below(3) {
            0 if !board.tracks.is_empty() => {
                let index = dice.below(board.tracks.len());
                match &mut board.tracks[index] {
                    BoardTrack::Track(track) => track.uuid = id,
                    BoardTrack::Via(via) => via.uuid = id,
                }
            }
            1 if !board.zones.is_empty() => {
                let index = dice.below(board.zones.len());
                board.zones[index].uuid = id;
            }
            _ => {
                let index = dice.below(board.footprints.len());
                let footprint = &mut board.footprints[index];
                let pad = dice.below(footprint.pads.len());
                if let Some(pad) = footprint.pads.get_mut(pad) {
                    pad.uuid = id;
                }
            }
        }
    }

    #[test]
    fn the_duplicate_check_on_changed_ids_decides_as_the_whole_board_check_and_keeps_the_duplicate_set() {
        let path = crate::test_ref::reference("kicad/demos/pic_programmer").join("pic_programmer.kicad_pcb");
        let board = crate::pcb::parse_board(&std::fs::read_to_string(path).unwrap()).unwrap();
        let mut ids = Vec::new();
        each_board_id(&board, |id| ids.push(id));
        let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
        let (mut passed, mut caught) = (0, 0);
        for _ in 0..400 {
            let mut base = board.clone();
            for _ in 0..dice.below(3) {
                let id = ids[dice.below(ids.len())];
                give_id(&mut base, &mut dice, id);
            }
            let mut live = base.clone();
            for _ in 0..1 + dice.below(2) {
                let id = if dice.below(2) == 0 { ids[dice.below(ids.len())] } else { Kiid((u128::from(dice.below(usize::MAX) as u64) << 64 | 1).to_be_bytes()) };
                give_id(&mut live, &mut dice, id);
            }
            let (was, now) = (duplicated_uuids(&base), duplicated_uuids(&live));
            let whole: HashSet<Kiid> = was.union(&now).copied().collect();
            let before = changes(&base, &live, &HashSet::new(), &whole).is_some();
            let edit = changes(&base, &live, &HashSet::new(), &was);
            let after = edit.as_ref().is_some_and(|edit| !duplicates_any(&live, &edit.items));
            assert_eq!(before, after);
            if after {
                assert_eq!(now, was);
                passed += 1;
            } else if edit.is_some() {
                caught += 1;
            }
        }
        assert!(passed > 40 && caught > 40, "passed {passed}, caught only by the changed-id count {caught}");
    }
}
