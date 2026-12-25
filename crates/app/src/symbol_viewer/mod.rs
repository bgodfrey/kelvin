// Port of KiCad 10.0.8 eeschema/symbol_viewer_frame.cpp (ReCreateLibList, ReCreateSymbolList, ClickOnLibList, ClickOnSymbolList, SetSelectedSymbol,
// SelectNextSymbol, SelectPreviousSymbol, onSelectSymbolUnit, onSelectSymbolBodyStyle, updatePreviewSymbol, updateUnitChoice, updateBodyStyleChoice,
// DisplayLibInfos, OnCharHook) and eeschema/tools/symbol_editor_control.cpp (AddSymbolToSchematic) in Kelvin's look.

use crate::library_list::{self, LibraryEntry};
use crate::shell::feedback::Kind;

pub mod scenes;
pub mod view;

use kelvin_engine::geom::V2;
use kelvin_engine::library::LibraryKind;
use kelvin_engine::sch::connectivity::design::letter_sub_reference;
use kelvin_engine::sch::lib_symbol::{LibSymbol, str_num_cmp_ignore_case};
use kelvin_render::library::symbol_editor_scene;
use rune::TextEdit;
use rune_kit::Kit;

pub use view::view;

use crate::dialogs::save_app_settings;
use crate::shell::tools;
use crate::shell::{PREVIEW, State, View};
use crate::theme::schematic::sheet_colors;
use crate::theme::kit;
use kelvin_engine::settings::eeschema_settings::new_eeschema_settings;

pub const TITLE: &str = "Symbol Library Browser";
pub const PREVIEW_SIZE: (u32, u32) = (620, 330);

pub struct SymbolEntry {
    pub name: String,
    pub pins: usize,
    pub parent: String,
    pub description: String,
    pub keywords: String,
}

pub struct Viewer {
    pub library_filter: TextEdit,
    pub symbol_filter: TextEdit,
    pub libraries: Vec<LibraryEntry>,
    pub symbols: Vec<SymbolEntry>,
    pub library: String,
    pub library_path: String,
    pub symbol: String,
    pub unit: i32,
    pub body_style: i32,
    pub unit_labels: Vec<String>,
    pub body_style_labels: Vec<String>,
    pub unit_menu: bool,
    pub body_style_menu: bool,
    preview_bounds: Option<(V2, V2)>,
    pub reveal: bool,
    pub kit: Kit,
}

impl Viewer {
    pub fn library_index(&self) -> Option<usize> {
        self.libraries.iter().position(|entry| entry.name == self.library)
    }

    pub fn symbol_index(&self) -> Option<usize> {
        self.symbols.iter().position(|entry| entry.name == self.symbol)
    }

    pub fn lib_id(&self) -> Option<String> {
        (!self.library.is_empty() && !self.symbol.is_empty()).then(|| format!("{}:{}", self.library, self.symbol))
    }

    pub fn current(&self) -> Option<&SymbolEntry> {
        self.symbol_index().map(|index| &self.symbols[index])
    }
}

fn tool(s: &mut State) -> &mut Viewer {
    s.symbol_viewer.as_mut().expect("the symbol viewer is open")
}

fn unit_labels(symbol: &LibSymbol) -> Vec<String> {
    let count = symbol.unit_count.max(1);
    if count < 2 {
        return Vec::new();
    }
    (1..=count).map(|unit| symbol.unit_display_names.get(&unit).cloned().unwrap_or_else(|| format!("Unit {}", letter_sub_reference(unit, u32::from(b'A'))))).collect()
}

fn body_style_labels(symbol: &LibSymbol) -> Vec<String> {
    if symbol.body_style_count().max(1) < 2 {
        return Vec::new();
    }
    if symbol.demorgan {
        return vec!["Standard".to_owned(), "Alternate".to_owned()];
    }
    symbol.body_style_names.clone()
}

impl State {
    pub fn open_symbol_viewer(&mut self) {
        if self.engine.is_none() {
            return;
        }
        let kit = kit(&self.theme.c);
        self.symbol_viewer = Some(Box::new(Viewer {
            library_filter: TextEdit::new(""),
            symbol_filter: TextEdit::new(""),
            libraries: Vec::new(),
            symbols: Vec::new(),
            library: String::new(),
            library_path: String::new(),
            symbol: String::new(),
            unit: 1,
            body_style: 1,
            unit_labels: Vec::new(),
            body_style_labels: Vec::new(),
            unit_menu: false,
            body_style_menu: false,
            preview_bounds: None,
            reveal: true,
            kit,
        }));
        self.sv_recreate_libraries();
    }

    pub fn reveal_symbol_viewer(&mut self, tx: &mut rune::Tx) {
        let Some(viewer) = self.symbol_viewer.as_mut() else { return };
        if std::mem::take(&mut viewer.reveal) {
            tx.scroll_into_view(view::library_row_key(&viewer.library));
            if let Some(at) = viewer.symbol_index() {
                tx.scroll_into_view(view::symbol_row_key(at, &viewer.symbol));
            }
        }
        if let Some((min, max)) = viewer.preview_bounds {
            self.canvases[PREVIEW].fit(min, max, [0.0; 4]);
        }
    }

    pub fn sv_close(&mut self) {
        self.symbol_viewer = None;
    }

    pub fn sv_recreate_libraries(&mut self) {
        let session_pinned = self.ui.common.session_pinned_symbol_libs.clone();
        let Some(engine) = self.engine.as_ref() else { return };
        let mut pinned = engine.project.as_ref().map(|project| project.file.pinned_symbol_libs()).unwrap_or_default();
        pinned.extend(session_pinned);
        let nicknames = library_list::nicknames(engine, LibraryKind::Symbol);
        let libraries = library_list::matching(&nicknames, &pinned, &tool(self).library_filter.text);
        let viewer = tool(self);
        viewer.libraries = libraries;
        if viewer.library_index().is_some() {
            return;
        }
        viewer.symbol.clear();
        viewer.unit = 1;
        viewer.body_style = 1;
        match viewer.libraries.first().map(|entry| entry.name.clone()) {
            Some(first) => {
                viewer.library.clear();
                self.sv_click_library(&first);
            }
            None => {
                viewer.library.clear();
                viewer.library_path.clear();
                viewer.symbols.clear();
                self.sv_preview();
            }
        }
    }

    pub fn sv_click_library(&mut self, name: &str) {
        let path = self.engine.as_ref().and_then(|engine| engine.libraries().chooser_rows(LibraryKind::Symbol).find(|row| row.nickname == name).map(|row| row.path.display().to_string())).unwrap_or_default();
        let viewer = tool(self);
        if viewer.library == name {
            return;
        }
        viewer.library = name.to_owned();
        viewer.library_path = path;
        viewer.reveal = true;
        self.sv_recreate_symbols();
    }

    pub fn sv_recreate_symbols(&mut self) {
        let Some(engine) = self.engine.as_ref() else { return };
        let viewer = self.symbol_viewer.as_ref().expect("the symbol viewer is open");
        let library = viewer.library.clone();
        let filter = viewer.symbol_filter.text.clone();
        let loaded = (!library.is_empty()).then(|| engine.libraries().symbol_library(&library).ok()).flatten();
        let mut listed = Vec::new();
        if let Some(loaded) = loaded {
            let matchers = library_list::matchers(&filter);
            let mut order: Vec<usize> = (0..loaded.infos.len()).collect();
            order.sort_by(|&a, &b| str_num_cmp_ignore_case(&loaded.infos[a].name, &loaded.infos[b].name));
            for at in order {
                let (info, search_terms) = (&loaded.infos[at], &loaded.terms[at]);
                if library_list::found(&matchers, search_terms, info.pins) {
                    listed.push(SymbolEntry { name: info.name.clone(), pins: info.pins, parent: info.derived_from.clone().unwrap_or_default(), description: info.description.clone(), keywords: info.keywords.clone() });
                }
            }
        }
        let viewer = tool(self);
        viewer.symbols = listed;
        if viewer.library.is_empty() || viewer.symbol_index().is_none() {
            viewer.symbol.clear();
            viewer.unit = 1;
            viewer.body_style = 1;
        }
        self.sv_preview();
    }

    pub fn sv_click_symbol(&mut self, name: &str) {
        let viewer = tool(self);
        if viewer.symbols.iter().all(|entry| entry.name != name) || viewer.symbol == name {
            return;
        }
        viewer.symbol = name.to_owned();
        viewer.unit = 1;
        viewer.body_style = 1;
        viewer.reveal = true;
        self.sv_preview();
    }

    pub fn sv_step_library(&mut self, down: bool) {
        let viewer = tool(self);
        let Some(at) = viewer.library_index() else { return };
        let next = if down { at + 1 } else { at.wrapping_sub(1) };
        if let Some(name) = viewer.libraries.get(next).map(|entry| entry.name.clone()) {
            self.sv_click_library(&name);
        }
    }

    pub fn sv_step_symbol(&mut self, down: bool) {
        let viewer = tool(self);
        let Some(at) = viewer.symbol_index() else { return };
        let next = if down { at + 1 } else { at.wrapping_sub(1) };
        if let Some(name) = viewer.symbols.get(next).map(|entry| entry.name.clone()) {
            self.sv_click_symbol(&name);
        }
    }

    pub fn sv_choose_unit(&mut self, label: &str) {
        let viewer = tool(self);
        viewer.unit_menu = false;
        if let Some(at) = viewer.unit_labels.iter().position(|name| name == label) {
            viewer.unit = at as i32 + 1;
            self.sv_preview();
        }
    }

    pub fn sv_choose_body_style(&mut self, label: &str) {
        let viewer = tool(self);
        viewer.body_style_menu = false;
        if let Some(at) = viewer.body_style_labels.iter().position(|name| name == label) {
            viewer.body_style = at as i32 + 1;
            self.sv_preview();
        }
    }

    pub fn sv_toggle_electrical_types(&mut self) {
        let on = self.ui.eeschema.lib_view_show_pin_electrical_type;
        self.ui.eeschema.lib_view_show_pin_electrical_type = !on;
        save_app_settings(new_eeschema_settings, &self.ui.eeschema);
        self.sv_preview();
    }

    fn sv_preview(&mut self) {
        let viewer = self.symbol_viewer.as_ref().expect("the symbol viewer is open");
        let (lib_id, unit, body_style) = (viewer.lib_id(), viewer.unit, viewer.body_style);
        let loaded = lib_id.zip(self.engine.as_ref()).and_then(|(lib_id, engine)| engine.libraries().symbol(&lib_id).ok());
        let overriding = self.override_item_colors();
        let colors = sheet_colors(self.ui.layer_colors, &self.theme.c, self.ui.user_theme.as_deref());
        let appearance = &self.ui.eeschema;
        let electrical_types = appearance.lib_view_show_pin_electrical_type;
        let (units, bodies) = loaded.as_ref().map(|symbol| (unit_labels(symbol), body_style_labels(symbol))).unwrap_or_default();
        let shown = loaded.and_then(|symbol| {
            symbol_editor_scene(&symbol, unit, body_style, |render| {
                render.apply_appearance(appearance);
                render.show_pins_electrical_type = electrical_types;
                render.layer_colors = colors.into_iter().collect();
                render.override_item_colors = overriding;
            })
        });
        let preview_bounds = shown.as_ref().map(|p| (p.min, p.max));
        if let Some(shown) = shown {
            let canvas = &mut self.canvases[PREVIEW];
            canvas.scene = shown.scene;
            canvas.fit(shown.min, shown.max, [0.0; 4]);
        }
        let viewer = tool(self);
        viewer.preview_bounds = preview_bounds;
        viewer.unit_labels = units;
        viewer.body_style_labels = bodies;
    }

    pub fn sv_add_to_schematic(&mut self) {
        let Some(viewer) = self.symbol_viewer.as_ref() else { return };
        let Some(lib_id) = viewer.lib_id() else { return };
        let (unit, body_style) = (viewer.unit, viewer.body_style);
        if self.sheets.is_none() {
            self.say(Kind::Refusal { near: None }, TITLE, "No schematic currently open.");
            return;
        }
        self.symbol_viewer = None;
        self.set_view(View::Schematic);
        tools::start_symbol_place_shape(self, lib_id, unit, body_style);
    }
}

pub(crate) fn atoi(text: &str) -> i64 {
    let trimmed = text.trim_start();
    let (sign, digits) = match trimmed.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };
    sign * digits.chars().take_while(char::is_ascii_digit).collect::<String>().parse::<i64>().unwrap_or(0)
}
