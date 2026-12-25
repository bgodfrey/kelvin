// Port of KiCad 10.0.8 eeschema/sch_io/ltspice/ltspice_schematic.cpp: LTSPICE_SCHEMATIC (the file search, Load,
// GetAscAndAsyFilePaths, GetSchematicElements, IsAsySubsheet).

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::drawing_sheet::PageSizeType;
use crate::geom::box2::Box2I;
use crate::geom::util::ki_round;
use crate::geom::V2;
use crate::import::common::sch_screen::fixup_junctions_after_import;
use crate::import::easyeda::IoError;
use crate::import::geda::wx::Tokenizer;
use crate::kiid::Kiid;
use crate::sch::common::KiidPath;
use crate::sch::field::FieldId;
use crate::sch::format::IU_PER_MILS;
use crate::sch::hierarchy::LoadedScreen;
use crate::sch::lib_symbol::str_num_cmp_ignore_case;
use crate::sch::screen::{SchItem, Screen};
use crate::sch::sheet::SheetInstance;
use crate::sch::symbol::SymbolInstance;

use super::sch_parser::{SchParser, LT_INSTNAME_FIELD};
use super::text_util::to_kicad_point;

pub fn wx_split_with(text: &str, separator: char, escape: Option<char>) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut previous = '\0';
    for ch in text.chars() {
        if ch == separator {
            if escape == Some(previous) {
                current.pop();
                current.push(separator);
            } else {
                parts.push(std::mem::take(&mut current));
            }
        } else {
            current.push(ch);
        }
        previous = ch;
    }
    parts.push(current);
    parts
}

pub fn wx_split(text: &str, separator: char) -> Vec<String> {
    wx_split_with(text, separator, Some('\\'))
}

pub fn wx_split_plain(text: &str, separator: char) -> Vec<String> {
    wx_split_with(text, separator, None)
}

pub fn get_shortest_key(map: &BTreeMap<String, String>, name: &str) -> String {
    let mut key = name.to_lowercase().replace('\\', "/");
    if map.contains_key(&key) {
        while key.contains('/') {
            let shorter = key.split_once('/').map(|(_, rest)| rest.to_string()).unwrap_or_default();
            if map.get(&shorter) != map.get(&key) || !map.contains_key(&shorter) {
                break;
            }
            key = shorter;
        }
        return key;
    }
    key = key.rsplit_once('/').map_or(key.clone(), |(_, last)| last.to_string());
    if map.contains_key(&key) {
        return key;
    }
    String::new()
}

fn cp1252_text(bytes: &[u8]) -> String {
    const HIGH: [char; 32] = [
        '\u{20AC}', '\u{81}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}', '\u{02C6}', '\u{2030}', '\u{0160}',
        '\u{2039}', '\u{0152}', '\u{8D}', '\u{017D}', '\u{8F}', '\u{90}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}',
        '\u{2013}', '\u{2014}', '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '\u{9D}', '\u{017E}', '\u{0178}',
    ];
    bytes.iter().map(|&byte| if (0x80..=0x9F).contains(&byte) { HIGH[usize::from(byte - 0x80)] } else { char::from(byte) }).collect()
}

fn safe_read_file(path: &str) -> Result<String, IoError> {
    if !Path::new(path).is_file() {
        return Err(IoError(format!("File '{path}' does not exist.")));
    }
    let bytes = fs::read(path).map_err(|_| IoError(format!("Cannot open file '{path}'.")))?;
    let utf16le = bytes.get(1).copied().unwrap_or(0) == 0;
    let mut contents = if utf16le {
        let units: Vec<u16> = bytes.chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect();
        String::from_utf16(&units).unwrap_or_default()
    } else {
        String::from_utf8(bytes.clone()).unwrap_or_default()
    };
    if contents.is_empty() {
        contents = cp1252_text(&bytes);
    }
    if contents.is_empty() {
        return Err(IoError(format!("Unable to read file '{path}'.")));
    }
    Ok(contents.replace("\r\r\n", "\n"))
}

fn sorted_entries(dir: &Path, directories: bool) -> Vec<(String, PathBuf)> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    let mut found: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter(|entry| entry.path().is_dir() == directories)
        .map(|entry| (entry.file_name().to_string_lossy().into_owned(), entry.path()))
        .collect();
    found.sort();
    found
}

pub struct LtspiceSchematic {
    pub reports: Vec<String>,
    pub data_dir: PathBuf,
    pub(super) asc_file_cache: BTreeMap<String, String>,
    pub(super) asy_file_cache: BTreeMap<String, String>,
    pub(super) asc_names_map: BTreeMap<String, String>,
    pub(super) asy_names_map: BTreeMap<String, String>,
}

pub struct LoadedAsc {
    pub screens: Vec<LoadedScreen>,
    pub sheet_screens: Vec<Vec<usize>>,
}

impl LtspiceSchematic {
    pub fn new(data_dir: PathBuf) -> LtspiceSchematic {
        LtspiceSchematic {
            reports: Vec::new(),
            data_dir,
            asc_file_cache: BTreeMap::new(),
            asy_file_cache: BTreeMap::new(),
            asc_names_map: BTreeMap::new(),
            asy_names_map: BTreeMap::new(),
        }
    }

    pub fn get_asc_and_asy_file_paths(&mut self, dir: &Path, recursive: bool, base_dirs: &[String]) {
        for (file_name, path) in sorted_entries(dir, false) {
            let full_path = path.to_string_lossy().into_owned();
            let name = Path::new(&file_name).file_stem().map(|stem| stem.to_string_lossy().to_lowercase()).unwrap_or_default();
            let extension = Path::new(&file_name).extension().map(|ext| ext.to_string_lossy().to_lowercase()).unwrap_or_default();
            for i in 0..=base_dirs.len() {
                let mut alias = String::new();
                for base in &base_dirs[i..] {
                    alias.push_str(&base.to_lowercase());
                    alias.push('/');
                }
                alias.push_str(&name);
                let map = match extension.as_str() {
                    "asc" => &mut self.asc_names_map,
                    "asy" => &mut self.asy_names_map,
                    _ => continue,
                };
                match map.get(&alias) {
                    Some(existing) => self.reports.push(format!("File at '{full_path}' was ignored. Using previously found file at '{existing}' instead.")),
                    None => {
                        map.insert(alias, full_path.clone());
                    }
                }
            }
        }
        if recursive {
            for (name, path) in sorted_entries(dir, true) {
                let mut new_base = base_dirs.to_vec();
                new_base.push(name);
                self.get_asc_and_asy_file_paths(&path, true, &new_base);
            }
        }
    }

    fn get_schematic_elements(asc_file: &str) -> Vec<String> {
        let mut result = Vec::new();
        for line in wx_split(asc_file, '\n') {
            let tokens = wx_split(&line, ' ');
            if tokens.len() >= 4 && tokens[0].to_uppercase() == "SYMBOL" {
                result.push(tokens[1].replace('\\', "/").to_lowercase());
            }
        }
        result
    }

    fn is_asy_subsheet(asy_file: &str) -> bool {
        let mut lines = Tokenizer::with_delimiters(asy_file, "\r\n");
        while lines.has_more_tokens() {
            if lines.next_token().eq_ignore_ascii_case("SymbolType BLOCK") {
                return true;
            }
        }
        false
    }

    fn collect_hierarchy(&mut self, asc_name_key: &str, unique: &mut Vec<String>) -> Result<(), IoError> {
        unique.push(asc_name_key.to_string());
        let Some(asc_path) = self.asc_names_map.get(asc_name_key).cloned() else {
            self.reports.push(format!("Missing '{asc_name_key}.asc' schematic file"));
            return Ok(());
        };
        let buffer = safe_read_file(&asc_path)?;
        self.asc_file_cache.insert(asc_path, buffer.clone());
        for element in Self::get_schematic_elements(&buffer) {
            let asy_key = get_shortest_key(&self.asy_names_map, &element);
            if unique.contains(&asy_key) || asy_key.is_empty() {
                continue;
            }
            let asy_path = self.asy_names_map[&asy_key].clone();
            let asy_buffer = safe_read_file(&asy_path)?;
            self.asy_file_cache.insert(asy_path, asy_buffer.clone());
            if Self::is_asy_subsheet(&asy_buffer) {
                self.collect_hierarchy(&asy_key, unique)?;
            }
        }
        Ok(())
    }

    pub fn load(&mut self, root: Screen, library_file: &Path, project_dir: &Path, project_name: &str) -> Result<LoadedAsc, IoError> {
        self.asc_file_cache.clear();
        self.asy_file_cache.clear();
        self.asc_names_map.clear();
        self.asy_names_map.clear();

        let library_dir = library_file.parent().unwrap_or(Path::new("")).to_path_buf();
        self.get_asc_and_asy_file_paths(&library_dir, false, &[]);
        let sub = self.data_dir.join("sub");
        self.get_asc_and_asy_file_paths(&sub, true, &[]);
        let sym = self.data_dir.join("sym");
        self.get_asc_and_asy_file_paths(&sym, true, &[]);

        let root_element_name = library_file.file_stem().map(|stem| stem.to_string_lossy().to_lowercase()).unwrap_or_default();
        let mut unique_asc_name_keys = Vec::new();
        self.collect_hierarchy(&root_element_name, &mut unique_asc_name_keys)?;

        let mut parsed_asc_files = self.parse_asc_files()?;

        let mut screens: Vec<LoadedScreen> = Vec::new();
        let mut screen_by_key: BTreeMap<String, usize> = BTreeMap::new();
        let mut root = Some(root);
        for element_name in &unique_asc_name_keys {
            let file = project_dir.join(self.get_schematic_file_name(element_name));
            let screen = if *element_name == root_element_name { root.take().unwrap_or_else(Screen::new) } else { Screen::new() };
            screen_by_key.insert(element_name.clone(), screens.len());
            screens.push(LoadedScreen { file, screen: screen.into() });
        }
        let mut sheet_screens: Vec<Vec<usize>> = vec![Vec::new(); screens.len()];

        let grid = (50.0 * IU_PER_MILS) as i32;
        let margin = grid * 10;
        for element_name in &unique_asc_name_keys {
            let Some(asc_path) = self.asc_names_map.get(element_name).cloned() else { continue };
            let Some(asc_file) = parsed_asc_files.get_mut(&asc_path) else { continue };
            let screen_index = screen_by_key[element_name];

            let mut bbox = Box2I::default();
            bbox.merge_point(to_kicad_point(asc_file.bounding_box.origin()));
            bbox.merge_point(to_kicad_point(asc_file.bounding_box.end()));

            let mut page_size = V2::ZERO;
            for (kind, width_mils, height_mils) in [
                (PageSizeType::A5, 8268.0, 5827.0),
                (PageSizeType::A4, 11693.0, 8268.0),
                (PageSizeType::A3, 16535.0, 11693.0),
                (PageSizeType::A2, 23386.0, 16535.0),
                (PageSizeType::A1, 33110.0, 23386.0),
                (PageSizeType::A0, 46811.0, 33110.0),
            ] {
                let page = &mut screens[screen_index].screen.page;
                page.page_type = kind;
                page.width_mils = width_mils;
                page.height_mils = height_mils;
                page.portrait = false;
                page_size = V2::new(ki_round(width_mils * IU_PER_MILS), ki_round(height_mils * IU_PER_MILS));
                if bbox.width() + i64::from(margin) < i64::from(page_size.x) && bbox.height() + i64::from(margin) < i64::from(page_size.y) {
                    break;
                }
            }
            let centre = bbox.centre();
            let origin_offset = V2::new(
                (page_size.x / 2 - centre.x) / grid * grid,
                (page_size.y / 2 - centre.y) / grid * grid,
            );

            let mut produced_reports = Vec::new();
            let children = {
                let mut parser = SchParser {
                    lt: &*self,
                    reports: &mut produced_reports,
                    origin_offset: V2::ZERO,
                    power_symbol_index: 0,
                    child_screens: Vec::new(),
                    settings: Default::default(),
                };
                parser.create_items(
                    asc_file,
                    &mut screens[screen_index].screen,
                    screen_index == 0,
                    project_dir,
                    &unique_asc_name_keys,
                    &screen_by_key,
                    origin_offset,
                );
                parser.child_screens
            };
            sheet_screens[screen_index] = children;
            self.reports.extend(produced_reports);
        }

        fix_label_case(&mut screens, &sheet_screens);
        let mut schematic = LoadedAsc { screens, sheet_screens };
        number_sheets_and_fix_references(&mut schematic, project_name);
        for loaded in &mut schematic.screens {
            fixup_junctions_after_import(&mut loaded.screen);
        }
        Ok(schematic)
    }
}

fn fix_label_case(screens: &mut [LoadedScreen], sheet_screens: &[Vec<usize>]) {
    fn visit(
        screens: &mut [LoadedScreen],
        sheet_screens: &[Vec<usize>],
        screen: usize,
        mut label_map: BTreeMap<String, String>,
        visited: &mut BTreeSet<usize>,
    ) {
        for item in &screens[screen].screen.items {
            if let SchItem::Label(label) = item {
                let lower = label.text.text.to_lowercase();
                if !label_map.contains_key(&lower) && label.text.text != lower {
                    label_map.insert(lower, label.text.text.clone());
                }
            }
        }
        let mut sheet_ordinal = 0;
        for index in 0..screens[screen].screen.items.len() {
            match &mut screens[screen].screen.items[index] {
                SchItem::Label(label) => {
                    let lower = label.text.text.to_lowercase();
                    if let Some(replacement) = label_map.get(&lower) {
                        label.text.text = replacement.clone();
                    }
                }
                SchItem::Sheet(sheet) => {
                    let Some(&child) = sheet_screens[screen].get(sheet_ordinal) else { continue };
                    sheet_ordinal += 1;
                    if visited.contains(&child) {
                        continue;
                    }
                    visited.insert(child);
                    let child_map: BTreeMap<String, String> =
                        sheet.pins.iter().map(|pin| (pin.text.text.to_lowercase(), pin.text.text.clone())).collect();
                    visit(screens, sheet_screens, child, child_map, visited);
                }
                _ => {}
            }
        }
    }
    let mut visited = BTreeSet::new();
    visit(screens, sheet_screens, 0, BTreeMap::new(), &mut visited);
}

struct PathEntry {
    path: Vec<Kiid>,
    screen: usize,
    parent: Option<(usize, usize)>,
    inst_names: Vec<String>,
}

fn collect_paths(loaded: &LoadedAsc, screen: usize, path: &[Kiid], inst_names: &[String], out: &mut Vec<PathEntry>, depth: usize) {
    if depth > 64 {
        return;
    }
    let mut ordinal = 0;
    for (item_index, item) in loaded.screens[screen].screen.items.iter().enumerate() {
        let SchItem::Sheet(sheet) = item else { continue };
        let Some(&child) = loaded.sheet_screens[screen].get(ordinal) else { continue };
        ordinal += 1;
        let mut child_path = path.to_vec();
        child_path.push(sheet.uuid);
        let inst = sheet.fields.iter().find(|field| field.name == LT_INSTNAME_FIELD).map(|field| field.text.text.clone()).unwrap_or_default();
        let mut child_names = inst_names.to_vec();
        child_names.push(inst);
        out.push(PathEntry { path: child_path.clone(), screen: child, parent: Some((screen, item_index)), inst_names: child_names.clone() });
        collect_paths(loaded, child, &child_path, &child_names, out, depth + 1);
    }
}

fn compare_paths(a: &PathEntry, b: &PathEntry) -> Ordering {
    let len = a.path.len().min(b.path.len());
    for i in 0..len {
        if a.path[i] == b.path[i] {
            continue;
        }
        let cmp = str_num_cmp_ignore_case(&a.inst_names[i], &b.inst_names[i]);
        if cmp != Ordering::Equal {
            return cmp;
        }
        return a.path[i].cmp(&b.path[i]);
    }
    a.path.len().cmp(&b.path.len())
}

fn number_sheets_and_fix_references(loaded: &mut LoadedAsc, project_name: &str) {
    let root_uuid = loaded.screens[0].screen.uuid;
    let mut entries = vec![PathEntry { path: vec![root_uuid], screen: 0, parent: None, inst_names: vec![String::new()] }];
    collect_paths(loaded, 0, &[root_uuid], &[String::new()], &mut entries, 0);
    entries.sort_by(compare_paths);

    for (index, entry) in entries.iter().enumerate() {
        let page = (index + 1).to_string();
        match entry.parent {
            None => loaded.screens[0].screen.root_page = Some(page),
            Some((parent_screen, item_index)) => {
                let parent_path = KiidPath(entry.path[..entry.path.len() - 1].to_vec());
                if let SchItem::Sheet(sheet) = &mut loaded.screens[parent_screen].screen.items[item_index] {
                    match sheet.instances.iter_mut().find(|instance| instance.path == parent_path) {
                        Some(instance) => instance.page_number = page,
                        None => sheet.instances.push(SheetInstance { path: parent_path, page_number: page, project_name: String::new(), variants: Default::default() }),
                    }
                }
            }
        }
    }

    for loaded_screen in &mut loaded.screens {
        for item in &mut loaded_screen.screen.items {
            if let SchItem::Symbol(symbol) = item {
                symbol.instances.clear();
            }
        }
    }
    for entry in &entries {
        let path = KiidPath(entry.path.clone());
        for item in &mut loaded.screens[entry.screen].screen.items {
            let SchItem::Symbol(symbol) = item else { continue };
            if symbol.instance(&path).is_none() {
                let reference = symbol.fields.iter().find(|field| field.id == FieldId::Reference).map(|field| field.text.text.clone()).unwrap_or_default();
                let mut instance = SymbolInstance::new(path.clone());
                instance.reference = reference;
                instance.unit = symbol.unit;
                instance.project_name = project_name.to_string();
                symbol.instances.push(instance);
            }
        }
    }
    for entry in &entries {
        if entry.path.len() <= 1 {
            continue;
        }
        let path = KiidPath(entry.path.clone());
        let mut suffix = String::new();
        for name in &entry.inst_names[1..] {
            suffix.push('_');
            suffix.push_str(name);
        }
        for item in &mut loaded.screens[entry.screen].screen.items {
            let SchItem::Symbol(symbol) = item else { continue };
            if let Some(instance) = symbol.instances.iter_mut().find(|instance| instance.path == path) {
                instance.reference.push_str(&suffix);
            }
        }
    }
    for entry in &entries {
        let path = KiidPath(entry.path.clone());
        for item in &mut loaded.screens[entry.screen].screen.items {
            let SchItem::Symbol(symbol) = item else { continue };
            let Some(reference) = symbol.instance(&path).map(|instance| instance.reference.clone()) else { continue };
            symbol.field_mut(FieldId::Reference).set_text(&reference);
        }
    }
}
