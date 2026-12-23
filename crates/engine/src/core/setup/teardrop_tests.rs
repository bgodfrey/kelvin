use serde_json::{Value, json};

use super::board_rules::read_teardrops;
use super::tests::{apply, open_copy};
use crate::pcb::board::Board;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::project::project_file::ProjectFile;

#[test]
fn a_curved_legacy_option_stays_curved_for_every_target_after_a_save_and_reload() {
    let text = r#"{ "board": { "design_settings": {
        "teardrop_options": [{ "td_curve_segcount": 1, "td_allow_use_two_tracks": false }],
        "teardrop_parameters": [{ "td_target_name": "td_round_shape" }, { "td_target_name": "td_track_end", "td_enabled": true }]
    } } }"#;
    let mut file = ProjectFile::parse(text).unwrap();
    file.complete_for_save("x");
    let reloaded = ProjectFile::parse(&file.write()).unwrap();
    let page = read_teardrops(&reloaded);
    for target in ["round", "rect", "track"] {
        assert_eq!((page[target]["curved_edges"].as_bool(), page[target]["allow_two_tracks"].as_bool()), (Some(true), Some(false)), "{target}");
    }
    assert!(BoardDesignSettings::load(Some(&reloaded), &Board::default()).teardrop_track.curved_edges);
}

#[test]
fn t_junction_settings_are_stored_beside_the_teardrop_arrays_of_kicad_and_not_inside_them() {
    let (mut engine, pro, _) = open_copy("pic_programmer", "t-junction-store");
    apply(&mut engine, "teardrops.set", json!({ "t_junction": { "enabled": true, "max_length": 2_500_000 } }));
    engine.save().unwrap();
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&pro).unwrap()).unwrap();
    let settings = &saved["board"]["design_settings"];
    assert_eq!((settings["teardrop_t_junction"]["td_enabled"].clone(), settings["teardrop_t_junction"]["td_maxlen"].clone()), (json!(true), json!(2.5)));
    assert_eq!(settings["teardrop_parameters"].as_array().map(Vec::len), Some(3));
    assert!(settings["teardrop_options"][0].get("td_ontjunction").is_none());
}

fn with_sparse_extension(name: &str) -> (crate::core::Engine, std::path::PathBuf, String) {
    let (engine, pro, _) = open_copy("pic_programmer", name);
    drop(engine);
    let mut file = ProjectFile::parse(&std::fs::read_to_string(&pro).unwrap()).unwrap();
    file.set("board.design_settings.teardrop_t_junction", json!({ "td_enabled": true, "x_extension": 5 }));
    let text = file.write();
    std::fs::write(&pro, &text).unwrap();
    (crate::core::Engine::open(&pro).unwrap(), pro, text)
}

#[test]
fn writing_the_teardrop_page_back_unchanged_keeps_the_bytes_of_a_sparse_t_junction_object() {
    let (mut engine, pro, before) = with_sparse_extension("t-junction-sparse-unchanged");
    let page = engine.query("setup", &json!({ "page": "teardrops" })).unwrap();
    apply(&mut engine, "teardrops.set", page);
    engine.save().unwrap();
    assert_eq!(std::fs::read_to_string(&pro).unwrap(), before);
}

#[test]
fn changing_one_t_junction_field_patches_that_field_and_keeps_the_rest_of_the_object() {
    let (mut engine, pro, _) = with_sparse_extension("t-junction-sparse-patched");
    apply(&mut engine, "teardrops.set", json!({ "t_junction": { "max_length": 3_000_000 } }));
    engine.save().unwrap();
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&pro).unwrap()).unwrap();
    assert_eq!(saved["board"]["design_settings"]["teardrop_t_junction"], json!({ "td_enabled": true, "x_extension": 5, "td_maxlen": 3.0 }));
}
