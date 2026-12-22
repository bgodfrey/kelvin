use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use kelvin_engine::backplane::compatible;
use serde_json::{Value, json};

use super::{State, View, feedback::Kind, workspace};

mod changes;
mod menu;
pub(in crate::shell) mod scenes;
pub(super) use menu::{Choose, choose, palette_rows, section, several, shared_sheet, submenu};

const RECOVERY_FOLDER: &str = ".kelvin-deleted-layouts";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Blank,
    Duplicate,
    Rename,
    Delete,
}

fn linked(s: &State) -> Option<(&Path, &Path)> {
    let engine = s.engine.as_ref()?;
    let project = engine.project.as_ref()?;
    let design = engine.design();
    let sheets = design.schematic.as_ref()?;
    let root = &sheets.screens[sheets.top_levels.first()?.screen].file;
    (root.is_file() && project.root_schematics.first()? == root).then_some((&project.path, root))
}

fn source(s: &State) -> Option<(&Path, &Path)> {
    let (project, root) = linked(s)?;
    let board = &s.engine.as_ref()?.design().board.as_ref()?.0;
    (board.is_file() && board == &project.with_extension("kicad_pcb")).then_some((project, root))
}

fn top_sheets(project: &Path) -> Option<Vec<(PathBuf, String)>> {
    let json: Value = serde_json::from_slice(&fs::read(project).ok()?).ok()?;
    let listed = json.pointer("/schematic/top_level_sheets").and_then(Value::as_array).filter(|list| !list.is_empty());
    let mut sheets: Vec<(PathBuf, String)> = match listed {
        Some(list) => list.iter().map(|sheet| {
            let uuid = sheet["uuid"].as_str().unwrap_or_default().trim_matches(|c| c == '0' || c == '-');
            Some((project.with_file_name(sheet["filename"].as_str()?), uuid.to_owned()))
        }).collect::<Option<_>>()?,
        None => vec![(project.with_extension("kicad_sch"), String::new())],
    };
    sheets.sort();
    Some(sheets)
}

fn has_board(project: &Path) -> bool {
    project.with_extension("kicad_pcb").is_file()
}

fn is_layout(project: &Path, root: &Path) -> bool {
    has_board(project) || project.with_extension("kicad_sch") != root
}

pub(super) fn siblings(s: &State) -> Vec<PathBuf> {
    let Some((project, root)) = linked(s) else { return Vec::new() };
    let Some(shared) = top_sheets(project).filter(|sheets| sheets.iter().any(|(sheet, _)| sheet == root)) else { return Vec::new() };
    let mut files: Vec<_> = is_layout(project, root).then(|| project.to_owned()).into_iter().collect();
    if let Some(entries) = project.parent().and_then(|dir| fs::read_dir(dir).ok()) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path != project && path.extension().is_some_and(|ext| ext == "kicad_pro")
                && path.is_file() && is_layout(&path, root) && top_sheets(&path).as_ref() == Some(&shared) {
                files.push(path);
            }
        }
    }
    files.sort_by_cached_key(|path| menu::name(path).to_lowercase());
    files
}

fn shares_sheets(project: &Path, other: &Path) -> bool {
    top_sheets(project).is_some_and(|sheets| top_sheets(other).as_ref() == Some(&sheets))
}

fn create(current: &Path, project: &Path, target: &Path, action: Action) -> io::Result<PathBuf> {
    let invalid = |message| io::Error::new(io::ErrorKind::InvalidInput, message);
    let board = target.to_owned();
    for ext in ["kicad_pcb", "kicad_pro", "kicad_sch", "kicad_prl", "kicad_dru"].into_iter().chain(compatible().then_some("kicad_plan")) {
        if board.with_extension(ext).symlink_metadata().is_ok() {
            return Err(invalid("That name is already in use. Choose another name."));
        }
    }
    if board.parent() != project.parent() || !shares_sheets(current, project) {
        return Err(invalid("This layout no longer points at the shared schematic. Reopen the project."));
    }
    let new_project = board.with_extension("kicad_pro");
    let mut settings: Value = serde_json::from_slice(&fs::read(project)?)?;
    if !settings.is_object() || ["meta", "schematic"].iter().any(|key| settings.get(key).is_some_and(|v| !v.is_object())) {
        return Err(invalid("Cannot read the project settings."));
    }
    settings["meta"]["filename"] = json!(new_project.file_name().and_then(|n| n.to_str()).ok_or_else(|| invalid("Invalid layout name."))?);
    if settings.pointer("/schematic/top_level_sheets/0").is_none() {
        let sheet = project.with_extension("kicad_sch");
        settings["schematic"]["top_level_sheets"] = json!([{
            "filename": sheet.file_name().and_then(|n| n.to_str()).ok_or_else(|| invalid("Invalid sheet name."))?,
            "name": sheet.file_stem().unwrap_or_default().to_string_lossy(),
            "uuid": "00000000-0000-0000-0000-000000000000"
        }]);
    }
    let mut created = Vec::new();
    let mut write = |path: &Path, data: &[u8]| -> io::Result<()> {
        let mut file = fs::File::create_new(path)?;
        created.push(path.to_owned());
        file.write_all(data)?;
        file.sync_all()
    };
    let result = (|| {
        let bytes = if action == Action::Blank {
            kelvin_engine::project::create::stub_board().into_bytes()
        } else {
            fs::read(project.with_extension("kicad_pcb"))?
        };
        write(&board, &bytes)?;
        let local = project.with_extension("kicad_prl");
        if action != Action::Blank && local.try_exists()? {
            let mut view: Value = serde_json::from_slice(&fs::read(local)?)?;
            let next = board.with_extension("kicad_prl");
            if let Some(name) = view.pointer_mut("/meta/filename") {
                *name = json!(next.file_name().unwrap_or_default().to_string_lossy());
            }
            write(&next, &serde_json::to_vec_pretty(&view)?)?;
        }
        let rules = project.with_extension("kicad_dru");
        if rules.try_exists()? {
            write(&board.with_extension("kicad_dru"), &fs::read(rules)?)?;
        }
        let plan = project.with_extension("kicad_plan");
        if action != Action::Blank && compatible() && plan.try_exists()? {
            write(&board.with_extension("kicad_plan"), &fs::read(plan)?)?;
        }
        write(&new_project, &serde_json::to_vec_pretty(&settings)?)?;
        Ok(new_project)
    })();
    if result.is_err() {
        for path in created {
            let _ = fs::remove_file(path);
        }
    }
    result
}

pub(super) fn busy(s: &State) -> Option<&'static str> {
    (s.agent_bar.running.is_some() || s.agents.pending.is_some()).then_some("An agent is working. Stop it first.")
}

pub(super) fn switch(s: &mut State, path: PathBuf) {
    let Some((current, _)) = linked(s) else { return };
    if current == path { return; }
    let refusal = if let Some(reason) = busy(s) {
        Some(reason.to_owned())
    } else if !has_board(&path) {
        Some(format!("{} has no board file.", menu::name(&path)))
    } else {
        (path.parent() != current.parent() || !shares_sheets(current, &path)).then(|| format!("{} no longer points at this schematic.", menu::name(&path)))
    };
    if let Some(refusal) = refusal {
        return s.say(Kind::Refusal { near: None }, "PCB layouts", refusal);
    }
    if let Some(tab) = workspace::tab_of(s, &path) {
        workspace::activate(s, tab);
        return;
    }
    s.before_leaving_the_project(move |s| {
        s.keep_view = Some(View::Board);
        crate::project_manager::open_in_place(s, path, false);
    });
}

#[cfg(test)]
mod tests;
