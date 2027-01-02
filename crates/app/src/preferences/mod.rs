// Port of KiCad 10.0.8 common/dialogs/dialog_configure_preferences.cpp (the paged dialog of Preferences > Preferences...: OK writes the settings files, Cancel leaves them).

use crate::shell::feedback::Kind;

mod action_plugins;
mod data_sources;
mod field_names;
pub(crate) mod adapter;
pub(crate) mod appearance;
pub(crate) mod wires;
mod grid_list;
mod samples;
mod layer_names;
pub(crate) mod plugin_status;
mod text_items;
mod toolbars;
mod maintenance;
pub(crate) mod pages;
#[cfg(test)]
mod common_tests;
#[cfg(test)]
mod persist_tests;
#[cfg(test)]
mod dialogs_extra_tests;
#[cfg(test)]
mod theme_file_tests;
pub mod scenes;
mod view;

use kelvin_engine::project::user_settings_dir;
use kelvin_engine::settings::color4d::Color4d;
use kelvin_engine::settings::layer_ids::*;
use kelvin_engine::settings::common_settings::{CommonSettings, new_common_settings};
use kelvin_engine::settings::eda_3d_viewer_settings::{Eda3dViewerSettings, new_eda_3d_viewer_settings};
use kelvin_engine::settings::eeschema_settings::{EeschemaSettings, new_eeschema_settings};
use kelvin_engine::settings::footprint_editor_settings::{FootprintEditorSettings, new_footprint_editor_settings};
use kelvin_engine::settings::gerbview_settings::{GerbviewSettings, new_gerbview_settings};
use kelvin_engine::settings::json_settings::JsonSettings;
use kelvin_engine::settings::pl_editor_settings::{PlEditorSettings, new_pl_editor_settings};
use kelvin_engine::settings::kicad_settings::{KicadSettings, new_kicad_settings};
use kelvin_engine::settings::params::Params;
use kelvin_engine::settings::pcbnew_settings::{PcbnewSettings, new_pcbnew_settings};
use kelvin_engine::settings::symbol_editor_settings::{SymbolEditorSettings, new_symbol_editor_settings};
use kelvin_render::library::{color_preview, color_preview_sheet, symbol_preview};
use kelvin_render::pcb::ViewOptions;
use rune::TextEdit;
use rune_kit::Kit;
use serde_json::Value;

use pages::{File, PAGES, Row};
pub use view::{picker_overlay, view};

use crate::dialogs::session_only;
use crate::shell::{PREVIEW, State};
use crate::shell::inspector::color::{Host, Picker};
use crate::theme::schematic::sheet_colors;
use crate::shell::layers_panel::colors::ThemeChoice;
use crate::theme::{LayerPalette, kit};

pub const TITLE: &str = "Preferences";

pub struct Preferences {
    pub page: usize,
    pub reveal: bool,
    pub common: JsonSettings<CommonSettings>,
    pub pcbnew: JsonSettings<PcbnewSettings>,
    pub eeschema: JsonSettings<EeschemaSettings>,
    pub viewer3d: JsonSettings<Eda3dViewerSettings>,
    pub changed_viewer3d: Vec<&'static str>,
    pub symbol_editor: JsonSettings<SymbolEditorSettings>,
    pub gerbview: JsonSettings<GerbviewSettings>,
    pub kicad: JsonSettings<KicadSettings>,
    pub footprint_editor: JsonSettings<FootprintEditorSettings>,
    pub pl_editor: JsonSettings<PlEditorSettings>,
    pub colors: BoardColors,
    pub interpreter_before: String,
    pub adapter: adapter::Adapter,
    pub adapter_before: adapter::Adapter,
    pub hints_on: bool,
    pub outside_review: crate::shell::model::AgentMode,
    pub can_remove_import: bool,
    pub updates: bool,
    pub updates_before: bool,
    pub installs: bool,
    pub installs_before: bool,
    pub usage: (bool, bool),
    pub usage_before: (bool, bool),
    pub stock_models: u64,
    pub stock_absent: usize,
    pub appearance_before: appearance::Choice,
    pub appearance: appearance::Choice,
    pub move_keeps_wires: bool,
    pub preset_before: crate::shell::keymap::Preset,
    pub work_like: Option<crate::shell::keymap::Preset>,
    pub habits: crate::shell::habits::Habits,
    pub habits_before: crate::shell::habits::Habits,
    pub adapters: Vec<String>,
    pub colors_before: (LayerPalette, String, Option<crate::shell::layers_panel::colors::Theme>),
    pub select_open: Option<String>,
    pub fonts: std::cell::OnceCell<Vec<String>>,
    pub grid_units: Vec<(File, crate::shell::model::Units)>,
    pub plugin_entries: Vec<crate::shell::plugin_runner::Entry>,
    pub plugin_selected: usize,
    pub plugin_icons: std::collections::HashMap<String, rune::Pixels>,
    pub plugin_trace: String,
    pub plugin_errors_shown: Option<usize>,
    pub plugin_disabled: Vec<String>,
    pub plugin_python: Vec<String>,
    pub grid_form: Option<grid_list::GridForm>,
    pub layer_name_edits: Vec<(kelvin_engine::pcb::layer::PcbLayerId, TextEdit)>,
    pub layer_name_error: Option<String>,
    pub touched: [bool; 9],
    pub fast_grid_keys: [Vec<String>; 2],
    pub sketch: [bool; 3],
    pub sketch_changed: bool,
    pub notice: Option<&'static str>,
    pub failed: Option<String>,
    pub confirm_reset: bool,
    pub python_checked: std::cell::RefCell<Option<(bool, String, String)>>,
    pub data_sources: std::cell::RefCell<Option<Result<Vec<String>, String>>>,
    pub field_names: field_names::Draft,
    pub python_pending: std::cell::RefCell<Option<((bool, String), std::sync::mpsc::Receiver<String>)>>,
    pub api_socket: Option<String>,
    pub edits: Vec<Vec<TextEdit>>,
    pub text_items: Vec<TextEdit>,
    pub toolbar: toolbars::Toolbar,
    pub hotkeys: Option<crate::shell::keymap::editor::Editor>,
    pub filter: TextEdit,
    pub invalid: Vec<(usize, usize)>,
    pub kit: Kit,
}

pub const COLOR_PREVIEW_SIZE: (u32, u32) = (640, 300);

pub struct BoardColors {
    pub choices: Vec<ThemeChoice>,
    pub current: LayerPalette,
    pub current_file: String,
    pub editable: bool,
    pub layers: Vec<(i32, &'static str, Color4d)>,
    pub schematic: Vec<(i32, String, Color4d)>,
    pub override_item_colors: bool,
    pub gerber: Vec<(i32, String, Color4d)>,
    pub footprint_editable: bool,
    pub footprint: Vec<(i32, &'static str, Color4d)>,
}

impl BoardColors {
    pub fn footprint_layers(&self) -> Vec<(i32, &'static str, &Color4d)> {
        let excluded = [LAYER_VIAS, LAYER_VIA_HOLES, LAYER_VIA_HOLEWALLS, LAYER_PAD_PLATEDHOLES, LAYER_PAD_HOLEWALLS];
        let find = |wanted: i32| self.footprint.iter().find(|(layer, _, _)| *layer == wanted);
        let copper = [(F_CU, "F.Cu"), (IN1_CU, "Internal Layers"), (B_CU, "B.Cu")].into_iter().filter_map(|(id, label)| find(id).map(|(_, _, color)| (id, label, color)));
        let mut objects: Vec<_> = self.footprint.iter().filter(|(layer, _, color)| (GAL_LAYER_ID_START..GAL_LAYER_ID_END).contains(layer) && !excluded.contains(layer) && *color != Color4d::UNSPECIFIED).map(|(layer, name, color)| (*layer, *name, color)).collect();
        objects.sort_by_key(|(_, name, _)| *name);
        copper.chain(objects).collect()
    }
}

pub(crate) fn loaded<T: Params + Default>(new: fn() -> JsonSettings<T>) -> JsonSettings<T> {
    let mut settings = new();
    if !session_only() {
        let _ = settings.load_from_file(user_settings_dir().as_deref());
    }
    settings.store();
    settings
}

fn length_scale(unit: &str) -> Option<f64> {
    match unit {
        "mils" => Some(25_400.0),
        "mm" => Some(1_000_000.0),
        _ => None,
    }
}

fn shown(value: f64) -> String {
    let text = format!("{value:.6}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

impl State {
    fn board_colors(&self) -> BoardColors {
        let theme = self.board_theme().map_or_else(|| self.ui.layer_colors.board(self.theme.c.appearance).theme(), |theme| (*theme).clone());
        let layers = crate::shell::layers_panel::colors::valid_layers()
            .map(|layer| (layer, board_layer_name(layer), theme.get(&layer).cloned().unwrap_or(Color4d::UNSPECIFIED)))
            .collect();
        let sheet: std::collections::HashMap<i32, Color4d> = sheet_colors(self.ui.layer_colors, &self.theme.c, self.ui.user_theme.as_deref()).into_iter().collect();
        let schematic = crate::shell::layers_panel::colors::valid_schematic_layers()
            .map(|layer| (layer, kelvin_engine::settings::layer_id::layer_name(layer), sheet.get(&layer).cloned().unwrap_or(Color4d::UNSPECIFIED)))
            .collect();
        let gerber = self.preferences.as_ref().map_or(&self.gerbview.settings, |p| &p.gerbview.values);
        let classic = gerber.base.params.appearance_color_theme == "_builtin_classic";
        let colors = (classic != (self.gerbview.settings.base.params.appearance_color_theme == "_builtin_classic"))
            .then(|| crate::shell::gerbview::shown_theme(classic, self.ui.layer_colors, self.theme.c.appearance, self.ui.user_theme.as_deref()));
        let gerber = crate::shell::layers_panel::colors::valid_gerber_layers()
            .map(|layer| (layer, gerber_layer_name(layer), colors.as_ref().and_then(|theme| theme.get(&layer)).cloned().unwrap_or_else(|| self.gerbview.theme_color(layer)))).collect();
        let footprint_theme = self.footprint_theme_chosen().map_or_else(|| self.footprint_palette().board(self.theme.c.appearance).theme(), |theme| (*theme).clone());
        let footprint = crate::shell::layers_panel::colors::valid_layers()
            .map(|layer| (layer, board_layer_name(layer), footprint_theme.get(&layer).cloned().unwrap_or(Color4d::UNSPECIFIED)))
            .collect();
        BoardColors { choices: self.theme_choices(), current: self.ui.layer_colors, current_file: self.ui.user_theme_file.clone(), editable: self.board_theme().is_some() && !self.chosen_theme_is_read_only(), layers, schematic, override_item_colors: self.sheets.as_ref().is_some_and(|sheets| sheets.override_item_colors), gerber, footprint_editable: self.footprint_theme_chosen().is_some(), footprint }
    }

    pub(crate) fn choose_footprint_theme(&mut self) {
        panel(self).put(File::FootprintEditor, "appearance.color_theme", Value::String(crate::shell::layers_panel::colors::USER_FOOTPRINTS.to_owned()));
        self.refresh_preference_colors();
        self.redraw_footprint();
    }

    pub(crate) fn refresh_preference_colors(&mut self) {
        let colors = self.board_colors();
        if let Some(preferences) = self.preferences.as_mut() {
            preferences.colors = colors;
        }
        self.draw_color_preview();
    }

    pub(crate) fn draw_color_preview(&mut self) {
        let Some(page) = self.preferences.as_ref().map(|p| &PAGES[p.page]).filter(|page| page.group == "Colors") else { return };
        let file = page.file;
        let board = || {
            let view = ViewOptions { palette: self.ui.layer_colors.board(self.theme.c.appearance), theme: self.board_theme(), ..ViewOptions::default() };
            color_preview(view, COLOR_PREVIEW_SIZE)
        };
        let shown = if file == File::Eeschema {
            let colors = sheet_colors(self.ui.layer_colors, &self.theme.c, self.ui.user_theme.as_deref());
            let (appearance, overriding) = (&self.ui.eeschema, self.override_item_colors());
            let drawing_sheet = kelvin_engine::project::read_drawing_sheet(None).ok();
            drawing_sheet.and_then(|drawing_sheet| {
                color_preview_sheet(drawing_sheet, COLOR_PREVIEW_SIZE, |render| {
                    render.apply_appearance(appearance);
                    render.layer_colors = colors.into_iter().collect();
                    render.override_item_colors = overriding;
                })
            })
        } else if file == File::SymbolEditor {
            let pending = self.preferences.as_ref();
            let use_scheme = pending.and_then(|p| p.json(File::SymbolEditor, "use_eeschema_color_settings")).and_then(Value::as_bool).unwrap_or(self.ui.symbol_editor.use_eeschema_color_settings);
            let theme_name = pending.and_then(|p| p.json(File::SymbolEditor, "appearance.color_theme")).and_then(Value::as_str).unwrap_or_default().to_owned();
            let (palette, user_theme) = match (use_scheme, theme_name.as_str()) {
                (true, _) => (self.ui.layer_colors, self.ui.user_theme.clone()),
                (false, "_builtin_classic") => (LayerPalette::KiCadClassic, None),
                (false, "_builtin_default") => (LayerPalette::KiCad, None),
                (false, file) => match self.theme_file(file) {
                    Some(theme) => (LayerPalette::User, Some(theme.colors.clone())),
                    None => (LayerPalette::KiCad, None),
                },
            };
            let colors = sheet_colors(palette, &self.theme.c, user_theme.as_deref());
            let overriding = self.override_item_colors();
            self.symbol_view("Device", "R")
                .ok()
                .and_then(|lib| {
                    symbol_preview(&lib, 1, 1, COLOR_PREVIEW_SIZE, |render| {
                        render.apply_appearance(&self.ui.eeschema);
                        render.layer_colors = colors.into_iter().collect();
                        render.override_item_colors = overriding;
                    })
                })
                .or_else(board)
        } else if file == File::FootprintEditor {
            let view = ViewOptions { palette: self.footprint_palette().board(self.theme.c.appearance), theme: self.footprint_theme_chosen(), ..ViewOptions::default() };
            color_preview(view, COLOR_PREVIEW_SIZE)
        } else if file == File::Gerbview && self.preferences.as_ref().is_some_and(|p| p.gerbview.values.base.params.appearance_color_theme == "_builtin_classic") {
            color_preview(ViewOptions { palette: LayerPalette::KiCadClassic.board(self.theme.c.appearance), ..ViewOptions::default() }, COLOR_PREVIEW_SIZE)
        } else {
            board()
        };
        let Some(shown) = shown else { return };
        let canvas = &mut self.canvases[PREVIEW];
        canvas.scene = shown.scene;
        canvas.jump_to((shown.camera.center, shown.camera.pixels_per_nm));
    }

    pub fn preferences_theme(&mut self, palette: LayerPalette) {
        self.ui.layer_colors = palette;
        let name = match palette {
            LayerPalette::KiCadClassic => "_builtin_classic".to_owned(),
            LayerPalette::User => self.ui.user_theme_file.clone(),
            LayerPalette::Kelvin | LayerPalette::KiCad => "_builtin_default".to_owned(),
        };
        self.theme_chosen(&name);
    }

    pub fn preferences_theme_file(&mut self, key: &str) {
        if self.choose_theme_file(key) {
            self.theme_chosen(key);
        }
    }

    pub fn preferences_theme_choice(&mut self, choice: &ThemeChoice) {
        let file = PAGES[panel(self).page].file;
        if matches!(file, File::FootprintEditor | File::Gerbview) {
            let local = match (file, choice.palette, choice.file.as_deref()) {
                (_, LayerPalette::KiCadClassic, _) => "_builtin_classic",
                (File::FootprintEditor, _, Some(crate::shell::layers_panel::colors::USER_FOOTPRINTS)) => crate::shell::layers_panel::colors::USER_FOOTPRINTS,
                _ => "_builtin_default",
            };
            panel(self).put(file, "appearance.color_theme", Value::String(local.to_owned()));
            if local != "_builtin_default" {
                self.refresh_preference_colors();
                self.redraw_footprint();
                return;
            }
        }
        match &choice.file {
            Some(key) => self.preferences_theme_file(key),
            None => self.preferences_theme(choice.palette),
        }
    }

    fn theme_chosen(&mut self, name: &str) {
        let page = panel(self).page;
        if PAGES[page].file == File::DrawingSheetEditor {
            panel(self).put(File::DrawingSheetEditor, "appearance.color_theme", Value::String(name.to_owned()));
        }
        self.show_layers();
        self.rebuild_sheet();
        self.sync_gerber_theme();
        self.refresh_preference_colors();
    }
}

fn gerber_layer_name(layer: i32) -> String {
    match layer {
        LAYER_DCODES => "DCodes".to_owned(),
        LAYER_NEGATIVE_OBJECTS => "Negative Objects".to_owned(),
        LAYER_GERBVIEW_GRID => "Grid".to_owned(),
        LAYER_GERBVIEW_AXES => "Axes".to_owned(),
        LAYER_GERBVIEW_DRAWINGSHEET => "Drawing Sheet".to_owned(),
        LAYER_GERBVIEW_PAGE_LIMITS => "Page Limits".to_owned(),
        LAYER_GERBVIEW_BACKGROUND => "Background".to_owned(),
        _ => format!("Graphic Layer {}", layer + 1 - GERBVIEW_LAYER_ID_START),
    }
}

fn board_layer_name(layer: i32) -> &'static str {
    use crate::shell::layers_panel::objects::OBJECT_SETTINGS;
    match OBJECT_SETTINGS.iter().flatten().find(|object| object.id == layer) {
        Some(object) => object.label,
        None => Box::leak(kelvin_engine::settings::layer_id::layer_name(layer).into_boxed_str()),
    }
}

impl Preferences {
    fn swatch_color(&self, file: File, path: &str, &[default_r, default_g, default_b, default_a]: &[f64; 4]) -> Color4d {
        self.json(file, path).and_then(Color4d::from_json).filter(|color| *color != Color4d::UNSPECIFIED)
            .unwrap_or_else(|| Color4d::new(default_r, default_g, default_b, default_a))
    }

    pub fn footprint_theme_name(&self) -> String {
        self.json(File::FootprintEditor, "appearance.color_theme").and_then(Value::as_str).unwrap_or("_builtin_default").to_owned()
    }

    fn json(&self, file: File, path: &str) -> Option<&Value> {
        match file {
            File::Common => self.common.doc.get_json(path),
            File::Pcbnew => self.pcbnew.doc.get_json(path),
            File::Eeschema => self.eeschema.doc.get_json(path),
            File::Viewer3d => self.viewer3d.doc.get_json(path),
            File::SymbolEditor => self.symbol_editor.doc.get_json(path),
            File::Gerbview => self.gerbview.doc.get_json(path),
            File::Kicad => self.kicad.doc.get_json(path),
            File::FootprintEditor => self.footprint_editor.doc.get_json(path),
            File::DrawingSheetEditor => self.pl_editor.doc.get_json(path),
        }
    }

    pub(crate) fn put(&mut self, file: File, path: &'static str, value: Value) {
        match file {
            File::Common => {
                self.common.edit(path, value);
            }
            File::Pcbnew => {
                self.pcbnew.edit(path, value);
            }
            File::Eeschema => {
                self.eeschema.edit(path, value);
            }
            File::Viewer3d => {
                self.viewer3d.edit(path, value);
                if !self.changed_viewer3d.contains(&path) {
                    self.changed_viewer3d.push(path);
                }
            }
            File::SymbolEditor => {
                self.symbol_editor.edit(path, value);
            }
            File::Gerbview => {
                self.gerbview.edit(path, value);
            }
            File::Kicad => {
                self.kicad.edit(path, value);
            }
            File::FootprintEditor => {
                self.footprint_editor.edit(path, value);
            }
            File::DrawingSheetEditor => {
                self.pl_editor.edit(path, value);
            }
        }
        self.touched[file as usize] = true;
    }

    pub fn number_of(&self, file: File, path: &str) -> i64 {
        match self.json(file, path) {
            Some(Value::Bool(on)) => i64::from(*on),
            Some(value) => value.as_i64().unwrap_or_default(),
            None => 0,
        }
    }

    pub fn units_of(&self, file: File) -> crate::shell::model::Units {
        self.grid_units.iter().find(|(listed, _)| *listed == file).map_or(crate::shell::model::Units::Mm, |(_, units)| *units)
    }

    pub fn grid_names(&self, file: File) -> Vec<String> {
        self.grid_list(file).iter().map(|grid| grid_list::label_of(grid, file, self.units_of(file))).collect()
    }

    fn grid_list(&self, file: File) -> Vec<kelvin_engine::settings::grid_settings::Grid> {
        let grids = match file {
            File::Pcbnew => &self.pcbnew.values.base.window.inner.grid.grids,
            File::Eeschema => &self.eeschema.values.base.window.inner.grid.grids,
            File::SymbolEditor => &self.symbol_editor.values.base.window.inner.grid.grids,
            File::Gerbview => &self.gerbview.values.base.window.inner.grid.grids,
            File::FootprintEditor => &self.footprint_editor.values.base.window.inner.grid.grids,
            File::DrawingSheetEditor => &self.pl_editor.values.base.window.inner.grid.grids,
            _ => return Vec::new(),
        };
        grids.clone()
    }

    pub fn greyed(&self, page: usize, index: usize) -> bool {
        let file = PAGES[page].file;
        match &PAGES[page].rows[index] {
            Row::Text(_, plugin_status::PATH) | Row::Button(_, pages::Maintenance::BrowsePython | pages::Maintenance::DetectPython) => !self.common.values.api_enable_server,
            Row::Number { path: "input.zoom_speed", .. } => self.number_of(file, "input.zoom_speed_auto") != 0,
            Row::Check(_, "input.zoom_acceleration") => self.habits.steady_zoom,
            Row::KelvinInstall => !self.updates,
            Row::Number { path: "git.updatInterval", .. } | Row::Check(_, "git.useDefaultAuthor") => self.number_of(file, "git.enableGit") == 0,
            Row::Text(_, "git.authorName" | "git.authorEmail") => self.number_of(file, "git.enableGit") == 0 || self.number_of(file, "git.useDefaultAuthor") != 0,
            _ => false,
        }
    }

    pub fn flag(&self, row: &Row, file: File) -> bool {
        match row {
            Row::Check(_, path) | Row::Flag(_, path, _) => self.number_of(file, path) != 0,
            Row::Inverted(_, path) => self.number_of(file, path) == 0,
            Row::Sketch(_, index) => !self.sketch[*index],
            Row::Habit(_, key) => self.habits.value(key),
            _ => false,
        }
    }


    fn edits_of(&self) -> Vec<Vec<TextEdit>> {
        PAGES
            .iter()
            .map(|page| {
                page.rows
                    .iter()
                    .map(|row| match row {
                        Row::Number { path, scale, unit, .. } => {
                            let value = self.json(page.file, path).and_then(Value::as_f64).unwrap_or_default() * scale;
                            match length_scale(unit) {
                                Some(nm) => TextEdit::new(crate::shell::model::field_length((value * nm).round() as i64, self.units_of(page.file))),
                                _ if *unit == "deg" => TextEdit::new(crate::shell::model::field_angle(value)),
                                _ if *path == "appearance.hicontrast_dimming_factor" => TextEdit::new(format!("{value:.0}")),
                                _ => TextEdit::new(shown(value)),
                            }
                        }
                        Row::Text(_, path @ ("git.authorName" | "git.authorEmail")) => {
                            let stored = self.json(page.file, path).and_then(Value::as_str).unwrap_or_default();
                            let (name, email) = kelvin_engine::vcs::default_git_author();
                            let default = if *path == "git.authorName" { name } else { email };
                            TextEdit::new(if self.number_of(page.file, "git.useDefaultAuthor") != 0 || stored.is_empty() { default } else { stored.to_owned() })
                        }
                        Row::Text(_, path) => TextEdit::new(self.json(page.file, path).and_then(Value::as_str).unwrap_or_default()),
                        _ => TextEdit::new(""),
                    })
                    .collect()
            })
            .collect()
    }

    pub fn matches(&self) -> Option<Vec<(usize, usize)>> {
        let query = self.filter.text.trim().to_lowercase();
        (!query.is_empty()).then(|| {
            PAGES
                .iter()
                .enumerate()
                .flat_map(|(page, entry)| entry.rows.iter().enumerate().filter(|(_, row)| !pages::hidden(row) && row.label().is_some_and(|label| label.to_lowercase().contains(&query))).map(move |(index, _)| (page, index)))
                .collect()
        })
    }

    pub fn invalid_message(&self) -> String {
        let Some(&(page, row)) = self.invalid.first() else { return self.layer_name_error.clone().unwrap_or_default() };
        let entry = &PAGES[page];
        format!("\"{}\" on {}: {} is not a number.", entry.rows[row].label().unwrap_or_default(), entry.group, entry.title)
    }
}

pub(crate) fn not_saved(failure: &str) -> String {
    format!("Not saved. {failure}. Fix the folder or press Cancel.")
}

fn save_viewer3d_options(preferences: &Preferences, dir: &std::path::Path) -> Result<(), String> {
    let mut file = new_eda_3d_viewer_settings();
    let _ = file.load_from_file(Some(dir));
    file.store();
    for path in &preferences.changed_viewer3d {
        if let Some(value) = preferences.viewer3d.doc.get_json(path) {
            file.edit(path, value.clone());
        }
    }
    file.try_save_to_file(Some(dir), false).map(|_| ()).map_err(|error| error.to_string())
}

pub(crate) fn save_hotkeys(preferences: &mut Preferences, dir: &std::path::Path) -> Result<bool, String> {
    let Some(editor) = preferences.hotkeys.as_mut() else { return Ok(false) };
    let file = dir.join("user.hotkeys");
    std::fs::create_dir_all(dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    editor.write(&file).map_err(|error| format!("{}: {error}", file.display()))?;
    Ok(true)
}

impl Preferences {
    pub fn write_all(&mut self, dir: &std::path::Path) -> Vec<String> {
        let mut failures = Vec::new();
        if self.touched[File::Common as usize] {
            self.common.values.fill_session_values();
            if let Err(error) = self.common.try_save_to_file(Some(dir), false) {
                failures.push(error.to_string());
            }
        }
        if self.touched[File::Pcbnew as usize]
            && let Err(error) = self.pcbnew.try_save_to_file(Some(dir), false)
        {
            failures.push(error.to_string());
        }
        if self.touched[File::Eeschema as usize]
            && let Err(error) = self.eeschema.try_save_to_file(Some(dir), false)
        {
            failures.push(error.to_string());
        }
        if self.touched[File::SymbolEditor as usize]
            && let Err(error) = self.symbol_editor.try_save_to_file(Some(dir), false)
        {
            failures.push(error.to_string());
        }
        if self.touched[File::Gerbview as usize]
            && let Err(error) = self.gerbview.try_save_to_file(Some(dir), false)
        {
            failures.push(error.to_string());
        }
        if self.touched[File::Kicad as usize]
            && let Err(error) = self.kicad.try_save_to_file(Some(dir), false)
        {
            failures.push(error.to_string());
        }
        if self.touched[File::FootprintEditor as usize]
            && let Err(error) = self.footprint_editor.try_save_to_file(Some(dir), false)
        {
            failures.push(error.to_string());
        }
        if self.touched[File::DrawingSheetEditor as usize]
            && let Err(error) = self.pl_editor.try_save_to_file(Some(dir), false)
        {
            failures.push(error.to_string());
        }
        if !self.changed_viewer3d.is_empty()
            && let Err(error) = save_viewer3d_options(self, dir)
        {
            failures.push(error);
        }
        failures
    }
}

fn panel(s: &mut State) -> &mut Preferences {
    s.preferences.as_mut().expect("Preferences is open")
}

pub fn edit_of(s: &mut State, page: usize, row: usize) -> &mut TextEdit {
    &mut panel(s).edits[page][row]
}

pub fn filter_of(s: &mut State) -> &mut TextEdit {
    &mut panel(s).filter
}

impl State {
    pub fn open_preferences(&mut self) {
        self.refresh_theme_files();
        let (adapter, adapters) = adapter::open_state();
        let updates = !session_only() && user_settings_dir().is_some_and(|dir| crate::update_notice::allowed(&dir));
        let installs = !session_only() && user_settings_dir().is_some_and(|dir| crate::update_notice::installs_by_itself(&dir));
        let usage = user_settings_dir().filter(|_| !session_only()).map_or((true, true), |dir| crate::usage::choices(&dir));
        let mut preferences = Preferences {
            page: 0,
            reveal: false,
            common: loaded(new_common_settings),
            pcbnew: loaded(new_pcbnew_settings),
            eeschema: loaded(new_eeschema_settings),
            viewer3d: self.viewer3d_for_preferences(),
            changed_viewer3d: Vec::new(),
            symbol_editor: loaded(new_symbol_editor_settings),
            gerbview: loaded(new_gerbview_settings),
            kicad: loaded(new_kicad_settings),
            footprint_editor: loaded(new_footprint_editor_settings),
            pl_editor: loaded(new_pl_editor_settings),
            colors: self.board_colors(),
            interpreter_before: String::new(),
            adapter: adapter.clone(),
            adapter_before: adapter,
            updates,
            installs, installs_before: installs,
            usage, usage_before: usage,
            hints_on: self.ui.hints_on,
            outside_review: self.ui.outside_review,
            can_remove_import: !session_only() && user_settings_dir().is_some_and(|dir| dir.join("carry-over.json").is_file()),
            updates_before: updates,
            stock_models: kelvin_engine::pcb::model3d::stock::cache_dir().map_or(0, |dir| kelvin_engine::pcb::model3d::stock::cache_size(&dir)),
            stock_absent: kelvin_engine::pcb::model3d::stock::cache_dir().map_or(0, |dir| kelvin_engine::pcb::model3d::stock::read_manifest(&dir).absent.len()),
            appearance_before: self.appearance_choice(),
            appearance: self.appearance_choice(),
            move_keeps_wires: self.ui.move_keeps_wires,
            preset_before: self.keymap.preset,
            work_like: None,
            habits: self.ui.habits,
            habits_before: self.ui.habits,
            adapters,
            colors_before: (self.ui.layer_colors, self.ui.user_theme_file.clone(), self.ui.user_theme.clone()),
            select_open: None,
            fonts: std::cell::OnceCell::new(),
            grid_units: vec![(File::DrawingSheetEditor, self.doc.cursor.units)],
            plugin_entries: self.plugins.entries.clone(),
            plugin_selected: 0,
            plugin_icons: self.plugins.icons(),
            plugin_trace: self.plugins.trace.clone(),
            plugin_errors_shown: None,
            plugin_disabled: Vec::new(),
            plugin_python: self.plugins.entries.iter().filter(|entry| self.plugins.has_python_environment(&entry.path)).map(|entry| entry.path.clone()).collect(),
            grid_form: None,
            layer_name_edits: Vec::new(),
            layer_name_error: None,
            touched: [false; 9],
            fast_grid_keys: [crate::shell::keymap::Action::GridFast1, crate::shell::keymap::Action::GridFast2].map(|action| self.keymap.caps(action)),
            sketch: [self.gerbview.display.flashed_items_fill, self.gerbview.display.lines_fill, self.gerbview.display.polygons_fill],
            sketch_changed: false,
            notice: None,
            failed: None,
            confirm_reset: false,
            python_checked: std::cell::RefCell::new(None),
            data_sources: std::cell::RefCell::new(None),
            field_names: field_names::Draft::default(),
            python_pending: std::cell::RefCell::new(None),
            api_socket: self.api_socket(),
            edits: Vec::new(),
            text_items: Vec::new(),
            toolbar: toolbars::Toolbar::of(self),
            hotkeys: None,
            filter: TextEdit::new(""),
            invalid: Vec::new(),
            kit: kit(&self.theme.c),
        };
        preferences.layer_name_edits = preferences.layer_name_edits();
        self.prepare_grid_preferences(&mut preferences);
        preferences.edits = preferences.edits_of();
        preferences.text_items = preferences.text_items_of();
        preferences.field_names = preferences.field_names_of();
        preferences.interpreter_before = preferences.json(File::Common, plugin_status::PATH).and_then(Value::as_str).unwrap_or_default().to_owned();
        self.palette.more = false;
        self.preferences = Some(Box::new(preferences));
        self.draw_color_preview();
        self.ui.palette_open = false;
    }

    pub fn close_preferences(&mut self) {
        let Some(preferences) = self.preferences.take() else { return };
        self.palette.more = false;
        self.ui.layer_picker = None;
        self.show_appearance_choice(preferences.appearance_before);
        let (palette, file, theme) = preferences.colors_before;
        if self.ui.layer_colors != palette || self.ui.user_theme != theme || self.ui.user_theme_file != file {
            if let Err(error) = crate::shell::layers_panel::colors::restore_user_theme(&file, theme.as_ref()) {
                self.say(Kind::Info, "Layer colors", format!("The color theme could not be written: {error}"));
            }
            self.ui.layer_colors = palette;
            self.ui.user_theme_file = file;
            self.ui.user_theme = theme;
            self.refresh_theme_files();
            self.show_layers();
            self.rebuild_sheet();
            self.sync_gerber_theme();
        }
        self.redraw_footprint();
    }

    pub fn preferences_toggle_move_keeps_wires(&mut self) {
        let preferences = panel(self);
        preferences.move_keeps_wires = !preferences.move_keeps_wires;
    }

    pub fn preferences_page(&mut self, page: usize) {
        if !self.finish_grid_edit() {
            return;
        }
        self.palette.more = false;
        if PAGES[page].title == crate::connect_agents::TITLE {
            self.scan_outside_agents();
        }
        let preferences = panel(self);
        preferences.select_open = None;
        preferences.page = page;
        preferences.notice = None;
        preferences.confirm_reset = false;
        preferences.reveal = true;
        preferences.filter = TextEdit::new("");
        self.draw_color_preview();
        let preferences = panel(self);
        for (at, row) in PAGES[page].rows.iter().enumerate() {
            if let Row::Text(_, path @ ("git.authorName" | "git.authorEmail")) = row {
                let shown = preferences.edits[page][at].text.clone();
                preferences.put(PAGES[page].file, path, Value::String(shown));
            }
        }
        if preferences.hotkeys.is_none() && PAGES[page].rows.iter().any(|row| matches!(row, Row::Hotkeys)) {
            let mut editor = crate::shell::keymap::editor::Editor::new();
            editor.translations = self.translations.clone();
            editor.show_set(self.keymap.preset);
            self.preferences.as_mut().expect("Preferences is open").hotkeys = Some(editor);
        }
    }

    pub fn take_preferences_reveal(&mut self, tx: &mut rune::Tx) {
        let Some(preferences) = self.preferences.as_mut().filter(|p| p.reveal) else { return };
        preferences.reveal = false;
        tx.scroll_into_view(format!("preferences-page-{}", preferences.page));
        if PAGES[preferences.page].title == "Grids" {
            tx.scroll_into_view(format!("preferences-grid-{}", preferences.current_grid()));
        }
    }

    pub fn preferences_toggle(&mut self, page: usize, row: usize) {
        let preferences = panel(self);
        let file = PAGES[page].file;
        let item = &PAGES[page].rows[row];
        match item {
            Row::Check(_, path) => {
                let on = !preferences.flag(item, file);
                preferences.put(file, path, Value::Bool(on));
            }
            Row::Inverted(_, path) => {
                let on = preferences.flag(item, file);
                preferences.put(file, path, Value::Bool(on));
            }
            Row::Sketch(_, index) => {
                preferences.sketch[*index] = !preferences.sketch[*index];
                preferences.sketch_changed = true;
            }
            Row::PointerHints => preferences.hints_on = !preferences.hints_on,
            Row::KelvinUpdates => preferences.updates = !preferences.updates,
            Row::KelvinInstall => preferences.installs = !preferences.installs,
            Row::KelvinUsage => preferences.usage.0 = !preferences.usage.0,
            Row::KelvinImprove => preferences.usage.1 = !preferences.usage.1,
            Row::Habit(_, key) => {
                let on = !preferences.flag(item, file);
                preferences.habits.set_value(*key, on);
            }
            Row::Flag(_, path, on) => {
                let now = preferences.number_of(file, path) != 0;
                preferences.put(file, path, Value::from(if now { 0 } else { *on }));
            }
            _ => {}
        }
        if PAGES[page].group == "Colors" && PAGES[page].file == File::SymbolEditor {
            self.draw_color_preview();
        }
    }

    pub fn press_preference_swatch(&mut self, page: usize, row: usize) {
        let Row::Swatch(_, path, default) = &PAGES[page].rows[row] else { return };
        let preferences = panel(self);
        let current = preferences.swatch_color(PAGES[page].file, path, default);
        self.ui.layer_picker = Some(Box::new(Picker::new(current, Color4d::new(default[0], default[1], default[2], default[3]), Host::Preference(page, row))));
    }

    pub fn apply_preference_color(&mut self) {
        let Some(picker) = self.ui.layer_picker.take() else { return };
        let Host::Preference(page, row) = picker.host else { return };
        let Row::Swatch(_, path, _) = &PAGES[page].rows[row] else { return };
        let mut color = picker.color();
        if PAGES[page].file == File::Viewer3d {
            color.a = 1.0;
        }
        panel(self).put(PAGES[page].file, path, color.to_json());
    }

    pub fn preferences_pick(&mut self, page: usize, row: usize, value: i64) {
        let preferences = panel(self);
        let file = PAGES[page].file;
        let (Row::Pick(_, path, _) | Row::Grid(_, path)) = &PAGES[page].rows[row] else { return };
        let as_flag = matches!(preferences.json(file, path), Some(Value::Bool(_)));
        preferences.put(file, path, if as_flag { Value::Bool(value != 0) } else { Value::from(value) });
    }

    pub fn preferences_name(&mut self, page: usize, row: usize, value: &str) {
        let preferences = panel(self);
        let Row::Name(_, path, _) = &PAGES[page].rows[row] else { return };
        preferences.put(PAGES[page].file, path, Value::String(value.to_owned()));
        if PAGES[page].group == "Colors" && PAGES[page].file == File::SymbolEditor {
            self.draw_color_preview();
        }
    }

    pub fn preferences_preset(&mut self, page: usize, row: usize) {
        let Row::Preset(_, values) = &PAGES[page].rows[row] else { return };
        self.apply_preset(PAGES[page].file, values);
    }

    fn apply_preset(&mut self, file: File, values: &[(&'static str, i64)]) {
        let preferences = panel(self);
        for &(path, value) in values {
            let as_flag = matches!(preferences.json(file, path), Some(Value::Bool(_)));
            preferences.put(file, path, if as_flag { Value::Bool(value != 0) } else { Value::from(value) });
        }
    }

    pub fn preferences_edited(&mut self, page: usize, row: usize) {
        let preferences = panel(self);
        let file = PAGES[page].file;
        let text = preferences.edits[page][row].text.trim();
        preferences.invalid.retain(|bad| *bad != (page, row));
        match &PAGES[page].rows[row] {
            Row::Text(_, path) => preferences.put(file, path, Value::String(preferences.edits[page][row].text.clone())),
            Row::Number { path, scale, whole, range, unit, .. } => {
                let Some(typed) = text.parse::<f64>().ok().filter(|v| v.is_finite()) else {
                    preferences.invalid.push((page, row));
                    return;
                };
                let value = match length_scale(unit) {
                    Some(nm) => preferences.units_of(file).to_nm(typed) as f64 / nm,
                    None => typed,
                };
                let clamped = range.map_or(value, |(min, max)| value.clamp(min, max));
                if clamped != value && length_scale(unit).is_none() {
                    preferences.edits[page][row] = TextEdit::new(shown(clamped));
                }
                let stored = clamped / scale;
                let integer = *whole || preferences.json(file, path).is_some_and(Value::is_i64);
                let saved = if integer { Value::from(stored.round() as i64) } else { Value::from((stored * 1e6).round() / 1e6) };
                preferences.put(file, path, saved);
            }
            _ => {}
        }
    }

    pub fn preferences_show_invalid(&mut self, tx: &mut rune::Tx) {
        let preferences = panel(self);
        let Some(&(page, row)) = preferences.invalid.first() else { return };
        self.preferences_page(page);
        if panel(self).page != page {
            return;
        }
        tx.scroll_into_view(format!("preferences-field-{page}-{row}"));
    }

    pub fn preferences_ok(&mut self) {
        if self.preferences_ask_white_space() {
            return;
        }
        let dir = if session_only() { None } else { user_settings_dir() };
        self.preferences_ok_in(dir.as_deref());
    }

    pub(crate) fn preferences_ok_in(&mut self, dir: Option<&std::path::Path>) {
        if self.preferences.is_none() || !self.finish_grid_edit() {
            return;
        }
        let Some(mut preferences) = self.preferences.take() else { return };
        if !preferences.invalid.is_empty() || preferences.layer_name_error.is_some() {
            self.preferences = Some(preferences);
            return;
        }
        let interpreter = preferences.json(File::Common, plugin_status::PATH).and_then(Value::as_str).unwrap_or_default().to_owned();
        let interpreter_changed = !interpreter.is_empty() && interpreter != preferences.interpreter_before;
        if interpreter_changed && !preferences.interpreter_valid(&interpreter) {
            self.say(Kind::Info, "Python interpreter not changed", format!("{interpreter} is not a usable Python 3. Fix the path or press Cancel."));
            self.preferences = Some(preferences);
            return;
        }
        preferences.failed = None;
        let mut failures: Vec<String> = Vec::new();
        let mut hotkeys_written = false;
        if let Some(dir) = dir {
            preferences.keep_theme(dir, self.ui.layer_colors, &self.ui.user_theme_file);
            match save_hotkeys(&mut preferences, dir) {
                Ok(written) => hotkeys_written = written,
                Err(error) => failures.push(error),
            }
            failures.extend(preferences.write_all(dir));
            if preferences.save_adapter(dir).is_err() {
                self.say(Kind::Info, "Preferences", "The graphics adapter could not be saved to kelvin.json.");
            }
            crate::update_notice::save_choices(dir, (preferences.updates, preferences.updates_before), (preferences.installs, preferences.installs_before));
            crate::update_notice::remember_choices(&mut self.updates, preferences.updates, preferences.installs);
            crate::update_notice::stop_if_switched_off(&mut self.updates, dir);
            crate::usage::save_choices(dir, preferences.usage, preferences.usage_before);
            if self.appearance_choice() != preferences.appearance_before && appearance::save_choice(dir, self.appearance_choice()).is_err() {
                self.say(Kind::Info, "Preferences", "The appearance could not be saved to kelvin.json.");
            }
            if self.ui.move_keeps_wires != preferences.move_keeps_wires && wires::save(dir, preferences.move_keeps_wires).is_err() {
                self.say(Kind::Info, "Schematic", "The move setting could not be saved to kelvin.json.");
            }
            if preferences.work_like.is_none() && preferences.habits != preferences.habits_before {
                preferences.habits.save(&dir);
            }
        }
        if failures.is_empty() && let Err(error) = self.save_ledger_preferences(&preferences, dir) {
            failures.push(error);
        }
        if let Some(first) = failures.first() {
            preferences.failed = Some(not_saved(first));
            self.preferences = Some(preferences);
            return;
        }
        let chosen = preferences.hotkeys.as_ref().and_then(|editor| editor.set.as_ref()).map(|set| set.preset).filter(|&preset| preset != preferences.preset_before);
        if let Some(preset) = preferences.work_like {
            self.work_like_in(preset, preferences.habits, false, dir);
        } else if hotkeys_written {
            self.keymap = crate::shell::keymap::Keymap::new(self.keymap.preset);
        }
        if let Some(preset) = chosen {
            self.choose_keymap(preset);
        }
        if interpreter_changed {
            self.plugins.interpreter_changed(std::path::Path::new(&interpreter));
        }
        self.apply_preferences(&preferences);
        self.load_editor_grids(Some(&preferences));
    }

    fn apply_preferences(&mut self, preferences: &Preferences) {
        self.ui.hints_on = preferences.hints_on;
        self.set_outside_review_mode(preferences.outside_review);
        if preferences.work_like.is_none() {
            self.ui.habits = preferences.habits;
            self.apply_habits();
        }
        self.ui.move_keeps_wires = preferences.move_keeps_wires;
        self.plugins.entries.retain(|entry| !preferences.plugin_disabled.contains(&entry.path));
        self.apply_toolbar_preferences(preferences);
        if !preferences.changed_viewer3d.is_empty() {
            self.apply_viewer3d_options(&preferences.viewer3d, &preferences.changed_viewer3d);
        }
        if preferences.touched[File::Gerbview as usize] {
            self.apply_gerbview_display(&preferences.gerbview.values);
        }
        if preferences.sketch_changed {
            self.apply_gerbview_sketch(preferences.sketch);
        }
        if preferences.touched[File::Common as usize] {
            self.ui.common = Box::new(preferences.common.values.clone());
            self.show_appearance();
            self.sync_api_server();
        }
        if preferences.touched[File::Eeschema as usize] {
            self.ui.eeschema = Box::new(preferences.eeschema.values.clone());
            if let Some(engine) = self.engine.as_mut() {
                engine.set_global_field_templates(&self.ui.eeschema.drawing_field_names);
            }
            self.rebuild_sheet();
        }
        if preferences.touched[File::Pcbnew as usize] {
            self.ui.pcbnew = Box::new(preferences.pcbnew.values.clone());
            self.apply_board_display();
        }
        if preferences.touched[File::FootprintEditor as usize] {
            *self.ui.footprint_editor = preferences.footprint_editor.values.clone();
            self.redraw_footprint();
            if let Some(engine) = self.engine.as_mut() {
                engine.set_footprint_editor_defaults(&self.ui.footprint_editor);
            }
        }
        if preferences.touched[File::DrawingSheetEditor as usize] {
            *self.ui.pl_editor = preferences.pl_editor.values.clone();
        }
        if preferences.touched[File::SymbolEditor as usize] {
            *self.ui.symbol_editor = preferences.symbol_editor.values.clone();
            self.symbol_editor.hide_electrical_types = !self.ui.symbol_editor.show_pin_electrical_type;
            if self.symbol_editor.open.is_some() {
                self.rebuild_symbol(false);
            }
        }
    }
}
