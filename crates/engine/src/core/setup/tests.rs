use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::super::{Call, Engine};
use crate::project::project_file::ProjectFile;
use crate::sch::items::BusAlias;

pub(super) fn open_copy(project: &str, name: &str) -> (Engine, PathBuf, String) {
    let source = crate::test_ref::reference(&format!("kicad/demos/{project}"));
    let dir = crate::test_ref::scratch(&format!("setup-{name}"));
    let mut pro = None;
    for entry in std::fs::read_dir(&source).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            let target = dir.join(path.file_name().unwrap());
            std::fs::copy(&path, &target).unwrap();
            if path.extension().is_some_and(|e| e == "kicad_pro") {
                pro = Some(target);
            }
        }
    }
    let pro = pro.unwrap();
    let mut file = ProjectFile::parse(&std::fs::read_to_string(&pro).unwrap()).unwrap();
    file.apply_defaults(true, true);
    let text = file.write();
    std::fs::write(&pro, &text).unwrap();
    (Engine::open(&pro).unwrap(), pro, text)
}

pub(super) fn apply(engine: &mut Engine, command: &str, args: Value) {
    engine.apply_batch(&[Call { command: command.to_string(), args }]).unwrap();
}

fn saved(engine: &mut Engine, pro: &Path) -> String {
    let written = engine.save().unwrap();
    assert!(written.iter().any(|path| path == pro), "{written:?}");
    std::fs::read_to_string(pro).unwrap()
}

fn replace_after(text: &str, anchor: &str, old: &str, new: &str) -> String {
    let start = text.find(anchor).unwrap_or_else(|| panic!("{anchor} is in the file"));
    let at = start + text[start..].find(old).unwrap_or_else(|| panic!("{old} follows {anchor}"));
    format!("{}{new}{}", &text[..at], &text[at + old.len()..])
}

pub(super) fn saved_board(path: &std::path::Path) -> String {
    let text = std::fs::read_to_string(path).unwrap();
    let lines = text.replace("\r\n", "\n");
    assert_eq!(text, crate::richio::text_mode(&lines), "a saved board has the line ends that KiCad writes on this platform");
    lines
}

#[test]
fn constraints_set_cases() {
    let cases: [(&str, fn()); 2] = [("constraints_write_the_rule_as_kicad_stores_it", || {
                let (mut engine, pro, before) = open_copy("pic_programmer", "constraints");
                apply(&mut engine, "constraints.set", json!({ "min_clearance": 200_000, "max_error": 1 }));
                let expected = replace_after(&before, "\"rules\": {", "\"max_error\": 0.01,", "\"max_error\": 0.001,");
                let expected = replace_after(&expected, "\"rules\": {", "\"min_clearance\": 0.0,", "\"min_clearance\": 0.2,");
                assert_eq!(saved(&mut engine, &pro), expected);
                        }),
        ("constraints_refuse_kicad_ranges_with_kicad_messages", || {
                let (mut engine, _, _) = open_copy("pic_programmer", "ranges");
                let call = |args| Call { command: "constraints.set".to_string(), args };
                let error = engine.apply_batch(&[call(json!({ "min_through_hole_diameter": 10_000 }))]).unwrap_err();
                assert_eq!(error.error.to_string(), "Minimum drill size must be at least 0.0508 mm.");
                let error = engine.apply_batch(&[call(json!({ "min_clearance": 300_000_000 }))]).unwrap_err();
                assert_eq!(error.error.to_string(), "Minimum clearance must be less than 254 mm.");
                        }),
    ];
    crate::test_ref::run_cases(&cases);
}

#[test]
fn a_net_class_is_assigned_to_patterns_and_bus_members_once() {
    let (mut engine, _, _) = open_copy("pic_programmer", "assignclass");
    apply(&mut engine, "net_classes.set", json!({ "classes": [{ "name": "Default" }, { "name": "Power" }], "patterns": [] }));
    apply(&mut engine, "netclass.assign", json!({ "patterns": ["VCC", "D[0..1]", "VCC"], "netclass": "Power" }));
    let patterns = || engine.project.as_ref().unwrap().file.net_settings().netclass_patterns.iter().map(|p| format!("{}={}", p.pattern, p.netclass)).collect::<Vec<_>>();
    assert_eq!(patterns(), ["VCC=Power", "D0=Power", "D1=Power"]);
    let error = engine.apply_batch(&[Call { command: "netclass.assign".into(), args: json!({ "patterns": ["X"], "netclass": "Nope" }) }]).unwrap_err();
    assert!(error.error.to_string().contains("Nope"));
}

#[test]
fn predefined_sizes_sort_and_lead_with_the_net_class_entry() {
    let (mut engine, pro, before) = open_copy("pic_programmer", "sizes");
    let page = engine.query("setup", &json!({ "page": "predefined_sizes" })).unwrap();
    assert_eq!(page["track_widths"], json!([400_000, 500_000]));
    apply(&mut engine, "predefined_sizes.set", json!({ "track_widths": [500_000, 300_000, 400_000], "via_dimensions": page["via_dimensions"] }));
    let expected = before.replace("      \"track_widths\": [\n        0.5,\n        0.4,\n        0.5\n      ],", "      \"track_widths\": [\n        0.0,\n        0.3,\n        0.4,\n        0.5\n      ],");
    let text = saved(&mut engine, &pro);
    let via = text.find("\"via_dimensions\"").unwrap();
    assert_eq!(text[..via], expected[..via]);
    let call = |args| Call { command: "predefined_sizes.set".to_string(), args };
    let error = engine.apply_batch(&[call(json!({ "via_dimensions": [{ "diameter": 600_000, "drill": 600_000 }] }))]).unwrap_err();
    assert_eq!(error.error.to_string(), "The argument 'via_dimensions[0]': Via hole size must be smaller than via diameter.");
    let error = engine.apply_batch(&[call(json!({ "diff_pair_dimensions": [{ "width": 200_000 }] }))]).unwrap_err();
    assert_eq!(error.error.to_string(), "The argument 'diff_pair_dimensions[0]': No differential pair gap defined.");
}

#[test]
fn editing_class_clearance_preserves_every_other_setting_in_the_project() {
    let (mut engine, pro, before) = open_copy("pic_programmer", "netclasses");
    let mut page = engine.query("setup", &json!({ "page": "net_classes" })).unwrap();
    assert_eq!(page["classes"][0]["name"], "POWER");
    assert_eq!(page["classes"][1]["name"], "Default");
    assert_eq!(page["classes"][0]["wire_width"], 6 * 25_400);
    page["classes"][0]["clearance"] = json!(300_000);
    apply(&mut engine, "net_classes.set", page.clone());
    let power = before.find("\"name\": \"POWER\"").unwrap();
    let start = before[..power].rfind('{').unwrap();
    let class = &before[start..];
    let class = &class[..class.find('}').unwrap()];
    let edited = class.replace("\"clearance\": 0.28,", "\"clearance\": 0.3,");
    let expected = before.replacen(class, &edited, 1);
    assert_eq!(saved(&mut engine, &pro), expected);

    page["classes"][0]["name"] = json!("default");
    let error = engine.apply_batch(&[Call { command: "net_classes.set".into(), args: page }]).unwrap_err();
    assert_eq!(error.error.to_string(), "The argument 'classes[1].name': Netclass name already in use.");
}

#[test]
fn severities_rebuild_the_map_from_the_rules_kicad_knows_and_undo_restores_the_file() {
    let (mut engine, pro, before) = open_copy("pic_programmer", "severities");
    apply(&mut engine, "drc_severities.set", json!({ "severities": { "lib_footprint_issues": "ignore" } }));
    apply(&mut engine, "erc_severities.set", json!({ "severities": { "pin_to_pin": "ignore" } }));
    let rows = engine.query("setup", &json!({ "page": "schematic_severities" })).unwrap();
    assert_eq!(rows["rules"].as_array().unwrap().last().unwrap()["severity"], "ignore");
    let mut text: Value = serde_json::from_str(&saved(&mut engine, &pro)).unwrap();
    let mut old: Value = serde_json::from_str(&before).unwrap();
    let drc = text["board"]["design_settings"]["rule_severities"].take();
    let erc = text["erc"]["rule_severities"].take();
    old["board"]["design_settings"]["rule_severities"].take();
    old["erc"]["rule_severities"].take();
    assert_eq!(text, old);
    let keys = |page: &str| -> Vec<String> {
        let mut keys: Vec<String> = engine.query("setup", &json!({ "page": page })).unwrap()["rules"].as_array().unwrap().iter().map(|r| r["key"].as_str().unwrap().to_string()).collect();
        keys.sort();
        keys
    };
    assert_eq!(drc.as_object().unwrap().keys().cloned().collect::<Vec<_>>(), keys("board_severities"));
    assert_eq!(erc.as_object().unwrap().keys().cloned().collect::<Vec<_>>(), keys("schematic_severities"));
    assert_eq!((drc["lib_footprint_issues"].as_str(), erc["pin_to_pin"].as_str()), (Some("ignore"), Some("ignore")));
    assert_eq!(drc["track_dangling"], "warning");
    engine.undo().unwrap();
    let undone = engine.undo().unwrap();
    assert_eq!(undone.diff.modified.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["board.design_settings.rule_severities"]);
    assert_eq!(saved(&mut engine, &pro), before);
}

fn design_settings(text: &str) -> Value {
    serde_json::from_str::<Value>(text).unwrap()["board"]["design_settings"].clone()
}

#[test]
fn mask_and_paste_change_the_board_setup_and_the_project_and_undo_restores_both() {
    let (mut engine, pro, before) = open_copy("pic_programmer", "maskpaste");
    let pcb = pro.with_extension("kicad_pcb");
    let board_before = std::fs::read_to_string(&pcb).unwrap();
    apply(&mut engine, "mask_paste.set", json!({ "solder_mask_min_width": 100_000, "solder_mask_to_copper_clearance": 50_000 }));
    let applied = engine.undo().unwrap();
    let mut ids: Vec<String> = applied.diff.modified.iter().map(|change| change.id.clone()).collect();
    ids.sort();
    assert_eq!(ids, ["board.design_settings.rules", "setup"]);
    engine.redo().unwrap();
    let written = engine.save().unwrap();
    assert!(written.contains(&pcb) && written.contains(&pro), "{written:?}");
    let board = saved_board(&pcb);
    assert_eq!(board, board_before.replacen("(pad_to_mask_clearance 0)\n", "(pad_to_mask_clearance 0)\n\t\t(solder_mask_min_width 0.1)\n", 1));
    let mut expected = design_settings(&before);
    expected["rules"]["solder_mask_to_copper_clearance"] = json!(0.05);
    assert_eq!(design_settings(&std::fs::read_to_string(&pro).unwrap()), expected);
    engine.undo().unwrap();
    engine.save().unwrap();
    assert_eq!((saved_board(&pcb), std::fs::read_to_string(&pro).unwrap()), (board_before, before));
}

#[test]
fn component_classes_name_repeated_conditions_and_refuse_a_rule_that_does_not_compile() {
    let (mut engine, pro, _) = open_copy("pic_programmer", "classes");
    let assignment = json!({
        "component_class": "Power",
        "match_all": false,
        "conditions": [{ "type": "REFERENCE", "primary": "U1" }, { "type": "REFERENCE", "primary": "U2" }, { "type": "SIDE", "primary": "Front" }],
    });
    apply(&mut engine, "component_classes.set", json!({ "assignments": [assignment] }));
    let written: Value = serde_json::from_str(&saved(&mut engine, &pro)).unwrap();
    assert_eq!(
        written["component_class_settings"]["assignments"],
        json!([{
            "component_class": "Power",
            "conditions": { "REFERENCE": { "primary": "U1" }, "REFERENCE-1": { "primary": "U2" }, "SIDE": { "primary": "Front" } },
            "conditions_operator": "ANY",
        }])
    );
    let bad = json!({ "assignments": [{ "component_class": "X", "conditions": [{ "type": "CUSTOM", "primary": "A.Reference ==" }] }] });
    let error = engine.apply_batch(&[Call { command: "component_classes.set".into(), args: bad }]).unwrap_err();
    assert_eq!(error.error.to_string(), "The argument 'assignments[0]': Error with conditions for component class assignment X.");
}

#[test]
fn custom_rules_change_the_rules_text_that_the_save_writes() {
    let (mut engine, pro, _) = open_copy("pic_programmer", "rules");
    let dru = pro.with_extension("kicad_dru");
    let page = || json!({ "page": "custom_rules" });
    assert_eq!(engine.query("setup", &page()).unwrap(), json!({ "text": "(version 1)\n", "exists": false }));
    let text = "(version 1)\n(rule \"wide\" (condition \"A.NetClass == 'POWER'\") (constraint track_width (min 0.4mm)))\n";
    let applied = engine.apply_batch(&[Call { command: "custom_rules.set".into(), args: json!({ "text": text }) }]).unwrap();
    assert_eq!(applied.diff.modified.iter().map(|c| (c.document.as_str(), c.id.as_str())).collect::<Vec<_>>(), [("pic_programmer.kicad_dru", "rules")]);
    assert_eq!(engine.query("setup", &page()).unwrap()["text"], text);
    assert!(engine.drc_rules_modified() && !dru.exists());
    engine.undo().unwrap();
    assert_eq!(engine.query("setup", &page()).unwrap()["exists"], false);
    engine.redo().unwrap();
    engine.save().unwrap();
    assert_eq!(std::fs::read_to_string(&dru).unwrap(), text);
    let checked = engine.query("custom_rules.check", &json!({ "text": "(version 1)\n(rule \"x\" (constraint" })).unwrap();
    assert_eq!(checked["messages"].as_array().unwrap().last().unwrap()["severity"], "error");
    let clean = engine.query("custom_rules.check", &json!({ "text": text })).unwrap();
    assert_eq!(clean["messages"], json!([{ "severity": "info", "message": "No errors found." }]));
}

#[test]
fn custom_rules_read_lines_as_wx_text_file_gives_them() {
    let page = super::rules::custom_rules_page(Some("(version 1)\r\n(rule \u{201C}a\u{201D}\r(constraint clearance (min 1mm)))"));
    assert_eq!(page["text"], "(version 1)\n(rule \"a\"\n(constraint clearance (min 1mm)))\n");
}

#[test]
fn board_layers_rename_retype_enable_and_check_names_as_kicad_does() {
    let (mut engine, pro, _) = open_copy("pic_programmer", "layers");
    let pcb = pro.with_extension("kicad_pcb");
    let before = std::fs::read_to_string(&pcb).unwrap();
    let page = engine.query("setup", &json!({ "page": "board_layers" })).unwrap();
    let rows = page["layers"].as_array().unwrap();
    assert_eq!(rows[0]["id"], "F.CrtYd");
    let user = rows.iter().find(|row| row["id"] == "Eco1.User").unwrap();
    assert_eq!(user["type"], Value::Null);
    let call = |layers: Value| Call { command: "board_layers.set".into(), args: json!({ "layers": layers }) };
    let error = engine.apply_batch(&[call(json!([{ "id": "B.Cu", "name": "top_layer" }]))]).unwrap_err();
    assert_eq!(error.error.to_string(), "The argument 'layers.B.Cu.name': Layer name 'top_layer' already in use.");
    let error = engine.apply_batch(&[call(json!([{ "id": "F.Cu", "name": "top:1" }]))]).unwrap_err();
    assert_eq!(error.error.to_string(), "The argument 'layers.F.Cu.name': *?\\/:\"<>|% are forbidden in layer names.");
    let error = engine.apply_batch(&[call(json!([{ "id": "In1.Cu", "enabled": true }]))]).unwrap_err();
    assert_eq!(error.error.to_string(), "The argument 'layers[0]': Use the Physical Stackup page to change the number of copper layers.");
    apply(&mut engine, "board_layers.set", json!({ "layers": [{ "id": "B.Cu", "type": "power" }, { "id": "User.1", "enabled": true, "type": "front" }] }));
    let page = engine.query("setup", &json!({ "page": "board_layers" })).unwrap();
    let user = page["layers"].as_array().unwrap().iter().find(|row| row["id"] == "User.1").unwrap().clone();
    assert_eq!((user["enabled"].as_bool(), user["type"].as_str()), (Some(true), Some("front")));
    engine.save().unwrap();
    let after = saved_board(&pcb);
    assert!(after.contains("(2 \"B.Cu\" power \"bottom_layer\")"), "{}", &after[..after.find("(setup").unwrap()]);
    assert!(after.contains("(39 \"User.1\" front)"), "{}", &after[..after.find("(setup").unwrap()]);
    engine.undo().unwrap();
    engine.save().unwrap();
    assert_eq!(saved_board(&pcb), before);
}

#[test]
fn board_defaults_write_kicad_keys_and_refuse_with_every_message_of_a_row() {
    let (mut engine, pro, before) = open_copy("pic_programmer", "defaults");
    apply(&mut engine, "board_defaults.set", json!({ "copper_line_width": 200_000, "dimension_precision": 3, "dimension_units_format": 2 }));
    let mut expected = design_settings(&before);
    expected["defaults"]["copper_line_width"] = json!(0.2);
    expected["defaults"]["dimension_precision"] = json!(3);
    expected["defaults"]["dimensions"]["units_format"] = json!(2);
    assert_eq!(design_settings(&saved(&mut engine, &pro)), expected);
    let call = Call { command: "board_defaults.set".to_string(), args: json!({ "silk_line_width": 1_000, "silk_text_size_h": 500 }) };
    let error = engine.apply_batch(&[call]).unwrap_err();
    assert_eq!(
        error.error.to_string(),
        "Silk Layers: Incorrect line width.
It must be between 0.005 mm and 100 mm

Silk Layers: Text size is incorrect.
Size must be between 0.001 mm and 250 mm"
    );
}

fn stackup_item<'a>(page: &'a Value, key: &str, value: Value) -> &'a Value {
    page["items"].as_array().unwrap().iter().find(|item| item[key] == value).unwrap_or_else(|| panic!("{key} {value}"))
}

#[test]
fn board_stackup_adds_a_sublayer_and_sums_the_board_thickness() {
    let (mut engine, pro, _) = open_copy("pic_programmer", "stackup");
    let sublayers = json!([
        { "thickness": 1_510_000 },
        { "material": "PTFE", "thickness": 100_000, "epsilon_r": 2.1, "loss_tangent": 0.0002, "color": "PTFE natural" },
    ]);
    apply(&mut engine, "board_stackup.set", json!({ "impedance_controlled": true, "items": [{ "dielectric_id": 1, "sublayers": sublayers }] }));
    engine.save().unwrap();
    let pcb = saved_board(&pro.with_extension("kicad_pcb"));
    assert!(pcb.contains("(general
		(thickness 1.7)") && pcb.contains("(dielectric_constraints yes)"), "{}", &pcb[..400]);
    let page = Engine::open(&pro).unwrap().query("setup", &json!({ "page": "board_stackup" })).unwrap();
    let dielectric = stackup_item(&page, "dielectric_id", json!(1));
    assert_eq!(dielectric["sublayers"][1]["material"], "PTFE");
    assert_eq!((dielectric["sublayers"][1]["thickness"].as_i64(), dielectric["sublayers"].as_array().unwrap().len()), (Some(100_000), 2));
    let call = Call { command: "board_stackup.set".to_string(), args: json!({ "items": [{ "layer": "F.Mask", "sublayers": [{ "thickness": -1, "epsilon_r": -1.0 }] }] }) };
    let error = engine.apply_batch(&[call]).unwrap_err();
    assert_eq!(error.error.to_string(), "Incorrect value for Epsilon R (Epsilon R must be positive or null if not used)
A layer thickness is < 0. Fix it");
}

#[test]
fn board_stackup_changes_the_copper_layer_count() {
    let (mut engine, _, _) = open_copy("pic_programmer", "copper");
    apply(&mut engine, "board_stackup.set", json!({ "copper_layers": 4 }));
    let layers = engine.query("setup", &json!({ "page": "board_layers" })).unwrap();
    let ids: Vec<&str> = layers["layers"].as_array().unwrap().iter().filter_map(|l| l["id"].as_str()).filter(|id| id.ends_with(".Cu")).collect();
    assert_eq!(ids, ["F.Cu", "In1.Cu", "In2.Cu", "B.Cu"]);
    let page = engine.query("setup", &json!({ "page": "board_stackup" })).unwrap();
    assert_eq!((page["copper_layers"].as_i64(), stackup_item(&page, "dielectric_id", json!(3))["enabled"].as_bool()), (Some(4), Some(true)));
    apply(&mut engine, "board_stackup.set", json!({ "copper_layers": 2 }));
    let page = engine.query("setup", &json!({ "page": "board_stackup" })).unwrap();
    assert_eq!((page["copper_layers"].as_i64(), stackup_item(&page, "dielectric_id", json!(2))["enabled"].as_bool()), (Some(2), Some(false)));
}

#[test]
fn plot_settings_change_the_board_plot_options_and_undo_restores_them() {
    let (mut engine, pro, pro_before) = open_copy("pic_programmer", "plotsettings");
    let pcb = pro.with_extension("kicad_pcb");
    let before = std::fs::read_to_string(&pcb).unwrap();
    let args = json!({
        "use_x2_format": false,
        "output_directory": "gerbers\\out",
        "layers_to_include_on_all_layers": ["Edge.Cuts", "F.Fab"],
        "layers": ["F.Cu", "B.Cu"],
        "dnp": "hide",
    });
    apply(&mut engine, "plot_settings.set", args.clone());
    let again = engine.apply_batch(&[Call { command: "plot_settings.set".to_string(), args }]).unwrap();
    assert!(again.diff.is_empty(), "the same settings again change nothing");
    engine.save().unwrap();
    let written = saved_board(&pcb);
    for line in [
        "(usegerberattributes no)",
        "(outputdirectory \"gerbers/out\")",
        "(plot_on_all_layers_selection 0x00000000_00000000_00000008_02000000)",
        "(hidednponfab yes)",
    ] {
        assert!(written.contains(line), "{line}");
    }
    let project: Value = serde_json::from_str(&std::fs::read_to_string(&pro).unwrap()).unwrap();
    assert_eq!(project["pcbnew"]["last_paths"]["plot"], "gerbers/out", "the dialog also keeps the last plot path in the project");
    let error = engine.apply_batch(&[Call { command: "plot_settings.set".to_string(), args: json!({ "layers": ["Nowhere"] }) }]).unwrap_err();
    assert_eq!(error.error.to_string(), "The argument 'layers': `Nowhere` is not a layer name.");
    engine.undo().unwrap();
    engine.save().unwrap();
    assert_eq!((saved_board(&pcb), std::fs::read_to_string(&pro).unwrap()), (before, pro_before));
}

#[test]
fn every_page_written_back_unchanged_keeps_the_bytes() {
    let pages = [
        ("text_variables", "text_variables.set"),
        ("net_classes", "net_classes.set"),
        ("constraints", "constraints.set"),
        ("predefined_sizes", "predefined_sizes.set"),
        ("teardrops", "teardrops.set"),
        ("tuning_patterns", "tuning_patterns.set"),
        ("mask_paste", "mask_paste.set"),
        ("board_formatting", "board_formatting.set"),
        ("component_classes", "component_classes.set"),
        ("board_defaults", "board_defaults.set"),
        ("board_stackup", "board_stackup.set"),
        ("board_finish", "board_finish.set"),
        ("schematic_formatting", "schematic_formatting.set"),
        ("schematic_annotation", "schematic_annotation.set"),
        ("field_name_templates", "field_name_templates.set"),
        ("pin_map", "pin_map.set"),
        ("bus_aliases", "bus_aliases.set"),
        ("bom_presets", "bom_presets.set"),
    ];
    for project in ["pic_programmer", "video", "complex_hierarchy"] {
        let (mut engine, pro, before) = open_copy(project, &format!("unchanged-{project}"));
        for (page, command) in pages {
            let args = engine.query("setup", &json!({ "page": page })).unwrap();
            apply(&mut engine, command, args);
        }
        let written = engine.save().unwrap();
        let screen = |path: &PathBuf| path.extension().is_some_and(|extension| extension == "kicad_sch");
        assert!(
            written.iter().all(|path| path == &pro || screen(path)),
            "{project}: only the project file is written, and the screens of a schematic in an older format: {written:?}"
        );
        let after = std::fs::read_to_string(&pro).unwrap();
        let mut expected: Value = serde_json::from_str(&before).unwrap();
        for target in expected["board"]["design_settings"]["teardrop_parameters"].as_array_mut().into_iter().flatten() {
            target.as_object_mut().unwrap().entry("td_enabled").or_insert(json!(false));
        }
        if expected.get("component_class_settings").is_none() {
            expected["component_class_settings"] = json!({ "assignments": [], "meta": { "version": 0 }, "sheet_component_classes": { "enabled": false } });
        }
        if expected == serde_json::from_str::<Value>(&before).unwrap() {
            let first = before.lines().zip(after.lines()).position(|(a, b)| a != b);
            assert!(after == before, "{project}: first different line {first:?}: {:?}", first.map(|i| (before.lines().nth(i), after.lines().nth(i))));
        } else {
            assert_eq!(serde_json::from_str::<Value>(&after).unwrap(), expected, "{project}: only KiCad's own normalisations change");
        }
    }
}

#[test]
fn tuning_profiles_write_the_project_and_rename_the_profile_of_a_net_class() {
    let (mut engine, pro, _) = open_copy("pic_programmer", "tuning");
    let page = engine.query("setup", &json!({ "page": "tuning_profiles" })).unwrap();
    assert_eq!(page, json!({ "layers": [{ "layer": "F.Cu", "name": "top_layer" }, { "layer": "B.Cu", "name": "bottom_layer" }], "profiles": [] }));
    let track = json!({ "signal_layer": "F.Cu", "top_reference_layer": null, "bottom_reference_layer": "B.Cu", "width": 200_000, "diff_pair_gap": 150_000, "delay": 6_000 });
    let via = json!({ "signal_layer_from": "B.Cu", "signal_layer_to": "F.Cu", "via_layer_from": "F.Cu", "via_layer_to": "B.Cu", "delay": 2_000 });
    let profile = |name: &str| {
        json!({ "name": name, "type": "differential", "target_impedance": 90.0, "enable_time_domain_tuning": true, "via_prop_delay": 7_000, "tracks": [track], "via_overrides": [via] })
    };
    apply(&mut engine, "tuning_profiles.set", json!({ "profiles": [profile("USB")] }));
    let mut classes = engine.query("setup", &json!({ "page": "net_classes" })).unwrap();
    assert_eq!(classes["classes"][0]["name"], "POWER");
    classes["classes"][0]["tuning_profile"] = json!("USB");
    apply(&mut engine, "net_classes.set", classes);
    apply(&mut engine, "tuning_profiles.set", json!({ "profiles": [profile("USB 2")], "renames": { "USB": "USB 2" } }));
    let file: Value = serde_json::from_str(&saved(&mut engine, &pro)).unwrap();
    assert_eq!(
        file["tuning_profiles"]["tuning_profiles_impedance_geometric"],
        json!([{
            "profile_name": "USB 2", "type": 1, "target_impedance": 90.0, "enable_time_domain_tuning": true, "via_prop_delay": 7_000,
            "layer_entries": [{ "signal_layer": "F.Cu", "top_reference_layer": "UNDEFINED", "bottom_reference_layer": "B.Cu", "width": 200_000, "diff_pair_gap": 150_000, "delay": 6_000 }],
            "via_overrides": [{ "signal_layer_from": "F.Cu", "signal_layer_to": "B.Cu", "via_layer_from": "F.Cu", "via_layer_to": "B.Cu", "delay": 2_000 }],
        }])
    );
    let power = file["net_settings"]["classes"].as_array().unwrap().iter().find(|class| class["name"] == "POWER").unwrap();
    assert_eq!(power["tuning_profile"], "USB 2");
    let page = engine.query("setup", &json!({ "page": "tuning_profiles" })).unwrap();
    assert_eq!(page["profiles"][0]["tracks"][0], track);
    let refused = |engine: &mut Engine, profiles: Value| {
        engine.apply_batch(&[Call { command: "tuning_profiles.set".to_string(), args: json!({ "profiles": profiles }) }]).unwrap_err().error.to_string()
    };
    assert_eq!(refused(&mut engine, json!([profile("")])), "Tuning profile must have a name");
    assert_eq!(refused(&mut engine, json!([profile("A"), profile("A")])), "Tuning profile name already in use");
    let mut twice = profile("A");
    twice["tracks"] = json!([track, track]);
    assert_eq!(refused(&mut engine, json!([twice])), "Duplicated signal layer configuration in tuning profile");
}

#[test]
fn pin_map_writes_both_cells_of_a_pair_and_refuses_a_map_of_the_wrong_shape() {
    let (mut engine, pro, _) = open_copy("pic_programmer", "pin-map");
    let mut page = engine.query("setup", &json!({ "page": "pin_map" })).unwrap();
    assert_eq!(page["pin_map"][1][1], 2, "output to output is an error in KiCad's default map");
    page["pin_map"][0][1] = json!(1);
    page["pin_map"][1][0] = json!(1);
    apply(&mut engine, "pin_map.set", page.clone());
    let file: Value = serde_json::from_str(&saved(&mut engine, &pro)).unwrap();
    assert_eq!(file["erc"]["pin_map"], page["pin_map"]);
    assert_eq!(engine.query("setup", &json!({ "page": "pin_map" })).unwrap(), page);
    let mut short = page.clone();
    short["pin_map"].as_array_mut().unwrap().pop();
    let error = engine.apply_batch(&[Call { command: "pin_map.set".into(), args: short }]).unwrap_err();
    assert_eq!(error.error.to_string(), "The argument 'pin_map': the map is 12 rows of 12 levels from 0 to 3.");
    engine.undo().unwrap();
    assert_eq!(engine.query("setup", &json!({ "page": "pin_map" })).unwrap()["pin_map"][0][1], 0);
}

#[test]
fn bus_aliases_split_member_words_keep_name_order_and_refuse_a_repeated_name() {
    let (mut engine, pro, _) = open_copy("pic_programmer", "bus-aliases");
    let aliases = json!([
        { "name": "data", "members": ["D0 D1", "", "D2"] },
        { "name": "ADDR", "members": ["A0", "  A1 "] },
    ]);
    apply(&mut engine, "bus_aliases.set", json!({ "aliases": aliases }));
    let expected = json!({ "ADDR": ["A0", "A1"], "data": ["D0", "D1", "D2"] });
    let file: Value = serde_json::from_str(&saved(&mut engine, &pro)).unwrap();
    assert_eq!(file["schematic"]["bus_aliases"], expected);
    let data = BusAlias { name: "data".to_string(), members: vec!["D0".to_string(), "D1".to_string(), "D2".to_string()] };
    assert!(engine.design().schematic().bus_aliases.contains(&data));
    let page = engine.query("setup", &json!({ "page": "bus_aliases" })).unwrap();
    assert_eq!(page["aliases"][0]["name"], "ADDR");
    assert_eq!(page["aliases"][1], json!({ "name": "data", "members": ["D0", "D1", "D2"] }));
    let repeated = json!({ "aliases": [{ "name": "ADDR", "members": [] }, { "name": "ADDR", "members": ["A0"] }] });
    let error = engine.apply_batch(&[Call { command: "bus_aliases.set".into(), args: repeated }]).unwrap_err();
    assert_eq!(error.error.to_string(), "The argument 'aliases[1].name': Alias name 'ADDR' already in use.");
    engine.undo().unwrap();
    assert!(engine.design().schematic().bus_aliases.is_empty());
}

#[test]
fn schematic_formatting_writes_the_drawing_keys_and_the_design_reads_them() {
    let (mut engine, pro, _) = open_copy("complex_hierarchy", "sch-formatting");
    let page = engine.query("setup", &json!({ "page": "schematic_formatting" })).unwrap();
    assert_eq!((page["connection_grid_size"].clone(), page["default_text_size"].clone(), page["junction_size_choice"].clone()), (json!(12_700), json!(12_700), json!(3)));
    assert_eq!(page["operating_point_overlay_v_range"], "~V");
    apply(
        &mut engine,
        "schematic_formatting.set",
        json!({ "default_text_size": 15_240, "intersheets_ref_show": true, "operating_point_overlay_v_range": "mV", "text_offset_ratio": 0.2 }),
    );
    assert_eq!(engine.design().drawing.default_text_size, 15_240);
    assert!(engine.design().drawing.intersheets_ref_show);
    let file: Value = serde_json::from_str(&saved(&mut engine, &pro)).unwrap();
    let drawing = &file["schematic"]["drawing"];
    assert_eq!(
        (drawing["default_text_size"].clone(), drawing["intersheets_ref_show"].clone(), drawing["operating_point_overlay_v_range"].clone(), drawing["text_offset_ratio"].clone()),
        (json!(60.0), json!(true), json!("mV"), json!(0.2))
    );
    engine.undo().unwrap();
    assert_eq!(engine.design().drawing.default_text_size, 12_700);
    let call = Call { command: "schematic_formatting.set".to_string(), args: json!({ "connection_grid_size": 2_540 }) };
    assert_eq!(engine.apply_batch(&[call]).unwrap_err().error.to_string(), "Connection grid must be at least 25 mils.");
    let call = Call { command: "schematic_formatting.set".to_string(), args: json!({ "default_text_size": 127 }) };
    let refused = engine.apply_batch(&[call]).unwrap_err().error.to_string();
    assert!(refused.contains("5 mil to 1000 mil (0.127 mm to 25.4 mm)"), "{refused}");
    assert_eq!(engine.design().drawing.default_text_size, 12_700, "a refused value changes nothing");
}
