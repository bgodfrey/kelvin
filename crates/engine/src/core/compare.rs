use crate::core::FileArg;
use std::path::{Component, Path, PathBuf};

use serde_json::{json, Value};

use crate::vcs::diff::{json_report, resolve_pair, DocKind};
use crate::vcs::review::{NewPin, Review, ReviewError};

use super::args::{ArgDef, ArgKind, Args};
use super::vcs::{project_of, VcsProject};
use super::{CommandError, refused};

pub(super) const COMPARE_ARGS: &[ArgDef] = &[
    ArgDef::new("document", ArgKind::Text, "The document to compare.").values(&["board", "schematic"]).default("\"board\""),
    ArgDef::new("from", ArgKind::Text, "The older revision.").default("\"HEAD\""),
    ArgDef::new("to", ArgKind::Text, "The newer revision. Default: the saved files of the working tree."),
    ArgDef::new("limit", ArgKind::Integer, "The largest number of changes to list.").default("100"),
];

pub(super) const REVIEW_ARGS: &[ArgDef] = &[ArgDef::new("resolved", ArgKind::Bool, "true to list resolved pins too.").default("false")];

const ID: ArgDef = ArgDef::new("id", ArgKind::Integer, "The id of the pin.").required();

pub(super) const PIN_ADD_ARGS: &[ArgDef] = &[
    ArgDef::new("note", ArgKind::Text, "The text of the pin.").required(),
    ArgDef::new("x_mm", ArgKind::Number, "The position to the right, in millimetres of the board or the sheet.").required(),
    ArgDef::new("y_mm", ArgKind::Number, "The position downwards, in millimetres.").required(),
    ArgDef::new("file", ArgKind::Text, "The board or schematic sheet file, relative to the project directory. Default: the board.").file(FileArg::Path),
    ArgDef::new("author", ArgKind::Text, "Who places the pin. Default: user.name of the Git configuration."),
];

pub(super) const PIN_RESOLVE_ARGS: &[ArgDef] = &[ID, ArgDef::new("resolved", ArgKind::Bool, "false to open the pin again.").default("true")];

pub(super) const PIN_REMOVE_ARGS: &[ArgDef] = &[ID];

pub(super) fn compare(project: &VcsProject, args: &Args) -> Result<Value, CommandError> {
    let kind = if args.text("document") == "schematic" { DocKind::Schematic } else { DocKind::Board };
    let file = project.dir.join(format!("{}.{}", project.name, kind.extension()));
    let mut specs = vec![args.text("from").to_string()];
    specs.extend(args.opt_text("to").map(str::to_string));
    specs.push(file.to_string_lossy().into_owned());
    let pair = resolve_pair(kind, &specs, &project.dir).map_err(refused)?;
    let diff = pair.diff().map_err(refused)?;
    let limit = args.int("limit").max(0) as usize;
    let mut report = json_report(&diff, &pair.title(), limit);
    if diff.entries.len() > limit {
        report["more"] = json!(format!("vcs.compare limit={} lists all {} changes", diff.entries.len(), diff.entries.len()));
    }
    Ok(report)
}

fn sidecar(project: &VcsProject) -> PathBuf {
    Review::sidecar(&project.dir, &project.name)
}

pub(super) fn review(project: &VcsProject, args: &Args) -> Result<Value, CommandError> {
    let review = Review::load(&sidecar(project)).map_err(refused)?;
    let all = args.bool("resolved");
    let pins: Vec<_> = review.pins.iter().filter(|pin| all || !pin.resolved).collect();
    Ok(json!({ "path": review.path, "pins": pins, "open": review.pins.iter().filter(|pin| !pin.resolved).count(), "total": review.pins.len() }))
}

fn change(project: Option<&VcsProject>, apply: impl FnOnce(&VcsProject, &mut Review) -> Result<Value, ReviewError>) -> Result<Value, CommandError> {
    let project = project_of(project)?;
    Review::update(&sidecar(project), |review| apply(project, review)).map_err(refused)
}

fn is_design(file: &Path) -> bool {
    file.extension().is_some_and(|extension| extension == "kicad_pcb" || extension == "kicad_sch")
}

fn designs(dir: &Path) -> Vec<String> {
    const SHOWN: usize = 20;
    let mut found = Vec::new();
    let mut folders = vec![(dir.to_path_buf(), 0)];
    while let Some((folder, depth)) = folders.pop() {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                if depth < 2 && !entry.file_name().to_string_lossy().starts_with('.') {
                    folders.push((path, depth + 1));
                }
            } else if is_design(&path)
                && let Ok(inside) = path.strip_prefix(dir)
            {
                found.push(inside.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    found.sort();
    found.truncate(SHOWN);
    found
}

pub(super) fn pin_add(project: Option<&VcsProject>, args: &Args) -> Result<Value, CommandError> {
    change(project, |project, review| {
        let file = args.opt_text("file").map_or_else(|| format!("{}.kicad_pcb", project.name), str::to_string);
        let path = Path::new(&file);
        let inside = path.components().all(|part| matches!(part, Component::Normal(_) | Component::CurDir));
        if !(inside && is_design(path) && project.dir.join(path).is_file()) {
            return Err(ReviewError::NoFile { file, known: designs(&project.dir) });
        }
        let author = args
            .opt_text("author")
            .map(str::to_string)
            .or_else(|| Some(crate::vcs::default_git_author().0).filter(|name| !name.is_empty()))
            .unwrap_or_else(|| "agent".to_string());
        let id = review.add(NewPin { file, x_mm: args.number("x_mm"), y_mm: args.number("y_mm"), author, note: args.text("note").to_string() })?;
        Ok(json!({ "id": id, "path": review.path }))
    })
}

fn id(args: &Args) -> u32 {
    u32::try_from(args.int("id")).unwrap_or(0)
}

fn not_a_finding(review: &Review, id: u32) -> Result<(), ReviewError> {
    match review.pins.iter().any(|pin| pin.id == id && pin.finding.is_some()) {
        true => Err(ReviewError::Finding(id)),
        false => Ok(()),
    }
}

pub(super) fn pin_resolve(project: Option<&VcsProject>, args: &Args) -> Result<Value, CommandError> {
    change(project, |_, review| {
        not_a_finding(review, id(args))?;
        review.resolve(id(args), args.bool("resolved"))?;
        Ok(json!({ "id": id(args), "resolved": args.bool("resolved") }))
    })
}

pub(super) fn pin_remove(project: Option<&VcsProject>, args: &Args) -> Result<Value, CommandError> {
    change(project, |_, review| {
        not_a_finding(review, id(args))?;
        review.remove(id(args))?;
        Ok(json!({ "removed": id(args) }))
    })
}
