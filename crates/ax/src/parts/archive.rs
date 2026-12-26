use std::fmt::Write as _;
use std::path::Path;

use kelvin_engine::parts::archive::{ArchiveReport, Pick, import_archive, read_archive};
use kelvin_engine::parts::{PartError, PartLibrary};

use super::{Args, USAGE, exit_code};
use crate::cli::Outcome;
use crate::cli::common::ERR_ARGS;

pub(super) fn is_zip(word: &str) -> bool {
    Path::new(word).extension().is_some_and(|extension| extension.eq_ignore_ascii_case("zip"))
}

pub(super) fn run(args: &Args) -> Outcome {
    let [file] = args.words.as_slice() else { return Outcome::failed(ERR_ARGS, format!("import one ZIP at a time\n{USAGE}")) };
    let pick = Pick { replace: args.replace, ..args.pick.clone() };
    let imported = PartLibrary::open(&args.project).and_then(|library| {
        let report = import_archive(&library, &read_archive(Path::new(file))?, &pick)?;
        Ok((library, report))
    });
    match imported {
        Ok((library, report)) if !args.json => Outcome::said(describe(&report, &library.project_dir)),
        Ok((_, report)) => Outcome::said(serde_json::to_string(&report).expect("a report is plain data") + "\n"),
        Err(error) => {
            let next = match &error {
                PartError::Choose(_) => "\nadd --part NAME",
                PartError::Taken(_) => "\nadd --replace to overwrite it, or --name NEW to keep both",
                _ => "",
            };
            Outcome::failed(exit_code(&error), format!("{error}{next}"))
        }
    }
}

fn describe(report: &ArchiveReport, project: &Path) -> String {
    let mut text = String::new();
    let kept = if report.already_present { " (already in the library)" } else { "" };
    let _ = writeln!(text, "{}{kept}", report.name);
    let _ = writeln!(text, "  symbol     {}", report.symbol_id.as_deref().unwrap_or("none"));
    let _ = writeln!(text, "  footprint  {}", report.footprint_id.as_deref().unwrap_or("none"));
    let _ = writeln!(text, "  3D model   {}", report.model.as_deref().unwrap_or("none"));
    match &report.verification {
        Some(checks) => super::describe_checks(&mut text, checks, report.units, &report.notes, &report.written, project),
        None => {
            let _ = writeln!(text, "  pins and pads: not checked");
            for note in &report.notes {
                let _ = writeln!(text, "  note: {note}");
            }
        }
    }
    text
}
