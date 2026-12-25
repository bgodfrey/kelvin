// Port of KiCad 10.0.8 common/settings/cvpcb_settings.cpp.

use crate::settings_struct;
use super::params::{Param, Prefixed};
use super::app_settings::{AppSettingsBase, WindowSettings};
use super::json_settings::{JsonSettings, SettingsLoc};

settings_struct! {
    pub struct CvpcbSettings {
        group base: AppSettingsBase = AppSettingsBase::new("cvpcb"),
        group footprint_viewer_window: Prefixed<WindowSettings> = Prefixed::new("footprint_viewer", WindowSettings::new("cvpcb", 0, 0)),
        param filter_footprint: i32 = Param::new("filter_footprint", 0),
        param filter_footprint_text: String = Param::text("filter_footprint_text", ""),
        param libraries_pane_width: i32 = Param::new("libraries_pane_width", 0),
        param footprints_pane_width: i32 = Param::new("footprints_pane_width", 0),
        param footprint_viewer_zoom: f64 = Param::new("footprint_viewer.zoom", 1.0),
        param footprint_viewer_autozoom: bool = Param::new("footprint_viewer.autozoom", true),
        param footprint_viewer_angle_snap_mode: i32 = Param::new("footprint_viewer.angle_snap_mode", 1),
        param footprint_viewer_show_pad_fill: bool = Param::new("footprint_viewer.show_pad_fill", true),
        param footprint_viewer_show_pad_number: bool = Param::new("footprint_viewer.show_pad_number", true),
        param footprint_viewer_show_text_fill: bool = Param::new("footprint_viewer.show_text_fill", true),
        param footprint_viewer_show_graphic_fill: bool = Param::new("footprint_viewer.show_graphic_fill", true),
    }
}

pub const CVPCB_SCHEMA_VERSION: i32 = 0;

pub fn new_cvpcb_settings() -> JsonSettings<CvpcbSettings> {
    JsonSettings::new("cvpcb", SettingsLoc::User, CVPCB_SCHEMA_VERSION)
}
