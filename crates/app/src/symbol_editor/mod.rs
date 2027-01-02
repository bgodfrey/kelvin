// Port of KiCad 10.0.8 eeschema/symbol_edit_frame.cpp (the symbol editor: the library tree beside a canvas that shows
// the symbol) and common/lib_tree_model_adapter.cpp (UpdateSearchString: the rows of the tree under its filter).

use crate::shell::feedback::Kind;

mod edit;
mod import;
pub mod item;
mod units;
mod parts;
mod side;
pub(crate) mod strip;
mod tree;

use std::collections::{HashMap, HashSet};

use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::properties::symbol_view::SymbolView;
use kelvin_engine::core::Call;
use kelvin_engine::core::design::SCHEMATIC_COPY;
use kelvin_engine::sch::erc::describe::pin_type_text;
use kelvin_engine::library::LibraryKind;
use kelvin_engine::sch::field::FieldId;
use kelvin_engine::sch::lib_symbol::{LibItem, LibSymbol, Pin, PowerKind, str_num_cmp_ignore_case};
use kelvin_engine::sch::screen::SchItem;
use kelvin_render::Handle;
use kelvin_render::library::symbol_editor_scene;
use rune::{El, TextEdit, Tx, col, el};
use rune_kit::{Button, ButtonVariant};
use serde_json::json;

use super::chrome::hovered;
use super::confirm;
use crate::theme::LayerPalette;
use crate::theme::schematic::sheet_colors;
use super::stage::{notice, slot};
use super::tools::{self, SymbolDrawKind as DrawKind};
use super::{List, SYMBOL, State, View};

#[cfg(test)]
pub(super) mod tests;
#[cfg(test)]
mod dialog_tests;
#[cfg(test)]
mod leaving_tests;

pub use parts::{Part, emphasize};
pub use side::side;
pub use strip::row_of as tool_strip;
pub use tree::panel;
use crate::library_tree::{self, TreeRow};

const TREE: &str = "sym-tree";
const FILTER: &str = "sym-filter";

#[derive(Default)]
pub struct SymbolEditor {
    pub svg_requested: bool,
    pub import_requested: bool,
    pub import_library: Option<String>,
    pub view_png_requested: bool,
    pub filter: TextEdit,
    pub expanded: Vec<String>,
    pub rows: Vec<TreeRow>,
    pub open: Option<String>,
    pub schematic_symbol: Option<Kiid>,
    pub reveal: bool,
    pub unit: i32,
    pub body_style: i32,
    pub units: i32,
    pub body_styles: i32,
    pub drawn: bool,
    pub extent: Option<(V2, V2)>,
    pub cursor: usize,
    pub keyed: bool,
    pub back: Option<View>,
    pub focus: bool,
    pub failed: Vec<(String, String)>,
    pub problem: Option<(String, String)>,
    pub view: SymbolView,
    pub parent: String,
    pub power: Option<&'static str>,
    pub fields: Vec<FieldRow>,
    pub keywords: String,
    pub filters: String,
    pub pin_rows: Vec<PinRow>,
    pub number_width: f32,
    pub next_pin: String,
    pub last_pin: Option<Kiid>,
    pub edited: bool,
    pub edit: Option<FieldEdit>,
    pub field_text: TextEdit,
    pub parts: Vec<Part>,
    pub owner: HashMap<Handle, usize>,
    pub backgrounds: HashSet<Handle>,
    pub hide_electrical_types: bool,
    pub pin_numbers_forced: bool,
    pub synced_pins: Option<bool>,
    pub units_locked: bool,
    pub pinned: Vec<String>,
    pub actions_open: bool,
    pub pins_shown: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FieldRow {
    pub name: String,
    pub text: String,
    pub visible: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PinRow {
    pub id: Kiid,
    pub number: String,
    pub name: String,
    pub kind: String,
}

#[derive(Default)]
pub struct FieldEdit {
    pub name: String,
    pub error: Option<String>,
    pub armed: bool,
    pub item: Option<item::ItemEdit>,
}

impl State {
    pub(in crate::shell) fn symbol_palette(&self) -> (LayerPalette, Option<crate::shell::layers_panel::colors::Theme>) {
        let symbol_prefs = &self.ui.symbol_editor;
        match (symbol_prefs.use_eeschema_color_settings, symbol_prefs.base.params.appearance_color_theme.as_str()) {
            (true, _) => (self.ui.layer_colors, self.ui.user_theme.clone()),
            (false, "_builtin_classic") => (LayerPalette::KiCadClassic, None),
            (false, "_builtin_default") => (LayerPalette::KiCad, None),
            (false, file) => match self.theme_file(file) {
                Some(theme) => (LayerPalette::User, Some(theme.colors.clone())),
                None => (LayerPalette::KiCad, None),
            },
        }
    }

    pub fn show_symbol_editor(&mut self) {
        if self.ui.view == View::Symbol {
            let back = self.symbol_editor.back.take().unwrap_or(View::Schematic);
            self.set_view(back);
            return;
        }
        self.symbol_editor.back = Some(self.ui.view);
        self.symbol_editor.focus = true;
        std::sync::Arc::make_mut(&mut self.selected).clear();
        self.set_view(View::Symbol);
        self.symbol_rows();
        let editor = &mut self.symbol_editor;
        editor.cursor = 0;
        editor.keyed = true;
    }

    pub fn edit_library_symbol(&mut self) {
        if self.ui.view == View::Symbol && self.symbol_editor.schematic_symbol.is_some() {
            let lib_id = self.engine.as_ref().and_then(|engine| {
                let design = engine.design();
                let doc = design.library(SCHEMATIC_COPY)?;
                design.lib(doc).symbols.first().map(|symbol| symbol.lib_id.format())
            });
            let (unit, body_style) = (self.symbol_editor.unit, self.symbol_editor.body_style);
            if let Some(lib_id) = lib_id {
                self.open_library_symbol_at(lib_id, unit, body_style, true);
            }
            return;
        }
        if self.ui.view != View::Schematic {
            return;
        }
        let Some((lib_id, unit, body_style)) = self.selected_library_symbol() else { return };
        self.show_symbol_editor();
        self.open_library_symbol_at(lib_id, unit, body_style, true);
    }

    pub fn edit_schematic_symbol(&mut self) {
        if self.ui.view != View::Schematic {
            return;
        }
        let Some((id, unit, body_style)) = self.selected_schematic_symbol() else { return };
        let name = match self.engine.as_mut().map(|engine| engine.open_schematic_symbol(id)) {
            Some(Ok(name)) => name,
            Some(Err(error)) => {
                self.say(Kind::Refusal { near: None }, "Edit Symbol", error.to_string());
                return;
            }
            None => return,
        };
        self.show_symbol_editor();
        self.open_library_symbol_at(format!("{SCHEMATIC_COPY}:{name}"), unit, body_style, true);
        if self.symbol_editor.open.is_some() {
            self.symbol_editor.schematic_symbol = Some(id);
        }
    }

    pub(crate) fn schematic_copy_reference(&self) -> Option<String> {
        let design = self.engine.as_ref()?.design();
        let doc = design.library(SCHEMATIC_COPY)?;
        design.lib(doc).symbols.first()?.fields.iter().find(|field| field.id == FieldId::Reference).map(|field| field.text.text.clone())
    }

    pub(crate) fn can_close_symbol_from_schematic(&mut self, proceed: impl FnOnce(&mut State) + 'static) {
        let Some(id) = self.symbol_editor.schematic_symbol.filter(|_| self.symbol_editor.edited) else { return proceed(self) };
        let message = format!("Save changes to '{}' before closing?", self.schematic_copy_reference().unwrap_or_default());
        confirm::handle_unsaved_changes(
            self,
            &message,
            move |s| {
                s.save_symbol_to_schematic(id);
                !s.symbol_editor.edited
            },
            move |s| {
                if s.symbol_editor.edited {
                    if let Some(engine) = s.engine.as_mut() {
                        let _ = engine.open_schematic_symbol(id);
                    }
                    s.rebuild_symbol(false);
                }
                proceed(s);
            },
        );
    }

    fn save_symbol_to_schematic(&mut self, id: Kiid) {
        let sheet_path = self.sheets.as_ref().and_then(|sheets| sheets.entries.get(sheets.current)).map(|entry| entry.path.clone());
        let call = Call { command: "symbol.update_from_editor".to_owned(), args: json!({ "symbol": id.to_string(), "sheet_path": sheet_path }) };
        match self.engine_apply(call) {
            Ok(applied) => {
                let copy_saved = self.engine.as_mut().and_then(|engine| engine.design().library(SCHEMATIC_COPY).map(|doc| engine.save_library(doc)));
                match copy_saved {
                    Some(Ok(_)) => {
                        let detail = if applied.is_some() { "The symbol is saved to the schematic." } else { "The schematic equals the symbol." };
                        self.say(Kind::Saved, "Saved", detail);
                        self.rebuild_symbol(false);
                    }
                    Some(Err(error)) => {
                        self.say(Kind::SaveFailed, "Not saved", error.to_string());
                        self.rebuild_symbol(false);
                    }
                    None => self.say(Kind::Refusal { near: None }, "Not saved", "The schematic's library copy is not loaded; reload the project and try again."),
                }
            }
            Err(error) => self.say(Kind::SaveFailed, "Not saved", error),
        }
    }

    pub fn take_symbol_view_png(&mut self, tx: &mut Tx) -> bool {
        if !std::mem::take(&mut self.symbol_editor.view_png_requested) {
            return false;
        }
        let Some(open) = self.symbol_editor.open.clone() else {
            self.say(Kind::Refusal { near: None }, "Export View as PNG", "No symbol to export");
            return true;
        };
        let name = open.split_once(':').map_or(open.as_str(), |(_, name)| name).replace(['/', '\\'], "_");
        let directory = self.engine.as_ref().map(|engine| engine.design().dir.clone());
        let options = rune::FileDialogOptions { title: "Export View as PNG".into(), directory, file_name: Some(format!("{name}.png")), ..Default::default() }.filter("PNG files", &["png"]);
        tx.save_file(options, move |s: &mut State, result, _| {
            if let Ok(Some(path)) = result {
                let path = if path.extension().is_none() { path.with_extension("png") } else { path };
                s.export_symbol_view_to(&path);
            }
        });
        true
    }

    pub fn take_symbol_svg(&mut self, tx: &mut Tx) -> bool {
        if !std::mem::take(&mut self.symbol_editor.svg_requested) {
            return false;
        }
        let Some(open) = self.symbol_editor.open.clone() else {
            self.say(Kind::Refusal { near: None }, "Export Symbol as SVG", "No symbol to export");
            return true;
        };
        let Some((library, name)) = open.split_once(':').map(|(library, name)| (library.to_owned(), name.to_owned())) else { return true };
        let directory = self.engine.as_ref().map(|engine| engine.design().dir.clone());
        let options = rune::FileDialogOptions { title: "SVG File Name".into(), directory, file_name: Some(format!("{name}.svg").replace(['/', '\\'], "_")), ..Default::default() }.filter("SVG files", &["svg"]);
        tx.save_file(options, move |s: &mut State, result, _| {
            if let Ok(Some(path)) = result {
                s.export_symbol_svg_to(&library, &name, &path);
            }
        });
        true
    }

    pub fn export_symbol_svg_to(&mut self, library: &str, name: &str, path: &std::path::Path) {
        let path = if path.extension().is_none() { path.with_extension("svg") } else { path.to_path_buf() };
        let (unit, body_style) = (self.symbol_editor.unit, self.symbol_editor.body_style);
        let args = json!({ "library": library, "symbol": name, "file": path.to_string_lossy(), "unit": unit, "body_style": body_style });
        if self.symbol_call("lib_symbol.export_svg", args) {
            self.say(Kind::Info, "Export Symbol as SVG", format!("The symbol is saved as {}.", path.display()));
        }
    }

    pub fn export_symbol_view_to(&mut self, path: &std::path::Path) {
        let canvas = &self.canvases[SYMBOL];
        let [width, height] = canvas.viewport();
        let size = (width.round() as u32, height.round() as u32);
        if size.0 == 0 || size.1 == 0 {
            self.say(Kind::Refusal { near: None }, "Export View as PNG", "The view has no size yet.");
            return;
        }
        let png = match kelvin_render::try_render_png(&canvas.scene, &canvas.camera(1.0), size) {
            Ok(png) => png,
            Err(error) => {
                self.say(Kind::Refusal { near: None }, "Export View as PNG", error);
                return;
            }
        };
        match std::fs::write(path, png) {
            Ok(()) => self.say(Kind::Info, "Export View as PNG", format!("The view is saved as {}.", path.display())),
            Err(error) => self.say(Kind::Refusal { near: None }, "Export View as PNG", format!("Can't save file '{}': {error}", path.display())),
        }
    }

    pub fn selected_schematic_symbol(&self) -> Option<(Kiid, i32, i32)> {
        let schematic = self.engine.as_ref()?.design().schematic.as_ref()?;
        schematic.screens.iter().flat_map(|loaded| &loaded.screen.items).find_map(|item| match item {
            SchItem::Symbol(symbol) if self.selected.contains(&symbol.uuid) => Some((symbol.uuid, symbol.unit, symbol.body_style)),
            _ => None,
        })
    }

    pub fn selected_library_symbol(&self) -> Option<(String, i32, i32)> {
        let schematic = self.engine.as_ref()?.design().schematic.as_ref()?;
        schematic.screens.iter().flat_map(|loaded| &loaded.screen.items).find_map(|item| match item {
            SchItem::Symbol(symbol) if self.selected.contains(&symbol.uuid) => Some((symbol.lib_id.format(), symbol.unit, symbol.body_style)),
            _ => None,
        })
    }

    pub fn symbol_rows(&mut self) {
        let Some(engine) = &self.engine else { return };
        let editor = &mut self.symbol_editor;
        editor.pinned = engine.project.as_ref().map(|project| project.file.pinned_symbol_libs()).unwrap_or_default();
        editor.rows = library_tree::rows(engine.libraries(), LibraryKind::Symbol, &editor.filter.text, &editor.expanded, &editor.pinned);
        editor.cursor = editor.cursor.min(editor.rows.len().saturating_sub(1));
    }

    pub(crate) fn symbol_library_file(&self, nickname: &str) -> Option<std::path::PathBuf> {
        let engine = self.engine.as_ref()?;
        if engine.design().library(nickname).is_some_and(|doc| engine.modified().contains(&doc)) {
            return None;
        }
        Some(engine.libraries().chooser_rows(LibraryKind::Symbol).find(|library| library.nickname == nickname)?.path.clone())
    }

    pub fn expand_all_symbol_libraries(&mut self, expand: bool) {
        if expand {
            crate::shell::library_load::start(self, crate::shell::library_load::Then::SymbolEditor);
            return;
        }
        self.symbol_editor.expanded.clear();
        self.symbol_rows();
    }

    pub(crate) fn expanded_all_symbol_libraries(&mut self) {
        let Some(engine) = &self.engine else { return };
        let editor = &mut self.symbol_editor;
        editor.expanded.clear();
        editor.failed.clear();
        let libraries = engine.libraries();
        for nickname in libraries.chooser_rows(LibraryKind::Symbol).map(|library| library.nickname.clone()) {
            match libraries.symbol_library(&nickname) {
                Ok(_) => editor.expanded.push(nickname),
                Err(error) => editor.failed.push((nickname, error.to_string())),
            }
        }
        self.symbol_rows();
    }

    pub fn toggle_symbol_library(&mut self, nickname: String) {
        let Some(engine) = &self.engine else { return };
        let editor = &mut self.symbol_editor;
        if let Some(i) = editor.expanded.iter().position(|n| *n == nickname) {
            editor.expanded.remove(i);
        } else {
            editor.failed.retain(|(failed, _)| *failed != nickname);
            match engine.libraries().symbol_library(&nickname) {
                Ok(_) => editor.expanded.push(nickname),
                Err(error) => editor.failed.push((nickname, error.to_string())),
            }
        }
        self.symbol_rows();
    }

    pub fn select_symbol_library(&mut self, nickname: &str) {
        if !self.symbol_editor.expanded.iter().any(|expanded| expanded == nickname) {
            self.toggle_symbol_library(nickname.to_owned());
        }
        let editor = &mut self.symbol_editor;
        if let Some(index) = editor.rows.iter().position(|row| matches!(row, TreeRow::Library { nickname: found, .. } if found == nickname)) {
            editor.cursor = index;
        }
    }

    pub fn open_library_symbol(&mut self, lib_id: String, reveal: bool) {
        self.open_library_symbol_at(lib_id, 1, 1, reveal);
    }

    pub fn open_library_symbol_at(&mut self, lib_id: String, unit: i32, body_style: i32, reveal: bool) {
        if !self.commit_symbol_field() {
            return;
        }
        self.symbol_editor.schematic_symbol = None;
        let loaded = match lib_id.split_once(':') {
            Some((nickname, name)) => self.symbol_view(nickname, name).map(|_| nickname.to_owned()),
            None => Err("Its link names no library.".to_owned()),
        };
        let editor = &mut self.symbol_editor;
        let nickname = match loaded {
            Ok(nickname) => nickname,
            Err(detail) => {
                editor.problem = Some((format!("{lib_id} did not open"), detail));
                editor.open = None;
                editor.drawn = false;
                editor.edited = false;
                return;
            }
        };
        editor.problem = None;
        editor.failed.retain(|(failed, _)| *failed != nickname);
        if !editor.expanded.contains(&nickname) {
            editor.expanded.push(nickname);
        }
        editor.open = Some(lib_id);
        editor.reveal = reveal;
        (editor.unit, editor.body_style) = (unit.max(1), body_style.max(1));
        std::sync::Arc::make_mut(&mut self.selected).clear();
        self.symbol_rows();
        self.symbol_cursor_to_open();
        self.rebuild_symbol(true);
        self.symbol_editor.synced_pins = None;
    }

    fn symbol_cursor_to_open(&mut self) {
        let editor = &mut self.symbol_editor;
        let open = editor.open.as_deref();
        editor.cursor = editor.rows.iter().position(|row| matches!(row, TreeRow::Part { nickname, name, .. } if open == Some(format!("{nickname}:{name}").as_str()))).unwrap_or(0);
    }

    pub(crate) fn symbol_view(&self, nickname: &str, name: &str) -> Result<LibSymbol, String> {
        let engine = self.engine.as_ref().ok_or_else(|| "No project is open.".to_owned())?;
        let library = engine.design().library_view(nickname).map_err(|error| format!("Library {nickname} did not load: {error}. Fix its path in Preferences > Manage Symbol Libraries."))?;
        library.symbol(name).map(|symbol| LibSymbol { parent_name: symbol.parent_name.clone(), ..library.flatten(symbol) }).ok_or_else(|| format!("Library {nickname} has no symbol {name}. Pick another symbol in the tree."))
    }

    pub fn save_open_symbol(&mut self) {
        if self.refused_view_only("Not saved") {
            return;
        }
        if !self.commit_symbol_field() {
            return;
        }
        if let Some(id) = self.symbol_editor.schematic_symbol {
            self.save_symbol_to_schematic(id);
            return;
        }
        let nickname = self.symbol_editor.open.as_deref().and_then(|lib_id| lib_id.split_once(':')).map(|(nickname, _)| nickname.to_owned());
        let doc = nickname.as_deref().and_then(|nickname| self.engine.as_ref()?.design().library(nickname));
        let (Some(doc), Some(engine)) = (doc, self.engine.as_mut()) else {
            self.say(Kind::Info, "Nothing to save", "The open symbol has no change.");
            return;
        };
        match engine.save_library(doc) {
            Ok(files) if files.is_empty() => self.say(Kind::Info, "Nothing to save", "The library equals its file."),
            Ok(files) => {
                let names: Vec<String> = files.iter().filter_map(|file| file.file_name()).map(|name| name.to_string_lossy().into_owned()).collect();
                self.say(Kind::Saved, "Saved", names.join(", "));
                self.autosave_saved(&files);
                self.refresh(crate::shell::BoardChange::None);
            }
            Err(error) => self.say(Kind::SaveFailed, "Not saved", error.to_string()),
        }
    }

    pub fn step_symbol(&mut self, step: isize) {
        let editor = &self.symbol_editor;
        let Some(open) = editor.open.as_deref() else { return };
        let Some(at) = editor.rows.iter().position(|row| matches!(row, TreeRow::Part { nickname, name, .. } if format!("{nickname}:{name}") == open)) else { return };
        let others: Vec<usize> = if step > 0 { (at + 1..editor.rows.len()).collect() } else { (0..at).rev().collect() };
        let next = others.into_iter().find(|index| matches!(editor.rows[*index], TreeRow::Part { .. }));
        if let Some(TreeRow::Part { nickname, name, .. }) = next.map(|index| editor.rows[index].clone()) {
            self.open_library_symbol(format!("{nickname}:{name}"), true);
        }
    }

    pub fn step_symbol_unit(&mut self, step: i32) {
        let editor = &self.symbol_editor;
        self.show_symbol_unit((editor.unit - 1 + step).rem_euclid(editor.units.max(1)) + 1);
    }

    fn symbol_row(&self) -> usize {
        hovered(self, List::Symbols).unwrap_or(self.symbol_editor.cursor)
    }

    pub fn step_symbol_cursor(&mut self, step: isize, tx: &mut Tx) {
        let count = self.symbol_editor.rows.len();
        if count == 0 {
            return;
        }
        let row = (self.symbol_row() as isize + step).clamp(0, count as isize - 1) as usize;
        self.ui.hover = None;
        self.symbol_editor.cursor = row;
        self.symbol_editor.keyed = true;
        tx.scroll_into_view_in(TREE, self.symbol_editor.rows[row].key("sym"));
    }

    pub fn activate_symbol_row(&mut self) {
        match self.symbol_editor.rows.get(self.symbol_row()).cloned() {
            Some(TreeRow::Library { nickname, .. }) => self.toggle_symbol_library(nickname),
            Some(TreeRow::Part { nickname, name, .. }) => self.open_library_symbol(format!("{nickname}:{name}"), false),
            None => {}
        }
    }

    pub fn symbol_filter_changed(&mut self) {
        self.symbol_rows();
        self.ui.hover = None;
        let editor = &mut self.symbol_editor;
        if editor.filter.text.trim().is_empty() {
            self.symbol_cursor_to_open();
        } else {
            editor.cursor = editor.rows.iter().position(|row| matches!(row, TreeRow::Part { .. })).unwrap_or(0);
        }
        self.symbol_editor.keyed = true;
    }

    pub fn clear_symbol_filter(&mut self) -> bool {
        if self.symbol_editor.filter.text.is_empty() {
            return false;
        }
        self.symbol_editor.filter = TextEdit::new("");
        self.symbol_filter_changed();
        true
    }

    pub fn reveal_symbol(&mut self, tx: &mut Tx) {
        let editor = &mut self.symbol_editor;
        if std::mem::take(&mut editor.focus) {
            tx.focus_when_shown(FILTER, false);
        }
        if std::mem::take(&mut editor.reveal)
            && let Some(lib_id) = &editor.open
        {
            tx.scroll_center_in(TREE, format!("sym:{lib_id}"));
        }
        let Some(edit) = editor.edit.as_mut() else { return };
        let key = field_key(&edit.name);
        if tx.focused() == Some(key.as_str()) {
            edit.armed = true;
        } else if edit.armed && !self.commit_symbol_field() {
            tx.focus_when_shown(key, false);
        }
    }

    pub fn begin_symbol_field_edit(&mut self, name: &str, tx: &mut Tx) {
        if self.symbol_editor.edit.as_ref().is_some_and(|edit| edit.name == name) || !self.commit_symbol_field() {
            return;
        }
        let Some(row) = self.symbol_editor.fields.iter().find(|row| row.name == name) else { return };
        self.symbol_editor.field_text = TextEdit::new(row.text.clone());
        self.symbol_editor.edit = Some(FieldEdit { name: name.to_owned(), error: None, armed: false, item: None });
        self.symbol_editor.pins_shown = false;
        if !matches!(self.shown_selection().as_slice(), [id] if *id == parts::field_id(name)) {
            self.set_selection(HashSet::new());
        }
        tx.focus_when_shown(field_key(name), true);
    }

    pub fn step_symbol_field(&mut self, by: isize, tx: &mut Tx) {
        if self.step_symbol_item(by, tx) {
            return;
        }
        let names: Vec<String> = self.symbol_editor.fields.iter().map(|row| row.name.clone()).collect();
        let current = self.symbol_editor.edit.as_ref().and_then(|edit| names.iter().position(|name| *name == edit.name));
        if !self.commit_symbol_field() {
            return;
        }
        let next = match current {
            Some(i) => i as isize + by,
            None if by > 0 => 0,
            None => names.len() as isize - 1,
        };
        match usize::try_from(next).ok().and_then(|i| names.get(i)) {
            Some(name) => self.begin_symbol_field_edit(name, tx),
            None => {
                self.symbol_editor.edit = None;
                tx.focus_when_shown(FILTER, false);
            }
        }
    }

    pub fn cancel_symbol_field(&mut self, tx: &mut Tx) {
        tx.focus_when_shown(self.symbol_edit_focus(), false);
        self.symbol_editor.edit = None;
    }

    pub fn commit_symbol_field(&mut self) -> bool {
        let Some(edit) = self.symbol_editor.edit.as_ref() else { return true };
        let (name, item, text) = (edit.name.clone(), edit.item.clone(), self.symbol_editor.field_text.text.clone());
        if item.is_none() && self.symbol_editor.fields.iter().any(|row| row.name == name && row.text == text) {
            self.symbol_editor.edit = None;
            return true;
        }
        let Some((library, symbol)) = self.symbol_editor.open.as_deref().and_then(|lib_id| lib_id.split_once(':')).map(|(a, b)| (a.to_owned(), b.to_owned())) else {
            self.symbol_editor.edit = None;
            return true;
        };
        let written = match &item {
            Some(item) => self.write_symbol_item(item, &text),
            None => self.apply_symbol_call("lib_field.set", json!({ "library": library, "symbol": symbol, "field": name, "text": text })),
        };
        match written {
            Ok(()) => {
                self.symbol_editor.edit = None;
                true
            }
            Err(message) => {
                if let Some(edit) = self.symbol_editor.edit.as_mut() {
                    edit.error = Some(message);
                    edit.armed = false;
                }
                self.show_refused_symbol_text(&name, item.as_ref());
                false
            }
        }
    }

    pub(crate) fn apply_symbol_call(&mut self, command: &str, args: serde_json::Value) -> Result<(), String> {
        self.apply_symbol_batch(vec![Call { command: command.to_owned(), args }])
    }

    pub fn symbol_library_target(&self) -> Option<(String, Option<String>)> {
        let editor = &self.symbol_editor;
        if let Some((library, symbol)) = editor.open.as_deref().and_then(|lib_id| lib_id.split_once(':')) {
            return Some((library.to_owned(), Some(symbol.to_owned())));
        }
        match editor.rows.get(editor.cursor)? {
            TreeRow::Library { nickname, .. } => Some((nickname.clone(), None)),
            TreeRow::Part { nickname, name } => Some((nickname.clone(), Some(name.clone()))),
        }
    }

    pub fn symbol_target_pinned(&self) -> bool {
        self.symbol_library_target().is_some_and(|(library, _)| self.symbol_editor.pinned.contains(&library))
    }

    pub fn library_target(&self) -> Option<String> {
        if self.ui.view == View::Footprint { self.footprint_library_target() } else { self.symbol_library_target().map(|(library, _)| library) }
    }

    pub fn library_target_pinned(&self) -> bool {
        if self.ui.view == View::Footprint {
            self.footprint_library_target().is_some_and(|library| self.library_pinned(LibraryKind::Footprint, &library))
        } else {
            self.symbol_target_pinned()
        }
    }

    pub fn symbol_pin_library(&mut self, pinned: bool) {
        let Some((library, _)) = self.symbol_library_target() else { return };
        self.set_library_pinned(LibraryKind::Symbol, &library, pinned);
    }

    pub fn set_library_pinned(&mut self, kind: LibraryKind, nickname: &str, pinned: bool) {
        let kind_name = if kind == LibraryKind::Symbol { "symbol" } else { "footprint" };
        if let Err(message) = self.apply_symbol_call("library.set_pinned", json!({ "kind": kind_name, "nickname": nickname, "pinned": pinned })) {
            self.say(Kind::Refusal { near: None }, "Pin library", message);
            return;
        }
        if kind == LibraryKind::Symbol {
            self.symbol_rows();
        } else {
            self.footprint_rows();
        }
    }

    pub fn library_pinned(&self, kind: LibraryKind, nickname: &str) -> bool {
        match kind {
            LibraryKind::Symbol => self.symbol_editor.pinned.iter().any(|pinned| pinned == nickname),
            LibraryKind::Footprint => self.footprint_editor.pinned.iter().any(|pinned| pinned == nickname),
        }
    }

    pub fn apply_symbol_batch(&mut self, calls: Vec<Call>) -> Result<(), String> {
        let engine = self.engine.as_mut().ok_or_else(|| "No project is open.".to_owned())?;
        match engine.apply_batch(&calls) {
            Ok(applied) => {
                if !applied.diff.is_empty() {
                    self.say(Kind::HiddenEdit { undo: true }, applied.description, "The library holds the change. Save writes it.");
                }
                self.refresh(crate::shell::BoardChange::None);
                Ok(())
            }
            Err(error) => Err(match error.error {
                kelvin_engine::core::CommandError::Argument { reason, .. } => reason.into_owned(),
                other => other.to_string(),
            }),
        }
    }

    pub fn library_file_chosen(&mut self, create: bool, path: std::path::PathBuf, tx: &mut Tx) {
        if create {
            let global = self.engine.as_ref().is_some_and(|engine| engine.design().library_manager.global_table_file(LibraryKind::Symbol).is_some());
            if global {
                super::confirm::select_single_option(self, "New Symbol Library", "Which library table gets the library?", &["Project table", "Global table"], move |s, choice| {
                    if let Some(choice) = choice {
                        s.new_symbol_library_in(&path, if choice == 0 { "project" } else { "global" });
                    }
                });
            } else {
                self.new_symbol_library_in(&path, "project");
            }
        } else {
            self.open_symbol_form("symbol_library.add", tx);
            if let Some(form) = self.palette.form.as_mut() {
                form.fill("path", &path.to_string_lossy());
            }
        }
    }

    pub fn new_symbol_library_in(&mut self, path: &std::path::Path, table: &str) {
        let path = if path.extension().is_none() { path.with_extension("kicad_sym") } else { path.to_path_buf() };
        self.engine_call(Call { command: "symbol_library.create".into(), args: json!({ "path": path.to_string_lossy(), "table": table }) });
    }

    pub fn choose_library_file(&mut self, create: bool, tx: &mut Tx) {
        let directory = self.engine.as_ref().map(|engine| engine.design().dir.clone());
        let title = if create { "New Symbol Library" } else { "Add Symbol Library" };
        let options = rune::FileDialogOptions { title: title.into(), directory, ..Default::default() }.filter("KiCad symbol libraries", &["kicad_sym"]);
        let answer = move |s: &mut State, result: rune::FileDialogResult, tx: &mut Tx| match result {
            Ok(Some(path)) => s.library_file_chosen(create, path, tx),
            Ok(None) => {}
            Err(error) => s.say(Kind::Refusal { near: None }, "No file dialog", error.to_string()),
        };
        if create {
            tx.save_file(options, answer);
        } else {
            tx.open_file(options, answer);
        }
    }

    pub fn open_symbol_form(&mut self, command: &str, tx: &mut Tx) {
        super::palette::open_form(self, command);
        self.ui.palette_open = true;
        if let Some(key) = self.palette.form.as_ref().and_then(super::palette::form::Form::first_focus) {
            tx.focus_when_shown(key, false);
        }
    }

    pub fn rebuild_symbol(&mut self, fit: bool) {
        let open = self.symbol_editor.open.clone();
        let symbol = open.as_deref().and_then(|lib_id| lib_id.split_once(':')).and_then(|(nickname, name)| self.symbol_view(nickname, name).ok());
        let Some(symbol) = symbol else {
            let editor = &mut self.symbol_editor;
            if let Some(lib_id) = editor.open.take() {
                editor.problem = Some((format!("{lib_id} is gone"), "The library has no such symbol now. Pick another symbol in the tree.".to_owned()));
            }
            editor.drawn = false;
            editor.edited = false;
            return;
        };
        let nickname = open.as_deref().and_then(|lib_id| lib_id.split_once(':')).map_or("", |(nickname, _)| nickname);
        let edited = self.engine.as_ref().and_then(|engine| Some(engine.modified().contains(&engine.design().library(nickname)?))).unwrap_or(false);
        let editor = &mut self.symbol_editor;
        editor.edited = edited;
        editor.view = SymbolView::of(&symbol);
        editor.units = symbol.unit_count.max(1);
        editor.units_locked = symbol.units_locked;
        editor.body_styles = symbol.body_style_count().max(1);
        editor.unit = editor.unit.clamp(1, editor.units);
        editor.body_style = editor.body_style.clamp(1, editor.body_styles);
        editor.parent = symbol.parent_name.clone();
        editor.power = match symbol.power {
            PowerKind::Normal => None,
            PowerKind::Global => Some("Power symbol"),
            PowerKind::Local => Some("Local power symbol"),
        };
        editor.fields = symbol.ordered_fields().into_iter().map(|field| FieldRow { name: field.display_name().into_owned(), text: field.text.text.clone(), visible: field.text.visible }).collect();
        editor.keywords = symbol.keywords.clone();
        editor.filters = symbol.fp_filters.join(" ");
        let (unit, body_style) = (editor.unit, editor.body_style);
        let mut pins: Vec<&Pin> = symbol.items.iter().filter_map(|item| match item {
            LibItem::Pin(pin) if [0, unit].contains(&pin.unit) && [0, body_style].contains(&pin.body_style) => Some(pin),
            _ => None,
        }).collect();
        pins.sort_by(|a, b| str_num_cmp_ignore_case(&a.number, &b.number));
        editor.pin_rows = pins.into_iter().map(|pin| PinRow { id: pin.uuid, number: pin.number.clone(), name: if pin.name == "~" { String::new() } else { pin.name.clone() }, kind: pin_type_text(pin.kind).to_owned() }).collect();
        editor.number_width = (editor.pin_rows.iter().map(|row| row.number.chars().count()).max().unwrap_or(0) as f32 * 7.5 + 4.0).clamp(28.0, 80.0);
        editor.next_pin = symbol.items.iter().filter_map(|item| match item {
            LibItem::Pin(pin) => pin.number.parse::<u32>().ok(),
            _ => None,
        }).max().map_or(1, |largest| largest + 1).to_string();
        let (palette, user_theme) = self.symbol_palette();
        let symbol_prefs = &self.ui.symbol_editor;
        let overriding = self.override_item_colors();
        let colors = sheet_colors(palette, &self.theme.c, user_theme.as_deref());
        let appearance = &self.ui.eeschema;
        let electrical_types = !self.symbol_editor.hide_electrical_types;
        let shown = symbol_editor_scene(&symbol, unit, body_style, |render| {
            render.apply_appearance(appearance);
            render.show_hidden_pins = symbol_prefs.show_hidden_lib_pins;
            render.show_hidden_fields = symbol_prefs.show_hidden_lib_fields;
            render.show_pin_alt_icons = symbol_prefs.show_pin_alt_icons;
            render.show_pins_electrical_type = electrical_types;
            render.layer_colors = colors.into_iter().collect();
            render.override_item_colors = overriding;
        });
        let editor = &mut self.symbol_editor;
        editor.parts = shown.as_ref().map(|shown| parts::parts(&symbol, &shown.parts)).unwrap_or_default();
        editor.owner = editor.parts.iter().enumerate().flat_map(|(k, part)| part.handles.iter().map(move |&h| (h, k))).collect();
        editor.backgrounds = shown.as_ref().map(|shown| shown.backgrounds.clone()).unwrap_or_default();
        editor.drawn = shown.is_some();
        editor.extent = shown.as_ref().map(|shown| zoom_fit_box(shown.min, shown.max));
        let insets = self.panel_insets(View::Symbol);
        let canvas = &mut self.canvases[SYMBOL];
        let Some(shown) = shown else {
            canvas.scene = kelvin_render::Scene::new([0.0; 3]);
            return;
        };
        canvas.scene = shown.scene;
        if fit {
            let (min, max) = zoom_fit_box(shown.min, shown.max);
            canvas.fit(min, max, insets);
        }
        if self.ui.view == View::Symbol {
            let known: HashSet<Kiid> = self.symbol_editor.parts.iter().map(|part| part.id).collect();
            std::sync::Arc::make_mut(&mut self.selected).retain(|id| known.contains(id));
        }
        self.emphasize();
    }
}

fn field_key(name: &str) -> String {
    format!("sym-field-input:{name}")
}

fn zoom_fit_box(min: V2, max: V2) -> (V2, V2) {
    const MARGIN_SCALE_FACTOR: f64 = 1.12;
    let grow = |lo: i32, hi: i32| {
        let (centre, half) = ((f64::from(lo) + f64::from(hi)) / 2.0, f64::from(hi - lo) / 2.0 * MARGIN_SCALE_FACTOR);
        ((centre - half) as i32, (centre + half) as i32)
    };
    let (x0, x1) = grow(min.x, max.x);
    let (y0, y1) = grow(min.y, max.y);
    (V2::new(x0, y0), V2::new(x1, y1))
}

pub fn stage(s: &State) -> El {
    let editor = &s.symbol_editor;
    let stage = el().key("sym-stage").w_full().h_full();
    if editor.open.is_some() {
        if editor.drawn {
            return stage.child(slot(s, SYMBOL));
        }
        let detail = "This unit and body style have no draw items. Step to another unit or body style at the right.".to_owned();
        return stage.center().child(notice(s, "sym-notice", format!("{} draws nothing", editor.open.as_deref().unwrap_or_default()), detail, false));
    }
    let (title, detail) = editor.problem.clone().unwrap_or_else(|| ("No symbol is open".to_owned(), "Type to filter the tree. Press Down, then Enter, to open a symbol.".to_owned()));
    let open = Button::new("Open a symbol\u{2026}")
        .variant(ButtonVariant::Submit)
        .on_press_tx(|_: &mut State, tx: &mut Tx| tx.focus_when_shown(FILTER, false))
        .build(&s.theme.kit)
        .key("sym-open-symbol");
    stage.center().child(col().items_center().gap(12.0).child(notice(s, "sym-notice", title, detail, false)).child(open))
}

pub fn scene(s: &mut State, name: &str) {
    s.show_symbol_editor();
    match name {
        "open" => s.open_library_symbol("Device:R".into(), true),
        "units" => s.open_library_symbol("Amplifier_Operational:LM358".into(), true),
        "hidden-shown" => s.open_library_symbol("74xx:74LS280".into(), true),
        "hidden-pins" => {
            s.open_library_symbol("74xx:74LS280".into(), true);
            s.run(crate::shell::keymap::Action::SymbolShowHiddenPins);
            s.run(crate::shell::keymap::Action::SymbolShowHiddenFields);
        }
        "filter" => {
            s.symbol_editor.filter = TextEdit::new("lm358");
            s.symbol_filter_changed();
        }
        "no-match" => {
            s.symbol_editor.filter = TextEdit::new("qwzx");
            s.symbol_filter_changed();
        }
        "field" => {
            s.open_library_symbol("Device:R".into(), true);
            s.symbol_editor.field_text = TextEdit::new("R");
            s.symbol_editor.edit = Some(FieldEdit { name: "Reference".into(), error: None, armed: false, item: None });
        }
        "field-error" => {
            s.open_library_symbol("Device:R".into(), true);
            s.symbol_editor.field_text = TextEdit::new("123");
            s.symbol_editor.edit = Some(FieldEdit { name: "Reference".into(), error: None, armed: true, item: None });
            s.commit_symbol_field();
        }
        "missing" => s.open_library_symbol("Device:Nothing_Here".into(), true),
        "broken" => s.toggle_symbol_library("0_Missing".into()),
        "edited" => {
            s.open_library_symbol("Device:R".into(), true);
            let call = kelvin_engine::core::Call { command: "lib_symbol.set_properties".into(), args: serde_json::json!({ "library": "Device", "symbol": "R", "keywords": "resistor edited" }) };
            if let Some(engine) = s.engine.as_mut() {
                let _ = engine.apply_batch(&[call]);
            }
            s.refresh(crate::shell::BoardChange::None);
        }
        "selected" | "selected-field" | "selected-all" | "tool-pin" | "tool-rectangle" | "tool-circle" | "tool-arc" | "tool-lines" | "tool-polygon" | "tool-textbox" | "tool-anchor" => {
            s.open_library_symbol("Device:R".into(), true);
            stage_tool(s, name);
        }
        "de-morgan" => {
            s.open_library_symbol_at("74xx:74LS00".into(), 1, 2, true);
        }
        "derived" => {
            s.open_library_symbol("74xx:7400".into(), true);
            s.run(super::keymap::Action::PlacePin);
        }
        "export-view" => {
            s.open_library_symbol("Amplifier_Operational:LM358".into(), true);
            s.export_symbol_view_to(&std::env::temp_dir().join("kelvin-export-view.png"));
        }
        "many-pins" => s.open_library_symbol("FPGA_Xilinx_Virtex7:XC7VX1140T-FLG1930".into(), true),
        _ => {}
    }
}

fn stage_tool(s: &mut State, name: &str) {
    let part = |s: &State, label: &str| s.symbol_editor.parts.iter().find(|p| p.label.starts_with(label)).map(|p| p.id);
    match name {
        "selected" => {
            if let Some(id) = part(s, "Pin 1") {
                s.select_symbol_part(id);
            }
        }
        "selected-field" => {
            if let Some(id) = part(s, "Field Reference") {
                s.select_symbol_part(id);
            }
        }
        "selected-all" => {
            let ids = s.symbol_editor.parts.iter().map(|p| p.id).collect();
            s.set_selection(ids);
        }
        "tool-pin" => tools::symbol_draw_scene(s, DrawKind::Pin, &[], (-30480, 0)),
        "tool-rectangle" => tools::symbol_draw_scene(s, DrawKind::Rectangle, &[(15240, -12700)], (35560, 12700)),
        "tool-circle" => tools::symbol_draw_scene(s, DrawKind::Circle, &[(25400, 0)], (38100, 0)),
        "tool-polygon" => tools::symbol_draw_scene(s, DrawKind::Polygon, &[(20320, -12700), (30480, -5080), (20320, 5080)], (30480, 15240)),
        "tool-textbox" => tools::symbol_draw_scene(s, DrawKind::TextBox, &[(15240, -12700)], (35560, 12700)),
        "tool-anchor" => tools::symbol_draw_scene(s, DrawKind::Anchor, &[], (-5080, 7620)),
        "tool-arc" => tools::symbol_draw_scene(s, DrawKind::Arc, &[(20320, -12700), (30480, 0)], (20320, 12700)),
        _ => tools::symbol_draw_scene(s, DrawKind::Polyline, &[(20320, -12700), (30480, -5080), (20320, 5080)], (30480, 15240)),
    }
}
