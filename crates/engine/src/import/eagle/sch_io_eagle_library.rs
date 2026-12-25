// Port of KiCad 10.0.8 eeschema/sch_io/eagle/sch_io_eagle.cpp: CanReadLibrary, loadXmlDocument, ensureLoadedLibrary,
// loadDrawing for a library file, and EnumerateSymbolLib.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use crate::sch::lib_symbol::LibSymbol;

use super::super::common::wx_log::WxLog;
use super::parser::{EagleError, Result};
use super::pcb_io_eagle::check_header;
use super::sch_io_eagle_symbols::{load_library, EagleLibrary, LibraryContext};
use super::sch_parser::EagleDoc;
use super::xml::{parse_document, XmlNode};

pub fn can_read_library(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("lbr")) && check_header(path)
}

pub(super) fn load_xml_document(path: &Path, log: &mut WxLog) -> Result<XmlNode> {
    let shown = path.display().to_string();
    let bytes = fs::read(path).map_err(|_| EagleError::Io(format!("Unable to read file '{shown}'.").into()))?;
    let text = String::from_utf8_lossy(&bytes);
    let first_line = text.split('\n').next().unwrap_or("").trim_end_matches('\r');
    if !first_line.starts_with("<?xml") && !first_line.starts_with("<!--") && !first_line.starts_with("<eagle ") {
        return Err(EagleError::Io(format!(
            "'{shown}' is an Eagle binary-format file; only Eagle XML-format files can be imported."
        ).into()));
    }
    match parse_document(&text) {
        Ok(doc) => Ok(doc),
        Err(error) => {
            log.error(&error.to_string());
            let retried = format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE eagle SYSTEM \"eagle.dtd\">\n{text}");
            parse_document(&retried).map_err(|error| {
                log.error(&error.to_string());
                EagleError::Io(format!("Unable to read file '{shown}'.").into())
            })
        }
    }
}

pub fn enumerate_symbol_lib(path: &Path, log: &mut WxLog) -> Result<Vec<LibSymbol>> {
    let lib_name = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let root = load_xml_document(path, log)?;
    let doc = EagleDoc::parse(&root)?;
    let mut eagle_library = EagleLibrary { name: lib_name.clone(), ..EagleLibrary::default() };
    let Some(drawing) = &doc.drawing else { return Ok(Vec::new()) };
    if let Some(library) = &drawing.library {
        let mut user_value = HashMap::new();
        let mut reports = Vec::new();
        let context = LibraryContext { footprint_lib_name: &lib_name, cache: None, user_value: &mut user_value, reports: &mut reports };
        let loaded = load_library(library, &mut eagle_library, context);
        for report in &reports {
            log.message(report);
        }
        loaded?;
    }
    Ok(eagle_library.kicad_symbols.into_values().collect())
}
