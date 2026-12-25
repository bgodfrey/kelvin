// Port of KiCad 10.0.8 pcbnew/tools/pcb_group_tool.cpp (Group, canGroupItem), common/tool/group_tool.cpp (Ungroup, AddToGroup, RemoveFromGroup),
// pcbnew/board_item.cpp (IsGroupableType) and common/dialogs/dialog_group_properties.cpp (TransferDataFromWindow, DoAddMember).

use crate::kiid::Kiid;
use crate::pcb::group::Group;
use crate::pcb::item::Drawing;
use crate::pcb::zone::TeardropType;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::pcb_item::BoardItem;
use super::pcb_property::is_locked;
use super::CommandError;

pub(super) const GROUP: CommandDef = CommandDef {
    name: "board_item.group",
    effects: &[],
    title: "Group items",
    description: "Makes a new unnamed group of the board items, as KiCad's Group Items does: footprint children, \
                  targets and teardrop zones (which KiCad's selection never holds) cannot be grouped and are left out; an item that is in a group or a tuning pattern leaves \
                  it; the group is locked when one of its items is. Fewer than two items that can be grouped make \
                  no group and are refused.",
    args: &[ArgDef::new("ids", ArgKind::Ids, "The top-level board items to group.").required()],
    kicad_actions: &["common.Interactive.group"],
    run: group,
};

pub(super) const UNGROUP: CommandDef = CommandDef {
    name: "board_item.ungroup",
    effects: &[],
    title: "Ungroup items",
    description: "Removes the groups and tuning patterns among the items, as KiCad's Ungroup Items does: their \
                  members stay where they are, in no group. Items that are not groups are left alone.",
    args: &[ArgDef::new("ids", ArgKind::Ids, "The groups to remove.").required()],
    kicad_actions: &["common.Interactive.ungroup"],
    run: ungroup,
};

pub(super) fn top_level(commit: &Commit, id: Kiid) -> Result<Option<BoardItem>, CommandError> {
    let design = commit.design();
    if let Some(slot) = design.locate(DocId::Board, id) {
        return match design.get(DocId::Board, slot) {
            Item::Board(item) => Ok(Some(item)),
            Item::Sch(_) => Err(CommandError::Refused(format!("{id} is not a board item"))),
        };
    }
    if design.board_items().any(|(_, item)| super::pcb_item::ids(item).contains(&id)) {
        return Ok(None);
    }
    Err(CommandError::UnknownItem(id))
}

fn groupable(commit: &Commit, id: Kiid) -> Result<bool, CommandError> {
    Ok(match top_level(commit, id)? {
        Some(BoardItem::Drawing(Drawing::Target(_))) | None => false,
        Some(BoardItem::Zone(zone)) => zone.teardrop_type == TeardropType::None || commit.design().pcb().legacy_teardrops,
        Some(_) => true,
    })
}

pub(super) fn leave_group(commit: &mut Commit, id: Kiid) -> Result<Option<Kiid>, CommandError> {
    let group = commit.design().parent_group(DocId::Board, id);
    if let Some(group) = group {
        commit.modify(DocId::Board, group, |item| {
            if let Some(members) = item.members_mut() {
                members.retain(|member| *member != id);
            }
        })?;
    }
    Ok(group)
}

pub(super) fn join_group(commit: &mut Commit, group: Kiid, id: Kiid) -> Result<(), CommandError> {
    commit.modify(DocId::Board, group, |item| {
        if let Some(members) = item.members_mut() {
            members.push(id);
        }
    })
}

fn group(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let mut members = Vec::new();
    for &id in args.ids("ids") {
        if groupable(commit, id)? && !members.contains(&id) {
            members.push(id);
        }
    }
    if members.len() < 2 {
        return Err(CommandError::argument("ids", "a group needs two items that can be grouped".to_string()));
    }
    let mut locked = false;
    for &id in &members {
        locked |= is_locked(commit.design(), id)?;
    }
    for &id in &members {
        leave_group(commit, id)?;
    }
    let group = Group { name: String::new(), uuid: Kiid::random(), locked, lib_id: None, members };
    commit.add(DocId::Board, Item::Board(BoardItem::Group(group)))
}

fn ungroup(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    for &id in args.ids("ids") {
        if matches!(top_level(commit, id)?, Some(BoardItem::Group(_) | BoardItem::Generator(_))) {
            commit.remove(DocId::Board, id)?;
        }
    }
    Ok(())
}

pub(super) const ADD_TO_GROUP: CommandDef = CommandDef {
    name: "board_item.add_to_group",
    effects: &[],
    title: "Add items to a group",
    description: "Adds the items to the one group among the ids, as KiCad's Add Items to a group does: an item that is in another \
                  group leaves it, and items that cannot be grouped (targets, teardrop zones, footprint children) are left out. \
                  Refused when the ids hold no group or more than one, or no item that can be added.",
    args: &[ArgDef::new("ids", ArgKind::Ids, "One group and the board items to add to it.").required()],
    kicad_actions: &["common.Interactive.addToGroup"],
    run: add_to_group,
};

pub(super) const REMOVE_FROM_GROUP: CommandDef = CommandDef {
    name: "board_item.remove_from_group",
    effects: &[],
    title: "Remove items from their groups",
    description: "Takes each item out of the group that holds it, as KiCad's Remove Items does. A group that is left with fewer \
                  than two members is removed, and its last member stays on the board outside any group. Items that are in no \
                  group are left alone.",
    args: &[ArgDef::new("ids", ArgKind::Ids, "The board items to take out of their groups.").required()],
    kicad_actions: &["common.Interactive.removeFromGroup"],
    run: remove_from_group,
};

fn add_to_group(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let mut group: Option<Kiid> = None;
    let mut to_add = Vec::new();
    for &id in args.ids("ids") {
        if matches!(top_level(commit, id)?, Some(BoardItem::Group(_))) {
            if group.is_some() {
                return Err(CommandError::argument("ids", "Select only one group to add the items to.".to_string()));
            }
            group = Some(id);
        } else if groupable(commit, id)? && !to_add.contains(&id) {
            to_add.push(id);
        }
    }
    let Some(group) = group else { return Err(CommandError::argument("ids", "Select one group and the items to add to it.".to_string())) };
    if to_add.is_empty() {
        return Err(CommandError::argument("ids", "No selected item can be added to a group.".to_string()));
    }
    for id in to_add {
        if commit.design().parent_group(DocId::Board, id) != Some(group) {
            leave_group(commit, id)?;
            join_group(commit, group, id)?;
        }
    }
    Ok(())
}

fn member_count(design: &super::design::Design, group: Kiid) -> usize {
    let board = design.pcb();
    let groups = board.groups.iter().map(|group| (group.uuid, group.members.len()));
    groups.chain(board.generators.iter().map(|generator| (generator.uuid, generator.members.len()))).find(|(uuid, _)| *uuid == group).map_or(0, |(_, count)| count)
}

fn remove_from_group(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let mut affected = Vec::new();
    for &id in args.ids("ids") {
        top_level(commit, id)?;
        if let Some(group) = leave_group(commit, id)?
            && !affected.contains(&group)
        {
            affected.push(group);
        }
    }
    for group in affected {
        if member_count(commit.design(), group) < 2 {
            commit.remove(DocId::Board, group)?;
        }
    }
    Ok(())
}

pub(super) const GROUP_SET: CommandDef = CommandDef {
    name: "board_group.set",
    effects: &[],
    title: "Edit group properties",
    description: "Sets the name, the lock, the design block library link and the members of a group, as the Group \
                  Properties dialog does on OK: an argument left out keeps its value. The lock goes to the members the \
                  group has now (before the new member list), and to their members in turn. An empty link clears it; \
                  the item name of a link has its illegal characters replaced. The new members leave the group that \
                  holds them. A group cannot hold itself, and cannot hold a group that already holds it.",
    args: &[
        ArgDef::new("id", ArgKind::Id, "The id of the group.").required(),
        ArgDef::new("name", ArgKind::Text, "The new group name; empty text clears the name. Omit to keep the present name."),
        ArgDef::new("locked", ArgKind::Bool, "True locks and false unlocks the group and its present members. Omit to keep the lock state."),
        ArgDef::new("library_link", ArgKind::Text, "The design block library link as Library:Name; empty text removes the link. Omit to keep it."),
        ArgDef::new("members", ArgKind::Ids, "Ids of all members of the group, replacing the present list (include the ones to keep). Omit to keep the present members."),
    ],
    kicad_actions: &["common.Groups.groupProperties"],
    run: group_set,
};

fn holds(design: &super::design::Design, group: Kiid, wanted: Kiid) -> bool {
    let board = design.pcb();
    let holders: Vec<(Kiid, &Vec<Kiid>)> = board.groups.iter().map(|group| (group.uuid, &group.members)).chain(board.generators.iter().map(|generator| (generator.uuid, &generator.members))).collect();
    let mut pending = vec![group];
    let mut seen = Vec::new();
    while let Some(current) = pending.pop() {
        if seen.contains(&current) {
            continue;
        }
        seen.push(current);
        for (_, members) in holders.iter().filter(|(uuid, _)| *uuid == current) {
            if members.contains(&wanted) {
                return true;
            }
            pending.extend(members.iter().copied());
        }
    }
    false
}

fn group_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("id");
    let current = match commit.design().locate(DocId::Board, id).map(|slot| commit.design().get(DocId::Board, slot)) {
        Some(Item::Board(BoardItem::Group(group))) => group,
        Some(_) => return Err(CommandError::Refused(format!("{id} is not a group"))),
        None => return Err(CommandError::UnknownItem(id)),
    };
    let mut members = Vec::new();
    for &member in args.opt_ids("members").unwrap_or(&current.members) {
        if member == id {
            return Err(CommandError::argument("members", "A group cannot contain itself.".to_string()));
        }
        if holds(commit.design(), member, id) {
            return Err(CommandError::argument("members", "Cannot add this group because it already contains the current group.".to_string()));
        }
        if !current.members.contains(&member) && top_level(commit, member)?.is_none() {
            return Err(CommandError::argument("members", format!("{member} is inside another item and cannot be a member")));
        }
        if !members.contains(&member) {
            members.push(member);
        }
    }
    if let Some(lock) = args.opt_bool("locked") {
        super::pcb_property::lock_item(commit, id, lock)?;
    }
    for &member in members.iter().filter(|member| !current.members.contains(member)) {
        leave_group(commit, member)?;
    }
    let link = args.opt_text("library_link").map(|link| (!link.is_empty()).then(|| crate::pcb::footprint::LibId::parse(link).format()));
    commit.modify(DocId::Board, id, |item| {
        if let Item::Board(BoardItem::Group(group)) = item {
            if let Some(name) = args.opt_text("name") {
                group.name = name.to_string();
            }
            if let Some(link) = link {
                group.lib_id = link;
            }
            group.members = members;
        }
    })
}
