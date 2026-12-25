// Port of KiCad 10.0.8 pcbnew/footprint_editor_settings.cpp.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use serde_json::Value;
use crate::settings_struct;
use super::params::{Lambda, Param, ParamEnum, ParamScaled, lambda_json};
use super::app_settings::AppSettingsBase;
use super::app_settings::migrate_lib_tree_width;
use super::json_settings::{JsonSettings, SettingsLoc};
use super::layer_settings_utils::{migrate_to_named_render_layers, migrate_to_v9_layers, render_layer_from_visibility_string, visibility_layer_from_render_layer};
use super::layer_id::lset_name;
use super::layer_ids::{PCB_LAYER_ID_COUNT, RESCUE, UNSELECTED_LAYER, USER_5};
use crate::project::json;

settings_struct! {
    pub struct FootprintEditorSettings {
        group base: AppSettingsBase = AppSettingsBase::new("fpedit"),
        param window_lib_width: i32 = Param::new("window.lib_width", 250),
        param aui_show_layer_manager: bool = Param::new("aui.show_layer_manager", true),
        param aui_right_panel_width: i32 = Param::new("aui.right_panel_width", -1),
        param aui_appearance_panel_tab: i32 = Param::new("aui.appearance_panel_tab", 0).limits(0, 2),
        param aui_properties_panel_width: i32 = Param::new("aui.properties_panel_width", -1),
        param aui_properties_splitter_proportion: f32 = Param::new("aui.properties_splitter_proportion", 0.5f32),
        param aui_show_properties: bool = Param::new("aui.show_properties", true),
        param library_sort_mode: i32 = Param::new("library.sort_mode", 0),
        param system_last_import_export_path: String = Param::text("system.last_import_export_path", ""),
        param pcb_display_graphics_fill: bool = Param::new("pcb_display.graphics_fill", true),
        param pcb_display_text_fill: bool = Param::new("pcb_display.text_fill", true),
        param pcb_display_pad_fill: bool = Param::new("pcb_display.pad_fill", true),
        param pcb_display_pad_numbers: bool = Param::new("pcb_display.pad_numbers", true),
        param editing_magnetic_pads: i32 = Param::new("editing.magnetic_pads", 2),
        param editing_magnetic_graphics: bool = Param::new("editing.magnetic_graphics", true),
        param editing_magnetic_all_layers: bool = Param::new("editing.magnetic_all_layers", false),
        param editing_polar_coords: bool = Param::new("editing.polar_coords", false),
        param origin_invert_x_axis: bool = Param::new("origin_invert_x_axis", false),
        param origin_invert_y_axis: bool = Param::new("origin_invert_y_axis", false),
        param editing_rotation_angle: i32 = Param::new("editing.rotation_angle", 900),
        param editing_fp_angle_snap_mode: i32 = Param::new("editing.fp_angle_snap_mode", 1),
        param pcb_display_layer_presets: Value = Lambda::new("pcb_display.layer_presets", serde_json::json!([]), Value::clone, layer_presets_from_json),
        param pcb_display_active_layer_preset: String = Param::text("pcb_display.active_layer_preset", ""),
        param design_settings_default_footprint_text_items: Value = lambda_json("design_settings.default_footprint_text_items", serde_json::json!([["REF**", true, "F.SilkS"], ["", true, "F.Fab"], ["${REFERENCE}", true, "F.Fab"]])),
        param design_settings_default_footprint_layer_names: BTreeMap<String, String> = Param::new("design_settings.default_footprint_layer_names", BTreeMap::<String, String>::new()).clear_unknown_keys(),
        param design_settings_user_layer_count: i32 = Param::new("design_settings.user_layer_count", 4),
        param design_settings_silk_line_width: i32 = ParamScaled::new("design_settings.silk_line_width", 100000, 1e-6).limits(1, 100000000),
        param design_settings_silk_text_size_h: i32 = ParamScaled::new("design_settings.silk_text_size_h", 1000000, 1e-6).limits(1000, 250000000),
        param design_settings_silk_text_size_v: i32 = ParamScaled::new("design_settings.silk_text_size_v", 1000000, 1e-6).limits(1000, 250000000),
        param design_settings_silk_text_thickness: i32 = ParamScaled::new("design_settings.silk_text_thickness", 100000, 1e-6).limits(1, 250000000),
        param design_settings_silk_text_italic: bool = Param::new("design_settings.silk_text_italic", false),
        param design_settings_copper_line_width: i32 = ParamScaled::new("design_settings.copper_line_width", 200000, 1e-6).limits(1, 100000000),
        param design_settings_copper_text_size_h: i32 = ParamScaled::new("design_settings.copper_text_size_h", 1500000, 1e-6).limits(1000, 250000000),
        param design_settings_copper_text_size_v: i32 = ParamScaled::new("design_settings.copper_text_size_v", 1500000, 1e-6).limits(1000, 250000000),
        param design_settings_copper_text_thickness: i32 = ParamScaled::new("design_settings.copper_text_thickness", 300000, 1e-6).limits(1, 100000000),
        param design_settings_copper_text_italic: bool = Param::new("design_settings.copper_text_italic", false),
        param design_settings_edge_line_width: i32 = ParamScaled::new("design_settings.edge_line_width", 50000, 1e-6).limits(1, 100000000),
        param design_settings_courtyard_line_width: i32 = ParamScaled::new("design_settings.courtyard_line_width", 50000, 1e-6).limits(1, 100000000),
        param design_settings_fab_line_width: i32 = ParamScaled::new("design_settings.fab_line_width", 100000, 1e-6).limits(1, 100000000),
        param design_settings_fab_text_size_h: i32 = ParamScaled::new("design_settings.fab_text_size_h", 1000000, 1e-6).limits(1000, 250000000),
        param design_settings_fab_text_size_v: i32 = ParamScaled::new("design_settings.fab_text_size_v", 1000000, 1e-6).limits(1000, 250000000),
        param design_settings_fab_text_thickness: i32 = ParamScaled::new("design_settings.fab_text_thickness", 150000, 1e-6).limits(1, 250000000),
        param design_settings_fab_text_italic: bool = Param::new("design_settings.fab_text_italic", false),
        param design_settings_others_line_width: i32 = ParamScaled::new("design_settings.others_line_width", 100000, 1e-6).limits(1, 100000000),
        param design_settings_others_text_size_h: i32 = ParamScaled::new("design_settings.others_text_size_h", 1000000, 1e-6).limits(1000, 250000000),
        param design_settings_others_text_size_v: i32 = ParamScaled::new("design_settings.others_text_size_v", 1000000, 1e-6).limits(1000, 250000000),
        param design_settings_others_text_thickness: i32 = ParamScaled::new("design_settings.others_text_thickness", 150000, 1e-6).limits(1, 250000000),
        param design_settings_others_text_italic: bool = Param::new("design_settings.others_text_italic", false),
        param design_settings_dimensions_units: i32 = ParamEnum::new("design_settings.dimensions.units", 3, 0, 3),
        param design_settings_dimensions_precision: i32 = ParamEnum::new("design_settings.dimensions.precision", 4, 0, 9),
        param design_settings_dimensions_units_format: i32 = ParamEnum::new("design_settings.dimensions.units_format", 0, 0, 2),
        param design_settings_dimensions_suppress_zeroes: bool = Param::new("design_settings.dimensions.suppress_zeroes", true),
        param design_settings_dimensions_text_position: i32 = ParamEnum::new("design_settings.dimensions.text_position", 0, 0, 1),
        param design_settings_dimensions_keep_text_aligned: bool = Param::new("design_settings.dimensions.keep_text_aligned", true),
        param design_settings_dimensions_arrow_length: i32 = Param::new("design_settings.dimensions.arrow_length", 1270000),
        param design_settings_dimensions_extension_offset: i32 = Param::new("design_settings.dimensions.extension_offset", 500000),
        param editing_selection_filter: Value = lambda_json("editing.selection_filter", serde_json::json!({"lockedItems": false, "footprints": true, "text": true, "tracks": true, "vias": true, "pads": true, "graphics": true, "zones": true, "keepouts": true, "dimensions": true, "points": true, "otherItems": true})),
    }
}

pub const FOOTPRINT_EDITOR_SCHEMA_VERSION: i32 = 5;

pub fn new_footprint_editor_settings() -> JsonSettings<FootprintEditorSettings> {
    let mut settings = JsonSettings::new("fpedit", SettingsLoc::User, FOOTPRINT_EDITOR_SCHEMA_VERSION);
    settings.register_directory_migration(0, 1, migrate_footprint_theme);
    settings.register_migration(1, 2, migrate_lib_tree_width);
    settings.register_migration(2, 3, |internals| migrate_layer_presets(internals, migrate_to_v9_layers));
    settings.register_migration(3, 4, |internals| migrate_layer_presets(internals, migrate_to_named_render_layers));
    settings.register_migration(4, 5, migrate_default_text_item_layers);
    settings
}

fn migrate_footprint_theme(internals: &mut Value, directory: Option<&Path>) -> bool {
    let Some(theme) = json::at(internals, "appearance.color_theme").and_then(Value::as_str).map(str::to_string) else {
        return true;
    };
    let search = format!("{theme}_footprints");
    let theme_exists = directory.is_some_and(|dir| dir.join("colors").join(format!("{search}.json")).is_file());
    if theme_exists {
        json::set(internals, "appearance.color_theme", Value::String(search));
    }
    true
}

const DEFAULT_VISIBLE_OBJECTS: [&str; 20] = [
    "vias",
    "footprint_text",
    "footprint_anchors",
    "ratsnest",
    "grid",
    "footprints_front",
    "footprints_back",
    "footprint_values",
    "footprint_references",
    "tracks",
    "drc_errors",
    "drawing_sheet",
    "bitmaps",
    "pads",
    "zones",
    "drc_warnings",
    "locked_item_shadows",
    "conflict_shadows",
    "shapes",
    "ly_points",
];

fn layer_presets_from_json(value: &Value) -> Value {
    let Some(list) = value.as_array().filter(|list| !list.is_empty()) else {
        return Value::Array(Vec::new());
    };
    let presets = list.iter().filter(|preset| preset.get("name").is_some()).map(|preset| {
        let flip_board = preset.get("flipBoard").and_then(Value::as_bool).unwrap_or(false);
        let active_layer = preset.get("activeLayer").and_then(Value::as_i64).filter(|layer| (0..i64::from(PCB_LAYER_ID_COUNT)).contains(layer)).unwrap_or(i64::from(UNSELECTED_LAYER));
        let layers: BTreeSet<i64> = match preset.get("layers").and_then(Value::as_array) {
            Some(layers) => layers.iter().filter_map(Value::as_i64).filter(|layer| (0..i64::from(PCB_LAYER_ID_COUNT)).contains(layer)).collect(),
            None => (0..i64::from(PCB_LAYER_ID_COUNT)).collect(),
        };
        let render_layers: BTreeSet<i32> = match preset.get("renderLayers").and_then(Value::as_array) {
            Some(render_layers) => render_layers.iter().filter_map(Value::as_str).filter_map(render_layer_from_visibility_string).collect(),
            None => DEFAULT_VISIBLE_OBJECTS.into_iter().filter_map(render_layer_from_visibility_string).collect(),
        };
        serde_json::json!({
            "name": preset["name"],
            "activeLayer": active_layer,
            "flipBoard": flip_board,
            "layers": layers.into_iter().collect::<Vec<_>>(),
            "renderLayers": render_layers.into_iter().filter_map(visibility_layer_from_render_layer).collect::<Vec<_>>(),
        })
    });
    Value::Array(presets.collect())
}

fn migrate_layer_presets(internals: &mut Value, migrate: fn(&mut Value)) -> bool {
    if let Some(presets) = super::json_settings::at_mut(internals, "pcb_display.layer_presets").and_then(Value::as_array_mut) {
        presets.iter_mut().for_each(migrate);
    }
    true
}

fn default_text_items() -> Value {
    serde_json::json!([["REF**", true, "F.SilkS"], ["", true, "F.Fab"], ["${REFERENCE}", true, "F.Fab"]])
}

fn migrate_default_text_item_layers(internals: &mut Value) -> bool {
    let Some(defaults) = super::json_settings::at_mut(internals, "design_settings.default_footprint_text_items").and_then(Value::as_array_mut) else {
        return true;
    };
    let mut reset = false;
    for entry in defaults.iter_mut() {
        let layer = entry.get(2).and_then(Value::as_i64).map(|layer| layer as i32);
        match layer {
            Some(layer) if layer == RESCUE || layer >= USER_5 => reset = true,
            Some(layer) => entry[2] = Value::String(lset_name(layer)),
            None => {}
        }
    }
    if reset {
        json::set(internals, "design_settings.default_footprint_text_items", default_text_items());
    }
    true
}
