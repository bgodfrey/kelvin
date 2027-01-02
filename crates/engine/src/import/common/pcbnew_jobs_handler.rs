// Port of KiCad 10.0.8 pcbnew/pcbnew_jobs_handler.cpp (JobImport, and JobExportFpUpgrade for a foreign library) and
// pcbnew/pcb_io/pcb_io_mgr.cpp (FindPluginTypeFromBoardPath, GuessPluginTypeFromLibPath, ShowType, ConvertLibrary).
// Each importer adds one row to PLUGINS, and one to LIBRARY_PLUGINS if it reads footprint libraries, in KiCad's
// registry order.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use serde_json::{json, Value};

use crate::io_error::IoError;
use crate::core::pcb_item::BoardItem;
use crate::core::pcb_transform::{flip_item, set_footprint_orientation, FlipContext};
use crate::geom::shape::FlipDirection;
use crate::jobs::{FpUpgrade, ImportFormat, ImportReportFormat, Job, PcbImport};
use crate::pcb::board::Board;
use crate::pcb::export::jobs::{JobOutcome, ERR_INVALID_INPUT_FILE, ERR_INVALID_OUTPUT_CONFLICT, ERR_UNKNOWN, OK};
use crate::pcb::footprint::Footprint;
use crate::pcb::layer::F_CU;
use crate::pcb::trigo::ANGLE_0;
use crate::pcb::export::{Reporter, Severity};
use crate::pcb::track::BoardTrack;

use super::super::{allegro, altium, cadstar, eagle, easyeda, easyedapro, fabmaster, geda_pcb, kicad_legacy, odb, pads, pcad};
use super::layer_mapping::LayerMapping;
use super::render_cache::fill_footprint_render_caches;
use super::string_utils::replace_illegal_file_name_chars;
use super::wx_log::WxLog;

pub struct ImportPlugin {
    pub format: ImportFormat,
    pub name: &'static str,
    pub can_read_board: fn(&Path) -> bool,
    pub load_board: fn(&Path, &mut WxLog) -> Result<Board, LoadError>,
    pub load_board_mapped: Option<fn(&Path, &mut WxLog, &mut LayerMapping) -> Result<Board, LoadError>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LoadError {
    Io(IoError),
    NoBoard,
    Unhandled(UnhandledException),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UnhandledException {
    pub class: &'static str,
    pub what: &'static str,
}

const EXIT_UNHANDLED_EXCEPTION: i32 = -1;

const FILE_TYPE_NONE: i32 = 18;

fn can_read_kicad_board(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("kicad_pcb")) && fs::read_to_string(path).is_ok_and(|text| crate::pcb::is_valid_board_header(&text))
}

fn load_kicad_board(path: &Path) -> Result<Board, LoadError> {
    let text = fs::read_to_string(path).map_err(|error| LoadError::Io(error.into()))?;
    crate::pcb::parse_board(&text).map_err(|error| LoadError::Io(error.into()))
}

pub const PLUGINS: &[ImportPlugin] = &[
    ImportPlugin { format: ImportFormat::Auto, name: "KiCad", can_read_board: can_read_kicad_board, load_board: |path, _| load_kicad_board(path), load_board_mapped: None },
    ImportPlugin {
        format: ImportFormat::Auto,
        name: "Legacy",
        can_read_board: kicad_legacy::board::can_read_board,
        load_board: |path, log| kicad_legacy::board::load_board_file(path, log).map_err(LoadError::Io),
        load_board_mapped: None,
    },
    ImportPlugin {
        format: ImportFormat::Auto,
        name: "Allegro",
        can_read_board: allegro::can_read_board,
        load_board: |path, log| allegro::load_board_file(path, log).map_err(LoadError::Io),
        load_board_mapped: Some(|path, log, mapping| allegro::load_board_file_mapped(path, log, mapping).map_err(LoadError::Io)),
    },
    ImportPlugin {
        format: ImportFormat::Auto,
        name: "Altium Circuit Maker",
        can_read_board: altium::circuit_maker::can_read_board,
        load_board: |path, log| altium::circuit_maker::load_board_for_job(path, log).map_err(LoadError::Io),
        load_board_mapped: Some(|path, log, mapping| altium::circuit_maker::load_board_in_project(path, &[], log, mapping).map_err(LoadError::Io)),
    },
    ImportPlugin {
        format: ImportFormat::Auto,
        name: "Altium Circuit Studio",
        can_read_board: altium::circuit_studio::can_read_board,
        load_board: |path, log| altium::circuit_studio::load_board_for_job(path, log).map_err(LoadError::Io),
        load_board_mapped: Some(|path, log, mapping| altium::circuit_studio::load_board_in_project(path, &[], log, mapping).map_err(LoadError::Io)),
    },
    ImportPlugin {
        format: ImportFormat::Altium,
        name: "Altium Designer",
        can_read_board: altium::designer::can_read_board,
        load_board: |path, log| altium::designer::load_board_for_job(path, log).map_err(LoadError::Io),
        load_board_mapped: Some(|path, log, mapping| altium::designer::load_board_in_project(path, &[], log, mapping).map_err(LoadError::Io)),
    },
    ImportPlugin {
        format: ImportFormat::Cadstar,
        name: cadstar::pcb_io::FORMAT_NAME,
        can_read_board: cadstar::pcb_io::can_read_board,
        load_board: |path, log| cadstar::pcb_io::load_board(path, log).map_err(LoadError::Io),
        load_board_mapped: Some(|path, log, mapping| cadstar::pcb_io::load_board_mapped(path, log, mapping).map_err(LoadError::Io)),
    },
    ImportPlugin {
        format: ImportFormat::Eagle,
        name: "Eagle",
        can_read_board: eagle::pcb_io_eagle::can_read_board,
        load_board: |path, log| eagle::pcb_io_eagle::load_board(path, log).map_err(LoadError::Io),
        load_board_mapped: None,
    },
    ImportPlugin {
        format: ImportFormat::Auto,
        name: "EasyEDA / JLCEDA Std",
        can_read_board: easyeda::pcb::can_read_board,
        load_board: |path, log| easyeda::pcb::load_board_for_job(path, log).map_err(LoadError::Io),
        load_board_mapped: None,
    },
    ImportPlugin {
        format: ImportFormat::Auto,
        name: "EasyEDA / JLCEDA Pro",
        can_read_board: easyedapro::pcb::can_read_board,
        load_board: easyedapro::pcb::load_board_for_job,
        load_board_mapped: None,
    },
    ImportPlugin {
        format: ImportFormat::Fabmaster,
        name: "Fabmaster",
        can_read_board: fabmaster::can_read_board,
        load_board: |path, log| fabmaster::load_board(path, log).map_err(LoadError::Io),
        load_board_mapped: None,
    },
    ImportPlugin {
        format: ImportFormat::Auto,
        name: "gEDA / Lepton EDA",
        can_read_board: geda_pcb::can_read_board,
        load_board: |path, log| geda_pcb::load_board_file(path, log).map_err(LoadError::Io),
        load_board_mapped: None,
    },
    ImportPlugin {
        format: ImportFormat::Pcad,
        name: "P-Cad",
        can_read_board: pcad::can_read_board,
        load_board: |path, log| pcad::load_board_file(path, log).map_err(LoadError::Io),
        load_board_mapped: None,
    },
    ImportPlugin {
        format: ImportFormat::Solidworks,
        name: "Solidworks PCB",
        can_read_board: altium::solidworks::can_read_board,
        load_board: |path, log| altium::solidworks::load_board_for_job(path, log).map_err(LoadError::Io),
        load_board_mapped: Some(|path, log, mapping| altium::solidworks::load_board_in_project(path, &[], log, mapping).map_err(LoadError::Io)),
    },
    ImportPlugin {
        format: ImportFormat::PadsAscii,
        name: "PADS",
        can_read_board: pads::pcb_io_pads::can_read_board,
        load_board: |path, log| pads::pcb_io_pads::load_board(path, log).map_err(LoadError::Io),
        load_board_mapped: None,
    },
    ImportPlugin {
        format: ImportFormat::Auto,
        name: "ODB++",
        can_read_board: odb::can_read_board,
        load_board: |path, log| odb::load_board(path, log).map_err(LoadError::Io),
        load_board_mapped: None,
    },
];

pub fn run(job: &Job) -> Option<JobOutcome> {
    let mut reporter = Reporter::default();
    let code = match job {
        Job::PcbImport(job) if job.format == ImportFormat::Auto || PLUGINS.iter().any(|p| p.format == job.format) => {
            job_import(job, &mut reporter)
        }
        Job::FpUpgrade(job) => {
            let plugin = LIBRARY_PLUGINS.iter().find(|p| (p.can_read_library)(Path::new(&job.library_path)))?;
            job_export_fp_upgrade(job, plugin, &mut reporter)
        }
        _ => return None,
    };
    Some(JobOutcome { code, reporter })
}

#[derive(Debug)]
pub struct LibraryPlugin {
    pub name: &'static str,
    pub can_read_library: fn(&Path) -> bool,
    pub footprint_enumerate: fn(&Path, &mut WxLog) -> Result<Vec<String>, IoError>,
    pub footprint_load: fn(&Path, &str, &mut WxLog) -> Result<Option<Footprint>, IoError>,
    pub footprints_load: Option<fn(&Path, &BTreeSet<String>) -> Result<BTreeMap<String, Footprint>, IoError>>,
}

pub const LIBRARY_PLUGINS: &[LibraryPlugin] = &[
    LibraryPlugin {
        name: "Legacy",
        can_read_library: |path| path.is_file() && path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("mod")),
        footprint_enumerate: |path, _| kicad_legacy::library::footprint_enumerate(path),
        footprint_load: |path, name, _| kicad_legacy::library::footprint_load(path, name),
        footprints_load: Some(kicad_legacy::library::footprints_load),
    },
    LibraryPlugin {
        name: "Altium Designer",
        can_read_library: altium::designer::can_read_library,
        footprint_enumerate: |path, _| altium::designer::footprint_enumerate(path),
        footprint_load: |path, name, log| altium::designer::footprint_load(path, name, log),
        footprints_load: Some(altium::designer::footprints_load),
    },
    LibraryPlugin {
        name: cadstar::pcb_io::FORMAT_NAME,
        can_read_library: cadstar::pcb_io::can_read_board,
        footprint_enumerate: |path, log| {
            let footprints = cadstar::pcb_io::load_library(path, log)?;
            Ok(footprints.into_iter().map(|footprint| footprint.fpid.item).collect())
        },
        footprint_load: |path, name, _| {
            let footprints = cadstar::pcb_io::load_library(path, &mut WxLog::default())?;
            Ok(footprints.into_iter().find(|footprint| footprint.fpid.item == name))
        },
        footprints_load: Some(|path, names| {
            let footprints = cadstar::pcb_io::load_library(path, &mut WxLog::default())?;
            Ok(footprints.into_iter().rev().map(|footprint| (footprint.fpid.item.clone(), footprint)).filter(|(name, _)| names.contains(name)).collect())
        }),
    },
    LibraryPlugin {
        name: "Eagle",
        can_read_library: eagle::pcb_io_eagle_library::can_read_library,
        footprint_enumerate: |path, log| Ok(eagle::pcb_io_eagle_library::footprint_enumerate(path, log)),
        footprint_load: |path, name, _| Ok(eagle::pcb_io_eagle_library::footprint_load(path, name)),
        footprints_load: Some(|path, names| Ok(eagle::pcb_io_eagle_library::footprints_load(path, names))),
    },
    LibraryPlugin {
        name: "EasyEDA / JLCEDA Std",
        can_read_library: easyeda::pcb::can_read_board,
        footprint_enumerate: |path, log| easyeda::pcb::footprint_enumerate(path, log),
        footprint_load: |path, name, _| easyeda::pcb::footprint_load(path, name),
        footprints_load: None,
    },
    LibraryPlugin {
        name: "EasyEDA / JLCEDA Pro",
        can_read_library: easyedapro::pcb::can_read_library,
        footprint_enumerate: |path, _| easyedapro::pcb::footprint_enumerate(path),
        footprint_load: |path, name, _| easyedapro::pcb::footprint_load(path, name),
        footprints_load: None,
    },
    LibraryPlugin {
        name: "gEDA / Lepton EDA",
        can_read_library: geda_pcb::can_read_library,
        footprint_enumerate: |path, log| geda_pcb::footprint_enumerate(path, log),
        footprint_load: |path, name, log| geda_pcb::footprint_load(path, name, log),
        footprints_load: None,
    },
];

fn job_export_fp_upgrade(job: &FpUpgrade, plugin: &LibraryPlugin, reporter: &mut Reporter) -> i32 {
    let output = Path::new(&job.output_library_path);
    if job.output_library_path.is_empty() {
        reporter.report("Output path must be specified to convert legacy and non-KiCad libraries\n".to_string(), Severity::Error);
        return ERR_INVALID_OUTPUT_CONFLICT;
    }
    if output.exists() {
        reporter.report("Output path must not conflict with existing path\n".to_string(), Severity::Error);
        return ERR_INVALID_OUTPUT_CONFLICT;
    }
    if !convert_library(plugin, Path::new(&job.library_path), output, reporter) {
        reporter.report("Unable to convert library\n".to_string(), Severity::Info);
        return ERR_UNKNOWN;
    }
    OK
}

pub(crate) fn convert_library(plugin: &LibraryPlugin, old_path: &Path, new_path: &Path, reporter: &mut Reporter) -> bool {
    if fs::create_dir(new_path).is_err() && !new_path.is_dir() {
        return false;
    }
    let mut log = WxLog::default();
    let names = (plugin.footprint_enumerate)(old_path, &mut log);
    report_log(&mut log, reporter);
    let Ok(names) = names else { return false };
    for name in names {
        let loaded = (plugin.footprint_load)(old_path, &name, &mut log);
        report_log(&mut log, reporter);
        let Ok(footprint) = loaded else { return false };
        let Some(mut footprint) = footprint.map(saved_footprint) else { continue };
        fill_footprint_render_caches(&Board::default(), &mut footprint);
        let file = format!("{}.kicad_mod", replace_illegal_file_name_chars(&footprint.fpid.item, '_'));
        if crate::atomic_file::write_text(&new_path.join(file), &crate::pcb::write_footprint(&footprint)).is_err() {
            reporter.report(format!("Footprint \"{name}\" can't be saved. Skipped\n"), Severity::Warning);
        }
    }
    true
}

pub(crate) fn saved_footprint(mut footprint: Footprint) -> Footprint {
    let context = FlipContext::new(&Board::default());
    set_footprint_orientation(&mut footprint, ANGLE_0, context.max_error);
    if footprint.layer == F_CU {
        return footprint;
    }
    let pos = footprint.pos;
    let mut item = BoardItem::Footprint(footprint);
    flip_item(&mut item, pos, FlipDirection::LeftRight, &context);
    let BoardItem::Footprint(flipped) = item else { unreachable!("a flip keeps the item kind") };
    flipped
}

fn report_log(log: &mut WxLog, reporter: &mut Reporter) {
    for line in log.lines.drain(..) {
        reporter.report(line, Severity::Error);
    }
}

fn native(path: &str) -> String {
    if cfg!(windows) { path.replace('/', "\\") } else { path.to_string() }
}

fn file_name(path: &str) -> String {
    Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn job_import(job: &PcbImport, reporter: &mut Reporter) -> i32 {
    let plugin = if job.format == ImportFormat::Auto {
        PLUGINS.iter().find(|p| (p.can_read_board)(Path::new(&job.input_file)))
    } else {
        PLUGINS.iter().find(|p| p.format == job.format)
    };
    if !Path::new(&job.input_file).is_file() {
        reporter.report(format!("Input file not found: '{}'\n", job.input_file), Severity::Error);
        return ERR_INVALID_INPUT_FILE;
    }
    let Some(plugin) = plugin else {
        reporter.report(format!("No plugin found for file type 'UNKNOWN ({FILE_TYPE_NONE})'\n"), Severity::Error);
        return ERR_UNKNOWN;
    };
    let output_path = if job.base.output_path.is_empty() {
        native(&Path::new(&job.input_file).with_extension("kicad_pcb").to_string_lossy())
    } else {
        job.base.output_path.clone()
    };
    reporter.report(format!("Importing '{}' using {} format...\n", job.input_file, plugin.name), Severity::Info);
    let mut log = WxLog::default();
    let loaded = (plugin.load_board)(Path::new(&job.input_file), &mut log);
    if let Err(LoadError::Unhandled(exception)) = &loaded {
        log.error(&format!("Unhandled exception class: {}  what: {}", exception.class, exception.what));
    }
    report_log(&mut log, reporter);
    let board = match loaded {
        Ok(board) => board,
        Err(LoadError::Io(error)) => {
            reporter.report(format!("Error during import: {error}\n"), Severity::Error);
            return ERR_UNKNOWN;
        }
        Err(LoadError::NoBoard) => {
            reporter.report("Failed to load board\n".to_string(), Severity::Error);
            return ERR_INVALID_INPUT_FILE;
        }
        Err(LoadError::Unhandled(_)) => return EXIT_UNHANDLED_EXCEPTION,
    };
    if let Err(error) = crate::atomic_file::write_text(Path::new(&output_path), &crate::pcb::write_board(&board)) {
        reporter.report(format!("Error during import: {error}\n"), Severity::Error);
        return ERR_UNKNOWN;
    }
    reporter.report(format!("Successfully saved imported board to '{output_path}'\n"), Severity::Info);
    if job.report_format != ImportReportFormat::None {
        write_report(job, plugin.name, &output_path, &board, reporter);
    }
    OK
}

fn write_report(job: &PcbImport, format_name: &str, output_path: &str, board: &Board, reporter: &mut Reporter) {
    let footprints = board.footprints.len();
    let vias = board.tracks.iter().filter(|t| matches!(t, BoardTrack::Via(_))).count();
    let tracks = board.tracks.len() - vias;
    let zones = board.zones.len();
    let text = if job.report_format == ImportReportFormat::Json {
        let layers: BTreeMap<String, Value> = board
            .enabled_layers
            .seq()
            .map(|layer| (board.layer_name(layer), json!({ "kicad_layer": layer.name(), "method": "auto" })))
            .collect();
        let report = json!({
            "source_file": file_name(&job.input_file),
            "source_format": format_name,
            "output_file": file_name(output_path),
            "layer_mapping": layers,
            "statistics": { "footprints": footprints, "tracks": tracks, "vias": vias, "zones": zones },
            "warnings": [],
            "errors": [],
        });
        let dump = serde_json::to_string_pretty(&report).expect("a report serialises");
        if job.report_file.is_empty() { format!("{dump}\n") } else { dump }
    } else {
        format!(
            "Import Report\n=============\n\nSource file: {}\nSource format: {format_name}\nOutput file: {}\n\nStatistics:\n  Footprints: {footprints}\n  Tracks: {tracks}\n  Vias: {vias}\n  Zones: {zones}\n",
            file_name(&job.input_file),
            file_name(output_path)
        )
    };
    if job.report_file.is_empty() {
        reporter.report(text, Severity::Info);
    } else {
        let mut log = WxLog::default();
        log.write_file(Path::new(&job.report_file), text.as_bytes());
        report_log(&mut log, reporter);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_detection_imports_a_kicad_board_by_loading_and_saving_it() {
        let dir = crate::test_ref::scratch("import-kicad");
        let input = dir.join("in.kicad_pcb");
        let output = dir.join("out.kicad_pcb");
        let text = crate::pcb::write_board(&Board::default());
        fs::write(&input, &text).unwrap();
        fs::write(dir.join("not.kicad_pcb"), "(kicad_sch (version 1))").unwrap();
        assert!(can_read_kicad_board(&input) && !can_read_kicad_board(&dir.join("not.kicad_pcb")));
        let mut job = PcbImport::default();
        job.input_file = input.to_string_lossy().into_owned();
        job.base.output_path = output.to_string_lossy().into_owned();
        let outcome = run(&Job::PcbImport(job)).expect("the import job runs");
        assert_eq!(outcome.code, OK, "{:?}", outcome.reporter.messages);
        assert!(outcome.reporter.messages.iter().any(|(_, message)| message.contains("using KiCad format")));
        assert_eq!(fs::read_to_string(&output).unwrap(), crate::richio::text_mode(&crate::pcb::write_board(&crate::pcb::parse_board(&text).unwrap())));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn imported_design_rules_and_a_report_that_cannot_be_written_are_named_as_in_kicad() {
        const EAGLE: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<eagle version="9.6.2"><drawing><layers><layer number="1" name="Top" color="4" fill="1" visible="yes" active="yes"/><layer number="16" name="Bottom" color="1" fill="1" visible="yes" active="yes"/></layers>
<board><classes><class number="0" name="default" width="0" drill="0"></class><class number="1" name="power" width="0" drill="0"><clearance class="1" value="0.5"/></class></classes></board></drawing></eagle>
"#;
        const PADS: &str = "!PADS-POWERPCB-V9.0-METRIC! DESIGN DATABASE ASCII FILE 1.0\n*PCB*\nUNITS 1\n*DIFFPAIR*\nDIFFPAIR USB D_P D_N 0.2 0.15\n*END*\n";
        let dir = crate::test_ref::scratch("rules");
        for (input, format, source) in [("eagle.brd", ImportFormat::Eagle, EAGLE), ("pads.asc", ImportFormat::PadsAscii, PADS)] {
            let input = dir.join(input);
            fs::write(&input, source).unwrap();
            let rules = input.with_extension("kicad_dru");
            let mut job = PcbImport::default();
            job.input_file = input.to_string_lossy().into_owned();
            job.format = format;
            job.base.output_path = dir.join("out.kicad_pcb").to_string_lossy().into_owned();
            let outcome = run(&Job::PcbImport(job.clone())).unwrap();
            assert!(rules.is_file() && !outcome.reporter.messages.iter().any(|(_, message)| message.contains("can't open")), "{:?}", outcome.reporter.messages);

            fs::remove_file(&rules).unwrap();
            fs::create_dir(&rules).unwrap();
            job.report_format = ImportReportFormat::Text;
            job.report_file = dir.join("nowhere").join("report.txt").to_string_lossy().into_owned();
            let outcome = run(&Job::PcbImport(job.clone())).unwrap();
            for lost in [rules.to_string_lossy().into_owned(), job.report_file.clone()] {
                let said = format!("Error: can't open file '{lost}' (error ");
                assert!(outcome.reporter.messages.iter().any(|(severity, message)| *severity == Severity::Error && message.contains(&said)), "{said} {:?}", outcome.reporter.messages);
            }
            assert_eq!(outcome.code, OK);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_footprint_that_a_library_conversion_cannot_save_is_named() {
        let dir = crate::test_ref::scratch("skipped-footprint");
        let long = "N".repeat(300);
        let mut library = format!("PCBNEW-LibModule-V1  1/1/2026\nUnits mm\n$INDEX\nGOOD\n{long}\n$EndINDEX\n");
        for name in ["GOOD", long.as_str()] {
            library.push_str(&format!("$MODULE {name}\nPo 0 0 0 15 00000000 00000000 ~~\nLi {name}\nSc 0\nAR \nOp 0 0 0\nT0 0 0 1 1 0 0.15 N V 21 N \"REF**\"\nT1 0 0 1 1 0 0.15 N V 21 N \"VAL**\"\n$EndMODULE {name}\n"));
        }
        library.push_str("$EndLIBRARY\n");
        fs::write(dir.join("old.mod"), library).unwrap();
        let mut job = FpUpgrade::default();
        job.library_path = dir.join("old.mod").to_string_lossy().into_owned();
        job.output_library_path = dir.join("new.pretty").to_string_lossy().into_owned();
        let outcome = run(&Job::FpUpgrade(job)).unwrap();
        assert_eq!(outcome.code, OK);
        assert!(dir.join("new.pretty").join("GOOD.kicad_mod").is_file());
        assert_eq!(outcome.reporter.messages, vec![(Severity::Warning, format!("Footprint \"{long}\" can't be saved. Skipped\n"))]);
        let _ = fs::remove_dir_all(&dir);
    }
}
