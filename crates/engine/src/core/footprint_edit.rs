// Port of KiCad 10.0.8 pcbnew/footprint_edit_frame.cpp, pcbnew/footprint_editor_utils.cpp and
// pcbnew/footprint_libraries_utils.cpp: the footprint editor's document, a library footprint that the editor holds on
// its own board and stages as a whole for every change of a child (BOARD_COMMIT in the footprint editor).

mod anchor;
mod check;
mod cleanup;
pub(super) mod clipboard;
mod export;
mod export_file;
#[cfg(test)]
mod export_tests;
#[cfg(test)]
mod embedded_tests;
mod from_board;
mod items;
mod libraries;
pub(super) mod library;
pub mod pad_edit;
mod embedded;
mod field_table;
mod pad_table;
mod pads;
mod properties;
mod to_board;
mod wizard;
#[cfg(test)]
mod orphan_layers_tests;
#[cfg(test)]
pub(super) mod tests;

use std::collections::BTreeMap;

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;
use crate::pcb::group::Group;
use crate::pcb::item::Drawing;
use crate::pcb::pad::Pad;
use crate::pcb::point::Point;
use crate::pcb::text::Field;
use crate::pcb::zone::Zone;

use super::commit::{Commit, Picker};
use super::design::{Design, DocId, Held, Item};
use super::pcb_item::{BoardItem, BoardRef};
use super::{CommandError, Diff, ItemChange};

pub(super) use anchor::SET_ANCHOR;
pub(super) use check::{CHECK, CHECKER};
pub(super) use export::EXPORT_FOOTPRINTS;
pub(super) use export_file::EXPORT_FILE;
pub use from_board::library_copy;
pub(super) use from_board::LOAD_FROM_BOARD;
pub(super) use items::{place_child, ITEM_ADD, ITEM_DELETE, ITEM_DUPLICATE, ITEM_FLIP, ITEM_GROUP, ITEM_MIRROR, ITEM_MOVE, ITEM_REPLACE, ITEM_ROTATE, ITEM_UNGROUP};
pub(super) use libraries::{LIBRARY_ADD, LIBRARY_CREATE};
pub(super) use library::{CLOSE, COPY, DELETE, DUPLICATE, EDIT, IMPORT, NEW, PASTE, RENAME, REVERT, SAVE_AS};
pub(super) use cleanup::CLEANUP_GRAPHICS;
pub(super) use pad_edit::{EXPLODE_PAD, RECOMBINE_PAD};
pub(super) use embedded::{ADD_EMBEDDED_FILE, REMOVE_EMBEDDED_FILE, SET_EMBEDDED_FONTS};
pub(super) use field_table::{EDIT_FIELDS, FIELD_TABLE, row, set_row};
pub(super) use pad_table::{EDIT_PADS, PAD_TABLE};
pub(super) use pads::{APPLY_PAD_SETTINGS, COPY_PAD_SETTINGS, PLACE_PAD, PUSH_PAD_SETTINGS, RENUMBER_PADS, SET_PAD_PROPERTIES};
pub(super) use properties::SET_PROPERTIES;
pub(super) use to_board::SAVE_TO_BOARD;
pub(super) use wizard::{WIZARDS_LIST, WIZARD_BUILD};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Child<'a> {
    Field(&'a Field),
    Pad(&'a Pad),
    Drawing(&'a Drawing),
    Zone(&'a Zone),
    Point(&'a Point),
    Group(&'a Group),
}

pub const CHILD_KINDS: &[&str] = &["property", "pad", "fp_line", "fp_rect", "fp_arc", "fp_circle", "fp_poly", "fp_curve", "fp_ellipse", "fp_ellipse_arc", "fp_text", "fp_text_box"];

pub fn child_kind(child: Child) -> &'static str {
    match child {
        Child::Field(_) => "property",
        Child::Pad(_) => "pad",
        Child::Drawing(drawing) => match BoardRef::Drawing(drawing).kind() {
            "gr_line" => "fp_line",
            "gr_rect" => "fp_rect",
            "gr_arc" => "fp_arc",
            "gr_circle" => "fp_circle",
            "gr_poly" => "fp_poly",
            "gr_curve" => "fp_curve",
            "gr_ellipse" => "fp_ellipse",
            "gr_ellipse_arc" => "fp_ellipse_arc",
            "gr_text" => "fp_text",
            "gr_text_box" => "fp_text_box",
            other => other,
        },
        Child::Zone(_) => "zone",
        Child::Point(_) => "point",
        Child::Group(_) => "group",
    }
}

pub fn children(footprint: &Footprint) -> Vec<(Kiid, Child<'_>)> {
    let mut out: Vec<(Kiid, Child)> = Vec::new();
    out.extend(footprint.fields.iter().map(|field| (field.text.uuid, Child::Field(field))));
    out.extend(footprint.pads.iter().map(|pad| (pad.uuid, Child::Pad(pad))));
    out.extend(footprint.drawings.iter().map(|drawing| (drawing.uuid(), Child::Drawing(drawing))));
    out.extend(footprint.zones.iter().map(|zone| (zone.uuid, Child::Zone(zone))));
    out.extend(footprint.points.iter().map(|point| (point.uuid, Child::Point(point))));
    out.extend(footprint.groups.iter().map(|group| (group.uuid, Child::Group(group))));
    out
}

pub fn child_position_and_label(child: Child) -> (Option<V2>, String) {
    match child {
        Child::Field(field) => (Some(field.text.base.pos), format!("{}: {}", field.name(), field.text.base.text)),
        Child::Pad(pad) => (Some(pad.pos), pad.number.clone()),
        Child::Drawing(drawing) => (super::pcb_item::position(BoardRef::Drawing(drawing)), super::pcb_item::label(BoardRef::Drawing(drawing), &Board::default())),
        Child::Zone(zone) => (super::pcb_item::position(BoardRef::Zone(zone)), zone.name.clone()),
        Child::Point(point) => (Some(point.pos), String::new()),
        Child::Group(group) => (None, group.name.clone()),
    }
}

pub(super) fn child_changes(design: &Design, pickers: &[Picker], diff: &mut Diff) {
    let mut before: BTreeMap<usize, Option<&Footprint>> = BTreeMap::new();
    for picker in pickers {
        match picker {
            Picker::New { doc: DocId::Footprint(index), .. } => {
                before.entry(*index).or_insert(None);
            }
            Picker::Deleted { doc: DocId::Footprint(index), item: Held::Item(Item::Board(BoardItem::Footprint(footprint))), .. }
            | Picker::Changed { doc: DocId::Footprint(index), item: Held::Item(Item::Board(BoardItem::Footprint(footprint))), .. } => {
                before.entry(*index).or_insert(Some(footprint));
            }
            _ => {}
        }
    }
    for (index, old) in before {
        let entry = &design.library_footprints[index];
        let document = entry.lib_id();
        let old_children = old.map(children).unwrap_or_default();
        let new_children = entry.footprint.as_ref().map(children).unwrap_or_default();
        let change = |id: Kiid, child: Child| ItemChange { document: document.clone(), id: id.to_string(), kind: child_kind(child) };
        for &(id, child) in &new_children {
            match old_children.iter().find(|(old_id, _)| *old_id == id) {
                None => diff.added.push(change(id, child)),
                Some((_, old_child)) if *old_child != child => diff.modified.push(change(id, child)),
                Some(_) => {}
            }
        }
        for &(id, child) in &old_children {
            if !new_children.iter().any(|(new_id, _)| *new_id == id) {
                diff.removed.push(change(id, child));
            }
        }
    }
}

pub(super) fn parse_footprint_text(text: &str) -> Result<Footprint, CommandError> {
    crate::pcb::parse_footprint(text).map_err(|error| CommandError::Text(error.to_string()))
}

pub(super) fn footprint_document(design: &Design, name: &str) -> Result<DocId, CommandError> {
    match design.document(name)? {
        doc @ DocId::Footprint(_) => Ok(doc),
        _ => Err(CommandError::Refused(format!("{name:?} is not a library footprint; footprint.edit opens one"))),
    }
}

pub(super) fn child_document(design: &Design, id: Kiid) -> Result<DocId, CommandError> {
    let mut found = design.documents().into_iter().filter(|doc| {
        matches!(doc, DocId::Footprint(_)) && super::pcb_item::ids(BoardRef::Footprint(design.footprint(*doc))).contains(&id)
    });
    match (found.next(), found.next()) {
        (Some(doc), None) => Ok(doc),
        (Some(_), Some(_)) => Err(CommandError::AmbiguousItem(id)),
        (None, _) => Err(CommandError::Refused(format!("{id} is not in an open library footprint"))),
    }
}

pub(super) fn children_document(design: &Design, ids: &[Kiid]) -> Result<DocId, CommandError> {
    let mut doc = None;
    for &id in ids {
        let found = child_document(design, id)?;
        if doc.is_some_and(|doc| doc != found) {
            return Err(CommandError::Refused("the items are in different library footprints".to_string()));
        }
        doc = Some(found);
    }
    doc.ok_or_else(|| CommandError::bad_argument("ids", "no item is named"))
}

pub(super) fn child_item(design: &Design, doc: DocId, id: Kiid) -> Option<BoardItem> {
    match items::child_mut(&mut design.footprint(doc).clone(), id)? {
        items::ChildMut::Drawing(drawing) => Some(BoardItem::Drawing(drawing.clone())),
        items::ChildMut::Zone(zone) => Some(BoardItem::Zone(zone.clone())),
        _ => None,
    }
}

pub(super) fn store_child(commit: &mut Commit, doc: DocId, id: Kiid, item: BoardItem) -> Result<(), CommandError> {
    modify_footprint(commit, doc, |footprint| {
        match (items::child_mut(footprint, id), item) {
            (Some(items::ChildMut::Drawing(slot)), BoardItem::Drawing(drawing)) => *slot = drawing,
            (Some(items::ChildMut::Zone(slot)), BoardItem::Zone(zone)) => *slot = zone,
            _ => return Err(CommandError::UnknownItem(id)),
        }
        Ok(())
    })
}

pub(super) fn modify_footprint<R>(commit: &mut Commit, doc: DocId, change: impl FnOnce(&mut Footprint) -> Result<R, CommandError>) -> Result<R, CommandError> {
    let mut footprint = commit.design().footprint(doc).clone();
    let id = footprint.uuid;
    let result = change(&mut footprint)?;
    commit.modify(doc, id, |item| *item = Item::Board(BoardItem::Footprint(footprint)))?;
    Ok(result)
}
