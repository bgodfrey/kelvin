// Port of KiCad 10.0.8 eeschema/project_rescue.cpp (RESCUE_CASE_CANDIDATE, RESCUE_CACHE_CANDIDATE, RESCUER::RemoveDuplicates,
// LEGACY_RESCUER) and eeschema/libraries/legacy_symbol_library.cpp (LEGACY_SYMBOL_LIBS::LoadAllLibraries, FindLibSymbol,
// FindLibraryNearEntries, CacheName) and eeschema/sch_screen.cpp (SCH_SCREENS::HasNoFullyDefinedLibIds).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::design_block::FileOp;
use crate::kiid::Kiid;
use crate::project::project_file::ProjectFile;
use crate::sch::SymbolLib;
use crate::sch::common::LibId;
use crate::sch::legacy_lib::{LegacyLibCache, write_library};
use crate::sch::lib_symbol::LibSymbol;
use crate::sch::screen::SchItem;

use super::commit::Commit;
use super::design::{Design, DocId, Item};
use super::sch_change_symbols::append_lib_symbol;
use super::sch_create::flatten;
use super::sch_rescue::{Candidate, pins_conflict_with};
use super::CommandError;

pub(super) struct LegacyLib {
    pub name: String,
    pub file: PathBuf,
    pub lib: SymbolLib,
    pub is_cache: bool,
}

fn root_file(design: &Design) -> &Path {
    let schematic = design.schematic();
    &schematic.screens[schematic.top_levels[0].screen].file
}

pub(super) fn rescue_library_name(design: &Design) -> String {
    root_file(design).file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default()
}

pub(super) fn legacy_lib_names(file: &ProjectFile) -> Vec<String> {
    file.get("schematic.legacy_lib_list").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

pub(super) fn load_legacy_libs(design: &Design, file: Option<&ProjectFile>) -> Vec<LegacyLib> {
    let project_dir = design.dir.as_path();
    let directories: Vec<PathBuf> = file
        .and_then(|file| file.get("schematic.legacy_lib_dir"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .split(';')
        .filter(|directory| !directory.is_empty())
        .map(|directory| project_dir.join(directory))
        .collect();
    let mut libs: Vec<LegacyLib> = Vec::new();
    for name in file.map(legacy_lib_names).unwrap_or_default() {
        let found = std::iter::once(project_dir.to_path_buf()).chain(directories.iter().cloned()).map(|directory| directory.join(format!("{name}.lib"))).find(|path| path.is_file());
        let Some(found) = found else { continue };
        let Ok(cache) = LegacyLibCache::load(&found) else { continue };
        libs.push(LegacyLib { name, file: found, lib: cache.symbol_lib(), is_cache: false });
    }
    let root = root_file(design);
    let stem = rescue_library_name(design);
    let directory = root.parent().unwrap_or(project_dir);
    let cache_file = [format!("{stem}-cache.lib"), format!("{stem}.cache.lib")].into_iter().map(|name| directory.join(name)).find(|path| path.is_file());
    if let Some(cache_file) = cache_file
        && let Ok(cache) = LegacyLibCache::load(&cache_file)
    {
        let name = cache_file.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        libs.push(LegacyLib { name, file: cache_file, lib: cache.symbol_lib(), is_cache: true });
    }
    libs
}

pub(super) fn has_no_fully_defined_lib_ids(design: &Design) -> bool {
    let mut has_symbols = false;
    for loaded in &design.schematic().screens {
        for item in &loaded.screen.items {
            if let SchItem::Symbol(symbol) = item {
                has_symbols = true;
                if !symbol.lib_id.lib_nickname.is_empty() {
                    return false;
                }
            }
        }
    }
    has_symbols
}

fn find_symbol(libs: &[LegacyLib], name: &str, cached: bool) -> Option<LibSymbol> {
    libs.iter().filter(|lib| lib.is_cache == cached).find_map(|lib| lib.lib.symbol(name).map(|symbol| flatten(&lib.lib, symbol)))
}

fn requested_names(design: &Design) -> BTreeSet<String> {
    design
        .schematic()
        .screens
        .iter()
        .flat_map(|loaded| loaded.screen.items.iter())
        .filter_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol.lib_id.item_name.clone()),
            _ => None,
        })
        .collect()
}

pub(super) fn find_candidates(design: &Design, libs: &[LegacyLib]) -> Vec<Candidate> {
    let names = requested_names(design);
    let mut by_case: BTreeMap<String, Candidate> = BTreeMap::new();
    for name in &names {
        if libs.iter().any(|lib| lib.lib.symbol(name).is_some()) {
            continue;
        }
        let wanted = name.to_lowercase();
        let near = libs.iter().find_map(|lib| lib.lib.symbols.iter().find(|symbol| symbol.name.to_lowercase() == wanted).map(|symbol| flatten(&lib.lib, symbol)));
        let Some(near) = near else { continue };
        let requested = LibId { lib_nickname: String::new(), item_name: name.clone() };
        let new_id = LibId { lib_nickname: String::new(), item_name: near.name.clone() };
        by_case.insert(name.clone(), Candidate { requested, new_id, cache: None, lib: Some(near), renamed: true });
    }
    let mut by_cache: BTreeMap<String, Candidate> = BTreeMap::new();
    for name in &names {
        let cache = find_symbol(libs, name, true);
        let lib = find_symbol(libs, name, false);
        if let (Some(cache), Some(lib)) = (&cache, &lib)
            && !pins_conflict_with(cache, lib)
        {
            continue;
        }
        if cache.is_none() && lib.is_some() {
            continue;
        }
        let id = LibId { lib_nickname: String::new(), item_name: name.clone() };
        by_cache.insert(name.clone(), Candidate { requested: id.clone(), new_id: id, cache, lib, renamed: false });
    }
    let mut seen: BTreeSet<String> = BTreeSet::new();
    by_case.into_values().chain(by_cache.into_values()).filter(|candidate| seen.insert(candidate.requested.item_name.clone())).collect()
}

pub(super) fn rescue(commit: &mut Commit, candidates: &[Candidate], libs: Vec<LegacyLib>) -> Result<Vec<LegacyLib>, CommandError> {
    let design = commit.design();
    let nickname = format!("{}-rescue", rescue_library_name(design));
    let file = root_file(design).with_file_name(format!("{nickname}.lib"));
    let mut rescue = SymbolLib { version: crate::backplane::symbol_lib_file_version(), generator_version: String::new(), symbols: Vec::new(), kicad11: None };
    if let Some(existing) = libs.iter().find(|lib| lib.name == nickname) {
        rescue.symbols = existing.lib.symbols.iter().map(|symbol| flatten(&existing.lib, symbol)).collect();
    }
    let mut changed: Vec<(usize, Kiid, LibId, LibSymbol)> = Vec::new();
    for candidate in candidates {
        let Some(source) = candidate.cache.as_ref().or(candidate.lib.as_ref()) else { continue };
        let mut entry = source.clone();
        entry.name = candidate.new_id.item_name.clone();
        entry.lib_id = candidate.new_id.clone();
        rescue.symbols.retain(|symbol| symbol.name != entry.name);
        rescue.symbols.push(entry.clone());
        for (screen, loaded) in commit.design().schematic().screens.iter().enumerate() {
            for item in &loaded.screen.items {
                if let SchItem::Symbol(symbol) = item
                    && symbol.lib_id.item_name == candidate.requested.item_name
                {
                    changed.push((screen, symbol.uuid, candidate.new_id.clone(), entry.clone()));
                }
            }
        }
    }
    for (screen, id, new_id, entry) in changed {
        let doc = DocId::Screen(screen);
        let Some(mut symbol) = commit.design().screen(doc).items.iter().find_map(|item| match item {
            SchItem::Symbol(symbol) if symbol.uuid == id => Some(symbol.clone()),
            _ => None,
        }) else {
            continue;
        };
        symbol.lib_id = new_id;
        symbol.lib_name.clear();
        let entry = append_lib_symbol(commit, doc, &mut symbol, entry)?;
        symbol.update_pins(Some(&entry));
        commit.modify(doc, id, |item| *item = Item::Sch(SchItem::Symbol(symbol)))?;
    }
    commit.stage_files(vec![FileOp::WriteText { path: file.clone(), text: write_library(&rescue) }]);
    let mut names: Vec<String> = legacy_lib_names(commit.project_file()?);
    names.retain(|name| *name != nickname);
    names.insert(0, nickname.clone());
    commit.edit_project(|project| {
        project.set("schematic.legacy_lib_list", json!(names));
        Ok(())
    })?;
    let mut libs: Vec<LegacyLib> = libs.into_iter().filter(|lib| lib.name != nickname).collect();
    libs.insert(0, LegacyLib { name: nickname, file, lib: rescue, is_cache: false });
    Ok(libs)
}
