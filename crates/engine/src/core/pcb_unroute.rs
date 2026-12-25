// Port of KiCad 10.0.8 pcbnew/tools/pcb_selection_tool.cpp (unrouteSelected, unrouteSegment).

use crate::pcb::board::indices;
use crate::core::ReadScope;
use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value as Json, json};

use crate::kiid::Kiid;
use crate::pcb::board_connected_item::{Item, ItemRef};

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::DocId;
use super::pcb_expand::{Selection, StopCondition, connected_refs, select_all_connected_tracks};
use super::pcb_item::BoardRef;
use super::pcb_select::{Candidate, FILTER_DOC, Scope, SelectionFilter};
use super::queries::QueryDef;
use super::{CommandError, Engine};

const IDS: &str = "The selection: footprints, pads, tracks, vias, arcs, zones and tuning patterns of the board.";

pub(super) const UNROUTE_SELECTED: CommandDef = CommandDef {
    name: "board.unroute_selected",
    effects: &[],
    title: "Unroute selected",
    description: "Deletes the tracks, arcs, vias and copper shapes that connect the selected items, up to the next pad, as KiCad's \
                  Unroute Selected does: a footprint stands for its pads, a tuning pattern for its members, and every tuning \
                  pattern that the removed copper ends in goes with it. The selection filter counts tracks and pads as on.",
    args: &[ArgDef::new("ids", ArgKind::Ids, IDS).required(), ArgDef::new("filter", ArgKind::Json, FILTER_DOC)],
    kicad_actions: &["pcbnew.InteractiveSelection.unrouteSelected"],
    run: unroute_selected,
};

pub(super) const UNROUTE_SEGMENT: CommandDef = CommandDef {
    name: "board.unroute_segment",
    effects: &[],
    title: "Unroute segment",
    description: "Deletes the selected tracks, arcs and vias, or the whole tuning pattern that holds one of them, as KiCad's Unroute \
                  Segment does. The segments that touch the deleted ones stay: board.unroute_segment_remainder names them.",
    args: &[ArgDef::new("ids", ArgKind::Ids, IDS).required(), ArgDef::new("filter", ArgKind::Json, FILTER_DOC)],
    kicad_actions: &["pcbnew.InteractiveSelection.unrouteSegment"],
    run: unroute_segment,
};

pub(super) const UNROUTE_SEGMENT_REMAINDER: QueryDef = QueryDef {
    name: "board.unroute_segment_remainder",
    effects: &[],
    scope: ReadScope::Board,
    title: "Items left by Unroute Segment",
    description: "Returns the items that touch the segments which board.unroute_segment would delete and that stay: the selection \
                  that KiCad restores after the unroute, so that the next press goes on one segment further.",
    args: &[ArgDef::new("ids", ArgKind::Ids, IDS).required(), ArgDef::new("filter", ArgKind::Json, FILTER_DOC)],
    run: unroute_segment_remainder,
};

fn push_unique(list: &mut Vec<Kiid>, id: Kiid) {
    if !list.contains(&id) {
        list.push(id);
    }
}

fn unknown(id: Kiid) -> CommandError {
    CommandError::argument("ids", format!("{id} is not a selectable board item"))
}

fn add_endpoints(scope: &Scope, set: &mut BTreeSet<(i32, i32)>, item: ItemRef) {
    match scope.board.item(item) {
        Item::Track(track) => {
            set.insert((track.start.x, track.start.y));
            set.insert((track.end.x, track.end.y));
        }
        Item::Via(via) => {
            set.insert((via.pos.x, via.pos.y));
        }
        Item::Pad(pad) => {
            set.insert((pad.pos.x, pad.pos.y));
        }
        _ => {}
    }
}

fn selected_plan(scope: &Scope, ids: &[Kiid]) -> Result<(Vec<ItemRef>, Vec<Kiid>), CommandError> {
    let board = scope.board;
    let refs = connected_refs(scope);
    let mut to_unroute: Vec<ItemRef> = Vec::new();
    let mut to_delete: Vec<Kiid> = Vec::new();
    for &id in ids {
        match scope.find(id).ok_or_else(|| unknown(id))? {
            Candidate::Item(BoardRef::Footprint(footprint)) => {
                let index = board.footprints.iter().position(|item| item.uuid == footprint.uuid).expect("a found footprint is on the board");
                to_unroute.extend(indices(&footprint.pads).map(|pad| ItemRef::Pad { footprint: index as u32, pad }));
            }
            Candidate::Item(BoardRef::Generator(generator)) => {
                push_unique(&mut to_delete, generator.uuid);
                to_unroute.extend(generator.members.iter().filter_map(|member| refs.get(member).copied()));
            }
            _ => to_unroute.extend(refs.get(&id).copied()),
        }
    }
    let selected_nets: BTreeSet<i32> = to_unroute.iter().map(|&item| board.item_net(item)).filter(|&net| net > 0).collect();
    let mut endpoints = BTreeSet::new();
    for &item in &to_unroute {
        add_endpoints(scope, &mut endpoints, item);
    }
    let mut expanded = true;
    while expanded {
        expanded = false;
        for generator in &board.generators {
            if to_delete.contains(&generator.uuid) {
                continue;
            }
            let mut counts: BTreeMap<(i32, i32), u32> = BTreeMap::new();
            for member in &generator.members {
                let Some(&item) = refs.get(member) else { continue };
                if !selected_nets.contains(&board.item_net(item)) {
                    continue;
                }
                match board.item(item) {
                    Item::Track(track) => {
                        *counts.entry((track.start.x, track.start.y)).or_default() += 1;
                        *counts.entry((track.end.x, track.end.y)).or_default() += 1;
                    }
                    Item::Via(via) => *counts.entry((via.pos.x, via.pos.y)).or_default() += 2,
                    _ => {}
                }
            }
            if !counts.iter().any(|(point, &count)| count == 1 && endpoints.contains(point)) {
                continue;
            }
            to_delete.push(generator.uuid);
            for member in &generator.members {
                let Some(&item) = refs.get(member) else { continue };
                if !selected_nets.contains(&board.item_net(item)) {
                    continue;
                }
                to_unroute.push(item);
                if matches!(board.item(item), Item::Track(_) | Item::Via(_)) {
                    add_endpoints(scope, &mut endpoints, item);
                }
                expanded = true;
            }
        }
    }
    Ok((to_unroute, to_delete))
}

fn removal_order(scope: &Scope, selection: &Selection, mut to_delete: Vec<Kiid>) -> Vec<Kiid> {
    let mut removed: Vec<Kiid> = Vec::new();
    for &id in &selection.ids {
        if matches!(scope.item(id), Some(BoardRef::Generator(_))) {
            push_unique(&mut to_delete, id);
        }
        push_unique(&mut removed, id);
    }
    for generator in &scope.board.generators {
        if generator.members.iter().any(|member| removed.contains(member)) {
            push_unique(&mut to_delete, generator.uuid);
        }
    }
    for id in to_delete {
        if let Some(BoardRef::Generator(generator)) = scope.item(id) {
            for &member in &generator.members {
                push_unique(&mut removed, member);
            }
        }
        push_unique(&mut removed, id);
    }
    removed
}

fn remove_all(commit: &mut Commit, doomed: Vec<Kiid>) -> Result<(), CommandError> {
    for id in doomed {
        if commit.design().locate(DocId::Board, id).is_some() {
            commit.remove(DocId::Board, id)?;
        }
    }
    Ok(())
}

fn unroute_selected(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doomed = {
        let mut filter = SelectionFilter::from_args(args)?;
        filter.tracks = true;
        filter.pads = true;
        let scope = Scope::with_design(commit.design(), filter, None)?;
        let (start_items, to_delete) = selected_plan(&scope, args.ids("ids"))?;
        let mut selection = Selection::default();
        select_all_connected_tracks(&scope, &mut selection, &start_items, StopCondition::StopAtPad)?;
        removal_order(&scope, &selection, to_delete)
    };
    remove_all(commit, doomed)
}

fn segment_plan(scope: &Scope, ids: &[Kiid]) -> Result<(Vec<ItemRef>, Vec<Kiid>), CommandError> {
    let refs = connected_refs(scope);
    let mut to_unroute: Vec<ItemRef> = Vec::new();
    let mut to_delete: Vec<Kiid> = Vec::new();
    let take_generator = |generator: Kiid, to_unroute: &mut Vec<ItemRef>, to_delete: &mut Vec<Kiid>| {
        push_unique(to_delete, generator);
        if let Some(BoardRef::Generator(generator)) = scope.item(generator) {
            for &member in &generator.members {
                push_unique(to_delete, member);
                to_unroute.extend(refs.get(&member).copied());
            }
        }
    };
    for &id in ids {
        match scope.find(id).ok_or_else(|| unknown(id))? {
            Candidate::Item(BoardRef::Track(_)) => match scope.parent_generator(id) {
                Some(generator) if !to_delete.contains(&generator) => take_generator(generator, &mut to_unroute, &mut to_delete),
                Some(_) => {}
                None => {
                    to_unroute.extend(refs.get(&id).copied());
                    push_unique(&mut to_delete, id);
                }
            },
            Candidate::Item(BoardRef::Generator(generator)) => take_generator(generator.uuid, &mut to_unroute, &mut to_delete),
            _ => {}
        }
    }
    Ok((to_unroute, to_delete))
}

fn segment_outcome(scope: &Scope, ids: &[Kiid]) -> Result<(Vec<Kiid>, Vec<Kiid>), CommandError> {
    let (start_items, to_delete) = segment_plan(scope, ids)?;
    let mut selection = Selection::default();
    select_all_connected_tracks(scope, &mut selection, &start_items, StopCondition::StopAtSegment)?;
    let kept: Vec<Kiid> = selection.ids.iter().copied().filter(|id| !to_delete.contains(id)).collect();
    Ok((removal_order(scope, &Selection::default(), to_delete), kept))
}

fn unroute_segment(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let doomed = {
        let scope = Scope::with_design(commit.design(), SelectionFilter::from_args(args)?, None)?;
        segment_outcome(&scope, args.ids("ids"))?.0
    };
    remove_all(commit, doomed)
}

fn unroute_segment_remainder(engine: &Engine, args: &Args) -> Result<Json, CommandError> {
    let scope = Scope::new(engine, args, None)?;
    let (_, kept) = segment_outcome(&scope, args.ids("ids"))?;
    Ok(json!({ "ids": kept }))
}
