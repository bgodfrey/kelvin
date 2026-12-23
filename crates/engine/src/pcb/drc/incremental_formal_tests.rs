use std::path::PathBuf;

use serde_json::{Value, json};

use crate::core::Engine;
use crate::core::checks::DrcInput;
use crate::kiid::Kiid;
use crate::libeval::drc_rule::DrcConstraintType;
use crate::libeval::units::EdaUnits;
use crate::pcb::layer::F_CU;

use super::incremental::{Checked, Fallback, Taken, Wanted};
use super::incremental_tests::{Run, apply, corpus, in_order, incremental, reference, without_neck};

const HEAD: &str = "(kicad_pcb (version 20241229) (generator \"pcbnew\") (generator_version \"9.0\")\n  (general (thickness 1.6))\n  (paper \"A4\")\n  (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user))\n  (setup (pad_to_mask_clearance 0))\n  (net 0 \"\")\n  (net 1 \"A\")\n  (net 2 \"B\")\n";

pub(super) fn wanted() -> Wanted {
    Wanted { units: EdaUnits::Mm, report_all_track_errors: false, refill: true }
}

pub(super) fn synthetic(name: &str, items: &str) -> PathBuf {
    synthetic_on(name, HEAD, items)
}

fn synthetic_on(name: &str, head: &str, items: &str) -> PathBuf {
    let folder = crate::test_ref::scratch(&format!("formal-{name}"));
    let path = folder.join(format!("{name}.kicad_pcb"));
    std::fs::write(&path, format!("{head}{items})\n")).unwrap();
    let project = corpus("demos/pic_programmer", "pic_programmer").with_extension("kicad_pro");
    std::fs::copy(project, path.with_extension("kicad_pro")).unwrap();
    path
}

fn clearance_between(path: &PathBuf, a: &str, b: &str) -> i32 {
    let engine = Engine::open(path).unwrap();
    let (a, b) = (Kiid::parse(a).unwrap(), Kiid::parse(b).unwrap());
    let outcome = DrcInput::new(&engine)
        .unwrap()
        .check_after_edit(None, wanted(), None, |context, checker, _| match (context.board.item_by_uuid(&a), context.board.item_by_uuid(&b)) {
            (Some(first), Some(second)) => checker.eval_rules(context.board, DrcConstraintType::Clearance, Some(first), Some(second), F_CU).value.min(),
            _ => -1,
        })
        .unwrap();
    outcome.result
}

fn with_rules(path: &PathBuf, rules: &str) {
    std::fs::write(path.with_extension("kicad_dru"), rules).unwrap();
}

pub(super) fn moves(uuid: &str, dx: &str, dy: &str) -> Value {
    json!({ "command": "item.move", "args": { "ids": [format!("id:{uuid}")], "dx": dx, "dy": dy } })
}

pub(super) fn deletes(uuid: &str) -> Value {
    json!({ "command": "item.delete", "args": { "ids": [format!("id:{uuid}")] } })
}

pub(super) fn sets(uuid: &str, property: &str, value: Value) -> Value {
    json!({ "command": "item.set", "args": { "id": format!("id:{uuid}"), "property": property, "value": value } })
}

pub(super) fn differs(got: &Run, full: &Run) -> Option<String> {
    if got.listed != full.listed {
        let only_got: Vec<&String> = got.listed.0.iter().filter(|row| !full.listed.0.contains(row)).collect();
        let only_full: Vec<&String> = full.listed.0.iter().filter(|row| !got.listed.0.contains(row)).collect();
        return Some(format!("only incremental {only_got:#?}; only full {only_full:#?}; summaries {} / {}", got.listed.1, full.listed.1));
    }
    let (merged, exact) = (in_order(&got.markers, &got.board), in_order(&full.markers, &full.board));
    (merged != exact).then(|| format!("misordered {merged:#?} / {exact:#?}"))
}

pub(super) struct Step {
    pub(super) taken: Taken,
    pub(super) difference: Option<String>,
    pub(super) markers: usize,
    pub(super) order: Vec<String>,
}

pub(super) fn walk_edits(path: &PathBuf, edits: &[Value], wanted: Wanted) -> Vec<Step> {
    let mut engine = Engine::open(path).unwrap();
    let (_, first, _) = incremental(&engine, wanted, None);
    let mut base: Checked = first;
    let mut steps = Vec::new();
    for (index, edit) in edits.iter().enumerate() {
        match edit.as_str() {
            Some("undo") => drop(engine.undo().expect("the history has an entry")),
            Some("redo") => drop(engine.redo().expect("an entry was undone")),
            _ => apply(&mut engine, edit.clone()).unwrap_or_else(|error| panic!("edit {index} {edit}: {error}")),
        }
        let (got, checked, taken) = incremental(&engine, wanted, Some(&base));
        let full = reference(&engine, wanted);
        steps.push(Step { taken, difference: differs(&got, &full), markers: full.listed.0.len(), order: in_order(&full.markers, &full.board) });
        base = checked;
    }
    steps
}

fn agree(about: &str, path: &PathBuf, edits: &[Value]) -> Vec<Step> {
    agree_with(about, path, edits, wanted())
}

fn agree_with(about: &str, path: &PathBuf, edits: &[Value], wanted: Wanted) -> Vec<Step> {
    let steps = walk_edits(path, edits, wanted);
    eprintln!("{about}: {:?}", steps.iter().map(|step| (step.taken, step.markers)).collect::<Vec<_>>());
    for (index, step) in steps.iter().enumerate() {
        assert!(step.difference.is_none(), "{about}, edit {index} {}: {:?}: {}", edits[index], step.taken, step.difference.as_deref().unwrap_or_default());
    }
    steps
}

const ZONE: &str = "  (zone (net 1) (net_name \"A\") (layer \"F.Cu\") (uuid \"cccccccc-0000-4000-8000-0000000000a1\") (hatch edge 0.5)\n    (connect_pads (clearance 0.5)) (min_thickness 0.25) (filled_areas_thickness no)\n    (fill yes (thermal_gap 0.5) (thermal_bridge_width 0.5))\n    (polygon (pts (xy 95 95) (xy 115 95) (xy 115 115) (xy 95 115))))\n";
const OUTLINE: &str = "  (gr_rect (start 90 90) (end 190 140) (stroke (width 0.1) (type default)) (fill no) (layer \"Edge.Cuts\") (uuid \"cccccccc-0000-4000-8000-0000000000a0\"))\n";
const PAD_FOOTPRINT: &str = "  (footprint \"X\" (layer \"F.Cu\") (uuid \"cccccccc-0000-4000-8000-0000000000f1\") (at 180 100)\n    (property \"Reference\" \"J1\" (at 0 -3 0) (layer \"F.SilkS\") (uuid \"cccccccc-0000-4000-8000-0000000000f2\") (effects (font (size 1 1) (thickness 0.15))))\n    (pad \"1\" smd rect (at 0 0) (size 2 2) (layers \"F.Cu\" \"F.Mask\") (net 1 \"A\") (uuid \"cccccccc-0000-4000-8000-0000000000f3\"))\n  )\n";
const CHAIN: [&str; 2] = [
    "  (segment (start 100 100) (end 140 100) (width 0.25) (layer \"F.Cu\") (net 1) (uuid \"cccccccc-0000-4000-8000-0000000000b1\"))\n",
    "  (segment (start 140 100) (end 180 100) (width 0.25) (layer \"F.Cu\") (net 1) (uuid \"cccccccc-0000-4000-8000-0000000000b2\"))\n",
];

#[test]
#[ignore = "release: locality of the zone fill, a zone kept alive only by a pad 65 mm away through a chain of tracks"]
fn a_zone_kept_by_a_far_pad_through_a_track_chain_loses_its_fill_when_the_pad_goes() {
    let items = format!("{OUTLINE}{ZONE}{}{}{PAD_FOOTPRINT}", CHAIN[0], CHAIN[1]);
    let path = synthetic("chain-anchor", &items);
    let edits = [deletes("cccccccc-0000-4000-8000-0000000000f1")];
    agree("pad deleted", &path, &edits);
    let path = synthetic("chain-middle", &items);
    let edits = [deletes("cccccccc-0000-4000-8000-0000000000b2")];
    agree("chain track deleted", &path, &edits);
}

#[test]
fn pins_a_bug_an_island_loses_its_fill_when_a_far_track_of_its_net_goes() {
    let divider = "  (segment (start 105 94) (end 105 116) (width 0.25) (layer \"F.Cu\") (net 2) (uuid \"cccccccc-0000-4000-8000-0000000000b3\"))\n";
    let near = PAD_FOOTPRINT.replace("180 100", "100 105").replace("J1", "J2").replace("0000000000f", "0000000000e");
    let first = CHAIN[0].replace("100 100", "110 100");
    let path = synthetic("far-track-island", &format!("{OUTLINE}{ZONE}{divider}{near}{first}{}{PAD_FOOTPRINT}", CHAIN[1]));
    let steps = agree("the track that joins the right island to its pad", &path, &[deletes("cccccccc-0000-4000-8000-0000000000b2")]);
    assert!(matches!(steps[0].taken, Taken::Updated { refilled: 1, .. }), "{:?}", steps[0].taken);
}

#[test]
fn pins_a_bug_a_rule_about_the_courtyard_of_another_part_follows_that_part() {
    let head = HEAD.replace("(25 \"Edge.Cuts\" user)", "(31 \"F.CrtYd\" user) (25 \"Edge.Cuts\" user)");
    let courtyard = "    (fp_rect (start -3 -3) (end 3 3) (stroke (width 0.05) (type default)) (fill no) (layer \"F.CrtYd\") (uuid \"cccccccc-0000-4000-8000-0000000000f4\"))\n  )\n";
    let part = PAD_FOOTPRINT.replace("\n  )\n", &format!("\n{courtyard}"));
    let via = "  (via (at 182.2 100) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net 2) (uuid \"cccccccc-0000-4000-8000-0000000000d1\"))\n";
    let path = synthetic_on("courtyard-rule", &head, &format!("{OUTLINE}{part}{via}"));
    with_rules(&path, "(version 1)\n(rule \"no via in the part\" (constraint disallow via) (condition \"A.insideCourtyard('J1')\"))\n");
    let found = |step: &Step| step.order.iter().filter(|row| row.contains("AllowedItems")).count();
    let steps = agree("the part moves off the via and comes back, then goes", &path, &[moves("cccccccc-0000-4000-8000-0000000000f1", "-20mm", "0mm"), moves("cccccccc-0000-4000-8000-0000000000f1", "20mm", "0mm"), deletes("cccccccc-0000-4000-8000-0000000000f1")]);
    assert_eq!(steps.iter().map(found).collect::<Vec<_>>(), [0, 1, 0]);
}

fn free_pad_items(first: usize) -> String {
    let tracks = [
        "  (segment (start 90 100) (end 100.5 100) (width 0.25) (layer \"F.Cu\") (net 1) (uuid \"dddddddd-0000-4000-8000-000000000001\"))\n",
        "  (segment (start 130 100) (end 119.5 100) (width 0.25) (layer \"F.Cu\") (net 2) (uuid \"dddddddd-0000-4000-8000-000000000002\"))\n",
    ];
    let pad = "  (footprint \"X\" (layer \"F.Cu\") (uuid \"dddddddd-0000-4000-8000-0000000000f1\") (at 110 100)\n    (property \"Reference\" \"J1\" (at 0 -12 0) (layer \"F.SilkS\") (uuid \"dddddddd-0000-4000-8000-0000000000f2\") (effects (font (size 1 1) (thickness 0.15))))\n    (pad \"1\" thru_hole circle (at 0 0) (size 20 20) (drill 0.8) (layers \"*.Cu\" \"*.Mask\") (net 3 \"unconnected-(J1-Pad1)\") (pintype \"free\") (uuid \"dddddddd-0000-4000-8000-0000000000f3\"))\n  )\n";
    let order = if first == 0 { [tracks[0], tracks[1]] } else { [tracks[1], tracks[0]] };
    format!("  (net 3 \"unconnected-(J1-Pad1)\")\n{OUTLINE}{pad}{}{}", order[0], order[1])
}

#[test]
#[ignore = "release: locality of the free pad claim, two tracks 20 mm apart on one 20 mm free pad"]
fn the_second_track_on_a_big_free_pad_is_flagged_in_either_order_after_the_first_changes() {
    for first in 0..2 {
        let path = synthetic(&format!("free-pad-{first}"), &free_pad_items(first));
        let (a, b) = ("dddddddd-0000-4000-8000-000000000001", "dddddddd-0000-4000-8000-000000000002");
        let edits = [moves(a, "0mm", "0.05mm"), sets(a, "Net", json!("B")), sets(a, "Net", json!("A")), deletes(a), sets(b, "Net", json!("A")), moves(b, "0mm", "-0.05mm")];
        agree(&format!("free pad, first {first}"), &path, &edits);
    }
}

const EPSILON: i32 = 500;
const WIDE_RULE: &str = "(version 1)\n(rule \"wide\" (constraint clearance (min 3mm)))\n";

fn two_tracks() -> String {
    let track = |n: u32, y: f64, net: u32| format!("  (segment (start 100 {y}) (end 130 {y}) (width 0.25) (layer \"F.Cu\") (net {net}) (uuid \"ffffffff-0000-4000-8000-00000000000{n}\"))\n");
    format!("{OUTLINE}{}{}", track(1, 100.0, 1), track(2, 125.0, 2))
}

#[test]
#[ignore = "release: the radius of the near scope is tight: a rule of 3 mm is the largest clearance, a violation needs a gap under 3 mm minus the 500 nm epsilon, the probe track goes to that gap plus and minus 1 nm"]
fn a_track_at_the_largest_clearance_gives_a_finding_only_below_it_and_the_update_sees_it() {
    let path = synthetic("wide-clearance", &two_tracks());
    with_rules(&path, WIDE_RULE);
    let probe = "ffffffff-0000-4000-8000-000000000002";
    let anchor = "ffffffff-0000-4000-8000-000000000001";
    assert_eq!(clearance_between(&path, anchor, probe), 3_000_000, "the rule sets the clearance of the pair");
    let width = 250_000;
    let mut at = 25_000_000 - 0;
    let mut edits = Vec::new();
    let mut expected = Vec::new();
    for gap in [3_000_001, 2_999_501, 2_999_500, 2_999_499, 2_999_501, 2_999_499, 2_999_500, 2_000_000] {
        let target = 100_000_000 + width + gap;
        let now = 125_000_000;
        let delta = target - if edits.is_empty() { now } else { at };
        at = target;
        edits.push(moves(probe, "0mm", &format!("{}mm", f64::from(delta) / 1e6)));
        expected.push(usize::from(gap < 3_000_000 - EPSILON));
    }
    let steps = agree("probe at the 3 mm clearance", &path, &edits);
    let seen: Vec<usize> = steps.iter().map(|step| step.markers - steps[0].markers).collect();
    assert_eq!(seen, expected, "one clearance finding exactly when the gap is below the 3 mm clearance minus the 500 nm epsilon: {:?}", steps.iter().map(|step| step.taken).collect::<Vec<_>>());
}

#[test]
#[ignore = "release: two unnetted tracks take the net of a pad 80 mm away; when the pad goes they lose it, and a track of that net beside their far end starts to clear them"]
fn tracks_that_lose_their_net_with_a_far_pad_start_to_violate_a_neighbour_of_that_net() {
    let chain = [
        "  (segment (start 100 100) (end 140 100) (width 0.25) (layer \"F.Cu\") (net 0) (uuid \"ffffffff-0000-4000-8000-0000000000c1\"))\n",
        "  (segment (start 140 100) (end 180 100) (width 0.25) (layer \"F.Cu\") (net 0) (uuid \"ffffffff-0000-4000-8000-0000000000c2\"))\n",
    ];
    let neighbour = "  (segment (start 100 100.35) (end 105 100.35) (width 0.25) (layer \"F.Cu\") (net 1) (uuid \"ffffffff-0000-4000-8000-0000000000c3\"))\n";
    let path = synthetic("renet-chain", &format!("{OUTLINE}{}{}{neighbour}{PAD_FOOTPRINT}", chain[0], chain[1]));
    with_rules(&path, WIDE_RULE);
    let edits = [deletes("cccccccc-0000-4000-8000-0000000000f1")];
    agree("pad deleted", &path, &edits);
}

fn pad_footprint(n: u32, at: (u32, u32), net: (u32, &str)) -> String {
    let id = |part: u32| format!("eeeeeeee-0000-4000-8000-0000000{n:02}{part:03}");
    format!(
        "  (footprint \"X\" (layer \"F.Cu\") (uuid \"{}\") (at {} {})\n    (property \"Reference\" \"J{n}\" (at 0 -3 0) (layer \"F.SilkS\") (uuid \"{}\") (effects (font (size 1 1) (thickness 0.15))))\n    (pad \"1\" smd rect (at 0 0) (size 2 2) (layers \"F.Cu\" \"F.Mask\") (net {} \"{}\") (uuid \"{}\"))\n  )\n",
        id(1),
        at.0,
        at.1,
        id(2),
        net.0,
        net.1,
        id(3)
    )
}

#[test]
#[ignore = "release: the merge keeps a narrow-connection finding of an untouched net and puts it after the unconnected-items finding that the whole-board provider reports again"]
fn a_kept_narrow_connection_finding_is_listed_after_the_fresh_unconnected_items_finding() {
    let neck = "  (segment (start 100 100) (end 120 100) (width 0.25) (layer \"F.Cu\") (net 1) (uuid \"eeeeeeee-0000-4000-8000-000000000a01\"))\n";
    let lone = "  (segment (start 150 130) (end 160 130) (width 0.25) (layer \"F.Cu\") (net 3) (uuid \"eeeeeeee-0000-4000-8000-000000000a02\"))\n";
    let items = format!("  (net 3 \"C\")\n{OUTLINE}{}{}{}{}{neck}{lone}", pad_footprint(1, (100, 100), (1, "A")), pad_footprint(2, (120, 100), (1, "A")), pad_footprint(3, (100, 120), (2, "B")), pad_footprint(4, (120, 120), (2, "B")));
    let path = synthetic("kept-neck", &items);
    with_rules(&path, "(version 1)\n(rule \"neck\" (constraint connection_width (min 0.5mm)))\n");
    let edits = [moves("eeeeeeee-0000-4000-8000-000000000a02", "0mm", "0.05mm"), moves("eeeeeeee-0000-4000-8000-000000000a02", "0mm", "-0.05mm")];
    let steps = agree("a far lone track moves", &path, &edits);
    assert!(steps.iter().all(|step| matches!(step.taken, Taken::Updated { .. })), "{:?}", steps.iter().map(|step| step.taken).collect::<Vec<_>>());
    for step in &steps {
        let position = |code: &str| step.order.iter().position(|row| row.starts_with(code));
        let (unconnected, narrow) = (position("UnconnectedItems"), position("ConnectionWidth"));
        assert!(unconnected.is_some() && narrow.is_some() && unconnected < narrow, "{:#?}", step.order);
    }
}

#[test]
#[ignore = "release: a netless track takes net A when a track of A is moved onto it, and the new net-A rule against a net-B track at its far end must be found although the moved track is 20 mm away"]
fn a_track_that_takes_a_net_from_a_touching_track_is_examined_against_its_far_neighbour() {
    let neighbour = "  (segment (start 120 103) (end 140 103) (width 0.25) (layer \"F.Cu\") (net 2) (uuid \"ffffffff-0000-4000-8000-0000000000a1\"))\n";
    let mover = "  (segment (start 100 110) (end 100 105) (width 0.25) (layer \"F.Cu\") (net 1) (uuid \"ffffffff-0000-4000-8000-0000000000b3\"))\n";
    let chain = "  (segment (start 100 100) (end 140 100) (width 0.25) (layer \"F.Cu\") (net 0) (uuid \"ffffffff-0000-4000-8000-0000000000c2\"))\n";
    let path = synthetic("renet-far-neighbour", &format!("{OUTLINE}{neighbour}{mover}{chain}"));
    with_rules(&path, "(version 1)\n(rule \"ab\" (constraint clearance (min 3mm)) (condition \"A.NetName == 'A' && B.NetName == 'B'\"))\n(rule \"ba\" (constraint clearance (min 3mm)) (condition \"A.NetName == 'B' && B.NetName == 'A'\"))\n");
    let edits = [moves("ffffffff-0000-4000-8000-0000000000b3", "0mm", "-5mm")];
    let steps = agree("the mover touches the chain", &path, &edits);
    assert!(matches!(steps[0].taken, Taken::Updated { .. }), "{:?}", steps[0].taken);
    assert!(steps[0].order.iter().any(|row| row.starts_with("Clearance")), "{:#?}", steps[0].order);
}

#[test]
#[ignore = "release: a narrow-connection finding of net A lists a net B track beside the neck, so an edit of any net B track replaces it, and only net B is examined again"]
fn a_narrow_connection_finding_that_lists_another_nets_track_survives_an_edit_of_that_net() {
    let far = "5fd40a5e-8558-46fc-9321-fcda035db40b";
    for (about, edit) in [("far net B track deleted", deletes(far)), ("far net B track moved", moves(far, "0.05mm", "0mm")), ("far net B track widened", sets(far, "Width", json!(900_000)))] {
        let path = corpus("qa/data/pcbnew", "connection_width_rules");
        let text = without_neck(&std::fs::read_to_string(&path).unwrap(), "(net 4)");
        let neck = "  (segment (start 112.5474 77.5716) (end 106.1212 77.5716) (width 0.25) (layer \"F.Cu\") (net 1)";
        let beside = "  (segment (start 112.5474 77.8316) (end 106.1212 77.8316) (width 0.25) (layer \"F.Cu\") (net 2) (tstamp ffffffff-0000-4000-8000-000000000199))\n";
        let at = text.find(neck).expect("the corpus board has the neck track");
        let end = at + text[at..].find('\n').unwrap() + 1;
        std::fs::write(&path, format!("{}{beside}{}", &text[..end], &text[end..])).unwrap();
        let steps = agree(about, &path, &[edit]);
        assert!(matches!(steps[0].taken, Taken::Updated { .. }), "{:?}", steps[0].taken);
        assert!(steps[0].order.iter().any(|row| row.starts_with("ConnectionWidth")), "{:#?}", steps[0].order);
    }
}

#[test]
#[ignore = "release: a zone is refilled for a track of another net that comes within its clearance from outside its outline, where the track's own box does not meet the outline"]
fn a_zone_is_refilled_for_a_track_of_another_net_that_comes_within_its_clearance_from_outside() {
    let anchor = "  (segment (start 100 105) (end 110 105) (width 0.25) (layer \"F.Cu\") (net 1) (uuid \"cccccccc-0000-4000-8000-0000000000c1\"))\n";
    let outside = "  (segment (start 96 130) (end 114 130) (width 0.25) (layer \"F.Cu\") (net 2) (uuid \"cccccccc-0000-4000-8000-0000000000c2\"))\n";
    let path = synthetic("outside-track", &format!("{OUTLINE}{ZONE}{anchor}{outside}"));
    let steps = agree("track moved beside the outline", &path, &[moves("cccccccc-0000-4000-8000-0000000000c2", "0mm", "-35.225mm")]);
    assert!(matches!(steps[0].taken, Taken::Updated { refilled: 1, .. }), "{:?}", steps[0].taken);
}

#[test]
#[ignore = "release: a copper sliver finding goes with the copper polygon that holds it and stays when another polygon on its layer changes"]
fn a_copper_sliver_finding_goes_with_its_polygon_and_stays_with_the_others() {
    let (sliver, other) = ("ceafb5a5-949b-47d2-af13-6d5cb962e056", "53555c8c-8370-4dd2-82cd-fb5fcf7d0670");
    let base = reference(&Engine::open(&corpus("qa/data/pcbnew", "sliver")).unwrap(), wanted());
    assert!(base.listed.0.iter().any(|row| row.contains("CopperSliver")), "the corpus board has a sliver finding, or the test proves nothing");
    for (about, edit, remains) in [("sliver polygon deleted", deletes(sliver), false), ("other polygon moved", moves(other, "0.5mm", "0mm"), true), ("sliver polygon moved", moves(sliver, "0mm", "0.5mm"), true)] {
        let steps = agree(about, &corpus("qa/data/pcbnew", "sliver"), &[edit]);
        assert!(matches!(steps[0].taken, Taken::Updated { .. }), "{about}: {:?}", steps[0].taken);
        assert_eq!(steps[0].order.iter().any(|row| row.starts_with("CopperSliver")), remains, "{about}: {:#?}", steps[0].order);
    }
}

fn flash_id(n: u32) -> String {
    format!("11111111-0000-4000-8000-{n:012}")
}

fn flash_zone(n: u32, net: u32, priority: u32, solid: bool, layer: &str, [left, top, right, bottom]: [f64; 4]) -> String {
    let name = if net == 1 { "A" } else { "B" };
    let connect = if solid { "yes (clearance 0.5)" } else { "(clearance 0.5)" };
    format!(
        "  (zone (net {net}) (net_name \"{name}\") (layer \"{layer}\") (uuid \"{}\") (hatch edge 0.5) (priority {priority}) (connect_pads {connect}) (min_thickness 0.25) (filled_areas_thickness no) (fill yes (thermal_gap 0.5) (thermal_bridge_width 0.5))\n    (polygon (pts (xy {left} {top}) (xy {right} {top}) (xy {right} {bottom}) (xy {left} {bottom}))))\n",
        flash_id(n)
    )
}

fn flash_rule_area(n: u32, [left, top, right, bottom]: [f64; 4]) -> String {
    format!(
        "  (zone (net 0) (net_name \"\") (layer \"F.Cu\") (uuid \"{}\") (hatch edge 0.5) (connect_pads (clearance 0)) (min_thickness 0.25) (filled_areas_thickness no) (keepout (tracks allowed) (vias allowed) (pads allowed) (copperpour allowed) (footprints allowed)) (fill (thermal_gap 0.5) (thermal_bridge_width 0.5))\n    (polygon (pts (xy {left} {top}) (xy {right} {top}) (xy {right} {bottom}) (xy {left} {bottom}))))\n",
        flash_id(n)
    )
}

fn flash_via(n: u32, at: (f64, f64), drill: f64, net: u32) -> String {
    format!("  (via (at {} {}) (size 0.8) (drill {drill}) (layers \"F.Cu\" \"B.Cu\") (remove_unused_layers) (net {net}) (uuid \"{}\"))\n", at.0, at.1, flash_id(n))
}

fn flash_pad(n: u32, at: (f64, f64)) -> String {
    format!(
        "  (footprint \"X\" (layer \"F.Cu\") (uuid \"{}\") (at {} {})\n    (property \"Reference\" \"J1\" (at 0 -3 0) (layer \"F.SilkS\") (uuid \"{}\") (effects (font (size 1 1) (thickness 0.15))))\n    (pad \"1\" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers \"*.Cu\" \"*.Mask\") (remove_unused_layers) (net 1 \"A\") (uuid \"{}\"))\n  )\n",
        flash_id(n),
        at.0,
        at.1,
        flash_id(n + 1),
        flash_id(n + 2)
    )
}

fn flash_track(n: u32, from: (f64, f64), to: (f64, f64), layer: &str) -> String {
    format!("  (segment (start {} {}) (end {} {}) (width 0.25) (layer \"{layer}\") (net 2) (uuid \"{}\"))\n", from.0, from.1, to.0, to.1, flash_id(n))
}

const FLASH_VIA: u32 = 11;
const FLASH_PAD_FOOTPRINT: u32 = 20;
const FLASH_PAD: u32 = 22;
const FLASH_BOARD: [f64; 4] = [95.0, 95.0, 115.0, 115.0];
const FLASH_RULES: &str = "(version 1)\n(rule \"tight\" (constraint clearance (min 0.2mm)))\n";

fn flash_board(extra: &str) -> String {
    flash_board_with(0, extra)
}

fn flash_board_with(priority: u32, extra: &str) -> String {
    format!("{OUTLINE}{}{}{}{}{}{extra}", flash_zone(1, 1, priority, false, "F.Cu", FLASH_BOARD), flash_via(FLASH_VIA, (100.0, 100.0), 0.4, 1), flash_pad(FLASH_PAD_FOOTPRINT, (110.0, 110.0)), flash_track(31, (100.6, 100.0), (104.0, 100.0), "F.Cu"), flash_track(32, (111.025, 110.0), (114.0, 110.0), "F.Cu"))
}

fn clearances_of(rows: &[String], item: u32) -> usize {
    let uuid = flash_id(item);
    rows.iter().filter(|row| row.starts_with("Clearance") && row.contains(&uuid)).count()
}

fn flash_rows(path: &PathBuf) -> Vec<String> {
    let full = reference(&Engine::open(path).unwrap(), wanted());
    in_order(&full.markers, &full.board)
}

fn flashing(name: &str, items: &str, edits: &[Value], expected: &[(usize, usize)], updated: bool) {
    let path = synthetic(name, items);
    with_rules(&path, FLASH_RULES);
    let counts = |rows: &[String]| (clearances_of(rows, FLASH_VIA), clearances_of(rows, FLASH_PAD));
    let initial = counts(&flash_rows(&path));
    let steps = agree(name, &path, edits);
    eprintln!("{name}: {initial:?} then {:?}", steps.iter().map(|step| (counts(&step.order), step.taken)).collect::<Vec<_>>());
    assert_eq!(initial, expected[0], "{name}: the board before the first edit");
    for (index, step) in steps.iter().enumerate() {
        let taken = if updated { matches!(step.taken, Taken::Updated { .. }) } else { matches!(step.taken, Taken::Full(Fallback::BoardWide)) };
        assert!(taken, "{name}, edit {index}: {:?}", step.taken);
        assert_eq!(counts(&step.order), expected[index + 1], "{name}, edit {index} {}: findings of the via and of the pad", edits[index]);
    }
}

#[test]
#[ignore = "release: a via and a plated pad are flashed on a layer only by a zone of their net, so the zone's net decides their copper there"]
fn flashing_a_via_and_a_pad_gain_and_lose_their_copper_when_the_net_of_the_zone_changes() {
    let zone = flash_id(1);
    flashing("flash-net", &flash_board(""), &[sets(&zone, "Net", json!("B")), sets(&zone, "Net", json!("A"))], &[(1, 1), (0, 0), (1, 1)], true);
}

#[test]
#[ignore = "release: a higher priority zone of another net over a via takes away the zone connection of the via, and the pad beside it keeps it"]
fn flashing_a_via_loses_its_copper_when_a_zone_of_another_net_over_it_gets_the_higher_priority() {
    let (cover, board) = (flash_id(2), flash_id(1));
    let items = flash_board_with(1, &flash_zone(2, 2, 0, false, "F.Cu", [98.0, 98.0, 102.0, 102.0]));
    let edits = [sets(&cover, "Priority", json!(2)), sets(&cover, "Priority", json!(0)), sets(&cover, "Priority", json!(2)), sets(&board, "Priority", json!(3))];
    flashing("flash-priority", &items, &edits, &[(1, 1), (0, 1), (1, 1), (0, 1), (1, 1)], true);
}

#[test]
#[ignore = "release: a pour keepout over a pad takes away its zone connection, and lifting the keepout gives it back"]
fn flashing_a_pad_loses_its_copper_while_a_pour_keepout_covers_it() {
    let area = flash_id(41);
    let items = flash_board(&flash_rule_area(41, [108.0, 108.0, 112.0, 112.0]));
    let edits = [sets(&area, "Keep Out Zone Fills", json!(true)), sets(&area, "Keep Out Zone Fills", json!(false))];
    flashing("flash-keepout", &items, &edits, &[(1, 1), (1, 0), (1, 1)], false);
}

#[test]
#[ignore = "release: the zone that covers a via moves away and back, so the old and the new box of the zone both decide"]
fn flashing_a_via_follows_a_zone_of_another_net_that_moves_off_it_and_back() {
    let cover = flash_id(2);
    let items = flash_board(&flash_zone(2, 2, 1, false, "F.Cu", [98.0, 98.0, 102.0, 102.0]));
    let edits = [moves(&cover, "0mm", "25mm"), moves(&cover, "0mm", "-25mm")];
    flashing("flash-moves", &items, &edits, &[(0, 1), (1, 1), (0, 1)], true);
}

#[test]
#[ignore = "release: deleting the zone that covers a via changes the zone count and gives the via its copper"]
fn flashing_a_via_gains_its_copper_when_the_zone_of_another_net_over_it_is_deleted() {
    let items = flash_board(&flash_zone(2, 2, 1, false, "F.Cu", [98.0, 98.0, 102.0, 102.0]));
    flashing("flash-delete", &items, &[deletes(&flash_id(2))], &[(0, 1), (1, 1)], true);
}

#[test]
#[ignore = "release: a via without a net takes the net of a track that now touches it, so its zone connection on the other side changes although the via itself is unchanged"]
fn flashing_a_via_takes_a_net_from_a_track_that_touches_it_and_is_flashed_by_the_zone_on_the_back() {
    let (track, via) = (flash_id(51), flash_via(FLASH_VIA, (100.0, 100.0), 0.4, 0));
    let items = format!(
        "{OUTLINE}{}{via}{}{}{}",
        flash_zone(1, 1, 0, false, "B.Cu", FLASH_BOARD),
        "  (segment (start 103 100) (end 108 100) (width 0.25) (layer \"F.Cu\") (net 1) (uuid \"11111111-0000-4000-8000-000000000051\"))\n",
        flash_track(52, (100.6, 100.0), (104.0, 100.0), "B.Cu"),
        ""
    );
    flashing("flash-touch", &items, &[moves(&track, "-2.8mm", "0mm"), moves(&track, "2.8mm", "0mm")], &[(0, 0), (1, 0), (1, 0)], true);
}

fn show(about: &str, value: &dyn std::fmt::Debug) {
    eprintln!("{about}: {value:?}");
}

fn item_id(n: u32) -> String {
    format!("22222222-0000-4000-8000-{n:012}")
}

fn item_numbers(row: &str) -> Vec<u32> {
    let mark = "22222222-0000-4000-8000-";
    row.match_indices(mark).filter_map(|(at, _)| row[at + mark.len()..].get(..12)?.parse().ok()).collect()
}

fn coded(order: &[String], code: &str) -> Vec<Vec<u32>> {
    order.iter().filter(|row| row.starts_with(&format!("{code} "))).map(|row| item_numbers(row)).collect()
}

fn all_updated(about: &str, steps: &[Step]) {
    for (index, step) in steps.iter().enumerate() {
        assert!(matches!(step.taken, Taken::Updated { .. }), "{about}, edit {index}: {:?}", step.taken);
    }
}

fn item_track(n: u32, y: f64, net: u32, width: f64, length: f64) -> String {
    format!("  (segment (start 100 {y}) (end {} {y}) (width {width}) (layer \"F.Cu\") (net {net}) (uuid \"{}\"))\n", 100.0 + length, item_id(n))
}

const TRACK_RULES: &str = "(version 1)\n(rule \"w\" (constraint track_width (min 0.25mm)))\n(rule \"len\" (constraint track_segment_length (min 3mm)))\n(rule \"b\" (condition \"A.NetName == 'B'\") (constraint track_width (min 0.5mm)))\n";

#[test]
#[ignore = "release: an edit of one track changes its width and length findings, the findings of its neighbours stay, in track order, and a renet changes only the rule of that track"]
fn item_local_the_width_and_length_findings_of_one_track_change_and_the_others_keep_their_places() {
    let items = format!("{OUTLINE}{}{}{}{}", item_track(1, 100.0, 1, 0.2, 2.0), item_track(2, 102.0, 1, 0.2, 2.0), item_track(3, 104.0, 1, 0.2, 2.0), item_track(4, 106.0, 1, 0.2, 2.0));
    let path = synthetic("item-tracks", &items);
    with_rules(&path, TRACK_RULES);
    let edits = [sets(&item_id(2), "Width", json!(300000)), sets(&item_id(2), "Width", json!(200000)), sets(&item_id(3), "Net", json!("B")), moves(&item_id(3), "0mm", "5mm"), deletes(&item_id(1))];
    let steps = agree("item tracks", &path, &edits);
    all_updated("item tracks", &steps);
    let widths: Vec<Vec<Vec<u32>>> = steps.iter().map(|step| coded(&step.order, "TrackWidth")).collect();
    show("item tracks", &(&widths, steps.iter().map(|step| coded(&step.order, "TrackSegmentLength")).collect::<Vec<_>>()));
    let ones = |numbers: &[u32]| numbers.iter().map(|&n| vec![n]).collect::<Vec<_>>();
    assert_eq!(widths[0], ones(&[1, 3, 4]));
    assert_eq!(widths[1], ones(&[1, 2, 3, 4]));
    assert_eq!(widths[2], ones(&[1, 2, 3, 4]));
    assert_eq!(widths[3], ones(&[1, 2, 3, 4]));
    assert_eq!(widths[4], ones(&[2, 3, 4]));
}

const HOLE_RULES: &str = "(version 1)\n(rule \"hole\" (constraint hole_size (min 0.5mm)))\n(rule \"via\" (constraint via_diameter (min 0.9mm)))\n(rule \"ring\" (constraint annular_width (min 0.25mm)))\n(rule \"vb\" (condition \"A.NetName == 'B'\") (constraint via_diameter (min 1.2mm)))\n(rule \"hb\" (condition \"A.NetName == 'B'\") (constraint hole_size (min 0.6mm)))\n";

fn hole_footprint(n: u32, at: (f64, f64)) -> String {
    format!(
        "  (footprint \"X\" (layer \"F.Cu\") (uuid \"{}\") (at {} {})\n    (property \"Reference\" \"J{n}\" (at 0 -3 0) (layer \"F.SilkS\") (uuid \"{}\") (effects (font (size 1 1) (thickness 0.15))))\n    (pad \"1\" thru_hole circle (at 0 0) (size 1.0 1.0) (drill 0.8) (layers \"*.Cu\" \"*.Mask\") (uuid \"{}\"))\n    (pad \"2\" thru_hole circle (at 3 0) (size 1.6 1.6) (drill 0.4) (layers \"*.Cu\" \"*.Mask\") (uuid \"{}\"))\n  )\n",
        item_id(n),
        at.0,
        at.1,
        item_id(n + 1),
        item_id(n + 2),
        item_id(n + 3)
    )
}

fn hole_via(n: u32, x: f64, size: f64) -> String {
    format!("  (via (at {x} 110) (size {size}) (drill 0.4) (layers \"F.Cu\" \"B.Cu\") (net 0) (uuid \"{}\"))\n", item_id(n))
}

#[test]
#[ignore = "release: hole size, via diameter and annular width findings of pads and vias come pads first then vias, and an edit of one item or one footprint changes only its own findings"]
fn item_local_the_hole_and_ring_findings_of_pads_and_vias_keep_their_order_when_one_item_or_footprint_changes() {
    let items = format!("{OUTLINE}{}{}{}{}", hole_footprint(20, (120.0, 100.0)), hole_footprint(30, (140.0, 100.0)), hole_via(11, 100.0, 1.0), hole_via(12, 105.0, 0.8));
    let path = synthetic("item-holes", &items);
    with_rules(&path, HOLE_RULES);
    let edits = [moves(&item_id(11), "1mm", "0mm"), sets(&item_id(11), "Net", json!("B")), moves(&item_id(20), "3mm", "0mm"), moves(&item_id(12), "0mm", "1mm"), deletes(&item_id(30))];
    let steps = agree("item holes", &path, &edits);
    all_updated("item holes", &steps);
    let of = |code: &str| steps.iter().map(|step| coded(&step.order, code)).collect::<Vec<_>>();
    let rows = |numbers: &[u32]| numbers.iter().map(|&n| vec![n]).collect::<Vec<_>>();
    assert_eq!(of("ViaDiameter"), [rows(&[12]), rows(&[11, 12]), rows(&[11, 12]), rows(&[11, 12]), rows(&[11, 12])]);
    assert_eq!(of("DrillOutOfRange"), [rows(&[23, 33, 11, 12]), rows(&[23, 33, 11, 12]), rows(&[23, 33, 11, 12]), rows(&[23, 33, 11, 12]), rows(&[23, 11, 12])]);
    assert_eq!(of("AnnularWidth"), [rows(&[12, 22, 32]), rows(&[12, 22, 32]), rows(&[12, 22, 32]), rows(&[12, 22, 32]), rows(&[12, 22])]);
}

#[test]
#[ignore = "release: a pad whose ring is measured to a covering pad of the same number in its footprint changes its finding when only the other pad moves"]
fn item_local_the_ring_of_a_pad_changes_when_only_the_other_pad_of_its_number_in_the_footprint_moves() {
    let footprint = format!(
        "  (footprint \"X\" (layer \"F.Cu\") (uuid \"{}\") (at 120 100)\n    (property \"Reference\" \"J1\" (at 0 -3 0) (layer \"F.SilkS\") (uuid \"{}\") (effects (font (size 1 1) (thickness 0.15))))\n    (pad \"1\" thru_hole circle (at 0 0) (size 1.0 1.0) (drill 0.8) (layers \"*.Cu\" \"*.Mask\") (uuid \"{}\"))\n    (pad \"1\" thru_hole circle (at 0.8 0) (size 3.0 3.0) (drill 0.4) (layers \"*.Cu\" \"*.Mask\") (uuid \"{}\"))\n  )\n",
        item_id(30),
        item_id(31),
        item_id(32),
        item_id(33)
    );
    let path = synthetic("item-ring", &format!("{OUTLINE}{footprint}"));
    with_rules(&path, &HOLE_RULES.replace("annular_width (min 0.25mm)", "annular_width (min 0.15mm)"));
    let edits = [moves(&item_id(33), "20mm", "0mm"), moves(&item_id(33), "-20mm", "0mm")];
    let steps = agree("item ring", &path, &edits);
    all_updated("item ring", &steps);
    let rings: Vec<usize> = steps.iter().map(|step| coded(&step.order, "AnnularWidth").iter().filter(|numbers| numbers.contains(&32)).count()).collect();
    show("item ring", &rings);
    assert_eq!(rings, [1, 0]);
}

fn lib_footprint(n: u32) -> String {
    format!("  (footprint \"Nolib:P{n}\" (layer \"F.Cu\") (uuid \"{}\") (at {} {}))\n", item_id(1000 + n), 92 + (n % 20) * 4, 92 + (n / 20) * 4)
}

#[test]
#[ignore = "release: library parity stops at 199 findings, so removing one footprint brings the next unreported footprint into the list"]
fn item_local_the_library_findings_stay_at_the_cap_and_the_next_footprint_enters_when_an_earlier_one_goes() {
    let items: String = (0..205).map(lib_footprint).collect();
    let path = synthetic("item-library", &format!("{OUTLINE}{items}"));
    let edits = [deletes(&item_id(1003)), deletes(&item_id(1004)), moves(&item_id(1005), "1mm", "0mm")];
    let steps = agree("item library", &path, &edits);
    let issues: Vec<(usize, Option<u32>)> = steps.iter().map(|step| {
        let rows = coded(&step.order, "LibFootprintIssues");
        (rows.len(), rows.last().and_then(|numbers| numbers.first().copied()))
    }).collect();
    show("item library", &(&issues, steps.iter().map(|step| step.taken).collect::<Vec<_>>()));
    assert_eq!(issues, [(199, Some(1199)), (199, Some(1200)), (199, Some(1200))]);
}

fn plain_track(n: u32, from: (f64, f64), to: (f64, f64), net: u32) -> String {
    format!("  (segment (start {} {}) (end {} {}) (width 0.25) (layer \"F.Cu\") (net {net}) (uuid \"{}\"))\n", from.0, from.1, to.0, to.1, item_id(n))
}

fn edge_pad_footprint(n: u32, at: (f64, f64), pad: &str) -> String {
    format!(
        "  (footprint \"X\" (layer \"F.Cu\") (uuid \"{}\") (at {} {})\n    (property \"Reference\" \"J{n}\" (at 0 -3 0) (layer \"F.SilkS\") (uuid \"{}\") (effects (font (size 1 1) (thickness 0.15))))\n    {pad}\n  )\n",
        item_id(n),
        at.0,
        at.1,
        item_id(n + 1)
    )
}

const EDGE_RULES: &str = "(version 1)\n(rule \"edge\" (constraint edge_clearance (min 0.5mm)))\n";

#[test]
#[ignore = "release: an edge clearance rule of 5 mm, the largest of the board, reaches a clean track 4.4 mm from a slot pad that moves toward it and away"]
fn near_a_slot_pad_gives_a_clean_track_4_mm_away_an_edge_finding_under_a_wide_edge_rule() {
    let pad = format!("(pad \"\" np_thru_hole oval (at 0 0) (size 1 3) (drill oval 1 3) (layers \"*.Cu\" \"*.Mask\") (uuid \"{}\"))", item_id(74));
    let items = format!("{OUTLINE}{}{}", plain_track(71, (140.0, 100.0), (144.0, 100.0), 1), edge_pad_footprint(72, (120.0, 100.0), &pad));
    let path = synthetic("edge-npth-wide", &items);
    with_rules(&path, "(version 1)\n(rule \"edge\" (constraint edge_clearance (min 5mm)))\n");
    let steps = agree("edge npth wide", &path, &[moves(&item_id(72), "15mm", "0mm"), moves(&item_id(72), "-15mm", "0mm"), moves(&item_id(72), "15mm", "0mm")]);
    all_updated("edge npth wide", &steps);
    show("edge npth wide", &edge_findings(&steps, 71));
    assert_eq!(edge_findings(&steps, 71), [1, 0, 1]);
}

fn edge_findings(steps: &[Step], track: u32) -> Vec<usize> {
    steps.iter().map(|step| coded(&step.order, "EdgeClearance").iter().filter(|numbers| numbers.contains(&track)).count()).collect()
}

#[test]
#[ignore = "release: a mounting hole pad moves toward a track that does not change, and the edge finding between the hole and the track comes and goes with it"]
fn near_a_hole_pad_that_moves_toward_a_clean_track_gives_the_track_an_edge_finding() {
    let pad = format!("(pad \"\" np_thru_hole oval (at 0 0) (size 1 3) (drill oval 1 3) (layers \"*.Cu\" \"*.Mask\") (uuid \"{}\"))", item_id(74));
    let items = format!("{OUTLINE}{}{}", plain_track(71, (140.0, 100.0), (144.0, 100.0), 1), edge_pad_footprint(72, (120.0, 100.0), &pad));
    let path = synthetic("edge-npth", &items);
    with_rules(&path, EDGE_RULES);
    let steps = agree("edge npth", &path, &[moves(&item_id(72), "19mm", "0mm"), moves(&item_id(72), "-19mm", "0mm")]);
    all_updated("edge npth", &steps);
    show("edge npth", &edge_findings(&steps, 71));
    assert_eq!(edge_findings(&steps, 71), [1, 0]);
}

#[test]
#[ignore = "release: a castellated pad moves over the point where a track that does not change is too near the board edge, and the finding goes away and comes back"]
fn near_a_castellated_pad_that_moves_over_a_clean_tracks_edge_finding_hides_and_shows_it() {
    let pad = format!("(pad \"1\" thru_hole oval (at 0 0) (size 1.6 8) (drill oval 1.2 8) (layers \"*.Cu\" \"*.Mask\") (property pad_prop_castellated) (uuid \"{}\"))", item_id(78));
    let items = format!("{OUTLINE}{}{}", plain_track(75, (90.3, 100.0), (90.3, 104.0), 1), edge_pad_footprint(76, (90.0, 125.0), &pad));
    let path = synthetic("edge-castellated", &items);
    with_rules(&path, EDGE_RULES);
    let steps = agree("edge castellated", &path, &[moves(&item_id(76), "0mm", "-23mm"), moves(&item_id(76), "0mm", "23mm")]);
    all_updated("edge castellated", &steps);
    show("edge castellated", &edge_findings(&steps, 75));
    assert_eq!(edge_findings(&steps, 75), [0, 1]);
}

fn clearance_pairs(steps: &[Step]) -> Vec<Vec<Vec<u32>>> {
    steps.iter().map(|step| coded(&step.order, "Clearance").into_iter().map(|mut numbers| { numbers.sort(); numbers }).collect()).collect()
}

#[test]
#[ignore = "release: a track that does not change keeps or loses its clearance finding with a track that moves, whichever of the two has the smaller uuid"]
fn near_a_clean_track_gets_and_loses_its_clearance_finding_with_a_moving_track_in_either_uuid_order() {
    for (stay, mover) in [(81, 82), (83, 80)] {
        let items = format!("{OUTLINE}{}{}", plain_track(stay, (100.0, 100.0), (110.0, 100.0), 1), plain_track(mover, (100.0, 105.0), (110.0, 105.0), 2));
        let path = synthetic(&format!("near-{stay}"), &items);
        let edits = [moves(&item_id(mover), "0mm", "-4.7mm"), moves(&item_id(mover), "0mm", "4.7mm"), moves(&item_id(mover), "0mm", "-4.7mm")];
        let steps = agree(&format!("near {stay} {mover}"), &path, &edits);
        all_updated("near", &steps);
        let pair = vec![stay.min(mover), stay.max(mover)];
        assert_eq!(clearance_pairs(&steps), [vec![pair.clone()], vec![], vec![pair]]);
    }
}

fn far_tracks() -> String {
    (0..40).map(|i| plain_track(200 + i, (100.0 + (i % 8) as f64 * 9.0, 115.0 + (i / 8) as f64 * 3.0), (104.0 + (i % 8) as f64 * 9.0, 115.0 + (i / 8) as f64 * 3.0), 2)).collect()
}

#[test]
#[ignore = "release: a track that does not change and has two colliding neighbours reports the first of them in the visit order of the track tree, which far edits reshape; with every track error reported its two findings keep their order"]
fn near_a_clean_track_with_two_colliding_neighbours_keeps_its_findings_after_far_edits_and_deletes() {
    let items = format!("{OUTLINE}{}{}{}{}", plain_track(91, (100.0, 100.0), (110.0, 100.0), 1), plain_track(92, (100.0, 100.3), (105.0, 100.3), 2), plain_track(93, (105.0, 99.7), (110.0, 99.7), 2), far_tracks());
    let far = |n: u32, dx: &str, dy: &str| moves(&item_id(n), dx, dy);
    let edits = [far(200, "0mm", "7mm"), far(213, "-3mm", "0mm"), far(221, "0mm", "-5mm"), far(205, "11mm", "0mm"), far(230, "0mm", "2mm"), far(217, "6mm", "0mm"), deletes(&item_id(209)), far(231, "0mm", "-4mm"), deletes(&item_id(222)), far(227, "-8mm", "0mm"), deletes(&item_id(92)), deletes(&item_id(91))];
    for report_all in [false, true] {
        let name = format!("two neighbours, report all {report_all}");
        let path = synthetic(&format!("near-two-{report_all}"), &items);
        let steps = agree_with(&name, &path, &edits, Wanted { report_all_track_errors: report_all, ..wanted() });
        all_updated(&name, &steps);
        let pairs = clearance_pairs(&steps);
        show(&name, &pairs);
        let want = if report_all { 2 } else { 1 };
        for (index, step) in pairs.iter().enumerate().take(10) {
            assert_eq!(step.len(), want, "{name}, edit {index}");
        }
        assert_eq!(pairs[10], [vec![91, 93]]);
        assert!(pairs[11].is_empty());
    }
}

#[test]
#[ignore = "release: a pad and a via that do not change get and lose a clearance finding with a track that moves toward them and away"]
fn near_a_clean_pad_and_a_clean_via_get_and_lose_a_clearance_finding_with_a_moving_track() {
    let via = format!("  (via (at 130 100) (size 0.8) (drill 0.4) (layers \"F.Cu\" \"B.Cu\") (net 1) (uuid \"{}\"))\n", item_id(85));
    let items = format!("{OUTLINE}{}{via}{}{}", pad_footprint(1, (110, 100), (1, "A")), plain_track(86, (100.0, 105.0), (120.0, 105.0), 2), plain_track(87, (125.0, 105.0), (135.0, 105.0), 2));
    let path = synthetic("near-pad-via", &items);
    let edits = [moves(&item_id(86), "0mm", "-3.825mm"), moves(&item_id(86), "0mm", "3.825mm"), moves(&item_id(87), "0mm", "-4.425mm"), moves(&item_id(87), "0mm", "4.425mm")];
    let steps = agree("near pad via", &path, &edits);
    all_updated("near pad via", &steps);
    let counts: Vec<(usize, usize)> = steps.iter().map(|step| (coded(&step.order, "Clearance").iter().filter(|numbers| numbers.contains(&86)).count(), coded(&step.order, "Clearance").iter().filter(|numbers| numbers.contains(&87)).count())).collect();
    show("near pad via", &counts);
    assert_eq!(counts, [(1, 0), (0, 0), (0, 1), (0, 0)]);
}

fn free_pad_footprint(n: u32) -> String {
    format!(
        "  (footprint \"X\" (layer \"F.Cu\") (uuid \"{}\") (at 110 100)\n    (property \"Reference\" \"J1\" (at 0 -12 0) (layer \"F.SilkS\") (uuid \"{}\") (effects (font (size 1 1) (thickness 0.15))))\n    (pad \"1\" thru_hole circle (at 0 0) (size 20 20) (drill 0.8) (layers \"*.Cu\" \"*.Mask\") (net 3 \"unconnected-(J1-Pad1)\") (pintype \"free\") (uuid \"{}\"))\n  )\n",
        item_id(n),
        item_id(n + 1),
        item_id(n + 2)
    )
}

#[test]
#[ignore = "release: of two tracks of different nets on a 20 mm free pad the one that comes first in the track list claims the pad and the other is flagged, also when only the track that comes second, 20 mm away, is edited"]
fn near_the_track_that_claims_a_free_pad_decides_which_far_track_on_the_pad_is_flagged() {
    for (far, mover) in [(81, 82), (82, 81)] {
        let far_track = plain_track(far, (92.0, 100.0), (100.5, 100.0), 1);
        let moving = plain_track(mover, (131.0, 100.0), (122.0, 100.0), 2);
        let tracks = if far < mover { format!("{far_track}{moving}") } else { format!("{moving}{far_track}") };
        let items = format!("  (net 3 \"unconnected-(J1-Pad1)\")\n{OUTLINE}{}{}{}{tracks}", free_pad_footprint(70), pad_footprint(1, (92, 100), (1, "A")), pad_footprint(2, (131, 100), (2, "B")));
        let path = synthetic(&format!("near-free-pad-{far}"), &items);
        let width = |nm: i64| sets(&item_id(mover), "Width", json!(nm));
        let edits = [width(4_500_000), width(250_000), width(4_500_000)];
        let steps = agree(&format!("free pad {far} {mover}"), &path, &edits);
        all_updated("free pad", &steps);
        let flagged: Vec<Vec<Vec<u32>>> = steps.iter().map(|step| coded(&step.order, "ShortingItems").into_iter().map(|mut numbers| { numbers.sort(); numbers }).collect()).collect();
        let second = far.max(mover);
        assert_eq!(flagged, [vec![vec![72, second]], vec![], vec![vec![72, second]]]);
    }
}

fn mirrored_text_footprint(n: u32, at: (f64, f64)) -> String {
    format!(
        "  (footprint \"X\" (layer \"F.Cu\") (uuid \"{}\") (at {} {})\n    (property \"Reference\" \"J{n}\" (at 0 -3 0) (layer \"F.SilkS\") (uuid \"{}\") (effects (font (size 1 1) (thickness 0.15)) (justify mirror)))\n  )\n",
        item_id(n),
        at.0,
        at.1,
        item_id(n + 1)
    )
}

#[test]
#[ignore = "release: flipping a footprint changes the mirroring findings of its own texts and leaves those of the other footprint"]
fn item_local_a_footprint_flip_changes_the_mirroring_finding_of_its_own_text_only() {
    let items = format!("{OUTLINE}{}{}", mirrored_text_footprint(40, (110.0, 100.0)), mirrored_text_footprint(50, (130.0, 100.0)));
    let path = synthetic_on("item-flip", &HEAD.replace("(25 \"Edge.Cuts\" user)", "(5 \"F.SilkS\" user) (7 \"B.SilkS\" user) (25 \"Edge.Cuts\" user)"), &items);
    let flip = |n: u32| json!({ "command": "board_item.flip", "args": { "ids": [format!("id:{}", item_id(n))] } });
    let steps = agree("item flip", &path, &[flip(40), flip(40)]);
    all_updated("item flip", &steps);
    let kinds = |step: &Step| (coded(&step.order, "MirroredTextOnFrontLayer"), coded(&step.order, "NonmirroredTextOnBackLayer"));
    show("item flip", &steps.iter().map(kinds).collect::<Vec<_>>());
    assert_eq!(kinds(&steps[0]), (vec![vec![51]], vec![vec![41]]));
    assert_eq!(kinds(&steps[1]), (vec![vec![41], vec![51]], vec![]));
}

fn sized_text_footprint(n: u32, at: (f64, f64)) -> String {
    format!(
        "  (footprint \"X\" (layer \"F.Cu\") (uuid \"{}\") (at {} {})\n    (property \"Reference\" \"J{n}\" (at 0 -3 0) (layer \"F.SilkS\") (uuid \"{}\") (effects (font (size 0.5 0.5) (thickness 0.1))))\n  )\n",
        item_id(n),
        at.0,
        at.1,
        item_id(n + 1)
    )
}

#[test]
#[ignore = "release: text height findings of a board text and of two footprint fields come in the order of the geometry walk, whichever of them is edited, and a text that breaks again goes back before the fields"]
fn item_local_text_findings_keep_the_order_of_the_geometry_walk_when_a_board_text_breaks_again() {
    let board_text = format!("  (gr_text \"HI\" (at 100 120) (layer \"F.SilkS\") (uuid \"{}\") (effects (font (size 0.5 0.5) (thickness 0.1))))\n", item_id(61));
    let items = format!("{OUTLINE}{board_text}{}{}", sized_text_footprint(62, (110.0, 100.0)), sized_text_footprint(64, (130.0, 100.0)));
    let path = synthetic("item-text-order", &items);
    with_rules(&path, "(version 1)\n(rule \"t\" (constraint text_height (min 1.0mm)))\n");
    let height = |n: u32, nm: i64| sets(&item_id(n), "Height", json!(nm));
    let edits = [height(61, 1_500_000), height(61, 500_000), height(63, 1_500_000), height(63, 500_000)];
    let steps = agree("item text order", &path, &edits);
    all_updated("item text order", &steps);
    let heights: Vec<Vec<Vec<u32>>> = steps.iter().map(|step| coded(&step.order, "TextHeight")).collect();
    show("item text order", &heights);
    let rows = |numbers: &[u32]| numbers.iter().map(|&n| vec![n]).collect::<Vec<_>>();
    assert_eq!(heights, [rows(&[63, 65]), rows(&[61, 63, 65]), rows(&[61, 65]), rows(&[61, 63, 65])]);
}

#[path = "incremental_formal_batch3_tests.rs"]
mod batch3;

#[path = "incremental_formal_rest_tests.rs"]
mod rest;

fn two_text_footprint(n: u32, at: (f64, f64)) -> String {
    format!(
        "  (footprint \"X\" (layer \"F.Cu\") (uuid \"{}\") (at {} {})\n    (property \"Reference\" \"J{n}\" (at 0 -3 0) (layer \"F.SilkS\") (uuid \"{}\") (effects (font (size 0.5 0.5) (thickness 0.1))))\n    (fp_text user \"T\" (at 0 3 0) (layer \"F.SilkS\") (uuid \"{}\") (effects (font (size 0.5 0.5) (thickness 0.1))))\n  )\n",
        item_id(n),
        at.0,
        at.1,
        item_id(n + 1),
        item_id(n + 2)
    )
}

#[test]
#[ignore = "release: the height findings of a footprint's field and of its own text come field first, text second, whichever of the two breaks again while the other is kept"]
fn item_local_text_findings_of_a_footprint_list_its_field_before_its_text() {
    let path = synthetic("item-two-texts", &format!("{OUTLINE}{}", two_text_footprint(81, (110.0, 100.0))));
    with_rules(&path, "(version 1)\n(rule \"t\" (constraint text_height (min 1.0mm)))\n");
    let height = |n: u32, nm: i64| sets(&item_id(n), "Height", json!(nm));
    let steps = agree("item two texts", &path, &[height(82, 1_500_000), height(82, 500_000), height(83, 1_500_000), height(83, 500_000)]);
    let heights: Vec<Vec<Vec<u32>>> = steps.iter().map(|step| coded(&step.order, "TextHeight")).collect();
    show("item two texts", &heights);
    let rows = |numbers: &[u32]| numbers.iter().map(|&n| vec![n]).collect::<Vec<_>>();
    assert_eq!(heights, [rows(&[83]), rows(&[82, 83]), rows(&[82]), rows(&[82, 83])]);
}
