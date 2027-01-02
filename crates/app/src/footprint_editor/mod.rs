// Port of KiCad 10.0.8 pcbnew/footprint_edit_frame.cpp (the footprint editor: the library tree beside a canvas that
// shows the footprint on its own board) and common/lib_tree_model_adapter.cpp (UpdateSearchString: the rows of the
// tree under its filter).

use crate::shell::feedback::Kind;
use crate::shell::model::{LayerId, LayerRow};

pub mod scenes;

use kelvin_engine::core::{Call, DocId};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::library::LibraryKind;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::footprint_editor::holder_board;
use kelvin_render::pcb::{ViewOptions, Visibility};
use rune::{FileDialogOptions, El, Key, TextEdit, Tx, edit_access, el};
use serde_json::json;

use super::chrome::{hovered, icon_button};
use super::icons;
use super::keymap::Action;
use super::palette::menubar;
use super::pcb::{Pcb, visible_layers};
use super::stage::notice;
use super::{FOOTPRINT, List, State, View};
use crate::library_tree::{self, Marks, Parts, Tree, TreeRow};
use crate::theme::LayerPalette;
use crate::theme::space;

mod card;
pub mod layers;
mod libraries;
pub mod properties;
mod view3d;

const TREE: &str = "fp-tree";

#[derive(Default)]
pub struct FootprintEditor {
    pub filter: TextEdit,
    pub focus: bool,
    pub pinned: Vec<String>,
    pub expanded: Vec<String>,
    pub rows: Vec<TreeRow>,
    pub cursor: usize,
    pub keyed: bool,
    pub open: Option<String>,
    pub reveal: bool,
    pub board: Option<Board>,
    pub pcb: Option<Pcb>,
    pub export_requested: bool,
    pub view_png_requested: bool,
    pub open_footprint: Option<Kiid>,
    pub grid_origin: kelvin_engine::geom::V2,
    pub arc_edit_mode: i32,
    pub show_3d: bool,
    pub layers: Vec<LayerRow>,
    pub active_layer: LayerId,
    pub layers_shown: bool,
    pub preset_restored: bool,
    pub appearance: crate::shell::layers_panel::Appearance,
    pub draft: Option<properties::Draft>,
    pub sections: [bool; 5],
}

impl State {
    pub fn push_pad_settings(&mut self) {
        let title = "Push Pad Properties";
        if self.ui.view != View::Footprint {
            self.say(Kind::Refusal { near: None }, title, "Push Pad Properties works in the footprint editor.");
        } else if self.shown_selection().len() != 1 {
            self.say(Kind::Refusal { near: None }, title, "Select a single pad first.");
        } else {
            crate::dialogs::open(self, &crate::dialogs::pcb::PUSH_PAD);
        }
    }

    pub fn footprint_properties(&mut self) {
        if self.ui.view != View::Footprint || self.footprint_editor.open.is_none() {
            self.say(Kind::Refusal { near: None }, "Footprint Properties", "Open a footprint in the footprint editor first.");
        } else {
            crate::dialogs::open(self, &crate::dialogs::pcb::FOOTPRINT_PROPERTIES);
        }
    }

    pub fn footprint_checker(&mut self) {
        if self.ui.view != View::Footprint || self.footprint_editor.open.is_none() {
            self.say(Kind::Refusal { near: None }, "Footprint Checker", "Open a footprint in the footprint editor first.");
        } else {
            crate::dialogs::open(self, &crate::dialogs::pcb::FOOTPRINT_CHECKER);
            if self.palette.form.is_some() {
                crate::shell::palette::form::apply(self);
            }
        }
    }

    pub fn show_footprint_editor(&mut self) {
        if self.ui.view == View::Footprint {
            self.set_view(View::Board);
            return;
        }
        std::sync::Arc::make_mut(&mut self.selected).clear();
        self.set_view(View::Footprint);
        self.footprint_rows();
    }

    pub fn edit_library_footprint(&mut self) {
        if self.ui.view != View::Board {
            return;
        }
        let Some(lib_id) = self.selected_footprint().map(|fp| fp.fpid.format()) else { return };
        self.show_footprint_editor();
        self.open_library_footprint(lib_id, true);
    }

    pub fn selected_footprint(&self) -> Option<&Footprint> {
        let (_, board) = self.engine.as_ref()?.design().board.as_ref()?;
        board.footprints.iter().find(|fp| self.selected.contains(&fp.uuid)).map(|fp| &**fp)
    }

    pub fn footprint_rows(&mut self) {
        let Some(engine) = &self.engine else { return };
        let libraries = engine.libraries();
        let fe = &mut self.footprint_editor;
        fe.pinned = engine.project.as_ref().map(|project| project.file.pinned_footprint_libs()).unwrap_or_default();
        fe.rows = library_tree::rows(libraries, LibraryKind::Footprint, &fe.filter.text, &fe.expanded, &fe.pinned);
    }

    pub(crate) fn footprint_library_file(&self, nickname: &str, footprint: Option<&str>) -> Option<std::path::PathBuf> {
        let library = self.engine.as_ref()?.libraries().chooser_rows(LibraryKind::Footprint).find(|library| library.nickname == nickname)?.path.clone();
        Some(footprint.map_or(library.clone(), |name| library.join(format!("{name}.kicad_mod"))))
    }

    pub fn expand_all_footprint_libraries(&mut self, expand: bool) {
        if expand {
            crate::shell::library_load::start(self, crate::shell::library_load::Then::FootprintEditor);
            return;
        }
        self.footprint_editor.expanded.clear();
        self.footprint_rows();
    }

    pub(crate) fn expanded_all_footprint_libraries(&mut self) {
        let Some(engine) = &self.engine else { return };
        let libraries = engine.libraries();
        self.footprint_editor.expanded = libraries.chooser_rows(LibraryKind::Footprint).map(|library| library.nickname.clone()).filter(|nickname| libraries.footprint_library(nickname).is_ok()).collect();
        self.footprint_rows();
    }

    pub fn toggle_footprint_library(&mut self, nickname: String) {
        let Some(engine) = &self.engine else { return };
        let fe = &mut self.footprint_editor;
        if let Some(i) = fe.expanded.iter().position(|n| *n == nickname) {
            fe.expanded.remove(i);
        } else if let Err(error) = engine.libraries().footprint_library(&nickname) {
            self.say(Kind::Refusal { near: None }, format!("{nickname} did not load"), error.to_string());
            return;
        } else {
            fe.expanded.push(nickname);
        }
        self.footprint_rows();
    }

    fn footprint_row(&self) -> usize {
        hovered(self, List::Footprints).unwrap_or(self.footprint_editor.cursor)
    }

    pub fn step_footprint_cursor(&mut self, step: isize, tx: &mut Tx) {
        let count = self.footprint_editor.rows.len();
        if count == 0 {
            return;
        }
        let row = (self.footprint_row() as isize + step).clamp(0, count as isize - 1) as usize;
        self.ui.hover = None;
        self.footprint_editor.cursor = row;
        self.footprint_editor.keyed = true;
        tx.scroll_into_view_in(TREE, self.footprint_editor.rows[row].key("fp"));
    }

    pub fn activate_footprint_row(&mut self) {
        match self.footprint_editor.rows.get(self.footprint_row()).cloned() {
            Some(TreeRow::Library { nickname, .. }) => self.toggle_footprint_library(nickname),
            Some(TreeRow::Part { nickname, name }) => self.open_library_footprint(format!("{nickname}:{name}"), false),
            None => {}
        }
    }

    pub fn footprint_filter_changed(&mut self) {
        self.footprint_rows();
        self.ui.hover = None;
        let fe = &mut self.footprint_editor;
        fe.keyed = !fe.filter.text.trim().is_empty();
        fe.cursor = if fe.keyed { fe.rows.iter().position(|row| matches!(row, TreeRow::Part { .. })).unwrap_or(0) } else { 0 };
    }

    pub fn clear_footprint_filter(&mut self) -> bool {
        if self.footprint_editor.filter.text.is_empty() {
            return false;
        }
        self.footprint_editor.filter = TextEdit::new("");
        self.footprint_filter_changed();
        true
    }

    pub(crate) fn footprint_document(&self, lib_id: &str) -> Option<DocId> {
        let design = self.engine.as_ref()?.design();
        design.documents().into_iter().find(|&doc| matches!(doc, DocId::Footprint(_)) && design.name(doc) == lib_id)
    }

    pub fn open_library_footprint(&mut self, lib_id: String, reveal: bool) {
        if !self.commit_footprint_text() {
            return;
        }
        if self.footprint_document(&lib_id).is_none() {
            let Some(engine) = self.engine.as_mut() else { return };
            if let Err(error) = engine.apply_without_undo(&[Call { command: "footprint.edit".into(), args: json!({ "footprint": lib_id }) }]) {
                self.say(Kind::Refusal { near: None }, format!("{lib_id} did not open"), self.command_error_words(&error.command, &error.error));
                return;
            }
            self.refresh(crate::shell::BoardChange::None);
        }
        let Some((nickname, _)) = lib_id.split_once(':') else { return };
        if self.ui.view == View::Schematic { self.show_footprint_editor(); }
        let fe = &mut self.footprint_editor;
        if !fe.expanded.iter().any(|n| n == nickname) {
            fe.expanded.push(nickname.to_owned());
        }
        fe.open = Some(lib_id);
        fe.reveal = reveal;
        std::sync::Arc::make_mut(&mut self.selected).clear();
        self.footprint_rows();
        self.rebuild_footprint(true);
    }

    pub fn iterate_footprint(&mut self, step: i32) {
        let title = self.action_name(if step < 0 { Action::PreviousFootprint } else { Action::NextFootprint });
        let open = self.footprint_editor.open.clone().filter(|_| self.ui.view == View::Footprint);
        let Some((nickname, name)) = open.as_deref().and_then(|lib_id| lib_id.split_once(':')) else {
            self.say(Kind::Refusal { near: None }, title, "Open a footprint of a library in the footprint editor first.");
            return;
        };
        let names: Vec<String> = self.engine.as_ref().and_then(|engine| engine.libraries().footprint_library(nickname).ok().map(|loaded| loaded.infos.iter().map(|info| info.name.clone()).collect())).unwrap_or_default();
        let Some(at) = names.iter().position(|listed| listed == name) else { return };
        let to = (at as i32 + step).clamp(0, names.len() as i32 - 1) as usize;
        if to == at {
            return;
        }
        let lib_id = format!("{nickname}:{}", names[to]);
        let scale = self.canvases[FOOTPRINT].points_per_nm;
        self.open_library_footprint(lib_id, true);
        if !self.ui.pcbnew.footprint_viewer_autozoom {
            let (center, _) = self.canvases[FOOTPRINT].destination();
            self.canvases[FOOTPRINT].jump_to((center, scale));
        }
    }

    pub fn toggle_footprint_autozoom(&mut self) {
        self.ui.pcbnew.footprint_viewer_autozoom ^= true;
        crate::dialogs::save_app_settings(kelvin_engine::settings::pcbnew_settings::new_pcbnew_settings, &self.ui.pcbnew);
    }

    pub fn save_open_footprint(&mut self) {
        if self.refused_view_only("Not saved") {
            return;
        }
        if !self.commit_footprint_text() {
            return;
        }
        let doc = self.footprint_editor.open.as_deref().and_then(|lib_id| self.footprint_document(lib_id));
        let (Some(doc), Some(engine)) = (doc, self.engine.as_mut()) else {
            self.say(Kind::Refusal { near: None }, "Nothing to save", "No footprint is open.");
            return;
        };
        if engine.design().library_footprint(doc).board_origin.is_some() {
            self.save_footprint_to_board(false);
            return;
        }
        match engine.save_footprint(doc) {
            Ok(files) if files.is_empty() => self.say(Kind::Info, "Nothing to save", "The footprint equals its library file."),
            Ok(files) => {
                let names: Vec<String> = files.iter().filter_map(|file| file.file_name()).map(|name| name.to_string_lossy().into_owned()).collect();
                self.say(Kind::Saved, "Saved", names.join(", "));
                self.autosave_saved(&files);
                self.refresh(crate::shell::BoardChange::None);
            }
            Err(error) => self.say(Kind::SaveFailed, "Not saved", error.to_string()),
        }
    }

    pub(crate) fn footprint_export_directory(&self) -> Option<std::path::PathBuf> {
        let last = &self.ui.footprint_editor.system_last_import_export_path;
        if !last.is_empty() {
            return Some(std::path::PathBuf::from(last));
        }
        let mru = &self.ui.footprint_editor.base.window.inner.mru_path;
        if !mru.is_empty() {
            return Some(std::path::PathBuf::from(mru));
        }
        self.engine.as_ref()?.project.as_ref().and_then(|project| project.path.parent().map(std::path::PathBuf::from))
    }

    pub(crate) fn remember_footprint_import_directory(&mut self, file: &std::path::Path) {
        if let Some(directory) = file.parent() {
            self.ui.footprint_editor.base.window.inner.mru_path = directory.to_string_lossy().into_owned();
            crate::dialogs::save_app_settings(kelvin_engine::settings::footprint_editor_settings::new_footprint_editor_settings, &self.ui.footprint_editor);
        }
    }

    pub(crate) fn remember_footprint_export_directory(&mut self, file: &std::path::Path) {
        if let Some(directory) = file.parent() {
            self.ui.footprint_editor.system_last_import_export_path = directory.to_string_lossy().into_owned();
            crate::dialogs::save_app_settings(kelvin_engine::settings::footprint_editor_settings::new_footprint_editor_settings, &self.ui.footprint_editor);
        }
    }

    pub fn take_footprint_view_png(&mut self, tx: &mut Tx) -> bool {
        if !std::mem::take(&mut self.footprint_editor.view_png_requested) {
            return false;
        }
        let Some(open) = self.footprint_editor.open.clone() else {
            self.say(Kind::Refusal { near: None }, "Export View as PNG", "No footprint is open.");
            return true;
        };
        let name = open.split_once(':').map_or(open.as_str(), |(_, name)| name).replace(['/', '\\'], "_");
        let directory = self.engine.as_ref().map(|engine| engine.design().dir.clone());
        let options = FileDialogOptions { title: "Export View as PNG".into(), directory, file_name: Some(format!("{name}.png")), ..Default::default() }.filter("PNG files", &["png"]);
        tx.save_file(options, move |s: &mut State, result, _| {
            if let Ok(Some(path)) = result {
                let path = if path.extension().is_none() { path.with_extension("png") } else { path };
                s.export_footprint_view_to(&path);
            }
        });
        true
    }

    pub fn export_footprint_view_to(&mut self, path: &std::path::Path) {
        let canvas = &self.canvases[FOOTPRINT];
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

    pub fn take_footprint_export(&mut self, tx: &mut Tx) -> bool {
        if !std::mem::take(&mut self.footprint_editor.export_requested) {
            return false;
        }
        let Some(document) = self.footprint_editor.open.clone() else {
            self.say(Kind::Refusal { near: None }, "Nothing to export", "No footprint is open.");
            return true;
        };
        let Some(engine) = self.engine.as_ref() else { return true };
        let file = match engine.query("footprint.export_file", &json!({ "document": document })) {
            Ok(file) => file,
            Err(error) => {
                self.say(Kind::Refusal { near: None }, "Not exported", error.to_string());
                return true;
            }
        };
        let text = file["text"].as_str().unwrap_or_default().to_owned();
        let directory = self.footprint_export_directory();
        let options = FileDialogOptions { title: "Export Footprint".into(), directory, file_name: file["file_name"].as_str().map(str::to_owned), ..Default::default() }.filter("KiCad footprint files", &["kicad_mod"]);
        tx.save_file(options, move |s: &mut State, result, _| {
            if let Ok(Some(path)) = result {
                let path = if path.extension().is_none_or(|extension| extension != "kicad_mod") { path.with_extension("kicad_mod") } else { path };
                s.remember_footprint_export_directory(&path);
                match kelvin_engine::atomic_file::write(&path, text.as_bytes()) {
                    Ok(()) => s.say(Kind::Info, "Export Footprint", format!("The footprint is saved as {}.", path.display())),
                    Err(error) => s.say(Kind::Refusal { near: None }, "Export Footprint", format!("Insufficient permissions to write file '{}': {error}", path.display())),
                }
            }
        });
        true
    }

    pub fn save_footprint_to_board(&mut self, add_new: bool) {
        let Some(document) = self.footprint_editor.open.clone() else {
            self.say(Kind::Refusal { near: None }, "Nothing to insert", "No footprint is open.");
            return;
        };
        let call = Call { command: "footprint.save_to_board".into(), args: json!({ "document": document, "add_new": add_new }) };
        if let Err(error) = self.engine_apply(call) {
            self.say(Kind::Refusal { near: None }, "Not done", error);
            return;
        }
        let id = self.last_output["footprint"].as_str().and_then(kelvin_engine::kiid::Kiid::parse);
        self.say(Kind::HiddenEdit { undo: true }, if add_new { "Insert Footprint" } else { "Update Footprint" }, if add_new { "The footprint is in the board." } else { "The footprint of the board is updated." });
        if let Some(id) = id.filter(|_| add_new) {
            self.set_view(View::Board);
            self.set_selection(std::iter::once(id).collect());
            self.start_move_at_origin();
        }
    }

    pub fn reveal_footprint(&mut self, tx: &mut Tx) {
        self.reveal_footprint_text(tx);
        let fe = &mut self.footprint_editor;
        if std::mem::take(&mut fe.focus) {
            tx.focus_when_shown("fp-filter", false);
        }
        if !fe.layers_shown
            && std::mem::take(&mut fe.reveal)
            && let Some(lib_id) = &fe.open
        {
            tx.scroll_center_in(TREE, format!("fp:{lib_id}"));
        }
    }

    fn footprint_theme_name(&self) -> String {
        match &self.preferences {
            Some(preferences) => preferences.footprint_theme_name(),
            None => self.ui.footprint_editor.base.params.appearance_color_theme.clone(),
        }
    }

    pub fn footprint_palette(&self) -> LayerPalette {
        if self.footprint_theme_name() == "_builtin_classic" { LayerPalette::KiCadClassic } else { self.ui.layer_colors }
    }

    pub fn footprint_theme_chosen(&self) -> Option<crate::shell::layers_panel::colors::Theme> {
        self.ui.footprint_theme.clone().filter(|_| self.footprint_theme_name() == crate::shell::layers_panel::colors::USER_FOOTPRINTS)
    }

    fn footprint_board_theme(&self) -> Option<std::sync::Arc<std::collections::HashMap<i32, kelvin_engine::settings::color4d::Color4d>>> {
        self.footprint_theme_chosen().or_else(|| self.board_theme().filter(|_| self.footprint_palette() == self.ui.layer_colors))
    }

    pub fn redraw_footprint(&mut self) {
        if self.footprint_editor.open.is_some() {
            self.rebuild_footprint(false);
        }
    }

    pub fn rebuild_footprint(&mut self, fit: bool) {
        self.withdraw_typed_place();
        let mut doc = self.footprint_editor.open.as_deref().and_then(|lib_id| self.footprint_document(lib_id));
        if doc.is_none()
            && let (Some(uuid), Some(engine)) = (self.footprint_editor.open_footprint, &self.engine)
        {
            let design = engine.design();
            doc = design.documents().into_iter().find(|&candidate| matches!(candidate, DocId::Footprint(_)) && design.footprint(candidate).uuid == uuid);
            if let Some(found) = doc {
                self.footprint_editor.open = Some(design.name(found));
            }
        }
        if let (Some(found), Some(engine)) = (doc, &self.engine) {
            self.footprint_editor.open_footprint = Some(engine.design().footprint(found).uuid);
        }
        let (Some(doc), Some(engine)) = (doc, &self.engine) else {
            let fe = &mut self.footprint_editor;
            (fe.open, fe.board, fe.pcb) = (None, None, None);
            fe.layers.clear();
            fe.appearance.layer_bits = None;
            return;
        };
        let design = engine.design();
        let original = design.library_footprint(doc).on_disk.as_ref().map(|(_, saved)| saved);
        let mut board = holder_board(design.footprint(doc), original, &design.footprint_editor.settings);
        board.design.grid_origin = self.footprint_editor.grid_origin;
        let rows = layers::rows(&board, &self.footprint_editor.layers, self.footprint_editor.appearance.layer_bits);
        let appearance = &self.footprint_editor.appearance;
        let visibility = Visibility { layers: visible_layers(&rows), hidden_elements: appearance.hidden.clone(), ..Visibility::all() };
        let active_layer = i32::from(self.footprint_editor.active_layer.0);
        let stepped_alphas = self.footprint_editor.pcb.as_ref().map(|pcb| pcb.stepped_alphas()).unwrap_or_default();
        let view = ViewOptions { visibility, active_layer, stepped_alphas, palette: self.footprint_palette().board(self.theme.c.appearance), theme: self.footprint_board_theme(), display: self.footprint_display_options(), hi_contrast_factor: 1.0 - self.ui.common.appearance_hicontrast_dimming_factor, opacity: appearance.opacities(), high_contrast: appearance.high_contrast, flipped: appearance.flipped, ..ViewOptions::default() };
        let canvas = &mut self.canvases[FOOTPRINT];
        let (pcb, scene) = Pcb::new(&std::sync::Arc::new(board.clone()), view, canvas.viewport());
        canvas.scene = scene;
        let fe = &mut self.footprint_editor;
        fe.board = Some(board);
        fe.pcb = Some(pcb);
        fe.layers = rows;
        self.read_footprint_alphas();
        if self.ui.view == View::Footprint && !std::mem::replace(&mut self.footprint_editor.preset_restored, true) {
            self.restore_footprint_preset();
        }
        if fit {
            self.fit(View::Footprint, false);
        }
    }
}

static FOOTPRINTS: Tree = Tree {
    kind: LibraryKind::Footprint,
    prefix: "fp",
    noun: "footprint",
    list: List::Footprints,
    manage: Action::ManageFootprintLibraries,
    rows: |s| &s.footprint_editor.rows,
    line: tree_row,
    toggle: State::toggle_footprint_library,
    open: |s, lib_id| s.open_library_footprint(lib_id, false),
    file: State::footprint_library_file,
    clear_filter: State::clear_footprint_filter,
};

fn tree_row(s: &State, at: usize) -> El {
    let fe = &s.footprint_editor;
    let marks = Marks { expanded: &fe.expanded, pinned: &fe.pinned, open: fe.open.as_deref() };
    library_tree::line(s, &FOOTPRINTS, at, marks, |_| false)
}

fn filter_field(s: &State) -> El {
    let c = &s.theme.c;
    let input = library_tree::filter_input(&s.footprint_editor.filter, "fp-filter", "Filter footprints", c)
        .on_edit(edit_access(|s: &mut State| &mut s.footprint_editor.filter))
        .on_input_change(|s: &mut State, _| s.footprint_filter_changed())
        .on_input_key(|s: &mut State, ev, tx| match ev.key {
            Key::Down | Key::Up => {
                s.step_footprint_cursor(if ev.key == Key::Down { 1 } else { -1 }, tx);
                true
            }
            Key::Enter => {
                tx.instant();
                s.activate_footprint_row();
                true
            }
            Key::Escape => s.clear_footprint_filter(),
            _ => false,
        });
    library_tree::filter_box(&FOOTPRINTS, input, c)
}

fn viewer_controls(s: &State) -> Vec<El> {
    let c = &s.theme.c;
    [(Action::PreviousFootprint, &icons::MOVE_UP, "fp-previous"), (Action::NextFootprint, &icons::MOVE_DOWN, "fp-next"), (Action::FootprintAutoZoom, &icons::ZOOM_FIT, "fp-autozoom")]
        .into_iter()
        .map(|(action, glyph, key)| {
            let name = s.keymap.binding(action).name.clone();
            let on = menubar::checked(s, action) == Some(true);
            icon_button(c, key.to_owned(), glyph, space::ICON_BUTTON, on).label(name.clone()).help(name).on_press(move |s: &mut State| s.run(action))
        })
        .collect()
}

pub fn panel(s: &State, room: f32) -> El {
    let fe = &s.footprint_editor;
    let parts = Parts {
        title: "Footprint libraries",
        controls: viewer_controls(s),
        filter_text: &fe.filter.text,
        filter: filter_field(s),
        notice: None,
        card: card::open_card(s),
        cursor: fe.keyed.then_some(fe.cursor),
        room: room - 2.0 * space::CONTROL - 16.0 - card::height(s),
    };
    library_tree::panel(s, &FOOTPRINTS, parts)
}

pub fn stage(s: &State) -> El {
    if s.footprint_editor.pcb.is_some() {
        return view3d::stage(s);
    }
    let notice = notice(s, "fp-notice", "No footprint is open".into(), "Pick a footprint in the library tree to edit it.".into(), false);
    el().key("fp-stage").w_full().h_full().center().child(notice)
}

pub fn scene(s: &mut State, name: &str) {
    s.show_footprint_editor();
    match name {
        "open" => s.open_library_footprint("Package_SO:SOIC-8_3.9x4.9mm_P1.27mm".into(), true),
        "edited" => {
            s.open_library_footprint("footprints:TO-92".into(), true);
            let pad = s.footprint_editor.board.as_ref().and_then(|board| board.footprints[0].pads.first()).map(|pad| pad.uuid.to_string());
            s.engine_call(Call { command: "footprint_item.move".into(), args: json!({ "ids": [pad], "dx": 1_000_000, "dy": 0 }) });
        }
        "pad-selected" => {
            s.open_library_footprint("Package_SO:SOIC-8_3.9x4.9mm_P1.27mm".into(), true);
            let pad = s.footprint_editor.board.as_ref().and_then(|board| board.footprints[0].pads.first()).map(|pad| pad.uuid);
            s.set_selection(pad.into_iter().collect());
        }
        "3d" => {
            s.open_library_footprint("Package_SO:SOIC-8_3.9x4.9mm_P1.27mm".into(), true);
            s.run(crate::shell::keymap::Action::View3d);
        }
        "draw" => {
            s.open_library_footprint("Package_SO:SOIC-8_3.9x4.9mm_P1.27mm".into(), true);
            crate::shell::tools::draw_scene(s, "rectangle", "commit");
            crate::shell::tools::draw_scene(s, "circle", "commit");
            crate::shell::tools::draw_scene(s, "line", "started");
        }
        "import" | "import-placed" => {
            s.open_library_footprint("Package_SO:SOIC-8_3.9x4.9mm_P1.27mm".into(), true);
            let file = std::env::temp_dir().join("kelvin-scene-mark.svg");
            if std::fs::write(&file, MARK_SVG).is_err() {
                eprintln!("kelvin: scene set-up footprint-import-graphics: cannot write the scene SVG");
                return;
            }
            let file = file.to_string_lossy().into_owned();
            s.run(crate::shell::keymap::Action::ImportGraphics);
            if let Some(form) = s.palette.form.as_mut() {
                form.fill("file", &file);
                form.choose("placement", "position");
                form.fill("x", "0");
                form.fill("y", "0");
            }
            crate::shell::palette::form::check(s);
            if name == "import-placed" {
                crate::shell::palette::form::apply(s);
                s.zoom_to_selection(false);
            }
        }
        "menu" | "menu-file" => {
            s.open_library_footprint("Package_SO:SOIC-8_3.9x4.9mm_P1.27mm".into(), true);
            s.ui.palette_open = true;
            s.ui.query = TextEdit::new(if name == "menu" { "/place" } else { "/export" });
        }
        "edit-library" => {
            s.ui.view = View::Board;
            let picked = s.engine.as_ref().and_then(|e| e.design().board.as_ref()).and_then(|(_, b)| b.footprints.iter().find(|f| f.reference() == "U1")).map(|f| f.uuid);
            if let Some(id) = picked {
                s.set_selection(std::iter::once(id).collect());
                s.edit_library_footprint();
            }
        }
        "filter" => {
            s.footprint_editor.filter = TextEdit::new("soic-8 3.9x4.9");
            s.footprint_rows();
        }
        "no-match" => {
            s.footprint_editor.filter = TextEdit::new("qwzx");
            s.footprint_rows();
        }
        _ => {}
    }
}

const MARK_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="3mm" height="2mm" viewBox="0 0 3 2">
  <rect x="0.1" y="0.1" width="2.8" height="1.8" fill="none" stroke="#000000" stroke-width="0.15"/>
  <circle cx="1.5" cy="1" r="0.5" fill="none" stroke="#000000" stroke-width="0.15"/>
</svg>
"##;
