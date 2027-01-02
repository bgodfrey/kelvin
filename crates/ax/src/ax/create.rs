use std::path::Path;

use kelvin_engine::ax::{AxError, Fault};
use kelvin_engine::core::{Engine, project_op};
use kelvin_engine::project::create::new_project_file;
use serde_json::{Value, json};

use super::{OpenArgs, Out, Reply, Syntax, first_summary, read_design, with_path};

pub fn create_project(args: Value, syntax: Syntax) -> Result<(Engine, Reply), String> {
    create_project_with_files(args, syntax).map(|(engine, reply, _)| (engine, reply))
}

pub fn create_project_with_files(args: Value, syntax: Syntax) -> Result<(Engine, Reply, Vec<String>), String> {
    with_path(args, syntax, new_project)
}

fn new_project(args: OpenArgs, out: Out) -> Result<(Engine, Reply, Vec<String>), AxError> {
    let chosen = Path::new(&args.path);
    let last = args.path.split(std::path::is_separator).rfind(|part| !part.is_empty()).unwrap_or_default();
    if matches!(last.strip_suffix(".kicad_pro").unwrap_or(last).trim(), "" | "." | "..") {
        return Err(AxError::argument("path", format!("{:?} names no project", args.path), "end the path with the project's name, such as node or node.kicad_pro, with create: true"));
    }
    let create_folder = match chosen.extension() {
        None => true,
        Some(extension) if extension == "kicad_pro" => false,
        Some(_) => {
            return Err(AxError::argument("path", format!("{} is not a .kicad_pro path or a name with no extension", args.path), "pass a .kicad_pro path, or a new folder name with no extension, with create: true"));
        }
    };
    let project_file = new_project_file(chosen, create_folder);
    let files: Vec<std::path::PathBuf> = ["kicad_pro", "kicad_sch", "kicad_pcb"].into_iter().map(|extension| project_file.with_extension(extension)).collect();
    let mut existing = Vec::new();
    let legacy = project_file.with_extension("brd");
    for file in files.iter().chain([&legacy]) {
        match std::fs::symlink_metadata(file) {
            Ok(_) => existing.push(shown_path(file)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(AxError::new(Fault::Refused, Some(&args.path), format!("cannot check {}: {error}", shown_path(file)), "check folder permissions before creating the project")),
        }
    }
    if !existing.is_empty() {
        if existing.len() == files.len() && !existing.contains(&shown_path(&legacy))
            && let Ok(engine) = read_design(&project_file, &args.path)
            && is_blank(&engine)
        {
            let (engine, reply) = first_summary(engine, out, |_, _| {});
            return Ok((engine, reply, Vec::new()));
        }
        return Err(AxError::new(Fault::Refused, Some(&args.path), format!("{} already exists", existing.join(", ")), "open it without create"));
    }
    let made = project_op("project.new", &json!({ "path": args.path, "create_folder": create_folder }))
        .map_err(|error| AxError::new(Fault::Refused, Some(&args.path), error.to_string(), "check that the folder can be written"))?;
    let project = made["project"].as_str().map(Path::new).unwrap_or(&project_file);
    let created: Vec<_> = files.iter().map(|file| shown_path(file)).collect();
    let (engine, reply) = first_summary(read_design(project, &args.path)?, out, |_, summary| summary.created.clone_from(&created));
    Ok((engine, reply, created))
}

fn is_blank(engine: &Engine) -> bool {
    let design = engine.design();
    let board = design.board.as_ref().is_some_and(|(_, board)| board.footprints.is_empty() && board.tracks.is_empty() && board.zones.is_empty() && board.drawings.is_empty());
    board && design.schematic.as_ref().is_some_and(|schematic| schematic.screens.iter().all(|held| held.screen.items.is_empty()))
}

fn shown_path(file: &Path) -> String {
    file.strip_prefix(".").unwrap_or(file).to_string_lossy().replace('\\', "/")
}
