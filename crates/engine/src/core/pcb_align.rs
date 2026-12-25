// Port of KiCad 10.0.8 pcbnew/tools/align_distribute_tool.cpp (getBoundingBox, GetSelections, selectTarget, the
// Align functions, DistributeItems, doDistributeGaps, doDistributeCenters), with the hierarchy and lock filters of
// pcbnew/tools/pcb_selection_tool.cpp (FilterCollectorForHierarchy, FilterCollectorForLockedItems,
// HasLockedDescendant) and getNestedGroup of pcbnew/pcb_group.cpp.

use std::collections::HashMap;

use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::distribute::{get_deltas_for_distribute_by_gaps, get_deltas_for_distribute_by_points};
use crate::kiid::Kiid;
use crate::pcb::footprint::Footprint;
use crate::pcb::item_bbox::{footprint_bbox, pad_bbox};

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, DocId};
use super::pcb_draw::checked_point;
use super::pcb_item::{self, BoardRef};
use super::pcb_property::is_locked;
use super::pcb_select::item_bbox;
use super::pcb_table_paste::table_of_cell;
use super::CommandError;

const EDGES: &[&str] = &["left", "right", "top", "bottom", "center_x", "center_y"];

pub(super) const ALIGN: CommandDef = CommandDef {
    name: "board_item.align",
    effects: &[],
    title: "Align items",
    description: "Moves board items so that an edge or the centre of their boxes lines up, as KiCad's Align does in a \
                  view that is not mirrored. A pad stands for its footprint, with the pad's box, unless the session allows free pads: then the pad moves alone; a footprint's box \
                  leaves out its texts. The line is that of a locked item when there is one, else that of the item \
                  whose box holds the `cursor` point, else the leftmost left, the rightmost right, the highest top, the \
                  lowest bottom or the smallest centre. Locked items stay.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The top-level board items and pads to align.").required(),
        ArgDef::new(
            "edge",
            ArgKind::Text,
            "What lines up: left, right, top, bottom, center_x (the centres, on one vertical line) or center_y (the \
             centres, on one horizontal line).",
        )
        .required()
        .values(EDGES),
        ArgDef::new("cursor", ArgKind::Point, "A point [x, y] in nanometres that picks the reference item: the first item whose bounding rectangle contains it sets the line (among locked items when any is locked). Omit, or give a point outside all of them, to use the outermost item in the edge direction (center_x, center_y: the smallest centre)."),
    ],
    kicad_actions: &[
        "pcbnew.AlignAndDistribute.alignLeft",
        "pcbnew.AlignAndDistribute.alignRight",
        "pcbnew.AlignAndDistribute.alignTop",
        "pcbnew.AlignAndDistribute.alignBottom",
        "pcbnew.AlignAndDistribute.alignCenterX",
        "pcbnew.AlignAndDistribute.alignCenterY",
    ],
    run: align,
};

pub(super) const DISTRIBUTE: CommandDef = CommandDef {
    name: "board_item.distribute",
    effects: &[],
    title: "Distribute items",
    description: "Spreads board items along an axis between the first and the last, as KiCad's Distribute does: with \
                  equal gaps between their boxes, or with equally spaced centres. The end items stay. An item in a \
                  group stands for its top group, and a footprint's own item is left out when its footprint is named. \
                  A locked item, or a group that holds one, makes KiCad do nothing, and the command is refused; so \
                  are fewer than three items. With free pads allowed, a pad stays a pad and moves alone.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The top-level board items to distribute.").required(),
        ArgDef::new("axis", ArgKind::Text, "horizontal or vertical.").required().values(&["horizontal", "vertical"]),
        ArgDef::new("spacing", ArgKind::Text, "gaps: equal gaps between the boxes; centers: equally spaced centres.")
            .required()
            .values(&["gaps", "centers"]),
    ],
    kicad_actions: &[
        "pcbnew.AlignAndDistribute.distributeHorizontallyCenters",
        "pcbnew.AlignAndDistribute.distributeHorizontallyGaps",
        "pcbnew.AlignAndDistribute.distributeVerticallyCenters",
        "pcbnew.AlignAndDistribute.distributeVerticallyGaps",
    ],
    run: distribute,
};

struct Entry {
    id: Kiid,
    bbox: Box2I,
}

pub(super) fn top_items(design: &Design) -> HashMap<Kiid, BoardRef<'_>> {
    design.board_items().map(|(_, item)| (item.uuid(), item)).collect()
}

fn bounding_box<'a>(design: &'a Design, items: &HashMap<Kiid, BoardRef<'a>>, item: BoardRef<'a>) -> Result<Box2I, CommandError> {
    let board = design.pcb();
    let bbox = match item {
        BoardRef::Footprint(footprint) => footprint_bbox(board, footprint, false),
        _ => item_bbox(board, &|id| items.get(&id).copied(), item),
    };
    bbox.ok_or_else(|| CommandError::Refused(format!("the box of {} {} is not ported", item.kind(), item.uuid())))
}

pub(super) fn parent_footprint(design: &Design, id: Kiid) -> Option<&Footprint> {
    design.pcb().footprints.iter().find(|footprint| footprint.uuid != id && pcb_item::ids(BoardRef::Footprint(footprint)).contains(&id)).map(|footprint| &**footprint)
}

fn is_table_cell(design: &Design, id: Kiid) -> bool {
    table_of_cell(&design.pcb().drawings, id).is_some()
}

fn child_refused(id: Kiid, footprint: &Footprint) -> CommandError {
    CommandError::Refused(format!("{id} is an item of footprint {}; moving it inside its footprint is not ported", footprint.uuid))
}

fn selections(design: &Design, ids: &[Kiid], free_pads: bool) -> Result<(Vec<Entry>, Vec<Entry>), CommandError> {
    let items = top_items(design);
    let (mut free, mut locked) = (Vec::new(), Vec::new());
    for &id in ids {
        let (entry, held) = if let Some(&item) = items.get(&id) {
            (Entry { id, bbox: bounding_box(design, &items, item)? }, is_locked(design, id)?)
        } else if let Some(footprint) = parent_footprint(design, id) {
            let Some(pad) = footprint.pads.iter().find(|pad| pad.uuid == id) else {
                return Err(child_refused(id, footprint));
            };
            let bbox = pad_bbox(pad, design.pcb().design.max_error);
            (Entry { id: if free_pads { id } else { footprint.uuid }, bbox }, is_locked(design, footprint.uuid)?)
        } else if is_table_cell(design, id) {
            continue;
        } else {
            return Err(CommandError::UnknownItem(id));
        };
        let list = if held { &mut locked } else { &mut free };
        if !list.iter().any(|listed: &Entry| listed.id == entry.id) {
            list.push(entry);
        }
    }
    Ok((free, locked))
}

fn move_item(commit: &mut Commit, id: Kiid, delta: V2) -> Result<(), CommandError> {
    if let Some(owner) = pcb_item::pad_owner(commit.design(), id) {
        commit.check_pad_move(owner, id, delta)?;
        return commit.modify(DocId::Board, owner, |item| {
            if let super::design::Item::Board(pcb_item::BoardItem::Footprint(footprint)) = item {
                pcb_item::move_pad(footprint, id, delta);
            }
        });
    }
    for (doc, id) in commit.expand_groups(&[id])? {
        commit.translate(doc, id, delta)?;
    }
    Ok(())
}

fn align(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let edge = args.text("edge");
    let cursor = args.opt_point("cursor").map(|at| checked_point("cursor", at)).transpose()?;
    let value = |bbox: &Box2I| match edge {
        "left" => bbox.left(),
        "right" => bbox.right(),
        "top" => bbox.top(),
        "bottom" => bbox.bottom(),
        "center_x" => bbox.centre().x,
        _ => bbox.centre().y,
    };
    let (mut items, mut locked) = selections(commit.design(), args.ids("ids"), commit.free_pads())?;
    let greatest_first = matches!(edge, "right" | "bottom");
    for list in [&mut items, &mut locked] {
        list.sort_by(|a, b| if greatest_first { value(&b.bbox).cmp(&value(&a.bbox)) } else { value(&a.bbox).cmp(&value(&b.bbox)) });
    }
    if items.is_empty() {
        return Err(CommandError::Refused("Every selected item is locked. Unlock an item to align it.".to_string()));
    }
    let under_cursor = |list: &[Entry]| cursor.and_then(|at| list.iter().position(|entry| entry.bbox.contains(at)));
    let target = match locked.is_empty() {
        true => value(&items[under_cursor(&items).unwrap_or(0)].bbox),
        false => value(&locked[under_cursor(&locked).unwrap_or(0)].bbox),
    };
    let horizontal = matches!(edge, "left" | "right" | "center_x");
    for entry in &items {
        let difference = i32::try_from(i64::from(target) - i64::from(value(&entry.bbox)))
            .map_err(|_| CommandError::argument("edge", "the move is too large".to_string()))?;
        move_item(commit, entry.id, if horizontal { V2::new(difference, 0) } else { V2::new(0, difference) })?;
    }
    Ok(())
}

fn top_level_group(design: &Design, id: Kiid) -> Option<Kiid> {
    let mut group = design.parent_group(DocId::Board, id)?;
    while let Some(parent) = design.parent_group(DocId::Board, group) {
        group = parent;
    }
    Some(group)
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Children {
    Refuse,
    PromotePads,
    Keep,
}

pub(super) fn hierarchy(design: &Design, ids: &[Kiid], children: Children) -> Result<Vec<Kiid>, CommandError> {
    let (mut kept, mut groups, mut footprints) = (Vec::new(), Vec::new(), Vec::new());
    for &id in ids {
        let footprint = parent_footprint(design, id);
        if let Some(top) = top_level_group(design, footprint.map_or(id, |footprint| footprint.uuid))
            && top != id
        {
            groups.push(top);
            continue;
        }
        match footprint {
            Some(footprint) if ids.contains(&footprint.uuid) => {}
            Some(_) if children == Children::Keep => kept.push(id),
            Some(footprint) if children == Children::PromotePads && footprint.pads.iter().any(|pad| pad.uuid == id) => {
                footprints.push(footprint.uuid)
            }
            Some(footprint) => return Err(child_refused(id, footprint)),
            None => kept.push(id),
        }
    }
    let mut selection = Vec::new();
    for id in kept.into_iter().chain(groups).chain(footprints) {
        if !selection.contains(&id) {
            selection.push(id);
        }
    }
    Ok(selection)
}

pub(super) fn refuse_locked(commit: &Commit, ids: &[Kiid]) -> Result<(), CommandError> {
    for &id in ids {
        let members = match parent_footprint(commit.design(), id) {
            Some(_) => vec![id],
            None => commit.expand_groups(&[id])?.into_iter().map(|(_, member)| member).collect(),
        };
        for member in members {
            if is_locked(commit.design(), member)? {
                return Err(CommandError::Refused(format!("{id} is locked or holds a locked item, so nothing changes. Unlock it first.")));
            }
        }
    }
    Ok(())
}

fn distribute(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let children = if commit.free_pads() { Children::Keep } else { Children::Refuse };
    let ids = hierarchy(commit.design(), args.ids("ids"), children)?;
    refuse_locked(commit, &ids)?;
    if ids.len() < 3 {
        return Err(CommandError::argument("ids", "distributing needs three items".to_string()));
    }
    let horizontal = args.text("axis") == "horizontal";
    let moves: Vec<(Kiid, i32)> = {
        let design = commit.design();
        let items = top_items(design);
        let mut entries = Vec::new();
        for id in ids {
            let bbox = match items.get(&id).copied() {
                Some(item) => bounding_box(design, &items, item)?,
                None => {
                    let pad = parent_footprint(design, id).and_then(|footprint| footprint.pads.iter().find(|pad| pad.uuid == id));
                    pad_bbox(pad.ok_or(CommandError::UnknownItem(id))?, design.pcb().design.max_error)
                }
            };
            entries.push(Entry { id, bbox });
        }
        let deltas = if args.text("spacing") == "gaps" {
            entries.sort_by_key(|entry| if horizontal { entry.bbox.left() } else { entry.bbox.top() });
            let spans: Vec<(i32, i32)> = entries
                .iter()
                .map(|entry| if horizontal { (entry.bbox.left(), entry.bbox.right()) } else { (entry.bbox.top(), entry.bbox.bottom()) })
                .collect();
            get_deltas_for_distribute_by_gaps(&spans)
        } else {
            let centre = |entry: &Entry| if horizontal { entry.bbox.centre().x } else { entry.bbox.centre().y };
            entries.sort_by_key(centre);
            get_deltas_for_distribute_by_points(&entries.iter().map(centre).collect::<Vec<_>>())
        };
        entries.iter().map(|entry| entry.id).zip(deltas).collect()
    };
    for &(id, delta) in &moves[1..moves.len() - 1] {
        if delta != 0 {
            move_item(commit, id, if horizontal { V2::new(delta, 0) } else { V2::new(0, delta) })?;
        }
    }
    Ok(())
}
