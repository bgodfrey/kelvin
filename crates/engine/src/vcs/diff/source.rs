use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use crate::import::common::wx_log::WxLog;
use crate::import::kicad_legacy::board::load_board;
use crate::pcb::board::Board;
use crate::sch::eeschema_helpers::{load_schematic, LoadedSchematic};
use crate::vcs::{Repo, is_project_file};

use super::{diff_boards, diff_schematics, Diff, DiffError};

const USAGE: &str = "give one file (HEAD against the working tree), a revision and a file, two revisions and a file, two files, or REVISION:FILE pairs";
const SCHEMATIC_EXTENSIONS: [&str; 7] = ["kicad_sch", "kicad_pro", "kicad_sym", "kicad_wks", "sch", "lib", "dcm"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocKind {
    Board,
    Schematic,
}

impl DocKind {
    pub fn extension(self) -> &'static str {
        match self {
            DocKind::Board => "kicad_pcb",
            DocKind::Schematic => "kicad_sch",
        }
    }

    pub fn noun(self) -> &'static str {
        match self {
            DocKind::Board => "board",
            DocKind::Schematic => "schematic",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Revision {
    pub id: String,
    pub short: String,
    pub subject: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Version {
    Working,
    File,
    Commit(Revision),
}

#[derive(Debug)]
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Scratch, DiffError> {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join("kelvin-diff").join(format!("{}-{}", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(|error| DiffError::Io { path: dir.clone(), error })?;
        Ok(Scratch(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Debug)]
pub struct Side {
    pub shown: PathBuf,
    pub file: PathBuf,
    pub version: Version,
    contents: Option<Vec<u8>>,
    _scratch: Option<Scratch>,
}

impl Side {
    pub fn from_text(shown: PathBuf, text: String) -> Side {
        Side { file: shown.clone(), shown, version: Version::Working, contents: Some(text.into_bytes()), _scratch: None }
    }

    pub fn from_sheets(project: &Path, root: &Path, sheets: &[(PathBuf, String)]) -> Result<Side, DiffError> {
        let scratch = Scratch::new()?;
        let placed = |file: &Path| match file.strip_prefix(project) {
            Ok(relative) => scratch.0.join(relative),
            Err(_) => scratch.0.join(file.file_name().unwrap_or_default()),
        };
        let write = |to: &Path, bytes: &[u8]| {
            let made = to.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(to, bytes));
            made.map_err(|error| DiffError::Io { path: to.to_path_buf(), error })
        };
        for (file, text) in sheets {
            write(&placed(file), text.as_bytes())?;
        }
        for beside in [root.with_extension("kicad_pro"), project.join("sym-lib-table")] {
            match std::fs::read(&beside) {
                Ok(bytes) => write(&placed(&beside), &bytes)?,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(DiffError::Io { path: beside, error }),
            }
        }
        let file = placed(root);
        Ok(Side { shown: root.to_path_buf(), file, version: Version::Working, contents: None, _scratch: Some(scratch) })
    }

    pub fn on_disk(path: PathBuf, version: Version) -> Result<Side, DiffError> {
        if !path.is_file() {
            return Err(DiffError::Argument(format!("{} does not exist", path.display())));
        }
        Ok(Side { shown: path.clone(), file: path, version, contents: None, _scratch: None })
    }

    pub fn label(&self) -> String {
        match &self.version {
            Version::Working => "working tree".into(),
            Version::File => self.shown.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default(),
            Version::Commit(revision) => format!("{} {}", revision.short, revision.subject),
        }
    }

    pub fn project(&self) -> Option<serde_json::Value> {
        let beside = self.shown.with_extension("kicad_pro");
        let bytes = match &self.version {
            Version::Commit(revision) => {
                let (repo, inside) = repository(&beside).ok()?;
                let output = repo.git().output(&["cat-file", "blob", &format!("{}:{inside}", revision.id)]).ok()?;
                output.status.success().then_some(output.stdout)?
            }
            Version::Working | Version::File => std::fs::read(&beside).ok()?,
        };
        serde_json::from_slice(&bytes).ok()
    }

    fn bytes(&self) -> Result<Vec<u8>, DiffError> {
        match &self.contents {
            Some(bytes) => Ok(bytes.clone()),
            None => std::fs::read(&self.file).map_err(|error| DiffError::Io { path: self.file.clone(), error }),
        }
    }

    pub fn board(&self) -> Result<Board, DiffError> {
        let bytes = self.bytes()?;
        let failed = |message: String| DiffError::Parse { path: format!("{} ({})", self.shown.display(), self.label()), message };
        if bytes.starts_with(b"PCBNEW-BOARD") {
            return load_board(&self.shown.display().to_string(), &bytes, &mut WxLog::untimed()).map_err(|error| failed(error.to_string()));
        }
        if self.shown.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("brd")) {
            let shown = self.shown.display();
            return Err(DiffError::Argument(format!("{shown} ({}) is a .brd file that is not a KiCad legacy board; convert it with `kelvin pcb import {shown}` and compare the .kicad_pcb", self.label())));
        }
        crate::pcb::parse_board(&crate::richio::utf8_text(&bytes)).map_err(|error| failed(error.to_string()))
    }

    pub fn schematic(&self) -> Result<LoadedSchematic, DiffError> {
        load_schematic(&self.file).map_err(|error| DiffError::Parse { path: format!("{} ({})", self.shown.display(), self.label()), message: error.to_string() })
    }
}

#[derive(Debug)]
pub struct Pair {
    pub kind: DocKind,
    pub before: Side,
    pub after: Side,
}

impl Pair {
    pub fn name(&self) -> String {
        self.after.shown.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
    }

    pub fn title(&self) -> String {
        format!("{}: {} \u{2192} {}", self.name(), self.before.label(), self.after.label())
    }

    pub fn diff(&self) -> Result<Diff, DiffError> {
        match self.kind {
            DocKind::Board => Ok(diff_boards(&self.before.board()?, &self.after.board()?)),
            DocKind::Schematic => diff_schematics(&self.before.schematic()?, &self.after.schematic()?),
        }
    }
}

enum Spec {
    File(PathBuf),
    At(String, PathBuf),
    Revision(String),
    Range(String, String),
}

fn looks_like_design(path: &Path) -> bool {
    path.extension().and_then(|extension| extension.to_str()).is_some_and(|extension| matches!(extension, "kicad_pcb" | "kicad_sch" | "kicad_pro" | "brd" | "sch"))
}

fn design_file(kind: DocKind, path: PathBuf) -> Result<PathBuf, DiffError> {
    if path.is_dir() {
        let mut projects: Vec<PathBuf> = std::fs::read_dir(&path)
            .map_err(|error| DiffError::Io { path: path.clone(), error })?
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|file| is_project_file(file))
            .collect();
        projects.sort();
        return match &projects[..] {
            [project] => Ok(project.with_extension(kind.extension())),
            [] => Err(DiffError::Argument(format!("{} has no .kicad_pro file; name the {} file", path.display(), kind.noun()))),
            _ => Err(DiffError::Argument(format!("{} has {} projects; name the {} file", path.display(), projects.len(), kind.noun()))),
        };
    }
    match path.extension().and_then(|extension| extension.to_str()) {
        Some("kicad_pro") => Ok(path.with_extension(kind.extension())),
        Some("kicad_pcb" | "brd") if kind == DocKind::Schematic => Err(DiffError::Argument(format!("{} is a board; use `kelvin pcb diff`", path.display()))),
        Some("kicad_sch" | "sch") if kind == DocKind::Board => Err(DiffError::Argument(format!("{} is a schematic; use `kelvin sch diff`", path.display()))),
        _ => Ok(path),
    }
}

fn parse(kind: DocKind, arg: &str, cwd: &Path) -> Result<Spec, DiffError> {
    let path = cwd.join(arg);
    if path.exists() || (looks_like_design(&path) && !arg.contains(':')) {
        return Ok(Spec::File(design_file(kind, path)?));
    }
    if let Some((revision, file)) = arg.split_once(':')
        && revision.len() > 1
        && !file.is_empty()
    {
        return Ok(Spec::At(revision.into(), design_file(kind, cwd.join(file))?));
    }
    if let Some((from, to)) = arg.split_once("..") {
        let or_head = |revision: &str| if revision.is_empty() { "HEAD".to_string() } else { revision.to_string() };
        return Ok(Spec::Range(or_head(from), or_head(to.trim_start_matches('.'))));
    }
    Ok(Spec::Revision(arg.into()))
}

fn repository(path: &Path) -> Result<(Repo, String), DiffError> {
    let mut dir = path.parent().unwrap_or(Path::new("."));
    while !dir.is_dir() {
        dir = dir.parent().ok_or_else(|| DiffError::Argument(format!("{} does not exist", path.display())))?;
    }
    let repo = Repo::discover(dir)?;
    let rest = path.strip_prefix(dir).map_err(|_| DiffError::Argument(format!("{} does not exist", path.display())))?;
    let inside = format!("{}{}", repo.prefix(), rest.to_string_lossy().replace('\\', "/"));
    Ok((repo, inside))
}

fn revision(repo: &Repo, name: &str) -> Result<Revision, DiffError> {
    let unknown = || DiffError::Argument(format!("`{name}` is not a commit in {}; `git log --oneline` lists the commits", repo.workdir().display()));
    if name.starts_with('-') {
        return Err(unknown());
    }
    let id = repo.git().try_run(&["rev-parse", "--verify", "-q", &format!("{name}^{{commit}}")]).ok_or_else(unknown)?.trim().to_string();
    let described = repo.git().run(&["log", "-1", "--format=%h%x00%s", &id])?;
    let (short, subject) = described.trim_end().split_once('\0').unwrap_or((described.trim_end(), ""));
    Ok(Revision { short: short.into(), subject: subject.into(), id })
}

fn checkout_schematics(repo: &Repo, revision: &Revision, scratch: &Path) -> Result<(), DiffError> {
    let listed = repo.git().run(&["ls-tree", "-r", "-z", "--name-only", "--full-tree", &revision.id])?;
    let wanted: String = listed
        .split('\0')
        .filter(|file| {
            let path = Path::new(file);
            path.extension().and_then(|extension| extension.to_str()).is_some_and(|extension| SCHEMATIC_EXTENSIONS.contains(&extension)) || path.file_name().is_some_and(|name| name == "sym-lib-table")
        })
        .map(|file| format!("{file}\0"))
        .collect();
    let index = scratch.join("index").to_string_lossy().into_owned();
    let env = [("GIT_INDEX_FILE", index.as_str())];
    repo.git().run_with(&["read-tree", &revision.id], &env, b"", None)?;
    let prefix = format!("--prefix={}/", scratch.join("tree").to_string_lossy().replace('\\', "/"));
    repo.git().run_with(&["checkout-index", "-z", "--stdin", &prefix], &env, wanted.as_bytes(), None)?;
    Ok(())
}

fn committed(kind: DocKind, name: &str, path: PathBuf) -> Result<Side, DiffError> {
    let (repo, inside) = repository(&path)?;
    let revision = revision(&repo, name)?;
    let spec = format!("{}:{inside}", revision.id);
    if !repo.git().succeeds(&["cat-file", "-e", &spec]) {
        return Err(DiffError::Missing { path: inside, revision: format!("{name} ({})", revision.short) });
    }
    match kind {
        DocKind::Board => {
            let output = repo.git().output(&["cat-file", "blob", &spec])?;
            if !output.status.success() {
                return Err(DiffError::Missing { path: inside, revision: name.into() });
            }
            Ok(Side { shown: path.clone(), file: path, version: Version::Commit(revision), contents: Some(output.stdout), _scratch: None })
        }
        DocKind::Schematic => {
            let scratch = Scratch::new()?;
            checkout_schematics(&repo, &revision, &scratch.0)?;
            let file = scratch.0.join("tree").join(&inside);
            Ok(Side { shown: path, file, version: Version::Commit(revision), contents: None, _scratch: Some(scratch) })
        }
    }
}

enum Want {
    Disk(PathBuf, Version),
    Commit(String, PathBuf),
}

impl Want {
    fn load(self, kind: DocKind) -> Result<Side, DiffError> {
        match self {
            Want::Disk(path, version) => Side::on_disk(path, version),
            Want::Commit(name, path) => committed(kind, &name, path),
        }
    }

    fn present(&self) -> Result<bool, DiffError> {
        match self {
            Want::Disk(path, _) => Ok(path.is_file()),
            Want::Commit(name, path) => {
                let (repo, inside) = repository(path)?;
                let revision = revision(&repo, name)?;
                Ok(repo.git().succeeds(&["cat-file", "-e", &format!("{}:{inside}", revision.id)]))
            }
        }
    }

    fn name(&self) -> String {
        match self {
            Want::Disk(_, Version::Working) => "the working tree".into(),
            Want::Disk(path, _) => path.display().to_string(),
            Want::Commit(name, _) => name.clone(),
        }
    }
}

fn wanted(kind: DocKind, args: &[String], cwd: &Path) -> Result<[Want; 2], DiffError> {
    let mut specs: Vec<Spec> = args.iter().map(|arg| parse(kind, arg, cwd)).collect::<Result<_, _>>()?;
    let usage = || DiffError::Argument(USAGE.into());
    let revisions_then_file = specs.len() > 1 && matches!(specs.last(), Some(Spec::File(_))) && specs[..specs.len() - 1].iter().all(|spec| matches!(spec, Spec::Revision(_) | Spec::Range(..)));
    Ok(if revisions_then_file || matches!(specs[..], [Spec::File(_)]) {
        let Some(Spec::File(path)) = specs.pop() else { return Err(usage()) };
        let revisions: Vec<String> = specs
            .into_iter()
            .flat_map(|spec| match spec {
                Spec::Range(from, to) => vec![from, to],
                Spec::Revision(name) => vec![name],
                Spec::File(_) | Spec::At(..) => Vec::new(),
            })
            .collect();
        match &revisions[..] {
            [] => [Want::Commit("HEAD".into(), path.clone()), Want::Disk(path, Version::Working)],
            [from] => [Want::Commit(from.clone(), path.clone()), Want::Disk(path, Version::Working)],
            [from, to] => [Want::Commit(from.clone(), path.clone()), Want::Commit(to.clone(), path)],
            _ => return Err(usage()),
        }
    } else {
        match <[Spec; 1]>::try_from(specs) {
            Ok([Spec::At(name, path)]) => [Want::Commit(name, path.clone()), Want::Disk(path, Version::Working)],
            Ok(_) => return Err(usage()),
            Err(specs) => {
                let Ok([first, second]) = <[Spec; 2]>::try_from(specs) else { return Err(usage()) };
                match (first, second) {
                    (Spec::File(a), Spec::File(b)) => [Want::Disk(a, Version::File), Want::Disk(b, Version::File)],
                    (Spec::At(a, p), Spec::At(b, q)) => [Want::Commit(a, p), Want::Commit(b, q)],
                    (Spec::At(a, p), Spec::File(q)) => [Want::Commit(a, p), Want::Disk(q, Version::File)],
                    (Spec::File(p), Spec::At(b, q)) => [Want::Disk(p, Version::File), Want::Commit(b, q)],
                    (Spec::At(a, p), Spec::Revision(b)) => [Want::Commit(a, p.clone()), Want::Commit(b, p)],
                    (Spec::Revision(a), Spec::At(b, q)) => [Want::Commit(a, q.clone()), Want::Commit(b, q)],
                    _ => return Err(usage()),
                }
            }
        }
    })
}

pub fn resolve_pair(kind: DocKind, args: &[String], cwd: &Path) -> Result<Pair, DiffError> {
    let [before, after] = wanted(kind, args, cwd)?;
    Ok(Pair { kind, before: before.load(kind)?, after: after.load(kind)? })
}

pub fn absent_sides(kind: DocKind, args: &[String], cwd: &Path) -> Result<[Option<String>; 2], DiffError> {
    let [before, after] = wanted(kind, args, cwd)?;
    let absent = |side: &Want| Ok::<_, DiffError>((!side.present()?).then(|| side.name()));
    Ok([absent(&before)?, absent(&after)?])
}

pub fn named_design(arg: &str, cwd: &Path) -> Option<PathBuf> {
    let path = cwd.join(arg);
    if path.exists() || (looks_like_design(&path) && !arg.contains(':')) {
        return Some(path);
    }
    arg.split_once(':').filter(|(revision, file)| revision.len() > 1 && !file.is_empty()).map(|(_, file)| cwd.join(file))
}
