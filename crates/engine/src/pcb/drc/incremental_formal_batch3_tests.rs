use super::*;

fn rows(order: &[String], code: &str) -> Vec<String> {
    order.iter().filter(|row| row.starts_with(&format!("{code} "))).cloned().collect()
}

fn numbered(step: &Step, code: &str) -> Vec<Vec<u32>> {
    coded(&step.order, code)
}

fn first_steps_updated(about: &str, steps: &[Step], count: usize) {
    all_updated(about, &steps[..count]);
}

fn layered_track(n: u32, from: (f64, f64), to: (f64, f64), layer: &str) -> String {
    format!("  (segment (start {} {}) (end {} {}) (width 0.25) (layer \"{layer}\") (net 1) (uuid \"{}\"))\n", from.0, from.1, to.0, to.1, item_id(n))
}

#[test]
#[ignore = "release: unresolved variable and marker findings of a board text and two footprint fields follow the geometry walk when a text changes, and a text that names another footprint takes the full run"]
fn misc_text_variable_findings_keep_the_order_of_the_geometry_walk_and_a_cross_reference_takes_the_full_run() {
    let board_text = format!("  (gr_text \"plain\" (at 100 120) (layer \"F.SilkS\") (uuid \"{}\") (effects (font (size 1 1) (thickness 0.15))))\n", item_id(71));
    let items = format!("{OUTLINE}{board_text}{}{}", sized_text_footprint(72, (110.0, 100.0)), sized_text_footprint(74, (130.0, 100.0)));
    let path = synthetic("misc-text", &items);
    let text = |n: u32, value: &str| sets(&item_id(n), "Text", json!(value));
    let edits = [text(75, "${GONE}"), text(71, "${GONE}"), text(73, "${GONE}"), text(71, "plain"), text(73, "${DRC_ERROR boom}"), text(75, "${J72:REFERENCE}")];
    let steps = agree("misc text", &path, &edits);
    first_steps_updated("misc text", &steps, 5);
    assert!(matches!(steps[5].taken, Taken::Full(Fallback::CrossReferences)), "{:?}", steps[5].taken);
    let unresolved: Vec<Vec<Vec<u32>>> = steps.iter().map(|step| numbered(step, "UnresolvedVariable")).collect();
    let errors: Vec<Vec<Vec<u32>>> = steps.iter().map(|step| numbered(step, "GenericError")).collect();
    show("misc text", &(&unresolved, &errors));
    let rows = |numbers: &[u32]| numbers.iter().map(|&n| vec![n]).collect::<Vec<_>>();
    assert_eq!(unresolved, [rows(&[75]), rows(&[71, 75]), rows(&[71, 73, 75]), rows(&[73, 75]), rows(&[75]), rows(&[])]);
    assert_eq!(errors, [rows(&[]), rows(&[]), rows(&[]), rows(&[]), rows(&[73]), rows(&[73])]);
}

#[test]
#[ignore = "release: items on disabled copper layers keep the order of the geometry walk when one of them moves, goes or comes back"]
fn misc_disabled_layer_findings_keep_the_order_of_the_geometry_walk() {
    let items = format!("{OUTLINE}{}{}{}", layered_track(81, (100.0, 100.0), (110.0, 100.0), "In1.Cu"), layered_track(82, (100.0, 105.0), (110.0, 105.0), "F.Cu"), layered_track(83, (100.0, 110.0), (110.0, 110.0), "In2.Cu"));
    let path = synthetic("misc-disabled", &items);
    let edits = [moves(&item_id(81), "0mm", "1mm"), moves(&item_id(82), "0mm", "1mm"), deletes(&item_id(81)), moves(&item_id(83), "1mm", "0mm")];
    let steps = agree("misc disabled", &path, &edits);
    all_updated("misc disabled", &steps);
    let found: Vec<Vec<Vec<u32>>> = steps.iter().map(|step| numbered(step, "DisabledLayerItem")).collect();
    show("misc disabled", &found);
    let rows = |numbers: &[u32]| numbers.iter().map(|&n| vec![n]).collect::<Vec<_>>();
    assert_eq!(found, [rows(&[81, 83]), rows(&[81, 83]), rows(&[83]), rows(&[83])]);
}

#[test]
#[ignore = "release: assertion findings of tracks that break a rule keep the order of the track list when one track passes and breaks it again"]
fn misc_assertion_findings_keep_the_order_of_the_track_list() {
    let items = format!("{OUTLINE}{}{}{}", plain_track(91, (100.0, 100.0), (110.0, 100.0), 1), plain_track(92, (100.0, 105.0), (110.0, 105.0), 1), plain_track(93, (100.0, 110.0), (110.0, 110.0), 1));
    let path = synthetic("misc-assert", &items);
    with_rules(&path, "(version 1)\n(rule \"wide\" (condition \"A.Type == 'Track'\") (constraint assertion \"A.Width >= 0.3mm\"))\n");
    let width = |n: u32, nm: i64| sets(&item_id(n), "Width", json!(nm));
    let edits = [width(91, 400_000), width(93, 400_000), width(91, 100_000), moves(&item_id(92), "0mm", "1mm")];
    let steps = agree("misc assert", &path, &edits);
    all_updated("misc assert", &steps);
    let found: Vec<Vec<Vec<u32>>> = steps.iter().map(|step| numbered(step, "AssertionFailure")).collect();
    show("misc assert", &found);
    let rows = |numbers: &[u32]| numbers.iter().map(|&n| vec![n]).collect::<Vec<_>>();
    assert_eq!(found, [rows(&[92, 93]), rows(&[92]), rows(&[91, 92]), rows(&[91, 92])]);
}

#[test]
#[ignore = "release: the marker of a board without an outline sits at the centre of everything on the board, so an edit that grows the board moves it"]
fn misc_the_outline_marker_of_a_board_without_edges_follows_the_extent_of_the_board() {
    let items = format!("{}{}", plain_track(101, (100.0, 100.0), (110.0, 100.0), 1), plain_track(102, (100.0, 110.0), (110.0, 110.0), 1));
    let path = synthetic("misc-no-outline", &items);
    let edits = [moves(&item_id(101), "0mm", "1mm"), moves(&item_id(102), "50mm", "0mm"), moves(&item_id(102), "-50mm", "0mm")];
    let steps = agree("misc no outline", &path, &edits);
    all_updated("misc no outline", &steps);
    let markers: Vec<Vec<String>> = steps.iter().map(|step| rows(&step.order, "InvalidOutline")).collect();
    show("misc no outline", &markers);
    assert!(markers.iter().all(|found| found.len() == 1));
    assert_ne!(markers[0], markers[1]);
    assert_eq!(markers[0], markers[2]);
}

#[test]
#[ignore = "release: an edit of a shape on Edge.Cuts takes the full run"]
fn misc_an_edit_of_an_edge_cuts_shape_takes_the_full_run() {
    let line = format!("  (gr_line (start 90 90) (end 190 90) (stroke (width 0.1) (type default)) (layer \"Edge.Cuts\") (uuid \"{}\"))\n", item_id(110));
    let path = synthetic("misc-edge-line", &format!("{line}{}", plain_track(111, (100.0, 100.0), (110.0, 100.0), 1)));
    let steps = agree("misc edge line", &path, &[moves(&item_id(111), "0mm", "1mm"), moves(&item_id(110), "0mm", "1mm")]);
    assert!(matches!(steps[0].taken, Taken::Updated { .. }), "{:?}", steps[0].taken);
    assert!(matches!(steps[1].taken, Taken::Full(_)), "{:?}", steps[1].taken);
    assert!(!rows(&steps[1].order, "InvalidOutline").is_empty());
}

fn pair_path(name: &str, items: &str) -> std::path::PathBuf {
    let head = HEAD.replace("(net 1 \"A\")\n  (net 2 \"B\")\n", "(net 1 \"D_P\")\n  (net 2 \"D_N\")\n  (net 3 \"E_P\")\n  (net 4 \"E_N\")\n  (net 5 \"X\")\n");
    synthetic_on(name, &head, items)
}

const GAP_RULE: &str = "(version 1)\n(rule \"dp\" (condition \"A.inDiffPair('*')\") (constraint diff_pair_gap (min 0.2mm) (max 0.3mm)))\n";
const GAP_AND_UNCOUPLED_RULE: &str = "(version 1)\n(rule \"dp\" (condition \"A.inDiffPair('*')\") (constraint diff_pair_gap (min 0.2mm) (max 0.3mm)) (constraint diff_pair_uncoupled (max 1mm)))\n";

fn two_pairs() -> String {
    format!(
        "{OUTLINE}{}{}{}{}{}",
        plain_track(301, (100.0, 100.0), (120.0, 100.0), 1),
        plain_track(302, (100.0, 100.5), (120.0, 100.5), 2),
        plain_track(303, (100.0, 120.0), (120.0, 120.0), 3),
        plain_track(304, (100.0, 120.5), (120.0, 120.5), 4),
        plain_track(305, (100.0, 140.0), (120.0, 140.0), 5)
    )
}

#[test]
#[ignore = "release: the gap findings of two pairs come in pair order when one pair leaves the range and comes back, whatever happens to the other and to a track of another net"]
fn diffpair_gap_findings_of_two_pairs_keep_the_order_of_the_pairs() {
    let path = pair_path("dp-gap", &two_pairs());
    with_rules(&path, GAP_RULE);
    let edits = [moves(&item_id(304), "0mm", "0.2mm"), moves(&item_id(302), "0mm", "0.2mm"), moves(&item_id(304), "0mm", "-0.2mm"), moves(&item_id(305), "0mm", "1mm"), deletes(&item_id(301))];
    let steps = agree("dp gap", &path, &edits);
    all_updated("dp gap", &steps);
    let found: Vec<Vec<Vec<u32>>> = steps.iter().map(|step| numbered(step, "DiffPairGapOutOfRange")).collect();
    show("dp gap", &found);
    assert_eq!(found, [vec![vec![303, 304]], vec![vec![301, 302], vec![303, 304]], vec![vec![301, 302]], vec![vec![301, 302]], vec![]]);
}

#[test]
#[ignore = "release: a via that comes between the tracks of a pair and leaves again takes the gap finding away and gives it back"]
fn diffpair_a_via_at_the_start_of_the_coupled_run_hides_the_gap_finding_of_the_pair() {
    let via = format!("  (via (at 110 100.35) (size 0.3) (drill 0.2) (layers \"F.Cu\" \"B.Cu\") (net 5) (uuid \"{}\"))\n", item_id(306));
    let items = format!("{OUTLINE}{}{}{via}", plain_track(301, (100.0, 100.0), (120.0, 100.0), 1), plain_track(302, (100.0, 100.7), (120.0, 100.7), 2));
    let path = pair_path("dp-via", &items);
    with_rules(&path, GAP_RULE);
    let edits = [moves(&item_id(306), "-10mm", "0mm"), moves(&item_id(306), "20mm", "0mm"), moves(&item_id(306), "-10mm", "10mm"), moves(&item_id(306), "0mm", "-10mm")];
    let steps = agree("dp via", &path, &edits);
    all_updated("dp via", &steps);
    let found: Vec<usize> = steps.iter().map(|step| numbered(step, "DiffPairGapOutOfRange").len()).collect();
    show("dp via", &found);
    assert_eq!(found, [0, 1, 1, 1]);
}

#[test]
#[ignore = "release: the pair findings of a pair with arcs and segments list the segment pair before the arc pair, although the arcs come first in the track list"]
fn diffpair_gap_findings_list_segment_pairs_before_arc_pairs() {
    let arcs = format!(
        "  (arc (start 160 150) (mid 157.07107 157.07107) (end 150 160) (width 0.25) (layer \"F.Cu\") (net 1) (uuid \"{}\"))\n  (arc (start 160.7 150) (mid 157.56604 157.56604) (end 150 160.7) (width 0.25) (layer \"F.Cu\") (net 2) (uuid \"{}\"))\n",
        item_id(311),
        item_id(312)
    );
    let items = format!("{OUTLINE}{arcs}{}{}", plain_track(301, (100.0, 100.0), (120.0, 100.0), 1), plain_track(302, (100.0, 100.5), (120.0, 100.5), 2));
    let path = pair_path("dp-arcs", &items);
    with_rules(&path, GAP_RULE);
    let edits = [moves(&item_id(302), "0mm", "0.2mm"), moves(&item_id(302), "0mm", "-0.2mm"), moves(&item_id(302), "0mm", "0.2mm")];
    let steps = agree("dp arcs", &path, &edits);
    all_updated("dp arcs", &steps);
    let found: Vec<Vec<Vec<u32>>> = steps.iter().map(|step| numbered(step, "DiffPairGapOutOfRange")).collect();
    show("dp arcs", &found);
    assert_eq!(found, [vec![vec![301, 302], vec![311, 312]], vec![vec![311, 312]], vec![vec![301, 302], vec![311, 312]]]);
}

#[test]
#[ignore = "release: a pair whose rule has a gap and an uncoupled length constraint gives the findings of the full run, whichever track edits"]
fn diffpair_a_rule_with_two_constraints_gives_the_findings_of_the_full_run() {
    let items = format!(
        "{OUTLINE}{}{}{}{}{}",
        plain_track(301, (100.0, 100.0), (120.0, 100.0), 1),
        plain_track(302, (105.0, 100.5), (120.0, 100.5), 2),
        plain_track(303, (100.0, 120.0), (120.0, 120.0), 3),
        plain_track(304, (105.0, 120.7), (120.0, 120.7), 4),
        plain_track(305, (100.0, 140.0), (120.0, 140.0), 5)
    );
    let path = pair_path("dp-two", &items);
    with_rules(&path, GAP_AND_UNCOUPLED_RULE);
    let edits = [moves(&item_id(302), "0mm", "0.2mm"), moves(&item_id(304), "0mm", "-0.2mm"), moves(&item_id(305), "0mm", "1mm"), deletes(&item_id(301))];
    let steps = agree("dp two", &path, &edits);
    let kinds: Vec<(Vec<Vec<u32>>, Vec<Vec<u32>>)> = steps.iter().map(|step| (numbered(step, "DiffPairUncoupledLengthTooLong"), numbered(step, "DiffPairGapOutOfRange"))).collect();
    show("dp two", &kinds);
    assert!(kinds.iter().any(|(uncoupled, gap)| !uncoupled.is_empty() && !gap.is_empty()));
}

fn courtyard_footprint(n: u32, at: (f64, f64), pad: bool) -> String {
    let hole = if pad { format!("(pad \"1\" thru_hole circle (at -3 0) (size 1 1) (drill 0.5) (layers \"*.Cu\" \"*.Mask\") (uuid \"{}\"))", item_id(n + 3)) } else { String::new() };
    format!(
        "  (footprint \"X\" (layer \"F.Cu\") (uuid \"{}\") (at {} {})\n    (property \"Reference\" \"J{n}\" (at 0 -3 0) (layer \"F.SilkS\") (uuid \"{}\") (effects (font (size 1 1) (thickness 0.15))))\n    (fp_rect (start -2 -2) (end 2 2) (stroke (width 0.05) (type default)) (fill no) (layer \"F.CrtYd\") (uuid \"{}\"))\n    {hole}\n  )\n",
        item_id(n),
        at.0,
        at.1,
        item_id(n + 1),
        item_id(n + 2)
    )
}

#[test]
#[ignore = "release: the courtyard findings of footprints that move toward each other follow the clearance to the nanometre and list the pairs by the uuid ranks of their footprints, whatever the order of the footprint list"]
fn courtyard_findings_follow_the_clearance_at_the_boundary_and_keep_the_order_of_the_pairs() {
    let head = HEAD.replace("(25 \"Edge.Cuts\" user)", "(5 \"F.SilkS\" user) (31 \"F.CrtYd\" user) (29 \"B.CrtYd\" user) (25 \"Edge.Cuts\" user)");
    let items = format!("{OUTLINE}{}{}{}", courtyard_footprint(421, (116.0, 100.0), false), courtyard_footprint(411, (108.0, 100.0), true), courtyard_footprint(401, (100.0, 100.0), false));
    let path = synthetic_on("courtyard", &head, &items);
    with_rules(&path, "(version 1)\n(rule \"c\" (constraint courtyard_clearance (min 3mm)))\n");
    let moved = |n: u32, dx: &str| moves(&item_id(n), dx, "0mm");
    let edits = [
        moved(411, "-1.5mm"),
        moved(421, "-3mm"),
        moved(401, "-0.499999mm"),
        moved(401, "-0.000001mm"),
        moved(401, "-0.000001mm"),
        moved(401, "1mm"),
        moved(411, "-4mm"),
        moved(411, "4mm"),
    ];
    let steps = agree("courtyard", &path, &edits);
    all_updated("courtyard", &steps);
    let found: Vec<(Vec<Vec<u32>>, Vec<Vec<u32>>)> = steps.iter().map(|step| (numbered(step, "OverlappingFootprints"), numbered(step, "PthInCourtyard"))).collect();
    show("courtyard", &found);
    assert_eq!(found.iter().map(|(overlapping, _)| overlapping.len()).collect::<Vec<_>>(), [1, 2, 1, 1, 1, 2, 1, 2]);
    assert!(found.iter().any(|(_, holes)| !holes.is_empty()));
}

#[test]
#[ignore = "release: findings of the misc phases (disabled layer, text variable, assertion) keep the order of the phases when one of them is taken again and the others are kept"]
fn misc_findings_of_the_phases_keep_the_order_of_the_phases() {
    let text = format!("  (gr_text \"${{GONE}}\" (at 100 120) (layer \"F.SilkS\") (uuid \"{}\") (effects (font (size 1 1) (thickness 0.15))))\n", item_id(122));
    let items = format!("{OUTLINE}{text}{}{}", layered_track(121, (100.0, 100.0), (110.0, 100.0), "In1.Cu"), plain_track(123, (100.0, 110.0), (110.0, 110.0), 1));
    let path = synthetic("misc-phases", &items);
    with_rules(&path, "(version 1)\n(rule \"wide\" (condition \"A.Type == 'Track'\") (constraint assertion \"A.Width >= 0.3mm\"))\n");
    let width = |n: u32, nm: i64| sets(&item_id(n), "Width", json!(nm));
    let edits = [moves(&item_id(121), "0mm", "1mm"), sets(&item_id(122), "Text", json!("plain")), sets(&item_id(122), "Text", json!("${GONE}")), width(123, 400_000), width(123, 100_000), deletes(&item_id(121))];
    let steps = agree("misc phases", &path, &edits);
    all_updated("misc phases", &steps);
    let kinds = |step: &Step| (numbered(step, "DisabledLayerItem"), numbered(step, "UnresolvedVariable"), numbered(step, "AssertionFailure"));
    show("misc phases", &steps.iter().map(kinds).collect::<Vec<_>>());
    assert!(steps.iter().any(|step| { let (disabled, unresolved, assertion) = kinds(step); !disabled.is_empty() && !unresolved.is_empty() && !assertion.is_empty() }));
}
