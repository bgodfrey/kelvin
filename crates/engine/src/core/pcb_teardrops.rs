// Port of KiCad 10.0.8 pcbnew/board_commit.cpp: the teardrop part of BOARD_COMMIT::Push.

use std::collections::{BTreeMap, BTreeSet};

use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::dimension_geom::dimension_bbox;
use crate::pcb::footprint::Footprint;
use crate::pcb::item::Drawing;
use crate::pcb::item_bbox::{drawing_bbox, text_bbox};
use crate::pcb::layer::{Lset, PcbLayerId};
use crate::pcb::teardrop::{DirtyCopper, TeardropEdit};
use crate::pcb::track::BoardTrack;
use crate::pcb::zone::Zone;

use super::checks::rules_error_text;
use super::design::{DocId, Item};
use super::commit::Commit;
use super::pcb_item::{BoardItem, BoardRef};
use super::CommandError;

fn copper_layers(board: &Board, set: Lset) -> Vec<PcbLayerId> {
    let board_copper = Lset::all_cu_mask(board.copper_layer_count);
    set.cu_stack().into_iter().filter(|layer| board_copper.contains(*layer)).collect()
}

fn drawing_copper(edit: &mut TeardropEdit, board: &Board, footprint: Option<&Footprint>, drawing: &Drawing) {
    let layers = copper_layers(board, drawing.layer_set());
    if layers.is_empty() {
        return;
    }
    let (bbox, net) = match drawing {
        Drawing::Shape(shape) => (shape.base.bounding_box(board.design.max_error), shape.net),
        Drawing::Dimension(dimension) => (dimension_bbox(board, footprint, dimension), 0),
        _ => match drawing_bbox(board, footprint, drawing) {
            Some(bbox) => (bbox, 0),
            None => return,
        },
    };
    edit.copper.push(DirtyCopper { bbox, net, layers });
}

pub fn teardrop_edit(board: &Board, items: &[BoardRef], track_links: impl Fn(&Kiid) -> Vec<Kiid>, pad_boxes: impl Fn(&Footprint) -> std::sync::Arc<Vec<crate::geom::box2::Box2I>>) -> TeardropEdit {
    let mut edit = TeardropEdit::default();
    for &item in items {
        match item {
            BoardRef::Footprint(footprint) => {
                for (pad, &bbox) in footprint.pads.iter().zip(pad_boxes(footprint).iter()) {
                    edit.pads_and_vias.insert(pad.uuid);
                    let layers = copper_layers(board, pad.padstack.layer_set);
                    edit.copper.push(DirtyCopper { bbox, net: pad.net, layers });
                }
                for drawing in &footprint.drawings {
                    drawing_copper(&mut edit, board, Some(footprint), drawing);
                }
                for field in &footprint.fields {
                    let layers = copper_layers(board, Lset::of(&[field.text.layer]));
                    if !layers.is_empty() {
                        edit.copper.push(DirtyCopper { bbox: text_bbox(board, Some(footprint), &field.text), net: 0, layers });
                    }
                }
            }
            BoardRef::Track(BoardTrack::Track(track)) => {
                edit.tracks.insert(track.uuid);
                edit.copper.push(DirtyCopper { bbox: track.bounding_box(board), net: track.net, layers: vec![track.layer] });
                edit.pads_and_vias.extend(track_links(&track.uuid));
            }
            BoardRef::Track(BoardTrack::Via(via)) => {
                edit.pads_and_vias.insert(via.uuid);
                let board_copper = Lset::all_cu_mask(board.copper_layer_count);
                let layers: Vec<PcbLayerId> = board_copper.cu_stack().into_iter().filter(|layer| via.is_on_layer(*layer, board)).collect();
                edit.copper.push(DirtyCopper { bbox: via.bounding_box(), net: via.net, layers });
            }
            BoardRef::Drawing(drawing) => drawing_copper(&mut edit, board, None, drawing),
            _ => {}
        }
    }
    edit
}

pub fn teardrops_possible(board: &Board, anchored: bool, settings: &BoardDesignSettings) -> bool {
    anchored
        || settings.teardrop_track.enabled
        || board.footprints.iter().flat_map(|footprint| &footprint.pads).any(|pad| pad.teardrop.enabled)
        || board.tracks.iter().any(|track| matches!(track, BoardTrack::Via(via) if via.teardrop.enabled))
}

pub(super) fn push_hook(commit: &mut Commit) -> Result<(), CommandError> {
    if commit.skips_teardrops() {
        return Ok(());
    }
    let changed = commit.changes_teardrop_inputs();
    if changed {
        commit.propagate_nets();
    }
    let Some((path, board)) = &commit.design().board else { return Ok(()) };
    if board.legacy_teardrops {
        return Ok(());
    }
    let project = commit.project_file().ok();
    let settings = BoardDesignSettings::load(project, board);
    let base = commit.teardrop_base();
    let anchors = base.map(|base| base.anchors.clone()).unwrap_or_default();
    let ordinary = base.is_some() && teardrops_possible(board, !anchors.is_empty(), &settings);
    let t_junctions = changed && (settings.teardrop_t_junction.enabled || board.zones.iter().any(|zone| zone.t_junction));
    if !ordinary && !t_junctions {
        return Ok(());
    }
    let edit = match base {
        Some(base) if ordinary => {
            let items = commit.teardrop_items();
            teardrop_edit(board, &items, |track| base.links.get(track).into_iter().flatten().copied().collect(), |footprint| commit.design().pad_boxes(footprint, settings.max_error))
        }
        _ => TeardropEdit::default(),
    };
    if !t_junctions && edit.pads_and_vias.is_empty() && edit.tracks.is_empty() && edit.copper.is_empty() {
        return Ok(());
    }
    let (path, mut rebuilt) = (path.clone(), (**board).clone());
    let rules = commit.design().rules_source();
    let other_ids = foreign_ids(commit.design().reader_ids(DocId::Board), board);
    crate::pcb::zone_fill::update_board_teardrops_after_edit(&mut rebuilt, &path, project, rules.text, &rules.name, &anchors, edit, &other_ids)
        .map_err(|error| CommandError::Refused(format!("the teardrops were not updated: {}", rules_error_text(error))))?;
    free_teardrop_ids(&mut rebuilt, other_ids);
    merge_teardrops(commit, &rebuilt)
}

pub fn foreign_ids(mut taken: BTreeSet<Kiid>, board: &Board) -> BTreeSet<Kiid> {
    for zone in board.zones.iter().filter(|zone| zone.is_teardrop_area()) {
        taken.remove(&zone.uuid);
    }
    taken
}

pub fn free_teardrop_ids(rebuilt: &mut Board, mut taken: BTreeSet<Kiid>) {
    taken.extend(rebuilt.zones.iter().filter(|zone| zone.t_junction).map(|zone| zone.uuid));
    for zone in rebuilt.zones.iter_mut().filter(|zone| zone.is_teardrop_area() && !zone.t_junction) {
        // Forced by the item ids of Kelvin's boards: every id is unique, and the id of a teardrop (the combined ids of a track and a pad) can equal the id of another item, so the teardrop takes the next free id.
        while taken.contains(&zone.uuid) {
            zone.uuid.increment();
        }
        taken.insert(zone.uuid);
    }
}

fn teardrop_zones(board: &Board) -> BTreeMap<Kiid, &Zone> {
    board.zones.iter().map(|zone| &**zone).filter(|zone| zone.is_teardrop_area()).map(|zone| (zone.uuid, zone)).collect()
}

fn merge_teardrops(commit: &mut Commit, rebuilt: &Board) -> Result<(), CommandError> {
    let Some((_, board)) = &commit.design().board else { return Ok(()) };
    let old = teardrop_zones(board);
    let new = teardrop_zones(rebuilt);
    let removed: Vec<Kiid> = old.keys().filter(|id| !new.contains_key(id)).copied().collect();
    let changed: Vec<Zone> = new.iter().filter(|(id, zone)| old.get(id).is_some_and(|before| before != *zone)).map(|(_, zone)| (*zone).clone()).collect();
    let added: Vec<Zone> = rebuilt.zones.iter().filter(|zone| zone.is_teardrop_area() && !old.contains_key(&zone.uuid)).map(|zone| (**zone).clone()).collect();
    for id in removed {
        commit.remove(DocId::Board, id)?;
    }
    for zone in changed {
        commit.replace(DocId::Board, zone.uuid, Item::Board(BoardItem::Zone(zone)))?;
    }
    for zone in added {
        commit.add(DocId::Board, Item::Board(BoardItem::Zone(zone)))?;
    }
    Ok(())
}
