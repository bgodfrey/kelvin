use std::path::{Path, PathBuf};

use kelvin_engine::ax::Scope;
use kelvin_engine::ax::review::ReviewArgs;
use kelvin_engine::core::{Engine, import_any, import_folder, import_stays_inside};
use kelvin_engine::gerber::is_fabrication_set;
use kelvin_engine::import::check::{check_import, check_import_within};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::Failure;
use crate::outputs::Outputs;
use crate::policy::{Level, Permissions, boundary};

const CALL: &str = "kelvin.import({file: \"board.brd\", to: \"board.kicad_pro\"})";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ImportArgs {
    file: PathBuf,
    #[serde(default)]
    to: Option<PathBuf>,
    #[serde(default)]
    sch_id: Option<String>,
    #[serde(default)]
    overwrite: bool,
    #[serde(default)]
    old: Option<PathBuf>,
}

pub(crate) fn run(engine: &Engine, permissions: &Permissions, folder: Option<&Path>, outputs: &mut Outputs, args: ImportArgs) -> Result<Value, Failure> {
    let level = permissions.level().ok_or_else(|| Failure::new("not allowed for a plugin", "kelvin.import", "only an agent's own script imports a design", CALL))?;
    level.require(Level::Project, "kelvin.import")?;
    if !engine.modified().is_empty() {
        return Err(Failure::new("unsaved changes", "kelvin.import", "the import opens the new design in place of this one", "save (do {save: true}) or take the changes back (do {undo: \"undo\"}), then import"));
    }
    let open = &engine.design().dir;
    let base = if open.as_os_str().is_empty() { folder.unwrap_or(Path::new("")) } else { open.as_path() };
    let anchored = |path: &Path| if base.as_os_str().is_empty() { path.to_path_buf() } else { base.join(path) };
    let file = anchored(&args.file);
    let to = anchored(&args.to.clone().unwrap_or_else(|| PathBuf::from(args.file.file_stem().unwrap_or_default()).with_extension("kicad_pro")));
    if file.is_dir() && !is_fabrication_set(&file) {
        level.require(Level::All, "kelvin.import of a folder")?;
        let into = anchored(&args.to.unwrap_or_else(|| PathBuf::from(format!("{}-kicad", args.file.file_name().unwrap_or_default().to_string_lossy()))));
        let done = import_folder(&file, &into, |_| {}).map_err(|error| Failure::new("import failed", "kelvin.import", error.to_string(), "kelvin.import({file: folder, to: newFolder})"))?;
        return Ok(json!(done));
    }
    if level < Level::All {
        let limit = boundary(base).ok_or_else(|| Failure::new("needs level all", "kelvin.import", "no design is open and this session was not started in a project folder", "start kelvin in the folder of the files, or ask the user to run it with `kelvin mcp --level all`"))?;
        import_stays_inside(&file, &to, &limit).map_err(|cause| Failure::new("needs level all", "kelvin.import", cause, "copy the files into the project folder, or ask the user to run `kelvin mcp --level all`"))?;
    }
    let mut report = import_any(&file, &to, args.sch_id.as_deref(), args.overwrite, level < Level::All).map_err(|error| Failure::new("import failed", "kelvin.import", error.to_string(), "kelvin.import({file, to, sch_id, overwrite})"))?;
    let project = PathBuf::from(report["project"].as_str().unwrap_or_default());
    for name in report["files"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        let written = project.with_file_name(name);
        if written.is_file() {
            outputs.record(&written);
        }
    }
    let mut imported = Engine::open(&project).map_err(|error| Failure::new("the imported design does not open", "kelvin.import", error.to_string(), "report this file to the user; the files are in the folder of `to`"))?;
    if file.extension().is_some_and(|kind| kind.eq_ignore_ascii_case("asc")) && imported.design().board.is_some() {
        let corrected = kelvin_engine::import::pads::via_pads::give_vias_their_own_pads(&mut imported, &file).map_err(|cause| Failure::new("the via pads could not be corrected", "kelvin.import", cause, "report this file to the user; the files are in the folder of `to`"))?;
        if !corrected.is_empty() {
            report["corrected"] = json!(corrected);
        }
    }
    let old = args.old.map(|old| anchored(&old));
    if old.as_ref().is_some_and(|old| level < Level::All && boundary(base).is_none_or(|limit| !old.canonicalize().is_ok_and(|real| limit.canonicalize().is_ok_and(|limit| real.starts_with(limit))))) {
        return Err(Failure::new("needs level all", "kelvin.import", "`old` is outside the project folder", "copy the old files into the project folder"));
    }
    if imported.design().board.is_some() {
        let search = if level < Level::All && old.is_none() { file.parent() } else { old.as_deref() };
        let board = project.with_extension("kicad_pcb");
        let check = match (boundary(base).filter(|_| level < Level::All), search) {
            (Some(limit), Some(search)) => check_import_within(&file, &board, search, &limit),
            _ => check_import(&file, &board, search),
        };
        report["check"] = json!(check);
    }
    report["design"] = serde_json::to_value(imported.ax().summary()).unwrap_or(Value::Null);
    if imported.design().board.is_some() {
        let drc = imported.ax().drc(&Scope::Board, 1).map_err(|error| Failure::new("the board does not check", "kelvin.import", error.to_string(), "open it from the next call and run kelvin.drc()"))?;
        if let Some(board) = report["design"]["board"].as_object_mut() {
            board.remove("drc");
        }
        report["drc"] = json!({ "errors": drc.errors, "warnings": drc.warnings });
        let review = imported.ax().review(&ReviewArgs { checks: Some(vec!["fab".to_owned()]), ..ReviewArgs::default() }).map_err(|error| Failure::new("the board does not check", "kelvin.import", error.to_string(), "open it from the next call and run kelvin.review()"))?;
        if !review.findings.is_empty() {
            report["to_fix"] = review.findings.iter().map(|finding| json!({ "what": finding.what, "fix": finding.fix })).collect();
        }
    }
    report["next"] = json!("the imported design is the open design from your next call; review it there");
    outputs.imported = Some(project);
    Ok(report)
}
