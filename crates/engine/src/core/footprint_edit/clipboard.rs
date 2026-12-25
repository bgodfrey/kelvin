// Port of KiCad 10.0.8 pcbnew/kicad_clipboard.cpp (CLIPBOARD_IO::SaveSelection, the footprint editor branch) and
// pcbnew/tools/pcb_control.cpp (PCB_CONTROL::Paste in the footprint editor with pasteFootprintItemsToFootprintEditor
// and placeBoardItems).

use std::collections::HashSet;

use serde_json::json;

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::footprint::{Footprint, LibId};
use crate::pcb::footprint_editor::holder_board;
use crate::pcb::item::Drawing;
use crate::pcb::text::Text;
use crate::pcb::trigo::{EdaAngle, rotate_point};

use super::super::args::Args;
use super::super::commit::Commit;
use super::super::design::Design;
use super::super::pcb_edit::remap_uuids;
use super::super::pcb_item::{self, BoardItem};
use super::super::pcb_transform::rotate_item;
use super::super::{CommandError, pcb_clipboard, pcb_property};
use super::items::{ChildMut, child_mut, expand, move_child};
use super::{children, children_document, footprint_document, modify_footprint};

pub(in super::super) fn copy(design: &Design, ids: &[Kiid], reference: Option<[i64; 2]>) -> Result<String, CommandError> {
    let doc = children_document(design, ids)?;
    let source = design.footprint(doc);
    let delta = match reference {
        Some([x, y]) => design.offset(doc, -x, -y)?,
        None => V2::ZERO,
    };
    let mut partial = Footprint::new();
    partial.fpid = LibId { library: "clipboard".to_string(), item: Kiid::random().to_string() };
    let mut work = source.clone();
    let mut copied: Vec<Kiid> = Vec::new();
    for id in expand(source, ids)? {
        copied.push(id);
        match child_mut(&mut work, id) {
            Some(ChildMut::Field(field)) if !field.is_mandatory() => partial.fields.push(field.clone()),
            Some(ChildMut::Field(_)) | None => {}
            Some(ChildMut::Pad(pad)) => {
                let mut pad = pad.clone();
                pad.net = 0;
                partial.pads.push(pad);
            }
            Some(ChildMut::Drawing(drawing)) => partial.drawings.push(drawing.clone()),
            Some(ChildMut::Zone(zone)) => partial.zones.push(zone.clone()),
            Some(ChildMut::Point(point)) => partial.points.push(point.clone()),
            Some(ChildMut::Group(group)) => partial.groups.push(group.clone()),
        }
    }
    retain_known_members(&mut partial);
    for id in copied {
        if let Some(child) = child_mut(&mut partial, id) {
            move_child(child, delta);
        }
    }
    let board = holder_board(source, None, &design.footprint_editor.settings);
    Ok(pcb_clipboard::footprint_text(&board, &partial))
}

fn retain_known_members(footprint: &mut Footprint) {
    let known: HashSet<Kiid> = children(footprint).into_iter().map(|(id, _)| id).collect();
    for group in &mut footprint.groups {
        group.members.retain(|member| known.contains(member));
    }
}

fn rotate_drawing_about_itself(drawing: &mut Drawing, angle: EdaAngle, max_error: i32) {
    if angle.0 == 0.0 || matches!(drawing, Drawing::Table(_) | Drawing::ReferenceImage(_) | Drawing::Target(_)) {
        return;
    }
    let mut item = BoardItem::Drawing(drawing.clone());
    let Some(centre) = pcb_item::position(item.as_ref()) else { return };
    rotate_item(&mut item, centre, angle, max_error);
    if let BoardItem::Drawing(rotated) = item {
        *drawing = rotated;
    }
}

fn in_editor_frame(anchor: V2, clip: &Footprint, editor_pos: V2, editor_orient: EdaAngle) -> V2 {
    let relative = rotate_point(anchor - clip.pos, EdaAngle(-clip.orient.0));
    rotate_point(relative, editor_orient) + editor_pos
}

fn absorb(items: &mut Footprint, mut clip: Footprint, editor: &Footprint, max_error: i32) {
    let (from, to) = (EdaAngle(-clip.orient.0), editor.orient);
    for pad in &mut clip.pads {
        pad.net = 0;
    }
    items.pads.append(&mut clip.pads);
    for mut field in std::mem::take(&mut clip.fields) {
        if field.is_mandatory() {
            continue;
        }
        field.text.base.angle = EdaAngle(field.text.base.angle.0 - clip.orient.0 + editor.orient.0);
        let anchor = field.text.base.pos;
        pcb_item::offset(&mut field.text.base, in_editor_frame(anchor, &clip, editor.pos, editor.orient) - anchor);
        items.fields.push(field);
    }
    for mut drawing in std::mem::take(&mut clip.drawings) {
        if let Drawing::Text(text) = &mut drawing {
            text.base.angle = EdaAngle(text.base.angle.0 - clip.orient.0 + editor.orient.0);
        }
        rotate_drawing_about_itself(&mut drawing, from, max_error);
        rotate_drawing_about_itself(&mut drawing, to, max_error);
        let mut item = BoardItem::Drawing(drawing);
        if let Some(anchor) = pcb_item::position(item.as_ref()) {
            pcb_item::move_item(&mut item, in_editor_frame(anchor, &clip, editor.pos, editor.orient) - anchor);
        }
        let BoardItem::Drawing(drawing) = item else { unreachable!("a drawing stays a drawing") };
        items.drawings.push(drawing);
    }
    items.zones.append(&mut clip.zones);
    items.groups.append(&mut clip.groups);
}

pub(in super::super) fn paste(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = footprint_document(commit.design(), args.text("document"))?;
    let at = match args.opt_point("at") {
        Some([x, y]) => commit.design().offset(doc, x, y)?,
        None => V2::ZERO,
    };
    let text = args.text("text");
    let editor = commit.design().footprint(doc).clone();
    let max_error = Board::default().design.max_error;
    let mut items = Footprint::new();
    items.fields.clear();
    match pcb_clipboard::parse(text) {
        Some(clip) => {
            items.groups.extend(clip.groups);
            for footprint in clip.footprints {
                absorb(&mut items, footprint.into_inner(), &editor, max_error);
            }
            for drawing in clip.drawings.into_inner() {
                if !matches!(drawing, Drawing::Target(_) | Drawing::ReferenceImage(_)) {
                    items.drawings.push(drawing);
                }
            }
            items.points.extend(clip.points);
        }
        None if text.is_empty() => return Ok(()),
        None => {
            let holder = holder_board(commit.design().footprint(doc), None, &commit.design().footprint_editor.settings);
            let mut item = Text::new_on_board();
            item.base.text = text.to_string();
            item.layer = pcb_property::layer_by_name(&holder, args.text("layer"))
                .ok_or_else(|| CommandError::argument("layer", format!("{} is not a layer of the footprint", args.text("layer"))))?;
            items.drawings.push(Drawing::Text(Box::new(item)));
        }
    }
    retain_known_members(&mut items);
    let mut wrapped = BoardItem::Footprint(items);
    remap_uuids(&mut wrapped, &mut |_| Kiid::random());
    let BoardItem::Footprint(mut items) = wrapped else { unreachable!("the item is a footprint") };
    let grouped: HashSet<Kiid> = items.groups.iter().flat_map(|group| group.members.iter().copied()).collect();
    let pasted: Vec<Kiid> = children(&items).into_iter().map(|(id, _)| id).filter(|id| !grouped.contains(id)).collect();
    if at != V2::ZERO {
        let ids: Vec<Kiid> = children(&items).into_iter().map(|(id, _)| id).collect();
        for id in ids {
            if let Some(child) = child_mut(&mut items, id) {
                move_child(child, at);
            }
        }
    }
    modify_footprint(commit, doc, |footprint| {
        footprint.fields.append(&mut items.fields);
        footprint.pads.append(&mut items.pads);
        footprint.drawings.append(&mut items.drawings);
        footprint.zones.append(&mut items.zones);
        footprint.points.append(&mut items.points);
        footprint.groups.append(&mut items.groups);
        Ok(())
    })?;
    commit.output(json!({ "pasted": pasted, "skipped": 0 }));
    Ok(())
}
