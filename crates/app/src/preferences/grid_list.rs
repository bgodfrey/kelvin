// Port of KiCad 10.0.8 common/dialogs/panel_grid_settings.cpp (OnAddGrid, OnEditGrid, OnRemoveGrid, OnMoveGridUp, OnMoveGridDown, RebuildGridSizes) and common/dialogs/dialog_grid_settings.cpp (the grid form).

use kelvin_engine::libeval::units::{EdaDataType, EdaUnits, IuScale, PCB_IU_SCALE, SCH_IU_SCALE};
use kelvin_engine::properties::units::message_text_from_value;
use kelvin_engine::settings::app_settings::GridSettings;
use kelvin_engine::settings::grid_settings::Grid;
use kelvin_engine::settings::params::ParamValue;
use rune::TextEdit;
use serde_json::Value;

use super::pages::{File, PAGES};
use super::{Preferences, panel};
use crate::shell::{State, View, grid_slot};
use crate::shell::model::{Units, field_length};
use crate::shell::palette::form::length_nm;

pub(super) const CURRENT: &str = "window.grid.last_size";
const LIST: &str = "window.grid.sizes";
const EDITORS: [View; 5] = [View::Board, View::Schematic, View::Footprint, View::Symbol, View::Gerber];
const INDEX_PATHS: [&str; 8] = [
    CURRENT,
    "window.grid.fast_grid_1",
    "window.grid.fast_grid_2",
    "window.grid.override_connected_idx",
    "window.grid.override_wires_idx",
    "window.grid.override_vias_idx",
    "window.grid.override_text_idx",
    "window.grid.override_graphics_idx",
];
const MIN_MM: f64 = 0.001;
const MAX_MM: f64 = 1000.0;

pub struct GridForm {
    pub editing: Option<usize>,
    pub name: TextEdit,
    pub x: TextEdit,
    pub y: TextEdit,
    pub linked: bool,
    pub error: Option<String>,
}

fn scale_of(file: File) -> IuScale {
    match file {
        File::Pcbnew | File::FootprintEditor => PCB_IU_SCALE,
        File::Gerbview => IuScale::new(1e5),
        File::DrawingSheetEditor => IuScale::new(1e3),
        _ => SCH_IU_SCALE,
    }
}

fn message_text(grid: &Grid, scale: &IuScale, unit: EdaUnits) -> String {
    let size = |size: &str| message_text_from_value(scale, unit, crate::shell::grid_nm(size) as f64 / 1e6 * scale.iu_per_mm, true, EdaDataType::Distance);
    let (x, y) = (size(&grid.x), size(&grid.y));
    if x == y { x } else { format!("{x} x {y}") }
}

pub fn user_units_message_text(grid: &Grid, file: File, units: Units) -> String {
    message_text(grid, &scale_of(file), units.eda())
}

pub fn label_of(grid: &Grid, file: File, units: Units) -> String {
    let scale = scale_of(file);
    let primary = units.eda();
    let secondary = if units == Units::Mm { EdaUnits::Mils } else { EdaUnits::Mm };
    let name = if grid.name.is_empty() { String::new() } else { format!("{}: ", grid.name) };
    let compact = |unit| {
        message_text(grid, &scale, unit).split_whitespace().map(|part| {
            if part.contains('.') { part.trim_end_matches('0').trim_end_matches('.') } else { part }
        }).collect::<Vec<_>>().join(" ")
    };
    format!("{name}{} / {}", compact(primary), compact(secondary))
}

fn clamp_index(preferences: &Preferences, file: File, path: &str, len: usize) -> usize {
    let index = preferences.number_of(file, path);
    usize::try_from(index).ok().filter(|&index| index < len).unwrap_or(0)
}

fn store(preferences: &mut Preferences, file: File, old: &[Grid], new: Vec<Grid>) {
    let remembered: Vec<(&'static str, Option<&Grid>)> = INDEX_PATHS
        .iter()
        .map(|&path| {
            let index = usize::try_from(preferences.number_of(file, path)).ok().filter(|&index| index < old.len()).unwrap_or(0);
            (path, old.get(index))
        })
        .collect();
    let remapped: Vec<(&'static str, usize)> = remembered.into_iter().map(|(path, grid)| (path, grid.and_then(|grid| new.iter().position(|other| other == grid)).unwrap_or(0))).collect();
    preferences.put(file, LIST, new.to_json());
    for (path, index) in remapped {
        preferences.put(file, path, Value::from(index));
    }
}

fn duplicate(list: &[Grid], grid: &Grid, file: File, units: Units) -> Option<String> {
    list.iter().find(|other| *other == grid).map(|other| format!("Grid size '{}' already exists.", user_units_message_text(other, file, units)))
}

impl Preferences {
    pub(super) fn current_grid(&self) -> usize {
        let file = self.grid_file();
        clamp_index(self, file, CURRENT, self.grid_list(file).len())
    }

    fn grid_file(&self) -> File {
        PAGES[self.page].file
    }
}

pub fn name_of(s: &mut State) -> &mut TextEdit {
    &mut form(s).name
}

pub fn x_of(s: &mut State) -> &mut TextEdit {
    &mut form(s).x
}

pub fn y_of(s: &mut State) -> &mut TextEdit {
    &mut form(s).y
}

fn form(s: &mut State) -> &mut GridForm {
    panel(s).grid_form.as_mut().expect("the grid form is open")
}

impl State {
    fn editor_grid(&self, view: View) -> (File, &GridSettings) {
        match view {
            View::Board | View::Board3d => (File::Pcbnew, &self.ui.pcbnew.base.window.inner.grid),
            View::Schematic => (File::Eeschema, &self.ui.eeschema.base.window.inner.grid),
            View::Footprint => (File::FootprintEditor, &self.ui.footprint_editor.base.window.inner.grid),
            View::Symbol => (File::SymbolEditor, &self.ui.symbol_editor.base.window.inner.grid),
            View::Gerber => (File::Gerbview, &self.gerbview.settings.base.window.inner.grid),
        }
    }

    pub(super) fn prepare_grid_preferences(&self, preferences: &mut Preferences) {
        for view in EDITORS {
            let (file, grid) = self.editor_grid(view);
            preferences.grid_units.push((file, self.editor_units(view)));
            let index = self.ui.grid[grid_slot(view)];
            if !grid.grids.is_empty() && preferences.grid_list(file) != grid.grids {
                preferences.put(file, LIST, grid.grids.to_json());
            }
            if index < preferences.grid_list(file).len() && preferences.number_of(file, CURRENT) != index as i64 {
                preferences.put(file, CURRENT, index.into());
            }
            preferences.touched[file as usize] = false;
        }
    }

    pub(crate) fn load_editor_grids(&mut self, changed: Option<&Preferences>) {
        for view in EDITORS {
            let (file, settings) = self.editor_grid(view);
            if changed.is_some_and(|p| !p.touched[file as usize]) || settings.grids.is_empty() {
                continue;
            }
            let slot = grid_slot(view);
            let current = usize::try_from(settings.last_size_idx).ok().filter(|&i| i < settings.grids.len()).unwrap_or(0);
            self.ui.grids[slot] = settings.grids.iter().map(|grid| crate::shell::grid_nm(&grid.x)).collect();
            self.ui.grid[slot] = current;
        }
    }

    pub fn edit_grids(&mut self) {
        let (file, _) = self.editor_grid(self.ui.view);
        if let Some(page) = PAGES.iter().position(|page| page.file == file && page.title == "Grids") {
            self.open_preferences();
            self.preferences_page(page);
        }
    }

    pub fn grid_list_select(&mut self, index: usize) {
        let editing = panel(self).grid_form.is_some();
        let adding = panel(self).grid_form.as_ref().is_some_and(|form| form.editing.is_none());
        let before = panel(self).current_grid();
        if editing && !self.finish_grid_edit() {
            return;
        }
        let preferences = panel(self);
        let file = preferences.grid_file();
        let index = index + usize::from(adding && index >= before);
        if index < preferences.grid_list(file).len() {
            preferences.put(file, CURRENT, index.into());
            preferences.reveal = true;
            if editing {
                self.grid_list_edit();
            }
        }
    }

    pub fn grid_list_add(&mut self) {
        if !self.finish_grid_edit() {
            return;
        }
        panel(self).grid_form = Some(GridForm { editing: None, name: TextEdit::new(""), x: TextEdit::new(""), y: TextEdit::new(""), linked: true, error: None });
    }

    pub fn grid_list_edit(&mut self) {
        let preferences = panel(self);
        if preferences.grid_form.is_some() {
            return;
        }
        let units = preferences.units_of(preferences.grid_file());
        let list = preferences.grid_list(preferences.grid_file());
        let Some(grid) = list.get(preferences.current_grid()) else { return };
        let linked = grid.x == grid.y;
        let display = |size: &str| field_length(crate::shell::grid_nm(size), units);
        preferences.grid_form = Some(GridForm {
            editing: Some(preferences.current_grid()),
            name: TextEdit::new(&grid.name),
            x: TextEdit::new(display(&grid.x)),
            y: TextEdit::new(if linked { String::new() } else { display(&grid.y) }),
            linked,
            error: None,
        });
    }

    pub fn grid_form_linked(&mut self) {
        let form = form(self);
        form.linked = !form.linked;
        if !form.linked && form.y.text.is_empty() {
            form.y = TextEdit::new(&form.x.text);
        }
    }

    pub fn grid_form_cancel(&mut self) {
        panel(self).grid_form = None;
    }

    pub(super) fn finish_grid_edit(&mut self) -> bool {
        if panel(self).grid_form.is_some() {
            self.grid_form_ok();
        }
        let preferences = panel(self);
        if preferences.grid_form.is_some() {
            preferences.filter = TextEdit::new("");
            preferences.reveal = true;
            return false;
        }
        true
    }

    pub fn grid_form_ok(&mut self) {
        let preferences = panel(self);
        let file = preferences.grid_file();
        let units = preferences.units_of(file);
        let Some(form) = preferences.grid_form.as_mut() else { return };
        let parse = |text: &str| length_nm(text.trim(), units).filter(|nm| (MIN_MM..=MAX_MM).contains(&(*nm as f64 / 1e6)));
        let Some(x) = parse(&form.x.text) else {
            form.error = Some("Grid size X out of range.".to_owned());
            return;
        };
        let y = if form.linked { Some(x) } else { parse(&form.y.text) };
        let Some(y) = y else {
            form.error = Some("Grid size Y out of range.".to_owned());
            return;
        };
        let grid = Grid::new(form.name.text.trim(), &field_length(x, Units::Mm), &field_length(y, Units::Mm));
        let editing = form.editing;
        let old = preferences.grid_list(file);
        if editing.and_then(|row| old.get(row)).is_some_and(|prior| {
            prior.name == grid.name && crate::shell::grid_nm(&prior.x) == crate::shell::grid_nm(&grid.x)
                && crate::shell::grid_nm(&prior.y) == crate::shell::grid_nm(&grid.y)
        }) {
            preferences.grid_form = None;
            return;
        }
        if let Some(message) = duplicate(&old, &grid, file, units) {
            preferences.grid_form.as_mut().expect("the form is open").error = Some(message);
            return;
        }
        let mut new = old.clone();
        let row = match editing {
            Some(row) => {
                new[row] = grid;
                row
            }
            None => {
                let row = clamp_index(preferences, file, CURRENT, old.len());
                new.insert(row, grid);
                row
            }
        };
        let mut before = old;
        if editing.is_some() {
            before[row] = new[row].clone();
        }
        store(preferences, file, &before, new);
        preferences.put(file, CURRENT, Value::from(row));
        preferences.reveal = true;
        preferences.grid_form = None;
    }

    pub fn grid_list_remove(&mut self) {
        if !self.finish_grid_edit() {
            return;
        }
        let preferences = panel(self);
        let file = preferences.grid_file();
        let old = preferences.grid_list(file);
        let row = preferences.current_grid();
        if old.len() <= 1 || row >= old.len() {
            return;
        }
        let mut new = old.clone();
        new.remove(row);
        store(preferences, file, &old, new);
        preferences.reveal = true;
    }

    pub fn grid_list_move(&mut self, up: bool) {
        if !self.finish_grid_edit() {
            return;
        }
        let preferences = panel(self);
        let file = preferences.grid_file();
        let old = preferences.grid_list(file);
        let row = preferences.current_grid();
        let other = if up { row.checked_sub(1) } else { Some(row + 1).filter(|&other| other < old.len()) };
        let Some(other) = other.filter(|_| row < old.len()) else { return };
        let mut new = old.clone();
        new.swap(row, other);
        store(preferences, file, &old, new);
        preferences.reveal = true;
    }
}
