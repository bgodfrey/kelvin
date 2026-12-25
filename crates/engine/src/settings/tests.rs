use std::fs;

use serde_json::Value;

use crate::project::json;
use crate::settings_struct;

use super::common_settings::new_common_settings;
use super::eeschema_settings::new_eeschema_settings;
use super::json_settings::{JsonSettings, NestedSettings, SettingsLoc};
use super::kicad_settings::new_kicad_settings;
use super::params::{Param, Params};

settings_struct! {
    pub struct TestNested {
        param test_value: i32 = Param::new("test_value", 0),
        param extra_value: i32 = Param::new("extra_value", 42),
    }
}

settings_struct! {
    pub struct TestDiskParent {
        param own_value: i32 = Param::new("own_value", 0),
    }
}

fn memory_parent() -> JsonSettings<()> {
    JsonSettings::with_flags("test_parent", SettingsLoc::None, 0, false, false, false)
}

fn seed_nested(parent: &mut JsonSettings<()>, nested_json: Value) {
    parent.doc.set("test_nested", nested_json);
}

fn migrate_added_field(internals: &mut Value) -> bool {
    json::set(internals, "migrated_field", Value::from(7));
    true
}

#[test]
fn migration_flushes_to_parent() {
    let mut parent = memory_parent();
    seed_nested(&mut parent, serde_json::json!({"meta": {"version": 0}}));

    let mut nested = NestedSettings::<()>::new("test_nested", 1, "test_nested");
    nested.settings.register_migration(0, 1, migrate_added_field);
    let _ = nested.load_from_file(&parent.doc);

    assert!(nested.save_to_file(&mut parent.doc, false));
    assert_eq!(parent.doc.get::<i32>("test_nested.meta.version"), Some(1));
    assert_eq!(parent.doc.get::<i32>("test_nested.migrated_field"), Some(7));
    parent.doc.release_nested_settings(&mut nested);
}

#[test]
fn released_nested_change_persists_to_disk() {
    let dir = crate::test_ref::scratch("settings-released_nested");
    let file = dir.join("parent.json");
    let mut parent = JsonSettings::<TestDiskParent>::with_flags("parent", SettingsLoc::None, 0, true, true, true);

    let mut nested = load_test_nested_in(&parent);
    nested.settings.values.test_value = 5;
    parent.doc.release_nested_settings(&mut nested);
    assert!(parent.save_to_file(Some(&dir), true));
    assert!(file.is_file());

    nested.settings.values.test_value = 123;
    parent.doc.release_nested_settings(&mut nested);
    assert!(parent.save_to_file(Some(&dir), false));

    let on_disk = json::parse(&fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(on_disk["test_nested"]["test_value"], 123);
    let _ = fs::remove_dir_all(&dir);
}

fn load_test_nested_in(parent: &JsonSettings<TestDiskParent>) -> NestedSettings<TestNested> {
    let mut nested = NestedSettings::<TestNested>::new("test_nested", 0, "test_nested");
    let _ = nested.load_from_file(&parent.doc);
    nested
}

#[test]
fn default_fill_does_not_churn_existing_file() {
    let dir = crate::test_ref::scratch("settings-churn");
    let file = dir.join("parent.json");
    let mut parent = JsonSettings::<TestDiskParent>::with_flags("parent", SettingsLoc::None, 0, true, true, true);
    parent.doc.set("test_nested", serde_json::json!({"meta": {"version": 0}, "test_value": 5}));
    assert!(parent.save_to_file(Some(&dir), true));

    let before = fs::read_to_string(&file).unwrap();
    assert!(!before.contains("extra_value"));

    let mut nested = load_test_nested_in(&parent);
    parent.doc.release_nested_settings(&mut nested);

    assert!(!parent.save_to_file(Some(&dir), false));
    assert_eq!(before, fs::read_to_string(&file).unwrap());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn layer_presets_read_and_write_as_param_layer_preset_3d() {
    use super::eda_3d_viewer_settings::{LayerPreset3d, LayerPresets3d};
    use super::layer_ids::{LAYER_3D_BOARD, LAYER_3D_SOLDERMASK_TOP, LAYER_3D_USER_3};
    use super::params::ParamValue;

    let file = serde_json::json!([
        {
            "name": "Blue mask",
            "layers": ["user_45", "board", "3d_axes", "copper", "no_such_layer", 7],
            "colors": [
                { "layer": "soldermask_top", "color": "rgb(26, 51, 204)" },
                { "layer": "user_3", "color": "rgba(0, 0, 0, 0.502)" },
                { "layer": "no_such_layer", "color": "rgb(1, 2, 3)" }
            ]
        },
        { "layers": ["board"] },
        { "name": "Defaults" }
    ]);
    let presets = LayerPresets3d::from_json(&file).expect("a list of presets reads");
    assert_eq!(presets.0.len(), 2);
    let blue = &presets.0[0];
    assert_eq!(blue.colors.len(), 2);
    assert_eq!(blue.colors[&LAYER_3D_SOLDERMASK_TOP].to_css_string(), "rgb(26, 51, 204)");
    assert_eq!(blue.colors[&LAYER_3D_USER_3].to_css_string(), "rgba(0, 0, 0, 0.502)");
    assert!(blue.layers.test(LAYER_3D_BOARD));
    assert!(presets.0[1].colors.is_empty());
    assert_eq!(presets.0[1].layers, LayerPreset3d::new("Defaults").layers);

    let written = presets.to_json();
    assert_eq!(written[0]["layers"], serde_json::json!(["3d_axes", "board", "copper", "user_45"]));
    assert_eq!(written[0]["colors"].as_array().map(Vec::len), Some(16), "the 15 default layers and user_3");
    let colors = written[0]["colors"].as_array().unwrap();
    assert!(colors.contains(&serde_json::json!({ "layer": "soldermask_top", "color": "rgb(26, 51, 204)" })));
    assert!(colors.contains(&serde_json::json!({ "layer": "board", "color": "rgb(0, 0, 0)" })), "a default layer that the preset does not name is written black, as kicad-cli does");
    let reread = LayerPresets3d::from_json(&written).expect("written presets read");
    assert_eq!(reread.to_json(), written);

    assert_eq!(LayerPresets3d::from_json(&serde_json::json!([])), None);
    assert_eq!(LayerPresets3d::from_json(&serde_json::json!({ "name": "x" })), None);
}

fn saved<T: Params + Default>(new: fn() -> JsonSettings<T>, dir: &std::path::Path, change: impl FnOnce(&mut T)) {
    let mut settings = new();
    let _ = settings.load_from_file(Some(dir));
    change(&mut settings.values);
    assert!(settings.save_to_file(Some(dir), true));
}

fn loaded_from<T: Params + Default>(new: fn() -> JsonSettings<T>, dir: &std::path::Path) -> JsonSettings<T> {
    let mut settings = new();
    settings.load_from_file(Some(dir)).unwrap();
    settings
}

#[test]
fn clearing_the_file_history_empties_the_open_recent_lists_and_keeps_every_other_value() {
    use super::maintenance::clear_file_history;
    let dir = crate::test_ref::scratch("settings-clear_history");
    let recent = vec!["C:/a/a.kicad_pro".to_owned(), "C:/b/b.kicad_pro".to_owned()];
    saved(new_kicad_settings, &dir, |kicad| {
        kicad.base.params.system_file_history = recent.clone();
        kicad.pcm_lib_prefix = "X_".to_owned();
    });
    saved(new_eeschema_settings, &dir, |eeschema| eeschema.base.params.system_file_history = recent.clone());
    clear_file_history(&dir);
    let kicad = loaded_from(new_kicad_settings, &dir);
    assert!(kicad.values.base.params.system_file_history.is_empty());
    assert_eq!(kicad.values.pcm_lib_prefix, "X_");
    assert!(loaded_from(new_eeschema_settings, &dir).values.base.params.system_file_history.is_empty());
    assert!(!dir.join("pcbnew.json").exists(), "a settings file that does not exist is not made");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_settings_file_that_does_not_parse_is_kept_aside_before_it_is_written_over() {
    let dir = crate::test_ref::scratch("settings-unreadable");
    let file = dir.join("kicad_common.json");
    let broken = "{ \"system\": { \"text_editor\": \"mine\" }, ";
    fs::write(&file, broken).unwrap();
    let mut settings = new_common_settings();
    assert!(settings.load_from_file(Some(&dir)).is_err());
    assert_eq!(crate::settings::maintenance::unreadable_settings(&dir), [file.clone()]);
    settings.values.system_text_editor = "changed in this run".to_owned();
    assert!(settings.save_to_file(Some(&dir), false));
    let copies = || {
        let mut found: Vec<String> = fs::read_dir(&dir).unwrap().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).filter(|name| name != "kicad_common.json").collect();
        found.sort();
        found
    };
    assert_eq!(copies(), ["kicad_common.json.unreadable"]);
    assert_eq!(fs::read_to_string(dir.join("kicad_common.json.unreadable")).unwrap(), broken);
    json::parse(&fs::read_to_string(&file).unwrap()).expect("the new file parses");

    assert!(settings.save_to_file(Some(&dir), true));
    assert_eq!(copies(), ["kicad_common.json.unreadable"], "a file that parses is not copied");
    fs::write(&file, "also broken").unwrap();
    assert!(settings.save_to_file(Some(&dir), true));
    assert_eq!(copies(), ["kicad_common.json.unreadable", "kicad_common.json.unreadable-1"]);
    assert_eq!(fs::read_to_string(dir.join("kicad_common.json.unreadable")).unwrap(), broken, "the first copy stays");
}
