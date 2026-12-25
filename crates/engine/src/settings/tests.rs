use std::fs;
use std::time::Duration;

use serde_json::Value;

use crate::project::json;
use crate::settings_struct;

use super::builtin_color_themes::{classic_theme, default_theme};
use super::color_settings::{color_map_params, create_builtin_color_settings, new_color_settings};
use super::common_settings::new_common_settings;
use super::bitmap2cmp_settings::new_bitmap2cmp_settings;
use super::cvpcb_settings::new_cvpcb_settings;
use super::eda_3d_viewer_settings::new_eda_3d_viewer_settings;
use super::eeschema_settings::new_eeschema_settings;
use super::footprint_editor_settings::new_footprint_editor_settings;
use super::gerbview_settings::new_gerbview_settings;
use super::json_settings::{JsonSettings, NestedSettings, SettingsLoc};
use super::kicad_settings::new_kicad_settings;
use super::params::{Param, Params};
use super::pcb_calculator_settings::new_pcb_calculator_settings;
use super::pcbnew_settings::new_pcbnew_settings;
use super::pl_editor_settings::new_pl_editor_settings;
use super::symbol_editor_settings::new_symbol_editor_settings;

settings_struct! {
    pub struct TestNested {
        param test_value: i32 = Param::new("test_value", 0),
        param extra_value: i32 = Param::new("extra_value", 42),
    }
}

settings_struct! {
    pub struct TestDisk {
        param value: i32 = Param::new("value", 0),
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

fn load_test_nested(parent: &JsonSettings<()>, reset_params_if_missing: bool) -> NestedSettings<TestNested> {
    let mut nested = NestedSettings::<TestNested>::new("test_nested", 0, "test_nested");
    nested.settings.reset_params_if_missing = reset_params_if_missing;
    let _ = nested.load_from_file(&parent.doc);
    nested
}

#[test]
fn explicit_save_detects_modifications() {
    let mut parent = memory_parent();
    seed_nested(&mut parent, serde_json::json!({"meta": {"version": 0}, "test_value": 5, "extra_value": 42}));

    let mut nested = load_test_nested(&parent, true);
    assert_eq!(nested.settings.values.test_value, 5);
    nested.settings.values.test_value = 99;

    assert!(nested.save_to_file(&mut parent.doc, false));
    assert_eq!(parent.doc.get::<i32>("test_nested.test_value"), Some(99));
    parent.doc.release_nested_settings(&mut nested);
}

#[test]
fn release_flushes_data_to_parent() {
    let mut parent = memory_parent();
    seed_nested(&mut parent, serde_json::json!({"meta": {"version": 0}, "test_value": 5}));

    let mut nested = load_test_nested(&parent, true);
    nested.settings.values.test_value = 77;
    parent.doc.modified = false;
    parent.doc.release_nested_settings(&mut nested);

    assert_eq!(parent.doc.get::<i32>("test_nested.test_value"), Some(77));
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
fn save_to_file_skips_write_when_contents_match() {
    let dir = crate::test_ref::scratch("settings-skips_write");
    let file = dir.join("test.json");
    let mut settings = JsonSettings::<TestDisk>::with_flags("test", SettingsLoc::None, 0, true, true, true);
    settings.values.value = 7;

    assert!(settings.save_to_file(Some(&dir), true));
    assert!(file.is_file());
    let original_modified = fs::metadata(&file).unwrap().modified().unwrap();
    std::thread::sleep(Duration::from_millis(50));

    settings.doc.modified = true;
    assert!(!settings.save_to_file(Some(&dir), false));
    assert_eq!(fs::metadata(&file).unwrap().modified().unwrap(), original_modified);

    settings.values.value = 99;
    settings.doc.modified = true;
    assert!(settings.save_to_file(Some(&dir), false));
    assert_ne!(fs::metadata(&file).unwrap().modified().unwrap(), original_modified);

    let _ = fs::remove_dir_all(&dir);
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
fn color_theme_not_rewritten_when_unchanged() {
    let dir = crate::test_ref::scratch("settings-theme");
    let stem = dir.join("theme").to_string_lossy().into_owned();
    let theme_path = dir.join("theme.json");

    let mut seed = new_color_settings(&stem, true);
    assert!(seed.save_to_file(None, true));

    let mut document = json::parse(&fs::read_to_string(&theme_path).unwrap()).unwrap();
    assert!(document.get("gerbview").is_some());
    document.as_object_mut().unwrap().remove("gerbview");
    fs::write(&theme_path, json::dump(&document)).unwrap();
    let before = fs::read_to_string(&theme_path).unwrap();

    let mut cfg = new_color_settings(&stem, true);
    cfg.load_from_file(None).unwrap();
    assert!(!cfg.save_to_file(None, false));
    assert_eq!(before, fs::read_to_string(&theme_path).unwrap());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn colour_theme_migrations_follow_the_source() {
    let mut theme = new_color_settings("legacy", true);
    theme.doc.internals = serde_json::json!({
        "meta": { "version": 0 },
        "fpedit": { "background": "rgb(1, 2, 3)" },
        "3d_viewer": { "copper": "rgba(10, 20, 30, 0.502)" },
        "board": { "grid": "rgb(4, 5, 6)" },
        "schematic": { "grid": "rgb(7, 8, 9)" },
    });
    assert!(theme.migrate(None));
    let migrated = &theme.doc.internals;
    assert_eq!(migrated["meta"]["version"], 5);
    assert!(migrated.get("fpedit").is_none());
    assert_eq!(migrated["board"]["via_hole"], "rgba(128, 102, 0, 0.800)");
    assert_eq!(migrated["3d_viewer"]["copper"], "rgb(10, 20, 30)");
    assert_eq!(migrated["board"]["page_limits"], "rgb(4, 5, 6)");
    assert_eq!(migrated["schematic"]["page_limits"], "rgb(7, 8, 9)");
}

fn defaults_round_trip<T: Params + Default>(make: fn() -> JsonSettings<T>, entries: usize) {
    let mut written = make();
    let text = written.format_as_string();

    let mut read = make();
    read.doc.internals = json::parse(&text).unwrap();
    read.doc.original = read.doc.internals.clone();
    read.load();
    assert_eq!(read.format_as_string(), text, "{}", written.filename);

    let top_level_entries = read.doc.internals.as_object().map_or(0, |members| members.len());
    assert!(top_level_entries >= entries, "{}: {top_level_entries} top-level keys", written.filename);
}

#[test]
fn every_settings_struct_round_trips_its_defaults() {
    defaults_round_trip(new_common_settings, 5);
    defaults_round_trip(new_kicad_settings, 3);
    defaults_round_trip(new_cvpcb_settings, 3);
    defaults_round_trip(new_bitmap2cmp_settings, 3);
    defaults_round_trip(new_pcbnew_settings, 10);
    defaults_round_trip(new_eeschema_settings, 10);
    defaults_round_trip(new_symbol_editor_settings, 5);
    defaults_round_trip(new_footprint_editor_settings, 5);
    defaults_round_trip(new_gerbview_settings, 3);
    defaults_round_trip(new_eda_3d_viewer_settings, 3);
    defaults_round_trip(new_pl_editor_settings, 3);
    defaults_round_trip(new_pcb_calculator_settings, 5);
}

#[test]
fn builtin_colour_themes_round_trip_through_json() {
    let themes = create_builtin_color_settings();
    assert_eq!(themes.len(), 2);

    let entries = color_map_params();
    assert_eq!(entries.len(), 290);
    assert_eq!(default_theme().len(), 246);
    assert_eq!(classic_theme().len(), 241);

    let mut classic_with_params = new_color_settings("classic", true);
    classic_with_params.values.display_name = themes[1].values.display_name.clone();
    classic_with_params.values.colors = themes[1].values.colors.clone();
    let mut default_with_params = new_color_settings("default", true);
    default_with_params.values = themes[0].values.clone();

    for mut theme in [default_with_params, classic_with_params] {
        let text = theme.format_as_string();
        let mut read = new_color_settings("round_trip", true);
        read.doc.internals = json::parse(&text).unwrap();
        read.doc.original = read.doc.internals.clone();
        read.load();

        assert_eq!(read.values.display_name, theme.values.display_name);
        for (path, key, _) in &entries {
            let built_in = theme.values.colors.get(key).cloned().unwrap_or_default();
            let loaded = read.values.get_color(*key);
            assert_eq!(built_in.to_css_string(), loaded.to_css_string(), "{path} in {}", theme.filename);
            assert!((built_in.r - loaded.r).abs() <= 0.5 / 255.0 + 1e-9, "{path} red");
            assert!((built_in.g - loaded.g).abs() <= 0.5 / 255.0 + 1e-9, "{path} green");
            assert!((built_in.b - loaded.b).abs() <= 0.5 / 255.0 + 1e-9, "{path} blue");
            assert!((built_in.a - loaded.a).abs() <= 0.5 / 255.0 + 0.0005 + 1e-9, "{path} alpha");
        }
        assert_eq!(read.format_as_string(), text, "{}", theme.filename);
    }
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

#[test]
fn the_bitmap_converter_file_of_schema_0_moves_its_layer_choice_to_the_new_order() {
    for (old, new) in [(0, 1), (1, 2), (2, 7), (3, 3), (4, 4), (5, 5), (6, 6), (9, 1)] {
        let dir = crate::test_ref::scratch(&format!("settings-{}", &format!("bitmap2cmp_{old}")));
        fs::write(dir.join("bitmap2component.json"), format!("{{\"meta\": {{\"filename\": \"bitmap2component.json\", \"version\": 0}}, \"last_mod_layer\": {old}, \"threshold\": 70}}")).unwrap();
        let mut settings = new_bitmap2cmp_settings();
        settings.load_from_file(Some(&dir)).unwrap();
        assert_eq!((settings.values.last_layer, settings.values.threshold), (new, 70), "from {old}");
        let _ = fs::remove_dir_all(&dir);
    }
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
fn resetting_all_settings_writes_the_defaults_and_keeps_the_file_history() {
    use super::maintenance::reset_to_defaults;
    let dir = crate::test_ref::scratch("settings-reset_all");
    let recent = vec!["C:/a/a.kicad_pro".to_owned()];
    saved(new_kicad_settings, &dir, |kicad| {
        kicad.base.params.system_file_history = recent.clone();
        kicad.pcm_lib_prefix = "X_".to_owned();
        kicad.pcm_lib_auto_add = false;
    });
    saved(new_common_settings, &dir, |common| common.system_clear_3d_cache_interval = 5);
    fs::create_dir_all(dir.join("colors")).unwrap();
    let mut theme = new_color_settings("user", false);
    theme.doc.set("board.background", serde_json::json!("rgb(1, 2, 3)"));
    theme.load();
    assert!(theme.save_to_file(Some(&dir.join("colors")), true));
    reset_to_defaults(&dir);
    let kicad = loaded_from(new_kicad_settings, &dir);
    assert_eq!((kicad.values.pcm_lib_prefix.as_str(), kicad.values.pcm_lib_auto_add), ("PCM_", true));
    assert_eq!(kicad.values.base.params.system_file_history, recent);
    assert_eq!(loaded_from(new_common_settings, &dir).values.system_clear_3d_cache_interval, 30);
    let fresh = crate::test_ref::scratch("settings-reset_all_fresh");
    saved(new_common_settings, &fresh, |_| {});
    let reset_common: Value = serde_json::from_str(&fs::read_to_string(dir.join("kicad_common.json")).unwrap()).unwrap();
    let mut fresh_common: Value = serde_json::from_str(&fs::read_to_string(fresh.join("kicad_common.json")).unwrap()).unwrap();
    fresh_common["meta"]["filename"] = Value::from("kicad_common.json");
    assert!(reset_common == fresh_common, "the common file equals a fresh one with its file name");
    fs::create_dir_all(fresh.join("colors")).unwrap();
    let mut untouched = new_color_settings("user", false);
    untouched.load();
    assert!(untouched.save_to_file(Some(&fresh.join("colors")), true));
    assert!(fs::read_to_string(dir.join("colors/user.json")).unwrap() == fs::read_to_string(fresh.join("colors/user.json")).unwrap(), "the theme file equals a fresh one");
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&fresh);
}

#[test]
fn resetting_the_do_not_show_again_dialogs_clears_only_those_values() {
    use super::maintenance::clear_do_not_show_again;
    let dir = crate::test_ref::scratch("settings-dont_show");
    saved(new_common_settings, &dir, |common| {
        common.do_not_show_again_zone_fill_warning = true;
        common.do_not_show_again_migrate_wrl_prompt = true;
        common.system_clear_3d_cache_interval = 7;
    });
    clear_do_not_show_again(&dir);
    let common = loaded_from(new_common_settings, &dir).values;
    assert!(!common.do_not_show_again_zone_fill_warning && !common.do_not_show_again_migrate_wrl_prompt);
    assert_eq!(common.system_clear_3d_cache_interval, 7);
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
