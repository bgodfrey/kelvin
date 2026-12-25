// Port of KiCad 10.0.8 common/settings/app_settings.cpp and include/settings/app_settings.h.

use serde_json::Value;

use super::app_settings_params::AppSettingsParams;
use super::grid_settings::Grid;
use super::json_settings::erase;
use super::params::{Param, ParamValue, Params, Prefixed, Spec};
use crate::project::json;

pub const EDA_UNITS_MM: i32 = 1;
pub const EDA_UNITS_MILS: i32 = 5;

const ZOOM_LIST_GERBVIEW: [f64; 20] = [0.022, 0.035, 0.05, 0.08, 0.13, 0.22, 0.35, 0.6, 1.0, 2.2, 3.5, 5.0, 8.0, 13.0, 22.0, 35.0, 50.0, 80.0, 130.0, 220.0];
const ZOOM_LIST_PCBNEW: [f64; 18] = [0.13, 0.22, 0.35, 0.6, 1.0, 1.5, 2.2, 3.5, 5.0, 8.0, 13.0, 20.0, 35.0, 50.0, 80.0, 130.0, 220.0, 300.0];
const ZOOM_LIST_PL_EDITOR: [f64; 20] = [0.022, 0.035, 0.05, 0.08, 0.13, 0.22, 0.35, 0.6, 1.0, 2.2, 3.5, 5.0, 8.0, 13.0, 22.0, 35.0, 50.0, 80.0, 130.0, 220.0];
const ZOOM_LIST_EESCHEMA: [f64; 21] = [0.05, 0.07, 0.1, 0.15, 0.2, 0.3, 0.5, 0.7, 1.0, 1.5, 2.0, 3.0, 4.5, 6.5, 10.0, 15.0, 20.0, 30.0, 45.0, 65.0, 100.0];

fn is_schematic_app(app: &str) -> bool {
    app == "eeschema" || app == "symbol_editor"
}

pub fn default_zoom_list(app: &str) -> Vec<f64> {
    if is_schematic_app(app) {
        ZOOM_LIST_EESCHEMA.to_vec()
    } else if app == "pl_editor" {
        ZOOM_LIST_PL_EDITOR.to_vec()
    } else if app == "gerbview" {
        ZOOM_LIST_GERBVIEW.to_vec()
    } else {
        ZOOM_LIST_PCBNEW.to_vec()
    }
}

fn grids(sizes: &[&str]) -> Vec<Grid> {
    sizes.iter().map(|size| Grid::new("", size, size)).collect()
}

pub fn default_grid_size_list(app: &str) -> Vec<Grid> {
    if is_schematic_app(app) {
        grids(&["100 mil", "50 mil", "25 mil", "10 mil"])
    } else if app == "pl_editor" {
        grids(&["5.00 mm", "2.50 mm", "2.00 mm", "1.00 mm", "0.50 mm", "0.25 mm", "0.20 mm", "0.10 mm"])
    } else if app == "gerbview" {
        let sizes = &[
            "100 mil", "50 mil", "25 mil", "20 mil", "10 mil", "5 mil", "2.5 mil", "2 mil", "1 mil", "0.5 mil", "0.2 mil",
            "0.1 mil", "5.0 mm", "1.5 mm", "1.0 mm", "0.5 mm", "0.25 mm", "0.2 mm", "0.1 mm", "0.05 mm", "0.025 mm", "0.01 mm",
        ];
        let height = |width| match width {
            "1.5 mm" => "2.5 mm",
            "0.05 mm" | "0.025 mm" | "0.01 mm" => "0.0 mm",
            _ => width,
        };
        sizes.iter().map(|&width| Grid::new("", width, height(width))).collect()
    } else {
        grids(&[
            "1000 mil", "500 mil", "250 mil", "200 mil", "100 mil", "50 mil", "25 mil", "20 mil", "10 mil", "5 mil", "2 mil",
            "1 mil", "5.0 mm", "2.5 mm", "1.0 mm", "0.5 mm", "0.25 mm", "0.2 mm", "0.1 mm", "0.05 mm", "0.025 mm", "0.01 mm",
        ])
    }
}

pub trait ParamVisitor {
    fn visit<S: Spec>(&mut self, field: &mut S::Value, spec: S);
}

struct LoadVisitor<'a> {
    doc: &'a Value,
    reset_if_missing: bool,
}

impl ParamVisitor for LoadVisitor<'_> {
    fn visit<S: Spec>(&mut self, field: &mut S::Value, spec: S) {
        spec.load(field, self.doc, self.reset_if_missing);
    }
}

struct StoreVisitor<'a> {
    doc: &'a mut Value,
    resets_params_if_missing: bool,
    modified: bool,
}

impl ParamVisitor for StoreVisitor<'_> {
    fn visit<S: Spec>(&mut self, field: &mut S::Value, spec: S) {
        self.modified |= !spec.matches_file(field, self.doc, self.resets_params_if_missing);
        spec.store(field, self.doc);
    }
}

struct DefaultsVisitor;

impl ParamVisitor for DefaultsVisitor {
    fn visit<S: Spec>(&mut self, field: &mut S::Value, spec: S) {
        *field = spec.default_value();
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct WindowState {
    pub maximized: bool,
    pub size_x: i32,
    pub size_y: i32,
    pub pos_x: i32,
    pub pos_y: i32,
    pub display: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GridSettings {
    pub axes_enabled: bool,
    pub grids: Vec<Grid>,
    pub user_grid_x: String,
    pub user_grid_y: String,
    pub last_size_idx: i32,
    pub fast_grid_1: i32,
    pub fast_grid_2: i32,
    pub line_width: f64,
    pub min_spacing: f64,
    pub show: bool,
    pub style: i32,
    pub snap: i32,
    pub overrides_enabled: bool,
    pub override_connected: bool,
    pub override_connected_idx: i32,
    pub override_wires: bool,
    pub override_wires_idx: i32,
    pub override_vias: bool,
    pub override_vias_idx: i32,
    pub override_text: bool,
    pub override_text_idx: i32,
    pub override_graphics: bool,
    pub override_graphics_idx: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CursorSettings {
    pub always_show_cursor: bool,
    pub cross_hair_mode: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WindowSettings {
    pub app: &'static str,
    pub default_width: i32,
    pub default_height: i32,
    pub state: WindowState,
    pub mru_path: String,
    pub perspective: String,
    pub aui_state: Value,
    pub zoom_factors: Vec<f64>,
    pub grid: GridSettings,
    pub cursor: CursorSettings,
}

impl WindowSettings {
    pub fn new(app: &'static str, default_width: i32, default_height: i32) -> WindowSettings {
        let mut window = WindowSettings {
            app,
            default_width,
            default_height,
            state: WindowState { maximized: false, size_x: 0, size_y: 0, pos_x: 0, pos_y: 0, display: 0 },
            mru_path: String::new(),
            perspective: String::new(),
            aui_state: Value::Null,
            zoom_factors: Vec::new(),
            grid: GridSettings {
                axes_enabled: false,
                grids: Vec::new(),
                user_grid_x: String::new(),
                user_grid_y: String::new(),
                last_size_idx: 0,
                fast_grid_1: 0,
                fast_grid_2: 0,
                line_width: 0.0,
                min_spacing: 0.0,
                show: false,
                style: 0,
                snap: 0,
                overrides_enabled: false,
                override_connected: false,
                override_connected_idx: 0,
                override_wires: false,
                override_wires_idx: 0,
                override_vias: false,
                override_vias_idx: 0,
                override_text: false,
                override_text_idx: 0,
                override_graphics: false,
                override_graphics_idx: 0,
            },
            cursor: CursorSettings { always_show_cursor: false, cross_hair_mode: 0 },
        };
        window.visit(&mut DefaultsVisitor);
        window
    }

    fn visit(&mut self, v: &mut impl ParamVisitor) {
        let schematic = is_schematic_app(self.app);
        let default_grid_idx = if schematic {
            1
        } else if self.app == "pl_editor" {
            4
        } else {
            15
        };
        let (width, height) = (self.default_width, self.default_height);
        let grid = &mut self.grid;

        v.visit(&mut self.state.maximized, Param::new("maximized", false));
        v.visit(&mut self.mru_path, Param::new("mru_path", String::new()));
        v.visit(&mut self.state.size_x, Param::new("size_x", width));
        v.visit(&mut self.state.size_y, Param::new("size_y", height));
        v.visit(&mut self.perspective, Param::new("perspective", String::new()));
        v.visit(&mut self.aui_state, Param::new("aui_state", Value::Null));
        v.visit(&mut self.state.pos_x, Param::new("pos_x", 0));
        v.visit(&mut self.state.pos_y, Param::new("pos_y", 0));
        v.visit(&mut self.state.display, Param::new("display", 0u32));
        v.visit(&mut self.zoom_factors, Param::new("zoom_factors", default_zoom_list(self.app)).reset_if_empty());
        v.visit(&mut grid.axes_enabled, Param::new("grid.axes_enabled", false));
        v.visit(&mut grid.grids, Param::new("grid.sizes", default_grid_size_list(self.app)).reset_if_empty());
        v.visit(&mut grid.last_size_idx, Param::new("grid.last_size", default_grid_idx));
        v.visit(&mut grid.fast_grid_1, Param::new("grid.fast_grid_1", default_grid_idx));
        v.visit(&mut grid.fast_grid_2, Param::new("grid.fast_grid_2", default_grid_idx + 1));
        v.visit(&mut grid.user_grid_x, Param::new("grid.user_grid_x", String::new()));
        v.visit(&mut grid.user_grid_y, Param::new("grid.user_grid_y", String::new()));
        v.visit(&mut grid.overrides_enabled, Param::new("grid.overrides_enabled", true));
        v.visit(&mut grid.override_connected, Param::new("grid.override_connected", schematic));
        v.visit(&mut grid.override_wires, Param::new("grid.override_wires", schematic));
        v.visit(&mut grid.override_vias, Param::new("grid.override_vias", false));
        v.visit(&mut grid.override_text, Param::new("grid.override_text", schematic));
        v.visit(&mut grid.override_graphics, Param::new("grid.override_graphics", false));
        v.visit(&mut grid.override_connected_idx, Param::new("grid.override_connected_idx", if schematic { 1 } else { 16 }));
        v.visit(&mut grid.override_wires_idx, Param::new("grid.override_wires_idx", if schematic { 1 } else { 19 }));
        v.visit(&mut grid.override_vias_idx, Param::new("grid.override_vias_idx", if schematic { 0 } else { 18 }));
        v.visit(&mut grid.override_text_idx, Param::new("grid.override_text_idx", if schematic { 3 } else { 18 }));
        v.visit(&mut grid.override_graphics_idx, Param::new("grid.override_graphics_idx", if schematic { 2 } else { 15 }));
        v.visit(&mut grid.line_width, Param::new("grid.line_width", 1.0));
        v.visit(&mut grid.min_spacing, Param::new("grid.min_spacing", 10.0));
        v.visit(&mut grid.show, Param::new("grid.show", true));
        v.visit(&mut grid.style, Param::new("grid.style", 0));
        v.visit(&mut grid.snap, Param::new("grid.snap", 0));
        v.visit(&mut self.cursor.always_show_cursor, Param::new("cursor.always_show_cursor", true));
        v.visit(&mut self.cursor.cross_hair_mode, Param::new("cursor.cross_hair_mode", 0));
    }
}

impl Params for WindowSettings {
    fn load(&mut self, doc: &Value, reset_if_missing: bool) {
        self.visit(&mut LoadVisitor { doc, reset_if_missing });
    }

    fn store(&self, doc: &mut Value, resets_params_if_missing: bool) -> bool {
        let mut visitor = StoreVisitor { doc, resets_params_if_missing, modified: false };
        self.clone().visit(&mut visitor);
        visitor.modified
    }

    fn set_defaults(&mut self) {
        self.visit(&mut DefaultsVisitor);
    }

    fn clear_unknown_key_paths(&self, _prefix: &str, _out: &mut Vec<String>) {}
}

#[derive(Debug, Clone, PartialEq)]
pub struct AppSettingsBase {
    pub app: &'static str,
    pub params: AppSettingsParams,
    pub system_units: i32,
    pub window: Prefixed<WindowSettings>,
}

impl AppSettingsBase {
    pub fn new(app: &'static str) -> AppSettingsBase {
        let mut base = AppSettingsBase { app, params: AppSettingsParams::default(), system_units: 0, window: Prefixed::new("window", WindowSettings::new(app, 0, 0)) };
        base.system_units = base.units_spec().default_value();
        base
    }

    fn units_spec(&self) -> Param<i32> {
        let mils = self.app == "pl_editor" || is_schematic_app(self.app);
        Param::new("system.units", if mils { EDA_UNITS_MILS } else { EDA_UNITS_MM })
    }
}

impl Params for AppSettingsBase {
    fn load(&mut self, doc: &Value, reset_if_missing: bool) {
        self.params.load(doc, reset_if_missing);
        self.units_spec().load(&mut self.system_units, doc, reset_if_missing);
        self.window.load(doc, reset_if_missing);
    }

    fn store(&self, doc: &mut Value, resets_params_if_missing: bool) -> bool {
        let mut modified = self.params.store(doc, resets_params_if_missing);
        let units = self.units_spec();
        modified |= !units.matches_file(&self.system_units, doc, resets_params_if_missing);
        units.store(&self.system_units, doc);
        modified |= self.window.store(doc, resets_params_if_missing);
        modified
    }

    fn set_defaults(&mut self) {
        self.params.set_defaults();
        self.system_units = self.units_spec().default_value();
        self.window.set_defaults();
    }

    fn clear_unknown_key_paths(&self, prefix: &str, out: &mut Vec<String>) {
        self.params.clear_unknown_key_paths(prefix, out);
        self.window.clear_unknown_key_paths(prefix, out);
    }
}

pub fn migrate_fix_lib_tree_column_width(internals: &mut Value) -> bool {
    if let Some(width) = json::at(internals, "lib_tree.column_width").and_then(i32::from_json) && width < 150 {
        json::set(internals, "lib_tree.column_width", Value::from(300));
    }
    true
}

pub fn migrate_lib_tree_width(internals: &mut Value) -> bool {
    if let Some(width) = json::at(internals, "lib_tree.column_width").and_then(i32::from_json) {
        json::set(internals, "lib_tree.column_widths", serde_json::json!({ "Item": width }));
        erase(internals, "lib_tree.column_width");
    }
    true
}
