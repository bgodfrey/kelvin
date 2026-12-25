// Port of KiCad 10.0.8 pcbnew/tools/edit_tool_move_fct.cpp (EDIT_TOOL::Swap), with GetPosition and SetPosition of
// each board item kind (pcbnew/pcb_track.h, pcbnew/pcb_track.cpp, pcbnew/pcb_dimension.h, pcbnew/zone.h,
// pcbnew/pcb_group.cpp) and FilterCollectorForFreePads of pcbnew/tools/pcb_selection_tool.cpp.

use std::collections::HashMap;

use crate::geom::V2;
use crate::geom::shape::FlipDirection;
use crate::geom::trigo::calc_arc_center;
use crate::kiid::Kiid;
use crate::pcb::item::Drawing;
use crate::pcb::layer::B_CU;
use crate::pcb::track::BoardTrack;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, DocId, Item};
use super::pcb_align::{Children, hierarchy, refuse_locked, top_items};
use super::pcb_item::{self, BoardItem, BoardRef};
use super::pcb_property::{get_property, set_property};
use super::pcb_select::group_bbox;
use super::pcb_transform::{FlipContext, flip_item, set_footprint_orientation};
use super::CommandError;

pub(super) const SWAP: CommandDef = CommandDef {
    name: "board_item.swap",
    effects: &[],
    title: "Swap items",
    description: "Swaps the positions of board items pair by pair along the list, as KiCad's Swap does: the first with \
                  the second, then the second with the third. Two footprints also swap their orientations, and when \
                  they are on different sides each flips to the other side; two other items of one kind but groups \
                  also swap their layers. A pad stands for its footprint and an item in a group for its top group; \
                  straight tracks are left out. An arc track takes the other's centre as its start, a dimension as \
                  its start, and a zone stays, as their SetPosition does. A locked item makes KiCad swap nothing, \
                  and the command is refused; so are fewer than two items.",
    args: &[ArgDef::new("ids", ArgKind::Ids, "The board items in their selection order.").required()],
    kicad_actions: &["pcbnew.InteractiveEdit.swap"],
    run: swap,
};

pub(super) fn position(design: &Design, id: Kiid) -> Result<V2, CommandError> {
    position_in(design, id, &top_items(design))
}

pub(super) fn position_in(design: &Design, id: Kiid, items: &HashMap<Kiid, BoardRef<'_>>) -> Result<V2, CommandError> {
    let item = items.get(&id).copied().ok_or(CommandError::UnknownItem(id))?;
    let position = match item {
        BoardRef::Track(BoardTrack::Track(track)) => Some(track.mid.map_or(track.start, |mid| calc_arc_center(track.start, mid, track.end))),
        BoardRef::Group(group) => group_bbox(design.pcb(), &|id| items.get(&id).copied(), &group.members).map(|bbox| bbox.centre()),
        BoardRef::Generator(_) => None,
        _ => pcb_item::position(item),
    };
    position.ok_or_else(|| CommandError::Refused(format!("the position of {} {id} is not ported", item.kind())))
}

fn place(item: &mut BoardItem, pos: V2, delta: V2) {
    match item {
        BoardItem::Track(BoardTrack::Track(track)) => track.start = pos,
        BoardItem::Drawing(Drawing::Dimension(dimension)) => dimension.start = pos,
        BoardItem::Zone(_) => {}
        _ => pcb_item::move_item(item, delta),
    }
}

pub(super) fn set_position(commit: &mut Commit, id: Kiid, pos: V2) -> Result<(), CommandError> {
    let delta = pos - position(commit.design(), id)?;
    for (doc, member) in commit.expand_groups(&[id])? {
        commit.modify(doc, member, |item| {
            if let Item::Board(item) = item {
                if member == id { place(item, pos, delta) } else { pcb_item::move_item(item, delta) }
            }
        })?;
    }
    Ok(())
}

fn same_type(a: BoardRef, b: BoardRef) -> bool {
    match (a, b) {
        (BoardRef::Drawing(a), BoardRef::Drawing(b)) => a.kicad_type() == b.kicad_type(),
        (BoardRef::Track(BoardTrack::Track(a)), BoardRef::Track(BoardTrack::Track(b))) => a.mid.is_some() == b.mid.is_some(),
        (BoardRef::Track(BoardTrack::Via(_)), BoardRef::Track(BoardTrack::Via(_))) => true,
        (BoardRef::Track(_), BoardRef::Track(_)) => false,
        _ => std::mem::discriminant(&a) == std::mem::discriminant(&b),
    }
}

fn footprint_state(design: &Design, id: Kiid) -> Option<(crate::pcb::trigo::EdaAngle, bool)> {
    design.pcb().footprints.iter().find(|footprint| footprint.uuid == id).map(|footprint| (footprint.orient, footprint.layer == B_CU))
}

fn modify_board(commit: &mut Commit, id: Kiid, change: impl FnOnce(&mut BoardItem)) -> Result<(), CommandError> {
    commit.modify(DocId::Board, id, |item| {
        if let Item::Board(item) = item {
            change(item);
        }
    })
}

fn swap_pair(commit: &mut Commit, context: &FlipContext, a: Kiid, b: Kiid) -> Result<(), CommandError> {
    let (a_pos, b_pos) = (position(commit.design(), a)?, position(commit.design(), b)?);
    set_position(commit, a, b_pos)?;
    set_position(commit, b, a_pos)?;
    let design = commit.design();
    if let (Some((a_angle, a_flipped)), Some((b_angle, b_flipped))) = (footprint_state(design, a), footprint_state(design, b)) {
        if a_flipped != b_flipped {
            modify_board(commit, a, |item| flip_item(item, b_pos, FlipDirection::TopBottom, context))?;
            modify_board(commit, b, |item| flip_item(item, a_pos, FlipDirection::TopBottom, context))?;
        }
        for (id, angle) in [(a, b_angle), (b, a_angle)] {
            modify_board(commit, id, |item| {
                if let BoardItem::Footprint(footprint) = item {
                    set_footprint_orientation(footprint, angle, context.max_error);
                }
            })?;
        }
        return Ok(());
    }
    let items = top_items(design);
    let (Some(&a_item), Some(&b_item)) = (items.get(&a), items.get(&b)) else { return Err(CommandError::UnknownItem(a)) };
    if !same_type(a_item, b_item) || matches!(a_item, BoardRef::Group(_)) {
        return Ok(());
    }
    if let (BoardRef::Track(BoardTrack::Via(a_via)), BoardRef::Track(BoardTrack::Via(b_via))) = (a_item, b_item) {
        let (a_layer, b_layer) = (a_via.padstack.drill.start, b_via.padstack.drill.start);
        for (id, layer) in [(a, b_layer), (b, a_layer)] {
            modify_board(commit, id, |item| {
                if let BoardItem::Track(BoardTrack::Via(via)) = item {
                    via.padstack.drill.start = layer;
                }
            })?;
        }
        return Ok(());
    }
    let (a_layer, b_layer) = (get_property(design, a, "Layer")?, get_property(design, b, "Layer")?);
    set_property(commit, context, a, "Layer", &b_layer)?;
    set_property(commit, context, b, "Layer", &a_layer)
}

fn swap(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let design = commit.design();
    let mut ids = hierarchy(design, args.ids("ids"), Children::PromotePads)?;
    let items = top_items(design);
    ids.retain(|id| !matches!(items.get(id), Some(BoardRef::Track(BoardTrack::Track(track))) if track.mid.is_none()));
    refuse_locked(commit, &ids)?;
    if ids.len() < 2 {
        return Err(CommandError::bad_argument("ids", "a swap needs two items that are not straight tracks"));
    }
    let context = FlipContext::new(commit.design().pcb());
    for pair in ids.windows(2) {
        swap_pair(commit, &context, pair[0], pair[1])?;
    }
    Ok(())
}
