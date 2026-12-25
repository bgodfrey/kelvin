#!/usr/bin/env python3
"""One-line breaks of the incremental DRC code, each one a claim that a check must catch.

    mutate.py list
    mutate.py apply NAME [ROOT]    edits the files under ROOT (default: the repo of this script); every anchor must match once
    mutate.py revert [ROOT]        git checkout of the files a mutation can touch

Run it on a scratch worktree, never on the branch you commit from.
"""
import subprocess
import sys
from pathlib import Path

DRC = "crates/engine/src/pcb/drc/incremental/"
PROVIDERS = "crates/engine/src/pcb/drc/"

MUTATIONS = {
    "reach-without-slack": [
        (DRC + "mod.rs", "const EXACT_REACH: i32 = 1_000_000;", "const EXACT_REACH: i32 = 0;"),
        (DRC + "mod.rs", "        .saturating_add(EXACT_REACH)\n", "        .saturating_sub(600)\n"),
    ],
    "renets-not-in-nets": [
        (DRC + "merge.rs", "        nets.insert(renet.was);\n        nets.insert(renet.now);\n", ""),
    ],
    "renets-not-in-boxes": [
        (DRC + "merge.rs", "        boxes.push(renet.bbox);\n", ""),
    ],
    "merge-not-sorted": [
        (DRC + "merge.rs", "        merged.sort_by_key(|noted| self.order(&noted.violation, expr).unwrap_or((noted.violation.provider, 0, i32::MIN, 0, 0)));\n", ""),
    ],
    "old-near-findings-not-reexamined": [
        (DRC + "merge.rs", "        near.extend(copper_units(base, expr, &zone_order));\n", ""),
    ],
    "nets-near-dropped": [
        (DRC + "merge.rs", "        nets.extend(nets_near(expr, &dirty, net_reach));\n", ""),
    ],
    "nets-closure-dropped": [
        (DRC + "merge.rs", "scope(noted.violation.provider) == Scope::Nets && plan.replaces(noted, expr)).flat_map", "scope(noted.violation.provider) == Scope::Nets && false).flat_map"),
    ],
    "layers-not-examined": [
        (DRC + "merge.rs", "near, nets, layers, zones: edit.zones.clone()", "near, nets, layers: Lset::default(), zones: edit.zones.clone()"),
    ],
    "renet-layers-dropped": [
        (DRC + "merge.rs", "        layers = layers.or(renet.layers);\n", ""),
    ],
    "zone-pair-key-flat": [
        (DRC + "merge.rs", "Some((violation.provider, 1, layer_of(violation)?, a, b))", "Some((violation.provider, 1, layer_of(violation)?, 0, 0))"),
    ],
    "footprint-children-not-changed": [
        (DRC + "diff.rs", "changes.take(ids(BoardRef::Footprint(footprint)), bbox, footprint.pads.iter().map(|pad| pad.net));", "changes.take(vec![footprint.uuid], bbox, footprint.pads.iter().map(|pad| pad.net));"),
    ],
    "renets-not-in-changed": [
        (DRC + "merge.rs", "        items.insert(renet.uuid);\n", ""),
    ],
    "hole-size-vias-first": [
        (DRC + "merge.rs", 'item_rank(expr.item_by_uuid(&uuid)?, name == "hole_size")', "item_rank(expr.item_by_uuid(&uuid)?, false)"),
    ],
    "item-rank-fields-last": [
        (DRC + "merge.rs", "ItemId::Field { footprint: f, field } => footprint(f, 0, field),", "ItemId::Field { footprint: f, field } => footprint(f, 9, field),"),
    ],
    "edge-primary-first": [
        (DRC + "merge.rs", '"edge_clearance" => violation.items.last().copied(),', '"edge_clearance" => violation.items.first().copied(),'),
    ],
    "edge-unit-only-changed": [
        (DRC + "merge.rs", "primary(violation).is_none_or(|uuid| self.changed.contains(&uuid) || expr.item_by_uuid(&uuid).is_none_or(|item| self.near.iter().any(|bbox| bbox.intersects(&expr.bounding_box(item)))))", "primary(violation).is_none_or(|uuid| self.changed.contains(&uuid))"),
    ],
    "reach-without-edge-clearance": [
        (DRC + "mod.rs", "        .max(worst(DrcConstraintType::EdgeClearance))\n", ""),
    ],
    "near-radius-zero": [
        (DRC + "merge.rs", "let mut near = near_region(&dirty, reach);", "let mut near = near_region(&dirty, 0);"),
    ],
    "near-radius-minus-1nm": [
        (DRC + "merge.rs", "let mut near = near_region(&dirty, reach);", "let mut near = near_region(&dirty, reach - 2 * EXACT_REACH - 1);"),
    ],
    "claimable-dropped": [
        ("crates/engine/src/pcb/drc/copper_clearance.rs", "if !test.run.engine.examines_near(|| track_bbox) && !claimable.iter().any(|pad: &Box2I| pad.intersects(&track_bbox)) {", "if !test.run.engine.examines_near(|| track_bbox) {"),
    ],
    "misc-outline-kept": [
        (DRC + "merge.rs", "violation.code == DrcCode::InvalidOutline\n", "false\n"),
    ],
    "misc-disabled-phase-last": [
        (DRC + "merge.rs", "DrcCode::DisabledLayerItem => 1,", "DrcCode::DisabledLayerItem => 6,"),
    ],
    "courtyard-pairs-by-index": [
        (DRC + "merge.rs", "let ranks = footprints.iter().map(|&footprint| self.footprint_rank[footprint]);", "let ranks = footprints.iter().map(|&footprint| footprint);"),
    ],
    "courtyard-examines-changed-a-only": [
        ("crates/engine/src/pcb/drc/courtyard_clearance.rs", "if !examined[a] && !examined[b] {", "if !examined[a] {"),
    ],
    "pairs-never-replaced": [
        (DRC + "merge.rs", "fn replaces(&self, noted: &Noted, expr: &ExprBoard) -> bool {\n        let violation = &noted.violation;\n        match scope(violation.provider) {\n            Scope::Pairs => self.diff_pair_examined(noted, expr),", "fn replaces(&self, noted: &Noted, expr: &ExprBoard) -> bool {\n        let violation = &noted.violation;\n        match scope(violation.provider) {\n            Scope::Pairs => false,"),
    ],
    "pairs-reach-dropped": [
        (DRC + "merge.rs", "|| pair_reach(self.diff_pair_boxes.get_or_init(|| diff_pair_boxes(expr)), pair).is_some_and(near)", ""),
    ],
    "pairs-one-key": [
        (DRC + "merge.rs", "Some((violation.provider, 0, net_p, net_n as usize, 0))", "Some((violation.provider, 0, 0, 0, 0))"),
    ],
    "refill-does-not-spread": [
        (DRC + "fills.rs", "        wanted.extend(spread);\n", ""),
    ],
    "far-net-not-refilled": [
        (DRC + "fills.rs", "    wanted.extend(joined_by_net(board, &edit.copper_nets));\n", ""),
    ],
    "courtyard-rules-local": [
        (DRC + "merge.rs", "reach.local && !reach.reads_other_copper(board)", "reach.local"),
    ],
    "refill-reach-without-reach": [
        (DRC + "fills.rs", "boxes.iter().map(|(bbox, layers)| (bbox.inflated_by(reach), *layers)).collect();", "boxes.iter().map(|(bbox, layers)| (*bbox, *layers)).collect();"),
    ],
    "reach-growth-not-a-fallback": [
        (DRC + "mod.rs", "    if ran.reach > base.reach {\n        return Ok(Err(Fallback::ReachGrows));\n    }\n", ""),
    ],
    "mask-dirty-ignored": [
        (PROVIDERS + "solder_mask.rs", "!carry.dirty.iter().any(|dirty| dirty.intersects(&reach))", "!carry.dirty.iter().any(|_| false)"),
    ],
    "mask-zone-change-ignored": [
        (PROVIDERS + "solder_mask.rs", "self.unchanged(zone.uuid(pcb)) && ", ""),
    ],
    "mask-events-replayed": [
        (PROVIDERS + "solder_mask.rs", "kept.quiet && ", ""),
    ],
    "mask-changed-record-kept": [
        (PROVIDERS + "solder_mask.rs", ".filter(|_| self.unchanged(uuid))", ""),
    ],
    "ratsnest-not-as-built": [
        (PROVIDERS + "job.rs", "connectivity.rebuild_ratsnest_as_built(&mut board);", "connectivity.rebuild_ratsnest(&mut board);"),
    ],
    "parity-netlist-only-in-full-runs": [
        (DRC + "mod.rs", "    drc.state.netlist = source.netlist.and_then(|netlist| netlist());\n", "    drc.state.netlist = source.netlist.filter(|_| narrowing.is_none()).and_then(|netlist| netlist());\n"),
    ],
    "parity-findings-kept-as-items": [
        (DRC + "merge.rs", '"track_width" | "via_diameter"', '"schematic_parity" | "track_width" | "via_diameter"'),
    ],
    "mixed-order-provider-merged": [
        (DRC + "merge.rs", "        if merged.iter().any(|noted| ordered.contains(&noted.violation.provider) && self.order(&noted.violation, expr).is_none()) {\n            return None;\n        }\n", ""),
    ],
}


def root_of(args):
    return Path(args[0]) if args else Path(__file__).resolve().parents[3]


def files_of():
    return sorted({file for edits in MUTATIONS.values() for file, _, _ in edits})


def apply(name, root):
    edits = MUTATIONS[name]
    texts = {}
    for file, old, new in edits:
        text = texts.get(file) or (root / file).read_text()
        if text.count(old) != 1:
            sys.exit(f"{name}: {file}: the anchor matches {text.count(old)} times, not once:\n{old}")
        texts[file] = text.replace(old, new)
    for file, text in texts.items():
        (root / file).write_text(text)


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    command, rest = sys.argv[1], sys.argv[2:]
    if command == "list":
        print("\n".join(MUTATIONS))
    elif command == "apply":
        apply(rest[0], root_of(rest[1:]))
    elif command == "revert":
        root = root_of(rest)
        subprocess.run(["git", "checkout", "--"] + files_of(), cwd=root, check=True)
    else:
        sys.exit(__doc__)


main()
