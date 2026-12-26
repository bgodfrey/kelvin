use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::import::check::{FactoryCheck, Verdict, check_import};

use super::import_any::{import_any, importable};
use super::{CommandError, refused};

const DEPTH: usize = 8;
const EXTENSIONS: [&str; 9] = ["prjpcb", "pcbdoc", "brd", "sch", "schdoc", "cpa", "pcb", "asc", "epro"];

#[derive(Debug, Serialize)]
pub struct FolderRow {
    pub source: PathBuf,
    pub project: Option<PathBuf>,
    pub outcome: &'static str,
    pub line: String,
    pub name: String,
    pub state: String,
    pub check: Option<FactoryCheck>,
}

#[derive(Debug, Serialize)]
pub struct FolderImport {
    pub into: PathBuf,
    pub rows: Vec<FolderRow>,
}

fn walk(folder: &Path, depth: usize, skip: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(folder) else { return };
    for path in entries.flatten().map(|entry| entry.path()) {
        if path.is_symlink() || path.file_name().is_some_and(|name| name.to_string_lossy().starts_with('.')) {
            continue;
        }
        if path.is_dir() {
            if depth > 0 && std::path::absolute(&path).ok().as_deref() != Some(skip) {
                walk(&path, depth - 1, skip, found);
            }
        } else {
            found.push(path);
        }
    }
}

fn extension(path: &Path) -> String {
    path.extension().map(|extension| extension.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn rank(path: &Path) -> usize {
    EXTENSIONS.iter().position(|known| *known == extension(path)).unwrap_or(EXTENSIONS.len())
}

pub fn projects_in(folder: &Path, skip: &Path) -> Vec<PathBuf> {
    let skip = std::path::absolute(skip).unwrap_or_default();
    let mut files = Vec::new();
    walk(folder, DEPTH, &skip, &mut files);
    files.retain(|file| rank(file) < EXTENSIONS.len() && importable(file));
    files.sort_by_key(|file| (rank(file), file.clone()));
    let stem = |path: &Path| path.file_stem().map(|stem| stem.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mut chosen: Vec<PathBuf> = Vec::new();
    for file in files {
        let taken = chosen.iter().any(|other| {
            let altium = extension(other) == "prjpcb" && matches!(extension(&file).as_str(), "pcbdoc" | "schdoc") && file.parent() == other.parent();
            altium || other.parent() == file.parent() && (stem(other) == stem(&file) || extension(other) == "pcbdoc" && extension(&file) == "schdoc")
        });
        if !taken {
            chosen.push(file);
        }
    }
    chosen.sort();
    chosen
}

fn one(source: &Path, from: &Path, into: &Path) -> FolderRow {
    let relative = source.strip_prefix(from).unwrap_or(source);
    let stem = source.file_stem().unwrap_or_default();
    let mut folder = into.join(relative.parent().unwrap_or(Path::new(""))).join(stem);
    if folder.exists() {
        folder.set_file_name(format!("{}-{}", stem.to_string_lossy(), extension(source)));
    }
    let shown = relative.display();
    let to = folder.join(stem).with_extension("kicad_pro");
    match import_any(source, &to, None, false, false) {
        Err(error) => FolderRow { source: source.to_path_buf(), project: None, outcome: "failed", line: format!("{shown}: failed. {error}"), name: shown.to_string(), state: format!("Failed: {error}"), check: None },
        Ok(report) => {
            let project = PathBuf::from(report["project"].as_str().unwrap_or_default());
            let check = check_import(source, &project.with_extension("kicad_pcb"), None);
            let (outcome, said) = match check.verdict {
                Verdict::Fine => ("fine", "Fine. "),
                Verdict::Differences if check.areas_only => ("areas", ""),
                Verdict::Differences => ("differences", ""),
                Verdict::Partly => ("partly", "Converted. "),
                Verdict::NotChecked => ("not checked", "Converted. "),
            };
            let state = match (outcome, check.result.total()) {
                ("fine", _) => "Same".to_owned(),
                ("partly", _) => "Partly checked".to_owned(),
                ("areas", _) => "Copper areas differ".to_owned(),
                ("differences", 1) => "1 difference".to_owned(),
                ("differences", count) => format!("{count} differences"),
                _ if check.old_files.is_some() => "Not checked: files are from another version".to_owned(),
                _ => "Not checked: no Gerber files beside it".to_owned(),
            };
            FolderRow { source: source.to_path_buf(), project: Some(project), outcome, line: format!("{shown}: {said}{}", check.summary), name: shown.to_string(), state, check: Some(check) }
        }
    }
}

pub fn free_folder(beside: &Path) -> PathBuf {
    let name = beside.file_name().unwrap_or_default().to_string_lossy();
    let empty = |folder: &Path| std::fs::read_dir(folder).map_or(!folder.exists(), |mut entries| entries.next().is_none());
    (1..1000)
        .map(|number| beside.with_file_name(if number == 1 { format!("{name}-kicad") } else { format!("{name}-kicad-{number}") }))
        .find(|folder| empty(folder))
        .unwrap_or_else(|| beside.with_file_name(format!("{name}-kicad-new")))
}

pub fn import_folder(from: &Path, into: &Path, mut progress: impl FnMut(&FolderRow)) -> Result<FolderImport, CommandError> {
    if into.exists() && fs::read_dir(into).map_err(refused)?.next().is_some() {
        return Err(CommandError::Refused(format!("{} already has files in it. Pick a new or empty folder", into.display())));
    }
    let sources = projects_in(from, into);
    if sources.is_empty() {
        return Err(CommandError::Refused(format!("No project Kelvin can import was found in {}", from.display())));
    }
    fs::create_dir_all(into).map_err(refused)?;
    let mut rows: Vec<FolderRow> = sources.iter().map(|source| {
        let row = one(source, from, into);
        progress(&row);
        row
    }).collect();
    rows.sort_by_key(|row| ["failed", "differences", "areas", "not checked", "fine"].iter().position(|outcome| *outcome == row.outcome));
    Ok(FolderImport { into: into.to_path_buf(), rows })
}
