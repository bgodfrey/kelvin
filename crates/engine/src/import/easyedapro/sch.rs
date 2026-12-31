// Port of KiCad 10.0.8 eeschema/sch_io/easyedapro/sch_io_easyedapro.cpp.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

use crate::io_error::IoError;
use crate::import::common::imported_schematic::imported_schematic;
use crate::font::strings::{escape_string, EscapeContext};
use crate::import::common::wx_log::WxLog;
use crate::import::easyeda::sch::{new_sub_sheet, set_references};
use crate::import::easyeda::zip::ZipEntry;
use crate::import::common::sch_screen::fixup_junctions_after_import;
use crate::sch::common::KiidPath;
use crate::sch::field::FieldId;
use crate::sch::hierarchy::{LoadedScreen, Schematic};
use crate::sch::lib_symbol::LibSymbol;
use crate::sch::screen::{SchItem, Screen};
use crate::sch::sheet::SheetInstance;
use crate::sch::SymbolLib;

use crate::import::altium::sch_records::sch_lib_id;
use crate::import::common::eeschema_jobs_handler::insert_by_name;
use super::import_utils::{base_name, fix_illegal_library_chars, parse_json_lines, read_project_or_device_file, shorten_lib_name, to_kicad_lib_id, zip_entries};
use super::json::{at, key, string, type_must_be};
use super::parser::{devices_map, Blob, PrjDevice};
use super::pcb::entry_error;
use super::sch_parser::{field_of, replace_celsius, SchParser, SymInfo};
use super::sch_records::{prj_title, PrjSchematic};

pub fn can_read_schematic_file(path: &Path) -> bool {
    super::pcb::can_read_board(path)
}

fn extension_is(path: &Path, extension: &str) -> bool {
    path.extension().is_some_and(|ext| ext == extension)
}

fn is_project_file(path: &Path) -> bool {
    ["elibz", "epro", "zip"].iter().any(|extension| extension_is(path, extension))
}

fn file_stem(path: &Path) -> String {
    path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default()
}

fn titles(json: &Value) -> Result<BTreeMap<String, String>, IoError> {
    let Value::Object(map) = json else { return Err(type_must_be("object", json)) };
    map.iter().map(|(uuid, item)| Ok((uuid.clone(), prj_title(item)?))).collect()
}

struct DeviceOfSymbol {
    description: String,
    attributes: BTreeMap<String, String>,
    footprint_title: String,
}

fn device_of_symbol(
    devices: &BTreeMap<String, PrjDevice>,
    footprints: &BTreeMap<String, String>,
    symbol_uuid: &str,
) -> DeviceOfSymbol {
    let mut found = DeviceOfSymbol { description: String::new(), attributes: BTreeMap::new(), footprint_title: String::new() };
    for device in devices.values() {
        if device.attributes.get("Symbol").map(String::as_str) != Some(symbol_uuid) {
            continue;
        }
        found.description = device.description.clone();
        found.attributes = device.attributes.clone();
        if let Some(title) = device.attributes.get("Footprint").and_then(|uuid| footprints.get(uuid)) {
            found.footprint_title = title.clone();
            break;
        }
    }
    found
}

fn name_symbol(symbol: &mut LibSymbol, library_name: &str, title: &str) {
    symbol.lib_id = sch_lib_id(&to_kicad_lib_id(library_name, title));
    symbol.name = title.to_string();
    symbol.lib_id.item_name = title.to_string();
}

fn finish_symbol(info: &mut SymInfo, library_name: &str, title: &str, device: &DeviceOfSymbol) {
    let symbol = &mut info.lib_symbol;
    name_symbol(symbol, library_name, title);
    field_of(symbol, FieldId::Footprint).set_text(&format!("{library_name}:{}", device.footprint_title));
    symbol.keywords = String::new();
    field_of(symbol, FieldId::Description).set_text(&replace_celsius(&device.description));
}

fn parse_lines_strictly(bytes: &[u8]) -> Result<Vec<Value>, IoError> {
    let text = String::from_utf8_lossy(bytes).replace("\r\n", "\n").replace('\r', "\n");
    let mut lines: Vec<&str> = text.split('\n').collect();
    if lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }
    lines
        .into_iter()
        .map(|line| {
            serde_json::from_str::<Value>(line).map_err(|error| IoError::new(format!("[json.exception.parse_error.101] parse error: {error}")))
        })
        .collect()
}

fn load_symbol(
    project: &Value,
    entries: &[ZipEntry],
    library_path: &Path,
    alias_name: &str,
    parser: &mut SchParser,
) -> Result<Option<LibSymbol>, IoError> {
    let symbol_library_name = fix_illegal_library_chars(&file_stem(library_path));
    if !is_project_file(library_path) {
        return Ok(None);
    }
    let symbols = titles(key(project, "symbols")?)?;
    let footprints = match project.get("footprints") {
        Some(value) => titles(value)?,
        None => BTreeMap::new(),
    };
    let devices = match project.get("devices") {
        Some(value) => devices_map(value)?,
        None => BTreeMap::new(),
    };
    let Some(symbol_uuid) = symbols.iter().find(|(_, title)| title.as_str() == alias_name).map(|(uuid, _)| uuid.clone()) else {
        return Ok(None);
    };
    let device = device_of_symbol(&devices, &footprints, &symbol_uuid);
    for entry in entries {
        if !entry.name.ends_with(".esym") || base_name(&entry.name) != symbol_uuid.as_str() {
            continue;
        }
        let wrap = |error: IoError| entry_error(&entry.name, error);
        let lines = parse_lines_strictly(&entry.data).map_err(wrap)?;
        let mut info = parser.parse_symbol(&lines, &device.attributes).map_err(wrap)?;
        finish_symbol(&mut info, &symbol_library_name, alias_name, &device);
        return Ok(Some(info.lib_symbol));
    }
    Ok(None)
}

pub fn enumerate_symbol_lib(library_path: &Path, log: &mut WxLog) -> Result<Vec<LibSymbol>, IoError> {
    if super::v3::is_library(library_path) {
        let library_name = fix_illegal_library_chars(&file_stem(library_path));
        let mut parser = SchParser::default();
        return super::v3::library(library_path, "SYMBOL")?.into_iter().map(|(title, doc)| {
            let mut symbol = parser.parse_symbol(&doc.symbol_lines(&title)?, &BTreeMap::new())?.lib_symbol;
            name_symbol(&mut symbol, &library_name, &title);
            Ok(symbol)
        }).collect();
    }
    if !is_project_file(library_path) {
        return Ok(Vec::new());
    }
    let project = read_project_or_device_file(library_path)?;
    let mut names = Vec::new();
    let Value::Object(symbols) = key(&project, "symbols")? else {
        return Err(type_must_be("object", key(&project, "symbols")?));
    };
    for value in symbols.values() {
        let title = match value.get("display_title") {
            Some(title) => string(title)?,
            None => string(key(value, "title")?)?,
        };
        names.push(title);
    }
    let entries = zip_entries(library_path)?;
    log_warnings(&entries, log);
    let mut parser = SchParser::default();
    let mut result = Vec::new();
    for name in names {
        if let Some(symbol) = load_symbol(&project, &entries, library_path, &name, &mut parser)? {
            result.push(symbol);
        }
    }
    for line in parser.fonts.load_info {
        log.message(&line);
    }
    Ok(result)
}

fn log_warnings(entries: &[ZipEntry], log: &mut WxLog) {
    for warning in entries.iter().filter_map(|entry| entry.warning.as_ref()) {
        log.message(warning);
    }
}

struct ProjectData {
    symbols: BTreeMap<String, SymInfo>,
    blobs: BTreeMap<String, Blob>,
}

fn load_all_data_from_project(
    project_path: &Path,
    project: &Value,
    entries: &[ZipEntry],
    parser: &mut SchParser,
    log: &mut WxLog,
) -> Result<ProjectData, IoError> {
    let mut data = ProjectData { symbols: BTreeMap::new(), blobs: BTreeMap::new() };
    let library_name = shorten_lib_name(&file_stem(project_path));
    if !extension_is(project_path, "epro") && !extension_is(project_path, "zip") {
        return Ok(data);
    }
    let symbols = titles(key(project, "symbols")?)?;
    let footprints = titles(key(project, "footprints")?)?;
    let devices = devices_map(key(project, "devices")?)?;
    for entry in entries {
        let name = entry.name.as_str();
        if !name.ends_with(".esym") && !name.ends_with(".eblob") {
            continue;
        }
        let base = base_name(name).to_string();
        let wrap = |error: IoError| entry_error(name, error);
        let mut warnings = Vec::new();
        let lines = parse_json_lines(&entry.data, name, &mut warnings);
        for warning in &warnings {
            log.message(warning);
        }
        if name.ends_with(".esym") {
            let device = device_of_symbol(&devices, &footprints, &base);
            let title = symbols.get(&base).ok_or_else(|| wrap(IoError::new("invalid map<K, T> key")))?;
            let mut info = parser.parse_symbol(&lines, &device.attributes).map_err(wrap)?;
            finish_symbol(&mut info, &library_name, title, &device);
            data.symbols.entry(base).or_insert(info);
        } else {
            for line in &lines {
                if *at(line, 0).map_err(wrap)? == "BLOB" {
                    let blob = Blob::from_json(line).map_err(wrap)?;
                    data.blobs.insert(blob.object_id.clone(), blob);
                }
            }
        }
    }
    Ok(data)
}

pub struct LoadedSchematic {
    pub schematic: Schematic,
    pub root_name: String,
    pub library_name: String,
    pub library: SymbolLib,
}

pub fn schematic_choices(path: &Path) -> Result<Vec<(String, String)>, IoError> {
    let project = read_project_or_device_file(path)?;
    Ok(project_schematics(&project)?.into_iter().map(|(id, schematic)| (id, schematic.name)).collect())
}

fn project_schematics(project: &Value) -> Result<BTreeMap<String, PrjSchematic>, IoError> {
    let value = key(project, "schematics")?;
    let Value::Object(map) = value else { return Err(type_must_be("object", value)) };
    map.iter().map(|(id, item)| Ok((id.clone(), PrjSchematic::from_json(item)?))).collect()
}

pub fn load_schematic_file(
    path: &Path,
    project_dir: &Path,
    project_name: &str,
    schematic_id: Option<&str>,
    log: &mut WxLog,
) -> Result<LoadedSchematic, IoError> {
    let library_name = shorten_lib_name(&file_stem(path));
    let mut root = Screen::new();
    root.root_page = Some("1".to_string());
    let root_uuid = root.uuid;
    let root_path = KiidPath(vec![root_uuid]);
    let mut screens = vec![LoadedScreen { file: project_dir.join(format!("{project_name}.kicad_sch")), screen: root.into() }];
    let mut sheet_screens = vec![Vec::new()];
    let empty_library = SymbolLib { version: crate::backplane::symbol_lib_file_version(), generator_version: crate::backplane::generator_version().to_string(), symbols: Vec::new(), kicad11: None };
    let finish = |screens: Vec<LoadedScreen>, sheet_screens: Vec<Vec<usize>>, root_name: String, library: SymbolLib| {
        let mut schematic = imported_schematic(screens, sheet_screens, root_uuid, project_name);
        schematic.refresh_hierarchy();
        LoadedSchematic { schematic, root_name, library_name: library_name.clone(), library }
    };
    if !extension_is(path, "epro") && !extension_is(path, "zip") {
        return Ok(finish(screens, sheet_screens, String::new(), empty_library));
    }

    let project = read_project_or_device_file(path)?;
    let schematics = project_schematics(&project)?;
    let schematic_to_load = match schematic_id {
        Some(id) => id.to_string(),
        None if schematics.len() == 1 => schematics.keys().next().expect("one schematic").clone(),
        None => {
            let choices: Vec<String> = schematics.iter().map(|(id, schematic)| format!("{id} ({})", schematic.name)).collect();
            return Err(IoError::new(format!("The project holds several schematics; set sch_id to one of: {}", choices.join(", "))));
        }
    };
    let Some(selected) = schematics.get(&schematic_to_load) else {
        return Err(IoError::new(format!("The project holds no schematic with the id '{schematic_to_load}'")));
    };
    let root_name = selected.name.clone();

    let entries = zip_entries(path)?;
    log_warnings(&entries, log);
    let mut parser = SchParser::default();
    let data = load_all_data_from_project(path, &project, &entries, &mut parser, log)?;
    let sheet_count = selected.sheets.len();
    let mut last_path = root_path.clone();
    let mut last_screen = 0;

    for entry in &entries {
        let name = entry.name.as_str();
        if !name.ends_with(".esch") {
            continue;
        }
        let mut parts: Vec<&str> = name.split('\\').collect();
        if parts.len() == 1 {
            parts = name.split('/').collect();
        }
        if parts.len() < 3 {
            continue;
        }
        let (schematic_uuid, sheet_file_name) = (parts[1], parts[2]);
        let sheet_id = sheet_file_name.rsplit_once('.').map_or("", |(before, _)| before);
        let sheet_id_number: i32 = sheet_id.parse().unwrap_or(0);
        if schematic_uuid != schematic_to_load {
            continue;
        }
        let Some(sheet) = selected.sheets.iter().find(|sheet| sheet.id == sheet_id_number) else { continue };
        let wrap = |error: IoError| entry_error(name, error);
        let mut warnings = Vec::new();
        let lines = parse_json_lines(&entry.data, name, &mut warnings);
        for warning in &warnings {
            log.message(warning);
        }
        if sheet_count > 1 {
            let file_name = format!("{sheet_id}_{}.kicad_sch", escape_string(&sheet.name, EscapeContext::Filename));
            let mut sub_sheet = new_sub_sheet(&sheet.name, &file_name, sheet_id_number.max(0) as usize);
            sub_sheet.instances.push(SheetInstance {
                path: root_path.clone(),
                page_number: sheet_id.to_string(),
                project_name: String::new(),
                variants: Default::default(),
            });
            let mut screen = Screen::new();
            let sheet_path = KiidPath(vec![root_uuid, sub_sheet.uuid]);
            parser
                .parse_schematic(&mut screen, &sheet_path, &project, &data.symbols, &data.blobs, &lines, &library_name, log)
                .map_err(wrap)?;
            sheet_screens[0].push(screens.len());
            sheet_screens.push(Vec::new());
            last_screen = screens.len();
            last_path = sheet_path;
            screens.push(LoadedScreen { file: project_dir.join(&file_name), screen: screen.into() });
            screens[0].screen.items.push(SchItem::Sheet(sub_sheet));
        } else {
            parser
                .parse_schematic(&mut screens[0].screen, &root_path, &project, &data.symbols, &data.blobs, &lines, &library_name, log)
                .map_err(wrap)?;
        }
    }

    set_references(&mut screens[last_screen].screen, &last_path);
    for loaded in &mut screens {
        fixup_junctions_after_import(&mut loaded.screen);
    }
    for line in std::mem::take(&mut parser.fonts.load_info) {
        log.message(&line);
    }
    let mut symbols = Vec::new();
    for info in data.symbols.into_values() {
        insert_by_name(&mut symbols, info.lib_symbol);
    }
    let library = SymbolLib { version: crate::backplane::symbol_lib_file_version(), generator_version: crate::backplane::generator_version().to_string(), symbols, kicad11: None };
    Ok(finish(screens, sheet_screens, root_name, library))
}
