use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use kelvin_engine::sch::hierarchy::Schematic;
use kelvin_engine::sch::{GENERATOR_VERSION, SEXPR_SYMBOL_LIB_FILE_VERSION, SymbolLib};

use crate::fs_util::has_extension;
use crate::import_cadstar_sch::export_pdf;
use crate::import_eagle::kicad_resave;
use crate::sch_edit::upgrade_view;

#[derive(Default)]
pub(crate) struct Tally {
    pub(crate) passed: usize,
    pub(crate) refused: usize,
    pub(crate) failed: usize,
}

impl Tally {
    pub(crate) fn refuse(&mut self, name: &str, reason: impl std::fmt::Display) {
        self.refused += 1;
        println!("{name}: {reason}");
    }

    pub(crate) fn fail(&mut self, name: &str, reason: impl std::fmt::Display) {
        self.failed += 1;
        println!("{name}: FAIL: {reason}");
    }

    pub(crate) fn case(&mut self, name: &str, problems: &[String], summary: impl std::fmt::Display) {
        if problems.is_empty() {
            self.passed += 1;
            println!("{name}: pass; {summary}");
        } else {
            self.failed += 1;
            println!("{name}: FAIL");
            for problem in problems {
                println!("  {problem}");
            }
        }
    }

    pub(crate) fn finish(&self, gate: &str, refusal: &str) -> ExitCode {
        println!("{gate}: {} pass, {} {refusal}, {} failed", self.passed, self.refused, self.failed);
        self.exit_code()
    }

    pub(crate) fn exit_code(&self) -> ExitCode {
        if self.failed == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
    }
}

pub(crate) fn run_sch(gate: &str, args: &[&str], sch_compare: fn(Option<&str>, bool) -> ExitCode) -> ExitCode {
    match args {
        ["sch"] => sch_compare(None, false),
        ["sch", filter] => sch_compare(Some(filter), false),
        ["sch-pdf"] => sch_compare(None, true),
        ["sch-pdf", filter] => sch_compare(Some(filter), true),
        _ => {
            eprintln!("usage: cargo xtask {gate} (sch | sch-pdf) [filter]");
            ExitCode::FAILURE
        }
    }
}

pub(crate) fn fixtures(format: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/import").join(format)
}

pub(crate) fn entries(dir: &Path) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(dir).into_iter().flatten().flatten().map(|entry| entry.path())
}

pub(crate) fn listed_files(dirs: &[PathBuf], extensions: &[&str]) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = dirs.iter().flat_map(|dir| entries(dir)).filter(|path| has_extension(path, extensions)).collect();
    files.sort();
    files
}

pub(crate) fn file_name(path: &Path) -> String {
    path.file_name().and_then(|name| name.to_str()).unwrap_or_default().to_string()
}

pub(crate) fn file_stem(path: &Path) -> String {
    path.file_stem().and_then(|name| name.to_str()).unwrap_or_default().to_string()
}

pub(crate) fn no_symbols() -> SymbolLib {
    SymbolLib { kicad11: None, version: SEXPR_SYMBOL_LIB_FILE_VERSION, generator_version: GENERATOR_VERSION.to_string(), symbols: Vec::new() }
}

pub(crate) fn root_page_pdf(private: &Path, schematic: &Schematic) -> Option<String> {
    export_pdf(private, &file_name(&schematic.screens[0].file))
}

pub(crate) fn resave_page(dir: &Path, project: &str, page: &str, text: &str) -> Option<String> {
    fs::create_dir_all(dir).expect("create a private directory");
    fs::write(dir.join(format!("{project}.kicad_pro")), "{}\n").expect("write the project file");
    kicad_resave("sch", dir, page, text, &upgrade_view(text))
}
