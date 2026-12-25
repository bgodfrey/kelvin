// Port of KiCad 10.0.8 common/settings/color_settings.cpp and include/settings/color_settings.h.

use std::collections::{BTreeMap, HashMap};

use serde_json::Value;

use crate::project::json;

use super::builtin_color_themes::{classic_theme, copper_colors, default_theme, user_colors};
use super::color4d::Color4d;
use super::color_settings_table::COLOR_PARAMS;
use super::json_settings::{JsonSettings, SettingsLoc};
use super::layer_id::{is_copper_layer, map_3d_layer_to_pcb_layer};
use super::layer_ids::*;
use super::params::{Param, Params, Spec};

pub const COLORS_SCHEMA_VERSION: i32 = 5;
pub const COLOR_BUILTIN_DEFAULT: &str = "_builtin_default";
pub const COLOR_BUILTIN_CLASSIC: &str = "_builtin_classic";

#[derive(Debug, Clone, PartialEq)]
pub struct ColorSettings {
    pub display_name: String,
    pub override_sch_item_colors: bool,
    pub colors: HashMap<i32, Color4d>,
    pub params_enabled: bool,
    pub read_only: bool,
}

impl Default for ColorSettings {
    fn default() -> ColorSettings {
        ColorSettings { display_name: String::new(), override_sch_item_colors: false, colors: HashMap::new(), params_enabled: true, read_only: false }
    }
}

pub fn color_map_params() -> Vec<(String, i32, Color4d)> {
    let defaults: HashMap<i32, Color4d> = default_theme().into_iter().collect();
    let board_start = COLOR_PARAMS.iter().position(|(path, _)| *path == "board.anchor").expect("the table has board.anchor");
    let mut params = Vec::new();
    for (path, layer) in &COLOR_PARAMS[..board_start] {
        params.push((path.to_string(), *layer, defaults[layer].clone()));
    }
    for i in 0..GERBER_DRAWLAYERS_COUNT {
        let id = GERBVIEW_LAYER_ID_START + i;
        if let Some(color) = defaults.get(&id) {
            params.push((format!("gerbview.layers.{i}"), id, color.clone()));
        }
    }
    for (path, layer) in &COLOR_PARAMS[board_start..] {
        params.push((path.to_string(), *layer, defaults[layer].clone()));
    }
    for layer in LAYER_3D_USER_1..=LAYER_3D_USER_45 {
        let index = layer - LAYER_3D_USER_1;
        let pcb_layer = map_3d_layer_to_pcb_layer(layer);
        params.push((format!("3d_viewer.user_{}", index + 1), layer, defaults[&pcb_layer].clone()));
    }
    params
}

impl ColorSettings {
    pub fn get_color(&self, layer: i32) -> Color4d {
        self.colors.get(&layer).cloned().unwrap_or(Color4d::UNSPECIFIED)
    }

    pub fn get_default_color(&self, layer: i32) -> Color4d {
        if let Some((_, _, color)) = color_map_params().into_iter().find(|(_, key, _)| *key == layer) {
            return color;
        }
        if is_copper_layer(layer) {
            let colors = copper_colors();
            colors[layer as usize % colors.len()].clone()
        } else {
            let colors = user_colors();
            colors[layer as usize % colors.len()].clone()
        }
    }

    pub fn set_color(&mut self, layer: i32, color: Color4d) {
        self.colors.insert(layer, color);
    }

    pub fn name(&self) -> &str {
        &self.display_name
    }

    pub fn set_name(&mut self, name: &str) {
        self.display_name = name.to_string();
    }
}

fn name_spec() -> Param<String> {
    Param::text("meta.name", "KiCad Default")
}

fn override_spec() -> Param<bool> {
    Param::new("schematic.override_item_colors", false)
}

impl Params for ColorSettings {
    fn load(&mut self, doc: &Value, reset_if_missing: bool) {
        if !self.params_enabled {
            return;
        }
        name_spec().load(&mut self.display_name, doc, reset_if_missing);
        override_spec().load(&mut self.override_sch_item_colors, doc, reset_if_missing);
        for (path, key, default) in color_map_params() {
            match json::at(doc, &path).and_then(Color4d::from_json) {
                Some(color) => {
                    self.colors.insert(key, color);
                }
                None if reset_if_missing => {
                    self.colors.insert(key, default);
                }
                None => {}
            }
        }
    }

    fn store(&self, doc: &mut Value, resets_params_if_missing: bool) -> bool {
        if !self.params_enabled {
            return false;
        }
        let mut modified = !name_spec().matches_file(&self.display_name, doc, resets_params_if_missing);
        name_spec().store(&self.display_name, doc);
        modified |= !override_spec().matches_file(&self.override_sch_item_colors, doc, resets_params_if_missing);
        override_spec().store(&self.override_sch_item_colors, doc);
        for (path, key, default) in color_map_params() {
            let matches = match json::at(doc, &path).and_then(Color4d::from_json) {
                Some(file_color) => self.colors.get(&key).is_some_and(|color| *color == file_color),
                None if !resets_params_if_missing => !self.colors.contains_key(&key),
                None => self.colors.get(&key).is_none_or(|color| *color == default),
            };
            modified |= !matches;
            json::set(doc, &path, self.colors.get(&key).cloned().unwrap_or_default().to_json());
        }
        modified
    }

    fn set_defaults(&mut self) {
        if !self.params_enabled {
            return;
        }
        self.display_name = name_spec().default_value();
        self.override_sch_item_colors = false;
        for (_, key, default) in color_map_params() {
            self.colors.insert(key, default);
        }
    }

    fn clear_unknown_key_paths(&self, _prefix: &str, _out: &mut Vec<String>) {}
}

pub type ColorSettingsFile = JsonSettings<ColorSettings>;

fn migrate_via_hole(internals: &mut Value) -> bool {
    json::set(internals, "board.via_hole", Value::String(Color4d::new(0.5, 0.4, 0.0, 0.8).to_css_string()));
    true
}

fn migrate_drop_alpha(internals: &mut Value) -> bool {
    for path in ["3d_viewer.background_top", "3d_viewer.background_bottom", "3d_viewer.copper", "3d_viewer.silkscreen_top", "3d_viewer.silkscreen_bottom", "3d_viewer.solderpaste"] {
        if let Some(color) = json::at(internals, path).and_then(Color4d::from_json) {
            json::set(internals, path, color.with_alpha(1.0).to_json());
        }
    }
    true
}

fn migrate_page_limits(internals: &mut Value) -> bool {
    for (from, to) in [("board.grid", "board.page_limits"), ("schematic.grid", "schematic.page_limits")] {
        if let Some(color) = json::at(internals, from).and_then(Color4d::from_json) {
            json::set(internals, to, color.to_json());
        }
    }
    true
}

fn migrate_noop(_internals: &mut Value) -> bool {
    true
}

fn migrate_drop_fpedit(internals: &mut Value) -> bool {
    if let Some(members) = internals.as_object_mut() {
        members.remove("fpedit");
    }
    true
}

pub fn new_color_settings(filename: &str, absolute_path: bool) -> ColorSettingsFile {
    let location = if absolute_path { SettingsLoc::None } else { SettingsLoc::Colors };
    let mut settings = JsonSettings::new(filename, location, COLORS_SCHEMA_VERSION);
    settings.register_migration(0, 1, migrate_drop_fpedit);
    settings.register_migration(1, 2, migrate_via_hole);
    settings.register_migration(2, 3, migrate_drop_alpha);
    settings.register_migration(3, 4, migrate_page_limits);
    settings.register_migration(4, 5, migrate_noop);
    settings
}

pub fn split_footprint_theme(theme: &ColorSettingsFile, filename: &str) -> Option<ColorSettingsFile> {
    let fpedit = json::at(&theme.doc.original, "fpedit")?.clone();
    let mut footprints = new_color_settings(filename, false);
    footprints.location = theme.location;
    footprints.doc.internals = theme.doc.original.clone();
    footprints.doc.set("board", fpedit);
    if let Some(members) = footprints.doc.internals.as_object_mut() {
        members.remove("fpedit");
    }
    footprints.load();
    let name = format!("{} (Footprints)", footprints.values.name());
    footprints.values.set_name(&name);
    Some(footprints)
}

pub fn create_builtin_color_settings() -> Vec<ColorSettingsFile> {
    let mut default = new_color_settings(COLOR_BUILTIN_DEFAULT, false);
    default.values.set_name("KiCad Default");
    default.write_file = false;
    default.load();

    let mut classic = new_color_settings(COLOR_BUILTIN_CLASSIC, false);
    classic.values.set_name("KiCad Classic");
    classic.write_file = false;
    classic.values.params_enabled = false;
    classic.values.colors = classic_theme().into_iter().collect::<BTreeMap<_, _>>().into_iter().collect();
    vec![default, classic]
}
