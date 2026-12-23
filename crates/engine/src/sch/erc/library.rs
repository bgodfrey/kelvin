// Port of KiCad 10.0.8 eeschema/erc/erc.cpp (TestLibSymbolIssues, TestFootprintLinkIssues) with CV::testFootprintLink
// of cvpcb/cvpcb.cpp, for the global and project library tables.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::project::env_vars::Environment;
use crate::library::tables::{add_common_settings, configured_rows};
use crate::library::{LibraryKind, LibraryRow};
use crate::project::user_settings_dir;
use crate::sch::common::{LibId, unescape_string};
use crate::sch::field::FieldId;
use crate::sch::legacy_lib::LegacyLibCache;
use crate::sch::screen::SchItem;
use crate::sch::{SymbolLib, parse_symbol_lib};

use super::item::{ErcCode, ErcItem, ItemRef};
use super::{Erc, mismatch};

pub struct Libraries {
    environment: Environment,
    symbols: Vec<LibraryRow>,
    footprints: Vec<LibraryRow>,
    symbol_libs: HashMap<String, Option<SymbolLib>>,
    footprint_libs: HashMap<String, Option<PathBuf>>,
}

impl Libraries {
    pub fn new(project_dir: &Path, has_project: bool) -> Libraries {
        Libraries::with_settings(project_dir, has_project, user_settings_dir().as_deref())
    }

    pub fn with_settings(project_dir: &Path, has_project: bool, settings_dir: Option<&Path>) -> Libraries {
        let mut environment = project_environment(project_dir);
        add_common_settings(&mut environment, settings_dir);
        let rows = |kind| configured_rows(kind, settings_dir, has_project.then_some(project_dir), &environment);
        Libraries {
            symbols: rows(LibraryKind::Symbol),
            footprints: rows(LibraryKind::Footprint),
            symbol_libs: HashMap::new(),
            footprint_libs: HashMap::new(),
            environment,
        }
    }

    fn full_uri(&self, uri: &str) -> String {
        self.environment.expand(uri, true)
    }

    fn symbol_lib(&mut self, nickname: &str, library_type: &str, path: &Path) -> Option<&SymbolLib> {
        if !self.symbol_libs.contains_key(nickname) {
            let lib = match library_type {
                "Legacy" => LegacyLibCache::load(path).ok().map(|cache| cache.symbol_lib()),
                _ => fs::read_to_string(path).ok().and_then(|text| parse_symbol_lib(&text).ok()),
            };
            self.symbol_libs.insert(nickname.to_string(), lib);
        }
        self.symbol_libs[nickname].as_ref()
    }

    fn footprint_lib(&mut self, nickname: &str, path: &Path) -> Option<&Path> {
        if !self.footprint_libs.contains_key(nickname) {
            let dir = Some(path.to_path_buf()).filter(|dir| dir.is_dir());
            self.footprint_libs.insert(nickname.to_string(), dir);
        }
        self.footprint_libs[nickname].as_deref()
    }
}

pub fn project_environment(project_dir: &Path) -> Environment {
    let mut environment = Environment::from_process();
    let display = project_dir.to_string_lossy();
    let display = if cfg!(windows) { display.replace('/', "\\") } else { display.into_owned() };
    environment.set("KIPRJMOD", &display);
    environment
}

enum FootprintLink {
    Found,
    NoLibrary,
    LibraryNotEnabled,
    NoFootprint,
}

impl Erc<'_, '_> {
    pub(super) fn test_lib_symbol_issues(&mut self, libraries: &mut Libraries) {
        let design = self.netlist.design;
        let check_mismatch = self.enabled(ErcCode::LibSymbolMismatch);
        for screen in 0..design.schematic.screens.len() {
            let mut markers = Vec::new();
            for index in self.screen_symbols(screen) {
                let SchItem::Symbol(symbol) = &design.screen(screen).items[index] else { continue };
                let Some(in_schematic) = design.lib_symbol(screen, symbol) else { continue };
                let lib_name = &symbol.lib_id.lib_nickname;
                let symbol_name = &symbol.lib_id.item_name;
                let row = libraries.symbols.iter().find(|row| row.nickname == *lib_name).filter(|row| !row.disabled).cloned();
                let issue = |message: String| Some((ErcCode::LibSymbolIssues, message));
                let found = match row {
                    None => {
                        issue(format!("The current configuration does not include the symbol library '{}'", unescape_string(lib_name)))
                    }
                    Some(row) => {
                        let uri = libraries.full_uri(&row.uri);
                        match libraries.symbol_lib(lib_name, &row.library_type, &row.path) {
                            None => issue(format!("The symbol library '{}' was not found at '{uri}'", unescape_string(lib_name))),
                            Some(lib) => match lib.symbol(symbol_name) {
                                None => issue(format!(
                                    "Symbol '{}' not found in symbol library '{}'",
                                    unescape_string(symbol_name),
                                    unescape_string(lib_name)
                                )),
                                Some(lib_symbol) if check_mismatch => {
                                    let flattened = mismatch::flatten(lib, lib_symbol);
                                    let duplicates = !in_schematic.duplicate_pin_numbers_are_jumpers
                                        && mismatch::has_duplicate_pins(in_schematic);
                                    (!duplicates && !mismatch::matches(&flattened, in_schematic)).then(|| {
                                        let message = format!(
                                            "Symbol '{}' doesn't match copy in library '{}'",
                                            unescape_string(symbol_name),
                                            unescape_string(lib_name)
                                        );
                                        (ErcCode::LibSymbolMismatch, message)
                                    })
                                }
                                Some(_) => None,
                            },
                        }
                    }
                };
                if let Some((code, message)) = found
                    && (code == ErcCode::LibSymbolMismatch || self.enabled(code))
                {
                    markers.push((ErcItem::new(code).item(ItemRef::whole(screen, index)).message(message), symbol.position));
                }
            }
            if crate::backplane::compatible() {
                for &sheet in self.netlist.loaded.hierarchy.iter().filter(|&&sheet| design.sheets[sheet].screen == screen) {
                    for (item, position) in &markers {
                        self.add_marker(item.clone().sheet_specific(sheet).sheets(sheet, None), *position, screen);
                    }
                }
                continue;
            }
            for (item, position) in markers {
                self.add_marker(item, position, screen);
            }
        }
    }

    pub(super) fn test_footprint_link_issues(&mut self, libraries: &mut Libraries) {
        let design = self.netlist.design;
        for &sheet in &self.netlist.loaded.hierarchy {
            let screen = design.sheets[sheet].screen;
            let mut markers = Vec::new();
            for index in self.screen_symbols(screen) {
                let SchItem::Symbol(symbol) = &design.screen(screen).items[index] else { continue };
                let Some(field) = symbol.fields.iter().find(|f| f.id == FieldId::Footprint) else { continue };
                let footprint = design.symbol_field_text(screen, symbol, field, sheet);
                if footprint.is_empty() {
                    continue;
                }
                let id = parse_fixed(&footprint);
                let message = match libraries.test_footprint_link(&id) {
                    FootprintLink::Found => None,
                    FootprintLink::NoLibrary => {
                        Some(format!("The current configuration does not include the footprint library '{}'", id.lib_nickname))
                    }
                    FootprintLink::LibraryNotEnabled => {
                        Some(format!("The footprint library '{}' is not enabled in the current configuration", id.lib_nickname))
                    }
                    FootprintLink::NoFootprint => Some(format!("Footprint '{}' not found in library '{}'", id.item_name, id.lib_nickname)),
                };
                if let Some(message) = message {
                    markers.push((ErcItem::new(ErcCode::FootprintLinkIssues).message(message).item(ItemRef::whole(screen, index)), symbol.position));
                }
            }
            for (item, position) in markers {
                self.add_marker(item, position, screen);
            }
        }
    }
}

impl Erc<'_, '_> {
    pub(super) fn test_footprint_filters(&mut self) {
        let design = self.netlist.design;
        let mut markers = Vec::new();
        for &sheet in &self.netlist.loaded.hierarchy {
            let screen = design.sheets[sheet].screen;
            for index in self.screen_symbols(screen) {
                let symbol = design.symbol(screen, index);
                let Some(lib) = design.lib_symbol(screen, symbol) else { continue };
                if lib.fp_filters.is_empty() {
                    continue;
                }
                let footprint = symbol
                    .fields
                    .iter()
                    .find(|f| f.id == FieldId::Footprint)
                    .map_or(String::new(), |f| design.symbol_field_text(screen, symbol, f, sheet));
                let lower_id = footprint.to_lowercase();
                let item_name = match LibId::parse(&lower_id) {
                    Ok(id) => id.item_name,
                    Err(0) => String::new(),
                    Err(_) => continue,
                };
                let found = lib.fp_filters.iter().any(|filter| {
                    let filter = filter.to_lowercase();
                    if filter.contains(':') { wildcard_match(&lower_id, &filter) } else { wildcard_match(&item_name, &filter) }
                });
                if !found {
                    let filters = lib.fp_filters.iter().map(|f| wx_join_escape(f, ' ')).collect::<Vec<_>>().join(" ");
                    let message = format!("Assigned footprint ({item_name}) doesn't match footprint filters ({filters})");
                    markers.push((ErcItem::new(ErcCode::FootprintFilters).message(message).item(ItemRef::whole(screen, index)), symbol.position));
                }
            }
            for (item, position) in markers.drain(..) {
                self.add_marker(item, position, screen);
            }
        }
    }
}

pub(crate) fn wildcard_match(text: &str, pattern: &str) -> bool {
    let (text, pattern): (Vec<char>, Vec<char>) = (text.chars().collect(), pattern.chars().collect());
    let (mut t, mut p) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == text[t]) {
            t += 1;
            p += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, t));
            p += 1;
        } else if let Some((star_p, star_t)) = star {
            p = star_p + 1;
            t = star_t + 1;
            star = Some((star_p, star_t + 1));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

fn wx_join_escape(item: &str, separator: char) -> String {
    let mut out = String::with_capacity(item.len());
    for c in item.chars() {
        if c == separator || c == '\\' {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

impl Libraries {
    fn test_footprint_link(&mut self, id: &LibId) -> FootprintLink {
        let Some(row) = self.footprints.iter().find(|row| row.nickname == id.lib_nickname).cloned() else {
            return FootprintLink::NoLibrary;
        };
        let Some(dir) = self.footprint_lib(&id.lib_nickname, &row.path) else { return FootprintLink::NoLibrary };
        if row.disabled {
            return FootprintLink::LibraryNotEnabled;
        }
        if dir.join(format!("{}.kicad_mod", id.item_name)).is_file() { FootprintLink::Found } else { FootprintLink::NoFootprint }
    }
}

fn parse_fixed(text: &str) -> LibId {
    let (nickname, item) = text.split_once(':').unwrap_or(("", text));
    let legal = |c: char| !matches!(c, ':' | '\t' | '\n' | '\r' | '\\' | '<' | '>' | '"');
    let item_name = item.chars().map(|c| if legal(c) { c } else { '_' }).collect();
    LibId { lib_nickname: nickname.to_string(), item_name }
}

pub enum SymbolLookup {
    NoRow,
    Disabled,
    Missing,
    Found(crate::sch::lib_symbol::LibSymbol),
}

impl Libraries {
    pub fn find_symbol(&mut self, nickname: &str, symbol_name: &str) -> SymbolLookup {
        let Some(row) = self.symbols.iter().find(|row| row.nickname == nickname).cloned() else { return SymbolLookup::NoRow };
        if row.disabled {
            return SymbolLookup::Disabled;
        }
        match self.symbol_lib(nickname, &row.library_type, &row.path) {
            None => SymbolLookup::Missing,
            Some(lib) => lib.symbol(symbol_name).map_or(SymbolLookup::Missing, |symbol| SymbolLookup::Found(mismatch::flatten(lib, symbol))),
        }
    }
}
