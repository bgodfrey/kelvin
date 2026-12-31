// Port of KiCad 10.0.8 eeschema/dialogs/panel_sym_lib_table.cpp and pcbnew/dialogs/panel_fp_lib_table.cpp (the global and the project table in a grid; OK checks the nicknames and writes the tables) with common/lib_table_grid_tricks.cpp (VerifyTable).

pub mod options;
pub mod scenes;
mod view;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use kelvin_engine::library::migrate::{migrate_design_block_library, migrate_footprint_library, migrate_symbol_library};
use kelvin_engine::design_block::library::TABLE_FILE_NAME as DESIGN_BLOCK_TABLE_FILE_NAME;
use kelvin_engine::library::{LibraryKind, TABLE_ROW_TYPE};
use kelvin_engine::project::env_vars::Environment;
use kelvin_engine::project::env_vars::{stock_data_dir, versioned_env_var_name};
use kelvin_engine::project::library_table::{LibraryTable, LibraryTableRow, LibraryTableType};
use kelvin_engine::project::user_settings_dir;
use kelvin_engine::library::tables::add_common_settings;
use rune::TextEdit;
use rune_kit::Kit;

pub use view::view;

use crate::dialogs::session_only;
use crate::shell::State;
use crate::theme::kit;

pub const NICKNAME: usize = 0;
pub const URI: usize = 1;
pub const FORMAT: usize = 2;
pub const OPTIONS: usize = 3;
pub const DESCRIPTION: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableKind {
    Symbol,
    Footprint,
    DesignBlock,
}

impl From<LibraryKind> for TableKind {
    fn from(kind: LibraryKind) -> TableKind {
        match kind {
            LibraryKind::Symbol => TableKind::Symbol,
            LibraryKind::Footprint => TableKind::Footprint,
        }
    }
}

pub struct Entry {
    pub cells: [TextEdit; 5],
    pub enabled: bool,
    pub visible: bool,
}

pub struct Side {
    pub path: Option<PathBuf>,
    pub entries: Vec<Entry>,
    pub before: Vec<LibraryTableRow>,
}

pub enum Asking {
    Replace,
    Overwrite,
}

pub struct Migration {
    pub row: usize,
    pub asking: Asking,
    pub question: String,
}

pub struct LibraryTables {
    pub kind: TableKind,
    pub tab: usize,
    pub sides: Vec<Option<Side>>,
    pub nested: Vec<String>,
    pub selected: Option<usize>,
    pub filter: TextEdit,
    pub invalid: Option<(usize, usize)>,
    pub status: Option<String>,
    pub migration: Option<Migration>,
    pub options: Option<options::Options>,
    pub reveal: bool,
    pub substitutions: Vec<(String, String)>,
    pub kit: Kit,
}

impl LibraryTables {
    pub fn title(&self) -> &'static str {
        match self.kind {
            TableKind::Symbol => "Symbol Libraries",
            TableKind::Footprint => "Footprint Libraries",
            TableKind::DesignBlock => "Design Block Libraries",
        }
    }

    pub fn side(&self) -> Option<&Side> {
        self.sides[self.tab].as_ref()
    }

    pub fn shown(&self) -> Vec<usize> {
        let Some(side) = self.side() else { return Vec::new() };
        let needle = self.filter.text.trim().to_lowercase();
        let matches = |entry: &Entry| [NICKNAME, URI, DESCRIPTION].iter().any(|&column| entry.cells[column].text.to_lowercase().contains(&needle));
        (0..side.entries.len()).filter(|&row| needle.is_empty() || matches(&side.entries[row])).collect()
    }
}

fn file_name(kind: TableKind) -> &'static str {
    match kind {
        TableKind::Symbol => "sym-lib-table",
        TableKind::Footprint => "fp-lib-table",
        TableKind::DesignBlock => DESIGN_BLOCK_TABLE_FILE_NAME,
    }
}

fn table_type(kind: TableKind) -> LibraryTableType {
    match kind {
        TableKind::Symbol => LibraryTableType::Symbol,
        TableKind::Footprint => LibraryTableType::Footprint,
        TableKind::DesignBlock => LibraryTableType::DesignBlock,
    }
}

fn entry_of(row: &LibraryTableRow) -> Entry {
    Entry {
        cells: [TextEdit::new(&row.nickname), TextEdit::new(&row.uri), TextEdit::new(&row.library_type), TextEdit::new(&row.options), TextEdit::new(&row.description)],
        enabled: !row.disabled,
        visible: !row.hidden,
    }
}

fn row_of(entry: &Entry) -> LibraryTableRow {
    let cell = |index: usize| entry.cells[index].text.trim().to_owned();
    LibraryTableRow { nickname: cell(NICKNAME), library_type: cell(FORMAT), uri: cell(URI), options: cell(OPTIONS), description: cell(DESCRIPTION), disabled: !entry.enabled, hidden: !entry.visible }
}

fn stock_rows(kind: TableKind) -> Vec<LibraryTableRow> {
    let path = stock_data_dir().map(|stock| stock.join("template").join(file_name(kind)));
    path.and_then(|path| LibraryTable::read(&path, table_type(kind)).ok()).map(|table| table.rows).unwrap_or_default()
}

fn global_side(kind: TableKind) -> Side {
    let path = user_settings_dir().map(|dir| dir.join(file_name(kind)));
    let user = path.as_ref().filter(|path| !session_only() && path.is_file()).and_then(|path| LibraryTable::read(path, table_type(kind)).ok());
    let rows = user.map_or_else(|| stock_rows(kind), |table| table.rows);
    Side { path, entries: rows.iter().map(entry_of).collect(), before: rows }
}

fn project_side(s: &State, kind: TableKind) -> Option<Side> {
    let project = s.engine.as_ref()?.project.as_ref()?;
    let path = project.path.parent()?.join(file_name(kind));
    let rows = LibraryTable::read(&path, table_type(kind)).map(|table| table.rows).unwrap_or_default();
    Some(Side { path: Some(path), entries: rows.iter().map(entry_of).collect(), before: rows })
}

pub(crate) fn environment(s: &State) -> Environment {
    let mut environment = Environment::from_process();
    add_common_settings(&mut environment, user_settings_dir().as_deref().filter(|_| !session_only()));
    if let Some(dir) = s.engine.as_ref().and_then(|engine| engine.project.as_ref()).and_then(|project| project.path.parent()) {
        environment.set("KIPRJMOD", &dir.to_string_lossy());
    }
    environment
}

pub(crate) fn variables_of(text: &str, names: &mut BTreeSet<String>) {
    let mut rest = text;
    while let Some(open) = rest.find('$') {
        let tail = &rest[open + 1..];
        let (close, skip) = match tail.chars().next() {
            Some('{') => ('}', 1),
            Some('(') => (')', 1),
            _ => {
                rest = tail;
                continue;
            }
        };
        match tail[skip..].find(close) {
            Some(end) => {
                names.insert(tail[skip..skip + end].to_owned());
                rest = &tail[skip + end + 1..];
            }
            None => break,
        }
    }
}

pub(crate) fn variables_in_use(s: &State) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for kind in [TableKind::Symbol, TableKind::Footprint, TableKind::DesignBlock] {
        let rows = global_side(kind).before.into_iter().chain(project_side(s, kind).into_iter().flat_map(|side| side.before));
        for row in rows {
            variables_of(&row.uri, &mut names);
        }
    }
    names
}

fn substitutions(s: &State, tables: &LibraryTables) -> Vec<(String, String)> {
    let mut names = BTreeSet::from(["KIPRJMOD".to_owned(), versioned_env_var_name(match tables.kind {
        TableKind::Symbol => "SYMBOL_DIR",
        TableKind::Footprint => "FOOTPRINT_DIR",
        TableKind::DesignBlock => "DESIGN_BLOCK_DIR",
    })]);
    for side in tables.sides.iter().flatten() {
        for entry in &side.entries {
            variables_of(&entry.cells[URI].text, &mut names);
        }
    }
    let environment = environment(s);
    names.into_iter().map(|name| (format!("${{{name}}}"), environment.get(&name).unwrap_or_default().replace('\\', "/"))).collect()
}

fn panel(s: &mut State) -> &mut LibraryTables {
    s.library_tables.as_mut().expect("the library tables are open")
}

pub fn filter_of(s: &mut State) -> &mut TextEdit {
    &mut panel(s).filter
}

pub fn edit_of(s: &mut State, row: usize, column: usize) -> &mut TextEdit {
    let tables = panel(s);
    let tab = tables.tab;
    &mut tables.sides[tab].as_mut().expect("the tab has a table").entries[row].cells[column]
}

fn shortened(path: &str, substitutions: &[(String, String)]) -> String {
    let best = substitutions.iter().filter(|(_, value)| !value.is_empty()).filter_map(|(name, value)| {
        let value = value.replace('\\', "/");
        path.strip_prefix(value.trim_end_matches('/')).filter(|rest| rest.starts_with('/')).map(|rest| (value.len(), format!("{name}{rest}")))
    });
    best.max_by_key(|(length, _)| *length).map_or_else(|| path.to_owned(), |(_, short)| short)
}

fn illegal_character(nickname: &str) -> Option<char> {
    nickname.chars().find(|&c| c < ' ' || c == '\\' || c == ':')
}

impl State {
    pub fn open_library_tables(&mut self, kind: impl Into<TableKind>) {
        let kind = kind.into();
        let mut tables = LibraryTables {
            kind,
            tab: 0,
            sides: vec![Some(global_side(kind)), project_side(self, kind)],
            nested: Vec::new(),
            selected: None,
            filter: TextEdit::new(""),
            invalid: None,
            status: None,
            migration: None,
            options: None,
            reveal: false,
            substitutions: Vec::new(),
            kit: kit(&self.theme.c),
        };
        tables.substitutions = substitutions(self, &tables);
        self.library_tables = Some(Box::new(tables));
        self.ui.palette_open = false;
    }

    pub fn close_library_tables(&mut self) {
        self.library_tables = None;
    }

    pub fn library_tables_tab(&mut self, tab: usize) {
        let tables = panel(self);
        options::flush(tables);
        tables.tab = tab;
        tables.selected = None;
        tables.invalid = None;
        tables.status = None;
        tables.migration = None;
        tables.reveal = true;
    }

    pub fn reveal_library_row(&mut self, tx: &mut rune::Tx) {
        if self.library_tables.as_mut().is_some_and(|tables| std::mem::take(&mut tables.reveal))
            && let Some((row, cell)) = self.library_tables_selected_key()
        {
            tx.scroll_into_view(row);
            tx.focus_when_shown(cell, true);
        }
    }

    pub fn library_tables_select(&mut self, row: usize) {
        let tables = panel(self);
        let section_open = tables.options.is_some();
        if section_open {
            options::flush(tables);
        }
        tables.selected = Some(row);
        tables.invalid = None;
        if section_open {
            options::reload_selected(tables);
        }
    }

    pub fn library_tables_toggle(&mut self, row: usize, visible: bool) {
        let tables = panel(self);
        let tab = tables.tab;
        let Some(entry) = tables.sides[tab].as_mut().and_then(|side| side.entries.get_mut(row)) else { return };
        if visible {
            entry.visible = !entry.visible;
        } else {
            entry.enabled = !entry.enabled;
        }
        tables.selected = Some(row);
    }

    pub fn library_tables_error_key(&self) -> Option<(String, String)> {
        let (tab, row) = self.library_tables.as_ref()?.invalid?;
        Some((format!("library-row-{tab}-{row}"), format!("library-cell-{tab}-{row}-{NICKNAME}")))
    }

    pub fn library_tables_selected_key(&self) -> Option<(String, String)> {
        let tables = self.library_tables.as_ref()?;
        let row = tables.selected?;
        Some((format!("library-row-{}-{row}", tables.tab), format!("library-cell-{}-{row}-{NICKNAME}", tables.tab)))
    }

    pub fn library_tables_add(&mut self) {
        let tables = panel(self);
        tables.migration = None;
        let tab = tables.tab;
        let Some(side) = tables.sides[tab].as_mut() else { return };
        let blank = LibraryTableRow { library_type: "KiCad".to_owned(), ..LibraryTableRow::default() };
        side.entries.push(entry_of(&blank));
        tables.selected = Some(side.entries.len() - 1);
        tables.filter = TextEdit::new("");
        tables.reveal = true;
    }

    pub fn library_tables_add_existing(&mut self, path: &Path) {
        options::flush(panel(self));
        let tables = panel(self);
        let tab = tables.tab;
        let name = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        let legacy = path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("lib"));
        let uri = shortened(&path.to_string_lossy().replace('\\', "/"), &tables.substitutions);
        let Some(side) = tables.sides[tab].as_mut() else { return };
        if side.entries.iter().any(|entry| entry.cells[NICKNAME].text.trim() == name) {
            tables.status = Some(format!("A library with the nickname '{name}' is in the table already."));
            return;
        }
        let blank = LibraryTableRow { nickname: name, uri, library_type: if legacy { "Legacy" } else { "KiCad" }.to_owned(), ..LibraryTableRow::default() };
        side.entries.push(entry_of(&blank));
        tables.selected = Some(side.entries.len() - 1);
        tables.filter = TextEdit::new("");
        tables.invalid = None;
        tables.status = None;
    }

    pub fn library_tables_remove(&mut self) {
        options::flush(panel(self));
        let tables = panel(self);
        tables.migration = None;
        let tab = tables.tab;
        let (Some(row), Some(side)) = (tables.selected, tables.sides[tab].as_mut()) else { return };
        if row >= side.entries.len() {
            return;
        }
        side.entries.remove(row);
        tables.selected = (!side.entries.is_empty()).then(|| row.min(side.entries.len() - 1));
    }

    pub fn library_tables_move(&mut self, up: bool) {
        options::flush(panel(self));
        let tables = panel(self);
        tables.migration = None;
        let tab = tables.tab;
        let (Some(row), Some(side)) = (tables.selected, tables.sides[tab].as_mut()) else { return };
        let other = if up { row.checked_sub(1) } else { Some(row + 1).filter(|next| *next < side.entries.len()) };
        if let Some(other) = other {
            side.entries.swap(row, other);
            tables.selected = Some(other);
        }
    }

    pub fn library_tables_reset(&mut self) {
        options::flush(panel(self));
        let tables = panel(self);
        tables.migration = None;
        let rows = stock_rows(tables.kind);
        let Some(side) = tables.sides[0].as_mut() else { return };
        side.entries = rows.iter().map(entry_of).collect();
        tables.selected = None;
        tables.status = Some("The global table holds the libraries of the stock list. OK saves it.".to_owned());
    }

    fn migration_target(&self, row: usize) -> Option<(PathBuf, PathBuf)> {
        let tables = self.library_tables.as_ref()?;
        let entry = tables.side()?.entries.get(row)?;
        let old = PathBuf::from(environment(self).expand(entry.cells[URI].text.trim(), false));
        let new = match tables.kind {
            TableKind::Symbol => old.with_extension("kicad_sym"),
            TableKind::Footprint => old.with_file_name(format!("{}.pretty", old.file_stem()?.to_string_lossy())),
            TableKind::DesignBlock => old.with_file_name(format!("{}.{}", old.file_stem()?.to_string_lossy(), kelvin_engine::design_block::LIBRARY_EXTENSION)),
        };
        Some((old, new))
    }

    pub fn library_tables_migrate(&mut self) {
        let tables = panel(self);
        let kind = tables.kind;
        let row = tables.selected.filter(|row| tables.side().is_some_and(|side| *row < side.entries.len()));
        let entry = row.and_then(|row| tables.side().map(|side| &side.entries[row]));
        let format = entry.map(|entry| entry.cells[FORMAT].text.trim().to_owned()).unwrap_or_default();
        let live = [TABLE_ROW_TYPE, "KiCad"].contains(&format.as_str()) || (kind == TableKind::Symbol && ["Database", "HTTP"].contains(&format.as_str()));
        let (Some(row), Some(entry), false) = (row, entry, live) else {
            tables.migration = None;
            tables.status = Some("Select one or more rows containing libraries to save as current KiCad format.".to_owned());
            return;
        };
        let nickname = entry.cells[NICKNAME].text.trim().to_owned();
        let question = match kind {
            TableKind::Symbol => format!("Save '{nickname}' as current KiCad format (*.kicad_sym) and replace legacy entry in table?"),
            TableKind::Footprint | TableKind::DesignBlock => format!("Save '{nickname}' as current KiCad format and replace entry in table?"),
        };
        tables.status = None;
        tables.migration = Some(Migration { row, asking: Asking::Replace, question });
    }

    pub fn library_tables_open_table(&mut self) {
        let Some(tables) = self.library_tables.as_ref() else { return };
        let kind = tables.kind;
        let Some(entry) = tables.selected.and_then(|row| tables.side()?.entries.get(row)) else { return };
        if entry.cells[FORMAT].text.trim() != TABLE_ROW_TYPE {
            return;
        }
        let nickname = entry.cells[NICKNAME].text.trim().to_owned();
        let path = PathBuf::from(environment(self).expand(entry.cells[URI].text.trim(), false));
        let tables = panel(self);
        tables.migration = None;
        if let Some(open) = tables.sides.iter().position(|side| side.as_ref().and_then(|side| side.path.as_deref()) == Some(path.as_path())) {
            tables.tab = open;
        } else {
            match LibraryTable::read(&path, table_type(kind)) {
                Ok(table) => {
                    tables.sides.push(Some(Side { path: Some(path), entries: table.rows.iter().map(entry_of).collect(), before: table.rows }));
                    tables.nested.push(nickname);
                    tables.tab = tables.sides.len() - 1;
                }
                Err(error) => {
                    tables.status = Some(format!("The library table could not be loaded: {error}. Fix the table file, then load it again."));
                    return;
                }
            }
        }
        tables.selected = None;
        tables.invalid = None;
        tables.status = None;
        tables.reveal = true;
    }

    pub fn library_tables_answer(&mut self, yes: bool) {
        let Some(migration) = panel(self).migration.take() else { return };
        if !yes {
            return;
        }
        let Some((old, new)) = self.migration_target(migration.row) else { return };
        if matches!(migration.asking, Asking::Replace) {
            let tables = panel(self);
            let uri = tables.side().map(|side| side.entries[migration.row].cells[URI].text.trim()).unwrap_or_default();
            if !old.exists() {
                tables.status = Some(format!("Library '{uri}' not found."));
                return;
            }
            if new.exists() {
                let question = match tables.kind {
                    TableKind::Symbol => format!("File '{}' already exists. Do you want to overwrite this file?", new.display()),
                    TableKind::Footprint => format!("Folder '{}' already exists. Do you want to overwrite any existing footprints?", new.display()),
                    TableKind::DesignBlock => format!("Folder '{}' already exists. Do you want to overwrite any existing design blocks?", new.display()),
                };
                tables.migration = Some(Migration { row: migration.row, asking: Asking::Overwrite, question });
                return;
            }
        }
        let tables = panel(self);
        let migrated = match tables.kind {
            TableKind::Symbol => migrate_symbol_library(&old, &new),
            TableKind::Footprint => migrate_footprint_library(&old, &new),
            TableKind::DesignBlock => migrate_design_block_library(&old, &new),
        };
        let uri = shortened(&new.to_string_lossy().replace('\\', "/"), &tables.substitutions);
        let tab = tables.tab;
        if migrated.done {
            if let Some(entry) = tables.sides[tab].as_mut().and_then(|side| side.entries.get_mut(migration.row)) {
                entry.cells[URI] = TextEdit::new(uri);
                entry.cells[FORMAT] = TextEdit::new("KiCad");
                if tables.kind == TableKind::Symbol {
                    entry.cells[OPTIONS] = TextEdit::new("");
                }
            }
            tables.status = migrated.messages.first().cloned();
            if !migrated.messages.is_empty() {
                self.show_report(crate::report_dialog::Report::html("Report", migrated.messages));
            }
        } else {
            tables.status = Some(match tables.kind {
                TableKind::Symbol => format!("Failed to save symbol library file '{}'. {}", new.display(), migrated.messages.join(" ")),
                TableKind::Footprint => format!("Failed to save footprint library file '{}'. {}", new.display(), migrated.messages.join(" ")),
                TableKind::DesignBlock => format!("Failed to save design block library file '{}'. {}", new.display(), migrated.messages.join(" ")),
            });
        }
    }

    fn library_tables_verify(&mut self) -> bool {
        let tables = panel(self);
        for tab in 0..tables.sides.len() {
            let Some(side) = tables.sides[tab].as_mut() else { continue };
            side.entries.retain(|entry| !entry.cells[URI].text.trim().is_empty());
            let mut seen = BTreeSet::new();
            for (row, entry) in side.entries.iter().enumerate() {
                let nickname = entry.cells[NICKNAME].text.trim();
                let message = if nickname.is_empty() {
                    Some("Library must have a nickname.".to_owned())
                } else if let Some(bad) = illegal_character(nickname) {
                    Some(format!("Illegal character '{bad}' in nickname '{nickname}'."))
                } else if !seen.insert(nickname) {
                    Some(format!("Multiple libraries cannot share the same nickname ('{nickname}')."))
                } else {
                    None
                };
                if let Some(message) = message {
                    tables.tab = tab;
                    tables.selected = Some(row);
                    tables.invalid = Some((tab, row));
                    tables.filter = TextEdit::new("");
                    tables.status = Some(format!("Row {}: {message}", row + 1));
                    return false;
                }
            }
        }
        true
    }

    pub fn library_tables_ok(&mut self) {
        if self.refused_view_only("Library tables not saved") {
            return;
        }
        if let Some(tables) = self.library_tables.as_mut() {
            options::flush(tables);
        }
        if !self.library_tables_verify() {
            return;
        }
        let Some(tables) = self.library_tables.take() else { return };
        let mut failed = Vec::new();
        for (tab, side) in tables.sides.iter().enumerate().filter_map(|(tab, side)| Some((tab, side.as_ref()?))) {
            let rows: Vec<LibraryTableRow> = side.entries.iter().map(row_of).collect();
            if rows == side.before || (tab == 0 && session_only()) {
                continue;
            }
            let Some(path) = &side.path else { continue };
            let table = LibraryTable { table_type: table_type(tables.kind), version: Some(7), rows };
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Err(error) = kelvin_engine::atomic_file::write_text(path.as_ref(), &table.write()) {
                failed.push(format!("{}: {error}", path.display()));
            }
        }
        if !failed.is_empty() {
            self.library_tables = Some(tables);
            panel(self).status = Some(format!("Error saving library table: {}", failed.join("; ")));
        } else if let Some(engine) = &mut self.engine {
            engine.refresh_library_tables();
            self.viewer3d.forget_models();
            crate::shell::chooser::tables_changed(self);
        }
    }
}
