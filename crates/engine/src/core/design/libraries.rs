use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::kiid::Kiid;
use crate::library::{FileStamp, LibraryError, LibraryKind, SymbolLibrary};
use crate::pcb::footprint::{Footprint, LibId};
use crate::sch::erc::mismatch::flatten;
use crate::sch::screen::SchItem;
use crate::sch::{LibSymbol, SymbolLib};

use super::read_library;
use super::types::{DocId, LibraryDoc, LibraryFootprint, LibraryTarget, SCHEMATIC_COPY};
use super::Design;
use super::super::CommandError;

impl Design {
    pub(crate) fn symbol_library(&self, nickname: &str) -> Result<Arc<SymbolLibrary>, CommandError> {
        self.listed_or_open_library(nickname).map_err(crate::core::refused)
    }

    pub fn listed_or_open_library(&self, nickname: &str) -> Result<Arc<SymbolLibrary>, LibraryError> {
        self.library_manager.symbol_library(nickname).or_else(|error| match self.library(nickname) {
            Some(doc) => Ok(Arc::new(SymbolLibrary::of(nickname, FileStamp { modified: None, len: 0, files: 0 }, self.lib(doc).clone()))),
            None => Err(error),
        })
    }

    fn symbol_library_file(&self, nickname: &str) -> Result<PathBuf, CommandError> {
        let row = self.library_manager.row(LibraryKind::Symbol, nickname).map_err(crate::core::refused)?;
        Ok(row.path.clone())
    }

    pub(crate) fn open_library(&mut self, nickname: &str) -> Result<DocId, CommandError> {
        if let Some(doc) = self.library(nickname) {
            return Ok(doc);
        }
        let path = self.symbol_library_file(nickname)?;
        let lib = read_library(&path)?;
        self.libraries.push(LibraryDoc { nickname: nickname.to_string(), file: path, lib, table_row: None, schematic_symbol: None });
        Ok(DocId::SymbolLib(self.libraries.len() - 1))
    }

    pub fn library(&self, nickname: &str) -> Option<DocId> {
        let open = self.libraries.iter().position(|doc| doc.nickname == nickname && (!doc.file.as_os_str().is_empty() || doc.schematic_symbol.is_some()));
        open.map(DocId::SymbolLib)
    }

    pub fn library_view(&self, nickname: &str) -> Result<std::borrow::Cow<'_, SymbolLib>, CommandError> {
        if let Some(doc) = self.library(nickname) {
            return Ok(std::borrow::Cow::Borrowed(self.lib(doc)));
        }
        read_library(&self.symbol_library_file(nickname)?).map(std::borrow::Cow::Owned)
    }

    pub fn editor_symbol(&self, nickname: &str, name: &str) -> Option<Option<LibSymbol>> {
        let lib = self.lib(self.library(nickname)?);
        Some(lib.symbol(name).map(|symbol| {
            let mut flat = flatten(lib, symbol);
            flat.lib_id.lib_nickname = nickname.to_string();
            flat
        }))
    }

    pub fn editor_footprint(&self, nickname: &str, name: &str) -> Option<Option<&Footprint>> {
        let mut entries = self.library_footprints.iter().filter(|entry| entry.target.in_library && entry.target.nickname == nickname && entry.target.name == name);
        if let Some(footprint) = entries.find_map(|entry| entry.footprint.as_ref()) {
            return Some(Some(footprint));
        }
        let row = self.library_manager.row(LibraryKind::Footprint, nickname).ok()?;
        self.footprint_left_file(&row.path.join(format!("{name}.kicad_mod"))).then_some(None)
    }

    pub(crate) fn has_unsaved_footprint(&self, id: &LibId) -> bool {
        self.library_footprints.iter().any(|entry| {
            let of = &entry.target;
            of.in_library && of.nickname == id.library && of.name == id.item && entry.footprint.as_ref().is_some_and(|open| entry.on_disk.as_ref().is_none_or(|(_, saved)| saved != open))
        })
    }

    pub(crate) fn footprint_left_file(&self, file: &Path) -> bool {
        self.library_footprints.iter().any(|entry| {
            entry.on_disk.as_ref().is_some_and(|(on_disk, _)| on_disk == file) && (!entry.target.in_library || (entry.footprint.is_some() && entry.file() != file))
        })
    }

    pub fn lib(&self, doc: DocId) -> &SymbolLib {
        match doc {
            DocId::SymbolLib(index) => &self.libraries[index].lib,
            _ => panic!("the document is not a symbol library"),
        }
    }

    pub(crate) fn push_library(&mut self, nickname: &str, lib: SymbolLib, table_row: Option<PathBuf>) -> usize {
        self.libraries.push(LibraryDoc { nickname: nickname.to_string(), file: PathBuf::new(), lib, table_row, schematic_symbol: None });
        self.libraries.len() - 1
    }

    pub(crate) fn set_schematic_copy(&mut self, symbol: Kiid, lib: SymbolLib) -> usize {
        match self.libraries.iter().position(|doc| doc.schematic_symbol.is_some()) {
            Some(index) => {
                self.libraries[index].lib = lib;
                self.libraries[index].schematic_symbol = Some(symbol);
                index
            }
            None => {
                self.libraries.push(LibraryDoc { nickname: SCHEMATIC_COPY.to_string(), file: PathBuf::new(), lib, table_row: None, schematic_symbol: Some(symbol) });
                self.libraries.len() - 1
            }
        }
    }

    pub(crate) fn swap_library_file(&mut self, index: usize, file: PathBuf) -> PathBuf {
        std::mem::replace(&mut self.libraries[index].file, file)
    }

    fn swap_library_symbol(&mut self, index: usize, name: &str, symbol: Option<LibSymbol>) -> Option<LibSymbol> {
        let symbols = &mut self.libraries[index].lib.symbols;
        let at = symbols.iter().position(|existing| existing.name == name);
        match (at, symbol) {
            (Some(at), Some(symbol)) => Some(std::mem::replace(&mut symbols[at], symbol)),
            (Some(at), None) => Some(symbols.remove(at)),
            (None, Some(symbol)) => {
                symbols.push(symbol);
                None
            }
            (None, None) => None,
        }
    }

    pub fn documents(&self) -> Vec<DocId> {
        let screens = self.schematic.iter().flat_map(|schematic| schematic.screens.iter().enumerate());
        let mut documents: Vec<DocId> =
            screens.filter(|(_, loaded)| !loaded.file.as_os_str().is_empty()).map(|(index, _)| DocId::Screen(index)).collect();
        if self.board.is_some() {
            documents.push(DocId::Board);
        }
        if self.drawing_sheet_doc.is_some() {
            documents.push(DocId::DrawingSheet);
        }
        let open = self.library_footprints.iter().enumerate().filter(|(_, entry)| entry.footprint.is_some());
        documents.extend(open.map(|(index, _)| DocId::Footprint(index)));
        documents
    }

    pub fn file(&self, doc: DocId) -> &Path {
        match doc {
            DocId::Screen(index) => &self.schematic().screens[index].file,
            DocId::Board => &self.board.as_ref().expect("the board document belongs to a loaded board").0,
            DocId::DrawingSheet => &self.drawing_sheet_doc().path,
            DocId::Footprint(_) => panic!("a library footprint names its file through LibraryFootprint::file"),
            DocId::SymbolLib(index) => &self.libraries[index].file,
        }
    }

    pub fn name(&self, doc: DocId) -> String {
        if let DocId::Footprint(index) = doc {
            return self.library_footprints[index].lib_id();
        }
        let file = self.file(doc);
        file.strip_prefix(&self.dir).unwrap_or(file).to_string_lossy().replace('\\', "/")
    }

    pub fn document(&self, name: &str) -> Result<DocId, CommandError> {
        self.documents().into_iter().find(|&doc| self.name(doc) == name || name == "board" && doc == DocId::Board).ok_or_else(|| CommandError::UnknownDocument(name.to_string()))
    }

    pub fn render(&self, doc: DocId) -> String {
        match doc {
            DocId::Screen(index) => {
                let schematic = self.schematic();
                crate::sch::write_screen(&schematic.screens[index].screen, &schematic.save_context(index))
            }
            DocId::Board => crate::pcb::write_board(self.pcb()),
            DocId::DrawingSheet => self.drawing_sheet_doc().state.sheet.write(),
            DocId::Footprint(_) => crate::pcb::write_footprint(self.footprint(doc)),
            DocId::SymbolLib(index) => crate::sch::write_symbol_lib(&self.libraries[index].lib),
        }
    }

    pub fn library_footprint(&self, doc: DocId) -> &LibraryFootprint {
        match doc {
            DocId::Footprint(index) => &self.library_footprints[index],
            _ => panic!("{doc:?} is not a library footprint"),
        }
    }

    pub fn footprint(&self, doc: DocId) -> &Footprint {
        self.library_footprint(doc).footprint.as_ref().expect("an open library footprint document holds its footprint")
    }

    pub(crate) fn push_library_footprint(&mut self, entry: LibraryFootprint) -> usize {
        self.library_footprints.push(entry);
        self.library_footprints.len() - 1
    }

    pub(crate) fn swap_library_target(&mut self, index: usize, target: LibraryTarget) -> LibraryTarget {
        std::mem::replace(&mut self.library_footprints[index].target, target)
    }

    pub(crate) fn save_library_footprint(&mut self, index: usize) -> std::io::Result<Vec<PathBuf>> {
        let entry = &self.library_footprints[index];
        let target = entry.file();
        let in_library = entry.target.in_library;
        let mut written = Vec::new();
        if let Some(footprint) = entry.footprint.as_ref().filter(|_| in_library)
            && entry.on_disk.as_ref().is_none_or(|(file, saved)| *file != target || saved != footprint)
        {
            if let Some(dir) = target.parent()
                && dir.extension().is_some_and(|ext| ext == "pretty")
                && !dir.try_exists()?
                && let Some(parent) = dir.parent()
                && parent.canonicalize()?.starts_with(self.dir.canonicalize()?)
            {
                std::fs::create_dir(dir)?;
            }
            crate::atomic_file::write_text(&target, &crate::pcb::write_footprint(footprint))?;
            written.push(target.clone());
        }
        if in_library && entry.footprint.is_some() && restyle_to_target(&target)? && !written.contains(&target) {
            written.push(target.clone());
        }
        let keep =
            in_library && (entry.footprint.is_none() || entry.on_disk.as_ref().is_none_or(|(file, _)| crate::same_file_on_disk(file, &target)));
        let claimed = |file: &Path| {
            self.library_footprints.iter().enumerate().any(|(other, entry)| {
                other != index && entry.footprint.is_some() && entry.target.in_library && crate::same_file_on_disk(&entry.file(), file)
            })
        };
        if let Some((file, _)) = entry.on_disk.as_ref().filter(|_| !keep)
            && file.is_file()
            && !claimed(file)
        {
            std::fs::remove_file(file)?;
        }
        let entry = &mut self.library_footprints[index];
        if !in_library {
            entry.on_disk = None;
        } else if let Some(footprint) = &entry.footprint {
            entry.on_disk = Some((target, footprint.clone()));
        }
        Ok(written)
    }

    pub(crate) fn schematic_is_kicad11(&self, doc: DocId) -> bool {
        match doc {
            DocId::SymbolLib(index) => self.libraries[index].lib.kicad11.is_some(),
            _ => self.screen(doc).kicad11.is_some(),
        }
    }

    pub fn lib_symbol(&self, doc: DocId, name: &str) -> Option<&LibSymbol> {
        self.screen(doc).lib_symbols.get(name)
    }

    pub(crate) fn swap_lib_symbol(&mut self, doc: DocId, name: &str, symbol: Option<LibSymbol>) -> Option<LibSymbol> {
        if let DocId::SymbolLib(index) = doc {
            return self.swap_library_symbol(index, name, symbol);
        }
        let cache = &mut self.screen_mut(doc).lib_symbols;
        let old = cache.remove(name);
        if let Some(symbol) = symbol {
            cache.insert(name.to_string(), symbol);
        }
        old
    }

    pub(crate) fn update_pins(&mut self, doc: DocId, index: usize) {
        if !matches!(doc, DocId::Screen(_)) {
            return;
        }
        let screen = self.screen_mut(doc);
        if let SchItem::Symbol(symbol) = &mut screen.items[index] {
            symbol.update_pins(screen.lib_symbols.get(&symbol.sch_symbol_library_name()));
        }
    }
}

fn restyle_to_target(target: &Path) -> std::io::Result<bool> {
    let Some(want) = target.file_name() else { return Ok(false) };
    let dir = target.parent().filter(|parent| !parent.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let Ok(entries) = std::fs::read_dir(dir) else { return Ok(false) };
    let lower = want.to_string_lossy().to_lowercase();
    let Some(stored) = entries
        .filter_map(Result::ok)
        .find(|entry| entry.file_name() != want && entry.file_name().to_string_lossy().to_lowercase() == lower && crate::same_file_on_disk(&entry.path(), target))
    else {
        return Ok(false);
    };
    let mut temporary = target.as_os_str().to_os_string();
    temporary.push(".kelvin-rename");
    let temporary = PathBuf::from(temporary);
    std::fs::rename(stored.path(), &temporary)?;
    std::fs::rename(&temporary, target)?;
    Ok(true)
}
