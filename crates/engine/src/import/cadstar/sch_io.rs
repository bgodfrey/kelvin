// Port of KiCad 10.0.8 eeschema/sch_io/cadstar/sch_io_cadstar_archive.cpp.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::io_error::IoError;
use crate::import::common::wx_log::WxLog;
use crate::sch::lib_symbol::LibSymbol;

use super::archive::Result;
use super::parts_lib_parser::check_file_header;
use super::sch_loader::load_parts_lib;

pub const FORMAT_NAME: &str = "CADSTAR Schematic Archive";
const FP_LIB_NAME: &str = "cadstarpcblib";

pub fn can_read_library(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("lib")) && check_file_header(path)
}

pub fn enumerate_symbol_lib(library_path: &Path, log: &mut WxLog) -> Result<Vec<LibSymbol>> {
    let csafn = find_csa_file(library_path)?;
    let mut lib_cache = BTreeMap::new();
    for sym in load_parts_lib(&csafn, library_path, FP_LIB_NAME, log)? {
        lib_cache.entry(sym.name.clone()).or_insert(sym);
    }
    Ok(lib_cache.into_values().collect())
}

fn find_csa_file(library_path: &Path) -> Result<PathBuf> {
    let same_name = library_path.with_extension("csa");
    if same_name.is_file() {
        return Ok(same_name);
    }
    let symbol = same_name.with_file_name("symbol.csa");
    if symbol.is_file() {
        return Ok(symbol);
    }
    let folder = library_path.parent().unwrap_or(Path::new("."));
    find_first_csa(folder).ok_or_else(|| {
        IoError::new(format!("Cannot find the .csa file corresponding to library '{}'.", library_path.display()))
    })
}

fn find_first_csa(folder: &Path) -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && path.extension().is_some_and(|e| e.eq_ignore_ascii_case("csa")))
        .collect();
    found.sort_by_key(|path| path.file_name().map(|n| n.to_string_lossy().to_uppercase()));
    found.into_iter().next()
}
