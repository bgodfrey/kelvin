use std::collections::{HashMap, HashSet};

use crate::core::carry_connectivity_of_unique_items;

use crate::geom::box2::Box2I;
use crate::kiid::Kiid;
use crate::progress_reporter::ProgressReporter;
use crate::project::project_file::ProjectFile;

use super::super::super::board::Board;
use super::super::super::board_bbox::zone_bbox;
use super::super::super::connectivity::ConnectivityData;
use super::super::super::design_settings::BoardDesignSettings;
use super::super::super::item::Drawing;
use super::super::super::layer::Lset;
use super::super::super::shared::Shared;
use super::super::super::track::BoardTrack;
use super::super::super::zone::{TeardropType, Zone};
use super::super::super::zone_fill::fill_board_zones_subset_keeping_nets;
use super::{Changes, Source};

pub(super) const MOST_REFILLED: usize = 4;

pub(super) fn teardrops_possible(board: &Board, project: Option<&ProjectFile>) -> bool {
    let design = BoardDesignSettings::load(project, board);
    design.teardrop_track.enabled
        || design.teardrop_t_junction.enabled
        || board.zones.iter().any(|zone| zone.teardrop_type != TeardropType::None)
        || board.footprints.iter().any(|footprint| footprint.pads.iter().any(|pad| pad.teardrop.enabled))
        || board.tracks.iter().any(|track| matches!(track, BoardTrack::Via(via) if via.teardrop.enabled))
}

pub(super) fn carry(board: &mut Board, checked: &Board, old_live: &Board, new_live: &Board) -> HashSet<Kiid> {
    let old_zones: HashMap<Kiid, &Shared<Zone>> = old_live.zones.iter().map(|zone| (zone.uuid, zone)).collect();
    let checked_zones: HashMap<Kiid, &Shared<Zone>> = checked.zones.iter().map(|zone| (zone.uuid, zone)).collect();
    let mut carried = HashSet::new();
    let zones: Vec<Shared<Zone>> = new_live
        .zones
        .iter()
        .zip(board.zones.iter())
        .map(|(live, prepared)| match (old_zones.get(&live.uuid), checked_zones.get(&live.uuid)) {
            (Some(&was), Some(&filled)) if (Shared::ptr_eq(was, live) || was == live) && filled.net == prepared.net => {
                carried.insert(live.uuid);
                filled.clone()
            }
            _ => prepared.clone(),
        })
        .collect();
    board.zones = zones;
    carried
}

pub(super) fn carry_copper(board: &mut Board, checked: &Board, old_live: &Board, new_live: &Board) -> bool {
    let copper = |drawings: &[Drawing]| drawings.iter().filter(|drawing| drawing.layer().is_copper()).cloned().collect::<Vec<Drawing>>();
    let footprints_kept = old_live.footprints.len() == new_live.footprints.len()
        && old_live.footprints.iter().zip(new_live.footprints.iter()).all(|(was, now)| std::ptr::eq(&**was, &**now) || **was == **now);
    if !footprints_kept || old_live.tracks != new_live.tracks || !(Shared::all_ptr_eq(&old_live.zones, &new_live.zones) || old_live.zones == new_live.zones) || copper(&old_live.drawings) != copper(&new_live.drawings) {
        return false;
    }
    board.tracks = checked.tracks.clone();
    board.zones = checked.zones.clone();
    board.footprints = checked.footprints.clone();
    let checked_copper: HashMap<Kiid, &Drawing> = checked.drawings.iter().filter(|drawing| drawing.layer().is_copper()).map(|drawing| (drawing.uuid(), drawing)).collect();
    let drawings: Vec<Drawing> = board.drawings.iter().map(|drawing| checked_copper.get(&drawing.uuid()).map_or_else(|| drawing.clone(), |&kept| kept.clone())).collect();
    board.drawings = Shared::new(drawings);
    true
}

fn fill_changed<'a>(board: &'a Board, checked: &Board, zones: &[u32]) -> Vec<&'a Zone> {
    let before: HashMap<Kiid, &Shared<Zone>> = checked.zones.iter().map(|zone| (zone.uuid, zone)).collect();
    zones
        .iter()
        .map(|&index| &board.zones[index as usize])
        .filter(|zone| before.get(&zone.uuid).is_none_or(|was| !Shared::ptr_eq(was, zone) && (was.fills != zone.fills || was.is_filled != zone.is_filled)))
        .map(|zone| &**zone)
        .collect()
}

fn joined_by_net(board: &Board, nets: &HashSet<i32>) -> impl Iterator<Item = u32> {
    board.zones.iter().enumerate().filter(|(_, zone)| !zone.is_rule_area && zone.is_on_copper_layer() && nets.contains(&zone.net)).map(|(index, _)| index as u32)
}

fn reached(board: &Board, boxes: &[(Box2I, Lset)], reach: i32) -> HashSet<u32> {
    let near: Vec<(Box2I, Lset)> = boxes.iter().map(|(bbox, layers)| (bbox.inflated_by(reach), *layers)).collect();
    board
        .zones
        .iter()
        .enumerate()
        .filter(|(_, zone)| !zone.is_rule_area && near.iter().any(|(bbox, layers)| layers.and(zone.layers).any() && bbox.intersects(&zone_bbox(zone))))
        .map(|(index, _)| index as u32)
        .collect()
}

pub(super) fn zones_to_refill(board: &Board, edit: &Changes, reach: i32) -> HashSet<u32> {
    let mut wanted: HashSet<u32> = reached(board, &edit.copper, reach);
    wanted.extend(joined_by_net(board, &edit.copper_nets));
    wanted.extend(board.zones.iter().enumerate().filter(|(_, zone)| !zone.is_rule_area && edit.zones.contains(&zone.uuid)).map(|(index, _)| index as u32));
    wanted
}

pub(super) fn refill(board: &mut Board, checked: &Board, source: &Source, edit: &Changes, reach: i32, progress: Option<&ProgressReporter>, mut propagated: Option<(ConnectivityData, Board)>) -> Option<HashSet<Kiid>> {
    let mut wanted = zones_to_refill(board, edit, reach);
    if wanted.is_empty() {
        return Some(HashSet::new());
    }
    crate::pcb::zone_fill::set_fill_memo_enabled(true);
    let assembled = board.clone();
    loop {
        if wanted.len() > MOST_REFILLED {
            wanted = board.zones.iter().enumerate().filter(|(_, zone)| !zone.is_rule_area).map(|(index, _)| index as u32).collect();
        }
        let mut zones: Vec<u32> = wanted.iter().copied().collect();
        zones.sort_unstable();
        *board = assembled.clone();
        let quiet = ProgressReporter::new(0);
        let carried = propagated.take().and_then(|(data, before)| {
            let _carrying = super::super::phase::phase("incremental: carry connectivity to the refill");
            carry_connectivity_of_unique_items(data, &before, board)
        });
        let report = fill_board_zones_subset_keeping_nets(board, source.path, source.project, &zones, progress.unwrap_or(&quiet), source.rules, source.rules_file, carried);
        if report.rules_error.is_some() || !report.refill_converged || progress.is_some_and(ProgressReporter::is_cancelled) {
            return None;
        }
        let changed = fill_changed(board, checked, &zones);
        let mut spread = reached(board, &changed.iter().map(|zone| (zone_bbox(zone), zone.layers)).collect::<Vec<_>>(), reach);
        spread.extend(joined_by_net(board, &changed.iter().map(|zone| zone.net).collect()));
        let before = wanted.len();
        wanted.extend(spread);
        if wanted.len() == before {
            return Some(zones.iter().map(|&index| board.zones[index as usize].uuid).collect());
        }
    }
}
