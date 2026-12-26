// Port of KiCad 10.0.8 pcbnew/tools/edit_tool.cpp (Remove, DeleteItems) as a command.

use std::collections::BTreeSet;

use crate::geom::V2;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::kiid::Kiid;
use crate::pcb::footprint::Footprint;
use crate::pcb::item::Drawing;
use crate::pcb::polyline::LineChain;
use crate::pcb::zone::Zone;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::pcb_edit::modify_zone;
use super::design::{Design, DocId, Item};
use super::pcb_align::{Children, hierarchy, refuse_locked};
use super::pcb_item::{BoardItem, BoardRef};
use super::pcb_table_paste::table_of_cell;
use super::CommandError;

pub(super) const DELETE: CommandDef = CommandDef {
    name: "board_item.delete",
    effects: &[],
    title: "Delete board items",
    description: "Deletes board items as KiCad's Delete in the board editor does. An item inside a group that is not \
                  named stands for its top group, and a footprint's own item goes with a named footprint. A locked \
                  item, or a group that holds one, makes KiCad delete nothing, so the command is refused; so is a pad, \
                  which KiCad promotes to its footprint without deleting. A footprint field is hidden, not deleted; a \
                  table cell is emptied; a group, or a tuning pattern among other items, goes with all its members. \
                  When only tuning patterns are named, each pattern goes and the router puts its tuned lines back to \
                  their base lines, as KiCad's genRemove does. With one zone and a cursor inside one of its cutouts, \
                  the cutout is filled in and the zone unfilled instead. Delete Full Track is board.expand_connection \
                  followed by this command.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The board items to delete, by id.").required(),
        ArgDef::new("cursor", ArgKind::Point, "A point [x, y] in nanometres, used only when ids is one zone: inside one of its cutouts it fills that cutout and unfills the zone instead of deleting. Omit to delete the items."),
    ],
    kicad_actions: &["common.Interactive.delete", "pcbnew.InteractiveEdit.deleteFull", "pcbnew.Generator.genRemove"],
    run: delete,
};

enum Deletion {
    HideField(Kiid),
    RemoveChild(Kiid),
    ClearCell(Kiid),
    Remove,
}

fn footprint_of(design: &Design, id: Kiid) -> Option<&Footprint> {
    let mut footprints = design.holders_of(id).filter_map(|item| match item {
        BoardRef::Footprint(footprint) => Some(footprint),
        _ => None,
    });
    footprints.find(|footprint| {
        footprint.uuid != id
            && (footprint.fields.iter().any(|field| field.text.uuid == id)
                || footprint.pads.iter().any(|pad| pad.uuid == id)
                || footprint.drawings.iter().any(|drawing| drawing.uuid() == id)
                || footprint.zones.iter().any(|zone| zone.uuid == id)
                || footprint.points.iter().any(|point| point.uuid == id)
                || footprint.groups.iter().any(|group| group.uuid == id))
    })
}

pub(super) fn child_and_members(footprint: &Footprint, id: Kiid) -> BTreeSet<Kiid> {
    let mut gone = BTreeSet::from([id]);
    let mut pending = vec![id];
    while let Some(next) = pending.pop() {
        if let Some(group) = footprint.groups.iter().find(|group| group.uuid == next) {
            for &member in &group.members {
                if gone.insert(member) {
                    pending.push(member);
                }
            }
        }
    }
    gone
}

pub(super) fn remove_children(footprint: &mut Footprint, gone: &BTreeSet<Kiid>) {
    footprint.drawings.retain(|drawing| !gone.contains(&drawing.uuid()));
    footprint.zones.retain(|zone| !gone.contains(&zone.uuid));
    footprint.points.retain(|point| !gone.contains(&point.uuid));
    footprint.groups.retain(|group| !gone.contains(&group.uuid));
    footprint.fields.retain(|field| !gone.contains(&field.text.uuid));
    footprint.pads.retain(|pad| !gone.contains(&pad.uuid));
    for group in &mut footprint.groups {
        group.members.retain(|member| !gone.contains(member));
    }
}

pub(super) fn modify_footprint(commit: &mut Commit, footprint: Kiid, change: impl FnOnce(&mut Footprint)) -> Result<(), CommandError> {
    commit.modify(DocId::Board, footprint, |item| match item {
        Item::Board(BoardItem::Footprint(footprint)) => change(footprint),
        _ => unreachable!("a footprint id names a footprint"),
    })
}

fn hit_cutout(zone: &Zone, point: V2) -> Option<usize> {
    (1..zone.outline.len()).find(|&hole| ShapeLineChain::from_points(&zone.outline[hole].points, true).point_inside(point, 0, false))
}

fn remove_cutout(zone: &mut Zone, hole: usize) {
    let chain = |line: &LineChain| ShapeLineChain::from_points(&line.points, true);
    let mut poly = ShapePolySet::new();
    poly.add_polygon(&zone.outline.iter().map(chain).collect::<Vec<_>>());
    poly.boolean_add(&ShapePolySet::from_outline(&chain(&zone.outline[hole])));
    zone.outline = poly
        .cpolygons()
        .iter()
        .flatten()
        .map(|contour| {
            let points = contour.cpoints().to_vec();
            let mut line = LineChain { shapes: crate::geom::point_shapes::PointShapes::plain(points.len()), points, ..LineChain::default() };
            line.set_closed(true);
            line
        })
        .collect();
    zone.un_fill();
}

fn delete(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let selection = hierarchy(commit.design(), args.ids("ids"), Children::Keep)?;
    refuse_locked(commit, &selection)?;
    let design = commit.design();
    if let Some(&pad) = selection.iter().find(|&&id| footprint_of(design, id).is_some_and(|footprint| footprint.pads.iter().any(|pad| pad.uuid == id))) {
        return Err(CommandError::Refused(format!("{pad} is a pad. A pad is not deleted by itself: delete its footprint, or open the footprint editor.")));
    }
    let only_generators = selection.iter().all(|&id| matches!(design.top_item(id), Some(BoardRef::Generator(_))));
    if only_generators {
        return super::pcb_generators::remove_generators(commit, &selection);
    }
    let single_zone = match (selection.as_slice(), args.opt_point("cursor")) {
        ([id], Some([x, y])) => match design.top_item(*id) {
            Some(BoardRef::Zone(zone)) => {
                let point = V2::new(i32::try_from(x).unwrap_or(i32::MAX), i32::try_from(y).unwrap_or(i32::MAX));
                hit_cutout(zone, point).map(|hole| (*id, hole))
            }
            _ => None,
        },
        _ => None,
    };
    if let Some((zone, hole)) = single_zone {
        return modify_zone(commit, zone, |zone| {
            remove_cutout(zone, hole);
        });
    }
    let plan: Vec<(Kiid, Deletion)> = selection
        .iter()
        .map(|&id| {
            let deletion = match footprint_of(design, id) {
                Some(footprint) if footprint.fields.iter().any(|field| field.text.uuid == id) => Deletion::HideField(footprint.uuid),
                Some(footprint) => Deletion::RemoveChild(footprint.uuid),
                None => match table_of_cell(&design.pcb().drawings, id) {
                    Some(table) => Deletion::ClearCell(table.uuid),
                    None => Deletion::Remove,
                },
            };
            (id, deletion)
        })
        .collect();
    for (id, deletion) in plan {
        match deletion {
            Deletion::HideField(footprint) => modify_footprint(commit, footprint, |footprint| {
                for field in footprint.fields.iter_mut().filter(|field| field.text.uuid == id) {
                    field.text.base.visible = false;
                }
            })?,
            Deletion::RemoveChild(footprint) => modify_footprint(commit, footprint, |footprint| {
                let gone = child_and_members(footprint, id);
                remove_children(footprint, &gone);
            })?,
            Deletion::ClearCell(table) => commit.modify(DocId::Board, table, |item| {
                if let Item::Board(BoardItem::Drawing(Drawing::Table(table))) = item {
                    for cell in table.cells.iter_mut().filter(|cell| cell.textbox.uuid == id) {
                        cell.textbox.text.text.clear();
                        cell.textbox.text.render_cache = None;
                    }
                }
            })?,
            Deletion::Remove => {
                for (doc, member) in commit.expand_groups(&[id])? {
                    if commit.design().locate(doc, member).is_some() {
                        commit.remove(doc, member)?;
                    }
                }
            }
        }
    }
    Ok(())
}
