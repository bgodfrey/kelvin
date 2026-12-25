// Port of KiCad 10.0.8 bitmap2component/bitmap2cmp_settings.cpp.

use serde_json::Value;

use crate::project::json;
use crate::settings_struct;

use super::app_settings::AppSettingsBase;
use super::json_settings::{JsonSettings, SettingsLoc};
use super::params::Param;

settings_struct! {
    pub struct Bitmap2cmpSettings {
        group base: AppSettingsBase = AppSettingsBase::new("bitmap2component"),
        param bitmap_file_name: String = Param::text("bitmap_file_name", ""),
        param converted_file_name: String = Param::text("converted_file_name", ""),
        param units: i32 = Param::new("units", 0),
        param threshold: i32 = Param::new("threshold", 50),
        param negative: bool = Param::new("negative", false),
        param last_format: i32 = Param::new("last_format", 0),
        param last_layer: i32 = Param::new("last_mod_layer", 0),
    }
}

pub const BITMAP2CMP_SCHEMA_VERSION: i32 = 1;

fn migrate_layer_order(internals: &mut Value) -> bool {
    let old = json::at(internals, "last_mod_layer").and_then(Value::as_i64).unwrap_or(0);
    let new = match old {
        1 => 2,
        2 => 7,
        3 => 3,
        4 => 4,
        5 => 5,
        6 => 6,
        _ => 1,
    };
    json::set(internals, "last_mod_layer", Value::from(new));
    true
}

pub fn new_bitmap2cmp_settings() -> JsonSettings<Bitmap2cmpSettings> {
    let mut settings = JsonSettings::new("bitmap2component", SettingsLoc::User, BITMAP2CMP_SCHEMA_VERSION);
    settings.register_migration(0, 1, migrate_layer_order);
    settings
}
