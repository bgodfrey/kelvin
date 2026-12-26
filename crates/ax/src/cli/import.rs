use std::path::{Path, PathBuf};

use kelvin_engine::core::{import_any, import_folder};
use kelvin_engine::import::check::{FactoryCheck, Verdict, check_import};
use kelvin_engine::gerber::is_fabrication_set;
use serde_json::json;

use super::Outcome;
use super::common::{ERR_ARGS, ERR_INVALID_INPUT_FILE, ERR_RC_VIOLATIONS};

const USAGE: &str = "Usage: kelvin import SOURCE [--to DEST] [--check] [--old FOLDER] [--json]";

pub const HELP: &str = "usage: kelvin import SOURCE [--to DEST] [--check] [--old FOLDER] [--json]

Converts a board and schematic from another editor to a KiCad project. The source files are never changed.

  SOURCE       A project or board file, or a folder of old projects (each is converted, with one line per project)
  --to DEST    The new project (.kicad_pro) or, for a folder, a new or empty folder. Default: a folder beside SOURCE ending in -kicad
  --check      Compare the result with the old Gerber and drill files beside SOURCE: copper, holes, board edge and connections
  --old FOLDER The folder or zip that holds the old Gerber and drill files (implies --check)
  --json       Print the reply as one JSON object

A folder is always checked. A .kicad_pcb as SOURCE is only checked, nothing is imported.
Exit code 0: imported, and connections, holes and board edge are the same (copper areas may have another shape). Exit code 5: at least one other difference or one failed project. Exit code 3: SOURCE cannot be imported.";

#[derive(Default)]
struct Request {
    source: PathBuf,
    to: Option<PathBuf>,
    old: Option<PathBuf>,
    check: bool,
    json: bool,
}

fn arguments(argv: &[String]) -> Result<Option<Request>, String> {
    let mut request = Request::default();
    let mut words = argv.iter();
    let mut sources = Vec::new();
    while let Some(word) = words.next() {
        let mut value = || words.next().map(PathBuf::from).ok_or_else(|| format!("{word} needs a value"));
        match word.as_str() {
            "-h" | "--help" => return Ok(None),
            "--check" => request.check = true,
            "--json" => request.json = true,
            "--to" => request.to = Some(value()?),
            "--old" => request.old = Some(value()?),
            other if other.starts_with('-') => return Err(format!("unknown argument {other}")),
            other => sources.push(PathBuf::from(other)),
        }
    }
    let [source] = sources.as_slice() else { return Err("kelvin import takes one SOURCE".to_owned()) };
    request.source = source.clone();
    request.check |= request.old.is_some();
    Ok(Some(request))
}

fn render(check: &FactoryCheck) -> String {
    let mut text = check.summary.clone();
    if let Some(old) = &check.old_files {
        text.push_str(&format!("\nold files: {}", old.display()));
    }
    let result = &check.result;
    if check.verdict != Verdict::NotChecked {
        text.push_str(&format!("\nholes: {} of {} found, {} on the new board", result.holes_found, result.old_holes, result.new_holes));
        for row in &result.copper {
            text.push_str(&format!("\n{}: {:.1} mm\u{b2} before, {:.2} mm\u{b2} gone, {:.2} mm\u{b2} new", row.layer, row.old_mm2, row.missing_mm2, row.extra_mm2));
        }
        if !result.outline_compared {
            text.push_str("\nboard edge: not compared");
        }
    }
    for difference in &result.differences {
        text.push_str(&format!("\n- at {}: {}", difference.place(), difference.text));
    }
    let hidden = result.total() - result.differences.len();
    if hidden > 0 {
        text.push_str(&format!("\n... and {hidden} more"));
    }
    for row in result.copper.iter().filter(|row| row.shape_spots > 0) {
        text.push_str(&format!("\ncopper areas on {}: {} spots", row.layer, row.shape_spots));
        for difference in &row.shapes {
            text.push_str(&format!("\n- at {}: {}", difference.place(), difference.text));
        }
    }
    text
}

fn default_destination(source: &Path) -> PathBuf {
    let source = std::path::absolute(source).unwrap_or_else(|_| source.to_path_buf());
    let name = format!("{}-kicad", source.file_stem().unwrap_or_default().to_string_lossy());
    let folder = source.with_file_name(&name);
    if source.is_dir() { folder } else { folder.join(source.file_stem().unwrap_or_default()).with_extension("kicad_pro") }
}

fn run_folder(request: &Request, out: &mut Outcome) {
    let into = request.to.clone().unwrap_or_else(|| default_destination(&request.source));
    match import_folder(&request.source, &into, |_| {}) {
        Ok(done) => {
            out.code = if done.rows.iter().any(|row| matches!(row.outcome, "failed" | "differences")) { ERR_RC_VIOLATIONS } else { 0 };
            if request.json {
                out.out(&json!(done).to_string());
            } else {
                let lines: Vec<&str> = done.rows.iter().map(|row| row.line.as_str()).collect();
                out.out(&format!("{}\n{} projects converted into {}", lines.join("\n"), done.rows.iter().filter(|row| row.project.is_some()).count(), done.into.display()));
            }
        }
        Err(error) => {
            out.err(&error.to_string());
            out.code = ERR_INVALID_INPUT_FILE;
        }
    }
}

pub fn run(argv: &[String]) -> Outcome {
    let mut out = Outcome::default();
    let request = match arguments(argv) {
        Ok(Some(request)) => request,
        Ok(None) => {
            out.out(&format!("{USAGE}\n\n{HELP}"));
            return out;
        }
        Err(error) => {
            out.err(&error);
            out.err(USAGE);
            out.code = ERR_ARGS;
            return out;
        }
    };
    if request.source.is_dir() && !is_fabrication_set(&request.source) {
        run_folder(&request, &mut out);
        return out;
    }
    let (project, notes, check) = if request.source.extension().is_some_and(|extension| extension == "kicad_pcb") {
        (request.source.clone(), Vec::new(), Some(check_import(&request.source, &request.source, request.old.as_deref())))
    } else {
        let to = request.to.clone().unwrap_or_else(|| default_destination(&request.source));
        match import_any(&request.source, &to, None, false, false) {
            Ok(report) => {
                let project = PathBuf::from(report["project"].as_str().unwrap_or_default());
                let notes: Vec<String> = report["notes"].as_array().into_iter().flatten().filter_map(|note| note.as_str().map(str::to_owned)).collect();
                let check = request.check.then(|| check_import(&request.source, &project.with_extension("kicad_pcb"), request.old.as_deref()));
                (project, notes, check)
            }
            Err(error) => {
                out.err(&error.to_string());
                out.code = ERR_INVALID_INPUT_FILE;
                return out;
            }
        }
    };
    out.code = if check.as_ref().is_some_and(|check| check.verdict == Verdict::Differences && !check.areas_only) { ERR_RC_VIOLATIONS } else { 0 };
    if request.json {
        out.out(&json!({ "project": project, "notes": notes, "check": check }).to_string());
    } else {
        let mut lines = vec![format!("project: {}", project.display())];
        lines.extend(notes);
        lines.extend(check.as_ref().map(render));
        out.out(&lines.join("\n"));
    }
    out
}
