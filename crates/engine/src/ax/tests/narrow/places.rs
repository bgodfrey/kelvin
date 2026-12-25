use super::*;

fn board_of(items: &str) -> String {
    format!(
        "(kicad_pcb (version 20241229) (generator \"pcbnew\") (generator_version \"9.0\")\n  (general (thickness 1.6))\n  (paper \"A4\")\n  (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (5 \"F.SilkS\" user) (1 \"F.Mask\" user) (35 \"F.Fab\" user) (31 \"F.CrtYd\" user) (39 \"User.1\" user) (25 \"Edge.Cuts\" user))\n  (setup (pad_to_mask_clearance 0))\n  (net 0 \"\")\n  (net 1 \"A\")\n  (net 2 \"B\")\n{items})\n"
    )
}

const PART: &str = "abababab-0000-4000-8000-000000000001";
const NEAR_TRACK: &str = "abababab-0000-4000-8000-0000000000e1";

fn footprint_with(extra: &str) -> String {
    format!("  (footprint \"X\" (layer \"F.Cu\") (uuid \"{PART}\") (at 100 100)\n    (property \"Reference\" \"J1\" (at 0 -2 0) (layer \"F.SilkS\") (uuid \"abababab-0000-4000-8000-000000000002\") (effects (font (size 1 1) (thickness 0.15))))\n{extra}  )\n")
}

fn near_track() -> String {
    format!("  (segment (start 101 100) (end 103 100) (width 0.25) (layer \"F.Cu\") (net 1) (uuid \"{NEAR_TRACK}\"))\n")
}

fn findings_agree_where_a_finding_stands_far_from_its_item(name: &str, board: &str, rules: &str, edits: &[Value]) {
    let path = reporting(ruled(name, board, rules), &[DrcCode::AllowedItems]);
    let base = Scene::of(Engine::open(&path).unwrap().ax().scene_input().unwrap(), None);
    assert!(compared(&base).iter().any(|found| found.0.0 == "items_not_allowed"), "{name}: no disallow finding, so the test proves nothing");
    let dirty = edits_agree(name, &path, edits);
    assert!(dirty.iter().all(|boxes| boxes.is_some_and(|boxes| boxes > 0)), "{name}: every edit must take the update path: {dirty:?}");
}

#[test]
fn places_far_findings_cases() {
    let cases: [(&str, fn()); 7] = [("a_hidden_field_outside_the_change_box_of_its_footprint_keeps_its_finding", || {
                let extra = "    (property \"Note\" \"hidden\" (at 30 0 0) (layer \"F.Fab\") (hide yes) (uuid \"abababab-0000-4000-8000-000000000003\") (effects (font (size 1 1) (thickness 0.15))))\n";
                findings_agree_where_a_finding_stands_far_from_its_item("atk3-hidden-field", &board_of(&footprint_with(extra)), "(version 1)\n(rule notext (layer \"F.Fab\") (constraint disallow text))\n", &[moves(PART, "0.1mm", "0mm"), moves(PART, "-0.1mm", "0mm")]);
                        }),
        ("a_private_layer_drawing_outside_the_change_box_keeps_its_finding", || {
                let extra = "    (private_layers \"User.1\")\n    (fp_line (start 30 0) (end 32 0) (stroke (width 0.1) (type solid)) (layer \"User.1\") (uuid \"abababab-0000-4000-8000-000000000004\"))\n";
                findings_agree_where_a_finding_stands_far_from_its_item("atk3-private", &board_of(&footprint_with(extra)), "(version 1)\n(rule nog (layer \"User.1\") (constraint disallow graphic))\n", &[moves(PART, "0.1mm", "0mm"), moves(PART, "-0.1mm", "0mm")]);
                        }),
        ("a_footprint_arc_keeps_its_finding_after_an_edit_near_its_centre", || {
                let extra = "    (fp_arc (start 16.383 11.472) (mid 14.142 14.142) (end 11.472 16.383) (stroke (width 0.1) (type solid)) (layer \"F.SilkS\") (uuid \"abababab-0000-4000-8000-000000000005\"))\n";
                let board = board_of(&format!("{}{}", footprint_with(extra), near_track()));
                findings_agree_where_a_finding_stands_far_from_its_item("atk3-fp-arc", &board, "(version 1)\n(rule nog (layer \"F.SilkS\") (constraint disallow graphic))\n", &[moves(NEAR_TRACK, "0mm", "0.1mm"), moves(NEAR_TRACK, "0mm", "-0.1mm")]);
                        }),
        ("a_pad_whose_shape_lies_far_from_its_position_keeps_its_finding", || {
                let extra = "    (pad \"1\" smd rect (at 0 0) (size 1 1) (drill (offset 15 0)) (layers \"F.Cu\") (net 2 \"B\") (uuid \"abababab-0000-4000-8000-000000000006\"))\n";
                let board = board_of(&format!("{}{}", footprint_with(extra), near_track().replace("(end 103 100)", "(end 103 99)")));
                findings_agree_where_a_finding_stands_far_from_its_item("atk3-offset-pad", &board, "(version 1)\n(rule nop (constraint disallow pad))\n", &[moves(NEAR_TRACK, "0mm", "-0.1mm"), moves(NEAR_TRACK, "0mm", "0.1mm")]);
                        }),
        ("a_board_arc_track_keeps_its_finding_after_an_edit_near_its_centre", || {
                let arc = "  (arc (start 116.383 111.472) (mid 114.142 114.142) (end 111.472 116.383) (width 0.25) (layer \"F.Cu\") (net 1) (uuid \"abababab-0000-4000-8000-0000000000a1\"))\n";
                let board = board_of(&format!("{arc}{}", near_track()));
                findings_agree_where_a_finding_stands_far_from_its_item("atk3-arc-track", &board, "(version 1)\n(rule notracks (constraint disallow track))\n", &[moves(NEAR_TRACK, "0mm", "0.1mm"), moves(NEAR_TRACK, "0mm", "-0.1mm")]);
                        }),
        ("a_board_arc_graphic_keeps_its_finding_after_an_edit_near_its_centre", || {
                let arc = "  (gr_arc (start 116.383 111.472) (mid 114.142 114.142) (end 111.472 116.383) (stroke (width 0.1) (type solid)) (layer \"F.SilkS\") (uuid \"abababab-0000-4000-8000-0000000000a2\"))\n";
                let board = board_of(&format!("{arc}{}", near_track()));
                findings_agree_where_a_finding_stands_far_from_its_item("atk3-arc-graphic", &board, "(version 1)\n(rule nog (layer \"F.SilkS\") (constraint disallow graphic))\n", &[moves(NEAR_TRACK, "0mm", "0.1mm"), moves(NEAR_TRACK, "0mm", "-0.1mm")]);
                        }),
        ("an_edit_beside_a_hidden_field_far_from_its_footprint_keeps_the_finding", || {
                let extra = "    (property \"Note\" \"hidden\" (at 30 0 0) (layer \"F.Fab\") (hide yes) (uuid \"abababab-0000-4000-8000-000000000003\") (effects (font (size 1 1) (thickness 0.15))))\n";
                let track = near_track().replace("(start 101 100) (end 103 100)", "(start 131 100) (end 133 100)");
                let board = board_of(&format!("{}{track}", footprint_with(extra)));
                findings_agree_where_a_finding_stands_far_from_its_item("atk3-beside-field", &board, "(version 1)\n(rule notext (layer \"F.Fab\") (constraint disallow text))\n", &[moves(NEAR_TRACK, "0mm", "0.1mm"), moves(NEAR_TRACK, "0mm", "-0.1mm")]);
                        }),
    ];
    crate::test_ref::run_cases(&cases);
}

fn kept_state_agrees(about: &str, engine: &Engine, base: &mut Scene) -> bool {
    let updated = Scene::of(engine.ax().scene_input().unwrap(), Some(base));
    let full = Scene::of(engine.ax().scene_input().unwrap(), None);
    let ok = updated.courtyards_drawn() == full.courtyards_drawn() && updated.layers_equal(&full) && compared(&updated) == compared(&full);
    if !ok {
        eprintln!("{about}: the update differs from a full run");
    }
    *base = updated;
    ok
}

fn footprint_operations(path: PathBuf) -> Vec<String> {
    let about = path.file_stem().unwrap().to_string_lossy().into_owned();
    let mut engine = Engine::open(&path).unwrap();
    let mut base = Scene::of(engine.ax().scene_input().unwrap(), None);
    let ids: Vec<Kiid> = engine.ax().board().unwrap().footprints.iter().map(|footprint| footprint.uuid).collect();
    let mut bad = Vec::new();
    let mut dice = Dice(77);
    let pick = |dice: &mut Dice| ids[dice.below(ids.len())];
    for round in 0..3 {
        let (a, b, c, d, e) = (pick(&mut dice), pick(&mut dice), pick(&mut dice), pick(&mut dice), pick(&mut dice));
        let calls = [
            ("flip by layer", set(a, "Layer", json!("B.Cu"))),
            ("flip back", set(a, "Layer", json!("F.Cu"))),
            ("mirror", json!({ "command": "item.mirror", "args": { "ids": [id(b)] } })),
            ("rotate", set(c, "Orientation", json!(37))),
            ("delete", deleted(d)),
            ("undo", Value::Null),
            ("duplicate", json!({ "command": "item.duplicate", "args": { "ids": [id(e)] } })),
            ("move after duplicate", moved(e, &mut dice, 1_500_000)),
            ("undo", Value::Null),
            ("swap", json!({ "command": "item.swap", "args": { "ids": [id(a), id(c)] } })),
            ("move two", json!({ "command": "item.move", "args": { "ids": [id(b), id(c)], "dx": "0.4mm", "dy": "-0.3mm" } })),
        ];
        for (name, call) in calls {
            if call.is_null() {
                if engine.undo().is_none() {
                    continue;
                }
            } else if let Err(error) = apply_edit(&mut engine, call) {
                eprintln!("{about} {round} {name}: refused {error}");
                continue;
            }
            let label = format!("{about} {round} {name}");
            if !kept_state_agrees(&label, &engine, &mut base) {
                bad.push(label);
            }
        }
    }
    let reopened = Engine::open(&path).unwrap();
    if !kept_state_agrees(&format!("{about} reload"), &reopened, &mut base) {
        bad.push(format!("{about} reload"));
    }
    bad
}

#[test]
#[ignore = "release: Footprint operations sweep over a demo and two qa boards against fresh builds"]
fn footprint_operations_keep_the_courtyards_and_layers_of_a_fresh_build() {
    let mut bad = Vec::new();
    bad.extend(footprint_operations(copied("pic_programmer", "pic_programmer")));
    bad.extend(footprint_operations(qa("issue6945")));
    bad.extend(footprint_operations(qa("component_classes_drc")));
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn two_footprints_with_one_uuid_keep_the_state_of_a_fresh_build() {
    let one = |x: i32, n: u32| format!("  (footprint \"X\" (layer \"F.Cu\") (uuid \"{PART}\") (at {x} 100)\n    (fp_rect (start -2 -2) (end 2 2) (stroke (width 0.05) (type solid)) (fill none) (layer \"F.CrtYd\") (uuid \"abababab-0000-4000-8000-0000000007{n}0\"))\n    (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net 1 \"A\") (uuid \"abababab-0000-4000-8000-0000000007{n}1\"))\n  )\n");
    let board = board_of(&format!("{}{}{}", one(100, 1), one(103, 2), near_track()));
    let path = small("atk3-twin-footprints", &board);
    let mut engine = Engine::open(&path).unwrap();
    let mut base = Scene::of(engine.ax().scene_input().unwrap(), None);
    let mut bad = Vec::new();
    for (step, edit) in [moves(NEAR_TRACK, "0mm", "0.2mm"), moves(NEAR_TRACK, "0mm", "-0.2mm")].into_iter().enumerate() {
        apply_edit(&mut engine, edit).unwrap();
        if !kept_state_agrees(&format!("twin {step}"), &engine, &mut base) {
            bad.push(step);
        }
    }
    assert!(bad.is_empty(), "{bad:?}");
}

fn walk_boards(boards: &[(&str, usize)], seeds: &[u64]) {
    let mut bad = Vec::new();
    for &(stem, edits) in boards {
        for &seed in seeds {
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut tally = Tally::default();
                walk(qa(stem), edits, seed, &mut tally);
                eprintln!("walk {stem} seed {seed}: edits {} updated {} rebuilt {} refused {}", tally.edits, tally.updated, tally.rebuilt, tally.refused);
            }));
            if outcome.is_err() {
                bad.push(format!("{stem} seed {seed}"));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
#[ignore = "release: walks of many edits: minutes"]
fn walks_on_qa_boards_with_custom_rules() {
    walk_boards(&[("issue6945", 40), ("component_classes_drc", 40), ("multinetclasses_drc", 40)], &[1, 0x9e37_79b9_7f4a_7c15, 0x2545_f491_4f6c_dd1d]);
}

#[test]
#[ignore = "release: walks of many edits: minutes"]
fn a_walk_on_issue11814() {
    walk_boards(&[("issue11814", 24)], &[1, 0x2545_f491_4f6c_dd1d]);
}

const DISALLOW_EVERY_KIND: &str = "(version 1)\n(rule nog (layer \"F.SilkS\") (constraint disallow graphic))\n(rule not (layer \"F.Fab\") (constraint disallow text))\n(rule nopads (layer \"F.Cu\") (condition \"A.Type == 'Pad' && A.Pad_Type == 'SMD'\") (constraint disallow pad))\n(rule notracks (layer \"B.Cu\") (constraint disallow track))\n";

#[test]
#[ignore = "release: walks of many edits: minutes"]
fn walks_with_disallow_rules_on_every_kind_of_item() {
    let mut bad = Vec::new();
    for (project, stem, edits) in [("pic_programmer", "pic_programmer", 40), ("complex_hierarchy", "complex_hierarchy", 30), ("stickhub", "StickHub", 20), ("royalblue54L_feather", "RoyalBlue54L-Feather", 20), ("video", "video", 16)] {
        for seed in [3u64, 0x9e37_79b9_7f4a_7c15] {
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut tally = Tally::default();
                walk(reporting(changed(&copied(project, stem), &format!("sweep-{stem}-{seed}"), "", DISALLOW_EVERY_KIND), &[DrcCode::AllowedItems]), edits, seed, &mut tally);
                eprintln!("sweep {stem} seed {seed}: edits {} updated {} rebuilt {} refused {}", tally.edits, tally.updated, tally.rebuilt, tally.refused);
            }));
            if outcome.is_err() {
                bad.push(format!("{stem} seed {seed}"));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn edge_items_that_share_a_uuid_keep_their_findings() {
    let silk = |n: u32, x: i32| format!("  (footprint \"S\" (layer \"F.Cu\") (uuid \"cdcdcdcd-0000-4000-8000-0000000000{n}0\") (at {x} 100)\n    (fp_line (start 0 -1) (end 0 1) (stroke (width 0.2) (type solid)) (layer \"F.SilkS\") (uuid \"cdcdcdcd-0000-4000-8000-0000000000ff\"))\n    (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net 1 \"A\") (uuid \"cdcdcdcd-0000-4000-8000-0000000000fe\"))\n  )\n");
    let edge = "  (gr_rect (start 80 90) (end 140 101.05) (stroke (width 0.05) (type solid)) (fill none) (layer \"Edge.Cuts\") (uuid \"cdcdcdcd-0000-4000-8000-0000000000e0\"))\n";
    let board = board_of(&format!("{}{}{edge}{}", silk(1, 100), silk(2, 130), near_track()));
    let path = reporting(small("atk3-shared-edge", &board), &[DrcCode::SilkEdgeClearance, DrcCode::EdgeClearance]);
    let mut engine = Engine::open(&path).unwrap();
    let mut base = Scene::of(engine.ax().scene_input().unwrap(), None);
    let count = |scene: &Scene| scene.local.iter().filter(|found| found.code.contains("edge_clearance")).count();
    assert!(count(&base) > 0, "no edge finding: {:?}", compared(&base));
    for (step, edit) in [moves(NEAR_TRACK, "0mm", "0.2mm"), moves(NEAR_TRACK, "0mm", "-0.2mm")].into_iter().enumerate() {
        apply_edit(&mut engine, edit).unwrap();
        assert!(kept_state_agrees(&format!("shared edge {step}"), &engine, &mut base), "step {step}");
        assert!(base.dirty().is_some_and(|boxes| boxes > 0), "the edit must take the update path: {:?}", base.dirty());
    }
}

#[test]
fn a_reload_with_footprints_changed_on_disk_keeps_the_state_of_a_fresh_build() {
    let part = |n: u32, x: i32, half: i32| format!("  (footprint \"C\" (layer \"F.Cu\") (uuid \"dededede-0000-4000-8000-0000000000{n}0\") (at {x} 100)\n    (property \"Reference\" \"R{n}\" (at 0 -2 0) (layer \"F.SilkS\") (uuid \"dededede-0000-4000-8000-0000000000{n}3\") (effects (font (size 1 1) (thickness 0.15))))\n    (property \"Value\" \"V\" (at 0 2 0) (layer \"F.Fab\") (uuid \"dededede-0000-4000-8000-0000000000{n}4\") (effects (font (size 1 1) (thickness 0.15))))\n    (property \"Datasheet\" \"\" (at 0 0 0) (layer \"F.Fab\") (hide yes) (uuid \"dededede-0000-4000-8000-0000000000{n}5\") (effects (font (size 1 1) (thickness 0.15))))\n    (property \"Description\" \"\" (at 0 0 0) (layer \"F.Fab\") (hide yes) (uuid \"dededede-0000-4000-8000-0000000000{n}6\") (effects (font (size 1 1) (thickness 0.15))))\n    (fp_rect (start -{half} -{half}) (end {half} {half}) (stroke (width 0.05) (type solid)) (fill none) (layer \"F.CrtYd\") (uuid \"dededede-0000-4000-8000-0000000000{n}1\"))\n    (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net 1 \"A\") (uuid \"dededede-0000-4000-8000-0000000000{n}2\"))\n  )\n");
    let track = near_track();
    let first = board_of(&format!("{}{}{}{track}", part(1, 100, 2), part(2, 103, 2), part(3, 120, 2)));
    let path = small("atk3-reload", &first);
    let base_engine = Engine::open(&path).unwrap();
    let mut base = Scene::of(base_engine.ax().scene_input().unwrap(), None);
    let versions = [
        ("reordered", board_of(&format!("{}{}{}{track}", part(2, 103, 2), part(1, 100, 2), part(3, 120, 2)))),
        ("courtyard edited", board_of(&format!("{}{}{}{track}", part(2, 103, 2), part(1, 100, 3), part(3, 120, 2)))),
        ("removed", board_of(&format!("{}{}{track}", part(2, 103, 2), part(3, 120, 2)))),
        ("added", board_of(&format!("{}{}{}{track}", part(2, 103, 2), part(3, 120, 2), part(4, 123, 3)))),
        ("replaced at one index", board_of(&format!("{}{}{}{track}", part(2, 103, 2), part(5, 120, 1), part(4, 123, 3)))),
        ("flipped on disk", board_of(&format!("{}{}{}{track}", part(2, 103, 2).replace("(layer \"F.Cu\") (uuid", "(layer \"B.Cu\") (uuid").replace("F.CrtYd", "B.CrtYd").replace("(layers \"F.Cu\")", "(layers \"B.Cu\")"), part(5, 120, 1), part(4, 123, 3)))),
    ];
    for (name, text) in versions {
        std::fs::write(&path, text.replace("(31 \"F.CrtYd\" user)", "(31 \"F.CrtYd\" user) (29 \"B.CrtYd\" user)")).unwrap();
        let engine = Engine::open(&path).unwrap();
        assert!(kept_state_agrees(name, &engine, &mut base), "{name}");
    }
}

