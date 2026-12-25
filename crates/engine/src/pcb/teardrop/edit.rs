// Port of KiCad 10.0.8 pcbnew/teardrop/teardrop.cpp (TEARDROP_MANAGER::RemoveTeardrops and the dirty lists of UpdateTeardrops).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::geom::box2::Box2I;
use crate::kiid::Kiid;

use super::super::board::Board;
use super::super::board_connected_item::ItemRef;
use super::super::connectivity::ConnectivityData;
use super::super::drc::cache::max_clearance_value;
use super::super::drc::engine::{DrcEngine, RulesError};
use super::super::drc::geometry::zone_outline_poly_set;
use super::super::layer::{PcbLayerId, B_CU, F_CU, F_MASK};
use super::super::track::BoardTrack;
use super::super::zone::Zone;
use super::super::zone_fill::{expr_board, validate_rules, FillRules};
use super::{mask_uuid_for, rebuild};

#[derive(Debug, Clone, Default)]
pub struct ZoneAnchors {
    pub pads: BTreeSet<Kiid>,
    pub vias: BTreeSet<Kiid>,
    pub tracks: BTreeSet<Kiid>,
}

#[derive(Debug, Clone)]
pub struct DirtyCopper {
    pub bbox: Box2I,
    pub net: i32,
    pub layers: Vec<PcbLayerId>,
}

#[derive(Debug, Clone, Default)]
pub struct TeardropEdit {
    pub pads_and_vias: BTreeSet<Kiid>,
    pub tracks: BTreeSet<Kiid>,
    pub copper: Vec<DirtyCopper>,
}

fn track_uuid(board: &Board, index: u32) -> Kiid {
    match board.track(index) {
        BoardTrack::Track(track) => track.uuid,
        BoardTrack::Via(via) => via.uuid,
    }
}

pub fn teardrop_anchors(board: &Board, connectivity: &ConnectivityData) -> BTreeMap<Kiid, ZoneAnchors> {
    let mut anchors = BTreeMap::new();
    for (index, zone) in (0..).zip(board.zones.iter()) {
        if !zone.is_teardrop_area() || !zone.is_on_copper_layer() || zone.t_junction {
            continue;
        }
        let item = ItemRef::Zone(index);
        let (pads, vias) = connectivity.connected_pads_and_vias(item);
        let mut found = ZoneAnchors::default();
        for pad in pads {
            if let ItemRef::Pad { footprint, pad } = pad {
                found.pads.insert(board.pad(footprint, pad).uuid);
            }
        }
        for via in vias {
            if let ItemRef::Track(via) = via {
                found.vias.insert(track_uuid(board, via));
            }
        }
        for track in connectivity.connected_tracks(item) {
            if let ItemRef::Track(track) = track {
                found.tracks.insert(track_uuid(board, track));
            }
        }
        anchors.insert(zone.uuid, found);
    }
    anchors
}

pub fn track_links(board: &Board, connectivity: &ConnectivityData) -> BTreeMap<Kiid, BTreeSet<Kiid>> {
    let mut links = BTreeMap::new();
    let wanted = board.footprints.iter().flat_map(|footprint| &footprint.pads).any(|pad| pad.teardrop.enabled)
        || board.tracks.iter().any(|track| matches!(track, BoardTrack::Via(via) if via.teardrop.enabled));
    if !wanted {
        return links;
    }
    for (index, track) in (0..).zip(board.tracks.iter()) {
        let BoardTrack::Track(track) = track else { continue };
        let (pads, vias) = connectivity.connected_pads_and_vias(ItemRef::Track(index));
        let mut found = BTreeSet::new();
        for pad in pads {
            if let ItemRef::Pad { footprint, pad } = pad {
                found.insert(board.pad(footprint, pad).uuid);
            }
        }
        for via in vias {
            if let ItemRef::Track(via) = via {
                found.insert(track_uuid(board, via));
            }
        }
        links.insert(track.uuid, found);
    }
    links
}

pub fn update_teardrops_after_edit(
    board: &mut Board,
    rules: &FillRules,
    anchors: &BTreeMap<Kiid, ZoneAnchors>,
    mut edit: TeardropEdit,
    other_ids: &BTreeSet<Kiid>,
) -> Result<(), RulesError> {
    validate_rules(board, rules)?;
    if board.legacy_teardrops {
        return Ok(());
    }
    let t_junctions = rules.design.teardrop_t_junction.enabled;
    board.zones.retain(|zone| !zone.t_junction);
    if !edit.copper.is_empty() || !edit.pads_and_vias.is_empty() || !edit.tracks.is_empty() {
        remove_teardrops(board, rules, anchors, &mut edit);
    }
    if edit.pads_and_vias.is_empty() && edit.tracks.is_empty() && !t_junctions {
        return Ok(());
    }
    let _ = rebuild(board, rules, Some(&edit), t_junctions.then_some(other_ids));
    Ok(())
}

fn max_clearance(board: &mut Board, rules: &FillRules) -> i32 {
    let connectivity = ConnectivityData::build(board);
    let expr = expr_board(board, rules, &connectivity);
    let engine = DrcEngine::with_rules_text(&expr, rules.rules_text, rules.rules_name).0;
    max_clearance_value(&engine, &expr)
}

fn remove_teardrops(board: &mut Board, rules: &FillRules, anchors: &BTreeMap<Kiid, ZoneAnchors>, edit: &mut TeardropEdit) {
    let reach = if edit.copper.is_empty() { 0 } else { max_clearance(board, rules) };
    let mut masks = Vec::new();
    let mut copper_teardrops = Vec::new();
    for (index, zone) in board.zones.iter().enumerate() {
        if !zone.is_teardrop_area() {
            continue;
        }
        if zone.is_on_copper_layer() { copper_teardrops.push(index) } else { masks.push(index) }
    }
    let mut dirty_by_layer: BTreeMap<PcbLayerId, Vec<(Box2I, i32)>> = BTreeMap::new();
    for item in &edit.copper {
        for layer in &item.layers {
            dirty_by_layer.entry(*layer).or_default().push((item.bbox, item.net));
        }
    }
    let foreign_neighbour_moved = |zone: &Zone| {
        let Some(items) = dirty_by_layer.get(&zone.first_layer()) else { return false };
        let mut around = zone_outline_poly_set(zone).bbox(0);
        around.inflate_by(reach);
        items.iter().any(|(bbox, net)| !(zone.net > 0 && *net == zone.net) && around.intersects(bbox))
    };
    for &index in &copper_teardrops {
        let zone = &board.zones[index];
        if !foreign_neighbour_moved(zone) {
            continue;
        }
        if let Some(found) = anchors.get(&zone.uuid) {
            edit.pads_and_vias.extend(found.pads.iter().chain(&found.vias));
            edit.tracks.extend(found.tracks.iter());
        }
    }
    let mut deleted: BTreeSet<usize> = BTreeSet::new();
    let mut surviving: BTreeMap<PcbLayerId, Vec<usize>> = BTreeMap::new();
    let mut mask_survives: HashMap<Kiid, bool> = HashMap::new();
    for &index in &copper_teardrops {
        let zone = &board.zones[index];
        let stale = anchors.get(&zone.uuid).is_some_and(|found| {
            found.pads.iter().chain(&found.vias).any(|id| edit.pads_and_vias.contains(id)) || found.tracks.iter().any(|id| edit.tracks.contains(id))
        });
        mask_survives.insert(mask_uuid_for(zone.uuid), !stale);
        if stale {
            deleted.insert(index);
        } else {
            surviving.entry(zone.first_layer()).or_default().push(index);
        }
    }
    for &index in &masks {
        let mask = &board.zones[index];
        let covers = match mask_survives.get(&mask.uuid) {
            Some(&survives) => survives,
            None => {
                let copper_layer = if mask.first_layer() == F_MASK { F_CU } else { B_CU };
                let mask_box = zone_outline_poly_set(mask).bbox(0);
                surviving.get(&copper_layer).is_some_and(|zones| {
                    zones.iter().any(|&copper| {
                        let copper_box = zone_outline_poly_set(&board.zones[copper]).bbox(0);
                        mask_box.contains(copper_box.center()) && copper_box.contains(mask_box.center())
                    })
                })
            }
        };
        if !covers {
            deleted.insert(index);
        }
    }
    let mut index = 0;
    board.zones.retain(|_| {
        index += 1;
        !deleted.contains(&(index - 1))
    });
}
