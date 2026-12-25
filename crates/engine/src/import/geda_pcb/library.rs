// Port of KiCad 10.0.8 pcbnew/pcb_io/geda/pcb_io_geda.cpp: GPCB_FPL_CACHE (Load, parseFOOTPRINT) and the footprint
// library entry points FootprintEnumerate and FootprintLoad of a gEDA footprint folder.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::io_error::IoError;
use crate::import::common::wx_log::WxLog;
use crate::pcb::board::Board;
use crate::pcb::footprint::{Footprint, LibId};
use crate::pcb::item::Drawing;
use crate::pcb::text::FieldId;

use super::board::{element_arc, element_line, element_pad, element_pin, field_is_empty, is_keyword, set_element_texts, set_field_text, unit_for};
use super::parameters::{parse_parameters, LineReader, NEW_GPCB_UNIT_CONV};

const LIBRARY_EXTENSION: &str = "fp";

type R<T> = Result<T, IoError>;

fn has_footprint_extension(name: &str) -> bool {
    Path::new(name).extension().is_some_and(|extension| extension.eq_ignore_ascii_case(LIBRARY_EXTENSION))
}

pub fn can_read_library(path: &Path) -> bool {
    fs::read_dir(path).is_ok_and(|entries| {
        entries.flatten().any(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()) && has_footprint_extension(&entry.file_name().to_string_lossy()))
    })
}

fn parse_error(problem: &str, source: &str, reader: &LineReader) -> IoError {
    IoError::new(format!("{problem} in '{source}', line {}, offset 0.", reader.line_number()))
}

fn parse_footprint(bytes: &[u8], source: &str, log: &mut WxLog) -> R<Footprint> {
    let board = Board::default();
    let mut reader = LineReader::new(bytes);
    let mut footprint = Footprint::new();
    if !reader.read_line() {
        return Err(IoError::new(format!("{source}: empty file")));
    }
    let parameters = parse_parameters(&mut reader);
    let count = parameters.len();
    if parameters.first().is_none_or(|keyword| !is_keyword(keyword, "Element")) {
        let keyword = parameters.first().map_or("", String::as_str);
        return Err(parse_error(&format!("Unknown token '{keyword}'"), source, &reader));
    }
    if !(10..=14).contains(&count) {
        return Err(parse_error(&format!("Element token contains {count} parameters."), source, &reader));
    }
    let mut conv_unit = unit_for(&parameters, NEW_GPCB_UNIT_CONV);
    set_element_texts(&mut footprint, &parameters);
    if field_is_empty(&footprint, FieldId::Value) {
        set_field_text(&mut footprint, FieldId::Value, "VAL**");
    }
    if field_is_empty(&footprint, FieldId::Reference) {
        set_field_text(&mut footprint, FieldId::Reference, "REF**");
    }
    while reader.read_line() {
        let parameters = parse_parameters(&mut reader);
        let keyword = match parameters.first().map(String::as_str) {
            None | Some("(") => continue,
            Some(")") => break,
            Some(keyword) => keyword,
        };
        let count = parameters.len();
        conv_unit = unit_for(&parameters, conv_unit);
        let wrong_count = |name: &str, reader: &LineReader| parse_error(&format!("{name} token contains {count} parameters."), source, reader);
        if is_keyword(keyword, "ElementLine") {
            let Ok(line) = parameters.as_slice().try_into() else { return Err(wrong_count("ElementLine", &reader)) };
            footprint.drawings.insert(0, Drawing::Shape(element_line(line, conv_unit, &footprint)?));
        } else if is_keyword(keyword, "ElementArc") {
            let Ok(arc) = parameters.as_slice().try_into() else { return Err(wrong_count("ElementArc", &reader)) };
            footprint.drawings.insert(0, Drawing::Shape(element_arc(arc, conv_unit, &footprint)?));
        } else if is_keyword(keyword, "Pad") {
            if !(10..=13).contains(&count) {
                return Err(wrong_count("Pad", &reader));
            }
            match element_pad(&board, &parameters, conv_unit, &footprint)? {
                Some(pad) => footprint.pads.insert(0, pad),
                None => log.error(&format!("Invalid zero-sized pad ignored in\nfile: {source}")),
            }
        } else if is_keyword(keyword, "Pin") {
            if !(8..=12).contains(&count) {
                return Err(wrong_count("Pin", &reader));
            }
            if let Some(pad) = element_pin(&board, &parameters, conv_unit, &footprint)? {
                footprint.pads.insert(0, pad);
            }
        }
    }
    crate::import::easyedapro::pcb_board::auto_position_fields(&board, &mut footprint);
    Ok(footprint)
}

struct Cache {
    footprints: BTreeMap<String, Footprint>,
    files: BTreeMap<String, PathBuf>,
}

fn load_cache(path: &Path, log: &mut WxLog) -> R<Cache> {
    let entries = fs::read_dir(path).map_err(|_| IoError::new(format!("Footprint library '{}' not found.", path.display())))?;
    let mut files: Vec<_> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()) && has_footprint_extension(&entry.file_name().to_string_lossy()))
        .map(|entry| entry.path())
        .collect();
    files.sort_by_key(|file| file.file_name().map(|name| name.to_string_lossy().to_lowercase()));
    let mut cache = Cache { footprints: BTreeMap::new(), files: BTreeMap::new() };
    let mut problems = Vec::new();
    let folder = if cfg!(windows) { path.to_string_lossy().replace('/', "\\") } else { path.to_string_lossy().into_owned() };
    for file in files {
        let source = format!("{folder}/{}", file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default());
        let parsed = fs::read(&file)
            .map_err(|_| IoError::new(format!("Unable to open filename '{source}' for reading")))
            .and_then(|bytes| parse_footprint(&bytes, &source, log));
        match parsed {
            Ok(mut footprint) => {
                let name = file.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
                footprint.fpid = LibId { library: String::new(), item: name.clone() };
                if !cache.footprints.contains_key(&name) {
                    cache.files.insert(name.clone(), file.clone());
                    cache.footprints.insert(name, footprint);
                }
            }
            Err(error) => problems.push(error.into()),
        }
    }
    if problems.iter().all(String::is_empty) { Ok(cache) } else { Err(IoError::new(problems.join("\n\n"))) }
}

pub fn footprint_enumerate(path: &Path, log: &mut WxLog) -> R<Vec<String>> {
    let cache = load_cache(path, log)?;
    Ok(cache.footprints.into_keys().collect())
}

pub fn footprint_load(path: &Path, name: &str, log: &mut WxLog) -> R<Option<Footprint>> {
    let mut cache = load_cache(path, log)?;
    Ok(cache.footprints.remove(name))
}

fn is_directory_writable(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|metadata| !metadata.permissions().readonly())
}

pub fn footprint_delete(path: &Path, name: &str, log: &mut WxLog) -> R<()> {
    let cache = load_cache(path, log)?;
    if !is_directory_writable(path) {
        return Err(IoError::new(format!("Library '{}' is read only.", path.display())));
    }
    let Some(file) = cache.files.get(name) else {
        return Err(IoError::new(format!("Library '{}' has no footprint '{name}'.", path.display())));
    };
    let _ = fs::remove_file(file);
    Ok(())
}

pub fn delete_library(path: &Path) -> R<bool> {
    if !path.is_dir() {
        return Ok(false);
    }
    if !is_directory_writable(path) {
        return Err(IoError::new(format!("Insufficient permissions to delete folder '{}'.", path.display())));
    }
    let entries: Vec<_> = fs::read_dir(path)?.flatten().collect();
    if entries.iter().any(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir())) {
        return Err(IoError::new(format!("Library folder '{}' has unexpected sub-folders.", path.display())));
    }
    let files: Vec<PathBuf> = entries.iter().map(|entry| entry.path()).collect();
    for file in &files {
        if file.extension().is_none_or(|extension| extension != "kicad_mod") {
            return Err(IoError::new(format!("Unexpected file '{}' found in library '{}'.", file.display(), path.display())));
        }
    }
    for file in &files {
        let _ = fs::remove_file(file);
    }
    fs::remove_dir(path).map_err(|_| IoError::new(format!("Footprint library '{}' cannot be deleted.", path.display())))?;
    Ok(true)
}
