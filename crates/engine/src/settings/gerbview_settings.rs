// Port of KiCad 10.0.8 gerbview/gerbview_settings.cpp.

use crate::settings_struct;
use super::params::{Param};
use super::app_settings::AppSettingsBase;
use super::json_settings::{JsonSettings, SettingsLoc};

settings_struct! {
    pub struct GerbviewSettings {
        group base: AppSettingsBase = AppSettingsBase::new("gerbview"),
        param appearance_show_border_and_titleblock: bool = Param::new("appearance.show_border_and_titleblock", false),
        param appearance_show_dcodes: bool = Param::new("appearance.show_dcodes", false),
        param appearance_show_negative_objects: bool = Param::new("appearance.show_negative_objects", false),
        param appearance_page_type: String = Param::text("appearance.page_type", "GERBER"),
        param appearance_show_page_limit: bool = Param::new("appearance.show_page_limit", false),
        param appearance_mode_opacity_value: f64 = Param::new("appearance.mode_opacity_value", 0.6),
        param system_drill_file_history: Vec<String> = Param::new("system.drill_file_history", Vec::<String>::new()),
        param system_zip_file_history: Vec<String> = Param::new("system.zip_file_history", Vec::<String>::new()),
        param system_job_file_history: Vec<String> = Param::new("system.job_file_history", Vec::<String>::new()),
        param gerber_to_pcb_layers: Vec<i32> = Param::new("gerber_to_pcb_layers", Vec::<i32>::new()),
        param gerber_to_pcb_copperlayers_count: i32 = Param::new("gerber_to_pcb_copperlayers_count", 2),
        param excellon_defaults_unit_mm: bool = Param::new("excellon_defaults.unit_mm", false),
        param excellon_defaults_lz_format: bool = Param::new("excellon_defaults.lz_format", true),
        param excellon_defaults_mm_integer_len: i32 = Param::new("excellon_defaults.mm_integer_len", 3).limits(2, 6),
        param excellon_defaults_mm_mantissa_len: i32 = Param::new("excellon_defaults.mm_mantissa_len", 3).limits(2, 6),
        param excellon_defaults_inch_integer_len: i32 = Param::new("excellon_defaults.inch_integer_len", 2).limits(2, 6),
        param excellon_defaults_inch_mantissa_len: i32 = Param::new("excellon_defaults.inch_mantissa_len", 4).limits(2, 6),
    }
}

pub const GERBVIEW_SCHEMA_VERSION: i32 = 0;

pub fn new_gerbview_settings() -> JsonSettings<GerbviewSettings> {
    JsonSettings::new("gerbview", SettingsLoc::User, GERBVIEW_SCHEMA_VERSION)
}
