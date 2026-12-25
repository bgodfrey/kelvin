use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::Duration;

use kelvin_engine::import::cadstar::sch_load::load_schematic_file;
use kelvin_engine::import::cadstar::sch_parser::CadstarSchArchive;
use kelvin_engine::import::cadstar::sch_schematic::{BlockType, SymbolVariantType};
use kelvin_engine::import::common::wx_log::WxLog;

use crate::fs_util::{oracle_dir, ref_dir};
use crate::import_eagle::{check_import, safe_name, ItemCounts};
use crate::import_gate::{file_name, file_stem, fixtures, listed_files, root_page_pdf, run_sch, Tally};

const CORPUS_DIR: &str = "kicad/qa/data/eeschema/io/cadstar";

pub const EXPECTED_ERRORS: &[(&str, &str)] = &[
    ("issue14447_arc_connection.csa", "The CADSTAR schematic might be corrupt: there is no root sheet."),
    ("c2lib.csa", "The CADSTAR schematic might be corrupt: there is no root sheet."),
    ("c2v8.csa", "The CADSTAR schematic might be corrupt: there is no root sheet."),
];

fn corpus() -> Vec<PathBuf> {
    listed_files(&[ref_dir().join(CORPUS_DIR), fixtures("cadstar")], &["csa"])
}

pub fn run(args: &[&str]) -> ExitCode {
    run_sch("import-cadstar", args, sch_compare)
}

fn source_counts(file: &Path) -> Result<ItemCounts, String> {
    let archive = CadstarSchArchive::parse(&fs::read(file).map_err(|error| error.to_string())?).map_err(|error| error.0)?;
    let schematic = &archive.schematic;
    let masters = schematic.symbols.values().filter(|sym| sym.variant_id.is_empty() || sym.variant_parent_symbol_id == sym.id);
    let symbols = masters
        .clone()
        .filter(|sym| sym.is_component || (sym.is_symbol_variant && sym.symbol_variant.type_ == SymbolVariantType::GlobalSignal))
        .count();
    let signal_refs = masters.filter(|sym| sym.is_symbol_variant && sym.symbol_variant.type_ == SymbolVariantType::SignalRef).count();
    let parent_terminals: usize =
        schematic.blocks.values().filter(|block| block.type_ == BlockType::Parent).map(|block| block.terminals.len()).sum();
    let nets = schematic.nets.values();
    let lines = nets.clone().map(|net| net.connections.len()).sum::<usize>() + schematic.buses.len();
    let junctions = nets.clone().map(|net| net.junctions.len()).sum();
    let net_labels: usize = nets.map(|net| net.bus_terminals.len() + net.danglers.len()).sum();
    Ok([symbols, lines, junctions, schematic.buses.len() + signal_refs + parent_terminals + net_labels])
}

pub(crate) fn export_pdf(private: &Path, root_page: &str) -> Option<String> {
    let pdf = private.join(format!("{root_page}.pdf"));
    let mut command = crate::kicad_cli::command();
    command.args(["sch", "export", "pdf", "--output"]).arg(&pdf).arg(private.join(root_page));
    pdf_problem(command, &pdf, root_page, PDF_LIMIT)
}

const PDF_LIMIT: Duration = Duration::from_secs(600);

fn pdf_problem(mut command: Command, pdf: &Path, root_page: &str, limit: Duration) -> Option<String> {
    command.stdout(Stdio::null()).stderr(Stdio::null());
    if let Err(reason) = crate::oracle_run::run_oracle_writing(&mut command, limit, pdf) {
        return Some(format!("kicad-cli sch export pdf of {root_page}: {reason}"));
    }
    println!("  drawing: {}", pdf.display());
    None
}

fn sch_compare(filter: Option<&str>, pdf: bool) -> ExitCode {
    let mut tally = Tally::default();
    for file in corpus() {
        let name = file_name(&file);
        if filter.is_some_and(|f| !name.contains(f)) {
            continue;
        }
        let private = oracle_dir("import-cadstar-sch").join(safe_name(&name));
        let _ = fs::remove_dir_all(&private);
        let stem = file_stem(&file);
        let expected_error = EXPECTED_ERRORS.iter().find(|(file, _)| *file == name).map(|(_, message)| *message);
        let mut log = WxLog::default();
        let imported = match (load_schematic_file(&file, &private, &stem, &mut log), expected_error) {
            (Ok(imported), None) => imported,
            (Err(error), Some(message)) if error.0 == message => {
                tally.refuse(&name, format_args!("refused as KiCad refuses it: {message}"));
                continue;
            }
            (Err(error), _) => {
                tally.fail(&name, format_args!("the import fails: {}", error.0));
                continue;
            }
            (Ok(_), Some(message)) => {
                tally.fail(&name, format_args!("the import succeeds, KiCad refuses it: {message}"));
                continue;
            }
        };
        let mut problems = Vec::new();
        let counts = check_import(&imported.schematic, &imported.library_name, &imported.library, &private, &mut problems);
        let ours = counts.iter().fold([0; 4], |total, page| std::array::from_fn(|i| total[i] + page[i]));
        match source_counts(&file) {
            Ok(theirs) if ours[0] == theirs[0] && ours.iter().zip(&theirs).all(|(a, b)| a >= b) => {}
            Ok(theirs) => problems.push(format!("items {ours:?}, archive {theirs:?}")),
            Err(error) => problems.push(format!("archive counts: {error}")),
        }
        if pdf {
            problems.extend(root_page_pdf(&private, &imported.schematic));
        }
        tally.case(&name, &problems, format_args!(
            "pages {}, items {counts:?}, library symbols {}, text variables {}, bus aliases {:?}, log lines {}",
            counts.len(),
            imported.library.symbols.len(),
            imported.text_vars.len(),
            imported.bus_aliases.keys().collect::<Vec<_>>(),
            log.lines.len(),
        ));
    }
    let code = tally.finish("import-cadstar sch", "refused as KiCad refuses them");
    println!("{}", crate::oracle_run::child_process_line());
    code
}

