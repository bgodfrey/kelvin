// Port of KiCad 10.0.8 eeschema/eeschema_jobs_handler.cpp (JobSymUpgrade for a foreign library) and
// eeschema/sch_io/sch_io_mgr.cpp (ConvertLibrary). Each importer that reads symbol libraries adds one row to
// SYMBOL_LIBRARY_PLUGINS, in KiCad's registry order.

use std::path::Path;

use crate::font::strings::{escape_string, EscapeContext};
use crate::jobs::{Job, SymUpgrade};
use crate::pcb::export::jobs::{JobOutcome, ERR_INVALID_OUTPUT_CONFLICT, ERR_UNKNOWN, OK};
use crate::pcb::export::{Reporter, Severity};
use crate::sch::lib_symbol::LibSymbol;
use crate::sch::{write_symbol_lib, SymbolLib};

use super::super::{altium, cadstar, eagle, easyeda, easyedapro, pads};
use crate::database::sch_io_database::can_read_library as can_read_database_library;
use crate::http_lib::sch_io_http_lib::can_read_library as can_read_http_library;
use super::wx_log::WxLog;

pub struct SymbolLibraryPlugin {
    pub name: &'static str,
    pub can_read_library: fn(&Path) -> bool,
    pub enumerate_symbol_lib: fn(&Path, &mut WxLog) -> Result<Vec<LibSymbol>, String>,
}

pub const SYMBOL_LIBRARY_PLUGINS: &[SymbolLibraryPlugin] = &[
    SymbolLibraryPlugin {
        name: "Altium Designer",
        can_read_library: altium::sch_lib::can_read_library,
        enumerate_symbol_lib: altium::sch_lib::enumerate_symbol_lib,
    },
    SymbolLibraryPlugin {
        name: cadstar::sch_io::FORMAT_NAME,
        can_read_library: cadstar::sch_io::can_read_library,
        enumerate_symbol_lib: |path, log| cadstar::sch_io::enumerate_symbol_lib(path, log).map_err(|e| e.0),
    },
    SymbolLibraryPlugin {
        name: "Eagle",
        can_read_library: eagle::sch_io_eagle_library::can_read_library,
        enumerate_symbol_lib: |path, log| eagle::sch_io_eagle_library::enumerate_symbol_lib(path, log).map_err(|e| e.to_string()),
    },
    SymbolLibraryPlugin {
        name: "EasyEDA / JLCEDA Std",
        can_read_library: easyeda::sch::can_read_schematic_file,
        enumerate_symbol_lib: |path, _log| easyeda::sch::enumerate_symbols(path).map_err(|e| e.0),
    },
    SymbolLibraryPlugin {
        name: "EasyEDA / JLCEDA Pro",
        can_read_library: easyedapro::pcb::can_read_library,
        enumerate_symbol_lib: |path, log| easyedapro::sch::enumerate_symbol_lib(path, log).map_err(|e| e.0),
    },
    SymbolLibraryPlugin {
        name: pads::sch_io::FORMAT_NAME,
        can_read_library: pads::sch_io::can_read_library,
        enumerate_symbol_lib: |path, _log| pads::sch_io::enumerate_symbol_lib(path),
    },
    SymbolLibraryPlugin {
        name: "Database library",
        can_read_library: can_read_database_library,
        enumerate_symbol_lib: |_, _| Err(LIVE_BACKEND.to_string()),
    },
    SymbolLibraryPlugin {
        name: "HTTP library",
        can_read_library: can_read_http_library,
        enumerate_symbol_lib: |_, _| Err(LIVE_BACKEND.to_string()),
    },
];

const LIVE_BACKEND: &str = "A database or HTTP library is a live backend, not a symbol file";

pub fn run(job: &Job) -> Option<JobOutcome> {
    let Job::SymUpgrade(job) = job else { return None };
    let plugin = SYMBOL_LIBRARY_PLUGINS.iter().find(|p| (p.can_read_library)(Path::new(&job.library_path)))?;
    let mut reporter = Reporter::default();
    let code = job_sym_upgrade(job, plugin, &mut reporter);
    Some(JobOutcome { code, reporter })
}

fn job_sym_upgrade(job: &SymUpgrade, plugin: &SymbolLibraryPlugin, reporter: &mut Reporter) -> i32 {
    if job.output_library_path.is_empty() {
        reporter.report("Output path must be specified to convert legacy and non-KiCad libraries\n".to_string(), Severity::Error);
        return ERR_INVALID_OUTPUT_CONFLICT;
    }
    if Path::new(&job.output_library_path).is_file() {
        reporter.report("Output path must not conflict with existing path\n".to_string(), Severity::Error);
        return ERR_INVALID_OUTPUT_CONFLICT;
    }
    let mut log = WxLog::default();
    let converted = convert_library(plugin, Path::new(&job.library_path), Path::new(&job.output_library_path), &mut log);
    for line in log.lines {
        reporter.report(line, Severity::Error);
    }
    if !converted {
        reporter.report("Unable to convert library\n".to_string(), Severity::Info);
        return ERR_UNKNOWN;
    }
    OK
}

pub fn insert_by_name(symbols: &mut Vec<LibSymbol>, symbol: LibSymbol) {
    match symbols.iter().position(|existing| existing.name == symbol.name) {
        Some(index) => symbols[index] = symbol,
        None => symbols.push(symbol),
    }
}

pub(crate) fn convert_library(plugin: &SymbolLibraryPlugin, old_path: &Path, new_path: &Path, log: &mut WxLog) -> bool {
    let Ok(symbols) = (plugin.enumerate_symbol_lib)(old_path, log) else { return false };
    let mut converted: Vec<LibSymbol> = Vec::new();
    for derived in [false, true] {
        for symbol in symbols.iter().filter(|s| s.is_derived == derived) {
            let mut symbol = symbol.clone();
            symbol.name = escape_string(&symbol.name, EscapeContext::LibId);
            symbol.lib_id.item_name = symbol.name.clone();
            insert_by_name(&mut converted, symbol);
        }
    }
    let library = SymbolLib {
        kicad11: None,
        version: crate::backplane::symbol_lib_file_version(),
        generator_version: crate::backplane::generator_version().to_string(),
        symbols: converted,
    };
    crate::atomic_file::write_text(Path::new(&new_path), &write_symbol_lib(&library)).is_ok()
}
