// Port of KiCad 10.0.8 pcbnew/tools/board_editor_control.cpp (BOARD_EDITOR_CONTROL::RepairBoard), pcbnew/board.cpp (BOARD::RepairDuplicateItemUuids)
// and pcbnew/tools/footprint_editor_control.cpp (FOOTPRINT_EDITOR_CONTROL::RepairFootprint).

use std::collections::HashSet;

use serde_json::json;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item, List, Slot};
use super::CommandError;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;
use super::pcb_item::BoardItem;
use crate::pcb::text::FieldId;
use crate::pcb::track::BoardTrack;

pub(super) const REPAIR_BOARD: CommandDef = CommandDef {
    name: "board.repair_board",
    effects: &[],
    title: "Repair board",
    description: "Replaces the ids of items that share an id with another item, as Repair Board does. Footprints claim their ids first, \
                  then pads, then tracks and vias, then the reference and value of each footprint with its drawings, zones and groups, \
                  then the drawings, zones, points, groups and generators of the board. The result holds `duplicates`, the number of \
                  ids replaced. KiCad's other repair, the re-parenting of a net that the net list lost, has no case here: the net of \
                  an item is an index into the net list.",
    args: &[],
    kicad_actions: &["pcbnew.Control.repairBoard"],
    run: repair_board,
};

pub(super) const REPAIR_FOOTPRINT: CommandDef = CommandDef {
    name: "footprint.repair_footprint",
    effects: &[],
    title: "Repair footprint",
    description: "Replaces the ids of the items of a footprint document that share an id, as Repair Footprint does: the footprint                   claims its id first, then the pads, then the reference and the value, the drawings, the zones and the groups.                   The result holds `duplicates`, the number of ids replaced.",
    args: &[ArgDef::new("document", ArgKind::Text, "The footprint document, as Nickname:Name.").required()],
    kicad_actions: &["pcbnew.ModuleEditor.repairFootprint"],
    run: repair_footprint,
};

fn repair_footprint(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = super::footprint_edit::footprint_document(commit.design(), args.text("document"))?;
    let mut footprint = commit.design().footprint(doc).clone();
    let duplicates = repair_footprint_ids(&mut footprint);
    if duplicates > 0 {
        let slot = commit.design().locate(doc, commit.design().footprint(doc).uuid).expect("an open footprint has its slot");
        commit.replace_slot(doc, slot, Item::Board(BoardItem::Footprint(footprint)));
    }
    commit.output(json!({ "duplicates": duplicates }));
    Ok(())
}

pub(super) fn repair_footprint_ids(footprint: &mut Footprint) -> usize {
    let mut seen: HashSet<Kiid> = HashSet::new();
    let mut duplicates = 0;
    let mut claim = |id: &mut Kiid| {
        if seen.contains(id) {
            duplicates += 1;
            *id = Kiid::random();
        }
        seen.insert(*id);
    };
    claim(&mut footprint.uuid);
    footprint.pads.iter_mut().for_each(|pad| claim(&mut pad.uuid));
    for id in [FieldId::Reference, FieldId::Value] {
        footprint.fields.iter_mut().filter(|field| field.id == id).for_each(|field| claim(&mut field.text.uuid));
    }
    footprint.drawings.iter_mut().for_each(|drawing| claim(super::pcb_edit::drawing_uuid(drawing)));
    footprint.zones.iter_mut().for_each(|zone| claim(&mut zone.uuid));
    footprint.groups.iter_mut().for_each(|group| claim(&mut group.uuid));
    duplicates
}

fn repair_board(commit: &mut Commit, _args: &Args) -> Result<(), CommandError> {
    if !commit.design().documents().contains(&DocId::Board) {
        return Err(CommandError::Refused("The project has no board.".to_string()));
    }
    let mut board = commit.design().pcb().clone();
    let duplicates = repair_duplicate_item_uuids(&mut board);
    if duplicates > 0 {
        replace_changed(commit, &board);
    }
    commit.output(json!({ "duplicates": duplicates }));
    Ok(())
}

fn repair_duplicate_item_uuids(board: &mut Board) -> usize {
    let mut seen: HashSet<Kiid> = HashSet::new();
    let mut duplicates = 0;
    let mut claim = |id: &mut Kiid| {
        if seen.contains(id) {
            duplicates += 1;
            *id = Kiid::random();
        }
        seen.insert(*id);
    };
    for footprint in &mut board.footprints {
        claim(&mut footprint.uuid);
    }
    for footprint in &mut board.footprints {
        footprint.pads.iter_mut().for_each(|pad| claim(&mut pad.uuid));
    }
    for track in &mut board.tracks {
        match track {
            BoardTrack::Track(track) => claim(&mut track.uuid),
            BoardTrack::Via(via) => claim(&mut via.uuid),
        }
    }
    for footprint in &mut board.footprints {
        for field in footprint.fields.iter_mut().filter(|field| matches!(field.id, FieldId::Reference)) {
            claim(&mut field.text.uuid);
        }
        for field in footprint.fields.iter_mut().filter(|field| matches!(field.id, FieldId::Value)) {
            claim(&mut field.text.uuid);
        }
        for drawing in &mut footprint.drawings {
            claim(super::pcb_edit::drawing_uuid(drawing));
        }
        footprint.zones.iter_mut().for_each(|zone| claim(&mut zone.uuid));
        footprint.groups.iter_mut().for_each(|group| claim(&mut group.uuid));
    }
    for drawing in &mut board.drawings {
        claim(super::pcb_edit::drawing_uuid(drawing));
    }
    board.zones.iter_mut().for_each(|zone| claim(&mut zone.uuid));
    board.points.iter_mut().for_each(|point| claim(&mut point.uuid));
    board.groups.iter_mut().for_each(|group| claim(&mut group.uuid));
    board.generators.iter_mut().for_each(|generator| claim(&mut generator.uuid));
    duplicates
}

fn replace_changed(commit: &mut Commit, repaired: &Board) {
    let mut replacements: Vec<(Slot, Item)> = Vec::new();
    let mut compare = |list: List, index: usize, item: BoardItem| {
        let slot = Slot { list, index };
        let new = Item::Board(item);
        if commit.design().get(DocId::Board, slot) != new {
            replacements.push((slot, new));
        }
    };
    repaired.footprints.iter().enumerate().for_each(|(at, item)| compare(List::Footprints, at, BoardItem::Footprint(Footprint::clone(item))));
    repaired.drawings.iter().enumerate().for_each(|(at, item)| compare(List::Drawings, at, BoardItem::Drawing(item.clone())));
    repaired.tracks.iter().enumerate().for_each(|(at, item)| compare(List::Tracks, at, BoardItem::Track(item.clone())));
    repaired.zones.iter().enumerate().for_each(|(at, item)| compare(List::Zones, at, BoardItem::Zone(crate::pcb::zone::Zone::clone(item))));
    repaired.points.iter().enumerate().for_each(|(at, item)| compare(List::Points, at, BoardItem::Point(item.clone())));
    repaired.groups.iter().enumerate().for_each(|(at, item)| compare(List::Groups, at, BoardItem::Group(item.clone())));
    repaired.generators.iter().enumerate().for_each(|(at, item)| compare(List::Generators, at, BoardItem::Generator(item.clone())));
    for (slot, item) in replacements {
        commit.replace_slot(DocId::Board, slot, item);
    }
}
