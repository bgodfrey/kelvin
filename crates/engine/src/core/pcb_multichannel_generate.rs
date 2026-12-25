// Port of KiCad 10.0.8 pcbnew/tools/multichannel_tool.cpp (GeneratePotentialRuleAreas, AutogenerateRuleAreas, buildRAOutline, queryComponentsInSheet, queryComponentsInComponentClass, queryComponentsInGroup, queryBoardItemsInGroup) with the options of pcbnew/dialogs/dialog_multichannel_generate_rule_areas.cpp.

use crate::core::ReadScope;
use std::collections::{BTreeMap, BTreeSet, HashSet};

use serde_json::{Value, json};

use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::convex_hull::build_convex_hull;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_utils::{collect_box_corners, rectify_polygon};
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::expr::ExprBoard;
use crate::pcb::item_bbox::{drawing_bbox, footprint_bbox, track_bbox};
use crate::pcb::layer::Lset;
use crate::pcb::polyline::LineChain;
use crate::pcb::zone::{HatchStyle, PlacementSource, Zone};

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::pcb_item::BoardItem;
use super::pcb_multichannel::{apply_plan, prune_groups};
use super::pcb_multichannel_areas::{find_existing_rule_areas, with_expr};
use super::pcb_multichannel_copy::{Plan, parent_group};
use super::queries::QueryDef;
use super::{CommandError, Engine};

const MARGIN: i32 = 100_000;

struct Source {
    kind: PlacementSource,
    key: String,
    sheet_file: String,
    components: BTreeSet<usize>,
    old_zone: Option<usize>,
}

pub(super) const RULE_AREA_SOURCES: QueryDef = QueryDef {
    name: "board.rule_area_sources",
    effects: &[],
    scope: ReadScope::Board,
    title: "Sources of placement rule areas",
    description: "Lists what a placement rule area can be generated from, as the Generate Multichannel Rule Areas dialog does: the \
                  sheets of the footprints (with their parent sheets), their component classes and their named groups. Each has \
                  the references of its footprints and exists when a placement rule area of the board already selects the same \
                  footprints. Nothing on the board changes.",
    args: &[],
    run: rule_area_sources,
};

pub(super) const GENERATE_RULE_AREAS: CommandDef = CommandDef {
    name: "board.generate_rule_areas",
    effects: &[],
    title: "Generate multichannel rule areas",
    description: "Generates placement rule areas as KiCad's Generate Placement Rule Areas does: one rule area for each chosen sheet, \
                  component class or group (see board.rule_area_sources). The outline of an area is the rectilinear hull of the \
                  footprints of the source (and the items of their groups and the tracks of nets that only they use), 0.1 mm \
                  larger; a group source takes the items of the group. A source that already has a rule area is skipped unless \
                  replace_existing is set, which replaces the area. group_items puts each new area and its footprints in one \
                  new group. Give at least one of sheets, component_classes and groups, or nothing is generated.",
    args: &[
        ArgDef::new("sheets", ArgKind::Texts, "Sheet paths exactly as board.rule_area_sources lists them; a name it does not list is refused. Omit to generate none for sheets."),
        ArgDef::new("component_classes", ArgKind::Texts, "Component class names as board.rule_area_sources lists them. Omit to generate none for classes."),
        ArgDef::new("groups", ArgKind::Texts, "Group names as board.rule_area_sources lists them. Omit to generate none for groups."),
        ArgDef::new("replace_existing", ArgKind::Bool, "Replace the rule area of a source that has one.").default("false"),
        ArgDef::new("group_items", ArgKind::Bool, "Group each new area with its footprints.").default("false"),
    ],
    kicad_actions: &["pcbnew.Multichannel.generatePlacementRuleAreas"],
    run: generate_rule_areas,
};

fn sheet_parents(sheet: &str) -> Vec<String> {
    let segments: Vec<&str> = sheet.split('/').filter(|segment| !segment.is_empty()).collect();
    let mut prefix = String::from("/");
    let mut parents = Vec::new();
    for segment in segments.iter().take(segments.len().saturating_sub(1)) {
        prefix.push_str(segment);
        prefix.push('/');
        parents.push(prefix.clone());
    }
    parents
}

fn components_in_sheet(board: &Board, sheet: &str) -> BTreeSet<usize> {
    let sheet = sheet.strip_suffix('/').unwrap_or(sheet);
    let child_prefix = format!("{sheet}/");
    (0..board.footprints.len())
        .filter(|&at| {
            let name = board.footprints[at].sheetname.as_str();
            let name = name.strip_suffix('/').unwrap_or(name);
            name == sheet || name.starts_with(&child_prefix)
        })
        .collect()
}

fn group_footprints(board: &Board, group: &Kiid, found: &mut BTreeSet<usize>, seen: &mut HashSet<Kiid>) {
    if !seen.insert(*group) {
        return;
    }
    let Some(group) = board.groups.iter().find(|candidate| candidate.uuid == *group) else { return };
    for member in &group.members {
        if let Some(at) = board.footprints.iter().position(|footprint| footprint.uuid == *member) {
            found.insert(at);
        } else {
            group_footprints(board, member, found, seen);
        }
    }
}

fn potential_sources(expr: &ExprBoard) -> Vec<Source> {
    let board = expr.board;
    let mut sheets: BTreeMap<String, String> = BTreeMap::new();
    let mut classes: BTreeSet<String> = BTreeSet::new();
    let mut groups: BTreeSet<String> = BTreeSet::new();
    for (at, footprint) in board.footprints.iter().enumerate() {
        sheets.insert(footprint.sheetname.clone(), footprint.sheetfile.clone());
        for parent in sheet_parents(&footprint.sheetname) {
            sheets.entry(parent).or_default();
        }
        classes.extend(expr.component_class(at).constituents().iter().cloned());
        let mut group = parent_group(board, footprint.uuid);
        while let Some(id) = group {
            if let Some(found) = board.groups.iter().find(|candidate| candidate.uuid == id).filter(|found| !found.name.is_empty()) {
                groups.insert(found.name.clone());
            }
            group = parent_group(board, id);
        }
    }
    let mut sources = Vec::new();
    for (path, file) in sheets {
        let components = components_in_sheet(board, &path);
        sources.push(Source { kind: PlacementSource::Sheetname, key: path, sheet_file: file, components, old_zone: None });
    }
    for class in classes {
        let components = (0..board.footprints.len()).filter(|&at| expr.component_class(at).contains_class_name(&class)).collect();
        sources.push(Source { kind: PlacementSource::ComponentClass, key: class, sheet_file: String::new(), components, old_zone: None });
    }
    for name in groups {
        let mut components = BTreeSet::new();
        for group in board.groups.iter().filter(|group| group.name == name) {
            group_footprints(board, &group.uuid, &mut components, &mut HashSet::new());
        }
        sources.push(Source { kind: PlacementSource::GroupPlacement, key: name, sheet_file: String::new(), components, old_zone: None });
    }
    for area in find_existing_rule_areas(expr) {
        if area.components.is_empty() {
            continue;
        }
        for source in sources.iter_mut().filter(|source| source.components == area.components) {
            source.old_zone = Some(area.zone);
        }
    }
    sources
}

fn kind_name(kind: PlacementSource) -> &'static str {
    match kind {
        PlacementSource::Sheetname => "sheet",
        PlacementSource::ComponentClass => "component_class",
        PlacementSource::GroupPlacement => "group",
    }
}

fn rule_area_sources(engine: &Engine, _args: &Args) -> Result<Value, CommandError> {
    let board = engine.design().pcb();
    let file = engine.project.as_ref().map(|project| &project.file);
    Ok(with_expr(board, file, |expr| {
        let rows: Vec<Value> = potential_sources(expr)
            .iter()
            .map(|source| {
                let mut references: Vec<&str> = source.components.iter().map(|&at| board.footprints[at].reference()).collect();
                references.sort();
                json!({ "kind": kind_name(source.kind), "key": source.key, "sheet_file": source.sheet_file, "components": references, "exists": source.old_zone.is_some() })
            })
            .collect();
        json!({ "sources": rows })
    }))
}

fn item_box(board: &Board, id: Kiid, seen: &mut HashSet<Kiid>) -> Option<Box2I> {
    if let Some(footprint) = board.footprints.iter().find(|footprint| footprint.uuid == id) {
        return footprint_bbox(board, footprint, false);
    }
    if let Some(track) = board.tracks.iter().find(|track| track.uuid() == id) {
        return Some(track_bbox(board, track));
    }
    if let Some(zone) = board.zones.iter().find(|zone| zone.uuid == id) {
        return Some(crate::pcb::board_bbox::zone_bbox(zone));
    }
    if let Some(drawing) = board.drawings.iter().find(|drawing| super::pcb_multichannel_copy::drawing_id(drawing) == id) {
        return drawing_bbox(board, None, drawing);
    }
    let group = board.groups.iter().find(|group| group.uuid == id).filter(|_| seen.insert(id))?;
    let mut merged: Option<Box2I> = None;
    for member in &group.members {
        if let Some(found) = item_box(board, *member, seen) {
            match merged.as_mut() {
                Some(total) => {
                    total.merge(&found);
                }
                None => merged = Some(found),
            }
        }
    }
    merged
}

pub(super) fn ra_outline(board: &Board, items: &BTreeSet<Kiid>) -> ShapeLineChain {
    let mut corners: Vec<V2> = Vec::new();
    for id in items {
        if let Some(found) = item_box(board, *id, &mut HashSet::new()) {
            collect_box_corners(&found.inflated_by(MARGIN), &mut corners);
        }
    }
    let mut hull = Vec::new();
    build_convex_hull(&mut hull, &corners);
    rectify_polygon(&ShapeLineChain::from_points(&hull, false))
}

fn leaf_items(board: &Board, group: &Kiid, found: &mut BTreeSet<Kiid>, seen: &mut HashSet<Kiid>) {
    if !seen.insert(*group) {
        return;
    }
    let Some(group) = board.groups.iter().find(|candidate| candidate.uuid == *group) else { return };
    for member in &group.members {
        if board.groups.iter().any(|candidate| candidate.uuid == *member) {
            leaf_items(board, member, found, seen);
        } else {
            found.insert(*member);
        }
    }
}

fn outline_items(board: &Board, source: &Source) -> BTreeSet<Kiid> {
    let mut items = BTreeSet::new();
    if source.kind == PlacementSource::GroupPlacement {
        for group in board.groups.iter().filter(|group| group.name == source.key) {
            items.extend(group.members.iter().copied());
        }
        return items;
    }
    let mut channel_nets: HashSet<i32> = HashSet::new();
    let mut groups: Vec<Kiid> = Vec::new();
    for &at in &source.components {
        let footprint = &board.footprints[at];
        items.insert(footprint.uuid);
        channel_nets.extend(footprint.pads.iter().map(|pad| pad.net));
        let mut group = parent_group(board, footprint.uuid);
        while let Some(id) = group {
            groups.push(id);
            group = parent_group(board, id);
        }
    }
    let mut seen = HashSet::new();
    for group in groups {
        leaf_items(board, &group, &mut items, &mut seen);
    }
    let foreign: HashSet<i32> =
        board.footprints.iter().enumerate().filter(|(at, _)| !source.components.contains(at)).flat_map(|(_, footprint)| footprint.pads.iter().map(|pad| pad.net)).collect();
    for track in &board.tracks {
        let net = match track {
            crate::pcb::track::BoardTrack::Track(track) => track.net,
            crate::pcb::track::BoardTrack::Via(via) => via.net,
        };
        if net > 0 && channel_nets.contains(&net) && !foreign.contains(&net) {
            items.insert(track.uuid());
        }
    }
    items
}

pub(super) fn placement_zone(name: String, kind: PlacementSource, source: String, outline: &ShapeLineChain) -> Zone {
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
    zone.placement_source_type = kind;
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

fn generate_rule_areas(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let file = commit.project().map(|project| &project.file);
    let board = commit.design().pcb();
    let chosen = |name: &str| args.opt_texts(name).map(<[String]>::to_vec).unwrap_or_default();
    let (sheets, classes, groups) = (chosen("sheets"), chosen("component_classes"), chosen("groups"));
    let (replace, group_items) = (args.bool("replace_existing"), args.bool("group_items"));
    let (plan, made) = with_expr(board, file, |expr| {
        let sources = potential_sources(expr);
        for (argument, kind, names) in [("sheets", PlacementSource::Sheetname, &sheets), ("component_classes", PlacementSource::ComponentClass, &classes), ("groups", PlacementSource::GroupPlacement, &groups)] {
            if let Some(missing) = names.iter().find(|name| !sources.iter().any(|source| source.kind == kind && source.key == **name)) {
                return Err(CommandError::argument(argument, format!("board.rule_area_sources lists no {missing:?}")));
            }
        }
        let mut plan = Plan::default();
        let mut made: Vec<String> = Vec::new();
        for source in sources {
            let wanted = match source.kind {
                PlacementSource::Sheetname => &sheets,
                PlacementSource::ComponentClass => &classes,
                PlacementSource::GroupPlacement => &groups,
            };
            if !wanted.contains(&source.key) || (source.old_zone.is_some() && !replace) || source.components.is_empty() {
                continue;
            }
            let items = outline_items(board, &source);
            if source.kind == PlacementSource::GroupPlacement && items.is_empty() {
                continue;
            }
            let zone = placement_zone(format!("auto-placement-area-{}", source.key), source.kind, source.key.clone(), &ra_outline(board, &items));
            let zone_id = zone.uuid;
            let mut affected: BTreeSet<Kiid> = source.components.iter().map(|&at| board.footprints[at].uuid).collect();
            if let Some(old) = source.old_zone {
                plan.removed.push(board.zones[old].uuid);
                affected.insert(board.zones[old].uuid);
            }
            made.push(zone.name.clone());
            plan.added.push(BoardItem::Zone(zone));
            if group_items {
                prune_groups(board, &affected, &mut plan);
                let members: Vec<Kiid> = std::iter::once(zone_id).chain(source.components.iter().map(|&at| board.footprints[at].uuid)).collect();
                for member in members.iter().skip(1) {
                    if let Some(old) = parent_group(board, *member) {
                        plan.leaving_groups.push((old, *member));
                    }
                }
                plan.new_groups.push(BoardItem::Group(crate::pcb::group::Group { name: String::new(), uuid: Kiid::random(), locked: false, lib_id: None, members }));
            }
        }
        Ok((plan, made))
    })?;
    apply_plan(commit, plan)?;
    commit.output(json!({ "generated": made }));
    Ok(())
}
