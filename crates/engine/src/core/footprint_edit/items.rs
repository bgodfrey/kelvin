// Port of KiCad 10.0.8 pcbnew/tools/edit_tool.cpp in the footprint editor: Rotate, Flip, Mirror with mirrorPad and
// PAD::FlipPrimitives (pcbnew/pad.cpp), Duplicate with FOOTPRINT::DuplicateItem (pcbnew/footprint.cpp) and
// DeleteItems, on the children of a library footprint. The transforms of each kind are pcb-edit's.

use crate::geom::V2;
use crate::geom::shape::FlipDirection;
use crate::kiid::Kiid;
use crate::pcb::footprint::Footprint;
use crate::pcb::footprint_editor::{holder_board, next_pad_number};
use crate::pcb::group::Group;
use crate::pcb::item::Drawing;
use crate::pcb::pad::Pad;
use crate::pcb::padstack::PadShape;
use crate::pcb::point::Point;
use crate::pcb::shape::ShapeType;
use crate::pcb::text::Field;
use crate::pcb::trigo::EdaAngle;
use crate::pcb::zone::Zone;

use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::design::DocId;
use crate::pcb::board::Board;

use super::super::pcb_edit;
use super::super::pcb_item::{self, BoardItem, BoardRef};
use super::super::pcb_transform::{self, FlipContext};
use super::super::CommandError;
use super::{children_document, footprint_document, modify_footprint};

const DIRECTIONS: &[&str] = &["left_right", "top_bottom"];

pub(in super::super) const ITEM_ADD: CommandDef = CommandDef {
    name: "footprint_item.add",
    effects: &[],
    title: "Add footprint items",
    description: "Adds pads, graphics, texts, fields, zones, points and groups written as KiCad footprint file text \
                  to a library footprint, as a paste in the footprint editor does. Positions are in the footprint's \
                  own frame, which is the editor's. Every uuid must be new to the footprint; a group keeps only \
                  members from the same text.",
    args: &[
        ArgDef::new("document", ArgKind::Text, "The footprint document, as Nickname:Name.").required(),
        ArgDef::new("text", ArgKind::Text, "Footprint children, such as (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\")).").required(),
    ],
    kicad_actions: &[],
    run: item_add,
};

pub(in super::super) const ITEM_REPLACE: CommandDef = CommandDef {
    name: "footprint_item.replace",
    effects: &[],
    title: "Replace footprint item",
    description: "Replaces one child of a library footprint with new footprint file text of the same kind and uuid: \
                  every pad stack mode, custom pad primitives and every other field of the item. A group keeps its \
                  members.",
    args: &[
        ArgDef::new("id", ArgKind::Id, "The child to replace.").required(),
        ArgDef::new("text", ArgKind::Text, "The new child in footprint file syntax.").required(),
    ],
    kicad_actions: &[],
    run: item_replace,
};

pub(in super::super) const ITEM_DELETE: CommandDef = CommandDef {
    name: "footprint_item.delete",
    effects: &[],
    title: "Delete footprint items",
    description: "Deletes children of a library footprint as the footprint editor's delete does: a field is hidden, \
                  not deleted; a group goes with its members; an item leaves its group.",
    args: &[ArgDef::new("ids", ArgKind::Ids, "The children to delete.").required()],
    kicad_actions: &["common.Interactive.delete"],
    run: item_delete,
};

pub(in super::super) const ITEM_GROUP: CommandDef = CommandDef {
    name: "footprint_item.group",
    effects: &[],
    title: "Group footprint items",
    description: "Makes a new unnamed group of children of a library footprint, as KiCad's Group Items does in the                   footprint editor: every kind of child can be grouped; a child that is in a group leaves it.                   Fewer than two distinct children are refused.",
    args: &[ArgDef::new("ids", ArgKind::Ids, "The children to group.").required()],
    kicad_actions: &["common.Interactive.group"],
    run: item_group,
};

pub(in super::super) const ITEM_UNGROUP: CommandDef = CommandDef {
    name: "footprint_item.ungroup",
    effects: &[],
    title: "Ungroup footprint items",
    description: "Removes groups of a library footprint, as KiCad's Ungroup Items does: their members stay where they are, in no group. A child that is in a group stands for the outermost group that holds it, as a click on it selects that group; a child in no group is left alone.",
    args: &[ArgDef::new("ids", ArgKind::Ids, "The groups to remove, or children of them.").required()],
    kicad_actions: &["common.Interactive.ungroup"],
    run: item_ungroup,
};

pub(in super::super) const ITEM_MOVE: CommandDef = CommandDef {
    name: "footprint_item.move",
    effects: &[],
    title: "Move footprint items",
    description: "Moves children of a library footprint by an offset in nanometres; a group moves its members.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The children to move.").required(),
        ArgDef::new("dx", ArgKind::Integer, "The offset to the right, in nanometres.").default("0"),
        ArgDef::new("dy", ArgKind::Integer, "The offset down, in nanometres.").default("0"),
    ],
    kicad_actions: &["pcbnew.InteractiveMove.move"],
    run: item_move,
};

pub(in super::super) const ITEM_ROTATE: CommandDef = CommandDef {
    name: "footprint_item.rotate",
    effects: &[],
    title: "Rotate footprint items",
    description: "Rotates children of a library footprint about a point; a positive angle turns counterclockwise on \
                  screen. Without a center, one item turns about its position (a rectangle or a polygon about its \
                  center); several items or a group need a center.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The ids of the children of one footprint document to rotate.").required(),
        ArgDef::new("angle", ArgKind::Number, "The angle in degrees, counterclockwise on screen; negative turns clockwise.").default("90"),
        ArgDef::new("center", ArgKind::Point, "The center of the rotation, [x, y] in nanometres. Omit only for one item that is not a group or zone: it turns about its position (a rectangle or polygon about its center)."),
    ],
    kicad_actions: &["pcbnew.InteractiveEdit.rotateCcw", "pcbnew.InteractiveEdit.rotateCw"],
    run: item_rotate,
};

pub(in super::super) const ITEM_FLIP: CommandDef = CommandDef {
    name: "footprint_item.flip",
    effects: &[],
    title: "Flip footprint items",
    description: "Flips children of a library footprint to the other side: each layer becomes its pair, text is \
                  mirrored. Without a center, one item flips about its position; several items need a center.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The children to flip.").required(),
        ArgDef::new("direction", ArgKind::Text, "left_right mirrors x, top_bottom mirrors y.").default("\"left_right\"").values(DIRECTIONS),
        ArgDef::new("center", ArgKind::Point, "The point that stays, [x, y] in nanometres. Omit only for one item that is not a group or zone: it flips about its own position."),
    ],
    kicad_actions: &["pcbnew.InteractiveEdit.flip"],
    run: item_flip,
};

pub(in super::super) const ITEM_MIRROR: CommandDef = CommandDef {
    name: "footprint_item.mirror",
    effects: &[],
    title: "Mirror footprint items",
    description: "Mirrors children of a library footprint on their own layers: pads (with their custom primitives), \
                  shapes, texts, fields, text boxes and zones. Without a center, one item mirrors about its \
                  position; several items need a center.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The children to mirror.").required(),
        ArgDef::new("flip", ArgKind::Text, "left_right mirrors x, top_bottom mirrors y.").required().values(DIRECTIONS),
        ArgDef::new("center", ArgKind::Point, "A point on the mirror axis, [x, y] in nanometres. Omit only for one item that is not a group or zone: it mirrors about its own position."),
    ],
    kicad_actions: &["pcbnew.InteractiveEdit.mirrorHoriontally", "pcbnew.InteractiveEdit.mirrorVertically"],
    run: item_mirror,
};

pub(in super::super) const ITEM_DUPLICATE: CommandDef = CommandDef {
    name: "footprint_item.duplicate",
    effects: &[],
    title: "Duplicate footprint items",
    description: "Duplicates children of a library footprint with new uuids and moves the copies by an offset, as the \
                  footprint editor's duplicate does: fields are not copied; a group is copied with its members; a copy \
                  joins its original's group. With increment, each copied pad that can have a number takes the next \
                  free number after last_pad_number.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The children to duplicate.").required(),
        ArgDef::new("dx", ArgKind::Integer, "The offset of the copies to the right, in nanometres.").default("0"),
        ArgDef::new("dy", ArgKind::Integer, "The offset of the copies down, in nanometres.").default("0"),
        ArgDef::new("increment", ArgKind::Bool, "Number the copied pads, as Duplicate and Increment does.").default("false"),
        ArgDef::new("last_pad_number", ArgKind::Text, "The pad tool's last pad number.").default("\"1\""),
    ],
    kicad_actions: &["common.Interactive.duplicate", "pcbnew.InteractiveEdit.duplicateIncrementPads"],
    run: item_duplicate,
};

pub(super) enum ChildMut<'a> {
    Field(&'a mut Field),
    Pad(&'a mut Pad),
    Drawing(&'a mut Drawing),
    Zone(&'a mut Zone),
    Point(&'a mut Point),
    Group(&'a mut Group),
}

pub(super) fn child_mut(footprint: &mut Footprint, id: Kiid) -> Option<ChildMut<'_>> {
    if let Some(field) = footprint.fields.iter_mut().find(|field| field.text.uuid == id) {
        return Some(ChildMut::Field(field));
    }
    if let Some(pad) = footprint.pads.iter_mut().find(|pad| pad.uuid == id) {
        return Some(ChildMut::Pad(pad));
    }
    if let Some(drawing) = footprint.drawings.iter_mut().find(|drawing| drawing.uuid() == id) {
        return Some(ChildMut::Drawing(drawing));
    }
    if let Some(zone) = footprint.zones.iter_mut().find(|zone| zone.uuid == id) {
        return Some(ChildMut::Zone(zone));
    }
    if let Some(point) = footprint.points.iter_mut().find(|point| point.uuid == id) {
        return Some(ChildMut::Point(point));
    }
    footprint.groups.iter_mut().find(|group| group.uuid == id).map(ChildMut::Group)
}

pub(super) fn expand(footprint: &Footprint, ids: &[Kiid]) -> Result<Vec<Kiid>, CommandError> {
    let mut out: Vec<Kiid> = Vec::new();
    let mut pending: Vec<Kiid> = ids.iter().rev().copied().collect();
    while let Some(id) = pending.pop() {
        if out.contains(&id) {
            continue;
        }
        if !super::children(footprint).iter().any(|(child, _)| *child == id) {
            return Err(CommandError::UnknownItem(id));
        }
        out.push(id);
        if let Some(group) = footprint.groups.iter().find(|group| group.uuid == id) {
            pending.extend(group.members.iter().rev().copied());
        }
    }
    Ok(out)
}

pub(super) fn parse_children(text: &str) -> Result<Footprint, CommandError> {
    const TOKENS: &[&str] = &[
        "pad", "fp_line", "fp_rect", "fp_arc", "fp_circle", "fp_poly", "fp_curve", "fp_ellipse", "fp_ellipse_arc", "fp_text", "fp_text_box", "property", "zone", "group",
        "point", "dimension", "table", "barcode", "image",
    ];
    let wrapped = format!("(items\n{text}\n)");
    let tree = crate::sexpr::parse(&wrapped).map_err(|error| CommandError::Text(error.to_string()))?;
    let mut field_names: Vec<String> = Vec::new();
    for node in tree.args() {
        let Some(list) = node.as_list() else {
            return Err(CommandError::Text("the text holds an atom outside an item".to_string()));
        };
        if !TOKENS.contains(&list.name()) {
            return Err(CommandError::Text(format!("`{}` is not a footprint item", list.name())));
        }
        if list.name() == "property"
            && let Some(name) = list.args().first().and_then(|arg| arg.as_atom())
        {
            field_names.push(name.text().into_owned());
        }
    }
    let mut parsed = crate::pcb::parse_footprint(&format!("(footprint \"items\"\n(layer \"F.Cu\")\n{text}\n)"))
        .map_err(|error| CommandError::Text(error.to_string()))?;
    parsed.fields.retain(|field| field_names.iter().any(|name| *name == field.name()));
    Ok(parsed)
}

fn item_add(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = footprint_document(commit.design(), args.text("document"))?;
    let parsed = parse_children(args.text("text"))?;
    if super::children(&parsed).is_empty() {
        return Err(CommandError::bad_argument("text", "the text holds no item"));
    }
    modify_footprint(commit, doc, |footprint| {
        for field in parsed.fields {
            if !field.is_mandatory() && footprint.field_by_name(&field.name()).is_some() {
                return Err(CommandError::Refused(format!("The footprint already has a field '{}'.", field.name())));
            }
            match footprint.fields.iter_mut().find(|own| own.is_mandatory() && own.id == field.id) {
                Some(own) => *own = field,
                None => footprint.fields.push(field),
            }
        }
        let new_ids: Vec<Kiid> = parsed.groups.iter().flat_map(|group| group.members.iter().copied()).collect();
        footprint.pads.extend(parsed.pads);
        footprint.drawings.extend(parsed.drawings);
        footprint.zones.extend(parsed.zones);
        footprint.points.extend(parsed.points);
        let known: Vec<Kiid> = super::children(footprint).into_iter().map(|(id, _)| id).collect();
        for mut group in parsed.groups {
            group.members.retain(|member| new_ids.contains(member) && known.contains(member));
            footprint.groups.push(group);
        }
        Ok(())
    })
}

fn item_replace(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("id");
    let doc = children_document(commit.design(), &[id])?;
    let parsed = parse_children(args.text("text"))?;
    let new = super::children(&parsed);
    let [(new_id, new_child)] = new.as_slice() else {
        return Err(CommandError::argument("text", format!("the text holds {} items, not one", new.len())));
    };
    if *new_id != id {
        return Err(CommandError::argument("text", format!("the item's uuid is {new_id}, not {id}")));
    }
    let new_kind = super::child_kind(*new_child);
    let replacement = parsed.clone();
    modify_footprint(commit, doc, |footprint| {
        let old_kind = super::children(footprint).into_iter().find(|(child, _)| *child == id).map(|(_, child)| super::child_kind(child));
        if old_kind != Some(new_kind) {
            return Err(CommandError::argument("text", format!("the item is a {new_kind}, and {id} is a {}", old_kind.unwrap_or("nothing"))));
        }
        match child_mut(footprint, id).expect("the kind was found") {
            ChildMut::Field(field) => *field = replacement.fields[0].clone(),
            ChildMut::Pad(pad) => *pad = replacement.pads[0].clone(),
            ChildMut::Drawing(drawing) => *drawing = replacement.drawings[0].clone(),
            ChildMut::Zone(zone) => *zone = replacement.zones[0].clone(),
            ChildMut::Point(point) => *point = replacement.points[0].clone(),
            ChildMut::Group(group) => group.name.clone_from(&replacement.groups[0].name),
        }
        Ok(())
    })
}

fn remove_child(footprint: &mut Footprint, id: Kiid) {
    footprint.pads.retain(|pad| pad.uuid != id);
    footprint.drawings.retain(|drawing| drawing.uuid() != id);
    footprint.zones.retain(|zone| zone.uuid != id);
    footprint.points.retain(|point| point.uuid != id);
    footprint.groups.retain(|group| group.uuid != id);
    for group in &mut footprint.groups {
        group.members.retain(|member| *member != id);
    }
}

fn item_delete(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = children_document(commit.design(), args.ids("ids"))?;
    modify_footprint(commit, doc, |footprint| {
        for id in expand(footprint, args.ids("ids"))? {
            match child_mut(footprint, id) {
                Some(ChildMut::Field(field)) => field.text.base.visible = false,
                Some(_) => remove_child(footprint, id),
                None => {}
            }
        }
        Ok(())
    })
}

pub(super) fn move_child(child: ChildMut, delta: V2) {
    match child {
        ChildMut::Field(field) => pcb_item::offset(&mut field.text.base, delta),
        ChildMut::Pad(pad) => pad.pos += delta,
        ChildMut::Drawing(drawing) => pcb_item::move_drawing(drawing, delta),
        ChildMut::Zone(zone) => pcb_item::move_zone(zone, delta),
        ChildMut::Point(point) => point.pos += delta,
        ChildMut::Group(_) => {}
    }
}

pub(in crate::core) fn place_child(commit: &mut Commit, doc: DocId, id: Kiid, across: bool, to: i32) -> Result<(), CommandError> {
    modify_footprint(commit, doc, |footprint| {
        let child = child_mut(footprint, id).ok_or(CommandError::UnknownItem(id))?;
        let at = match &child {
            ChildMut::Field(field) => Some(field.text.base.pos),
            ChildMut::Pad(pad) => Some(pad.pos),
            ChildMut::Point(point) => Some(point.pos),
            ChildMut::Drawing(drawing) => pcb_item::position(BoardItem::Drawing((*drawing).clone()).as_ref()),
            ChildMut::Zone(_) | ChildMut::Group(_) => None,
        };
        let at = at.ok_or_else(|| CommandError::Refused(format!("{id} has no position of its own; move it with footprint_item.move and dx, dy")))?;
        move_child(child, if across { V2::new(to - at.x, 0) } else { V2::new(0, to - at.y) });
        Ok(())
    })
}

fn item_group(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = children_document(commit.design(), args.ids("ids"))?;
    modify_footprint(commit, doc, |footprint| {
        let mut members: Vec<Kiid> = Vec::new();
        for &id in args.ids("ids") {
            if !super::children(footprint).iter().any(|(child, _)| *child == id) {
                return Err(CommandError::UnknownItem(id));
            }
            if !members.contains(&id) {
                members.push(id);
            }
        }
        if members.len() < 2 {
            return Err(CommandError::bad_argument("ids", "a group needs two items that can be grouped"));
        }
        for group in &mut footprint.groups {
            group.members.retain(|member| !members.contains(member));
        }
        footprint.groups.push(Group { name: String::new(), uuid: Kiid::random(), locked: false, lib_id: None, members });
        Ok(())
    })
}

fn item_ungroup(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = children_document(commit.design(), args.ids("ids"))?;
    modify_footprint(commit, doc, |footprint| {
        for &id in args.ids("ids") {
            let mut outermost = None;
            let mut current = id;
            if footprint.groups.iter().any(|group| group.uuid == id) {
                outermost = Some(id);
            }
            while let Some(parent) = footprint.groups.iter().find(|group| group.members.contains(&current)) {
                outermost = Some(parent.uuid);
                current = parent.uuid;
            }
            if let Some(group) = outermost {
                remove_child(footprint, group);
            }
        }
        Ok(())
    })
}

fn item_move(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = children_document(commit.design(), args.ids("ids"))?;
    let delta = commit.design().offset(doc, args.int("dx"), args.int("dy"))?;
    modify_footprint(commit, doc, |footprint| {
        for id in expand(footprint, args.ids("ids"))? {
            if let Some(child) = child_mut(footprint, id) {
                move_child(child, delta);
            }
        }
        Ok(())
    })
}

fn as_board_item(child: ChildMut, run: impl FnOnce(&mut BoardItem)) {
    match child {
        ChildMut::Drawing(drawing) => {
            let mut item = BoardItem::Drawing(drawing.clone());
            run(&mut item);
            let BoardItem::Drawing(changed) = item else { unreachable!() };
            *drawing = changed;
        }
        ChildMut::Zone(zone) => {
            let mut item = BoardItem::Zone(zone.clone());
            run(&mut item);
            let BoardItem::Zone(changed) = item else { unreachable!() };
            *zone = changed;
        }
        ChildMut::Point(point) => {
            let mut item = BoardItem::Point(point.clone());
            run(&mut item);
            let BoardItem::Point(changed) = item else { unreachable!() };
            *point = changed;
        }
        ChildMut::Field(_) | ChildMut::Pad(_) | ChildMut::Group(_) => unreachable!("handled by the caller"),
    }
}

fn centre(footprint: &Footprint, args: &Args, at_center: bool) -> Result<V2, CommandError> {
    if let Some([x, y]) = args.opt_point("center") {
        let coordinate = |value: i64| i32::try_from(value).map_err(|_| CommandError::bad_argument("center", "the point is out of range"));
        return Ok(V2::new(coordinate(x)?, coordinate(y)?));
    }
    let needs = || CommandError::bad_argument("center", "several items or a group need a center");
    let [id] = args.ids("ids") else { return Err(needs()) };
    let child = super::children(footprint).into_iter().find(|(child, _)| child == id).map(|(_, child)| child);
    match child {
        Some(super::Child::Field(field)) => Ok(field.text.base.pos),
        Some(super::Child::Pad(pad)) => Ok(pad.pos),
        Some(super::Child::Drawing(drawing)) => {
            let shape = match drawing {
                Drawing::Shape(shape) if matches!(shape.base.shape, ShapeType::Rectangle | ShapeType::Poly) => Some(&shape.base),
                Drawing::TextBox(text_box) => Some(&text_box.shape),
                _ => None,
            };
            match shape {
                Some(shape) if at_center => Ok(shape.shape_center(Board::default().design.max_error)),
                _ => pcb_item::position(BoardRef::Drawing(drawing)).ok_or_else(needs),
            }
        }
        Some(super::Child::Point(point)) => Ok(point.pos),
        Some(super::Child::Zone(_) | super::Child::Group(_)) | None => Err(needs()),
    }
}

fn refuse(footprint: &Footprint, ids: &[Kiid], angle: Option<EdaAngle>) -> Result<(), CommandError> {
    for drawing in footprint.drawings.iter().filter(|drawing| ids.contains(&drawing.uuid())) {
        if let Some(reason) = pcb_transform::refusal(&BoardItem::Drawing(drawing.clone()), angle) {
            return Err(CommandError::Refused(format!("{}: {reason}", drawing.uuid())));
        }
    }
    Ok(())
}

fn item_rotate(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = children_document(commit.design(), args.ids("ids"))?;
    let angle = EdaAngle(args.number("angle"));
    let max_error = crate::pcb::board::Board::default().design.max_error;
    modify_footprint(commit, doc, |footprint| {
        let ids = expand(footprint, args.ids("ids"))?;
        refuse(footprint, &ids, Some(angle))?;
        let centre = centre(footprint, args, true)?;
        for &id in &ids {
            let named = args.ids("ids").contains(&id);
            match child_mut(footprint, id) {
                Some(ChildMut::Field(field)) => pcb_transform::rotate_text(&mut field.text, centre, angle),
                Some(ChildMut::Pad(pad)) => pad.rotate(centre, angle),
                Some(ChildMut::Group(_)) | None => {}
                Some(child) => as_board_item(child, |item| {
                    pcb_transform::rotate_item(item, centre, angle, max_error);
                    if named {
                        pcb_transform::normalize_item(item);
                    }
                }),
            }
        }
        Ok(())
    })
}

fn item_flip(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = children_document(commit.design(), args.ids("ids"))?;
    let direction = pcb_edit::direction(args, "direction");
    let settings = commit.design().footprint_editor.settings.clone();
    let original = commit.design().library_footprint(doc).on_disk.as_ref().map(|(_, saved)| saved.clone());
    modify_footprint(commit, doc, |footprint| {
        let context = FlipContext::new(&holder_board(footprint, original.as_ref(), &settings));
        let ids = expand(footprint, args.ids("ids"))?;
        refuse(footprint, &ids, None)?;
        let centre = centre(footprint, args, false)?;
        for &id in &ids {
            let named = args.ids("ids").contains(&id);
            match child_mut(footprint, id) {
                Some(ChildMut::Field(field)) => pcb_transform::flip_text(&mut field.text, centre, direction, &context),
                Some(ChildMut::Pad(pad)) => pcb_transform::flip_pad(pad, centre, direction, &context),
                Some(ChildMut::Group(_)) | None => {}
                Some(child) => as_board_item(child, |item| {
                    pcb_transform::flip_item(item, centre, direction, &context);
                    if named {
                        pcb_transform::normalize_item(item);
                    }
                }),
            }
        }
        Ok(())
    })
}

fn mirror_pad(pad: &mut Pad, centre: V2, direction: FlipDirection) {
    let mirror = |point: &mut V2, about: V2| match direction {
        FlipDirection::LeftRight => point.x = 2 * about.x - point.x,
        FlipDirection::TopBottom => point.y = 2 * about.y - point.y,
    };
    if pad.shape(crate::pcb::layer::F_CU) == PadShape::Custom {
        for layer in pad.padstack.unique_layers() {
            for primitive in &mut pad.padstack.copper_layer_mut(layer).custom_shapes {
                pcb_transform::flip_eda_shape(&mut primitive.shape.base, V2::default(), direction);
            }
        }
    }
    mirror(&mut pad.pos, centre);
    let shape = &mut pad.padstack.copper_layer_mut(crate::pcb::layer::F_CU).shape;
    mirror(&mut shape.offset, V2::default());
    mirror(&mut shape.trapezoid_delta_size, V2::default());
    let orientation = pad.padstack.orientation;
    pad.set_orientation(-orientation);
}

fn item_mirror(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = children_document(commit.design(), args.ids("ids"))?;
    let direction = pcb_edit::direction(args, "flip");
    let settings = commit.design().footprint_editor.settings.clone();
    modify_footprint(commit, doc, |footprint| {
        let context = FlipContext::new(&holder_board(footprint, None, &settings));
        let ids = expand(footprint, args.ids("ids"))?;
        refuse(footprint, &ids, None)?;
        let centre = centre(footprint, args, false)?;
        for &id in &ids {
            match child_mut(footprint, id) {
                Some(ChildMut::Field(field)) => pcb_transform::mirror_text(&mut field.text, centre, direction),
                Some(ChildMut::Pad(pad)) => mirror_pad(pad, centre, direction),
                Some(ChildMut::Group(_)) | None => {}
                Some(child) => as_board_item(child, |item| pcb_transform::mirror_item(item, centre, direction, &context)),
            }
        }
        Ok(())
    })
}

fn duplicate_child(footprint: &mut Footprint, id: Kiid, delta: V2) -> Option<Kiid> {
    let copy_id = Kiid::random();
    let child = super::children(footprint).into_iter().find(|(child, _)| *child == id).map(|(_, child)| child)?;
    match child {
        super::Child::Field(_) => return None,
        super::Child::Pad(pad) => {
            let mut pad = pad.clone();
            pad.uuid = copy_id;
            pad.pos += delta;
            footprint.pads.push(pad);
        }
        super::Child::Drawing(drawing) => {
            let mut drawing = drawing.clone();
            set_drawing_uuid(&mut drawing, copy_id);
            pcb_item::move_drawing(&mut drawing, delta);
            footprint.drawings.push(drawing);
        }
        super::Child::Zone(zone) => {
            let mut zone = zone.clone();
            zone.uuid = copy_id;
            pcb_item::move_zone(&mut zone, delta);
            footprint.zones.push(zone);
        }
        super::Child::Point(point) => {
            let mut point = point.clone();
            point.uuid = copy_id;
            point.pos += delta;
            footprint.points.push(point);
        }
        super::Child::Group(group) => {
            let group = group.clone();
            let members: Vec<Kiid> = group.members.iter().filter_map(|&member| duplicate_child(footprint, member, delta)).collect();
            footprint.groups.push(Group { uuid: copy_id, members, ..group });
        }
    }
    Some(copy_id)
}

fn set_drawing_uuid(drawing: &mut Drawing, uuid: Kiid) {
    *pcb_edit::drawing_uuid(drawing) = uuid;
    if let Drawing::Table(table) = drawing {
        table.cells.iter_mut().for_each(|cell| cell.textbox.uuid = Kiid::random());
    }
}

fn item_duplicate(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doc = children_document(commit.design(), args.ids("ids"))?;
    let delta = commit.design().offset(doc, args.int("dx"), args.int("dy"))?;
    let (increment, mut last) = (args.bool("increment"), args.text("last_pad_number").to_string());
    modify_footprint(commit, doc, |footprint| {
        let named = args.ids("ids");
        for &id in named {
            if !super::children(footprint).iter().any(|(child, _)| *child == id) {
                return Err(CommandError::UnknownItem(id));
            }
            let in_named_group = footprint.groups.iter().any(|group| named.contains(&group.uuid) && group.members.contains(&id));
            if in_named_group {
                continue;
            }
            let Some(copy) = duplicate_child(footprint, id, delta) else { continue };
            if increment && let Some(pad) = footprint.pads.iter().position(|pad| pad.uuid == copy) {
                if footprint.pads[pad].can_have_number() {
                    last = next_pad_number(footprint, &last);
                    footprint.pads[pad].number = last.clone();
                }
            }
            if let Some(group) = footprint.groups.iter_mut().find(|group| group.members.contains(&id)) {
                group.members.push(copy);
            }
        }
        Ok(())
    })
}
