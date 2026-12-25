use std::path::{Path, PathBuf};

use kelvin_engine::core::{COMMANDS, Call, Effect, Engine, FileArg};
use serde_json::Value;

use crate::apart;
use crate::error::Failure;
use crate::outputs;
use crate::policy;

#[derive(Clone, Copy)]
enum Outside {
    File(&'static str, &'static str),
    Pictures,
    Download,
}

const PARTS_PLACES: [&str; 5] = ["libs/kelvin-parts.kicad_sym", "libs/kelvin-parts.pretty", "libs/kelvin-parts.3dshapes", "sym-lib-table", "fp-lib-table"];

fn effect(command: &str) -> Option<Outside> {
    COMMANDS.iter().find(|def| def.name == command)?.effects.iter().find_map(|effect| match effect {
        Effect::ExportsCsv => Some(Outside::File(".csv", "csv")),
        Effect::ExportsSymbolFile => Some(Outside::File("", "kicad_sym")),
        Effect::ExportsSheetCopy => Some(Outside::File(".kicad_sch", "kicad_sch")),
        Effect::ExportsPictures => Some(Outside::Pictures),
        Effect::DownloadsPart => Some(Outside::Download),
        _ => None,
    })
}

pub fn runs_alone(calls: &[Call]) -> bool {
    matches!(calls, [call] if effect(&call.command).is_some())
}

pub fn barred_query(name: &str, args: &Value) -> Option<Failure> {
    let refused = |cause: String, hint: &str| Some(Failure::new("not allowed for an attached agent", name, cause, hint));
    let op = policy::operation(name)?;
    if apart::runs_apart(op.name) {
        if !args["ngspice"].is_null() {
            return refused(apart::OWN_SIMULATOR.to_string(), "leave ngspice out");
        }
    } else if op.effects.contains(&Effect::RunsSimulator) {
        return refused("the simulator runs commands and loads libraries on the user's computer".to_string(), "ask the user to run the simulation in Kelvin");
    }
    if op.effects.contains(&Effect::CopiesModelFiles) && args["copy_models"] == Value::Bool(true) {
        return refused("copy_models writes model files".to_string(), "leave copy_models out; the reply holds the VRML text");
    }
    let arg = policy::wire_file_argument(&op, args)?;
    refused(format!("`{arg}` names a file, and an attached agent reads no files through a query"), "pass the text itself where the query takes it")
}

fn own_worksheets(calls: &[Call]) -> Result<(), Failure> {
    for call in calls {
        let Some(op) = policy::operation(&call.command) else { continue };
        worksheet_inside(&op, &call.args, &call.command)?;
    }
    Ok(())
}

pub(crate) fn worksheet_inside(op: &policy::Operation, args: &Value, target: &str) -> Result<(), Failure> {
    match policy::worksheet_outside(op, args) {
        Some(arg) => Err(Failure::new("not allowed for an agent", target, format!("`{arg}` names a worksheet outside the project folder"), "name a file inside the project folder, or kicad-embed://<name>")),
        None => Ok(()),
    }
}

pub fn staged_inside(engine: &Engine, op: &str, targets: &[PathBuf]) -> Result<(), Failure> {
    targets.iter().try_for_each(|target| outputs::staged(engine, op, target))
}

pub fn refused_in_preview(calls: &[Call]) -> Result<(), Failure> {
    own_worksheets(calls)?;
    match calls.iter().find(|call| effect(&call.command).is_some()) {
        Some(call) => Err(Failure::new(
            "it cannot be previewed",
            &*call.command,
            "it writes a file or uses the network, which a preview must not do",
            "send it as the only call, without preview",
        )),
        None => Ok(()),
    }
}

const READ_FROM_THE_WORKING_DIRECTORY: [&str; 2] = ["board.append_board", "board.add_microwave_polygon"];

fn own_files(engine: &Engine, calls: &mut [Call]) -> Result<(), Failure> {
    for call in calls.iter_mut().filter(|call| effect(&call.command).is_none()) {
        let Some(op) = policy::operation(&call.command) else { continue };
        for def in op.args.iter().filter(|def| matches!(def.file, Some(FileArg::Path | FileArg::Reads))) {
            let Some(value) = call.args.get_mut(def.name) else { continue };
            let values = match value {
                Value::Array(items) => items.iter_mut().collect(),
                one => vec![one],
            };
            for value in values {
                let Some(named) = value.as_str().filter(|named| !named.is_empty()) else { continue };
                let named = named.strip_prefix("${KIPRJMOD}/").unwrap_or(named);
                let inside = (!named.contains(['$', '%'])).then(|| in_project(engine, op.name, named).and_then(|relative| outputs::inside(engine, op.name, &relative)).ok()).flatten();
                let Some(full) = inside else {
                    return Err(Failure::new("not allowed for an attached agent", op.name, format!("`{}` names a file outside the project folder", def.name), "name a file inside the project folder"));
                };
                if READ_FROM_THE_WORKING_DIRECTORY.contains(&op.name) {
                    *value = Value::String(full.display().to_string());
                }
            }
        }
    }
    Ok(())
}

pub fn admit(engine: &Engine, calls: &mut [Call]) -> Result<(), Failure> {
    own_worksheets(calls)?;
    own_files(engine, calls)?;
    let Some((call, effect)) = calls.iter_mut().find_map(|call| effect(&call.command).map(|effect| (call.clone(), effect))) else { return Ok(()) };
    let op = call.command.as_str();
    if calls.len() > 1 {
        return Err(Failure::new("run it on its own", op, "it writes a file or uses the network, which the review of a batch cannot take back", "send it as the only call"));
    }
    let args = &mut calls[0].args;
    let text = |args: &Value, key: &str| args[key].as_str().unwrap_or_default().to_string();
    match effect {
        Outside::Download => {
            let root = outputs::project_dir(engine, op)?;
            PARTS_PLACES.iter().try_for_each(|place| outputs::confined(engine, op, &root.join(place)))
        }
        Outside::File(suffix, writes) => {
            let mut named = text(args, "path");
            if named.is_empty() {
                return Ok(());
            }
            if !named.to_lowercase().ends_with(suffix) {
                if suffix == ".kicad_sch" && named.ends_with('.') {
                    named.pop();
                }
                named.push_str(suffix);
            }
            let relative = in_project(engine, op, &named)?;
            args["path"] = Value::String(outputs::target(engine, op, &relative, writes)?.display().to_string());
            Ok(())
        }
        Outside::Pictures => {
            let (file, folder) = (text(args, "file"), text(args, "directory"));
            if !file.is_empty() {
                let relative = in_project(engine, op, &file)?;
                args["file"] = Value::String(outputs::target(engine, op, &relative, "svg")?.display().to_string());
            } else if !folder.is_empty() {
                let relative = in_project(engine, op, &folder)?;
                let full = outputs::inside(engine, op, &relative)?;
                for entry in std::fs::read_dir(&full).into_iter().flatten().flatten() {
                    if entry.path().is_symlink() {
                        outputs::confined(engine, op, &entry.path())?;
                        outputs::replaceable(engine, op, &entry.path(), "svg")?;
                    }
                }
                args["directory"] = Value::String(full.display().to_string());
            }
            Ok(())
        }
    }
}

fn in_project(engine: &Engine, op: &str, named: &str) -> Result<String, Failure> {
    let root = outputs::project_dir(engine, op)?;
    let path = Path::new(named);
    if !path.is_absolute() {
        return Ok(named.to_string());
    }
    let canonical = std::fs::canonicalize(&root).unwrap_or_else(|_| root.clone());
    let relative = [&root, &canonical].into_iter().find_map(|root| path.strip_prefix(root).ok().map(PathBuf::from));
    match relative {
        Some(relative) if relative.as_os_str().is_empty() => Ok(".".to_string()),
        Some(relative) => Ok(relative.display().to_string()),
        None => Err(Failure::new("bad output path", op, format!("{named:?} does not stay inside the project folder"), "name a path inside the project folder")),
    }
}
