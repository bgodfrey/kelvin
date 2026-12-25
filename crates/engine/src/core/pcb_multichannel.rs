// Port of KiCad 10.0.8 pcbnew/tools/multichannel_tool.cpp (repeatLayout, CheckRACompatibility, RepeatLayout, pruneExistingGroups) with the options of pcbnew/dialogs/dialog_multichannel_repeat_layout.cpp.

use crate::core::ReadScope;
use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::expr::ExprBoard;
use crate::pcb::zone::PlacementSource;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::pcb_edit::modify_board;
use super::pcb_item::BoardItem;
use super::pcb_multichannel_areas::{Compat, RuleArea, find_existing_rule_areas, resolve_connection_topology, with_expr, zone_id};
use super::pcb_multichannel_copy::{Context, Copied, Options, Plan};
use super::queries::QueryDef;
use super::{CommandError, Engine};

const NO_TARGETS: &str = "No Rule Areas to repeat layout to have been found.";

pub(super) const MULTICHANNEL_AREAS: QueryDef = QueryDef {
    name: "board.multichannel_areas",
    effects: &[],
    scope: ReadScope::Board,
    title: "Placement rule areas and their compatibility",
    description: "Lists the placement rule areas of the board (zones that are rule areas with placement enabled) with the footprints \
                  that each selects by its sheet, component class or group. With reference set to one of them, also checks every \
                  other area against it as the Repeat Multichannel Layout dialog does: ok says that the footprints of the two \
                  areas match by their connections, error is the first reason when not, and reasons lists all of them. Nothing \
                  on the board changes.",
    args: &[
        ArgDef::new("reference", ArgKind::Id, "The reference rule area: the uuid of its zone. Omit to only list the areas."),
        ArgDef::new("source", ArgKind::Id, "Preview moving this footprint of the reference area. Give with reference, anchor and after; omit all of source, anchor and after for no preview."),
        ArgDef::new("anchor", ArgKind::Id, "The footprint uuid in the reference area that stays fixed in the preview; differs from source. Needed only for a preview; omit otherwise."),
        ArgDef::new("after", ArgKind::Point, "Proposed position [x, y] in nanometres of the source footprint; each target reports a preview or a skip reason. Needed only for a preview; omit otherwise."),
    ],
    run: analyse,
};

pub(super) const REPEAT_LAYOUT: CommandDef = CommandDef {
    name: "board.repeat_layout",
    effects: &[],
    title: "Repeat multichannel layout",
    description: "Copies the layout of a reference placement rule area to the other placement rule areas, as KiCad's Repeat \
                  Multichannel Layout does. The footprints of each target area must match those of the reference by their \
                  connections (see board.multichannel_areas); an area that does not match is skipped. copy_placement moves \
                  the matching footprints of the target and copies their text, fields, 3D models and pad settings; copy_routing \
                  replaces the tracks, vias and copper shapes inside the target by those of the reference, with the nets of the \
                  matching pads (connected_routing_only keeps to nets of the matched footprints); copy_other_items does the same \
                  for zones and other graphics; anchor names the reference footprint that sets the position and rotation of each \
                  copy; group_items puts what each area holds into one new group. Each target rule area takes the outline of \
                  the reference, moved and turned. Not ported: tuning patterns (meanders) are not copied.",
    args: &[
        ArgDef::new("reference", ArgKind::Id, "The reference rule area: the uuid of its zone.").required(),
        ArgDef::new("targets", ArgKind::Ids, "The target rule areas: the uuids of their zones. Omit for every area that matches the reference."),
        ArgDef::new("copy_placement", ArgKind::Bool, "Copy the placement of the footprints.").default("true"),
        ArgDef::new("copy_routing", ArgKind::Bool, "Copy the routing.").default("true"),
        ArgDef::new("connected_routing_only", ArgKind::Bool, "Copy only the routing of the nets of the matched footprints.").default("false"),
        ArgDef::new("copy_other_items", ArgKind::Bool, "Copy zones and graphics inside the area.").default("true"),
        ArgDef::new("group_items", ArgKind::Bool, "Group the items of each target area.").default("false"),
        ArgDef::new("include_locked", ArgKind::Bool, "Also replace and copy locked items.").default("true"),
        ArgDef::new("anchor", ArgKind::Text, "The reference designator, such as \"R1\", of the footprint in the reference area that sets the position and rotation of each copy. Omit (or empty) to shift each copy by the difference of the area centres, without rotation."),
    ],
    kicad_actions: &["pcbnew.Multichannel.repeatLayout"],
    run: repeat_layout,
};

fn area_of(board: &Board, areas: &[RuleArea], id: Kiid) -> Option<usize> {
    areas.iter().position(|area| zone_id(board, area) == id)
}

fn references(board: &Board, area: &RuleArea) -> Vec<String> {
    let mut names: Vec<String> = area.components.iter().map(|&at| board.footprints[at].reference().to_string()).collect();
    names.sort();
    names
}

fn source_name(source: PlacementSource) -> &'static str {
    match source {
        PlacementSource::Sheetname => "sheet",
        PlacementSource::ComponentClass => "component_class",
        PlacementSource::GroupPlacement => "group",
    }
}

fn analyse(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let board = engine.design().pcb();
    let file = engine.project.as_ref().map(|project| &project.file);
    with_expr(board, file, |expr| {
        let areas = find_existing_rule_areas(expr);
        let listed = |area: &RuleArea| json!({ "id": zone_id(board, area).to_string(), "name": area.name, "source": source_name(area.source), "components": references(board, area) });
        let preview = args.opt_id("source").is_some() || args.opt_id("anchor").is_some() || args.opt_point("after").is_some();
        let Some(reference) = args.opt_id("reference") else {
            if preview {
                return Err(CommandError::argument("reference", "A move preview needs a reference area".to_owned()));
            }
            return Ok(json!({ "areas": areas.iter().map(listed).collect::<Vec<_>>() }));
        };
        let Some(ref_at) = area_of(board, &areas, reference) else {
            return Err(CommandError::argument("reference", format!("{reference} is not a rule area with placement enabled")));
        };
        let movement = if preview {
            let footprint = |name| {
                let id = args.opt_id(name).ok_or_else(|| CommandError::argument(name, "Expected a footprint UUID".to_owned()))?;
                areas[ref_at].components.iter().copied().find(|&at| board.footprints[at].uuid == id)
                    .ok_or_else(|| CommandError::argument(name, format!("{id} is not in the reference area")))
            };
            let (source, anchor) = (footprint("source")?, footprint("anchor")?);
            if source == anchor {
                return Err(CommandError::argument("anchor", "Choose a different footprint from the source".to_owned()));
            }
            let after = args.opt_point("after").ok_or_else(|| CommandError::argument("after", "Expected a proposed position".to_owned()))?;
            Some(super::pcb_multichannel_areas::MovePreview { source, anchor, after: super::pcb_draw::checked_point("after", after)?, locked: board.group_locked_items() })
        } else {
            None
        };
        let targets: Vec<Value> = (0..areas.len())
            .filter(|&at| at != ref_at)
            .map(|at| {
                let compat = resolve_connection_topology(board, &areas, ref_at, at);
                let mut row = listed(&areas[at]);
                if let Some(movement) = &movement {
                    row["preview"] = movement.candidate(board, &areas[ref_at], &areas[at], &compat);
                }
                row["ok"] = json!(compat.ok);
                row["error"] = json!(compat.error);
                row["reasons"] = json!(compat.reasons);
                row
            })
            .collect();
        let mut result = json!({ "reference": listed(&areas[ref_at]), "targets": targets });
        if let Some(movement) = movement {
            let source = &board.footprints[movement.source];
            result["revision"] = json!(engine.revision());
            result["move"] = json!({ "source": source.uuid.to_string(), "anchor": board.footprints[movement.anchor].uuid.to_string(),
                "before": [source.pos.x, source.pos.y], "after": [movement.after.x, movement.after.y] });
        }
        Ok(result)
    })
}

fn options_of(board: &Board, areas: &[RuleArea], ref_at: usize, args: &Args) -> Result<Options, CommandError> {
    let anchor = match args.opt_text("anchor").filter(|name| !name.is_empty()) {
        None => None,
        Some(name) => match areas[ref_at].components.iter().copied().find(|&at| board.footprints[at].reference() == name) {
            Some(at) => Some(at),
            None => return Err(CommandError::argument("anchor", format!("{name} is not a footprint of the reference rule area"))),
        },
    };
    Ok(Options {
        copy_routing: args.bool("copy_routing"),
        connected_routing_only: args.bool("connected_routing_only"),
        copy_placement: args.bool("copy_placement"),
        copy_other_items: args.bool("copy_other_items"),
        group_items: args.bool("group_items"),
        include_locked: args.bool("include_locked"),
        anchor,
    })
}

struct Outcome {
    plan: Plan,
    rows: Vec<Value>,
    copied: usize,
}

pub(super) fn prune_groups(board: &Board, affected: &BTreeSet<Kiid>, plan: &mut Plan) {
    for group in &board.groups {
        let pruned: Vec<Kiid> = group.members.iter().copied().filter(|member| affected.contains(member)).collect();
        if pruned.is_empty() {
            continue;
        }
        if group.members.len() - pruned.len() < 2 {
            plan.dropped_groups.push(group.uuid);
        } else {
            plan.leaving_groups.extend(pruned.into_iter().map(|member| (group.uuid, member)));
        }
    }
}

fn group_step(board: &Board, areas: &[RuleArea], copies: &[(usize, Copied)], plan: &mut Plan) {
    for (target, copied) in copies {
        if copied.groupable.len() < 2 {
            continue;
        }
        let existing = if areas[*target].source == PlacementSource::GroupPlacement { areas[*target].group } else { None };
        if let Some(group) = existing {
            let group_id = board.groups[group].uuid;
            plan.joining_groups.extend(copied.groupable.iter().map(|&member| (group_id, member)));
            continue;
        }
        prune_groups(board, &copied.affected, plan);
        let fresh = crate::pcb::group::Group { name: String::new(), uuid: Kiid::random(), locked: false, lib_id: None, members: copied.groupable.clone() };
        for member in &copied.groupable {
            if let Some(old) = board.groups.iter().find(|group| group.members.contains(member)) {
                plan.leaving_groups.push((old.uuid, *member));
            }
        }
        plan.new_groups.push(BoardItem::Group(fresh));
    }
}

fn plan_repeat(expr: &ExprBoard, args: &Args) -> Result<Outcome, CommandError> {
    let board = expr.board;
    let areas = find_existing_rule_areas(expr);
    let reference = args.id("reference");
    let Some(ref_at) = area_of(board, &areas, reference) else {
        return Err(CommandError::argument("reference", format!("{reference} is not a rule area with placement enabled")));
    };
    if areas.len() <= 1 {
        return Err(CommandError::Refused(NO_TARGETS.to_string()));
    }
    let options = options_of(board, &areas, ref_at, args)?;
    let wanted = args.opt_ids("targets");
    let context = Context::new(expr);
    let mut outcome = Outcome { plan: Plan::default(), rows: Vec::new(), copied: 0 };
    let mut copies: Vec<(usize, Copied)> = Vec::new();
    for target in (0..areas.len()).filter(|&at| at != ref_at) {
        let id = zone_id(board, &areas[target]);
        let compat: Compat = resolve_connection_topology(board, &areas, ref_at, target);
        let selected = wanted.is_none_or(|ids| ids.contains(&id));
        let mut row = json!({ "id": id.to_string(), "name": areas[target].name, "copied": false });
        if !selected {
            row["reason"] = json!("not selected");
        } else if !compat.ok {
            row["reason"] = json!(compat.error);
        } else {
            let mut copied = Copied::default();
            context.copy_rule_area_contents(&areas[ref_at], &areas[target], &options, &compat, &mut outcome.plan, &mut copied);
            copies.push((target, copied));
            row["copied"] = json!(true);
            outcome.copied += 1;
        }
        outcome.rows.push(row);
    }
    if options.group_items {
        group_step(board, &areas, &copies, &mut outcome.plan);
    }
    Ok(outcome)
}

fn repeat_layout(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let file = commit.project().map(|project| &project.file);
    let board = commit.design().pcb();
    let Outcome { plan, rows, copied } = with_expr(board, file, |expr| plan_repeat(expr, args))?;
    apply_plan(commit, plan)?;
    commit.output(json!({ "copied": copied, "targets": rows }));
    Ok(())
}

pub(super) fn apply_plan(commit: &mut Commit, mut plan: Plan) -> Result<(), CommandError> {
    let board = commit.design().pcb();
    let footprint_ids: Vec<(usize, Kiid)> = plan.footprints.keys().map(|&at| (at, board.footprints[at].uuid)).collect();
    let zone_ids: Vec<(usize, Kiid)> = plan.zones.keys().map(|&at| (at, board.zones[at].uuid)).collect();
    for id in &plan.removed {
        commit.remove(DocId::Board, *id)?;
    }
    for item in std::mem::take(&mut plan.added) {
        commit.add(DocId::Board, Item::Board(item))?;
    }
    for (at, id) in footprint_ids {
        let footprint = plan.footprints.remove(&at).expect("a planned footprint");
        modify_board(commit, id, |item| *item = BoardItem::Footprint(footprint))?;
    }
    for (at, id) in zone_ids {
        let zone = plan.zones.remove(&at).expect("a planned zone");
        modify_board(commit, id, |item| *item = BoardItem::Zone(zone))?;
    }
    let dropped: BTreeSet<Kiid> = plan.dropped_groups.iter().copied().collect();
    for (group, member) in &plan.leaving_groups {
        if dropped.contains(group) {
            continue;
        }
        modify_board(commit, *group, |item| {
            if let Some(members) = item.members_mut() {
                members.retain(|candidate| candidate != member);
            }
        })?;
    }
    for (group, member) in &plan.joining_groups {
        modify_board(commit, *group, |item| {
            if let Some(members) = item.members_mut() {
                if !members.contains(member) {
                    members.push(*member);
                }
            }
        })?;
    }
    for group in plan.new_groups {
        commit.add(DocId::Board, Item::Board(group))?;
    }
    for group in &dropped {
        commit.remove(DocId::Board, *group)?;
    }
    Ok(())
}
