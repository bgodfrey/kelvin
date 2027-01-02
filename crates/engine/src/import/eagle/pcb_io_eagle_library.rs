// Port of KiCad 10.0.8 pcbnew/pcb_io/eagle/pcb_io_eagle.cpp: CanReadLibrary, cacheLib, FootprintEnumerate, and
// FootprintLoad.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use crate::pcb::footprint::Footprint;

use super::super::common::wx_log::WxLog;

use super::pcb_io_eagle::{check_header, PcbIoEagle};
use super::pcb_io_eagle_elements::duplicate_footprint;
use super::xml::parse_document;

pub fn can_read_library(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("lbr")) && check_header(path)
}

fn cache_lib(path: &Path) -> PcbIoEagle {
    let mut io = PcbIoEagle::new();
    io.library_cache = true;
    io.file_name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let Ok(bytes) = fs::read(path) else { return io };
    let Ok(doc) = parse_document(&String::from_utf8_lossy(&bytes)) else { return io };
    let drawing = doc.mapped_child("drawing");
    if io.load_layer_defs(drawing.and_then(|d| d.mapped_child("layers"))).is_err() {
        return io;
    }
    io.map_eagle_layers_to_kicad(true);
    if let Some(library) = drawing.and_then(|d| d.mapped_child("library")) {
        let _ = io.load_library(library, None);
    }
    io
}

pub fn footprint_enumerate(path: &Path, log: &mut WxLog) -> Vec<String> {
    let mut io = cache_lib(path);
    log.lines.append(&mut io.log.lines);
    io.templates.into_keys().collect()
}

pub fn footprint_load(path: &Path, name: &str) -> Option<Footprint> {
    cache_lib(path).templates.get(name).map(duplicate_footprint)
}

pub fn footprints_load(path: &Path, names: &BTreeSet<String>) -> BTreeMap<String, Footprint> {
    let io = cache_lib(path);
    names.iter().filter_map(|name| Some((name.clone(), duplicate_footprint(io.templates.get(name)?)))).collect()
}
