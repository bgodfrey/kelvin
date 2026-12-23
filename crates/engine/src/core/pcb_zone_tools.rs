// Port of KiCad 10.0.8 pcbnew/tools/board_editor_control.cpp (mergeZones, ZoneMerge, ZoneDuplicate, ZonePriorityMoveToTop,
// ZonePriorityRaise, ZonePriorityLower, ZonePriorityMoveToBottom), pcbnew/edit_zone_helpers.cpp (TestZoneIntersection) and
// pcbnew/tools/zone_filler_tool.cpp (ZoneFill, ZoneUnfill, ZoneUnfillAll).

use std::collections::BTreeMap;

use serde_json::json;

use crate::geom::V2;
use crate::geom::seg::Seg;
use crate::geom::shape::ShapeRef;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::drc::geometry::zone_outline_poly_set;
use crate::pcb::layer::{Lset, PcbLayerId};
use crate::pcb::units::mm_to_iu;
use crate::pcb::zone::Zone;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::{CommandDef, merge_filled, report_refused};
use super::commit::Commit;
use super::design::{DocId, Item};
use super::pcb_item::{self, BoardItem};
use super::pcb_property::layer_by_name;
use super::pcb_zone_derived::{contour, unique_zone_name};
use super::CommandError;

pub(super) const MERGE: CommandDef = CommandDef {
    name: "zone.merge",
    effects: &[],
    title: "Merge zones",
    description: "Merges the selected zones into the first one, as KiCad's Merge Zones does. A zone joins only when it \
                  has the net, the rule-area flag and the layers of the first zone and touches a zone that joins \
                  already; the others are skipped. Arcs are stripped. The result takes the highest priority of the \
                  zones, and the other zones are removed. Zones that merge into several outlines are refused, and \
                  nothing changes. The fill of the result is stale; fill the zones again.",
    args: &[ArgDef::new("ids", ArgKind::Ids, "The zones, in selection order; at least two.").required()],
    kicad_actions: &["pcbnew.EditorControl.zoneMerge"],
    run: merge,
};

pub(super) const DUPLICATE: CommandDef = CommandDef {
    name: "zone.duplicate",
    effects: &[],
    title: "Duplicate a zone",
    description: "Duplicates a zone or rule area without its fill, as KiCad's Duplicate Zone onto Layer does after its \
                  dialog: the copy takes the layers, name or net that are given, a non-empty name is made unique, and \
                  a copy on the same layers as the source moves 1 mm right and down so that it can be picked.",
    args: &[
        ArgDef::new("zone", ArgKind::Id, "The zone or rule area to duplicate.").required(),
        ArgDef::new("layers", ArgKind::Texts, "The layers of the copy. Without it the copy keeps the layers."),
        ArgDef::new("name", ArgKind::Text, "The name of the copy. Without it the copy keeps the name."),
        ArgDef::new("net", ArgKind::Text, "The net of the copy; empty for no net. Without it the copy keeps the net."),
    ],
    kicad_actions: &["pcbnew.EditorControl.zoneDuplicate"],
    run: duplicate,
};

pub(super) const MOVE_PRIORITY: CommandDef = CommandDef {
    name: "zone.move_priority",
    effects: &[],
    title: "Move a zone in the priority order",
    description: "Moves a copper zone up or down among the zones that overlap it, as KiCad's Zone Priority actions do. \
                  top and bottom place the zone beyond every overlapping zone and shift the zones in the way by one, \
                  on the side that moves fewer zones. raise and lower place the zone next to the nearest overlapping \
                  zone above or below it. The output lists the zones whose fill is stale. A zone that cannot move \
                  changes nothing.",
    args: &[
        ArgDef::new("zone", ArgKind::Id, "The copper zone.").required(),
        ArgDef::new("direction", ArgKind::Text, "top, raise, lower or bottom.").values(&["top", "raise", "lower", "bottom"]).required(),
    ],
    kicad_actions: &[
        "pcbnew.EditorControl.zonePriorityMoveToTop",
        "pcbnew.EditorControl.zonePriorityRaise",
        "pcbnew.EditorControl.zonePriorityLower",
        "pcbnew.EditorControl.zonePriorityMoveToBottom",
    ],
    run: move_priority,
};

pub(super) const UNFILL: CommandDef = CommandDef {
    name: "zone.unfill",
    effects: &[],
    title: "Unfill zones",
    description: "Removes the copper fill of the given zones, or of every zone of the board when no zone is given, as \
                  KiCad's Unfill Selected Zone(s) and Unfill All Zones do.",
    args: &[ArgDef::new("zones", ArgKind::Ids, "The zones. Without it every zone is unfilled.")],
    kicad_actions: &["pcbnew.ZoneFiller.zoneUnfill", "pcbnew.ZoneFiller.zoneUnfillAll"],
    run: unfill,
};

pub(super) const FILL_SELECTED: CommandDef = CommandDef {
    name: "zone.fill_selected",
    effects: &[],
    title: "Fill the given zones",
    description: "Fills only the given zones, as KiCad's Fill Selected Zone(s) does: the other zones keep their fills \
                  and teardrops are not updated.",
    args: &[ArgDef::new("zones", ArgKind::Ids, "The zones to fill.").required()],
    kicad_actions: &["pcbnew.ZoneFiller.zoneFill"],
    run: fill_selected,
};

pub(super) const FILL_DIRTY: CommandDef = CommandDef {
    name: "zone.fill_dirty",
    effects: &[],
    title: "Fill the zones that need it",
    description: "Fills the zones that have no fill and the dirty zones, as KiCad's zone fill dirty event does after an edit: the other zones keep their fills and teardrops are not updated. Without a list, the dirty zones are the ones that the commands since the last fill made stale (a zone that a command changed, and each zone on a layer of a changed item that its box touches, as BOARD_COMMIT::propagateDamage finds them); the engine forgets them when it fills them. A list of zones replaces the dirty set. The output lists the zones that were filled.",
    args: &[ArgDef::new("zones", ArgKind::Ids, "The dirty zones, in addition to every zone without a fill. Default: the zones that earlier commands made stale.")],
    kicad_actions: &["pcbnew.ZoneFiller.zoneFillDirty"],
    run: fill_dirty,
};

fn zone_of(board: &Board, id: Kiid) -> Option<usize> {
    board.zones.iter().position(|zone| zone.uuid == id)
}

fn outline_set(zone: &Zone) -> ShapePolySet {
    let mut set = zone_outline_poly_set(zone);
    set.clear_arcs();
    set
}

fn segments(set: &ShapePolySet) -> Vec<Seg> {
    let mut found = Vec::new();
    for chain in set.cpolygons().iter().flatten() {
        let points = chain.cpoints();
        for (at, &a) in points.iter().enumerate() {
            found.push(Seg { a, b: points[(at + 1) % points.len()], index: -1 });
        }
    }
    found
}

fn vertices(set: &ShapePolySet) -> Vec<V2> {
    set.cpolygons().iter().flatten().flat_map(|chain| chain.cpoints().iter().copied()).collect()
}

fn test_zone_intersection(zone1: &Zone, zone2: &Zone) -> bool {
    if !zone1.layers.and(zone2.layers).any() {
        return false;
    }
    let (poly1, poly2) = (zone_outline_poly_set(zone1), zone_outline_poly_set(zone2));
    if !poly1.bbox(0).intersects(&poly2.bbox(0)) {
        return false;
    }
    let second = segments(&poly2);
    for first in segments(&poly1) {
        if second.iter().any(|other| first.collide(other, 0, None)) {
            return true;
        }
    }
    vertices(&poly2).into_iter().any(|p| poly1.contains(p, -1, 0, false)) || vertices(&poly1).into_iter().any(|p| poly2.contains(p, -1, 0, false))
}

fn merge(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let board = commit.design().pcb();
    let ids = args.ids("ids");
    if ids.len() < 2 {
        return Err(CommandError::argument("ids", "Merging needs at least two zones.".to_string()));
    }
    let mut to_merge: Vec<usize> = Vec::new();
    let mut first: Option<usize> = None;
    for &id in ids {
        let Some(current) = zone_of(board, id) else { continue };
        let first_zone = *first.get_or_insert(current);
        let (zone, head) = (&board.zones[current], &board.zones[first_zone]);
        if zone.net != head.net || zone.is_rule_area != head.is_rule_area || zone.layers != head.layers {
            continue;
        }
        let touches = current == first_zone || to_merge.iter().any(|&candidate| test_zone_intersection(zone, &board.zones[candidate]));
        if touches {
            to_merge.push(current);
        }
    }
    if to_merge.is_empty() {
        return Err(CommandError::Refused("no zone could be merged".to_string()));
    }
    let mut outline = outline_set(&board.zones[to_merge[0]]);
    for &other in &to_merge[1..] {
        outline.boolean_add(&outline_set(&board.zones[other]));
    }
    outline.simplify();
    if outline.is_self_intersecting() || outline.outline_count() > 1 {
        return Err(CommandError::Refused("Zones have insufficient overlap for merging.".to_string()));
    }
    let priority = to_merge.iter().map(|&at| board.zones[at].priority).max().unwrap_or(0);
    let (target, removed): (Kiid, Vec<Kiid>) = (board.zones[to_merge[0]].uuid, to_merge[1..].iter().map(|&at| board.zones[at].uuid).collect());
    let chains: Vec<_> = outline.cpolygons().iter().flatten().map(contour).collect();
    commit.modify(DocId::Board, target, |slot| {
        if let Item::Board(BoardItem::Zone(zone)) = slot {
            zone.outline = chains;
            zone.priority = priority;
        }
    })?;
    for id in &removed {
        commit.remove(DocId::Board, *id)?;
    }
    commit.output(json!({ "merged": target.to_string(), "removed": removed.iter().map(Kiid::to_string).collect::<Vec<_>>() }));
    Ok(())
}

fn duplicate(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let board = commit.design().pcb();
    let id = args.id("zone");
    let source = zone_of(board, id)
        .map(|at| &board.zones[at])
        .filter(|zone| !zone.is_teardrop_area())
        .ok_or_else(|| CommandError::argument("zone", format!("{id} is not a zone of the board")))?;
    let layers = match args.opt_texts("layers") {
        None => source.layers,
        Some(names) => {
            let mut set = Lset::EMPTY;
            for name in names {
                let layer: PcbLayerId = layer_by_name(board, name)
                    .filter(|&layer| board.enabled_layers.contains(layer))
                    .ok_or_else(|| CommandError::argument("layers", format!("{name:?} is not an enabled layer of the board")))?;
                set = set.or(Lset::of(&[layer]));
            }
            if !set.any() {
                return Err(CommandError::argument("layers", "No layer selected.".to_string()));
            }
            set
        }
    };
    let net = match args.opt_text("net") {
        None => None,
        Some("") => Some(0),
        Some(name) => Some(board.find_net_by_name(name).ok_or_else(|| super::pcb_net_query::missing_net(board, "net", name))?),
    };
    let mut zone = crate::pcb::zone::Zone::clone(source);
    zone.uuid = Kiid::random();
    zone.un_fill();
    zone.set_layer_set(layers);
    if let Some(name) = args.opt_text("name") {
        zone.name = name.to_string();
    }
    if let Some(net) = net.filter(|_| !zone.is_rule_area) {
        zone.net = net;
    }
    if !zone.name.is_empty() {
        zone.name = unique_zone_name(board, &zone.name);
    }
    if source.layers == layers {
        let mut moved = BoardItem::Zone(zone);
        pcb_item::move_item(&mut moved, V2::new(mm_to_iu(1.0), mm_to_iu(1.0)));
        let BoardItem::Zone(done) = moved else { unreachable!("a zone moves as a zone") };
        zone = done;
    }
    commit.output(json!({ "zone": zone.uuid.to_string() }));
    commit.add(DocId::Board, Item::Board(BoardItem::Zone(zone)))
}

type PriorityMap = BTreeMap<u32, Vec<usize>>;

fn overlapping_zones(board: &Board, at: usize) -> Vec<usize> {
    let zone = &board.zones[at];
    let (outline, bbox) = (zone_outline_poly_set(zone), zone_outline_poly_set(zone).bbox(0));
    let first_vertex = |set: &ShapePolySet| set.cvertex_global(0).ok();
    let mut found = Vec::new();
    for (index, candidate) in board.zones.iter().enumerate() {
        if index == at || candidate.is_rule_area || candidate.is_teardrop_area() || !candidate.layers.and(zone.layers).any() {
            continue;
        }
        let other = zone_outline_poly_set(candidate);
        if !other.bbox(0).intersects(&bbox) {
            continue;
        }
        let contained = |set: &ShapePolySet, point: Option<V2>| set.total_vertices() > 0 && point.is_some_and(|p| set.contains(p, -1, 0, false));
        if outline.collide_shape(ShapeRef::PolySet(&other), 0, None, None) || contained(&outline, first_vertex(&other)) || contained(&other, first_vertex(&outline)) {
            found.push(index);
        }
    }
    found
}

fn priority_map(board: &Board, exclude: usize) -> PriorityMap {
    let mut by_priority = PriorityMap::new();
    for (index, zone) in board.zones.iter().enumerate() {
        if index != exclude && !zone.is_rule_area && !zone.is_teardrop_area() {
            by_priority.entry(zone.priority).or_default().push(index);
        }
    }
    by_priority
}

fn cascade(by_priority: &PriorityMap, from: u32, up: bool) -> (Vec<usize>, bool) {
    let mut result = Vec::new();
    let mut p = from;
    while let Some(zones) = by_priority.get(&p) {
        result.extend(zones);
        if up {
            if p == u32::MAX {
                return (result, false);
            }
            p += 1;
        } else {
            if p == 0 {
                return (result, false);
            }
            p -= 1;
        }
    }
    (result, true)
}

pub fn zone_priority_room(board: &Board, id: Kiid) -> (bool, bool) {
    let Some(at) = zone_of(board, id) else { return (false, false) };
    let zone = &board.zones[at];
    if zone.is_rule_area || zone.is_teardrop_area() {
        return (false, false);
    }
    let overlapping = overlapping_zones(board, at);
    (overlapping.iter().any(|&other| board.zones[other].priority > zone.priority), overlapping.iter().any(|&other| board.zones[other].priority < zone.priority))
}

fn move_priority(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let board = commit.design().pcb();
    let id = args.id("zone");
    let at = zone_of(board, id).ok_or_else(|| CommandError::argument("zone", format!("{id} is not a zone of the board")))?;
    let zone = &board.zones[at];
    if zone.is_rule_area || zone.is_teardrop_area() {
        return Err(CommandError::argument("zone", "a rule area or a teardrop has no priority order".to_string()));
    }
    let own = zone.priority;
    let overlapping = overlapping_zones(board, at);
    let priority = |index: usize| board.zones[index].priority;
    let mut changes: Vec<(usize, u32)> = Vec::new();
    match args.text("direction") {
        "top" => {
            let max_overlapping = overlapping.iter().map(|&other| priority(other)).fold(own, u32::max);
            if own < max_overlapping {
                let by_priority = priority_map(board, at);
                let (down, down_viable) = cascade(&by_priority, max_overlapping, false);
                let (up, up_viable) = if max_overlapping < u32::MAX { cascade(&by_priority, max_overlapping + 1, true) } else { (Vec::new(), false) };
                if down_viable || up_viable {
                    if down_viable && (!up_viable || down.len() <= up.len()) {
                        changes.push((at, max_overlapping));
                        changes.extend(down.into_iter().map(|z| (z, priority(z) - 1)));
                    } else {
                        changes.push((at, max_overlapping + 1));
                        changes.extend(up.into_iter().map(|z| (z, priority(z) + 1)));
                    }
                }
            }
        }
        "bottom" => {
            let min_overlapping = overlapping.iter().map(|&other| priority(other)).fold(own, u32::min);
            if own > min_overlapping {
                let by_priority = priority_map(board, at);
                let (up, up_viable) = cascade(&by_priority, min_overlapping, true);
                let (down, down_viable) = if min_overlapping > 0 { cascade(&by_priority, min_overlapping - 1, false) } else { (Vec::new(), false) };
                if up_viable || down_viable {
                    if up_viable && (!down_viable || up.len() <= down.len()) {
                        changes.push((at, min_overlapping));
                        changes.extend(up.into_iter().map(|z| (z, priority(z) + 1)));
                    } else {
                        changes.push((at, min_overlapping - 1));
                        changes.extend(down.into_iter().map(|z| (z, priority(z) - 1)));
                    }
                }
            }
        }
        "raise" => {
            let target = overlapping.iter().copied().filter(|&other| priority(other) > own).min_by_key(|&other| priority(other));
            if let Some(target) = target {
                if priority(target) < u32::MAX {
                    changes.push((at, priority(target) + 1));
                } else {
                    changes.extend([(at, u32::MAX), (target, own)]);
                }
            }
        }
        _ => {
            let target = overlapping.iter().copied().filter(|&other| priority(other) < own).max_by_key(|&other| priority(other));
            if let Some(target) = target {
                if priority(target) > 0 {
                    changes.push((at, priority(target) - 1));
                } else {
                    changes.extend([(at, 0), (target, own)]);
                }
            }
        }
    }
    let stale: Vec<String> = changes.iter().map(|&(index, _)| board.zones[index].uuid.to_string()).collect();
    let targets: Vec<(Kiid, u32)> = changes.iter().map(|&(index, value)| (board.zones[index].uuid, value)).collect();
    for (zone_id, value) in targets {
        commit.modify(DocId::Board, zone_id, |slot| {
            if let Item::Board(BoardItem::Zone(zone)) = slot {
                zone.priority = value;
            }
        })?;
    }
    commit.output(json!({ "changed": !stale.is_empty(), "needs_refill": stale }));
    Ok(())
}

fn unfill(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let board = commit.design().pcb();
    let ids: Vec<Kiid> = match args.opt_ids("zones") {
        Some(named) => named.iter().copied().filter(|&id| zone_of(board, id).is_some()).collect(),
        None => board.zones.iter().map(|zone| zone.uuid).collect(),
    };
    if args.opt_ids("zones").is_some() && ids.is_empty() {
        return Err(CommandError::argument("zones", "no zone is given".to_string()));
    }
    for id in ids {
        commit.modify(DocId::Board, id, |slot| {
            if let Item::Board(BoardItem::Zone(zone)) = slot {
                zone.un_fill();
            }
        })?;
    }
    Ok(())
}

fn fill_selected(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let Some((_, board)) = &commit.design().board else {
        return Err(CommandError::Refused("the project has no board".to_string()));
    };
    let indices: Vec<u32> = args.ids("zones").iter().filter_map(|&id| zone_of(board, id)).map(|at| at as u32).collect();
    if indices.is_empty() {
        return Err(CommandError::argument("zones", "no zone is given".to_string()));
    }
    fill_indices(commit, &indices)
}

fn fill_dirty(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let Some((_, board)) = &commit.design().board else {
        return Err(CommandError::Refused("the project has no board".to_string()));
    };
    let dirty = args.opt_ids("zones").unwrap_or_default();
    let indices: Vec<u32> = (0..board.zones.len() as u32).filter(|&at| !board.zones[at as usize].is_filled || dirty.contains(&board.zones[at as usize].uuid)).collect();
    fill_indices(commit, &indices)
}

fn fill_indices(commit: &mut Commit, indices: &[u32]) -> Result<(), CommandError> {
    let Some((path, board)) = &commit.design().board else {
        return Err(CommandError::Refused("the project has no board".to_string()));
    };
    let mut listed: Vec<Kiid> = indices.iter().map(|&at| board.zones[at as usize].uuid).collect();
    if !indices.is_empty() {
        crate::pcb::zone_fill::set_fill_memo_enabled(true);
        let mut filled = crate::pcb::board::Board::clone(board);
        let rules = commit.design().rules_source();
        let progress = crate::progress_reporter::ProgressReporter::new(1);
        let report = crate::pcb::zone_fill::fill_board_zones_subset_with_progress(&mut filled, path, commit.project_file().ok(), indices, &progress, rules.text, &rules.name);
        if let Some(message) = report.rules_refusal("the zones were not filled") {
            return Err(CommandError::Refused(message));
        }
        merge_filled(commit, &filled)?;
        if report.refill_converged {
            listed.retain(|zone| !report.refused.contains(zone));
        } else {
            listed.clear();
            commit.output(json!({ "warnings": ["Zone refill did not converge. Check the zone settings before saving."] }));
        }
        report_refused(commit, &filled, &report);
    }
    commit.output(json!({ "filled": listed.iter().map(Kiid::to_string).collect::<Vec<_>>() }));
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::Engine;
    use super::super::pcb_tests::{board, call};

    const ZONE_A: &str = "eeeeeeee-0000-4000-8000-0000000000a1";
    const ZONE_B: &str = "eeeeeeee-0000-4000-8000-0000000000b1";
    const ZONE_C: &str = "eeeeeeee-0000-4000-8000-0000000000c1";
    const F_CU: &str = "(layer \"F.Cu\")";

    fn square(uuid: &str, net: &str, layers: &str, origin: i32, size: i32, priority: u32) -> String {
        let (a, b) = (origin, origin + size);
        format!(
            "(zone (net \"{net}\") {layers} (uuid \"{uuid}\") (hatch edge 0.5) (priority {priority}) \
             (connect_pads (clearance 0.5)) (min_thickness 0.25) (fill (thermal_gap 0.5) (thermal_bridge_width 0.5)) \
             (polygon (pts (xy {a} {a}) (xy {b} {a}) (xy {b} {b}) (xy {a} {b}))))"
        )
    }

    fn zone<'a>(engine: &'a Engine, uuid: &str) -> &'a crate::pcb::zone::Zone {
        engine.design().pcb().zones.iter().find(|zone| zone.uuid.to_string() == uuid).unwrap()
    }

    fn stack(name: &str) -> Engine {
        let text = [square(ZONE_A, "N1", F_CU, 0, 20, 0), square(ZONE_B, "N2", F_CU, 5, 20, 1), square(ZONE_C, "N3", F_CU, 10, 20, 2)].join("\n");
        board(name, &text)
    }

    fn priorities(engine: &Engine) -> [u32; 3] {
        [ZONE_A, ZONE_B, ZONE_C].map(|id| zone(engine, id).priority)
    }

    fn move_priority(engine: &mut Engine, id: &str, direction: &str) {
        engine.apply_batch(&[call("zone.move_priority", json!({ "zone": id, "direction": direction }))]).unwrap();
    }

    #[test]
    fn merging_overlapping_zones_gives_one_outline_with_the_highest_priority() {
        let text = [square(ZONE_A, "N1", F_CU, 0, 10, 3), square(ZONE_B, "N1", F_CU, 5, 10, 7), square(ZONE_C, "N1", F_CU, 40, 10, 9)].join("\n");
        let mut engine = board("zone-merge", &text);
        engine.apply_batch(&[call("zone.merge", json!({ "ids": [ZONE_A, ZONE_B, ZONE_C] }))]).unwrap();
        let zones = &engine.design().pcb().zones;
        assert_eq!(zones.len(), 2);
        let merged = zone(&engine, ZONE_A);
        assert_eq!(merged.priority, 7);
        assert_eq!(merged.outline.len(), 1);
        assert_eq!(merged.outline[0].points.len(), 8);
        assert_eq!(zone(&engine, ZONE_C).priority, 9);
        engine.undo().unwrap();
        assert_eq!(engine.design().pcb().zones.len(), 3);
    }

    #[test]
    fn merging_refuses_zones_that_touch_only_at_a_corner() {
        let text = [square(ZONE_A, "N1", F_CU, 0, 10, 0), square(ZONE_B, "N1", F_CU, 10, 10, 0)].join("\n");
        let mut engine = board("zone-merge-corner", &text);
        assert!(engine.apply_batch(&[call("zone.merge", json!({ "ids": [ZONE_A, ZONE_B] }))]).is_err());
        assert_eq!(engine.design().pcb().zones.len(), 2);
    }

    #[test]
    fn the_priority_menu_can_raise_a_zone_under_a_higher_one_and_lower_a_zone_over_a_lower_one() {
        let engine = stack("zone-priority-room");
        let room = |id: &str| super::zone_priority_room(engine.design().pcb(), zone(&engine, id).uuid);
        assert_eq!([room(ZONE_A), room(ZONE_B), room(ZONE_C)], [(true, false), (true, true), (false, true)]);
        let lone = board("zone-priority-lone", &square(ZONE_A, "N1", F_CU, 0, 10, 4));
        assert_eq!(super::zone_priority_room(lone.design().pcb(), zone(&lone, ZONE_A).uuid), (false, false));
    }

    #[test]
    fn the_priority_actions_follow_kicad() {
        let mut engine = stack("zone-priority-top");
        move_priority(&mut engine, ZONE_A, "top");
        assert_eq!(priorities(&engine), [3, 1, 2]);
        let mut engine = stack("zone-priority-raise");
        move_priority(&mut engine, ZONE_A, "raise");
        assert_eq!(priorities(&engine), [2, 1, 2]);
        let mut engine = stack("zone-priority-lower");
        move_priority(&mut engine, ZONE_C, "lower");
        assert_eq!(priorities(&engine), [0, 1, 0]);
        let mut engine = stack("zone-priority-bottom");
        move_priority(&mut engine, ZONE_C, "bottom");
        assert_eq!(priorities(&engine), [1, 2, 0]);
        move_priority(&mut engine, ZONE_C, "bottom");
        assert_eq!(priorities(&engine), [1, 2, 0]);
    }

    #[test]
    fn duplicating_a_zone_moves_a_copy_on_the_same_layer_only() {
        let mut engine = board("zone-duplicate", &square(ZONE_A, "N1", F_CU, 0, 10, 0));
        engine.apply_batch(&[call("zone.duplicate", json!({ "zone": ZONE_A }))]).unwrap();
        engine.apply_batch(&[call("zone.duplicate", json!({ "zone": ZONE_A, "layers": ["B.Cu"] }))]).unwrap();
        let zones = &engine.design().pcb().zones;
        assert_eq!(zones.len(), 3);
        let (same, other) = (&zones[1], &zones[2]);
        assert_eq!(same.outline[0].points[0].x - zones[0].outline[0].points[0].x, 1_000_000);
        assert_eq!(other.outline[0].points, zones[0].outline[0].points);
        assert_eq!(other.layers, crate::pcb::layer::Lset::of(&[crate::pcb::layer::B_CU]));
        assert!(!other.is_filled);
    }

    #[test]
    fn fill_dirty_fills_the_unfilled_zones_and_the_listed_ones() {
        let text = [square(ZONE_A, "N1", F_CU, 0, 10, 0), square(ZONE_B, "N2", F_CU, 30, 10, 0), square(ZONE_C, "N3", F_CU, 60, 10, 0)].join("
");
        let mut engine = board("zone-fill-dirty", &text);
        engine.apply_batch(&[call("zone.fill_selected", json!({ "zones": [ZONE_A] }))]).unwrap();
        let applied = engine.apply_batch(&[call("zone.fill_dirty", json!({ "zones": [ZONE_A] }))]).unwrap();
        assert_eq!(applied.output[0]["filled"], json!([ZONE_A, ZONE_B, ZONE_C]), "a listed zone and every unfilled zone");
        assert!(zone(&engine, ZONE_B).is_filled && zone(&engine, ZONE_C).is_filled);
        let applied = engine.apply_batch(&[call("zone.fill_dirty", json!({ "zones": [ZONE_A] }))]).unwrap();
        assert_eq!(applied.output[0]["filled"], json!([ZONE_A]));
    }

    #[test]
    fn fill_dirty_without_a_list_fills_the_zones_that_a_change_made_stale_and_leaves_the_other_fill_alone() {
        let text = [square(ZONE_A, "N1", F_CU, 0, 10, 0), square(ZONE_B, "N2", F_CU, 30, 10, 0), square(ZONE_C, "N3", F_CU, 60, 10, 0)].join("\n");
        let mut engine = board("zone-fill-dirty-set", &text);
        let applied = engine.apply_batch(&[call("zone.fill_dirty", json!({}))]).unwrap();
        assert_eq!(applied.output[0]["filled"].as_array().unwrap().len(), 3, "new zones are dirty and unfilled");
        assert!(engine.dirty_zones().is_empty(), "the fill empties the dirty set");
        let applied = engine.apply_batch(&[call("zone.fill_dirty", json!({}))]).unwrap();
        assert_eq!(applied.output[0]["filled"], json!([]), "nothing is dirty");
        let before_a = zone(&engine, ZONE_A).clone();
        let before_c = zone(&engine, ZONE_C).clone();
        engine.apply_batch(&[call("board_item.move_exact", json!({ "ids": [ZONE_B], "dy": 1_000_000 }))]).unwrap();
        assert_eq!(engine.dirty_zones().iter().map(|id| id.to_string()).collect::<Vec<_>>(), [ZONE_B], "the changed zone is dirty");
        let applied = engine.apply_batch(&[call("zone.fill_dirty", json!({}))]).unwrap();
        assert_eq!(applied.output[0]["filled"], json!([ZONE_B]), "only the changed zone is filled");
        assert_eq!(zone(&engine, ZONE_A), &before_a, "the fill of an untouched zone is the same");
        assert_eq!(zone(&engine, ZONE_C), &before_c);
        assert!(engine.dirty_zones().is_empty(), "left over: {:?}", engine.dirty_zones());
        engine.apply_batch(&[call("board.add_track", json!({ "layer": "B.Cu", "start": [64_000_000, 65_000_000], "end": [66_000_000, 65_000_000], "width": 250_000 }))]).unwrap();
        assert!(engine.dirty_zones().is_empty(), "a track on a layer that no zone uses damages no zone");
        engine.apply_batch(&[call("board.add_track", json!({ "layer": "F.Cu", "start": [64_000_000, 65_000_000], "end": [66_000_000, 65_000_000], "width": 250_000 }))]).unwrap();
        assert_eq!(engine.dirty_zones().iter().map(|id| id.to_string()).collect::<Vec<_>>(), [ZONE_C], "a track on the layer of a zone damages the zone that its box touches and no other");
    }

    #[test]
    fn fill_selected_fills_only_the_given_zones_and_unfill_clears_them() {
        let text = [square(ZONE_A, "N1", F_CU, 0, 10, 0), square(ZONE_B, "N2", F_CU, 30, 10, 0)].join("\n");
        let mut engine = board("zone-fill-selected", &text);
        engine.apply_batch(&[call("zone.fill_selected", json!({ "zones": [ZONE_A] }))]).unwrap();
        assert!(zone(&engine, ZONE_A).is_filled && !zone(&engine, ZONE_B).is_filled);
        engine.apply_batch(&[call("zone.unfill", json!({}))]).unwrap();
        assert!(!zone(&engine, ZONE_A).is_filled);
    }
}
