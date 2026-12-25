use std::path::{Path, PathBuf};

use kelvin_engine::core::Engine;
use serde_json::Value;

use super::Outcome;
use super::common::{ERR_ARGS, ERR_INVALID_INPUT_FILE, ERR_RC_VIOLATIONS};

const USAGE: &str = "Usage: kelvin fab check PROJECT FOLDER [--bare-board] [--json]";

const HELP: &str = "Checks a fab output folder against the saved board with the kelvin.fab.check verifier. Nothing is written.

  PROJECT    A project folder, or a .kicad_pro or .kicad_pcb file
  FOLDER     A folder inside the project, absolute or relative to the project folder. A folder elsewhere is refused: copy it into the project first
  --bare-board  Allow a board order without any paste layers. A partial paste set or a missing file listed by the job still fails
  --json     Print the compact reply as one JSON object

Prints the status, each problem with its evidence and the files it names, what could not be verified and why, the files that are not parsed (not defects), and suggested fixes.
Exit code 0: no problem found. Exit code 5: at least one problem. Exit code 3: the project or folder cannot be read.
Only one Gerber may claim a given copper, mask, paste, silkscreen or outline layer. Copper layer numbers and sides must agree with the board stack. Drill coordinates use the board origin. Positions and diameters allow 0.005 mm rounding. Gerber job paths must exist. Declared layer functions must match the file headers when present. For a bundle it also checks the ZIP and export report.
For delivery.json, Kelvin exports again in a temporary copy, checks the files and repeats preflight. A loose package cannot prove a passing board preflight.";

struct Request {
    project: PathBuf,
    folder: String,
    json: bool,
    bare_board: bool,
}

fn arguments(argv: &[String]) -> Result<Option<Request>, String> {
    let (mut words, mut json, mut bare_board) = (Vec::new(), false, false);
    for word in argv {
        match word.as_str() {
            "-h" | "--help" => return Ok(None),
            "--json" => json = true,
            "--bare-board" => bare_board = true,
            other if other.starts_with('-') => return Err(format!("unknown argument {other}")),
            other => words.push(other),
        }
    }
    match words.as_slice() {
        [project, folder] if !folder.is_empty() => Ok(Some(Request { project: PathBuf::from(project), folder: (*folder).to_owned(), json, bare_board })),
        _ => Err("kelvin fab check takes a PROJECT and a FOLDER".to_owned()),
    }
}

fn find_design(project: &Path) -> Result<PathBuf, String> {
    if project.is_file() {
        let known = project.extension().is_some_and(|extension| extension == "kicad_pro" || extension == "kicad_pcb");
        return if known { Ok(project.to_path_buf()) } else { Err(format!("{}: PROJECT is a .kicad_pro or .kicad_pcb file, or a folder that holds one", project.display())) };
    }
    if !project.is_dir() {
        return Err(format!("{}: no such project", project.display()));
    }
    let design = crate::ax::shell::find_project(project)
        .map_err(|error| format!("{}: {}. Pass a .kicad_pro or .kicad_pcb file as PROJECT.", project.display(), error.cause))?;
    if design.extension().is_some_and(|ext| ext == "kicad_sch") {
        return Err(format!("{} holds no board or project file", project.display()));
    }
    Ok(design)
}

fn project_relative(root: &Path, folder: &str) -> String {
    if (Path::new(folder).is_absolute() || !root.join(folder).exists())
        && !Path::new(folder).components().any(|part| part == std::path::Component::ParentDir)
        && let (Ok(root), Ok(real)) = (root.canonicalize(), Path::new(folder).canonicalize())
        && let Ok(relative) = real.strip_prefix(root)
    {
        return relative.to_string_lossy().into_owned();
    }
    folder.to_owned()
}

fn outside_project(request: &Request) -> String {
    let project = request.project.display();
    format!("FOLDER must be inside the project folder: kelvin fab check reads no files outside it, and a link that leaves it is refused.\nnext: copy the folder into the project folder, for example as vendor-gerbers, then run: kelvin fab check {project} vendor-gerbers")
}

fn names(files: &[&Value]) -> String {
    let shown: Vec<&str> = files.iter().take(4).filter_map(|file| file["file"].as_str()).collect();
    let more = files.len().saturating_sub(shown.len());
    if more == 0 { shown.join(", ") } else { format!("{}, +{more} more", shown.join(", ")) }
}

fn render(reply: &Value) -> String {
    let status = |key: &str| reply[key].as_str().unwrap_or("unchecked");
    let problems = reply["problems"].as_array().map_or(&[][..], Vec::as_slice);
    let flagged = reply["files"].as_array().map_or(&[][..], Vec::as_slice);
    let drc = match reply["export_drc_run"].as_bool() {
        Some(true) => "ran",
        Some(false) => "skipped",
        None => "unknown",
    };
    let complete = drc == "ran" && matches!(status("zip_check"), "passed" | "not_applicable") && ["folder_check", "board_preflight"].iter().all(|key| status(key) == "passed");
    let verdict = match (reply["ok"] == true, complete) {
        (false, _) => "FAIL",
        (true, true) => "PASS",
        (true, false) => "PASS, not fully verified",
    };
    let mut text = format!(
        "fab check {verdict}: {} (folder {}, zip {}, board preflight {}, export DRC {drc})\n",
        reply["folder"].as_str().unwrap_or_default(),
        status("folder_check"),
        status("zip_check"),
        status("board_preflight")
    );
    if reply["bare_board"] == true {
        text.push_str("Bare board order. Paste files are optional as a set.\n");
    }
    for file in reply["assembly_files"].as_array().into_iter().flatten() {
        let name = file["file"].as_str().unwrap_or_default();
        if let Some(rows) = file["rows"].as_u64() {
            text.push_str(&format!("{name} {rows} data rows\n"));
        }
        if let Some(why) = file["unchecked"].as_str() {
            text.push_str(&format!("{name} unchecked, {why}\n"));
        }
    }
    if let Some(layers) = reply["drawn_layers"].as_array() {
        let names: Vec<_> = layers.iter().filter_map(Value::as_str).collect();
        text.push_str(&format!("drawn layers ({}): {}\n", names.len(), names.join(", ")));
    }
    if !problems.is_empty() {
        text.push_str(&format!("problems ({}):\n", problems.len()));
    }
    let mut fixes: Vec<&str> = Vec::new();
    for problem in problems {
        let check = problem["check"].as_str().unwrap_or_default();
        let on: Vec<&Value> = flagged.iter().filter(|file| file["checks"].as_array().is_some_and(|checks| checks.iter().any(|one| one == check))).collect();
        let detail = problem["detail"].as_str().unwrap_or_default();
        let at = if on.is_empty() || on.iter().any(|file| file["file"].as_str().is_some_and(|name| detail.contains(name))) {
            String::new()
        } else {
            format!(" [{}]", names(&on))
        };
        text.push_str(&format!("- {check}{at}: {detail}\n"));
        if let Some(fix) = problem["fix"].as_str().filter(|fix| !fixes.contains(fix)) {
            fixes.push(fix);
        }
    }
    for file in flagged {
        for message in file["problems"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            text.push_str(&format!("reader [{}]: {message}\n", file["file"].as_str().unwrap_or_default()));
        }
    }
    for row in reply["unverified"].as_array().into_iter().flatten() {
        text.push_str(&format!("unverified {}: {}\n", row["what"].as_str().unwrap_or_default(), row["why"].as_str().unwrap_or_default()));
        if let Some(fix) = row["fix"].as_str().filter(|fix| !fixes.contains(fix)) {
            fixes.push(fix);
        }
    }
    for fix in fixes {
        text.push_str(&format!("fix: {fix}\n"));
    }
    if let Some(others) = reply["other_files"].as_object() {
        let counts: Vec<String> = others.iter().filter(|(_, count)| count.as_u64().is_some_and(|count| count > 0)).map(|(kind, count)| format!("{kind} {count}")).collect();
        if !counts.is_empty() {
            text.push_str(&format!("not flagged: {}\n", counts.join(", ")));
        }
    }
    if let Some(unparsed) = reply["not_checked_files"].as_array().filter(|names| !names.is_empty()) {
        let listed: Vec<&str> = unparsed.iter().filter_map(Value::as_str).collect();
        let more = reply["not_checked_more"].as_u64().filter(|more| *more > 0).map_or_else(String::new, |more| format!(", +{more} more"));
        text.push_str(&format!("not parsed, not defects: {}{more}\n", listed.join(", ")));
    }
    text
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
    let opened = find_design(&request.project).and_then(|design| Engine::open(&design).map_err(|error| format!("{}: {error}", design.display())));
    let engine = match opened {
        Ok(engine) if engine.load_errors().is_empty() => engine,
        Ok(engine) => {
            out.err(&format!("the design does not load cleanly, so the package cannot be checked against it: {}", engine.load_errors().join(" ")));
            out.code = ERR_INVALID_INPUT_FILE;
            return out;
        }
        Err(error) => {
            out.err(&error);
            out.code = ERR_INVALID_INPUT_FILE;
            return out;
        }
    };
    let folder = project_relative(&engine.design().dir, &request.folder);
    match kelvin_plugins::check_fab_package(&engine, &folder, request.bare_board) {
        Ok(reply) => {
            out.out(&if request.json { reply.to_string() } else { render(&reply) });
            out.code = if reply["ok"] == true { 0 } else { ERR_RC_VIOLATIONS };
        }
        Err(failure) => {
            out.err(&if failure.error == "bad output path" { outside_project(&request) } else { failure.to_string() });
            out.code = ERR_INVALID_INPUT_FILE;
        }
    }
    out
}
