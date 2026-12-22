// Port of KiCad 10.0.8 pcbnew/board_commit.cpp: the teardrop part of BOARD_COMMIT::Push, applied to the expected board of `api-compare` commit by commit.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use kelvin_engine::core::pcb_item::{ids, BoardItem, BoardRef};
use kelvin_engine::core::{foreign_ids, free_teardrop_ids, teardrop_edit, teardrops_possible};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::connectivity::ConnectivityData;
use kelvin_engine::pcb::design_settings::BoardDesignSettings;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::item_bbox::pad_bbox;
use kelvin_engine::pcb::teardrop::{teardrop_anchors, track_links};
use kelvin_engine::pcb::zone_fill::update_board_teardrops_after_edit;
use kelvin_engine::core::design::RulesText;
use kelvin_engine::project::project_file::ProjectFile;

pub fn reader_ids(board: &Board) -> BTreeSet<Kiid> {
    let mut all = BTreeSet::new();
    all.extend(board.footprints.iter().flat_map(|item| ids(BoardRef::Footprint(item))));
    all.extend(board.drawings.iter().flat_map(|item| ids(BoardRef::Drawing(item))));
    all.extend(board.tracks.iter().flat_map(|item| ids(BoardRef::Track(item))));
    all.extend(board.zones.iter().flat_map(|item| ids(BoardRef::Zone(item))));
    all.extend(board.points.iter().flat_map(|item| ids(BoardRef::Point(item))));
    all.extend(board.groups.iter().flat_map(|item| ids(BoardRef::Group(item))));
    all.extend(board.generators.iter().flat_map(|item| ids(BoardRef::Generator(item))));
    all
}

pub fn top_level_item(board: &Board, id: Kiid) -> Option<BoardItem> {
    if let Some(track) = board.tracks.iter().find(|track| track.uuid() == id) {
        return Some(BoardItem::Track(track.clone()));
    }
    if let Some(drawing) = board.drawings.iter().find(|drawing| drawing.uuid() == id && !matches!(drawing, Drawing::Target(_))) {
        return Some(BoardItem::Drawing(drawing.clone()));
    }
    if let Some(zone) = board.zones.iter().find(|zone| zone.uuid == id) {
        return Some(BoardItem::Zone(kelvin_engine::pcb::zone::Zone::clone(zone)));
    }
    board.points.iter().find(|point| point.uuid == id).map(|point| BoardItem::Point(point.clone()))
}

fn remove(board: &mut Board, id: Kiid) {
    board.tracks.retain(|track| track.uuid() != id);
    board.drawings.retain(|drawing| drawing.uuid() != id);
    board.zones.retain(|zone| zone.uuid != id);
    board.points.retain(|point| point.uuid != id);
}

fn add(board: &mut Board, item: BoardItem) {
    match item {
        BoardItem::Track(track) => board.tracks.push(track),
        BoardItem::Drawing(drawing) => board.drawings.push(drawing),
        BoardItem::Zone(zone) => board.zones.push(zone.into()),
        BoardItem::Point(point) => board.points.push(point),
        BoardItem::Footprint(_) | BoardItem::Group(_) | BoardItem::Generator(_) => {}
    }
}

pub fn push(board: &mut Board, path: &Path, project: &ProjectFile, rules: &RulesText, removed: &[Kiid], created: Vec<BoardItem>) -> Result<(), String> {
    let connectivity = ConnectivityData::build(board);
    let anchors = teardrop_anchors(board, &connectivity);
    let links = track_links(board, &connectivity);
    let mut touched: Vec<BoardItem> = removed.iter().filter_map(|id| top_level_item(board, *id)).collect();
    for id in removed {
        remove(board, *id);
    }
    touched.extend(created.iter().cloned());
    for item in created {
        add(board, item);
    }
    if board.legacy_teardrops {
        return Ok(());
    }
    let settings = BoardDesignSettings::load(Some(project), board);
    if !teardrops_possible(board, !anchors.is_empty(), &settings) && !settings.teardrop_t_junction.enabled {
        return Ok(());
    }
    let touched: Vec<BoardRef> = touched.iter().map(BoardItem::as_ref).collect();
    let pad_boxes = |footprint: &Footprint| Arc::new(footprint.pads.iter().map(|pad| pad_bbox(pad, settings.max_error)).collect());
    let edit = teardrop_edit(board, &touched, |track| links.get(track).map_or_else(Vec::new, |linked| linked.iter().copied().collect()), pad_boxes);
    if edit.copper.is_empty() && edit.pads_and_vias.is_empty() && edit.tracks.is_empty() && !settings.teardrop_t_junction.enabled {
        return Ok(());
    }
    let taken = foreign_ids(reader_ids(board), board);
    update_board_teardrops_after_edit(board, path, Some(project), rules.text.as_deref(), &rules.name, &anchors, edit, &taken)
        .map_err(|error| format!("{}: the custom rules do not compile: {error}", path.display()))?;
    free_teardrop_ids(board, taken);
    Ok(())
}
