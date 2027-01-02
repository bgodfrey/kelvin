// Port of KiCad 10.0.8 eeschema/sch_io/altium/sch_io_altium.cpp: LoadSchematicFile, ParseAltiumSch, ParseStorage,
// ParseAdditional, ParseFileHeader and ParseASCIISchematic, and eeschema/sch_screen.cpp: UpdateSymbolLinks.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use crate::io_error::IoError;
use crate::drawing_sheet::TitleBlock;
use crate::import::common::imported_schematic::imported_schematic;
use crate::import::common::sch_screen::append_symbol;
use crate::import::common::wx_log::WxLog;
use crate::kiid::Kiid;
use crate::sch::field::FieldId;
use crate::sch::hierarchy::{LoadedScreen, Schematic, TopLevelSheetInfo};
use crate::sch::items::LineLayer;
use crate::sch::lib_symbol::LibSymbol;
use crate::sch::screen::{SchItem, Screen};

use super::ascii_parser::AltiumAsciiParser;
use super::binary_parser::{AltiumBinaryParser, AltiumCompoundFile};
use super::parser_sch::{record, AschStorageFile};
use super::parser_utils::wx_trim;
use super::props_utils::{read_int, read_string};
use super::sch_helpers::fixup_symbol_pin_name_numbers;
use super::sch_loader::{ItemRef, Result, SchLoader, SheetFrame, Sev};
use super::sch_post::{normalize_repeated_sheet_instances, resolve_sheet_file_name};

const COMPOUND_FILE_HEADER: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
const BINARY_HEADER: &str = "Protel for Windows - Schematic Capture Binary File Version 5.0";
const ASCII_HEADER: &str = "Protel for Windows - Schematic Capture Ascii File Version 5.0";

pub struct LoadedSchematic {
    pub schematic: Schematic,
    pub min_wire_width: Option<i32>,
    pub min_bus_width: Option<i32>,
    pub top_level_sheets: Vec<TopLevelSheetInfo>,
    pub text_vars: BTreeMap<String, String>,
}

fn is_binary_file(path: &Path) -> bool {
    std::fs::read(path).is_ok_and(|bytes| bytes.starts_with(&COMPOUND_FILE_HEADER))
}

use crate::ctext::eq_ignore_case as equals_ignoring_case;

pub(super) fn kicad_file_name(altium_file: &Path) -> String {
    let stem = altium_file.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    format!("{stem}.kicad_sch")
}

impl SchLoader<'_> {
    fn start_title_block(&mut self) {
        self.title_block = Some(TitleBlock::default());
    }

    fn finish_title_block(&mut self) {
        let screen = self.current_screen();
        self.screens[screen].screen.title_block = self.title_block.take().unwrap_or_default();
    }

    fn assign_lib_symbols(&mut self) -> Result<()> {
        let indices: Vec<i32> = self.symbols.keys().copied().collect();
        for index in indices {
            let Some(lib) = self.lib_symbols.get(&index) else {
                return Err(IoError::new("every symbol should have a symbol attached"));
            };
            let mut lib = lib.clone();
            fixup_symbol_pin_name_numbers(&mut lib);
            let symbol = self.symbol_mut(index);
            symbol.update_pins(Some(&lib));
            let uuid = symbol.uuid;
            self.symbol_parts.insert(uuid, lib);
        }
        Ok(())
    }

    fn clear_file_state(&mut self) {
        self.ports_current_sheet.clear();
        self.components.clear();
        self.templates.clear();
        self.implementation_list.clear();
        self.symbols.clear();
        self.lib_symbols.clear();
    }

    fn parse_storage(&mut self, file: &AltiumCompoundFile) -> Result<()> {
        let Some(entry) = file.find_stream(&["Storage"])? else { return Ok(()) };
        let mut reader = AltiumBinaryParser::from_stream(file, &entry)?;
        let properties = reader.read_properties();
        let weight = read_int(&properties, "WEIGHT", 0);
        if weight < 0 {
            return Err(IoError::new("Storage weight is negative!"));
        }
        for _ in 0..weight {
            let stored = AschStorageFile::from_reader(&mut reader)?;
            self.storage.push(stored);
        }
        if reader.has_parsing_error() {
            return Err(IoError::new("stream was not parsed correctly!"));
        }
        if reader.get_remaining_bytes() != 0 {
            self.message(format!("Storage file not fully parsed ({} bytes remaining).", reader.get_remaining_bytes()), Sev::Error);
        }
        Ok(())
    }

    fn parse_additional(&mut self, file: &AltiumCompoundFile) -> Result<()> {
        let stream_name = "Additional";
        let Some(entry) = file.find_stream(&[stream_name])? else { return Ok(()) };
        let mut reader = AltiumBinaryParser::from_stream(file, &entry)?;
        if reader.get_remaining_bytes() == 0 {
            return Err(IoError::new("Additional section does not contain any data"));
        }
        let properties = reader.read_properties();
        if read_int(&properties, "RECORD", 0) != record::HEADER {
            return Err(IoError::new("Header expected"));
        }

        let mut index = 0;
        while reader.get_remaining_bytes() > 0 {
            let properties = reader.read_properties();
            self.parse_record(index, &properties, stream_name)?;
            index += 1;
        }

        for port in std::mem::take(&mut self.harness_ports_current_sheet) {
            self.parse_harness_port(&port);
        }
        self.create_aliases();
        self.post_process_bus_labels();

        if reader.has_parsing_error() {
            return Err(IoError::new("stream was not parsed correctly!"));
        }
        if reader.get_remaining_bytes() != 0 {
            return Err(IoError::new("stream is not fully parsed"));
        }
        self.harnesses.clear();
        self.harness_ports_current_sheet.clear();
        Ok(())
    }

    fn parse_file_header(&mut self, file: &AltiumCompoundFile) -> Result<()> {
        let stream_name = "FileHeader";
        let Some(entry) = file.find_stream(&[stream_name])? else { return Err(IoError::new("FileHeader not found")) };
        let mut reader = AltiumBinaryParser::from_stream(file, &entry)?;
        if reader.get_remaining_bytes() == 0 {
            return Err(IoError::new("FileHeader does not contain any data"));
        }
        let properties = reader.read_properties();
        if !equals_ignoring_case(&read_string(&properties, "HEADER", ""), BINARY_HEADER) {
            return Err(IoError::new("Expected Altium Schematic file version 5.0"));
        }

        self.start_title_block();
        let mut index = 0;
        while reader.get_remaining_bytes() > 0 {
            let properties = reader.read_properties();
            self.parse_record(index, &properties, stream_name)?;
            index += 1;
        }
        if reader.has_parsing_error() {
            return Err(IoError::new("stream was not parsed correctly!"));
        }
        if reader.get_remaining_bytes() != 0 {
            return Err(IoError::new("stream is not fully parsed"));
        }

        self.assign_lib_symbols()?;
        self.finish_title_block();
        for port in std::mem::take(&mut self.ports_current_sheet) {
            self.parse_port(port);
        }
        self.ensure_sheet_symbol_names();
        self.clear_file_state();
        Ok(())
    }

    fn parse_ascii_schematic(&mut self, path: &Path) -> Result<()> {
        let bytes = std::fs::read(path).map_err(|_| IoError::new(format!("Cannot open file '{}'.", path.display())))?;
        {
            let mut storage_reader = AltiumAsciiParser::new(&bytes);
            while storage_reader.can_read() {
                let properties = storage_reader.read_properties();
                if properties.contains_key("BINARY") {
                    let stored = AschStorageFile::from_props(&properties)?;
                    self.storage.push(stored);
                }
            }
        }

        let mut reader = AltiumAsciiParser::new(&bytes);
        if !reader.can_read() {
            return Err(IoError::new("FileHeader does not contain any data"));
        }
        let properties = reader.read_properties();
        if !equals_ignoring_case(&read_string(&properties, "HEADER", ""), ASCII_HEADER) {
            return Err(IoError::new("Expected Altium Schematic file version 5.0"));
        }

        self.start_title_block();
        let section = path.display().to_string();
        let mut index = 0;
        while reader.can_read() {
            let properties = reader.read_properties();
            if properties.contains_key("HEADER") {
                index = 0;
                continue;
            }
            if properties.contains_key("RECORD") {
                self.parse_record(index, &properties, &section)?;
            }
            index += 1;
        }
        if reader.has_parsing_error() {
            return Err(IoError::new("stream was not parsed correctly!"));
        }
        if reader.can_read() {
            return Err(IoError::new("stream is not fully parsed"));
        }

        self.assign_lib_symbols()?;
        self.finish_title_block();
        for port in std::mem::take(&mut self.harness_ports_current_sheet) {
            self.parse_harness_port(&port);
        }
        for port in std::mem::take(&mut self.ports_current_sheet) {
            self.parse_port(port);
        }
        self.create_aliases();
        self.post_process_bus_labels();
        self.ensure_sheet_symbol_names();
        self.harnesses.clear();
        self.clear_file_state();
        Ok(())
    }

    pub fn parse_altium_sch(&mut self, path: &Path) -> Result<()> {
        if self.root_file_path.is_none() {
            self.root_file_path = Some(path.to_path_buf());
        }
        if is_binary_file(path) {
            let file = AltiumCompoundFile::open(path)?;
            self.parse_storage(&file)?;
            self.parse_file_header(&file)?;
            self.parse_additional(&file)?;
        } else {
            self.parse_ascii_schematic(path)?;
        }

        let current_screen = self.current_screen();
        self.loaded_sheets.insert(path.canonicalize().unwrap_or_else(|_| path.to_owned()), current_screen);
        let parent_directory = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let sheet_items: Vec<usize> = self.screens[current_screen]
            .screen
            .items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| matches!(item, SchItem::Sheet(_)).then_some(index))
            .collect();

        for item_index in sheet_items {
            let (sheet_uuid, sheet_file, sheet_name) = match &self.screens[current_screen].screen.items[item_index] {
                SchItem::Sheet(sheet) => (sheet.uuid, sheet.file_name().to_string(), sheet.name().to_string()),
                _ => unreachable!("sheet_items names sheet items"),
            };
            let load_file = resolve_sheet_file_name(&parent_directory, &sheet_file);
            let full_name = load_file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            if full_name.is_empty() || !(load_file.is_file() && std::fs::File::open(&load_file).is_ok()) {
                let reason = if sheet_file.trim().is_empty() {
                    format!("The file name for sheet {sheet_name} is undefined, this is probably an Altium signal harness that got converted to a sheet.")
                } else {
                    format!("Cannot read {sheet_file} for sheet {sheet_name}. Check the file name and access permissions.")
                };
                self.message(reason, Sev::Info);
                let target = self.push_screen(PathBuf::new());
                self.sheet_targets.insert(sheet_uuid, target);
                continue;
            }

            let source = load_file.canonicalize().unwrap_or_else(|_| load_file.clone());
            let loaded = self.loaded_sheets.get(&source).copied();
            let target = loaded.unwrap_or_else(|| self.push_screen(PathBuf::new()));
            self.sheet_targets.insert(sheet_uuid, target);
            if wx_trim(&sheet_name).is_empty() {
                let base_name = load_file.file_stem().map(|stem| stem.to_string_lossy().replace('/', "_")).unwrap_or_default();
                let names: Vec<String> = self.screens[current_screen]
                    .screen
                    .items
                    .iter()
                    .filter_map(|item| if let SchItem::Sheet(sheet) = item { Some(sheet.name().to_string()) } else { None })
                    .collect();
                let mut name = base_name.clone();
                let mut counter = 1;
                while names.contains(&name) {
                    name = format!("{base_name}_{counter}");
                    counter += 1;
                }
                if let SchItem::Sheet(sheet) = &mut self.screens[current_screen].screen.items[item_index] {
                    let field = sheet.fields.iter_mut().find(|field| field.id == FieldId::SheetName).expect("a sheet has a name field");
                    field.set_text(&name);
                }
            }

            if loaded.is_some() {
                let file = self.screens[target].file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| kicad_file_name(&load_file));
                self.set_sheet_file_name(current_screen, item_index, &file);
                continue;
            }

            self.sheet_path.push(SheetFrame { screen: target, uuid: sheet_uuid, item: Some(ItemRef { screen: current_screen, item: item_index }) });
            self.sheets.clear();
            self.parse_altium_sch(&load_file)?;

            let file_name = kicad_file_name(&load_file);
            self.set_sheet_file_name(current_screen, item_index, &file_name);
            self.screens[target].file = self.project_dir.join(&file_name);
            self.sheet_path.pop();
        }
        Ok(())
    }

    pub(super) fn push_screen(&mut self, file: PathBuf) -> usize {
        self.screens.push(LoadedScreen { file, screen: Screen::new().into() });
        self.screens.len() - 1
    }

    fn set_sheet_file_name(&mut self, screen: usize, item: usize, file_name: &str) {
        if let SchItem::Sheet(sheet) = &mut self.screens[screen].screen.items[item] {
            let field = sheet.fields.iter_mut().find(|field| field.id == FieldId::SheetFilename).expect("a sheet has a file field");
            field.set_text(file_name);
        }
    }
}

pub(super) fn update_symbol_links(screens: &mut [LoadedScreen], parts: &mut HashMap<Kiid, LibSymbol>) {
    for loaded in screens {
        let screen = &mut loaded.screen;
        let items = std::mem::take(&mut screen.items);
        screen.lib_symbols.clear();
        let (symbols, others): (Vec<SchItem>, Vec<SchItem>) = items.into_iter().partition(|item| matches!(item, SchItem::Symbol(_)));
        screen.items = others;
        for item in symbols {
            let SchItem::Symbol(symbol) = item else { unreachable!("the partition keeps symbols") };
            match parts.remove(&symbol.uuid) {
                Some(lib) => append_symbol(screen, symbol, lib),
                None => screen.items.push(SchItem::Symbol(symbol)),
            }
        }
    }
}

pub(super) fn line_widths(screens: &[LoadedScreen]) -> (Option<i32>, Option<i32>) {
    let (mut wire, mut bus): (Option<i32>, Option<i32>) = (None, None);
    for loaded in screens {
        for item in &loaded.screen.items {
            let SchItem::Line(line) = item else { continue };
            if line.stroke.width <= 0 {
                continue;
            }
            let slot = match line.layer {
                LineLayer::Wire => &mut wire,
                LineLayer::Bus => &mut bus,
                LineLayer::Notes => continue,
            };
            *slot = Some(slot.map_or(line.stroke.width, |width| width.min(line.stroke.width)));
        }
    }
    (wire, bus)
}

pub fn load_schematic_file(path: &Path, project_dir: &Path, project_name: &str, log: &mut WxLog) -> std::result::Result<LoadedSchematic, IoError> {
    let mut root = Screen::new();
    root.root_page = Some("#".to_string());
    let root_uuid: Kiid = root.uuid;
    let root_file = project_dir.join(format!("{project_name}.kicad_sch"));

    let mut loader = SchLoader::new(log);
    loader.project_dir = project_dir.to_path_buf();
    loader.project_name = project_name.to_string();
    loader.screens.push(LoadedScreen { file: root_file, screen: root.into() });
    loader.sheet_path.push(SheetFrame { screen: 0, uuid: root_uuid, item: None });
    loader.parse_altium_sch(path)?;

    loader.flush_messages();
    let mut screens = std::mem::take(&mut loader.screens);
    let sheet_targets = std::mem::take(&mut loader.sheet_targets);
    let text_vars = std::mem::take(&mut loader.text_vars);
    let mut parts = std::mem::take(&mut loader.symbol_parts);
    update_symbol_links(&mut screens, &mut parts);
    let (min_wire_width, min_bus_width) = line_widths(&screens);

    let sheet_screens: Vec<Vec<usize>> = screens
        .iter()
        .map(|loaded| {
            loaded
                .screen
                .items
                .iter()
                .filter_map(|item| if let SchItem::Sheet(sheet) = item { Some(sheet_targets[&sheet.uuid]) } else { None })
                .collect()
        })
        .collect();

    let mut schematic = imported_schematic(screens, sheet_screens, root_uuid, project_name);
    normalize_repeated_sheet_instances(&mut schematic);
    Ok(LoadedSchematic { schematic, min_wire_width, min_bus_width, top_level_sheets: Vec::new(), text_vars })
}
