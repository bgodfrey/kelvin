// Port of KiCad 10.0.8 pcbnew/pcb_io/easyedapro/pcb_io_easyedapro.cpp.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

use crate::io_error::IoError;
use crate::import::common::render_cache::fill_render_caches;
use crate::import::common::pcbnew_jobs_handler::{LoadError, UnhandledException};
use crate::import::common::wx_log::WxLog;
use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;

use super::import_utils::{
    base_name, parse_json_lines, parse_json_lines_with_separation, read_project_or_device_file, shorten_lib_name,
    to_kicad_lib_id, zip_entries,
};
use super::json::{at, key, size, string};
use super::parser::{Blob, PcbAttr, Poured, IMPORT_POURED_ECOP};
use super::pcb_board::{auto_position_fields, parse_board};
use super::pcb_parser::{parse_footprint, reference_field, value_field, FontLog};

#[derive(Debug, Clone, PartialEq)]
pub enum LoadFailure {
    Io(IoError),
    NoBoard,
    ChooserNotSet,
}

impl From<IoError> for LoadFailure {
    fn from(error: IoError) -> LoadFailure {
        LoadFailure::Io(error)
    }
}

fn lower_name(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

pub fn can_read_board(path: &Path) -> bool {
    let name = lower_name(path);
    if name.ends_with(".epro") {
        return true;
    }
    if name.ends_with(".zip") {
        let Ok(bytes) = std::fs::read(path) else { return false };
        let Ok(entries) = crate::import::easyeda::zip::read_entries(&bytes) else { return false };
        return entries.iter().any(|entry| entry.name == "project.json");
    }
    false
}

#[derive(Debug, Default)]
pub struct ProjectData {
    pub footprints: BTreeMap<String, Footprint>,
    pub blobs: BTreeMap<String, Blob>,
    pub poured: BTreeMap<String, Vec<(String, Poured)>>,
}

pub fn entry_error(name: &str, error: IoError) -> IoError {
    let name = if cfg!(windows) { name.replace('/', "\\") } else { name.to_string() };
    if error.message().starts_with("[json.exception") {
        IoError::new(format!("JSON error reading '{name}': {error}"))
    } else {
        IoError::new(format!("Error reading '{name}': {error}"))
    }
}

pub fn load_all_data_from_project(project_path: &Path, project: &Value, log: &mut Vec<String>) -> Result<ProjectData, IoError> {
    let mut data = ProjectData::default();
    let stem = project_path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let fp_lib_name = shorten_lib_name(&stem);
    for entry in zip_entries(project_path)? {
        log.extend(entry.warning);
        let name = entry.name.as_str();
        if !name.ends_with(".efoo") && !name.ends_with(".eblob") && !name.ends_with(".ecop") {
            continue;
        }
        let base = base_name(name).to_string();
        let lines = parse_json_lines(&entry.data, name, log);
        let wrap = |error: IoError| entry_error(name, error);
        if name.ends_with(".efoo") {
            let fp_data = key(key(project, "footprints").map_err(wrap)?, &base).map_err(wrap)?;
            let fp_title = string(key(fp_data, "title").map_err(wrap)?).map_err(wrap)?;
            let mut footprint = parse_footprint(project, &base, &lines).map_err(wrap)?;
            footprint.fpid = to_kicad_lib_id(&fp_lib_name, &fp_title);
            data.footprints.entry(base).or_insert(footprint);
        } else if name.ends_with(".eblob") {
            for line in &lines {
                if *at(line, 0).map_err(wrap)? == "BLOB" {
                    let blob = Blob::from_json(line).map_err(wrap)?;
                    data.blobs.insert(blob.object_id.clone(), blob);
                }
            }
        } else if IMPORT_POURED_ECOP {
            for line in &lines {
                if *at(line, 0).map_err(wrap)? == "POURED" {
                    if !at(line, 2).map_err(wrap)?.is_string() {
                        continue;
                    }
                    let poured = Poured::from_json(line).map_err(wrap)?;
                    data.poured.entry(base.clone()).or_default().push((poured.parent_id.clone(), poured));
                }
            }
        }
    }
    Ok(data)
}

fn block_head(block: &[Value]) -> Result<(String, Value), IoError> {
    let mut doc_type = String::new();
    let mut head = Value::Null;
    for line in block {
        if size(line) < 2 {
            continue;
        }
        let Some(Value::String(line_type)) = line.get(0) else { continue };
        match line_type.as_str() {
            "DOCTYPE" => {
                if let Value::String(value) = at(line, 1)? {
                    doc_type = value.clone();
                }
            }
            "HEAD" => {
                if at(line, 1)?.is_object() {
                    head = at(line, 1)?.clone();
                }
            }
            _ => {}
        }
    }
    Ok((doc_type, head))
}

fn base64(text: &str) -> String {
    crate::project::drawing_sheet::base64::encode(text.as_bytes())
}

pub fn load_board_for_job(path: &Path, log: &mut WxLog) -> Result<Board, LoadError> {
    load_board_with_pcb_id(path, None, log)
}

pub fn load_board_with_pcb_id(path: &Path, pcb_id: Option<&str>, log: &mut WxLog) -> Result<Board, LoadError> {
    let mut load_info = Vec::new();
    let result = load_board_of(path, pcb_id, &mut load_info);
    for message in &load_info {
        log.message(message);
    }
    result.map_err(|failure| match failure {
        LoadFailure::Io(error) => LoadError::Io(error),
        LoadFailure::NoBoard => LoadError::NoBoard,
        LoadFailure::ChooserNotSet => LoadError::Unhandled(BAD_FUNCTION_CALL),
    })
}

pub fn pcb_of_schematic(path: &Path, schematic_id: Option<&str>) -> Result<String, IoError> {
    let project = read_project_or_device_file(path)?;
    let names = |field: &str| project.get(field).and_then(Value::as_object).map(|map| map.keys().cloned().collect::<Vec<_>>()).unwrap_or_default();
    let mut combinations: Vec<(String, String)> = Vec::new();
    if let Some(boards) = project.get("boards").and_then(Value::as_object) {
        for board in boards.values() {
            let text = |field: &str| board.get(field).and_then(Value::as_str).unwrap_or_default().to_string();
            combinations.push((text("pcb"), text("schematic")));
        }
    }
    for pcb in names("pcbs") {
        if !combinations.iter().any(|(used, _)| *used == pcb) {
            combinations.push((pcb, String::new()));
        }
    }
    for schematic in names("schematics") {
        if !combinations.iter().any(|(_, used)| *used == schematic) {
            combinations.push((String::new(), schematic));
        }
    }
    Ok(match schematic_id.filter(|id| !id.is_empty()) {
        Some(id) => combinations.iter().find(|(_, schematic)| schematic == id).map(|(pcb, _)| pcb.clone()).unwrap_or_default(),
        None if combinations.len() == 1 => combinations[0].0.clone(),
        None => String::new(),
    })
}

const BAD_FUNCTION_CALL: UnhandledException = UnhandledException { class: "class std::bad_function_call", what: "bad function call" };

pub fn load_board(path: &Path, load_info: &mut Vec<String>) -> Result<Board, LoadFailure> {
    load_board_of(path, None, load_info)
}

fn load_board_of(path: &Path, pcb_id: Option<&str>, load_info: &mut Vec<String>) -> Result<Board, LoadFailure> {
    let mut board = Board::default();
    let mut fonts = FontLog::default();
    let result = load_into(&mut board, path, pcb_id, &mut fonts);
    load_info.append(&mut fonts.load_info);
    result?;
    fill_render_caches(&mut board);
    Ok(board)
}

fn load_into(board: &mut Board, path: &Path, pcb_id: Option<&str>, fonts: &mut FontLog) -> Result<(), LoadFailure> {
    let extension = path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
    if extension != "epro" && extension != "zip" {
        return Ok(());
    }
    let project = read_project_or_device_file(path)?;
    let pcb_to_load = match pcb_id {
        Some(id) => id.to_string(),
        None => {
            let pcbs = key(&project, "pcbs")?;
            let Value::Object(pcbs) = pcbs else {
                return Err(IoError::new(format!("[json.exception.type_error.302] type must be object, but is {}", super::json::type_name(pcbs))).into());
            };
            if pcbs.len() != 1 {
                return Err(LoadFailure::ChooserNotSet);
            }
            pcbs.keys().next().expect("one board").clone()
        }
    };
    if pcb_to_load.is_empty() {
        return Err(LoadFailure::NoBoard);
    }
    let mut data = load_all_data_from_project(path, &project, &mut fonts.load_info)?;
    for entry in zip_entries(path)? {
        let entry_name = entry.name.as_str();
        if !entry_name.ends_with(".epcb") || base_name(entry_name) != pcb_to_load {
            continue;
        }
        let wrap = |error: IoError| entry_error(entry_name, error);
        let pcb_uuid = base_name(entry_name).to_string();
        let blocks = parse_json_lines_with_separation(&entry.data, entry_name, &mut fonts.load_info);
        if blocks.is_empty() {
            continue;
        }
        let mut pcb_block = None;
        if blocks.len() > 1 {
            let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let fp_lib_name = shorten_lib_name(&stem);
            for (index, block) in blocks.iter().enumerate() {
                let (doc_type, head) = block_head(block).map_err(wrap)?;
                if doc_type == "FOOTPRINT" {
                    let fp_uuid = string(key(&head, "uuid").map_err(wrap)?).map_err(wrap)?;
                    let fp_title = string(key(&head, "title").map_err(wrap)?).map_err(wrap)?;
                    let mut footprint = parse_footprint(&project, &fp_uuid, block).map_err(wrap)?;
                    footprint.fpid = to_kicad_lib_id(&fp_lib_name, &fp_title);
                    data.footprints.entry(fp_uuid).or_insert(footprint);
                } else if doc_type == "PCB" {
                    pcb_block = Some(index);
                }
            }
        }
        let lines = &blocks[pcb_block.unwrap_or(0)];
        let poured = data.poured.get(&base64(&format!("{pcb_uuid}_0"))).cloned().unwrap_or_default();
        parse_board(board, &project, &data.footprints, &data.blobs, &poured, lines, fonts).map_err(wrap)?;
        break;
    }
    Ok(())
}

fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    path.extension().is_some_and(|e| extensions.contains(&e.to_string_lossy().as_ref()))
}

fn footprint_title(data: &Value) -> Result<String, IoError> {
    match data.get("display_title") {
        Some(title) => string(title),
        None => string(key(data, "title")?),
    }
}

pub fn can_read_library(path: &Path) -> bool {
    super::v3::is_library(path) || path.extension().is_some_and(|extension| ["elibz", "epro", "zip"].iter().any(|known| extension.eq_ignore_ascii_case(known)))
}

pub fn footprint_enumerate(library_path: &Path) -> Result<Vec<String>, IoError> {
    if super::v3::is_library(library_path) {
        return Ok(super::v3::library(library_path, "FOOTPRINT")?.into_keys().collect());
    }
    let mut names = Vec::new();
    if has_extension(library_path, &["efoo"]) {
        let bytes = std::fs::read(library_path).unwrap_or_default();
        for line in String::from_utf8_lossy(&bytes).replace("\r\n", "\n").split('\n') {
            if !line.contains("ATTR") {
                continue;
            }
            let js: Value = serde_json::from_slice(crate::import::easyeda::pcb::strip_bom(line.as_bytes()))
                .map_err(|error| IoError::new(format!("[json.exception.parse_error.101] {error}")))?;
            if *at(&js, 0)? == "ATTR" && *at(&js, 7)? == "Footprint" {
                names.push(string(at(&js, 8)?)?);
            }
        }
    } else if has_extension(library_path, &["elibz", "epro", "zip"]) {
        let project = read_project_or_device_file(library_path)?;
        let Value::Object(footprints) = key(&project, "footprints")? else { return Ok(names) };
        for data in footprints.values() {
            names.push(footprint_title(data)?);
        }
    }
    Ok(names)
}

pub fn footprint_load(library_path: &Path, footprint_name: &str) -> Result<Option<Footprint>, IoError> {
    let finish = |mut footprint: Footprint| {
        footprint.fpid = to_kicad_lib_id("", footprint_name);
        reference_field(&mut footprint).text.base.visible = true;
        let value = value_field(&mut footprint);
        value.text.base.text = footprint_name.to_string();
        value.text.base.visible = true;
        auto_position_fields(&Board::default(), &mut footprint);
        footprint
    };
    if super::v3::is_library(library_path) {
        let mut docs = super::v3::library(library_path, "FOOTPRINT")?;
        return docs.remove(footprint_name)
            .map(|doc| parse_footprint(&Value::Null, "", &doc.footprint_lines()?).map(finish)).transpose();
    }
    let mut ignored = Vec::new();
    if has_extension(library_path, &["efoo"]) {
        let bytes = std::fs::read(library_path).unwrap_or_default();
        let lines = parse_json_lines(&bytes, &library_path.to_string_lossy(), &mut ignored);
        for js in &lines {
            if *at(js, 0)? == "ATTR" {
                let attr = PcbAttr::from_json(js)?;
                if attr.key == "Footprint" && attr.value != footprint_name {
                    return Ok(None);
                }
            }
        }
        let footprint = parse_footprint(&Value::Null, "", &lines)?;
        return Ok(Some(finish(footprint)));
    }
    if has_extension(library_path, &["elibz", "epro", "zip"]) {
        let project = read_project_or_device_file(library_path)?;
        let mut fp_uuid = None;
        if let Value::Object(footprints) = key(&project, "footprints")? {
            for (uuid, data) in footprints {
                if footprint_title(data)? == footprint_name {
                    fp_uuid = Some(uuid.clone());
                    break;
                }
            }
        }
        let Some(fp_uuid) = fp_uuid else {
            return Err(IoError::new(format!(
                "Footprint '{footprint_name}' not found in project '{}'",
                library_path.to_string_lossy()
            )));
        };
        for entry in zip_entries(library_path)? {
            if !entry.name.ends_with(".efoo") || base_name(&entry.name) != fp_uuid {
                continue;
            }
            let lines = parse_json_lines(&entry.data, &entry.name, &mut ignored);
            let footprint = parse_footprint(&project, &fp_uuid, &lines).map_err(|error| entry_error(&entry.name, error))?;
            return Ok(Some(finish(footprint)));
        }
    }
    Ok(None)
}
