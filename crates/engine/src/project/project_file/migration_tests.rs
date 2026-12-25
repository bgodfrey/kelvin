use serde_json::{Value, json};

use super::ProjectFile;
use crate::settings::layer_ids::{GAL_LAYER_ID_START, LAYER_TRACKS, LAYER_VIAS};

fn file(document: Value) -> ProjectFile {
    ProjectFile::parse(&document.to_string()).expect("the document parses")
}

#[test]
fn project_migrate_layers_cases() {
    let cases: [(&str, fn()); 4] = [
        ("a_version_1_file_gets_the_layer_ids_of_version_9_and_the_names_of_the_render_layers", || {
            let render = |layer: i32| 125 + (layer - GAL_LAYER_ID_START);
            let mut project = file(json!({
                "meta": { "version": 1 },
                "board": { "layer_presets": [
                    { "name": "Front", "activeLayer": 31, "layers": [0, 31, 1, 44], "renderLayers": [render(LAYER_TRACKS), render(LAYER_VIAS)] }
                ] }
            }));
            assert!(project.migrate());
            assert_eq!(project.schema_version(), Some(3));
            let preset = project.get("board.layer_presets").unwrap()[0].clone();
            assert_eq!(preset["layers"], json!([0, 2, 4, 25]));
            assert_eq!(preset["activeLayer"], json!(2));
            assert_eq!(preset["renderLayers"], json!(["tracks", "vias"]));
            assert!(project.is_current_schema());
        }),
        ("a_version_2_file_keeps_its_layer_ids_and_only_the_render_layers_change", || {
            let mut project = file(json!({
                "meta": { "version": 2 },
                "board": { "layer_presets": [ { "name": "Back", "layers": [2], "renderLayers": [125 + (LAYER_TRACKS - GAL_LAYER_ID_START)] } ] }
            }));
            assert!(project.migrate());
            let preset = project.get("board.layer_presets").unwrap()[0].clone();
            assert_eq!(preset["layers"], json!([2]));
            assert_eq!(preset["renderLayers"], json!(["tracks"]));
        }),
        ("a_file_without_presets_or_of_the_current_version_is_left_as_it_is", || {
            let current = json!({ "meta": { "version": 3 }, "board": { "layer_presets": [ { "layers": [0], "renderLayers": ["tracks"] } ] } });
            let mut project = file(current.clone());
            assert!(project.migrate());
            assert_eq!(project.get("board").unwrap(), &current["board"]);
            let mut bare = file(json!({ "meta": { "version": 1 } }));
            assert!(bare.migrate());
            assert_eq!(bare.schema_version(), Some(3));
            let mut unnumbered = file(json!({ "board": {} }));
            assert!(unnumbered.migrate());
            assert_eq!(unnumbered.schema_version(), None);
        }),
        ("an_unknown_older_version_fails_and_stays_as_it_was", || {
            let mut project = file(json!({ "meta": { "version": 0 } }));
            assert!(!project.migrate());
            assert_eq!(project.schema_version(), Some(0));
        }),
    ];
    crate::test_ref::run_cases(&cases);
}

#[test]
fn net_settings_migration_cases() {
    let cases: [(&str, fn()); 2] = [
        ("net_settings_of_version_0_move_through_every_step_to_version_5", || {
            let mut project = file(json!({
                "meta": { "version": 3 },
                "net_settings": {
                    "meta": { "version": 0 },
                    "classes": [
                        { "name": "Default", "nets": [] },
                        { "name": "Power", "nets": ["~RESET", "VCC"] },
                        { "name": "Signal", "nets": ["D0"] }
                    ],
                    "netclass_assignments": { "CLK": "Signal", "SPARE": "" }
                }
            }));
            assert!(project.migrate());
            let nets = project.get("net_settings").unwrap();
            assert_eq!(nets["meta"]["version"], json!(5));
            assert_eq!(nets["classes"][1]["nets"], json!(["~{RESET}", "VCC"]), "version 1 writes the new overbar notation");
            assert_eq!(
                nets["netclass_patterns"],
                json!([{ "pattern": "~{RESET}", "netclass": "Power" }, { "pattern": "VCC", "netclass": "Power" }, { "pattern": "D0", "netclass": "Signal" }])
            );
            assert_eq!(nets["classes"][0]["priority"], json!(i32::MAX));
            assert_eq!(nets["classes"][1]["priority"], json!(0));
            assert_eq!(nets["classes"][2]["priority"], json!(1));
            assert_eq!(nets["netclass_assignments"], json!({ "CLK": ["Signal"], "SPARE": [] }));
            assert!(nets["classes"].as_array().unwrap().iter().all(|class| class["tuning_profile"] == json!("")));
        }),
        ("net_settings_of_version_4_only_gain_the_tuning_profile_and_a_current_version_is_untouched", || {
            let mut project = file(json!({ "net_settings": { "meta": { "version": 4 }, "classes": [{ "name": "Default", "priority": 7 }] } }));
            assert!(project.migrate());
            assert_eq!(project.get("net_settings.classes").unwrap()[0], json!({ "name": "Default", "priority": 7, "tuning_profile": "" }));
            let before = project.clone();
            assert!(project.migrate());
            assert_eq!(project, before);
        }),
    ];
    crate::test_ref::run_cases(&cases);
}

