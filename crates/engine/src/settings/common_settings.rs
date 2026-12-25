// Port of KiCad 10.0.8 common/settings/common_settings.cpp.

use std::fs;
use std::path::Path;

use serde_json::Value;
use crate::settings_struct;
use super::params::{Lambda, Param, ParamEnum, lambda_json};
use super::json_settings::{at_mut, erase, JsonSettings, SettingsLoc};
use crate::project::json;

settings_struct! {
    pub struct CommonSettings {
        param appearance_icon_theme: i32 = ParamEnum::new("appearance.icon_theme", 2, 0, 2),
        param appearance_app_theme: i32 = ParamEnum::new("appearance.app_theme", 2, 0, 2),
        param appearance_use_icons_in_menus: bool = Param::new("appearance.use_icons_in_menus", true),
        param appearance_show_scrollbars: bool = Param::new("appearance.show_scrollbars", false),
        param appearance_hicontrast_dimming_factor: f64 = Param::new("appearance.hicontrast_dimming_factor", f64::from(0.8_f32)),
        param appearance_text_editor_zoom: i32 = Param::new("appearance.text_editor_zoom", 0),
        param appearance_toolbar_icon_size: i32 = Param::new("appearance.toolbar_icon_size", 24).limits(16, 64),
        param appearance_grid_striping: bool = Param::new("appearance.grid_striping", false),
        param appearance_use_custom_cursors: bool = Param::new("appearance.use_custom_cursors", true),
        param appearance_zoom_correction_factor: f64 = Param::new("appearance.zoom_correction_factor", 1.0).limits(0.1, 10.0),
        param auto_backup_enabled: bool = Param::new("auto_backup.enabled", true),
        param auto_backup_format: i32 = ParamEnum::new("auto_backup.format", 0, 0, 1),
        param auto_backup_location: i32 = ParamEnum::new("auto_backup.location", 0, 0, 1),
        param auto_backup_limit_total_size: u64 = Param::new("auto_backup.limit_total_size", 104857600),
        param environment_vars: Value = lambda_json("environment.vars", serde_json::json!({})),
        param input_focus_follow_sch_pcb: bool = Param::new("input.focus_follow_sch_pcb", false),
        param input_auto_pan: bool = Param::new("input.auto_pan", true),
        param input_auto_pan_acceleration: i32 = Param::new("input.auto_pan_acceleration", 5),
        param input_center_on_zoom: bool = Param::new("input.center_on_zoom", false),
        param input_immediate_actions: bool = Param::new("input.immediate_actions", true),
        param input_warp_mouse_on_move: bool = Param::new("input.warp_mouse_on_move", false),
        param input_horizontal_pan: bool = Param::new("input.horizontal_pan", true),
        param input_hotkey_feedback: bool = Param::new("input.hotkey_feedback", true),
        param input_zoom_acceleration: bool = Param::new("input.zoom_acceleration", false),
        param input_zoom_speed: i32 = Param::new("input.zoom_speed", 1),
        param input_zoom_speed_auto: bool = Param::new("input.zoom_speed_auto", true),
        param input_scroll_modifier_zoom: i32 = Param::new("input.scroll_modifier_zoom", 0),
        param input_scroll_modifier_pan_h: i32 = Param::new("input.scroll_modifier_pan_h", 308),
        param input_scroll_modifier_pan_v: i32 = Param::new("input.scroll_modifier_pan_v", 306),
        param input_motion_pan_modifier: i32 = Param::new("input.motion_pan_modifier", 0),
        param input_reverse_scroll_zoom: bool = Param::new("input.reverse_scroll_zoom", false),
        param input_reverse_scroll_pan_h: bool = Param::new("input.reverse_scroll_pan_h", false),
        param input_mouse_left: i32 = ParamEnum::new("input.mouse_left", -1, -2, 0),
        param input_mouse_middle: i32 = ParamEnum::new("input.mouse_middle", 2, 0, 3),
        param input_mouse_right: i32 = ParamEnum::new("input.mouse_right", 2, 0, 3),
        param spacemouse_rotate_speed: i32 = Param::new("spacemouse.rotate_speed", 5).limits(1, 10),
        param spacemouse_pan_speed: i32 = Param::new("spacemouse.pan_speed", 5).limits(1, 10),
        param spacemouse_reverse_rotate: bool = Param::new("spacemouse.reverse_rotate", false),
        param spacemouse_reverse_pan_x: bool = Param::new("spacemouse.reverse_pan_x", false),
        param spacemouse_reverse_pan_y: bool = Param::new("spacemouse.reverse_pan_y", false),
        param spacemouse_reverse_zoom: bool = Param::new("spacemouse.reverse_zoom", false),
        param graphics_canvas_type: i32 = Param::new("graphics.canvas_type", 1),
        param graphics_antialiasing_mode: i32 = Param::new("graphics.antialiasing_mode", 2).limits(0, 2),
        param system_local_history_debounce: i32 = Param::new("system.local_history_debounce", 5).limits(0, 100000),
        param system_text_editor: String = Param::text("system.text_editor", ""),
        param system_file_explorer: String = Param::text("system.file_explorer", if cfg!(windows) { "explorer.exe /n,/select,%F" } else { "" }),
        param system_file_history_size: i32 = Param::new("system.file_history_size", 9),
        param system_language: String = Param::text("system.language", "Default"),
        param system_pdf_viewer_name: String = Param::text("system.pdf_viewer_name", ""),
        param system_use_system_pdf_viewer: bool = Param::new("system.use_system_pdf_viewer", true),
        param system_working_dir: String = Param::text("system.working_dir", ""),
        param system_clear_3d_cache_interval: i32 = Param::new("system.clear_3d_cache_interval", 30),
        param do_not_show_again_zone_fill_warning: bool = Param::new("do_not_show_again.zone_fill_warning", false),
        param do_not_show_again_env_var_overwrite_warning: bool = Param::new("do_not_show_again.env_var_overwrite_warning", false),
        param do_not_show_again_scaled_3d_models_warning: bool = Param::new("do_not_show_again.scaled_3d_models_warning", false),
        param do_not_show_again_data_collection_prompt: bool = Param::new("do_not_show_again.data_collection_prompt", false),
        param do_not_show_again_update_check_prompt: bool = Param::new("do_not_show_again.update_check_prompt", false),
        param do_not_show_again_migrate_wrl_prompt: bool = Param::new("do_not_show_again.migrate_wrl_prompt", false),
        param embed_file_defaults_datasheet: bool = Param::new("embed_file_defaults.datasheet", true),
        param embed_file_defaults_drawing_sheet: bool = Param::new("embed_file_defaults.drawing_sheet", true),
        param embed_file_defaults_model_3d: bool = Param::new("embed_file_defaults.model_3d", false),
        param embed_file_defaults_sim_model: bool = Param::new("embed_file_defaults.sim_model", false),
        param relative_path_defaults_jobset_destination: bool = Param::new("relative_path_defaults.jobset_destination", false),
        param system_extra_3d_search_dirs: Vec<String> = Param::new("system.extra_3d_search_dirs", Vec::<String>::new()),
        param session_remember_open_files: bool = Param::new("session.remember_open_files", false),
        param session_pinned_symbol_libs: Vec<String> = Param::new("session.pinned_symbol_libs", Vec::<String>::new()),
        param session_pinned_fp_libs: Vec<String> = Param::new("session.pinned_fp_libs", Vec::<String>::new()),
        param session_pinned_design_block_libs: Vec<String> = Param::new("session.pinned_design_block_libs", Vec::<String>::new()),
        param package_manager_sash_pos: i32 = Param::new("package_manager.sash_pos", 380),
        param git_repositories: Value = lambda_json("git.repositories", serde_json::json!([])),
        param git_author_name: String = Param::text("git.authorName", ""),
        param git_author_email: String = Param::text("git.authorEmail", ""),
        param git_use_default_author: bool = Param::new("git.useDefaultAuthor", true),
        param git_enable_git: bool = Param::new("git.enableGit", true),
        param git_updat_interval: i32 = Param::new("git.updatInterval", 5),
        param api_interpreter_path: String = Param::text("api.interpreter_path", ""),
        param api_enable_server: bool = Param::new("api.enable_server", false),
        param dialog_controls: Value = Lambda::new("dialog.controls", serde_json::json!({}), Value::clone, dialog_controls_from_json).clear_unknown_keys(),
    }
}

pub const COMMON_SCHEMA_VERSION: i32 = 6;

fn dialog_controls_from_json(json: &Value) -> Value {
    let Some(dialogs) = json.as_object() else { return Value::Object(Default::default()) };
    Value::Object(
        dialogs
            .iter()
            .filter(|(_, dialog)| dialog.as_object().is_some_and(|controls| !controls.is_empty()))
            .map(|(name, dialog)| (name.clone(), dialog.clone()))
            .collect(),
    )
}
const WXK_CONTROL: i32 = 308;
const WXK_SHIFT: i32 = 306;
const MOUSE_DRAG_ACTION_SELECT: i32 = 0;
const MOUSE_DRAG_ACTION_DRAG_ANY: i32 = -2;
const BACKUP_FORMAT_ZIP: i32 = 1;

pub fn new_common_settings() -> JsonSettings<CommonSettings> {
    let mut settings = JsonSettings::new("kicad_common", SettingsLoc::User, COMMON_SCHEMA_VERSION);
    settings.register_migration(0, 1, migrate_schema_0_to_1);
    settings.register_migration(1, 2, migrate_schema_1_to_2);
    settings.register_directory_migration(2, 3, migrate_schema_2_to_3);
    settings.register_migration(3, 4, migrate_schema_3_to_4);
    settings.register_migration(4, 5, migrate_schema_4_to_5);
    settings.register_migration(5, 6, migrate_schema_5_to_6);
    settings
}

fn migrate_schema_0_to_1(internals: &mut Value) -> bool {
    let mousewheel_pan = json::at(internals, "input.mousewheel_pan").and_then(Value::as_bool);
    if mousewheel_pan.is_some() {
        erase(internals, "input.mousewheel_pan");
    }
    let (horizontal_pan, pan_h, pan_v, zoom) = if mousewheel_pan == Some(true) { (true, WXK_SHIFT, 0, WXK_CONTROL) } else { (false, WXK_CONTROL, WXK_SHIFT, 0) };
    json::set(internals, "input.horizontal_pan", Value::Bool(horizontal_pan));
    json::set(internals, "input.scroll_modifier_pan_h", Value::from(pan_h));
    json::set(internals, "input.scroll_modifier_pan_v", Value::from(pan_v));
    json::set(internals, "input.scroll_modifier_zoom", Value::from(zoom));
    true
}

fn migrate_schema_1_to_2(internals: &mut Value) -> bool {
    let prefer_selection = json::at(internals, "input.prefer_select_to_drag").and_then(Value::as_bool);
    if prefer_selection.is_some() {
        erase(internals, "input.prefer_select_to_drag");
    }
    let action = if prefer_selection == Some(true) { MOUSE_DRAG_ACTION_SELECT } else { MOUSE_DRAG_ACTION_DRAG_ANY };
    json::set(internals, "input.mouse_left", Value::from(action));
    true
}

struct Legacy3dSearchPath {
    alias: String,
    pathvar: String,
}

fn read_legacy_3d_hollerith(line: &str, index: &mut usize) -> Option<String> {
    let bytes = line.as_bytes();
    if *index >= bytes.len() {
        return None;
    }
    let mut i2 = line[*index..].find('"')? + *index + 1;
    if i2 >= bytes.len() {
        return None;
    }
    let digits_start = i2;
    while bytes.get(i2).is_some_and(u8::is_ascii_digit) {
        i2 += 1;
    }
    let digits = &line[digits_start..i2];
    let colon = bytes.get(i2).copied();
    i2 += 1;
    if digits.is_empty() || colon != Some(b':') {
        return None;
    }
    let chars: usize = digits.parse().ok()?;
    if i2 + chars >= bytes.len() {
        return None;
    }
    let result = String::from_utf8_lossy(&bytes[i2..i2 + chars]).into_owned();
    i2 += chars;
    if bytes.get(i2) != Some(&b'"') {
        return None;
    }
    *index = i2 + 1;
    Some(result)
}

fn read_legacy_3d_resolver_cfg(text: &str) -> Vec<Legacy3dSearchPath> {
    const SYSTEM_ALIASES: [&str; 5] = ["${KICAD10_3DMODEL_DIR}", "${KIPRJMOD}", "$(KIPRJMOD)", "${KISYS3DMOD}", "$(KISYS3DMOD)"];
    let mut paths = Vec::new();
    for (index, line) in text.split('\n').enumerate() {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.is_empty() {
            continue;
        }
        if index == 0 && line.starts_with("#V") {
            continue;
        }
        let mut at = 0;
        let Some(alias) = read_legacy_3d_hollerith(line, &mut at) else { continue };
        if SYSTEM_ALIASES.contains(&alias.as_str()) {
            continue;
        }
        let Some(pathvar) = read_legacy_3d_hollerith(line, &mut at) else { continue };
        if read_legacy_3d_hollerith(line, &mut at).is_none() {
            continue;
        }
        paths.push(Legacy3dSearchPath { alias, pathvar });
    }
    paths
}

fn environment_variable_name(alias: &str) -> String {
    alias.to_uppercase().replace('-', "_").chars().filter(|c| matches!(c, 'A'..='Z' | '0'..='9' | '_')).collect()
}

fn migrate_schema_2_to_3(internals: &mut Value, settings_dir: Option<&Path>) -> bool {
    let Some(config) = settings_dir.map(|dir| dir.join("3d").join("3Dresolver.cfg")) else { return true };
    let Ok(bytes) = fs::read(&config) else { return true };
    for path in read_legacy_3d_resolver_cfg(&String::from_utf8_lossy(&bytes)) {
        let key = environment_variable_name(&path.alias);
        if json::at(internals, "environment.vars").and_then(|vars| vars.get(&key)).is_none() {
            json::set(internals, &format!("environment.vars.{key}"), Value::String(path.pathvar.trim().to_string()));
        }
    }
    let _ = fs::remove_file(&config);
    true
}

fn shift_columns(list: &str) -> String {
    list.split_whitespace().filter_map(|token| token.parse::<i64>().ok()).map(|column| if column >= 10 { column + 1 } else { column }.to_string()).collect::<Vec<_>>().join(" ")
}

fn migrate_schema_3_to_4(internals: &mut Value) -> bool {
    for path in ["netclass_panel.eeschema_shown_columns", "netclass_panel.pcbnew_shown_columns"] {
        let Some(old) = json::at(internals, path).and_then(Value::as_str).map(str::to_string) else {
            return true;
        };
        json::set(internals, path, Value::String(shift_columns(&old)));
    }
    true
}

fn migrate_schema_4_to_5(internals: &mut Value) -> bool {
    let Some(controls) = at_mut(internals, "dialog.controls").and_then(Value::as_object_mut) else {
        return true;
    };
    for dialog in controls.values_mut() {
        let Some(geometry) = dialog.get_mut("__geometry").and_then(Value::as_object_mut) else {
            continue;
        };
        let width = geometry.get("w").and_then(Value::as_i64).unwrap_or(0);
        let height = geometry.get("h").and_then(Value::as_i64).unwrap_or(0);
        geometry.insert("w".to_string(), Value::from(width));
        geometry.insert("h".to_string(), Value::from(height));
        geometry.remove("dip");
    }
    true
}

fn migrate_schema_5_to_6(internals: &mut Value) -> bool {
    if json::at(internals, "auto_backup.format").is_none() {
        json::set(internals, "auto_backup.format", Value::from(BACKUP_FORMAT_ZIP));
    }
    true
}
