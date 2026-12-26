// Port of KiCad 10.0.8 eeschema/tools/sch_editor_control.cpp (SCH_EDITOR_CONTROL::ExportSymbolsToLibrary),
// eeschema/sch_screen.cpp (SCH_SCREEN::UpdateSymbolLinks) and eeschema/sch_io/sch_io_lib_cache.cpp
// (SCH_IO_LIB_CACHE::AddSymbol, removeSymbol).

use crate::kicad11::unplaceable;
use std::collections::{BTreeMap, BTreeSet};

use crate::kiid::Kiid;
use crate::sch::LibSymbol;
use crate::sch::annotate::{self, SymbolFilter};
use crate::sch::common::LibId;
use crate::sch::erc::mismatch::flatten;
use crate::sch::screen::SchItem;

use super::super::CommandError;
use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::design::{DocId, Item};
use super::super::sch_create::read_back;

pub(in crate::core) const SCHEMATIC_EXPORT_SYMBOLS: CommandDef = CommandDef {
    name: "schematic.export_symbols",
    effects: &[],
    title: "Export symbols to a library",
    description: "Adds the library symbols that the schematic's symbols use to a symbol library, as KiCad's Export \
                  Symbols does: each one flattened, replacing a symbol of the same name, and the other symbols of the \
                  library stay. With update_links the schematic's symbols then link to the exported symbols, and every \
                  screen links its symbols to their library symbols again. The library file is written by the save.",
    args: &[
        ArgDef::new("library", ArgKind::Text, "The library to export into, as the project's symbol library tables name it.").required(),
        ArgDef::new("include_power", ArgKind::Bool, "Includes power symbols in the export.").default("false"),
        ArgDef::new("update_links", ArgKind::Bool, "Updates the schematic's symbols to link to the exported symbols.").default("false"),
    ],
    kicad_actions: &["eeschema.EditorControl.exportSymbolsToLibrary"],
    run: schematic_export_symbols,
};

type SymbolKey = (String, String);

fn key_of(id: &LibId) -> SymbolKey {
    (id.lib_nickname.clone(), id.item_name.clone())
}

fn schematic_export_symbols(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let unread = commit.design().schematic.as_ref().map(|schematic| schematic.kicad11_unseen()).unwrap_or_default();
    if let Some(message) = unplaceable(&unread, "the schematic symbols to a library") {
        return Err(CommandError::Refused(message));
    }
    let target = args.text("library");
    let target_doc = commit.open_library(target)?;
    let filter = if args.bool("include_power") { SymbolFilter::All } else { SymbolFilter::NonPower };
    let (lib_symbols, symbol_map) = used_library_symbols(commit, filter);
    let mut append = false;
    for (key, lib_symbol) in &lib_symbols {
        super::files::fits_library(commit.design().lib(target_doc), lib_symbol)?;
        save_symbol(commit, target_doc, lib_symbol.clone(), target);
        if args.bool("update_links") {
            let id = LibId { lib_nickname: target.to_string(), item_name: key.1.clone() };
            for &(screen, symbol) in &symbol_map[key] {
                let doc = DocId::Screen(screen);
                let linked = match commit.design().sch_item(doc, symbol) {
                    Some(SchItem::Symbol(found)) if found.lib_name.is_empty() => Some(id.format()),
                    Some(SchItem::Symbol(found)) => Some(found.lib_name.clone()),
                    _ => None,
                };
                if let Some(name) = linked
                    && commit.design().screen(doc).lib_symbols.get(&name).is_none()
                    && let Some(entry) = library_symbol(commit, &id)
                {
                    commit.set_lib_symbol(doc, &name, Some(entry))?;
                }
                commit.modify(doc, symbol, |item| {
                    if let Item::Sch(SchItem::Symbol(symbol)) = item {
                        symbol.lib_id = id.clone();
                    }
                })?;
                append = true;
            }
        }
    }
    if append {
        let screens: BTreeSet<usize> = commit.design().schematic().hierarchy.iter().map(|sheet| sheet.screen).collect();
        for screen in screens {
            update_symbol_links(commit, screen)?;
        }
    }
    Ok(())
}

fn used_library_symbols(commit: &Commit, filter: SymbolFilter) -> (BTreeMap<SymbolKey, LibSymbol>, BTreeMap<SymbolKey, Vec<(usize, Kiid)>>) {
    let schematic = commit.design().schematic();
    let mut references = Vec::new();
    for sheet in &schematic.hierarchy {
        annotate::sheet_symbols(&mut references, schematic, sheet, filter, false);
    }
    let mut lib_symbols = BTreeMap::new();
    let mut symbol_map: BTreeMap<SymbolKey, Vec<(usize, Kiid)>> = BTreeMap::new();
    for reference in &references {
        let screen = &schematic.screens[reference.screen].screen;
        let Some(SchItem::Symbol(symbol)) = screen.items.iter().find(|item| item.uuid() == reference.symbol) else { continue };
        let Some(lib_symbol) = screen.lib_symbols.get(&symbol.sch_symbol_library_name()) else { continue };
        let key = key_of(&lib_symbol.lib_id);
        lib_symbols.entry(key.clone()).or_insert_with(|| lib_symbol.clone());
        symbol_map.entry(key).or_default().push((reference.screen, symbol.uuid));
    }
    (lib_symbols, symbol_map)
}

fn save_symbol(commit: &mut Commit, doc: DocId, mut symbol: LibSymbol, nickname: &str) {
    symbol.is_derived = false;
    symbol.parent_name.clear();
    symbol.lib_id = LibId { lib_nickname: nickname.to_string(), item_name: symbol.name.clone() };
    let lib = commit.design().lib(doc);
    let replaced = lib.symbol(&symbol.name).cloned();
    let mut promoted = None;
    if let Some(replaced) = replaced.filter(|replaced| !replaced.is_derived) {
        let children: Vec<&LibSymbol> = lib.symbols.iter().filter(|other| other.is_derived && other.parent_name == replaced.name).collect();
        if let Some((first, others)) = children.split_first() {
            let mut root = flatten(lib, first);
            root.lib_id = first.lib_id.clone();
            promoted = Some((root, others.iter().map(|other| other.name.clone()).collect::<Vec<_>>()));
        }
    }
    if let Some((root, others)) = promoted {
        let root_name = root.name.clone();
        let reparented: Vec<LibSymbol> = others
            .iter()
            .filter_map(|name| commit.design().lib(doc).symbol(name).cloned())
            .map(|mut other| {
                other.parent_name = root_name.clone();
                other
            })
            .collect();
        commit.set_library_symbol(doc, &root_name, Some(root));
        for other in reparented {
            commit.set_library_symbol(doc, &other.name.clone(), Some(other));
        }
    }
    commit.set_library_symbol(doc, &symbol.name.clone(), Some(symbol));
}

pub(super) fn update_symbol_links(commit: &mut Commit, screen: usize) -> Result<(), CommandError> {
    let doc = DocId::Screen(screen);
    let symbols: Vec<(usize, String, LibId)> = commit
        .design()
        .screen(doc)
        .items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| match item {
            SchItem::Symbol(symbol) => Some((index, symbol.sch_symbol_library_name(), symbol.lib_id.clone())),
            _ => None,
        })
        .collect();
    let mut linked: BTreeMap<String, LibSymbol> = BTreeMap::new();
    for (_, name, lib_id) in &symbols {
        if linked.contains_key(name) || !lib_id.is_valid() {
            continue;
        }
        if let Some(lib_symbol) = library_symbol(commit, lib_id) {
            linked.insert(name.clone(), lib_symbol);
        }
    }
    let stale: Vec<String> = commit.design().screen(doc).lib_symbols.keys().filter(|name| !linked.contains_key(*name)).cloned().collect();
    for name in stale {
        commit.set_lib_symbol(doc, &name, None)?;
    }
    for (name, lib_symbol) in linked {
        commit.set_lib_symbol(doc, &name, Some(lib_symbol))?;
    }
    for (index, name, _) in symbols {
        let Some(SchItem::Symbol(symbol)) = commit.design().screen(doc).items.get(index) else { continue };
        let mut relinked = symbol.clone();
        relinked.update_pins(commit.design().screen(doc).lib_symbols.get(&name));
        if relinked.pins != symbol.pins {
            let id = symbol.uuid;
            commit.modify(doc, id, |_| {})?;
        }
    }
    Ok(())
}

pub(super) fn library_symbol(commit: &Commit, lib_id: &LibId) -> Option<LibSymbol> {
    let library = commit.design().library_view(&lib_id.lib_nickname).ok()?;
    let mut flat = flatten(&library, library.symbol(&lib_id.item_name)?);
    flat.lib_id = lib_id.clone();
    read_back(&lib_id.format(), flat).ok()
}
