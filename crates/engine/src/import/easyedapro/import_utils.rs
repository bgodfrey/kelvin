// Port of KiCad 10.0.8 common/io/easyedapro/easyedapro_import_utils.cpp.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

use crate::io_error::IoError;
use crate::font::strings::{escape_string, EscapeContext};
use crate::import::easyeda::pcb::strip_bom;
use crate::import::easyeda::zip::{self, ZipEntry};
use crate::pcb::footprint::LibId;
use crate::pcb::units::format_g;

pub fn fix_illegal_library_chars(name: &str) -> String {
    name.chars().map(|c| if c < ' ' || c == '\\' || c == ':' { '_' } else { c }).collect()
}

pub fn shorten_lib_name(project_name: &str) -> String {
    let shortened = project_name.replace("ProProject_", "").replace("ProDocument_", "");
    let shortened: String = shortened.chars().take(10).collect();
    fix_illegal_library_chars(&format!("{shortened}-easyedapro"))
}

pub fn to_kicad_lib_id(lib_name: &str, lib_reference: &str) -> LibId {
    let lib_name = fix_illegal_library_chars(lib_name);
    let lib_reference = escape_string(lib_reference, EscapeContext::LibId);
    let key = if lib_name.is_empty() { lib_reference } else { format!("{lib_name}:{lib_reference}") };
    LibId::parse(&key)
}

pub fn zip_entries(file_name: &Path) -> Result<Vec<ZipEntry>, IoError> {
    let shown = file_name.to_string_lossy();
    let bytes = std::fs::read(file_name).map_err(|_| IoError::new(format!("Cannot read ZIP archive '{shown}'")))?;
    zip::read_entries(&bytes).map_err(|_| IoError::new(format!("Cannot read ZIP archive '{shown}'")))
}

pub(super) fn parse_json(bytes: &[u8]) -> Result<Value, IoError> {
    serde_json::from_slice(strip_bom(bytes)).map_err(|error| IoError::new(error.to_string()))
}

pub fn find_json_file(zip_file_name: &Path, file_names: &[&str]) -> Result<Value, IoError> {
    for entry in zip_entries(zip_file_name).unwrap_or_default() {
        if file_names.contains(&entry.name.as_str()) {
            return parse_json(&entry.data).map_err(|error| IoError::new(format!("JSON error reading '{}': {error}", entry.name)));
        }
    }
    Ok(Value::Null)
}

pub fn read_project_or_device_file(zip_file_name: &Path) -> Result<Value, IoError> {
    let json = find_json_file(zip_file_name, &["project.json", "device.json", "footprint.json", "symbol.json"])?;
    if !json.is_null() {
        return Ok(json);
    }
    Err(IoError::new(format!(
        "'{}' does not appear to be a valid EasyEDA (JLCEDA) Pro project or library file. Cannot find project.json or device.json.",
        zip_file_name.to_string_lossy()
    )))
}

pub fn base_name(name: &str) -> &str {
    let file = name.rsplit(['\\', '/']).next().unwrap_or(name);
    file.split('.').next().unwrap_or(file)
}

fn read_lines(bytes: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(bytes).replace("\r\n", "\n").replace('\r', "\n");
    text.split('\n').map(str::to_string).collect()
}

fn line_warning(line: usize, source: &str, error: &IoError) -> String {
    format!("Warning: Cannot parse JSON line {line} in '{source}': {error}")
}

pub fn parse_json_lines(bytes: &[u8], source: &str, log: &mut Vec<String>) -> Vec<Value> {
    let mut lines = Vec::new();
    for (index, line) in read_lines(bytes).iter().enumerate() {
        if line.is_empty() {
            lines.push(Value::Null);
            continue;
        }
        match parse_json(line.as_bytes()) {
            Ok(json) => lines.push(json),
            Err(error) => log.push(line_warning(index + 1, source, &error)),
        }
    }
    lines
}

pub fn parse_json_lines_with_separation(bytes: &[u8], source: &str, log: &mut Vec<String>) -> Vec<Vec<Value>> {
    let mut blocks = vec![Vec::new()];
    for (index, line) in read_lines(bytes).iter().enumerate() {
        if line.is_empty() {
            blocks.push(Vec::new());
            continue;
        }
        match parse_json(line.as_bytes()) {
            Ok(json) => blocks.last_mut().expect("there is always a block").push(json),
            Err(error) => log.push(line_warning(index + 1, source, &error)),
        }
    }
    blocks
}

pub fn any_map_to_string_map(input: &serde_json::Map<String, Value>) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for (key, value) in input {
        match value {
            Value::String(text) => {
                map.insert(key.clone(), text.clone());
            }
            Value::Number(number) => {
                map.insert(key.clone(), format_g(number.as_f64().unwrap_or(0.0), 6));
            }
            _ => {}
        }
    }
    map
}
