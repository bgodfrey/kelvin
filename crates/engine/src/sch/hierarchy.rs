// Port of KiCad 10.0.8 eeschema/sch_io/kicad_sexpr/sch_io_kicad_sexpr.cpp (LoadSchematicFile, loadHierarchy) and
// eeschema/sch_sheet_path.cpp (BuildSheetList, TestForRecursion, SortByPageNumbers, ComparePageNum, GetOrdinalPath).

use crate::kicad11::Unseen;
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::path::{Component, Path, PathBuf};

use rayon::prelude::*;

use crate::kiid::Kiid;

use super::common::KiidPath;
use crate::pcb::embedded::EmbeddedFiles;
use super::lib_symbol::str_num_cmp;
use super::eeschema_helpers::same_file;
use super::sch_read::{fixup_embedded_data, parse_root_sheet, parse_sub_sheet};
use super::sch_write::SaveContext;
use super::screen::{LoadFailure, SchItem, Screen};
use super::sheet::Sheet;
use super::SchError;

#[derive(Debug)]
pub enum LoadError {
    Io { file: PathBuf, error: std::io::Error },
    Parse { file: PathBuf, error: SchError },
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::Io { file, error } => write!(f, "{}: {error}", file.display()),
            LoadError::Parse { file, error } => write!(f, "{}: {error}", file.display()),
        }
    }
}

impl std::error::Error for LoadError {}

#[derive(Debug, Clone)]
pub struct LoadedScreen {
    pub file: PathBuf,
    pub screen: crate::pcb::shared::Shared<Screen>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SheetPath {
    pub path: KiidPath,
    pub screen: usize,
    pub page_number: String,
    pub virtual_page_number: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TopLevel {
    pub screen: usize,
    pub uuid: Kiid,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TopLevelSheetInfo {
    pub file_name: String,
    pub name: String,
    pub uuid: Kiid,
}

#[derive(Debug, Clone)]
pub struct Schematic {
    pub screens: Vec<LoadedScreen>,
    pub top_levels: Vec<TopLevel>,
    pub sheet_screens: Vec<Vec<usize>>,
    pub hierarchy: Vec<SheetPath>,
    pub project_name: String,
    pub embedded_fonts: bool,
    pub embedded_files: EmbeddedFiles,
    pub errors: Vec<String>,
    pub variants: super::variants::SchematicVariants,
    pub bus_aliases: Vec<super::items::BusAlias>,
}

impl Schematic {
    pub fn save_context(&self, screen: usize) -> SaveContext {
        let top_level_sheet = self.top_levels.iter().any(|top| top.screen == screen);
        SaveContext {
            ordinal_path: self.hierarchy.iter().find(|path| path.screen == screen).map(|path| path.path.clone()),
            current_project_keys: self.top_levels.iter().map(|top| top.uuid).collect(),
            project_name: self.project_name.clone(),
            sheet_paths: self.hierarchy.iter().map(|path| path.path.clone()).collect(),
            root_page: if top_level_sheet { self.screens[screen].screen.root_page.clone() } else { None },
            embedded: (self.top_levels[0].screen == screen).then(|| (self.embedded_fonts, self.embedded_files.clone())),
            clipboard: None,
        }
    }

    pub fn kept_from_writing(&self, target: &Path) -> Option<String> {
        let mut failures = self.screens.iter().filter_map(|loaded| loaded.screen.load_error.as_ref()).peekable();
        failures.peek()?;
        let target = target.canonicalize().ok()?;
        let failure = failures.find(|failure| failure.file.canonicalize().is_ok_and(|file| same_file(&file, &target)))?;
        Some(format!(
            "{}. Kelvin did not write over this file: it did not load completely, and a save would lose the rest. Fix the file and open it again, or use Save As to write what was loaded under another name.",
            failure.error.trim_end_matches('.')
        ))
    }

    pub fn sheet_count(&self) -> usize {
        self.hierarchy.len()
    }

    pub fn refresh_hierarchy(&mut self) {
        self.hierarchy = build_sheet_list(self);
    }

    pub fn sheet_file(&self, parent: usize, sheet: &Sheet) -> PathBuf {
        let directory = self.screens[parent].file.parent().map(Path::to_path_buf).unwrap_or_default();
        let file_name = PathBuf::from(sheet.file_name());
        normalize(&if file_name.is_absolute() { file_name } else { directory.join(file_name) })
    }
}

pub fn project_top_level_sheets(project_json: &str, project_dir: &Path, project_name: &str) -> Vec<TopLevelSheetInfo> {
    let json: serde_json::Value = serde_json::from_str(project_json).unwrap_or_default();
    let text = |entry: &serde_json::Value, key: &str| entry.get(key).and_then(|v| v.as_str()).unwrap_or_default().to_string();
    let mut sheets: Vec<TopLevelSheetInfo> = json
        .pointer("/schematic/top_level_sheets")
        .and_then(|list| list.as_array())
        .map(|list| {
            list.iter()
                .filter(|entry| entry.is_object())
                .map(|entry| TopLevelSheetInfo {
                    file_name: text(entry, "filename"),
                    name: text(entry, "name"),
                    uuid: entry.get("uuid").and_then(|v| v.as_str()).map_or(Kiid::NIL, super::common::kiid_from_string),
                })
                .collect()
        })
        .unwrap_or_default();
    if !json.pointer("/meta/version").is_some_and(|version| version.is_i64() || version.is_u64()) {
        return sheets;
    }
    let default_file = format!("{project_name}.kicad_sch");
    if sheets.is_empty() {
        sheets.push(TopLevelSheetInfo { file_name: default_file.clone(), name: project_name.to_string(), uuid: Kiid::NIL });
    }
    for sheet in &mut sheets {
        if !project_dir.join(&sheet.file_name).exists() && project_dir.join(&default_file).exists() {
            sheet.file_name = default_file.clone();
            sheet.name = project_name.to_string();
        }
    }
    sheets
}

pub fn load_schematic(root_file: &Path, project_name: &str) -> Result<Schematic, LoadError> {
    load_top_level_sheets(&[(root_file.to_path_buf(), Kiid::NIL)], project_name)
}

pub fn load_top_level_sheets(files: &[(PathBuf, Kiid)], project_name: &str) -> Result<Schematic, LoadError> {
    load_top_level_sheets_with(files, project_name, true)
}

fn load_top_level_sheets_with(files: &[(PathBuf, Kiid)], project_name: &str, prefetch: bool) -> Result<Schematic, LoadError> {
    load_sheets(files, project_name, prefetch, &BTreeMap::new())
}

pub(crate) fn load_sheets(files: &[(PathBuf, Kiid)], project_name: &str, prefetch: bool, draft: &BTreeMap<PathBuf, Vec<u8>>) -> Result<Schematic, LoadError> {
    let mut schematic = Schematic {
        screens: Vec::new(),
        top_levels: Vec::new(),
        sheet_screens: Vec::new(),
        hierarchy: Vec::new(),
        project_name: project_name.to_string(),
        embedded_fonts: false,
        embedded_files: EmbeddedFiles::default(),
        errors: Vec::new(),
        variants: Default::default(),
        bus_aliases: Vec::new(),
    };
    for (file, uuid) in files {
        let file = normalize(&std::path::absolute(file).map_err(|error| LoadError::Io { file: file.clone(), error })?);
        let index = match schematic.screens.iter().position(|loaded| loaded.file == file) {
            Some(existing) => existing,
            None => {
                let legacy = is_legacy_file(&file);
                let reader = if legacy { Reader::Legacy { root_uuid: None } } else { Reader::SExpr { root: true } };
                let mut screen = read_screen(&file, reader, draft.get(&file))?;
                schematic.errors.extend(screen.load_error.as_ref().map(|failure| failure.error.clone()));
                move_to_schematic(&mut schematic, &mut screen);
                fixup_embedded_data(&mut screen, &schematic.embedded_files);
                let legacy_root = legacy.then_some(screen.uuid);
                let index = push_screen(&mut schematic, file, screen);
                let mut prefetched = if prefetch {
                    prefetch_descendants(&schematic, index, legacy_root)
                } else {
                    draft.iter().filter(|(path, _)| path.extension().is_some_and(|e| e == "kicad_sch") && **path != schematic.screens[index].file)
                        .map(|(path, bytes)| (path.clone(), read_screen(path, Reader::SExpr { root: false }, Some(bytes)))).collect()
                };
                load_children_with(&mut schematic, index, &mut vec![index], legacy_root, &mut prefetched);
                index
            }
        };
        let uuid = if *uuid == Kiid::NIL { schematic.screens[index].screen.uuid } else { *uuid };
        schematic.top_levels.push(TopLevel { screen: index, uuid });
    }
    schematic.hierarchy = build_sheet_list(&schematic);
    Ok(schematic)
}

fn move_to_schematic(schematic: &mut Schematic, screen: &mut Screen) {
    for alias in std::mem::take(&mut screen.bus_aliases) {
        super::bus_aliases::add_bus_alias(&mut schematic.bus_aliases, alias);
    }
    if let Some(fonts) = screen.embedded_fonts {
        schematic.embedded_fonts = fonts;
    }
    for (name, file) in &screen.embedded_files {
        schematic.embedded_files.insert(name.clone(), file.clone());
    }
}

type Prefetched = HashMap<PathBuf, Result<Screen, LoadError>>;

fn sheet_files(screen: &Screen, file: &Path, legacy_root: Option<Kiid>) -> Vec<PathBuf> {
    let directory = file.parent().map(Path::to_path_buf).unwrap_or_default();
    screen
        .sheets()
        .map(|sheet| {
            let mut file = sheet_path(&directory, sheet.file_name());
            if legacy_root.is_some() {
                file.set_extension("sch");
            }
            file
        })
        .collect()
}

fn sheet_path(directory: &Path, file_name: &str) -> PathBuf {
    let resolved = |name: &str| {
        let name = Path::new(name);
        normalize(&if name.is_absolute() { name.to_path_buf() } else { directory.join(name) })
    };
    let last = file_name.rsplit(['/', '\\']).next().unwrap_or_default();
    if !matches!(last, "" | "." | "..") {
        return resolved(file_name);
    }
    let mut file = resolved(&file_name[..file_name.len() - last.len()]).into_os_string();
    file.push(std::path::MAIN_SEPARATOR_STR);
    file.push(last);
    PathBuf::from(file)
}

pub fn full_name(file: &Path) -> String {
    file.to_string_lossy().rsplit(['/', std::path::MAIN_SEPARATOR]).next().unwrap_or_default().to_string()
}

pub(crate) fn load_children(schematic: &mut Schematic, parent: usize, ancestors: &mut Vec<usize>, legacy_root: Option<Kiid>) {
    let mut prefetched = prefetch_descendants(schematic, parent, legacy_root);
    load_children_with(schematic, parent, ancestors, legacy_root, &mut prefetched);
}

fn load_children_with(schematic: &mut Schematic, parent: usize, ancestors: &mut Vec<usize>, legacy_root: Option<Kiid>, prefetched: &mut Prefetched) {
    let files = sheet_files(&schematic.screens[parent].screen, &schematic.screens[parent].file, legacy_root);
    for file in files {
        if ancestors.iter().any(|&a| schematic.screens[a].file.as_os_str() == file.as_os_str()) {
            schematic.errors.push(format!(
                "Could not load sheet '{}' because it already appears as a direct ancestor in the schematic hierarchy.",
                file.display()
            ));
            let index = push_screen(schematic, PathBuf::new(), Screen::new());
            schematic.sheet_screens[parent].push(index);
            continue;
        }
        if let Some(existing) = schematic.screens.iter().position(|loaded| loaded.file.as_os_str() == file.as_os_str()) {
            schematic.sheet_screens[parent].push(existing);
            continue;
        }
        let reader = match legacy_root {
            Some(root_uuid) => Reader::Legacy { root_uuid: Some(root_uuid) },
            None => Reader::SExpr { root: false },
        };
        let read = prefetched.remove(&file).unwrap_or_else(|| read_screen(&file, reader, None));
        let screen = match read {
            Ok(mut screen) => {
                schematic.errors.extend(screen.load_error.as_ref().map(|failure| failure.error.clone()));
                move_to_schematic(schematic, &mut screen);
                fixup_embedded_data(&mut screen, &schematic.embedded_files);
                screen
            }
            Err(error) => {
                schematic.errors.push(error.to_string());
                let mut screen = Screen::new();
                if !matches!(&error, LoadError::Io { error, .. } if error.kind() == std::io::ErrorKind::NotFound) {
                    screen.load_error = Some(LoadFailure { file: file.clone(), error: error.to_string() });
                }
                screen
            }
        };
        let index = push_screen(schematic, file, screen);
        schematic.sheet_screens[parent].push(index);
        ancestors.push(index);
        load_children_with(schematic, index, ancestors, legacy_root, prefetched);
        ancestors.pop();
    }
}

fn prefetch_descendants(schematic: &Schematic, parent: usize, legacy_root: Option<Kiid>) -> Prefetched {
    let mut prefetched = Prefetched::new();
    if legacy_root.is_some() {
        return prefetched;
    }
    let mut seen: HashSet<PathBuf> = schematic.screens.iter().map(|loaded| loaded.file.clone()).collect();
    let mut level = sheet_files(&schematic.screens[parent].screen, &schematic.screens[parent].file, None);
    while !level.is_empty() {
        level.retain(|file| seen.insert(file.clone()));
        let read: Vec<(PathBuf, Result<Screen, LoadError>)> =
            level.into_par_iter().map(|file| (file.clone(), read_screen(&file, Reader::SExpr { root: false }, None))).collect();
        level = read.iter().filter_map(|(file, screen)| screen.as_ref().ok().map(|screen| sheet_files(screen, file, None))).flatten().collect();
        prefetched.extend(read);
    }
    prefetched
}

fn is_legacy_file(file: &Path) -> bool {
    if file.to_string_lossy().ends_with("kicad_sch") {
        return false;
    }
    let Ok(bytes) = std::fs::read(file) else { return false };
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(256)]).into_owned();
    head.lines().map(str::trim_start).find(|line| !line.is_empty()).is_some_and(|line| line.starts_with("EESchema"))
}

enum Reader {
    SExpr { root: bool },
    Legacy { root_uuid: Option<Kiid> },
}

fn read_screen(file: &Path, reader: Reader, draft: Option<&Vec<u8>>) -> Result<Screen, LoadError> {
    let io = |error| LoadError::Io { file: file.to_path_buf(), error };
    let parse = |error| LoadError::Parse { file: file.to_path_buf(), error };
    let partial = |mut screen: Screen, error: SchError| {
        screen.load_error = Some(LoadFailure { file: file.to_path_buf(), error: parse(error).to_string() });
        screen
    };
    let text = || match draft {
        Some(bytes) => String::from_utf8(bytes.clone()).map_err(|e| io(std::io::Error::new(std::io::ErrorKind::InvalidData, e))),
        None => std::fs::read_to_string(file).map_err(io),
    };
    match reader {
        Reader::SExpr { root: true } => {
            let (screen, error) = parse_root_sheet(&text()?).map_err(parse)?;
            Ok(match error {
                Some(error) => partial(screen, error),
                None => screen,
            })
        }
        Reader::SExpr { root: false } => {
            let (screen, error) = parse_sub_sheet(&text()?);
            Ok(match error {
                Some(error) => partial(screen, error),
                None => screen,
            })
        }
        Reader::Legacy { root_uuid } => {
            let bytes = std::fs::read(file).map_err(io)?;
            let mut screen = Screen::new();
            match crate::import::kicad_legacy::schematic::load_screen_into(&mut screen, &bytes, root_uuid) {
                Ok(()) => Ok(screen),
                Err(error) => {
                    let error = SchError::Parse { offset: error.offset, message: error.to_string() };
                    match root_uuid {
                        Some(_) => Ok(partial(screen, error)),
                        None => Err(parse(error)),
                    }
                }
            }
        }
    }
}

fn push_screen(schematic: &mut Schematic, file: PathBuf, screen: Screen) -> usize {
    schematic.screens.push(LoadedScreen { file, screen: screen.into() });
    schematic.sheet_screens.push(Vec::new());
    schematic.screens.len() - 1
}

pub fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

fn build_sheet_list(schematic: &Schematic) -> Vec<SheetPath> {
    let mut hierarchy = Vec::new();
    for top in &schematic.top_levels {
        let loaded = &schematic.screens[top.screen];
        let root_page = loaded.screen.root_page.clone().unwrap_or_default();
        let root_path = KiidPath(vec![top.uuid]);
        let mut list =
            vec![SheetPath { path: root_path.clone(), screen: top.screen, page_number: root_page, virtual_page_number: 1 }];
        add_children(schematic, top.screen, &root_path, &mut list);
        hierarchy.extend(list);
    }
    sort_by_page_numbers(&mut hierarchy);
    hierarchy
}

fn sorted_sheets(schematic: &Schematic, screen: usize) -> Vec<(&Sheet, usize)> {
    let mut sheets: Vec<(&Sheet, usize)> =
        schematic.screens[screen].screen.sheets().zip(schematic.sheet_screens[screen].iter().copied()).collect();
    sheets.sort_by_key(|(sheet, _)| (sheet.position.x, sheet.position.y, sheet.uuid));
    sheets
}

fn add_children(schematic: &Schematic, screen: usize, parent_path: &KiidPath, list: &mut Vec<SheetPath>) {
    for (sheet, child_screen) in sorted_sheets(schematic, screen) {
        let mut path = parent_path.clone();
        path.0.push(sheet.uuid);
        list.push(SheetPath {
            path: path.clone(),
            screen: child_screen,
            page_number: sheet.page_number(parent_path).to_string(),
            virtual_page_number: list.len() + 1,
        });
        add_children(schematic, child_screen, &path, list);
    }
}

pub(crate) struct IntegrityList {
    pub new_index: Vec<Option<usize>>,
    pub removed_items: Vec<(usize, usize)>,
}

pub(crate) fn remove_recursive_sheets(schematic: &mut Schematic) -> IntegrityList {
    let root_dir = schematic.top_levels.first().and_then(|top| schematic.screens[top.screen].file.parent()).map(Path::to_path_buf).unwrap_or_default();
    let mut walk = RecursionWalk {
        root_dir,
        files: Vec::new(),
        cache: HashMap::new(),
        paths: HashSet::new(),
        removed_items: Vec::new(),
    };
    for top in schematic.top_levels.clone() {
        let file = schematic.screens[top.screen].file.clone();
        walk.visit(schematic, top.screen, file, vec![top.uuid]);
    }
    let mut kept = 0;
    let new_index = schematic
        .hierarchy
        .iter()
        .map(|sheet| {
            walk.paths.contains(&sheet.path.0).then(|| {
                kept += 1;
                kept - 1
            })
        })
        .collect();
    schematic.hierarchy.retain(|sheet| walk.paths.contains(&sheet.path.0));
    IntegrityList { new_index, removed_items: walk.removed_items }
}

struct RecursionWalk {
    root_dir: PathBuf,
    files: Vec<PathBuf>,
    cache: HashMap<(PathBuf, PathBuf), bool>,
    paths: HashSet<Vec<Kiid>>,
    removed_items: Vec<(usize, usize)>,
}

impl RecursionWalk {
    fn visit(&mut self, schematic: &mut Schematic, screen: usize, file: PathBuf, path: Vec<Kiid>) {
        self.paths.insert(path.clone());
        self.files.push(file.clone());
        let children: Vec<(Kiid, PathBuf, usize)> = sorted_sheets(schematic, screen)
            .into_iter()
            .map(|(sheet, child)| (sheet.uuid, normalize(&self.root_dir.join(sheet.file_name())), child))
            .collect();
        let mut bad = Vec::new();
        for (uuid, child_file, child) in children {
            if self.test_for_recursion(&child_file, &file) {
                bad.push(uuid);
                continue;
            }
            let mut child_path = path.clone();
            child_path.push(uuid);
            self.visit(schematic, child, child_file, child_path);
        }
        for uuid in bad {
            let items = &schematic.screens[screen].screen.items;
            let Some(item) = items.iter().position(|item| matches!(item, SchItem::Sheet(sheet) if sheet.uuid == uuid)) else { continue };
            let ordinal = items[..item].iter().filter(|item| matches!(item, SchItem::Sheet(_))).count();
            let removed = schematic.screens[screen].screen.items.remove(item);
            schematic.screens[screen].screen.removed_sheets.push((item, removed));
            schematic.sheet_screens[screen].remove(ordinal);
            self.removed_items.push((screen, item));
        }
        self.files.pop();
    }

    fn test_for_recursion(&mut self, source: &Path, destination: &Path) -> bool {
        let key = (source.to_path_buf(), destination.to_path_buf());
        if let Some(&known) = self.cache.get(&key) {
            return known;
        }
        let recursion = source == destination
            || self.files.iter().position(|file| file == destination).is_some_and(|at| self.files[..at].iter().any(|file| file == source));
        self.cache.insert(key, recursion);
        recursion
    }
}

pub fn sort_by_page_numbers(list: &mut [SheetPath]) {
    list.sort_by(|a, b| {
        compare_page_num(&a.page_number, &b.page_number).then(a.virtual_page_number.cmp(&b.virtual_page_number))
    });
    for (index, path) in list.iter_mut().enumerate() {
        path.virtual_page_number = index + 1;
    }
}

pub fn to_long(text: &str) -> Option<i32> {
    let trimmed = text.trim_start_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
    let digits = trimmed.strip_prefix(['+', '-']).unwrap_or(trimmed);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    trimmed.parse().ok()
}

pub fn compare_page_num(a: &str, b: &str) -> Ordering {
    if a == b {
        return Ordering::Equal;
    }
    match (to_long(a), to_long(b)) {
        (Some(a), Some(b)) => a.cmp(&b),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => str_num_cmp(a, b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "release: Prefetch vs sequential load equality over five demo projects"]
    fn the_prefetched_sub_sheets_load_the_same_schematic_as_reading_them_one_after_another() {
        let Some(root) = std::env::var_os("KELVIN_REF") else { return };
        let demos = PathBuf::from(root).join("kicad/demos");
        let mut compared = 0;
        for name in ["vme-wren", "jetson-agx-thor-baseboard", "pic_programmer", "complex_hierarchy", "video"] {
            let file = demos.join(name).join(format!("{name}.kicad_sch"));
            if !file.is_file() {
                continue;
            }
            let files = [(file, Kiid::NIL)];
            let fast = load_top_level_sheets_with(&files, name, true).unwrap();
            let slow = load_top_level_sheets_with(&files, name, false).unwrap();
            let mask = |text: String| {
                let mut out = String::with_capacity(text.len());
                let mut rest = text.as_str();
                while let Some(at) = rest.find("Kiid(") {
                    out.push_str(&rest[..at + 5]);
                    rest = &rest[(at + 5 + 36).min(rest.len())..];
                }
                out.push_str(rest);
                out
            };
            let (fast, slow) = (mask(format!("{fast:?}")), mask(format!("{slow:?}")));
            if let Some(at) = fast.bytes().zip(slow.bytes()).position(|(a, b)| a != b) {
                let from = at.saturating_sub(120);
                panic!("{name} differs at {at}:\n fast {}\n slow {}", &fast[from..(at + 120).min(fast.len())], &slow[from..(at + 120).min(slow.len())]);
            }
            assert_eq!(fast.len(), slow.len(), "{name}");
            compared += 1;
        }
        assert!(compared > 0);
    }

    #[test]
    fn page_numbers_that_read_as_the_same_integer_sort_in_virtual_page_order() {
        assert_eq!(compare_page_num("1", "01"), Ordering::Equal);
        assert_eq!(compare_page_num("01", "1"), Ordering::Equal);
        assert_eq!(compare_page_num(" 2", "+2"), Ordering::Equal);
        assert_eq!(compare_page_num("01", "2"), Ordering::Less);
        assert_eq!(compare_page_num("2", "A"), Ordering::Less);
        let pages = ["2", "01", "1", "001", "+1", " 1", "A"];
        let mut list: Vec<SheetPath> = (0..210)
            .map(|index| SheetPath { path: KiidPath(Vec::new()), screen: index, page_number: pages[index * 31 % 7].to_string(), virtual_page_number: index + 1 })
            .collect();
        let mut expected: Vec<(u8, usize)> = list
            .iter()
            .map(|sheet| (match sheet.page_number.as_str() { "2" => 1, "A" => 2, _ => 0 }, sheet.screen))
            .collect();
        expected.sort_unstable();
        sort_by_page_numbers(&mut list);
        assert_eq!(list.iter().map(|sheet| sheet.screen).collect::<Vec<_>>(), expected.iter().map(|(_, screen)| *screen).collect::<Vec<_>>());
    }
}

impl Schematic {
    pub fn kicad11_rules_note(&self) -> Option<&'static str> {
        self.screens.iter().find_map(|loaded| crate::kicad11::rules_note(&loaded.screen.kicad11))
    }

    pub fn kicad11_unseen(&self) -> Vec<Unseen> {
        self.screens
            .iter()
            .enumerate()
            .flat_map(|(index, loaded)| {
                let file = loaded.file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
                let unread = crate::kicad11::unread(&loaded.screen.kicad11, || crate::sch::write_screen(&loaded.screen, &self.save_context(index)));
                unread.into_owned().into_iter().map(move |item| Unseen { place: format!("{} of {file}", item.place), ..item })
            })
            .collect()
    }
}
