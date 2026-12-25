// Port of KiCad 10.0.8 pagelayout_editor/pl_editor_settings.cpp.

use crate::settings_struct;
use super::params::{Param};
use super::app_settings::AppSettingsBase;
use super::json_settings::{JsonSettings, SettingsLoc};

settings_struct! {
    pub struct PlEditorSettings {
        group base: AppSettingsBase = AppSettingsBase::new("pl_editor"),
        param properties_frame_width: i32 = Param::new("properties_frame_width", 150),
        param corner_origin: i32 = Param::new("corner_origin", 0),
        param black_background: bool = Param::new("black_background", false),
        param last_paper_size: String = Param::text("last_paper_size", "A3"),
        param last_custom_width: i32 = Param::new("last_custom_width", 17000),
        param last_custom_height: i32 = Param::new("last_custom_height", 11000),
        param last_was_portrait: bool = Param::new("last_was_portrait", false),
    }
}

pub const PL_EDITOR_SCHEMA_VERSION: i32 = 0;

pub fn new_pl_editor_settings() -> JsonSettings<PlEditorSettings> {
    JsonSettings::new("pl_editor", SettingsLoc::User, PL_EDITOR_SCHEMA_VERSION)
}
