use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::sexpr;
use crate::kiid::Kiid;
use crate::library::LibraryKind;
use crate::library::tables::{add_common_settings, configured_rows};
use crate::project::env_vars::{Environment, KICAD_MAJOR_VERSION};
use crate::project::library_table::{LibraryTable, LibraryTableRow, LibraryTableType};
use crate::project::user_settings_dir;
use crate::sch::erc::library::project_environment;
use crate::sch::field::FieldId;
use crate::sch::parse_symbol_lib;
use crate::sch::screen::SchItem;

use super::symbol_edit::normalize_path;
use super::{CommandError, Engine, Stamp};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum LibrarySource {
    SymbolId,
    FootprintField,
    BoardFootprint,
}

impl LibrarySource {
    pub fn kind(self) -> LibraryKind {
        match self {
            LibrarySource::SymbolId => LibraryKind::Symbol,
            LibrarySource::FootprintField | LibrarySource::BoardFootprint => LibraryKind::Footprint,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum LibraryFault {
    Missing,
    Unreadable,
    Disabled,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryUse {
    pub nickname: String,
    pub item: String,
    pub fault: LibraryFault,
}

#[derive(Clone, Debug)]
pub struct MappingPreview {
    pub kind: LibraryKind,
    pub nickname: String,
    pub location: PathBuf,
    pub uri: String,
    pub table: PathBuf,
    pub previous_uri: Option<String>,
    pub resolved: Vec<String>,
    pub unresolved: Vec<String>,
    before: Option<String>,
    after: String,
    stamp: Stamp,
}

#[derive(Clone, Debug)]
pub struct MappingReceipt {
    kind: LibraryKind,
    pub nickname: String,
    table: PathBuf,
    before: Option<String>,
    after: String,
}

fn refused(text: impl Into<String>) -> CommandError {
    CommandError::Refused(text.into())
}

fn stock_library(kind: LibraryKind, environment: &Environment) -> Option<PathBuf> {
    let folder = match kind {
        LibraryKind::Footprint => "FOOTPRINT_DIR",
        LibraryKind::Symbol => "SYMBOL_DIR",
    };
    environment.get(&format!("KICAD{KICAD_MAJOR_VERSION}_{folder}")).map(PathBuf::from)
}

fn library_has(kind: LibraryKind, location: &Path, items: &[String]) -> Result<(Vec<String>, Vec<String>), CommandError> {
    let mut names = items.to_vec();
    names.sort();
    names.dedup();
    match kind {
        LibraryKind::Footprint => {
            if !location.is_dir() {
                return Err(refused(format!("{} is not a footprint library folder.", location.display())));
            }
            Ok(names.into_iter().partition(|name| {
                !name.contains(['/', '\\']) && crate::library::footprint::read_footprint("", name, &location.join(format!("{name}.kicad_mod"))).is_ok()
            }))
        }
        LibraryKind::Symbol => {
            let text = std::fs::read_to_string(location).map_err(|error| refused(format!("{}: {error}", location.display())))?;
            let lib = parse_symbol_lib(&text).map_err(|_| refused(format!("{} is not a symbol library.", location.display())))?;
            Ok(names.into_iter().partition(|name| lib.symbol(name).is_some()))
        }
    }
}

fn read_table(path: &Path) -> Result<Option<String>, CommandError> {
    match path.symlink_metadata() {
        Ok(info) if !info.is_file() => Err(refused(format!("{} is not a regular project file. Check it in Library Tables.", path.display()))),
        Ok(_) => std::fs::read_to_string(path).map(Some).map_err(|e| refused(format!("{}: {e}", path.display()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(refused(format!("{}: {e}", path.display()))),
    }
}

fn mapped_text(before: Option<&str>, table_type: LibraryTableType, nickname: &str, uri: &str) -> Result<(String, Option<String>), CommandError> {
    let Some(text) = before.filter(|text| !text.trim().is_empty()) else {
        let row = LibraryTableRow { nickname: nickname.to_owned(), library_type: "KiCad".to_owned(), uri: uri.to_owned(), ..Default::default() };
        let table = LibraryTable { table_type, version: None, rows: vec![row] };
        return Ok((table.write(), None));
    };
    let parsed = LibraryTable::parse(text).map_err(super::refused)?;
    if parsed.table_type != table_type {
        return Err(refused("The project library table has the wrong type."));
    }
    let root = sexpr::parse_without_comments(text).map_err(super::refused)?;
    let mut matching = root.children().filter(|row| row.name() == "lib" && row.child("name").and_then(|n| n.atom(0)).is_some_and(|a| a.raw == nickname));
    let mut updated = text.to_owned();
    let uri = crate::pcb::out::quote(uri);
    if let Some(row) = matching.next() {
        if matching.next().is_some() || row.child("disabled").is_some() || row.child("type").and_then(|n| n.atom(0)).is_none_or(|a| a.raw != "KiCad") {
            return Err(refused(format!("Check the {nickname} entry in Library Tables before changing it.")));
        }
        let mut uris = row.children().filter(|c| c.name() == "uri");
        let value = uris.next().and_then(|n| n.atom(0)).filter(|_| uris.next().is_none())
            .ok_or_else(|| refused(format!("Check the path for {nickname} in Library Tables.")))?;
        updated.replace_range(value.span(), &uri);
        return Ok((updated, Some(value.raw.to_owned())));
    }
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let end = root.span.end - 1;
    let prefix = if text[..end].ends_with('\n') { "" } else { newline };
    let nickname = crate::pcb::out::quote(nickname);
    let entry = format!("{prefix}\t(lib (name {nickname}) (type \"KiCad\") (uri {uri}) (options \"\") (descr \"\")){newline}");
    updated.insert_str(end, &entry);
    Ok((updated, None))
}

impl Engine {
    fn check_environment(&self) -> Environment {
        let mut environment = project_environment(&self.design.dir);
        add_common_settings(&mut environment, user_settings_dir().as_deref());
        environment
    }

    fn library_fault_of(&self, kind: LibraryKind, nicknames: &mut HashMap<String, Option<LibraryFault>>, nickname: &str, rows: &[crate::library::LibraryRow]) -> Option<LibraryFault> {
        *nicknames.entry(format!("{}:{nickname}", kind.name())).or_insert_with(|| match rows.iter().find(|row| row.nickname == nickname) {
            None => Some(LibraryFault::Missing),
            Some(row) if row.disabled => Some(LibraryFault::Disabled),
            Some(row) if !row.path.exists() => Some(LibraryFault::Unreadable),
            Some(_) => None,
        })
    }

    fn check_rows(&self, kind: LibraryKind) -> Vec<crate::library::LibraryRow> {
        let project = self.project.as_ref().map(|_| self.design.dir.as_path());
        configured_rows(kind, user_settings_dir().as_deref(), project, &self.check_environment())
    }

    pub fn library_uses(&self, links: &[(LibrarySource, Kiid)]) -> Vec<Option<LibraryUse>> {
        if links.is_empty() {
            return Vec::new();
        }
        let mut symbols = HashMap::new();
        for loaded in self.design.schematic.iter().flat_map(|schematic| &schematic.screens) {
            for item in &loaded.screen.items {
                if let SchItem::Symbol(symbol) = item {
                    symbols.insert(symbol.uuid, symbol);
                }
            }
        }
        let footprints: HashMap<Kiid, (&str, &str)> = self
            .design
            .board
            .iter()
            .flat_map(|(_, board)| &board.footprints)
            .map(|footprint| (footprint.uuid, (footprint.fpid.library.as_str(), footprint.fpid.item.as_str())))
            .collect();
        let rows = [self.check_rows(LibraryKind::Symbol), self.check_rows(LibraryKind::Footprint)];
        let mut faults = HashMap::new();
        links
            .iter()
            .map(|&(source, id)| {
                let (nickname, item) = match source {
                    LibrarySource::SymbolId => symbols.get(&id).map(|s| (s.lib_id.lib_nickname.as_str(), s.lib_id.item_name.as_str()))?,
                    LibrarySource::FootprintField => symbols.get(&id)?.fields.iter().find(|f| f.id == FieldId::Footprint)?.text.text.split_once(':')?,
                    LibrarySource::BoardFootprint => *footprints.get(&id)?,
                };
                if nickname.is_empty() || nickname.contains("${") {
                    return None;
                }
                let kind = source.kind();
                let rows = &rows[usize::from(kind == LibraryKind::Footprint)];
                let fault = self.library_fault_of(kind, &mut faults, nickname, rows)?;
                Some(LibraryUse { nickname: nickname.to_owned(), item: item.to_owned(), fault })
            })
            .collect()
    }

    pub fn local_library(&self, kind: LibraryKind, nickname: &str, items: &[String]) -> Option<PathBuf> {
        if nickname.contains(['/', '\\']) {
            return None;
        }
        let project = self.project.as_ref()?.path.parent()?;
        let file = match kind {
            LibraryKind::Footprint => format!("{nickname}.pretty"),
            LibraryKind::Symbol => format!("{nickname}.kicad_sym"),
        };
        let stock = stock_library(kind, &self.check_environment());
        let mut candidates = [project.to_path_buf(), project.join("libs")].into_iter().chain(stock).map(|dir| dir.join(&file));
        candidates.find(|path| path.exists() && library_has(kind, path, items).is_ok_and(|(found, _)| !found.is_empty()))
    }

    pub fn preview_library_mapping(&self, kind: LibraryKind, nickname: &str, location: &Path, items: &[String]) -> Result<MappingPreview, CommandError> {
        let Some(project) = self.project.as_ref() else { return Err(refused("A project library table needs an open project.")) };
        let (resolved, unresolved) = library_has(kind, location, items)?;
        if resolved.is_empty() {
            return Err(refused(format!("{} has none of the names that {nickname} links use.", location.display())));
        }
        let table_type = match kind {
            LibraryKind::Footprint => LibraryTableType::Footprint,
            LibraryKind::Symbol => LibraryTableType::Symbol,
        };
        let table = project.path.with_file_name(kind.table_file());
        let before = read_table(&table)?;
        let environment = self.check_environment();
        let stock = stock_library(kind, &environment).and_then(|dir| location.strip_prefix(dir).ok().map(Path::to_path_buf));
        let uri = match stock {
            Some(rest) => {
                let folder = if kind == LibraryKind::Footprint { "FOOTPRINT_DIR" } else { "SYMBOL_DIR" };
                format!("${{KICAD{KICAD_MAJOR_VERSION}_{folder}}}/{}", rest.to_string_lossy().replace('\\', "/"))
            }
            None => normalize_path(location, table.parent().unwrap_or(Path::new(""))),
        };
        let (after, previous_uri) = mapped_text(before.as_deref(), table_type, nickname, &uri)?;
        Ok(MappingPreview {
            kind,
            nickname: nickname.to_owned(),
            location: location.to_path_buf(),
            uri,
            table,
            previous_uri,
            resolved,
            unresolved,
            before,
            after,
            stamp: self.stamp(),
        })
    }

    pub fn apply_library_mapping(&mut self, preview: &MappingPreview) -> Result<MappingReceipt, CommandError> {
        self.refuse_write().map_err(|_| refused(super::VIEW_ONLY))?;
        if self.drafting.is_some() {
            return Err(refused("Accept or reject the proposed changes before changing library tables."));
        }
        let names: Vec<String> = preview.resolved.iter().chain(&preview.unresolved).cloned().collect();
        let now = self.preview_library_mapping(preview.kind, &preview.nickname, &preview.location, &names)?;
        if now.stamp != preview.stamp || now.before != preview.before || now.after != preview.after || now.resolved != preview.resolved || now.table != preview.table {
            return Err(refused("The design, library or table changed after the preview. Review it again."));
        }
        self.replace_library_table(&now.table, now.before.as_deref(), Some(&now.after))?;
        let receipt = MappingReceipt { kind: now.kind, nickname: now.nickname, table: now.table, before: now.before, after: now.after };
        let rows = self.check_rows(receipt.kind);
        if self.library_fault_of(receipt.kind, &mut HashMap::new(), &receipt.nickname, &rows).is_some() {
            self.restore_library_mapping(&receipt)?;
            return Err(refused(format!("Another library table still overrides {}. The project table was left as it was.", receipt.nickname)));
        }
        Ok(receipt)
    }

    pub fn restore_library_mapping(&mut self, receipt: &MappingReceipt) -> Result<(), CommandError> {
        self.refuse_write().map_err(|_| refused(super::VIEW_ONLY))?;
        if self.project.as_ref().is_none_or(|p| p.path.with_file_name(receipt.kind.table_file()) != receipt.table) {
            return Err(refused("Open the project where you changed this mapping."));
        }
        if self.drafting.is_some() {
            return Err(refused("Accept or reject the proposed changes before changing library tables."));
        }
        self.replace_library_table(&receipt.table, Some(&receipt.after), receipt.before.as_deref())
    }

    fn replace_library_table(&mut self, table: &Path, expected: Option<&str>, replacement: Option<&str>) -> Result<(), CommandError> {
        if read_table(table)?.as_deref() != expected {
            return Err(refused(format!("{} changed. Review its contents before trying again.", table.display())));
        }
        match replacement {
            Some(text) => crate::atomic_file::replace_entry(table, text.as_bytes()),
            None => std::fs::remove_file(table),
        }.map_err(|error| refused(format!("{}: {error}", table.display())))?;
        self.disk.renote([table]);
        self.design.library_manager.reload_tables();
        Ok(())
    }
}
