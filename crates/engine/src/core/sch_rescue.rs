// Port of KiCad 10.0.8 eeschema/project_rescue.cpp (RESCUE_SYMBOL_LIB_TABLE_CANDIDATE, SYMBOL_LIB_TABLE_RESCUER, RESCUER::RescueProject)
// and eeschema/lib_symbol.cpp (LIB_SYMBOL::PinsConflictWith).

use crate::core::{Effect, ReadScope};
use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::font::strings::{EscapeContext, escape_string};
use crate::kiid::Kiid;
use crate::library::LibraryKind;
use crate::sch::SymbolLib;
use crate::sch::common::{LibId, unescape_string};
use crate::sch::field::FieldId;
use crate::sch::legacy_lib::LegacyLibCache;
use crate::sch::lib_symbol::{LibItem, LibSymbol, Pin};
use crate::sch::screen::SchItem;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::queries::QueryDef;
use super::design::{Design, DocId, Item};
use super::sch_change_symbols::append_lib_symbol;
use super::sch_create::{flatten, library_symbol};
use super::sch_rescue_legacy as legacy;
use crate::project::project_file::ProjectFile;
use super::{CommandError, Engine};

pub(super) const PROJECT_RESCUE_SYMBOLS: CommandDef = CommandDef {
    name: "project.rescue_symbols",
    effects: &[Effect::StagesFiles, Effect::ContactsLibraryServer],
    title: "Rescue symbols",
    description: "Finds the symbols of the schematic whose symbol differs from the symbol of its library or whose library lacks it, \
                  where the cache library of the project (<project>-cache.lib, the legacy cache of KiCad 5) holds a symbol of that name, \
                  and copies them into the rescue library <project>-rescue.kicad_sym with the library nickname <project>-rescue, as \
                  KiCad's Rescue Symbols does with all candidates ticked. The rescue library is created and added to the project's \
                  symbol library table when it is not there; the symbols that use a rescued symbol take the new library id. \
                  The query project.rescue_candidates lists the candidates. With symbols only the candidates of those library ids are rescued.",
    args: &[ArgDef::new("symbols", ArgKind::Texts, "The library ids of the candidates to rescue; without it, all of them.")],
    kicad_actions: &["eeschema.EditorControl.rescueSymbols"],
    run: project_rescue_symbols,
};

pub(super) struct Candidate {
    pub requested: LibId,
    pub new_id: LibId,
    pub cache: Option<LibSymbol>,
    pub lib: Option<LibSymbol>,
    pub renamed: bool,
}

impl Candidate {
    fn description(&self) -> String {
        if self.renamed {
            return format!("Rename {} to {}", unescape_string(&self.requested.item_name), unescape_string(&self.new_id.item_name));
        }
        match (&self.cache, &self.lib) {
            (None, None) => format!("Cannot rescue symbol {} which is not available in any library or the cache.", unescape_string(&self.requested.item_name)),
            (Some(_), None) => format!(
                "Rescue symbol {} found only in cache library to {}.",
                unescape_string(&self.requested.format()),
                unescape_string(&self.new_id.format())
            ),
            _ => format!("Rescue modified symbol {} to {}", unescape_string(&self.requested.format()), unescape_string(&self.new_id.format())),
        }
    }
}

fn pins(symbol: &LibSymbol) -> impl Iterator<Item = &Pin> {
    symbol.items.iter().filter_map(|item| match item {
        LibItem::Pin(pin) => Some(pin),
        _ => None,
    })
}

pub(super) fn pins_conflict_with(symbol: &LibSymbol, other: &LibSymbol) -> bool {
    pins(symbol).any(|pin| {
        !pins(other).any(|candidate| {
            pin.unit == candidate.unit
                && pin.body_style == candidate.body_style
                && pin.position == candidate.position
                && pin.number == candidate.number
                && pin.name == candidate.name
                && pin.kind == candidate.kind
                && pin.orientation == candidate.orientation
        })
    })
}

fn has_illegal_chars(name: &str) -> bool {
    LibId::fix_illegal_chars(name) != name
}

fn root_symbol(library: &SymbolLib, symbol: &LibSymbol) -> Option<LibSymbol> {
    let mut current = symbol;
    let mut seen = vec![current.name.as_str()];
    while current.is_derived {
        current = library.symbol(&current.parent_name)?;
        if seen.contains(&current.name.as_str()) {
            return None;
        }
        seen.push(current.name.as_str());
    }
    Some(flatten(library, current))
}

fn library_match(design: &Design, id: &LibId) -> Option<LibSymbol> {
    let library = design.symbol_library(&id.lib_nickname).ok()?;
    let symbol = library.lib.symbol(&id.item_name)?;
    if symbol.is_derived {
        let root = root_symbol(&library.lib, symbol)?;
        let mut renamed = library_symbol(design, &LibId { lib_nickname: id.lib_nickname.clone(), item_name: root.name.clone() }).ok()?;
        renamed.lib_id = id.clone();
        return Some(renamed);
    }
    library_symbol(design, id).ok()
}

fn project_stem(design: &Design) -> String {
    let schematic = design.schematic();
    let root = &schematic.screens[schematic.top_levels[0].screen].file;
    root.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default()
}

fn find_candidates(design: &Design, file: Option<&ProjectFile>) -> Vec<Candidate> {
    if legacy::has_no_fully_defined_lib_ids(design) {
        let libs = legacy::load_legacy_libs(design, file);
        return legacy::find_candidates(design, &libs);
    }
    let schematic = design.schematic();
    let mut ids: Vec<LibId> = schematic
        .screens
        .iter()
        .flat_map(|loaded| loaded.screen.items.iter())
        .filter_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol.lib_id.clone()),
            _ => None,
        })
        .collect();
    ids.sort();
    ids.dedup();
    let stem = project_stem(design);
    let cache_file = schematic.screens[schematic.top_levels[0].screen].file.with_file_name(format!("{stem}-cache.lib"));
    let cache = LegacyLibCache::load(&cache_file).ok().map(|cache| cache.symbol_lib());
    let cached = |name: &str| cache.as_ref().and_then(|library| library.symbol(name).map(|symbol| flatten(library, symbol)));
    let mut found: BTreeMap<LibId, Candidate> = BTreeMap::new();
    for id in ids {
        let mut cache_match = cached(&id.format());
        if cache_match.is_none() {
            cache_match = cached(&format!("{}-{}", id.lib_nickname, id.item_name));
        }
        let lib_match = library_match(design, &id);
        if cache_match.is_none() && lib_match.is_none() {
            continue;
        }
        if !has_illegal_chars(&id.item_name) {
            if let (Some(cache), Some(lib)) = (&cache_match, &lib_match)
                && !pins_conflict_with(cache, lib)
            {
                continue;
            }
            if cache_match.is_none() && lib_match.is_some() {
                continue;
            }
        }
        let new_name = escape_string(&id.item_name, EscapeContext::LibId);
        let new_id = LibId { lib_nickname: format!("{stem}-rescue"), item_name: format!("{new_name}-{}", id.lib_nickname) };
        found.insert(id.clone(), Candidate { requested: id, new_id, cache: cache_match, lib: lib_match, renamed: false });
    }
    found.into_values().collect()
}

fn rescue_library(commit: &mut Commit, nickname: &str, file: PathBuf) -> Result<DocId, CommandError> {
    if commit.design().library_manager.row(LibraryKind::Symbol, nickname).is_ok() {
        return commit.open_library(nickname);
    }
    let Some(project) = commit.project() else {
        return Err(CommandError::Refused("the rescue library goes into the project's library table; open a project".to_string()));
    };
    let table = project.path.with_file_name("sym-lib-table");
    let lib = SymbolLib { version: crate::backplane::symbol_lib_file_version(), generator_version: crate::backplane::generator_version().to_string(), symbols: Vec::new(), kicad11: None };
    Ok(commit.new_library(nickname, file, lib, Some(table)))
}

pub(super) const RESCUE_CANDIDATES: QueryDef = QueryDef {
    name: "project.rescue_candidates",
    effects: &[Effect::ContactsLibraryServer],
    scope: ReadScope::Schematic,
    title: "Symbols that Rescue Symbols offers",
    description: "Lists the candidates of Rescue Symbols, the list of KiCad's Project Rescue Helper: for each the library id of                   the symbol (symbol), the library id that it gets in the rescue library (new_symbol) and the action text.",
    args: &[],
    run: rescue_candidates,
};

fn rescue_candidates(engine: &Engine, _: &Args) -> Result<Value, CommandError> {
    let candidates: Vec<Value> = find_candidates(engine.design(), engine.project.as_ref().map(|project| &project.file))
        .iter()
        .map(|candidate| json!({ "symbol": candidate.requested.format(), "new_symbol": candidate.new_id.format(), "action": candidate.description(), "instances": instances(engine.design(), &candidate.requested) }))
        .collect();
    Ok(json!({ "candidates": candidates }))
}

fn instances(design: &Design, requested: &LibId) -> Vec<Value> {
    let text = |symbol: &crate::sch::symbol::Symbol, id: FieldId| symbol.fields.iter().find(|field| field.id == id).map(|field| field.text.text.clone()).unwrap_or_default();
    design
        .schematic()
        .screens
        .iter()
        .flat_map(|loaded| loaded.screen.items.iter())
        .filter_map(|item| match item {
            SchItem::Symbol(symbol) if symbol.lib_id == *requested => {
                let reference = symbol.instances.first().map(|instance| instance.reference.clone()).filter(|reference| !reference.is_empty()).unwrap_or_else(|| text(symbol, FieldId::Reference));
                Some(json!({ "reference": reference, "value": text(symbol, FieldId::Value) }))
            }
            _ => None,
        })
        .collect()
}

pub(super) struct Relink {
    pub doc: DocId,
    pub id: Kiid,
    pub lib_id: LibId,
    pub entry: LibSymbol,
}

pub(super) fn relink_symbols(commit: &mut Commit, changes: Vec<Relink>) -> Result<(), CommandError> {
    for Relink { doc, id, lib_id, entry } in changes {
        let Some(mut symbol) = commit.design().sch_symbol(doc, id).cloned() else { continue };
        symbol.lib_id = lib_id;
        symbol.lib_name.clear();
        let entry = append_lib_symbol(commit, doc, &mut symbol, entry)?;
        symbol.update_pins(Some(&entry));
        commit.modify(doc, id, |item| *item = Item::Sch(SchItem::Symbol(symbol)))?;
    }
    Ok(())
}

fn project_rescue_symbols(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let wanted = args.opt_texts("symbols");
    let candidates: Vec<Candidate> = find_candidates(commit.design(), commit.project_file().ok())
        .into_iter()
        .filter(|candidate| wanted.as_ref().is_none_or(|names| names.contains(&candidate.requested.format())))
        .collect();
    if candidates.is_empty() {
        commit.output(json!({ "rescued": 0, "messages": [{ "severity": "info", "message": "No symbols were rescued." }] }));
        return Ok(());
    }
    if legacy::has_no_fully_defined_lib_ids(commit.design()) {
        let libs = legacy::load_legacy_libs(commit.design(), commit.project_file().ok());
        legacy::rescue(commit, &candidates, libs)?;
        commit.output(json!({ "rescued": candidates.len(), "messages": [] }));
        return Ok(());
    }
    let schematic = commit.design().schematic();
    let nickname = format!("{}-rescue", project_stem(commit.design()));
    let file = schematic.screens[schematic.top_levels[0].screen].file.with_file_name(format!("{nickname}.kicad_sym"));
    let library = rescue_library(commit, &nickname, file)?;
    let mut changed: Vec<Relink> = Vec::new();
    for candidate in &candidates {
        let Some(source) = candidate.cache.as_ref().or(candidate.lib.as_ref()) else { continue };
        let mut entry = source.clone();
        entry.name = candidate.new_id.item_name.clone();
        entry.lib_id = LibId { lib_nickname: String::new(), item_name: entry.name.clone() };
        commit.set_library_symbol(library, &entry.name, Some(entry.clone()));
        let mut cached = source.clone();
        cached.name = candidate.new_id.format();
        cached.lib_id = candidate.new_id.clone();
        for (screen, loaded) in commit.design().schematic().screens.iter().enumerate() {
            for item in &loaded.screen.items {
                if let SchItem::Symbol(symbol) = item
                    && symbol.lib_id == candidate.requested
                {
                    changed.push(Relink { doc: DocId::Screen(screen), id: symbol.uuid, lib_id: candidate.new_id.clone(), entry: cached.clone() });
                }
            }
        }
    }
    relink_symbols(commit, changed)?;
    commit.output(json!({ "rescued": candidates.len(), "messages": [] }));
    Ok(())
}
