// Port of KiCad 10.0.8 common/settings/kicad_settings.cpp.

use serde_json::Value;
use crate::settings_struct;
use super::params::{Param, Point, Size, lambda_json};
use super::app_settings::AppSettingsBase;
use super::json_settings::{JsonSettings, SettingsError, SettingsLoc};

settings_struct! {
    pub struct KicadSettings {
        group base: AppSettingsBase = AppSettingsBase::new("kicad"),
        param appearance_left_frame_width: i32 = Param::new("appearance.left_frame_width", 200),
        param aui_show_history_panel: bool = Param::new("aui.show_history_panel", false),
        param system_open_projects: Vec<String> = Param::new("system.open_projects", Vec::<String>::new()),
        param system_last_design_block_lib_dir: String = Param::text("system.last_design_block_lib_dir", ""),
        param system_last_update_check_time: String = Param::text("system.last_update_check_time", ""),
        param system_last_received_update: String = Param::text("system.last_received_update", ""),
        param system_check_for_kicad_updates: bool = Param::new("system.check_for_kicad_updates", true),
        param template_window_pos: Point = Param::new("template.window.pos", Point { x: -1, y: -1 }),
        param template_window_size: Size = Param::new("template.window.size", Size { width: -1, height: -1 }),
        param template_last_used: String = Param::text("template.last_used", ""),
        param template_recent_templates: Vec<String> = Param::new("template.recent_templates", Vec::<String>::new()),
        param template_filter: i32 = Param::new("template.filter", 0),
        param template_browsed_path: String = Param::text("template.browsed_path", ""),
        param kelvin_new_project_fab: String = Param::text("kelvin.new_project.fab", ""),
        param pcm_repositories: Value = lambda_json("pcm.repositories", serde_json::json!([{"name": "KiCad official repository", "url": "https://repository.kicad.org/repository.json"}])),
        param libraries_overrides: Value = lambda_json("libraries.overrides", serde_json::json!({})),
        param pcm_last_download_dir: String = Param::text("pcm.last_download_dir", ""),
        param pcm_check_for_updates: bool = Param::new("pcm.check_for_updates", true),
        param pcm_lib_auto_add: bool = Param::new("pcm.lib_auto_add", true),
        param pcm_lib_auto_remove: bool = Param::new("pcm.lib_auto_remove", true),
        param pcm_lib_prefix: String = Param::text("pcm.lib_prefix", "PCM_"),
        param pcm_last_selected_repo_id: String = Param::text("pcm.last_selected_repo_id", ""),
    }
}

pub const KICAD_SCHEMA_VERSION: i32 = 0;

pub fn new_kicad_settings() -> JsonSettings<KicadSettings> {
    JsonSettings::new("kicad", SettingsLoc::User, KICAD_SCHEMA_VERSION)
}

pub fn read_manager_settings(dir: &std::path::Path) -> Result<JsonSettings<KicadSettings>, SettingsError> {
    let mut settings = new_kicad_settings();
    match settings.load_from_file(Some(dir)) {
        Ok(()) | Err(SettingsError::Missing(_)) => Ok(settings),
        Err(why) => Err(why),
    }
}
