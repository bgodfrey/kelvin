use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use kelvin_engine::import::common::wx_log::WxLog;
use kelvin_engine::import::pads::sch_io::can_read_schematic_file;
use kelvin_engine::import::pads::sch_load::load_schematic_file;
use kelvin_engine::import::pads::sch_parser::PadsSchParser;
use kelvin_engine::sch::hierarchy::Schematic;
use kelvin_engine::sch::{parse_schematic, write_screen};

use crate::fs_util::{oracle_dir, ref_dir};
use crate::import_eagle::{check_import, safe_name, ItemCounts};
use crate::import_gate::{file_name, file_stem, fixtures, listed_files, no_symbols, root_page_pdf, run_sch, Tally};

const CORPUS_DIR: &str = "kicad/qa/data/eeschema/plugins/pads";
const LIBRARY_NAME: &str = "pads_import";

pub const KICAD_REFUSES_ITS_OUTPUT: &[&str] = &["issue23420_codepage_schematic.txt"];

fn corpus() -> Vec<PathBuf> {
    listed_files(&[ref_dir().join(CORPUS_DIR), fixtures("padslogic")], &["txt", "asc"])
}

pub fn run(args: &[&str]) -> ExitCode {
    run_sch("import-pads", args, sch_compare)
}

fn source_counts(file: &Path) -> Result<Vec<(ItemCounts, bool)>, String> {
    let mut parser = PadsSchParser::new();
    if !parser.parse(file) {
        return Err("the parser fails".to_string());
    }
    let mut sheet_numbers = parser.get_sheet_numbers();
    if sheet_numbers.is_empty() {
        sheet_numbers.insert(1);
    }
    let mut pages = Vec::new();
    if sheet_numbers.len() > 1 {
        pages.push(([0; 4], true));
    }
    for sheet in sheet_numbers {
        let symbols = parser.get_parts_on_sheet(sheet).iter().filter(|part| parser.get_symbol_def(&part.symbol_name).is_some()).count();
        let lines: usize = parser
            .get_signals_on_sheet(sheet)
            .iter()
            .flat_map(|signal| &signal.wires)
            .map(|wire| wire.vertices.windows(2).filter(|pair| round(pair[0].x) != round(pair[1].x) || round(pair[0].y) != round(pair[1].y)).count())
            .sum();
        let junctions = parser.tied_dots.iter().filter(|dot| dot.sheet_number == sheet).count();
        pages.push(([symbols, lines, junctions, 0], false));
    }
    Ok(pages)
}

fn round(value: f64) -> i64 {
    value.round() as i64
}

fn renumber_shared_identifiers(schematic: &mut Schematic) -> usize {
    let mut shared = 0;
    for index in 0..schematic.screens.len() {
        let mut seen = std::collections::BTreeSet::new();
        let duplicates = schematic.screens[index].screen.items.iter().filter(|item| !seen.insert(item.uuid())).count();
        if duplicates == 0 {
            continue;
        }
        shared += duplicates;
        let text = write_screen(&schematic.screens[index].screen, &schematic.save_context(index));
        schematic.screens[index].screen = parse_schematic(&text).expect("Kelvin reads the page that it writes").into();
    }
    shared
}

fn sch_compare(filter: Option<&str>, pdf: bool) -> ExitCode {
    let mut tally = Tally::default();
    for file in corpus() {
        let name = file_name(&file);
        if filter.is_some_and(|f| !name.contains(f)) {
            continue;
        }
        if !can_read_schematic_file(&file) {
            tally.refuse(&name, "not a PADS Logic file");
            continue;
        }
        let private = oracle_dir("import-pads-sch").join(safe_name(&name));
        let _ = fs::remove_dir_all(&private);
        let stem = file_stem(&file);
        let mut log = WxLog::default();
        let mut imported = match load_schematic_file(&file, &private, &stem, &mut log) {
            Ok(imported) => imported,
            Err(error) => {
                tally.fail(&name, format_args!("the import fails: {error}"));
                continue;
            }
        };
        let shared_identifiers = renumber_shared_identifiers(&mut imported.schematic);
        let mut problems = Vec::new();
        let counts = check_import(&imported.schematic, LIBRARY_NAME, &no_symbols(), &private, &mut problems);
        match source_counts(&file) {
            Ok(pages) if pages.len() == counts.len() => {
                for (index, (ours, (theirs, root))) in counts.iter().zip(&pages).enumerate() {
                    let sheet_symbols = if *root { imported.schematic.screens[index].screen.sheets().count() } else { 0 };
                    if ours[0] < theirs[0] || ours[1] != theirs[1] || ours[2] != theirs[2] || (*root && sheet_symbols == 0) {
                        problems.push(format!("page {}: items {ours:?}, source {theirs:?}, sheet symbols {sheet_symbols}", index + 1));
                    }
                }
            }
            Ok(pages) => problems.push(format!("{} pages, the source gives {}", counts.len(), pages.len())),
            Err(error) => problems.push(format!("source counts: {error}")),
        }
        let refuses = KICAD_REFUSES_ITS_OUTPUT.contains(&name.as_str());
        if refuses {
            let refused = |problem: &String| problem.starts_with("KiCad did not re-save") || (problem.starts_with("kicad-cli upgrade of ") && problem.contains("ended with exit code 3"));
            let expected = |problem: &String| problem.contains("contains an invalid character") || refused(problem);
            if !problems.is_empty() && problems.iter().all(expected) && problems.iter().any(refused) {
                problems.clear();
            } else {
                problems.push("KiCad reads the page that its importer writes, or the refusals differ".to_string());
            }
        }
        if pdf && !refuses {
            problems.extend(root_page_pdf(&private, &imported.schematic));
        }
        tally.case(&name, &problems, format_args!(
            "pages {}, items {counts:?}, subpart separator {:?}, shared identifiers {shared_identifiers}, log lines {}, KiCad refuses its own page {refuses}",
            counts.len(),
            imported.subpart_id_separator,
            log.lines.len(),
        ));
    }
    tally.finish("import-pads sch", "not a PADS Logic file")
}
