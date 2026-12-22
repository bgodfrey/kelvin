// Port of KiCad 10.0.8 common/jobs/job_dispatcher.cpp (the result of a job: its exit code and its reporter): the outcome of an output job as the files that it wrote and the notes that it made.

use std::path::Path;
use std::time::{Duration, SystemTime};

use kelvin_engine::pcb::export::Severity;
use kelvin_engine::pcb::export::jobs::JobOutcome;

use super::checks::Checks;
use super::State;

pub type Written = (Vec<String>, Vec<String>);

pub fn started() -> SystemTime {
    SystemTime::now() - Duration::from_secs(2)
}

fn written_since(directory: &Path, started: SystemTime) -> Vec<String> {
    let mut files: Vec<String> = std::fs::read_dir(directory)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.metadata().is_ok_and(|meta| meta.is_file() && meta.modified().is_ok_and(|modified| modified >= started)))
        .map(|entry| entry.path().to_string_lossy().into_owned())
        .collect();
    files.sort();
    files
}

pub fn finish(outcome: JobOutcome, directory: &Path, started: SystemTime, file: Option<&Path>) -> Result<Written, String> {
    let texts = |severity: Severity| -> Vec<String> { outcome.reporter.messages.iter().filter(|(kind, _)| *kind == severity).map(|(_, text)| text.trim().to_owned()).collect() };
    let errors = texts(Severity::Error);
    if outcome.code != 0 || !errors.is_empty() {
        return Err(if errors.is_empty() { format!("The job stopped with code {}.", outcome.code) } else { errors.join(" ") });
    }
    let files = match file {
        Some(file) => vec![file.to_string_lossy().into_owned()],
        None => written_since(directory, started),
    };
    Ok((files, texts(Severity::Warning)))
}

pub(super) struct DrcNotice {
    pub sentence: String,
    pub run_drc: bool,
}

pub(super) fn wants_notice(job: &str, format: Option<&str>) -> bool {
    match job {
        "pcb.plot" | "pcb.drill" | "pcb.position" => true,
        "pcb.export_3d" => matches!(format, Some("STEP" | "STPZ")),
        _ => false,
    }
}

pub(super) fn drc_notice(checks: &Checks, revision: u64) -> Option<DrcNotice> {
    if checks.never_ran() {
        return Some(DrcNotice { sentence: "DRC has not run on this board yet. Run DRC from the Inspect menu.".to_owned(), run_drc: true });
    }
    if checks.stale(revision) {
        return Some(DrcNotice { sentence: "DRC has not run since your last edit. Run DRC from the Inspect menu.".to_owned(), run_drc: true });
    }
    if checks.updated_after_edit() {
        return Some(DrcNotice { sentence: "DRC was updated only near your last edit. Run a full DRC from the Inspect menu.".to_owned(), run_drc: true });
    }
    let errors = checks.drc.as_ref().map_or(0, |finished| finished.markers.errors);
    let noun = if errors == 1 { "error" } else { "errors" };
    (errors > 0).then(|| DrcNotice { sentence: format!("DRC shows {errors} {noun}."), run_drc: false })
}

pub(super) fn notice_for(s: &State) -> Option<DrcNotice> {
    let revision = s.engine.as_ref()?.revision();
    drc_notice(&s.checks, revision)
}
