// Port of KiCad 10.0.8 pcbnew/pcbnew_jobs_handler.cpp (JobUpgrade, JobExportFpUpgrade) and
// eeschema/eeschema_jobs_handler.cpp (JobUpgrade, JobSymUpgrade).

use std::fs;
use std::path::{Path, PathBuf};

use crate::kiid::Kiid;
use crate::pcb::export::jobs::{ERR_INVALID_INPUT_FILE, ERR_INVALID_OUTPUT_CONFLICT, ERR_UNKNOWN, JobOutcome, OK, absolute, load_board_in};
use crate::pcb::export::{Reporter, Severity};
use crate::pcb::footprint::LibId;
use crate::sch;
use crate::sch::legacy_lib::LegacyLibCache;

use super::{FpUpgrade, Job, PcbUpgrade, SchUpgrade, SymUpgrade};

pub fn run(job: &Job) -> Option<JobOutcome> {
    let mut reporter = Reporter::default();
    let code = match job {
        Job::PcbUpgrade(job) => pcb_upgrade(job, &mut reporter),
        Job::SchUpgrade(job) => sch_upgrade(job, &mut reporter),
        Job::FpUpgrade(job) => fp_upgrade(job, &mut reporter),
        Job::SymUpgrade(job) => sym_upgrade(job, &mut reporter),
        _ => return None,
    };
    Some(JobOutcome { code, reporter })
}

fn pcb_upgrade(job: &PcbUpgrade, reporter: &mut Reporter) -> i32 {
    let Some((mut board, board_file)) = load_board_in(None, &job.filename, reporter) else { return ERR_INVALID_INPUT_FILE };
    if job.force || board.file_format_version_at_load < crate::backplane::board_file_version() {
        crate::pcb::connectivity::build_connectivity(&mut board);
        if let Err(error) = crate::atomic_file::write_text(&board_file.path, &crate::pcb::write_board(&board)) {
            reporter.report(format!("Error saving board file '{}'.\n{error}", job.filename), Severity::Error);
            return ERR_UNKNOWN;
        }
        reporter.report("Successfully saved board file using the latest format\n", Severity::Info);
    } else {
        reporter.report("Board file was not updated\n", Severity::Error);
    }
    OK
}

fn stem(path: &Path) -> String {
    path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default()
}

fn upgraded_schematic(path: &Path) -> Result<(i32, String), String> {
    let source = fs::read_to_string(path).map_err(|error| error.to_string())?.replace("\r\n", "\n");
    let pro = path.with_extension("kicad_pro");
    let dir = path.parent().ok_or("a file has a directory")?;
    let alone = vec![(path.to_path_buf(), Kiid::NIL)];
    let (name, files) = match fs::read_to_string(&pro) {
        Ok(project) => {
            let name = stem(path);
            let sheets = sch::project_top_level_sheets(&project, dir, &name);
            let named = sheets.iter().any(|sheet| dir.join(&sheet.file_name) == path);
            let files = if sheets.len() > 1 && named {
                sheets.iter().map(|sheet| (dir.join(&sheet.file_name), sheet.uuid)).filter(|(file, _)| file.exists()).collect()
            } else {
                alone
            };
            (name, files)
        }
        Err(_) => (String::new(), alone),
    };
    let schematic = sch::load_top_level_sheets(&files, &name).map_err(|error| error.to_string())?;
    let screen = sch::parse_schematic(&source).map_err(|error| error.to_string())?;
    let root_version = schematic.screens[schematic.top_levels[0].screen].screen.version;
    let index = schematic.screens.iter().position(|loaded| loaded.file == path).unwrap_or(0);
    let mut context = schematic.save_context(index);
    context.ordinal_path = None;
    context.embedded = None;
    context.root_page = screen.root_page.clone();
    Ok((root_version, sch::write_screen(&screen, &context)))
}

fn sch_upgrade(job: &SchUpgrade, reporter: &mut Reporter) -> i32 {
    let path = absolute(Path::new(&job.filename));
    let (version, text) = match upgraded_schematic(&path) {
        Ok(loaded) => loaded,
        Err(_) => {
            reporter.report("Failed to load schematic\n", Severity::Error);
            return ERR_INVALID_INPUT_FILE;
        }
    };
    if !job.force && version >= crate::backplane::schematic_file_version() {
        reporter.report("Schematic file was not updated\n", Severity::Error);
        return OK;
    }
    if let Err(error) = crate::atomic_file::write_text(&path, &text) {
        reporter.report(format!("Error saving schematic file '{}'.\n{error}", path.to_string_lossy()), Severity::Error);
        return ERR_UNKNOWN;
    }
    reporter.report("Successfully saved schematic file using the latest format\n", Severity::Info);
    OK
}

fn is_footprint_library(path: &Path) -> bool {
    footprint_files(path).is_some_and(|files| !files.is_empty())
}

fn footprint_files(directory: &Path) -> Option<Vec<PathBuf>> {
    let mut files: Vec<PathBuf> = fs::read_dir(directory)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("kicad_mod")))
        .collect();
    files.sort_by_key(|path| path.file_name().map(|name| name.to_string_lossy().to_lowercase()));
    Some(files)
}

fn fp_upgrade(job: &FpUpgrade, reporter: &mut Reporter) -> i32 {
    let library = Path::new(&job.library_path);
    let kicad_library = is_footprint_library(library);
    if !job.output_library_path.is_empty() {
        let output = Path::new(&job.output_library_path);
        if output.is_file() || output.is_dir() {
            reporter.report("Output path must not conflict with existing path\n", Severity::Error);
            return ERR_INVALID_OUTPUT_CONFLICT;
        }
    } else if !kicad_library {
        reporter.report("Output path must be specified to convert legacy and non-KiCad libraries\n", Severity::Error);
        return ERR_INVALID_OUTPUT_CONFLICT;
    }
    if !kicad_library {
        reporter.report("Unable to convert library\n", Severity::Error);
        return ERR_UNKNOWN;
    }
    let Some(footprints) = load_footprints(library) else {
        reporter.report("Unable to load library\n", Severity::Error);
        return ERR_UNKNOWN;
    };
    let should_save = job.force || footprints.iter().any(|(_, footprint)| footprint.file_format_version_at_load < crate::backplane::board_file_version());
    if !should_save {
        reporter.report("Footprint library was not updated\n", Severity::Error);
        return OK;
    }
    let target = if job.output_library_path.is_empty() { library } else { Path::new(&job.output_library_path) };
    if save_footprints(&footprints, target).is_err() {
        reporter.report("Unable to save library\n", Severity::Error);
        return ERR_UNKNOWN;
    }
    OK
}

fn load_footprints(library: &Path) -> Option<Vec<(String, crate::pcb::footprint::Footprint)>> {
    let mut footprints = Vec::new();
    for file in footprint_files(library)? {
        let text = crate::richio::read_utf8_text(&file).ok()?;
        let mut footprint = crate::pcb::parse_footprint(&text).ok()?;
        let name = stem(&file);
        footprint.fpid = LibId { library: String::new(), item: name };
        let file_name = file.file_name()?.to_string_lossy().into_owned();
        footprints.push((file_name, footprint));
    }
    Some(footprints)
}

fn save_footprints(footprints: &[(String, crate::pcb::footprint::Footprint)], directory: &Path) -> std::io::Result<()> {
    if !directory.is_dir() {
        fs::create_dir(directory)?;
    }
    for (file_name, footprint) in footprints {
        crate::atomic_file::write_text(&directory.join(file_name), &crate::pcb::write_footprint(footprint))?;
    }
    Ok(())
}

enum SymbolLibraryKind {
    KicadSymbols,
    Legacy,
    Other,
}

fn symbol_library_kind(path: &Path) -> SymbolLibraryKind {
    let extension = path.extension().map(|ext| ext.to_string_lossy().to_lowercase()).unwrap_or_default();
    if extension == "kicad_sym" {
        return SymbolLibraryKind::KicadSymbols;
    }
    let starts_with_prefix = || fs::read(path).is_ok_and(|bytes| bytes.trim_ascii_start().starts_with(b"EESchema"));
    if extension == "lib" && starts_with_prefix() { SymbolLibraryKind::Legacy } else { SymbolLibraryKind::Other }
}

fn sym_upgrade(job: &SymUpgrade, reporter: &mut Reporter) -> i32 {
    let library = absolute(Path::new(&job.library_path));
    let kind = symbol_library_kind(&library);
    let output = Path::new(&job.output_library_path);
    if !job.output_library_path.is_empty() {
        if output.is_file() {
            reporter.report("Output path must not conflict with existing path\n", Severity::Error);
            return ERR_INVALID_OUTPUT_CONFLICT;
        }
    } else if !matches!(kind, SymbolLibraryKind::KicadSymbols) {
        reporter.report("Output path must be specified to convert legacy and non-KiCad libraries\n", Severity::Error);
        return ERR_INVALID_OUTPUT_CONFLICT;
    }
    match kind {
        SymbolLibraryKind::KicadSymbols => {
            let loaded = fs::read(&library).ok().and_then(|bytes| String::from_utf8(bytes).ok()).and_then(|text| sch::parse_symbol_lib(&text).ok());
            let Some(symbols) = loaded else {
                reporter.report("Unable to load library\n", Severity::Error);
                return ERR_UNKNOWN;
            };
            if !(job.force || symbols.version < crate::backplane::symbol_lib_file_version()) {
                reporter.report("Symbol library was not updated\n", Severity::Error);
                return OK;
            }
            reporter.report("Saving symbol library in updated format\n", Severity::Action);
            let target = if job.output_library_path.is_empty() { library.as_path() } else { output };
            if crate::atomic_file::write_text(target.as_ref(), &sch::write_symbol_lib(&symbols)).is_err() {
                reporter.report("Unable to save library\n", Severity::Error);
                return ERR_UNKNOWN;
            }
        }
        SymbolLibraryKind::Legacy => {
            let converted = LegacyLibCache::load(&library).map(|cache| sch::write_symbol_lib(&cache.convert()));
            match converted {
                Ok(text) if crate::atomic_file::write_text(output.as_ref(), &text).is_ok() => {}
                _ => {
                    reporter.report("Unable to convert library\n", Severity::Error);
                    return ERR_UNKNOWN;
                }
            }
        }
        SymbolLibraryKind::Other => {
            reporter.report("Unable to convert library\n", Severity::Error);
            return ERR_UNKNOWN;
        }
    }
    OK
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upgrading_a_board_that_does_not_load_reports_the_failure_and_ends_with_the_invalid_input_code() {
        let folder = crate::test_ref::scratch("upgrade-unreadable");
        let broken = folder.join("broken.kicad_pcb");
        fs::write(&broken, "(kicad_pcb (version 20241229) (general").unwrap();
        let job = Job::PcbUpgrade(PcbUpgrade { filename: broken.to_string_lossy().into_owned(), ..PcbUpgrade::default() });
        let outcome = run(&job).expect("the upgrade job has a handler");
        assert_eq!(outcome.code, ERR_INVALID_INPUT_FILE, "KiCad 10.0.8 dereferences a null board here and the process crashes");
        assert!(outcome.reporter.messages.iter().any(|(severity, message)| *severity == Severity::Error && message.starts_with("Failed to load board")), "{:?}", outcome.reporter.messages);
        assert_eq!(fs::read_to_string(&broken).unwrap(), "(kicad_pcb (version 20241229) (general", "the file is not touched");
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_board_byte_that_is_not_utf8_is_read_as_latin1_and_saved_as_utf8() {
        let folder = crate::test_ref::scratch("upgrade-latin1");
        let board = folder.join("latin1.kicad_pcb");
        fs::write(&board, b"(kicad_pcb (version 20241229) (generator \"pcbnew\") (gr_text \"h\xe9llo \xc3\xa9\" (at 1 1) (layer \"F.SilkS\")))").unwrap();
        let job = Job::PcbUpgrade(PcbUpgrade { filename: board.to_string_lossy().into_owned(), force: true, ..PcbUpgrade::default() });
        assert_eq!(run(&job).expect("the upgrade job has a handler").code, OK);
        let saved = fs::read_to_string(&board).unwrap();
        assert!(saved.contains("(gr_text \"h\u{e9}llo \u{e9}\""), "{saved}");
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn upgrading_a_board_takes_the_mask_margins_of_an_old_project_into_the_board() {
        let folder = crate::test_ref::scratch("upgrade-margins");
        let board = folder.join("old.kicad_pcb");
        fs::write(&board, "(kicad_pcb (version 20210126) (generator pcbnew))").unwrap();
        fs::write(folder.join("old.kicad_pro"), r#"{"board":{"design_settings":{"meta":{"version":1},"rules":{"solder_mask_clearance":0.0508}}}}"#).unwrap();
        let job = Job::PcbUpgrade(PcbUpgrade { filename: board.to_string_lossy().into_owned(), force: true, ..PcbUpgrade::default() });
        assert_eq!(run(&job).expect("the upgrade job has a handler").code, OK);
        let saved = fs::read_to_string(&board).unwrap();
        assert!(saved.contains("(pad_to_mask_clearance 0.0508)"), "{saved}");
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn upgrading_a_board_keeps_its_own_properties_over_the_project_text_variables() {
        let folder = crate::test_ref::scratch("upgrade-properties");
        let board = folder.join("vars.kicad_pcb");
        fs::write(&board, "(kicad_pcb (version 20241229) (generator \"pcbnew\") (property \"date\" \"2000-01-01\"))").unwrap();
        fs::write(folder.join("vars.kicad_pro"), r#"{"text_variables":{"date":"2024-01-28"}}"#).unwrap();
        let job = Job::PcbUpgrade(PcbUpgrade { filename: board.to_string_lossy().into_owned(), force: true, ..PcbUpgrade::default() });
        assert_eq!(run(&job).expect("the upgrade job has a handler").code, OK);
        let saved = fs::read_to_string(&board).unwrap();
        assert!(saved.contains("(property \"date\" \"2000-01-01\")"), "{saved}");
        let _ = fs::remove_dir_all(&folder);
    }

    #[cfg(unix)]
    #[test]
    fn a_forced_upgrade_of_a_read_only_file_is_refused_and_leaves_the_file() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let folder = crate::test_ref::scratch("upgrade-readonly");
        let board = folder.join("b.kicad_pcb");
        let schematic = folder.join("s.kicad_sch");
        let library = folder.join("l.kicad_sym");
        fs::write(&board, "(kicad_pcb (version 20241229) (generator \"pcbnew\"))").unwrap();
        fs::write(&schematic, "(kicad_sch (version 20250114) (generator \"eeschema\") (uuid \"6f8c8a12-5c1e-4b52-9b0e-0f0f0f0f0f0f\") (paper \"A4\"))").unwrap();
        fs::write(&library, "(kicad_symbol_lib (version 20241209) (generator \"kicad_symbol_editor\"))").unwrap();
        let jobs = [
            (&board, Job::PcbUpgrade(PcbUpgrade { filename: board.to_string_lossy().into_owned(), force: true, ..PcbUpgrade::default() })),
            (&schematic, Job::SchUpgrade(SchUpgrade { filename: schematic.to_string_lossy().into_owned(), force: true, ..SchUpgrade::default() })),
            (&library, Job::SymUpgrade(SymUpgrade { library_path: library.to_string_lossy().into_owned(), force: true, ..SymUpgrade::default() })),
        ];
        for (file, job) in jobs {
            let before = fs::read_to_string(file).unwrap();
            fs::set_permissions(file, fs::Permissions::from_mode(0o444)).unwrap();
            let inode = fs::metadata(file).unwrap().ino();
            let outcome = run(&job).expect("the upgrade job has a handler");
            assert_eq!(outcome.code, ERR_UNKNOWN, "{}: {:?}", file.display(), outcome.reporter.messages);
            assert_eq!((fs::read_to_string(file).unwrap(), fs::metadata(file).unwrap().ino()), (before, inode), "{}", file.display());
        }
        let _ = fs::remove_dir_all(&folder);
    }
}
