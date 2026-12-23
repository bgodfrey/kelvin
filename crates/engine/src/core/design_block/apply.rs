// Port of KiCad 10.0.8 pcbnew/tools/pcb_control.cpp (PCB_CONTROL::ApplyDesignBlockLayout) and pcbnew/tools/multichannel_tool.cpp (MULTICHANNEL_TOOL::IsolateDesignBlockAutoNets).

use crate::kicad11::unplaceable;
use std::collections::{BTreeSet, HashSet};

use serde_json::json;

use crate::geom::shape_line_chain::ShapeLineChain;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::item::Drawing;
use crate::pcb::layer::Lset;
use crate::pcb::polyline::LineChain;
use crate::pcb::track::BoardTrack;
use crate::pcb::zone::{HatchStyle, PlacementSource, Zone};
use crate::sch::common::LibId;

use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::pcb_item::BoardItem;
use super::super::pcb_multichannel::apply_plan;
use super::super::pcb_multichannel_areas::{RuleArea, outline_centre, resolve_between, with_expr};
use super::super::pcb_multichannel_copy::{Context, Copied, Options, Plan, set_net};
use super::super::pcb_multichannel_generate::ra_outline;
use super::super::CommandError;
use super::pcb::{parsed_appended, push_item};
use super::libraries_of;

pub(super) const APPLY_LAYOUT: CommandDef = CommandDef {
    name: "design_block.apply_layout",
    effects: &[],
    title: "Apply design block layout",
    description: "Applies the saved layout of the design block that each selected group is linked to onto the group, as Apply \
                  Design Block Layout does: the footprints of the group take the position, side, rotation, fields, 3D models and \
                  pad settings of the footprints of the block that match them by their connections; the routing and the other \
                  items of the group's area are replaced by those of the block and join the group. Groups without a link are \
                  skipped; a group that cannot be processed is reported with its reason and the others go on.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The selected items; the groups with a design block link are processed.").required(),
        ArgDef::new("override_locks", ArgKind::Bool, "Process groups whose footprints are locked.").default("false"),
    ],
    kicad_actions: &["pcbnew.InteractiveDrawing.applyDesignBlockLayout"],
    run: apply_layout,
};

const NO_LINKED_GROUPS: &str = "No groups with a linked design block are selected.";
const LOCKED: &str = "Selection contains locked items. Enable 'Override locks' to operate on them.";
const DEST_PREFIX: &str = "design-block-dest-";

struct Linked {
    group: Kiid,
    name: String,
    link: LibId,
}

fn is_auto_name(name: &str) -> bool {
    name.starts_with("Net-(") || name.starts_with("unconnected-")
}

fn connected_net(item: &BoardItem) -> Option<i32> {
    match item {
        BoardItem::Track(BoardTrack::Track(track)) => Some(track.net),
        BoardItem::Track(BoardTrack::Via(via)) => Some(via.net),
        BoardItem::Drawing(Drawing::Shape(shape)) if shape.layer.is_copper() => Some(shape.net),
        BoardItem::Zone(zone) => Some(zone.net),
        _ => None,
    }
}

fn isolate_auto_nets(nets: &mut Vec<String>, items: &mut [BoardItem]) {
    let mut remap: Vec<(i32, i32)> = Vec::new();
    let mut counter = 0;
    let mut remapped = |nets: &mut Vec<String>, code: i32| -> Option<i32> {
        if code <= 0 || !nets.get(code as usize).is_some_and(|name| is_auto_name(name)) {
            return None;
        }
        if let Some((_, fresh)) = remap.iter().find(|(old, _)| *old == code) {
            return Some(*fresh);
        }
        let name = loop {
            let name = format!("__dbapply_{code}_{counter}");
            counter += 1;
            if !nets.contains(&name) {
                break name;
            }
        };
        nets.push(name);
        let fresh = nets.len() as i32 - 1;
        remap.push((code, fresh));
        Some(fresh)
    };
    for item in items.iter_mut() {
        if let BoardItem::Footprint(footprint) = item {
            for pad in &mut footprint.pads {
                if let Some(fresh) = remapped(nets, pad.net) {
                    pad.net = fresh;
                }
            }
        }
    }
    for item in items.iter_mut() {
        if let Some(fresh) = connected_net(item).and_then(|code| remapped(nets, code)) {
            set_net(item, fresh);
        }
    }
}

fn scratch_zone(name: String, source: String, outline: &ShapeLineChain) -> Zone {
    let mut zone = Zone::new();
    zone.name = name;
    zone.is_rule_area = true;
    zone.layers = Lset::all_cu();
    zone.placement_enabled = true;
    zone.do_not_allow_zone_fills = false;
    zone.do_not_allow_vias = false;
    zone.do_not_allow_tracks = false;
    zone.do_not_allow_pads = false;
    zone.do_not_allow_footprints = false;
    zone.placement_source_type = PlacementSource::GroupPlacement;
    zone.placement_source = source;
    let mut chain = LineChain::default();
    for point in outline.cpoints() {
        chain.append(*point);
    }
    chain.set_closed(true);
    zone.outline = vec![chain];
    zone.hatch_style = HatchStyle::NoHatch;
    zone
}

struct Applied {
    plan: Plan,
    nets: Vec<String>,
    netless_copper: bool,
}

fn plan_one(commit: &Commit, linked: &Linked) -> Result<Applied, String> {
    let real = commit.design().pcb();
    let block = libraries_of(commit)
        .load(&linked.link.lib_nickname, &linked.link.item_name)
        .map_err(|_| "design block is not in the loaded libraries".to_string())?;
    let Some(file) = block.board_file.clone() else { return Err("design block has no saved PCB layout".to_string()) };
    let load_failed = || "The design block's layout could not be loaded.".to_string();
    let text = crate::richio::read_utf8_text(&file).map_err(|_| load_failed())?;
    let loaded = crate::pcb::parse_board(&text).map_err(|_| load_failed())?;
    if let Some(message) = unplaceable(&loaded.unread(), "this design block") {
        return Err(message);
    }
    let (mut items, nets) = parsed_appended(real, &loaded).map_err(|_| load_failed())?;
    let mut temp = real.clone();
    if let Some(nets) = nets {
        temp.nets = nets;
    }
    if items.is_empty() {
        return Err("design block contains no items to apply".to_string());
    }
    let netless_copper = !items.iter().any(|item| matches!(item, BoardItem::Footprint(_))) && items.iter().any(|item| connected_net(item).is_some());
    let kept_nets = temp.nets.clone();
    isolate_auto_nets(&mut temp.nets, &mut items);
    let first_footprint = temp.footprints.len();
    let block_ids: BTreeSet<Kiid> = items.iter().map(|item| item.as_ref().uuid()).collect();
    for item in items {
        push_item(&mut temp, item);
    }
    let components: BTreeSet<usize> = (first_footprint..temp.footprints.len()).collect();
    let group_at = temp.groups.iter().position(|group| group.uuid == linked.group).ok_or_else(|| "group is empty".to_string())?;
    let members = temp.groups[group_at].members.clone();
    if members.is_empty() {
        return Err("group is empty".to_string());
    }
    let dest_components: BTreeSet<usize> =
        (0..first_footprint).filter(|&at| members.contains(&temp.footprints[at].uuid)).collect();
    let link_text = linked.link.format();
    let block_outline = ra_outline(&temp, &block_ids);
    let dest_outline = ra_outline(&temp, &members.iter().copied().collect());
    let block_zone = scratch_zone(String::new(), link_text.clone(), &block_outline);
    let dest_zone = scratch_zone(format!("{DEST_PREFIX}{link_text}"), linked.name.clone(), &dest_outline);
    let block_center = block_zone.outline.first().map_or_else(Default::default, |chain| outline_centre(&chain.points));
    let dest_center = dest_zone.outline.first().map_or_else(Default::default, |chain| outline_centre(&chain.points));
    let (block_zone_at, dest_zone_at) = (temp.zones.len(), temp.zones.len() + 1);
    temp.zones.push(block_zone.into());
    temp.zones.push(dest_zone.into());
    let block_area = RuleArea {
        zone: block_zone_at,
        name: String::new(),
        source: PlacementSource::GroupPlacement,
        center: block_center,
        group: None,
        components,
        design_block: Some(block_ids.clone()),
        scratch: false,
    };
    let dest_area = RuleArea {
        zone: dest_zone_at,
        name: linked.name.clone(),
        source: PlacementSource::GroupPlacement,
        center: dest_center,
        group: Some(group_at),
        components: dest_components,
        design_block: None,
        scratch: true,
    };
    let compat = resolve_between(&temp, &block_area, &dest_area, &HashSet::new());
    if !compat.ok {
        return Err(compat.error);
    }
    let options = Options {
        copy_routing: true,
        connected_routing_only: false,
        copy_placement: true,
        copy_other_items: true,
        group_items: false,
        include_locked: true,
        anchor: compat.matching.keys().next().copied(),
    };
    let file = commit.project().map(|project| &project.file);
    let mut plan = Plan::default();
    let mut copied = Copied::default();
    with_expr(&temp, file, |expr| {
        Context::new(expr).skipping(block_ids).copy_rule_area_contents(&block_area, &dest_area, &options, &compat, &mut plan, &mut copied);
    });
    for id in copied.groupable {
        if !members.contains(&id) {
            plan.joining_groups.push((linked.group, id));
        }
    }
    let known = kept_nets.len() as i32;
    for item in &mut plan.added {
        if connected_net(item).is_some_and(|net| net >= known) {
            set_net(item, 0);
        }
    }
    Ok(Applied { plan, nets: kept_nets, netless_copper })
}

fn linked_groups(commit: &Commit, ids: &[Kiid]) -> (Vec<Linked>, usize) {
    let board = commit.design().pcb();
    let mut linked = Vec::new();
    let mut skipped = 0;
    for id in ids {
        let Some(group) = board.groups.iter().find(|group| group.uuid == *id) else { continue };
        match group.lib_id.as_deref().and_then(|text| LibId::parse(text).ok()).filter(|link| !link.lib_nickname.is_empty() && !link.item_name.is_empty()) {
            Some(link) => linked.push(Linked { group: group.uuid, name: group.name.clone(), link }),
            None => skipped += 1,
        }
    }
    (linked, skipped)
}

fn has_locked_footprint(board: &Board, groups: &[Linked]) -> bool {
    groups.iter().any(|linked| {
        let Some(group) = board.groups.iter().find(|group| group.uuid == linked.group) else { return false };
        board.footprints.iter().any(|footprint| footprint.locked && group.members.contains(&footprint.uuid))
    })
}

fn apply_layout(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let (groups, skipped) = linked_groups(commit, args.ids("ids"));
    if groups.is_empty() {
        return Err(CommandError::Refused(NO_LINKED_GROUPS.to_string()));
    }
    if !args.bool("override_locks") && has_locked_footprint(commit.design().pcb(), &groups) {
        return Err(CommandError::Refused(LOCKED.to_string()));
    }
    let mut applied = 0;
    let mut failures: Vec<(String, String)> = Vec::new();
    let mut netless_copper = false;
    for linked in &groups {
        match plan_one(commit, linked) {
            Ok(Applied { plan, nets, netless_copper: netless }) => {
                commit.set_nets(nets);
                apply_plan(commit, plan)?;
                netless_copper |= netless;
                applied += 1;
            }
            Err(reason) => failures.push((linked.name.clone(), reason)),
        }
    }
    let mut lines = vec![format!("Applied design block layout to {applied} of {} group(s).", groups.len())];
    if skipped > 0 {
        lines.push(format!("Skipped {skipped} selected item(s) that are not groups linked to a design block."));
    }
    if !failures.is_empty() {
        lines.push("The following groups could not be processed:".to_string());
        for (name, reason) in &failures {
            lines.push(format!("{}: {reason}", if name.is_empty() { "(unnamed group)" } else { name }));
        }
    }
    if applied == 0 {
        return Err(CommandError::Refused(lines.join("\n")));
    }
    if netless_copper {
        lines.push("Copied copper has no net assigned. Assign nets to connect it.".to_string());
    }
    let failed: Vec<_> = failures.iter().map(|(name, reason)| json!({ "group": name, "reason": reason })).collect();
    commit.output(json!({ "applied": applied, "groups": groups.len(), "skipped": skipped, "failures": failed, "netless_copper": netless_copper, "message": lines.join("\n") }));
    Ok(())
}
