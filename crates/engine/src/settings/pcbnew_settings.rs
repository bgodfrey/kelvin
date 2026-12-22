// Port of KiCad 10.0.8 pcbnew/pcbnew_settings.cpp.

use serde_json::Value;
use crate::settings_struct;
use super::params::{Param, Prefixed, lambda_json};
use super::app_settings::{AppSettingsBase, WindowSettings};
use super::app_settings::{migrate_fix_lib_tree_column_width, migrate_lib_tree_width};
use super::json_settings::{erase, JsonSettings, SettingsLoc};
use crate::project::json;
use crate::settings::params::ParamValue;

settings_struct! {
    pub struct PcbnewSettings {
        group base: AppSettingsBase = AppSettingsBase::new("pcbnew"),
        group footprint_viewer_window: Prefixed<WindowSettings> = Prefixed::new("footprint_viewer", WindowSettings::new("pcbnew", 0, 0)),
        group footprint_wizard_window: Prefixed<WindowSettings> = Prefixed::new("footprint_wizard", WindowSettings::new("pcbnew", 0, 0)),
        param aui_show_layer_manager: bool = Param::new("aui.show_layer_manager", true),
        param aui_right_panel_width: i32 = Param::new("aui.right_panel_width", -1),
        param aui_net_inspector_width: i32 = Param::new("aui.net_inspector_width", -1),
        param aui_properties_panel_width: i32 = Param::new("aui.properties_panel_width", -1),
        param aui_properties_splitter_proportion: f32 = Param::new("aui.properties_splitter_proportion", 0.5f32),
        param aui_search_panel_height: i32 = Param::new("aui.search_panel_height", -1),
        param aui_search_panel_width: i32 = Param::new("aui.search_panel_width", -1),
        param aui_search_panel_dock_direction: i32 = Param::new("aui.search_panel_dock_direction", 3),
        param aui_appearance_panel_tab: i32 = Param::new("aui.appearance_panel_tab", 0).limits(0, 2),
        param aui_appearance_expand_layer_display: bool = Param::new("aui.appearance_expand_layer_display", false),
        param aui_appearance_expand_net_display: bool = Param::new("aui.appearance_expand_net_display", false),
        param aui_show_properties: bool = Param::new("aui.show_properties", true),
        param aui_show_search: bool = Param::new("aui.show_search", false),
        param aui_show_net_inspector: bool = Param::new("aui.show_net_inspector", false),
        param aui_design_blocks_show: bool = Param::new("aui.design_blocks_show", false),
        param aui_design_blocks_panel_docked_width: i32 = Param::new("aui.design_blocks_panel_docked_width", -1),
        param aui_design_blocks_panel_float_width: i32 = Param::new("aui.design_blocks_panel_float_width", -1),
        param aui_design_blocks_panel_float_height: i32 = Param::new("aui.design_blocks_panel_float_height", -1),
        param footprint_chooser_width: i32 = Param::new("footprint_chooser.width", -1),
        param footprint_chooser_height: i32 = Param::new("footprint_chooser.height", -1),
        param footprint_chooser_sash_h: i32 = Param::new("footprint_chooser.sash_h", -1),
        param footprint_chooser_sash_v: i32 = Param::new("footprint_chooser.sash_v", -1),
        param footprint_chooser_sort_mode: i32 = Param::new("footprint_chooser.sort_mode", 0),
        param footprint_chooser_filter_on_pin_count: bool = Param::new("footprint_chooser.filter_on_pin_count", false),
        param footprint_chooser_use_fp_filters: bool = Param::new("footprint_chooser.use_fp_filters", false),
        param editing_flip_left_right: bool = Param::new("editing.flip_left_right", false),
        param editing_esc_clears_net_highlight: bool = Param::new("editing.esc_clears_net_highlight", true),
        param editing_show_courtyard_collisions: bool = Param::new("editing.show_courtyard_collisions", true),
        param editing_magnetic_graphics: bool = Param::new("editing.magnetic_graphics", true),
        param editing_magnetic_pads: i32 = Param::new("editing.magnetic_pads", 1),
        param editing_magnetic_tracks: i32 = Param::new("editing.magnetic_tracks", 1),
        param editing_magnetic_all_layers: bool = Param::new("editing.magnetic_all_layers", false),
        param editing_polar_coords: bool = Param::new("editing.polar_coords", false),
        param editing_track_drag_action: i32 = Param::new("editing.track_drag_action", 1),
        param editing_arc_edit_mode: i32 = Param::new("editing.arc_edit_mode", 0),
        param editing_ctrl_click_highlight: bool = Param::new("editing.ctrl_click_highlight", false),
        param editing_pcb_angle_snap_mode: i32 = Param::new("editing.pcb_angle_snap_mode", 0),
        param editing_auto_fill_zones: bool = Param::new("editing.auto_fill_zones", false),
        param editing_allow_free_pads: bool = Param::new("editing.allow_free_pads", false),
        param import_keep_kicad_layer_names: bool = Param::new("import.keep_kicad_layer_names", false),
        param editing_rotation_angle: i32 = Param::new("editing.rotation_angle", 900),
        param pcb_display_graphic_items_fill: bool = Param::new("pcb_display.graphic_items_fill", true),
        param pcb_display_max_links_shown: i32 = Param::new("pcb_display.max_links_shown", 3).limits(0, 15),
        param pcb_display_graphics_fill: bool = Param::new("pcb_display.graphics_fill", true),
        param pcb_display_text_fill: bool = Param::new("pcb_display.text_fill", true),
        param pcb_display_net_names_mode: i32 = Param::new("pcb_display.net_names_mode", 3).limits(0, 3),
        param pcb_display_pad_clearance: bool = Param::new("pcb_display.pad_clearance", true),
        param pcb_display_pad_use_via_color_for_normal_th_padstacks: bool = Param::new("pcb_display.pad_use_via_color_for_normal_th_padstacks", false),
        param pcb_display_pad_fill: bool = Param::new("pcb_display.pad_fill", true),
        param pcb_display_pad_numbers: bool = Param::new("pcb_display.pad_numbers", true),
        param pcb_display_ratsnest_global: bool = Param::new("pcb_display.ratsnest_global", true),
        param pcb_display_ratsnest_footprint: bool = Param::new("pcb_display.ratsnest_footprint", true),
        param pcb_display_ratsnest_curved: bool = Param::new("pcb_display.ratsnest_curved", false),
        param pcb_display_ratsnest_thickness: f64 = Param::new("pcb_display.ratsnest_thickness", 0.5),
        param pcb_display_track_clearance_mode: i32 = Param::new("pcb_display.track_clearance_mode", 2),
        param pcb_display_track_fill: bool = Param::new("pcb_display.track_fill", true),
        param pcb_display_via_fill: bool = Param::new("pcb_display.via_fill", true),
        param pcb_display_origin_mode: i32 = Param::new("pcb_display.origin_mode", 0),
        param pcb_display_origin_invert_x_axis: bool = Param::new("pcb_display.origin_invert_x_axis", false),
        param pcb_display_origin_invert_y_axis: bool = Param::new("pcb_display.origin_invert_y_axis", false),
        param pcb_display_force_show_fields_when_fp_selected: bool = Param::new("pcb_display.force_show_fields_when_fp_selected", true),
        param pcb_display_live_3d_refresh: bool = Param::new("pcb_display.live_3d_refresh", false),
        param pcb_display_show_routing_plan: bool = Param::new("pcb_display.show_routing_plan", true),
        param pcb_display_show_page_borders: bool = Param::new("pcb_display.show_page_borders", true),
        param export_d356_do_not_export_unconnected_pads: bool = Param::new("export_d356.doNotExportUnconnectedPads", false),
        param action_plugins: Value = lambda_json("action_plugins", serde_json::json!([])),
        param footprint_viewer_zoom: f64 = Param::new("footprint_viewer.zoom", 1.0),
        param footprint_viewer_autozoom: bool = Param::new("footprint_viewer.autozoom", true),
        param footprint_viewer_lib_list_width: i32 = Param::new("footprint_viewer.lib_list_width", 200),
        param footprint_viewer_fp_list_width: i32 = Param::new("footprint_viewer.fp_list_width", 300),
        param system_last_footprint_lib_dir: String = Param::new("system.last_footprint_lib_dir", "".to_string()),
        param system_last_footprint3d_dir: String = Param::new("system.last_footprint3d_dir", "".to_string()),
        param drc_report_all_track_errors: bool = Param::new("DRC.report_all_track_errors", false),
        param drc_crossprobe: bool = Param::new("DRC.crossprobe", true),
        param drc_scroll_on_crossprobe: bool = Param::new("DRC.scroll_on_crossprobe", true),
    }
}

pub const PCBNEW_SCHEMA_VERSION: i32 = 5;

pub fn new_pcbnew_settings() -> JsonSettings<PcbnewSettings> {
    let mut settings = JsonSettings::new("pcbnew", SettingsLoc::User, PCBNEW_SCHEMA_VERSION);
    settings.register_migration(0, 1, migrate_rotation_angle);
    settings.register_migration(1, 2, migrate_auto_fill_zones);
    settings.register_migration(2, 3, migrate_fix_lib_tree_column_width);
    settings.register_migration(3, 4, migrate_lib_tree_width);
    settings.register_migration(4, 5, migrate_auto_fill_zones);
    settings
}

fn migrate_rotation_angle(internals: &mut Value) -> bool {
    if let Some(angle) = json::at(internals, "pcb_display.rotation_angle").and_then(i32::from_json) {
        json::set(internals, "editing.rotation_angle", Value::from(angle));
    }
    erase(internals, "pcb_display.rotation_angle");
    true
}

fn migrate_auto_fill_zones(internals: &mut Value) -> bool {
    json::set(internals, "editing.auto_fill_zones", Value::Bool(false));
    true
}
