// Port of KiCad 10.0.8 pcbnew/tools/edit_tool.cpp: the footprint children that EDIT_TOOL::Rotate, EDIT_TOOL::Flip
// and EDIT_TOOL::DeleteItems take in the board editor after FilterCollectorForHierarchy and FilterCollectorForFreePads
// (pcbnew/tools/pcb_selection_tool.cpp), with PCB_TEXT::Rotate, PCB_TEXT::Flip (pcbnew/pcb_text.cpp), PAD::Rotate and
// PAD::Flip (pcbnew/pad.cpp).

use std::collections::HashSet;

use crate::geom::V2;
use crate::geom::shape::FlipDirection;
use crate::kiid::Kiid;
use crate::pcb::footprint::Footprint;
use crate::pcb::item::Drawing;
use crate::pcb::pad::Pad;
use crate::pcb::text::Text;
use crate::pcb::trigo::EdaAngle;

use super::CommandError;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::pcb_item::{BoardItem, BoardRef};
use super::pcb_transform::{self, FlipContext};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Field,
    Text,
    Pad,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Child {
    pub footprint: Kiid,
    pub id: Kiid,
    kind: Kind,
}

fn kind_in(footprint: &Footprint, id: Kiid) -> Option<Kind> {
    if footprint.fields.iter().any(|field| field.text.uuid == id) {
        return Some(Kind::Field);
    }
    if footprint.drawings.iter().any(|drawing| matches!(drawing, Drawing::Text(text) if text.uuid == id)) {
        return Some(Kind::Text);
    }
    footprint.pads.iter().any(|pad| pad.uuid == id).then_some(Kind::Pad)
}

fn footprint_of<'c>(commit: &'c Commit, id: Kiid) -> Option<&'c Footprint> {
    let slot = commit.design().locate(DocId::Board, id)?;
    match commit.design().board_ref(slot) {
        BoardRef::Footprint(footprint) => Some(footprint),
        _ => None,
    }
}

pub(super) fn split(commit: &Commit, ids: &[Kiid], pads_stand_for_footprint: bool) -> Result<(Vec<Kiid>, Vec<Child>), CommandError> {
    let mut top: Vec<Kiid> = Vec::new();
    let mut children: Vec<Child> = Vec::new();
    let (mut tops, mut inside) = (HashSet::new(), HashSet::new());
    for &id in ids {
        let item = match commit.find(id) {
            Ok(_) => id,
            Err(CommandError::InsideItem { id, parent }) => {
                let kind = footprint_of(commit, parent).and_then(|footprint| kind_in(footprint, id)).ok_or(CommandError::InsideItem { id, parent })?;
                if kind == Kind::Pad && !commit.free_pads() {
                    if !pads_stand_for_footprint {
                        continue;
                    }
                    parent
                } else {
                    let child = Child { footprint: parent, id, kind };
                    if inside.insert(child) {
                        children.push(child);
                    }
                    continue;
                }
            }
            Err(error) => return Err(error),
        };
        if tops.insert(item) {
            top.push(item);
        }
    }
    children.retain(|child| !tops.contains(&child.footprint));
    Ok((top, children))
}

pub(super) fn split_texts(commit: &Commit, ids: &[Kiid]) -> (Vec<Kiid>, Vec<Child>) {
    let mut others = Vec::new();
    let mut texts: Vec<Child> = Vec::new();
    let mut named = HashSet::new();
    for &id in ids {
        let child = match commit.find(id) {
            Err(CommandError::InsideItem { id, parent }) => footprint_of(commit, parent).and_then(|footprint| kind_in(footprint, id)).filter(|&kind| kind != Kind::Pad).map(|kind| Child { footprint: parent, id, kind }),
            _ => None,
        };
        match child {
            Some(child) => texts.extend(named.insert(child).then_some(child)),
            None => others.push(id),
        }
    }
    if !texts.is_empty() {
        let whole: HashSet<Kiid> = others.iter().copied().collect();
        texts.retain(|child| !whole.contains(&child.footprint));
    }
    (others, texts)
}

pub(super) fn move_by(commit: &mut Commit, child: Child, delta: V2) -> Result<(), CommandError> {
    edit(commit, child, |text| text.base.pos = text.base.pos + delta, |_| {})
}

pub(super) fn position(commit: &Commit, child: Child) -> Option<V2> {
    let footprint = footprint_of(commit, child.footprint)?;
    match child.kind {
        Kind::Field => footprint.fields.iter().find(|field| field.text.uuid == child.id).map(|field| field.text.base.pos),
        Kind::Text => footprint.drawings.iter().find_map(|drawing| match drawing {
            Drawing::Text(text) if text.uuid == child.id => Some(text.base.pos),
            _ => None,
        }),
        Kind::Pad => footprint.pads.iter().find(|pad| pad.uuid == child.id).map(|pad| pad.pos),
    }
}

fn modify(commit: &mut Commit, child: Child, change: impl FnOnce(&mut Footprint)) -> Result<(), CommandError> {
    commit.modify(DocId::Board, child.footprint, |item| {
        if let Item::Board(BoardItem::Footprint(footprint)) = item {
            change(footprint);
        }
    })
}

fn edit(commit: &mut Commit, child: Child, on_text: impl Fn(&mut Text), on_pad: impl FnOnce(&mut Pad)) -> Result<(), CommandError> {
    modify(commit, child, |footprint| match child.kind {
        Kind::Field => {
            if let Some(field) = footprint.fields.iter_mut().find(|field| field.text.uuid == child.id) {
                on_text(&mut field.text);
            }
        }
        Kind::Text => {
            for drawing in &mut footprint.drawings {
                if let Drawing::Text(text) = drawing
                    && text.uuid == child.id
                {
                    on_text(text);
                }
            }
        }
        Kind::Pad => {
            if let Some(pad) = footprint.pads.iter_mut().find(|pad| pad.uuid == child.id) {
                on_pad(pad);
            }
        }
    })
}

pub(super) fn rotate(commit: &mut Commit, child: Child, centre: V2, angle: EdaAngle) -> Result<(), CommandError> {
    edit(commit, child, |text| pcb_transform::rotate_text(text, centre, angle), |pad| pad.rotate(centre, angle))
}

pub(super) fn flip(commit: &mut Commit, child: Child, centre: V2, direction: FlipDirection, context: &FlipContext) -> Result<(), CommandError> {
    edit(commit, child, |text| pcb_transform::flip_text(text, centre, direction, context), |pad| pcb_transform::flip_pad(pad, centre, direction, context))
}

pub(super) fn delete(commit: &mut Commit, child: Child) -> Result<(), CommandError> {
    let hidden = footprint_of(commit, child.footprint).is_some_and(|footprint| footprint.fields.iter().any(|field| field.text.uuid == child.id && !field.text.base.visible));
    if hidden {
        return Ok(());
    }
    modify(commit, child, |footprint| match child.kind {
        Kind::Field => {
            if let Some(field) = footprint.fields.iter_mut().find(|field| field.text.uuid == child.id) {
                field.text.base.visible = false;
            }
        }
        Kind::Text => footprint.drawings.retain(|drawing| !matches!(drawing, Drawing::Text(text) if text.uuid == child.id)),
        Kind::Pad => footprint.pads.retain(|pad| pad.uuid != child.id),
    })
}
