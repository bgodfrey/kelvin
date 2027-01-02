use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

use kelvin_engine::core::{DocId, Engine};
use serde::Serialize;
use serde_json::Value;

use crate::error::Failure;
use crate::testing::{Scratch, copy_design};

const DESIGN_EXTENSIONS: [&str; 18] = [
    "kicad_pcb", "kicad_sch", "kicad_sym", "kicad_mod", "kicad_wks", "kicad_dbl", "kicad_httplib", "kicad_pro", "kicad_prl", "kicad_dru", "kicad_jobset", "kicad_block",
    "pro", "sch", "lib", "dcm", "brd", "mod",
];
const LIBRARY_TABLES: [&str; 3] = ["sym-lib-table", "fp-lib-table", "design-block-lib-table"];
const KEPT_FOLDERS: [&str; 3] = [".git", ".history", ".kelvin"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Written {
    pub path: PathBuf,
    pub bytes: u64,
}

#[derive(Debug, Clone, Default)]
pub struct Outputs {
    pub(crate) session_at_start: Option<kelvin_engine::ax::Measurement>,
    pub files: Vec<Written>,
    pub writes: Vec<String>,
    pub picture: Option<Vec<u8>>,
    pub asked_to_show: bool,
    pub imported: Option<PathBuf>,
    pub changed: Vec<String>,
    pub(crate) only_rules: bool,
    pub(crate) old_fills: bool,
    pub(crate) unchanged_edit: Option<String>,
    pub build_failure: Option<BuildFailure>,
    pub autoroute: Vec<Value>,
    pub(crate) final_copper: Option<Value>,
    libraries: std::collections::BTreeSet<String>,
    replaced: Vec<(PathBuf, Option<Vec<u8>>)>,
    folders: Vec<FolderGuard>,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct BuildFailure {
    pub reason: String,
    pub spec: Option<String>,
}

#[derive(Debug, Clone)]
struct FolderGuard {
    dir: PathBuf,
    shown: String,
    existed: bool,
    prefix: String,
    files: Vec<PathBuf>,
}

const GUARD_FILES: usize = 2000;
const GUARD_BYTES: u64 = 256 << 20;

fn guarded(dir: &Path, prefix: &str) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| entry.path())
        .filter(|path| path.file_name().is_some_and(|name| name.to_string_lossy().starts_with(prefix)) && !names_a_design_file(&plain_name(path.file_name())))
        .collect()
}

#[derive(Debug, Clone)]
pub(crate) struct Reach {
    pub external: bool,
    pub dry: bool,
    pub reads: Vec<PathBuf>,
}

impl Outputs {
    pub(crate) fn added_pair(&mut self, engine: &mut Engine, nickname: &str, files: &[PathBuf]) {
        engine.reread_library(nickname);
        self.libraries.insert(nickname.to_owned());
        for file in files {
            self.record(file);
        }
    }

    pub(crate) fn reload_withdrawn(&mut self, engine: &mut Engine) {
        for nickname in std::mem::take(&mut self.libraries) {
            engine.reread_library(&nickname);
        }
    }

    pub(crate) fn provisional(&mut self, op: &str, path: &Path) -> Result<(), Failure> {
        if self.replaced.iter().any(|(known, _)| known == path) {
            return Ok(());
        }
        let before = match std::fs::read(path) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(Failure::new("cannot replace the file", op, format!("{}: {error}", path.display()), "close the file in another program, or pick another name inside the project folder")),
        };
        self.replaced.push((path.to_path_buf(), before));
        Ok(())
    }

    pub(crate) fn withdraw(&mut self) -> Option<String> {
        let mut said = Vec::new();
        for (path, before) in std::mem::take(&mut self.replaced) {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let existed = before.is_some();
            let undone = match before {
                Some(bytes) => kelvin_engine::atomic_file::write(&path, &bytes),
                None => std::fs::remove_file(&path),
            };
            match undone {
                Ok(()) => said.push(format!("{name} {}", if existed { "put back as it was" } else { "removed" })),
                Err(error) if !existed && error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => {
                    said.push(format!("{name} could not be taken back ({error})"));
                    continue;
                }
            }
            self.files.retain(|file| file.path != path);
        }
        for guard in std::mem::take(&mut self.folders).into_iter().rev() {
            let mut removed = 0usize;
            for path in guarded(&guard.dir, &guard.prefix) {
                if !guard.files.contains(&path) && std::fs::remove_file(&path).is_ok() {
                    removed += 1;
                    self.files.retain(|file| file.path != path);
                }
            }
            if !guard.existed {
                let _ = std::fs::remove_dir(&guard.dir);
            }
            if removed > 0 {
                said.push(if removed == 1 { format!("1 file removed from {}", guard.shown) } else { format!("{removed} files removed from {}", guard.shown) });
            }
        }
        (!said.is_empty()).then(|| format!("The run failed, so its files were not kept: {}", said.join(", ")))
    }

    pub(crate) fn guard_folder(&mut self, op: &str, dir: &Path, prefix: &str) -> Result<(), Failure> {
        if self.folders.iter().any(|guard| guard.dir == dir) {
            return Ok(());
        }
        let existed = dir.symlink_metadata().is_ok_and(|data| data.file_type().is_dir());
        let files = if existed { guarded(dir, prefix) } else { Vec::new() };
        let bytes: u64 = files.iter().map(|file| file.symlink_metadata().map_or(0, |data| data.len())).sum();
        if files.len() > GUARD_FILES || bytes > GUARD_BYTES {
            return Err(Failure::new("the folder cannot be guarded", op, format!("{} holds {} files and {bytes} bytes of this board; the limit is {GUARD_FILES} files and {GUARD_BYTES} bytes", dir.display(), files.len()), "choose a smaller folder"));
        }
        for file in &files {
            self.provisional(op, file)?;
        }
        let shown = dir.components().rev().take(2).collect::<Vec<_>>().into_iter().rev().map(|part| part.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/");
        self.folders.push(FolderGuard { dir: dir.to_path_buf(), shown, existed, prefix: prefix.to_owned(), files });
        Ok(())
    }

    pub(crate) fn write(&mut self, op: &str, path: &Path, bytes: &[u8]) -> Result<(), Failure> {
        self.provisional(op, path)?;
        let failed = |error: std::io::Error| Failure::new("cannot write the file", op, format!("{}: {error}", path.display()), "close the file in another program, or pick another name inside the project folder");
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(failed)?;
        }
        kelvin_engine::atomic_file::write(path, bytes).map_err(failed)?;
        self.record(path);
        Ok(())
    }

    pub(crate) fn write_text(&mut self, op: &str, path: &Path, text: &str) -> Result<(), Failure> {
        self.provisional(op, path)?;
        kelvin_engine::atomic_file::write_text(path, text).map_err(|error| Failure::new("cannot write the file", op, format!("{}: {error}", path.display()), "close the file in another program, or pick another name inside the project folder"))?;
        self.record(path);
        Ok(())
    }

    pub fn record(&mut self, path: &Path) {
        let bytes = std::fs::metadata(path).map_or(0, |data| data.len());
        self.files.retain(|file| file.path != path);
        self.files.push(Written { path: path.to_path_buf(), bytes });
    }
}

pub(crate) fn project_dir(engine: &Engine, op: &str) -> Result<PathBuf, Failure> {
    let dir = &engine.design().dir;
    match dir.as_os_str().is_empty() {
        true => Err(Failure::new("the design is not saved", op, "files are written into the project folder, and this design has none", "save the design first")),
        false => Ok(dir.clone()),
    }
}

fn refused_path(op: &str, cause: String) -> Failure {
    Failure::new("bad output path", op, cause, "name a path inside the project folder, such as \"fab/jlcpcb\"")
}

pub(crate) fn confined(engine: &Engine, op: &str, full: &Path) -> Result<(), Failure> {
    confined_in(&project_dir(engine, op)?, op, full)
}

pub(crate) fn confined_in(root: &Path, op: &str, full: &Path) -> Result<(), Failure> {
    let existing = full.ancestors().find(|ancestor| ancestor.symlink_metadata().is_ok()).unwrap_or(root);
    let real = |path: &Path| std::fs::canonicalize(path).map_err(|error| refused_path(op, format!("{} is a link that cannot be followed: {error}", path.display())));
    let (reached, base) = (real(existing)?, real(root)?);
    let Ok(resolved) = reached.strip_prefix(&base) else {
        return Err(refused_path(op, format!("{} leaves the project folder through a link", full.display())));
    };
    let named = full.strip_prefix(root).unwrap_or(Path::new(""));
    if named.components().chain(resolved.components()).any(|part| KEPT_FOLDERS.contains(&plain_name(Some(part.as_os_str())).as_str())) {
        return Err(refused_path(op, format!("{} is inside a version control or history folder, or .kelvin", full.display())));
    }
    Ok(())
}

fn plain_name(part: Option<&OsStr>) -> String {
    part.map(|part| part.to_string_lossy().trim_end_matches(['.', ' ']).to_lowercase()).unwrap_or_default()
}

fn extension(name: &str) -> &str {
    name.rsplit_once('.').map_or("", |(_, extension)| extension)
}

fn names_a_design_file(name: &str) -> bool {
    LIBRARY_TABLES.contains(&name) || DESIGN_EXTENSIONS.contains(&extension(name))
}

pub(crate) fn staged(engine: &Engine, op: &str, target: &Path) -> Result<(), Failure> {
    let root = project_dir(engine, op)?;
    let absolute = |path: &Path| std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let full = absolute(target);
    let roots = [Some(absolute(&root)), std::fs::canonicalize(&root).ok()];
    let Some(relative) = roots.iter().flatten().find_map(|root| full.strip_prefix(root).ok()) else {
        return Err(refused_path(op, format!("{} is outside the project folder", target.display())));
    };
    match relative.as_os_str().is_empty() {
        true => Ok(()),
        false => inside(engine, op, &relative.to_string_lossy()).map(drop),
    }
}

fn device_name(part: &str) -> bool {
    let stem = part.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let numbered = |prefix: &str| stem.strip_prefix(prefix).is_some_and(|rest| matches!(rest, "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "\u{b9}" | "\u{b2}" | "\u{b3}"));
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") || numbered("COM") || numbered("LPT")
}

pub fn inside(engine: &Engine, op: &str, relative: &str) -> Result<PathBuf, Failure> {
    let path = Path::new(relative);
    let plain = path.components().all(|part| matches!(part, Component::Normal(_) | Component::CurDir));
    let reserved = cfg!(windows) && (relative.contains(':') || path.components().any(|part| device_name(&part.as_os_str().to_string_lossy())));
    if relative.is_empty() || !plain || reserved {
        return Err(refused_path(op, format!("{relative:?} does not stay inside the project folder")));
    }
    let full = project_dir(engine, op)?.join(path);
    confined(engine, op, &full)?;
    Ok(full)
}

pub fn copy_assembly_marks(engine: &Engine, folder: &Path, board: &Path, marks: &str) -> std::io::Result<()> {
    use std::io::{Error, ErrorKind, Write};

    let name = board.file_name().ok_or(ErrorKind::InvalidInput)?;
    let relative = folder.join(name).with_extension("assembly.json");
    let path = inside(engine, "Placement marks", relative.to_str().ok_or(ErrorKind::InvalidInput)?)
        .map_err(|_| Error::from(ErrorKind::PermissionDenied))?;
    let mut file = std::fs::File::create_new(&path)?;
    let result = file.write_all(marks.as_bytes()).and_then(|()| file.sync_all());
    if result.is_err() {
        drop(file);
        std::fs::remove_file(path)?;
    }
    result
}

pub(crate) fn replaceable(engine: &Engine, op: &str, target: &Path, writes: &str) -> Result<(), Failure> {
    let belongs = |cause: &str| Failure::new("the file belongs to a design", op, format!("{} {cause}", target.display()), "choose another name");
    let real = match std::fs::canonicalize(target) {
        Ok(real) => real,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let name = plain_name(target.file_name());
            return match names_a_design_file(&name) && extension(&name) != writes {
                true => Err(belongs("has the name of a design or library file, which this does not write")),
                false => Ok(()),
            };
        }
        Err(error) => return Err(Failure::new("cannot replace the file", op, format!("{}: {error}", target.display()), "close the file in another program, or pick another name inside the project folder")),
    };
    let name = plain_name(real.file_name());
    let design = engine.design();
    let open = design.documents().into_iter().filter(|doc| !matches!(doc, DocId::Footprint(_))).any(|doc| std::fs::canonicalize(design.file(doc)).is_ok_and(|file| file == real));
    if open || names_a_design_file(&name) {
        return Err(belongs("is a design or library file, and an export never replaces one"));
    }
    if extension(&name) != writes {
        return Err(Failure::new("the file holds something else", op, format!("{} exists and is not a .{writes} file, so it is not replaced", target.display()), "choose another name"));
    }
    Ok(())
}

pub(crate) fn target(engine: &Engine, op: &str, relative: &str, writes: &str) -> Result<PathBuf, Failure> {
    let full = inside(engine, op, relative)?;
    replaceable(engine, op, &full, writes)?;
    Ok(full)
}

pub(crate) fn board_path(engine: &Engine, op: &str) -> Result<PathBuf, Failure> {
    let path = engine.design().board.as_ref().map(|(path, _)| path.clone());
    path.filter(|path| !path.as_os_str().is_empty()).ok_or_else(|| Failure::new("no board", op, "the open design has no board file", "open a .kicad_pcb"))
}

pub(crate) fn board_on_disk(engine: &Engine, op: &str) -> Result<(Option<Scratch>, PathBuf), Failure> {
    let path = board_path(engine, op)?;
    let changed = engine.modified().contains(&DocId::Board);
    if path.is_file() && !changed && !engine.project_modified() && !engine.drc_rules_modified() {
        return Ok((None, path));
    }
    let (scratch, copy) = copy_design(&path)?;
    if changed {
        write_staged(op, &copy, engine.design().render(DocId::Board).as_bytes())?;
    }
    if engine.project_modified() && let Some(project) = &engine.project {
        write_staged(op, &copy.with_extension("kicad_pro"), project.file.write().as_bytes())?;
    }
    if engine.drc_rules_modified() {
        let rules = copy.with_extension("kicad_dru");
        if let Some(text) = &engine.design().drc_rules {
            write_staged(op, &rules, text.as_bytes())?;
        } else if rules.try_exists().map_err(|error| Failure::new("cannot inspect the staged rules", op, error.to_string(), "check the temporary folder"))? {
            std::fs::remove_file(&rules).map_err(|error| Failure::new("cannot remove the staged rules", op, error.to_string(), "check the temporary folder"))?;
        }
    }
    Ok((Some(scratch), copy))
}

pub(crate) fn stem(path: &Path) -> String {
    path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default()
}

pub(crate) fn write_staged(op: &str, path: &Path, bytes: &[u8]) -> Result<(), Failure> {
    let failed = |error: std::io::Error| Failure::new("cannot write the file", op, format!("{}: {error}", path.display()), "close the file in another program, or pick another name inside the project folder");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(failed)?;
    }
    kelvin_engine::atomic_file::write(path, bytes).map_err(failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_run_removes_only_the_bundle_files_it_added() {
        let scratch = crate::testing::scratch("guard-user-files");
        std::fs::write(scratch.join("t-gerbers.zip"), b"old").unwrap();
        let mut written = Outputs::default();
        written.guard_folder("test", &scratch, "t").unwrap();
        for name in ["t-gerbers.zip", "t-bom.csv", "notes.txt", "t.kicad_prl", "_autosave-t.kicad_pcb"] {
            std::fs::write(scratch.join(name), b"new").unwrap();
        }
        written.withdraw();
        let mut left: Vec<String> = std::fs::read_dir(&scratch).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, ["_autosave-t.kicad_pcb", "notes.txt", "t-gerbers.zip", "t.kicad_prl"]);
        assert_eq!(std::fs::read(scratch.join("t-gerbers.zip")).unwrap(), b"old");
    }
}
