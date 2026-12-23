// Port of KiCad 10.0.8 pcbnew/kicad_clipboard.cpp (CLIPBOARD_IO::SaveSelection, Parse) and pcbnew/tools/pcb_control.cpp (Paste, placeBoardItems, pruneItemLayers).

use crate::kicad11::unplaceable;
use std::collections::{BTreeSet, HashSet};

use serde_json::json;

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;
use crate::pcb::item::Drawing;
use crate::pcb::layer::{B_CU, F_CU, Lset};
use crate::pcb::out::{CTL_OMIT_INITIAL_COMMENTS, Out};
use crate::pcb::text::Text;
use crate::pcb::text_polygons::draw_rotation;
use crate::pcb::track::{BoardTrack, Via};
use crate::sexpr::FormatMode;

use super::args::Args;
use super::commit::{Commit, Extremes, board_item_extremes, check_extremes};
use super::design::{Design, DocId, Item};
use super::pcb_array::reannotate_duplicates;
use super::pcb_item::{self, BoardItem};
use super::pcb_table_paste::{delete_unselected_cells, paste_cells, table_of_cell};
use super::pcb_zone_derived::unique_zone_name;
use super::{CommandError, design_block};

const DEFAULT_REFERENCE: &str = "REF**";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PasteMode {
    Keep,
    Unique,
    Remove,
}

pub(super) fn paste_mode(name: Option<&str>) -> PasteMode {
    match name {
        Some("unique") => PasteMode::Unique,
        Some("remove") => PasteMode::Remove,
        _ => PasteMode::Keep,
    }
}

fn text_without_tokens(footprint: &Footprint, text: &mut Text) {
    match text.base.text.as_str() {
        "${VALUE}" => text.base.text = footprint.value().to_string(),
        "${REFERENCE}" => text.base.text = footprint.reference().to_string(),
        _ => {}
    }
}

fn footprint_child(board: &Board, id: Kiid) -> Option<BoardItem> {
    for footprint in &board.footprints {
        if let Some(field) = footprint.fields.iter().find(|field| field.text.uuid == id) {
            let mut text = Text::new_on_board();
            text.base = field.text.base.clone();
            text.base.angle = draw_rotation(&field.text.base, true);
            text.layer = field.text.layer;
            text_without_tokens(footprint, &mut text);
            return Some(BoardItem::Drawing(Drawing::Text(Box::new(text))));
        }
        if let Some(pad) = footprint.pads.iter().find(|pad| pad.uuid == id) {
            let mut wrapper = Footprint::new();
            wrapper.pos = pad.pos;
            wrapper.pads.push(pad.clone());
            return Some(BoardItem::Footprint(wrapper));
        }
        if let Some(drawing) = footprint.drawings.iter().find(|drawing| drawing.uuid() == id) {
            let mut drawing = drawing.clone();
            if let Drawing::Text(text) = &mut drawing {
                text_without_tokens(footprint, text);
            }
            return Some(BoardItem::Drawing(drawing));
        }
        if let Some(zone) = footprint.zones.iter().find(|zone| zone.uuid == id) {
            return Some(BoardItem::Zone(zone.clone()));
        }
        if let Some(point) = footprint.points.iter().find(|point| point.uuid == id) {
            return Some(BoardItem::Point(point.clone()));
        }
    }
    None
}

pub(super) fn holds(design: &Design, id: Kiid) -> bool {
    design.board.is_some()
        && (design.locate(DocId::Board, id).is_some() || footprint_child(design.pcb(), id).is_some() || table_of_cell(&design.pcb().drawings, id).is_some())
}

fn board_item(design: &Design, id: Kiid) -> Result<BoardItem, CommandError> {
    let Some(slot) = design.locate(DocId::Board, id) else {
        return footprint_child(design.pcb(), id).ok_or_else(|| CommandError::argument("ids", format!("{id} is not an item of the board")));
    };
    match design.get(DocId::Board, slot) {
        Item::Board(item) => Ok(item),
        Item::Sch(_) => unreachable!("a board slot holds a board item"),
    }
}

fn unlock(item: &mut BoardItem) {
    match item {
        BoardItem::Footprint(footprint) => footprint.locked = false,
        BoardItem::Drawing(drawing) => match drawing {
            Drawing::Shape(shape) => shape.locked = false,
            Drawing::Text(text) => text.locked = false,
            Drawing::TextBox(text_box) => text_box.locked = false,
            Drawing::Target(target) => target.locked = false,
            Drawing::ReferenceImage(image) => image.locked = false,
            Drawing::Table(table) => table.locked = false,
            Drawing::Barcode(barcode) => barcode.locked = false,
            Drawing::Dimension(_) => {}
        },
        BoardItem::Track(BoardTrack::Track(track)) => track.locked = false,
        BoardItem::Track(BoardTrack::Via(via)) => via.locked = false,
        BoardItem::Zone(zone) => zone.locked = false,
        BoardItem::Point(point) => point.locked = false,
        BoardItem::Group(group) => group.locked = false,
        BoardItem::Generator(generator) => generator.locked = false,
    }
}

fn collect(design: &Design, id: Kiid, delta: V2, items: &mut Vec<BoardItem>, cells: &[Kiid]) -> Result<(), CommandError> {
    let mut item = board_item(design, id)?;
    unlock(&mut item);
    pcb_item::move_item(&mut item, delta);
    if let BoardItem::Drawing(Drawing::Table(table)) = &mut item
        && cells.iter().any(|cell| table.cells.iter().any(|candidate| candidate.textbox.uuid == *cell))
    {
        let selected: BTreeSet<Kiid> = cells.iter().copied().collect();
        delete_unselected_cells(table, &selected);
    }
    let members = item.members().cloned().unwrap_or_default();
    items.push(item);
    for member in members {
        collect(design, member, delta, items, cells)?;
    }
    Ok(())
}

pub(super) fn footprint_text(board: &Board, footprint: &Footprint) -> String {
    let mut out = Out::new(CTL_OMIT_INITIAL_COMMENTS, Some(board.copper_layer_count), &board.nets);
    out.board_layers = Some(board.enabled_layers);
    out.board = Some(board);
    out.format_footprint(footprint, Some(&board.enabled_layers.cu_stack()));
    out.w.finish(FormatMode::CompactTextProperties)
}

pub(super) fn copy(design: &Design, ids: &[Kiid], reference: Option<[i64; 2]>) -> Result<String, CommandError> {
    if ids.is_empty() {
        return Err(CommandError::argument("ids", "the selection is empty".to_string()));
    }
    let board = design.pcb();
    let delta = match reference {
        Some([x, y]) => design.offset(DocId::Board, -x, -y)?,
        None => V2::ZERO,
    };
    if let [id] = ids
        && table_of_cell(&board.drawings, *id).is_none()
        && let BoardItem::Footprint(mut footprint) = board_item(design, *id)?
    {
        footprint.pads.iter_mut().for_each(|pad| pad.net = 0);
        footprint.locked = false;
        let mut item = BoardItem::Footprint(footprint);
        pcb_item::move_item(&mut item, delta);
        let BoardItem::Footprint(footprint) = &item else { unreachable!("a footprint stays a footprint") };
        return Ok(footprint_text(board, footprint));
    }
    let mut out = Out::new(CTL_OMIT_INITIAL_COMMENTS, Some(board.copper_layer_count), &board.nets);
    out.board_layers = Some(board.enabled_layers);
    out.board = Some(board);
    let mut items = Vec::new();
    let mut promoted = HashSet::new();
    for &id in ids {
        let table = table_of_cell(&board.drawings, id).map(|table| table.uuid);
        if table.is_some_and(|table| !promoted.insert(table)) {
            continue;
        }
        collect(design, table.unwrap_or(id), delta, &mut items, ids)?;
    }
    out.format_clipboard_header(board);
    for item in &items {
        pcb_item::format_ref(&mut out, board, item.as_ref());
    }
    out.print(")");
    Ok(out.w.finish(FormatMode::CompactTextProperties))
}

pub(super) fn parse(text: &str) -> Option<Board> {
    let trimmed = text.trim_start();
    if trimmed.starts_with("(kicad_pcb") {
        return crate::pcb::parse_board(text).ok().filter(|board| unplaceable(&board.unread(), "this").is_none());
    }
    if trimmed.starts_with("(footprint") || trimmed.starts_with("(module") {
        let footprint = crate::pcb::parse_footprint(text).ok().filter(|footprint| unplaceable(&footprint.unread(), "this").is_none())?;
        return Some(Board { footprints: vec![footprint.into()], ..Board::default() });
    }
    None
}

fn clear_nets(clip: &mut Board) {
    clip.footprints.iter_mut().flat_map(|footprint| footprint.pads.iter_mut()).for_each(|pad| pad.net = 0);
    for track in &mut clip.tracks {
        match track {
            BoardTrack::Track(track) => track.net = 0,
            BoardTrack::Via(via) => via.net = 0,
        }
    }
    clip.zones.iter_mut().for_each(|zone| zone.net = 0);
    for drawing in &mut clip.drawings {
        match drawing {
            Drawing::Shape(shape) => shape.net = 0,
            Drawing::TextBox(text_box) => text_box.net = 0,
            _ => {}
        }
    }
}

fn has_valid_layer_pair(via: &Via, copper_layer_count: i32) -> bool {
    let limit = copper_layer_count * 2;
    let drill = &via.padstack.drill;
    [drill.start, drill.end].into_iter().all(|layer| layer.0 <= B_CU.0 || layer.0 <= limit)
}

fn prune_item_layers(clip: &mut Board, enabled: Lset, copper_layer_count: i32) -> usize {
    let before = clip.drawings.len() + clip.tracks.len() + clip.zones.len() + clip.points.len();
    clip.drawings.retain_mut(|drawing| {
        let allowed = drawing.layer_set().and(enabled);
        if let Drawing::Shape(shape) = drawing
            && allowed.any()
        {
            shape.set_layer_set(allowed);
        }
        allowed.any()
    });
    clip.tracks.retain(|track| match track {
        BoardTrack::Track(track) => enabled.contains(track.layer),
        BoardTrack::Via(via) => has_valid_layer_pair(via, copper_layer_count),
    });
    clip.zones.retain_mut(|zone| {
        zone.layers = zone.layers.and(enabled);
        zone.layers.any()
    });
    clip.points.retain(|point| enabled.contains(point.layer));
    before - (clip.drawings.len() + clip.tracks.len() + clip.zones.len() + clip.points.len())
}

pub(super) fn paste(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let mode = paste_mode(args.opt_text("mode"));
    let at = match args.opt_point("at") {
        Some([x, y]) => Some(commit.design().offset(DocId::Board, x, y)?),
        None => None,
    };
    let text = args.text("text");
    let Some(mut clip) = parse(text) else {
        if let Some(image) = args.opt_text("image") {
            let bytes = crate::sch::items::base64_decode(image).unwrap_or_default();
            let Some(mut image) = super::pcb_image::reference_image(&bytes, V2::ZERO, F_CU) else { return Ok(()) };
            if let Some(at) = at {
                check_extremes(&Extremes::point(V2::ZERO), at, "at", "at")?;
                image.pos = at;
            }
            return commit.add(DocId::Board, Item::Board(BoardItem::Drawing(Drawing::ReferenceImage(image))));
        }
        if text.is_empty() {
            return Ok(());
        }
        let mut item = Text::new_on_board();
        item.base.text = text.to_string();
        item.layer = super::pcb_property::layer_by_name(commit.design().pcb(), args.text("layer"))
            .ok_or_else(|| CommandError::argument("layer", format!("{} is not a layer of the board", args.text("layer"))))?;
        let mut item = BoardItem::Drawing(Drawing::Text(Box::new(item)));
        if let Some(at) = at {
            let extremes = board_item_extremes(commit.design().pcb(), item.as_ref(), &|_| None).unwrap_or_else(|| Extremes::point(V2::ZERO));
            check_extremes(&extremes, at, "at", "at")?;
            pcb_item::move_item(&mut item, at);
        }
        return commit.add(DocId::Board, Item::Board(item));
    };
    let cells = args.opt_ids("ids").unwrap_or(&[]);
    if !cells.is_empty()
        && cells.iter().any(|cell| table_of_cell(&commit.design().pcb().drawings, *cell).is_some())
        && let Some(source) = clip.drawings.iter().find_map(|drawing| if let Drawing::Table(table) = drawing { Some(table.clone()) } else { None })
    {
        let pasted = paste_cells(commit, cells, &source)?;
        commit.output(json!({ "pasted": [], "cells": pasted, "skipped": 0 }));
        return Ok(());
    }
    let (enabled, copper_layer_count) = {
        let board = commit.design().pcb();
        (board.enabled_layers, board.copper_layer_count)
    };
    if args.bool("clear_nets") {
        clear_nets(&mut clip);
    }
    if mode == PasteMode::Remove {
        for footprint in &mut clip.footprints {
            set_reference(footprint, DEFAULT_REFERENCE);
        }
    }
    let skipped = prune_item_layers(&mut clip, enabled, copper_layer_count);
    let mut items = design_block::appended_items(commit, &clip)?;
    let board_footprints: Vec<Kiid> = commit.design().pcb().footprints.iter().map(|footprint| footprint.uuid).collect();
    let names: Vec<(Kiid, String)> = items
        .iter()
        .filter_map(|item| match item {
            BoardItem::Zone(zone) if !zone.name.is_empty() => Some((zone.uuid, unique_zone_name(commit.design().pcb(), &zone.name))),
            _ => None,
        })
        .collect();
    let grouped: HashSet<Kiid> = items.iter().filter_map(BoardItem::members).flatten().copied().collect();
    let pasted: Vec<Kiid> = items.iter().map(|item| item.as_ref().uuid()).filter(|id| !grouped.contains(id)).collect();
    let extremes: Vec<Extremes> = items
        .iter()
        .map(|item| {
            board_item_extremes(commit.design().pcb(), item.as_ref(), &|member: Kiid| {
                items.iter().find(|candidate| candidate.as_ref().uuid() == member).map(|candidate| candidate.as_ref())
            })
            .unwrap_or_else(|| Extremes::point(V2::ZERO))
        })
        .collect();
    for (item, extremes) in items.iter_mut().zip(&extremes) {
        match item {
            BoardItem::Footprint(footprint) => footprint.path.clear(),
            BoardItem::Zone(zone) => {
                if let Some((_, name)) = names.iter().find(|(id, _)| *id == zone.uuid) {
                    zone.name.clone_from(name);
                }
            }
            _ => {}
        }
        if let Some(at) = at
            && !matches!(item, BoardItem::Group(_))
        {
            check_extremes(extremes, at, "at", "at")?;
            pcb_item::move_item(item, at);
        }
    }
    for item in items {
        commit.add(DocId::Board, Item::Board(item))?;
    }
    if mode == PasteMode::Unique {
        reannotate_duplicates(commit, &board_footprints, &pasted, &[])?;
    }
    commit.output(json!({ "pasted": pasted.iter().map(ToString::to_string).collect::<Vec<_>>(), "skipped": skipped }));
    Ok(())
}

fn set_reference(footprint: &mut Footprint, reference: &str) {
    for field in footprint.fields.iter_mut().filter(|field| field.id == crate::pcb::text::FieldId::Reference) {
        field.text.base.text = reference.to_string();
    }
}
