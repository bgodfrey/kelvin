// Port of KiCad 10.0.8 common/local_history.cpp: the saver registry (`RegisterSaver` and the runners), the autosave
// files, the background commit of the mirror mode (`commitInBackground`), and `DIR_LOOP_GUARD` of common/gestfich.cpp
// with the CONFINE_TO_ROOT policy.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::thread::JoinHandle;

use super::history_config::{BackupLocation, HistoryConfig, autosave_root};
use super::history_limit::{read_commit, write_commit};
use super::local_history::{AUTHOR_EMAIL, AUTHOR_NAME, HistoryLock, LocalHistory, is_project_directory};
use super::{Git, Repo};
use crate::sexpr::{FormatMode, prettify};

const AUTOSAVE_PREFIX: &str = "_autosave-";

#[derive(Debug, Clone, Default)]
pub struct HistoryFileData {
    pub relative_path: String,
    pub content: Vec<u8>,
    pub source_path: Option<PathBuf>,
    pub prettify: Option<FormatMode>,
}

pub type Saver = Box<dyn Fn(&Path, &mut Vec<HistoryFileData>) + Send>;

struct SaverEntry {
    saver: Saver,
    lifetime: Weak<()>,
    tracked: bool,
}

pub struct HistoryManager {
    history: LocalHistory,
    savers: BTreeMap<u64, SaverEntry>,
    pending: Option<JoinHandle<Result<bool, String>>>,
    in_progress: Arc<AtomicBool>,
}

fn invalid_path(relative: &str) -> bool {
    let path = Path::new(relative);
    relative.is_empty() || path.is_absolute() || path.has_root()
}

fn join_destination(root: &Path, relative: &str) -> PathBuf {
    relative.split(['/', '\\']).filter(|part| !part.is_empty()).fold(root.to_path_buf(), |path, part| path.join(part))
}

pub(super) fn resolve_autosave_destination(root: &Path, relative: &str, location: BackupLocation) -> PathBuf {
    let path = join_destination(root, relative);
    match location {
        BackupLocation::ProjectDir => {
            let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            path.with_file_name(format!("{AUTOSAVE_PREFIX}{name}"))
        }
        BackupLocation::UserDir => path,
    }
}

fn source_for_autosave_file(autosave: &Path, project: &Path, root: &Path, location: BackupLocation) -> Option<PathBuf> {
    match location {
        BackupLocation::ProjectDir => {
            let name = autosave.file_name()?.to_string_lossy().into_owned();
            let stripped = name.strip_prefix(AUTOSAVE_PREFIX)?;
            Some(autosave.with_file_name(stripped))
        }
        BackupLocation::UserDir => autosave.strip_prefix(root).ok().map(|relative| project.join(relative)),
    }
}

fn files_content_equal(a: &Path, b: &Path) -> bool {
    match (std::fs::read(a), std::fs::read(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

fn newer(copy: &Path, source: &Path) -> bool {
    let modified = |path: &Path| std::fs::metadata(path).and_then(|meta| meta.modified()).ok();
    match (modified(source), modified(copy)) {
        (None, Some(_)) => true,
        (Some(saved), Some(draft)) => draft > saved,
        _ => false,
    }
}

pub(super) fn newer_or_equal(copy: &Path, source: &Path) -> bool {
    newer(copy, source) || files_content_equal(copy, source)
}

fn payload(entry: &HistoryFileData) -> Option<Vec<u8>> {
    if !entry.content.is_empty() {
        return Some(match (entry.prettify, std::str::from_utf8(&entry.content)) {
            (Some(mode), Ok(text)) => prettify(text, mode).into_bytes(),
            _ => entry.content.clone(),
        });
    }
    std::fs::read(entry.source_path.as_ref()?).ok()
}

struct DirLoopGuard {
    root: PathBuf,
    visited: HashSet<PathBuf>,
}

impl DirLoopGuard {
    fn new(root: &Path) -> Option<DirLoopGuard> {
        let root = std::fs::canonicalize(root).ok()?;
        Some(DirLoopGuard { visited: HashSet::from([root.clone()]), root })
    }

    fn should_descend(&mut self, directory: &Path) -> bool {
        match std::fs::canonicalize(directory) {
            Ok(canonical) if canonical.starts_with(&self.root) => self.visited.insert(canonical),
            _ => false,
        }
    }
}

pub fn collect_autosave_file_pairs(root: &Path, project: &Path, location: BackupLocation) -> Vec<(PathBuf, PathBuf)> {
    let mut results = Vec::new();
    if !root.is_dir() {
        return results;
    }
    let Some(mut guard) = DirLoopGuard::new(root) else { return results };
    fn walk(dir: &Path, root: &Path, project: &Path, location: BackupLocation, guard: &mut DirLoopGuard, results: &mut Vec<(PathBuf, PathBuf)>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let (name, path) = (entry.file_name().to_string_lossy().into_owned(), entry.path());
            if path.is_dir() {
                if location == BackupLocation::ProjectDir && (name == ".history" || name.ends_with("-backups")) {
                    continue;
                }
                if guard.should_descend(&path) {
                    walk(&path, root, project, location, guard, results);
                }
            } else if (location != BackupLocation::ProjectDir || name.starts_with(AUTOSAVE_PREFIX))
                && let Some(source) = source_for_autosave_file(&path, project, root, location)
            {
                results.push((path, source));
            }
        }
    }
    walk(root, root, project, location, &mut guard, &mut results);
    results
}

enum Built {
    Commit(String, String),
    Renamed(String),
    Unchanged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum KillPoint {
    SaveBuilt,
    DraftBuilt,
    HeadMoved,
    Tagged,
    RestoreAttached,
}

#[cfg(test)]
pub(super) static KILL_AT: std::sync::Mutex<Vec<(PathBuf, KillPoint)>> = std::sync::Mutex::new(Vec::new());

fn head_of(git: &Git) -> Option<String> {
    git.try_run(&["rev-parse", "--verify", "-q", "HEAD"]).map(|oid| oid.trim().to_string())
}

impl LocalHistory {
    fn mirror(&self, data: &[HistoryFileData]) -> Result<(), String> {
        let history = &self.history;
        let failed = |path: &Path, error: std::io::Error| format!("{}: {error}", path.display());
        std::fs::create_dir_all(history).map_err(|error| failed(history, error))?;
        for entry in data {
            let destination = join_destination(history, &entry.relative_path);
            if let Some(parent) = destination.parent() {
                std::fs::create_dir_all(parent).map_err(|error| failed(parent, error))?;
            }
            match payload(entry) {
                Some(bytes) => std::fs::write(&destination, bytes).map_err(|error| failed(&destination, error))?,
                None if entry.source_path.is_some() => return Err(format!("{}: the file could not be read", entry.relative_path)),
                None => {}
            }
        }
        Ok(())
    }

    fn mirror_git(&self) -> Git {
        Git::with_git_dir(&self.history.join(".git"), &self.history)
    }

    fn build(&self, git: &Git, title: &str, data: &[HistoryFileData], manual: bool, parent: Option<&str>) -> Result<Built, String> {
        for entry in data {
            let relative = entry.relative_path.replace('\\', "/");
            if join_destination(&self.history, &entry.relative_path).is_file() {
                git.run(&["add", "--force", "--", &relative]).map_err(|error| error.to_string())?;
            }
        }
        let index_tree = git.run(&["write-tree"]).map_err(|error| error.to_string())?;
        let index_tree = index_tree.trim();
        let has_changes = match parent {
            Some(parent) => git.try_run(&["rev-parse", "--verify", "-q", &format!("{parent}^{{tree}}")]).is_none_or(|tree| tree.trim() != index_tree),
            None => manual || !data.iter().all(|entry| files_content_equal(&self.project.join(&entry.relative_path), &join_destination(&self.history, &entry.relative_path))),
        };
        if !has_changes {
            if let Some(parent) = parent.filter(|_| !title.is_empty() && title != "Autosave")
                && let Some(commit) = read_commit(git, parent)
                && commit.message.trim() != title
                && let Ok(amended) = write_commit(git, &commit, commit.parents.first().map(String::as_str), title)
            {
                return Ok(Built::Renamed(amended));
            }
            return Ok(Built::Unchanged);
        }
        let message = if title.is_empty() { "Autosave" } else { title };
        let parents: Vec<String> = parent.map(str::to_string).into_iter().collect();
        let commit = Repo::write_commit(git, message, AUTHOR_NAME, AUTHOR_EMAIL, &parents).map_err(|error| error.to_string())?;
        Ok(Built::Commit(commit, message.to_string()))
    }

    pub(super) fn commit_in_background(&self, title: &str, data: &[HistoryFileData], manual: bool) -> Result<bool, String> {
        self.mirror(data)?;
        let _lock = HistoryLock::acquire(&self.history)?;
        let git = self.mirror_git();
        let head = head_of(&git);
        match self.build(&git, title, data, manual, head.as_deref())? {
            Built::Commit(commit, message) => {
                Repo::move_head(&git, &commit, &message, false, head.as_deref()).map_err(|error| error.to_string())?;
                Ok(true)
            }
            Built::Renamed(amended) => {
                if let Some(head) = &head {
                    let _ = git.run(&["update-ref", "HEAD", &amended, head]);
                }
                Ok(false)
            }
            Built::Unchanged => Ok(false),
        }
    }

    #[cfg(test)]
    pub(super) fn reached(&self, point: KillPoint) -> Result<(), String> {
        match KILL_AT.lock().unwrap().iter().any(|(project, at)| *project == self.project && *at == point) {
            true => Err(format!("killed at {point:?}")),
            false => Ok(()),
        }
    }

    #[cfg(not(test))]
    pub(super) fn reached(&self, _point: KillPoint) -> Result<(), String> {
        Ok(())
    }

    fn commit_under_draft(&self, title: &str, tags: &[&str], data: &[HistoryFileData], draft: &[HistoryFileData]) -> Result<(), String> {
        self.mirror(data)?;
        let _lock = HistoryLock::acquire(&self.history)?;
        let git = self.mirror_git();
        let head = head_of(&git);
        let (save, message) = match self.build(&git, title, data, true, head.as_deref())? {
            Built::Commit(commit, message) => (commit, message),
            Built::Renamed(commit) => (commit, title.to_string()),
            Built::Unchanged => (head.clone().ok_or("the save has nothing to commit")?, String::new()),
        };
        self.reached(KillPoint::SaveBuilt)?;
        self.mirror(draft)?;
        let (tip, message) = match self.build(&git, "Autosave", draft, false, Some(&save))? {
            Built::Commit(commit, message) => (commit, message),
            _ => (save.clone(), message),
        };
        self.reached(KillPoint::DraftBuilt)?;
        if head.as_ref() != Some(&tip) {
            Repo::move_head(&git, &tip, &message, false, head.as_deref()).map_err(|error| error.to_string())?;
        }
        self.reached(KillPoint::HeadMoved)?;
        for tag in tags {
            self.tag_save_at(tag, &save);
        }
        self.reached(KillPoint::Tagged)
    }
}

impl HistoryManager {
    pub fn new(history: LocalHistory) -> HistoryManager {
        HistoryManager { history, savers: BTreeMap::new(), pending: None, in_progress: Arc::new(AtomicBool::new(false)) }
    }

    pub fn history(&self) -> &LocalHistory {
        &self.history
    }

    fn config(&self) -> &HistoryConfig {
        &self.history.config
    }

    pub fn register_saver(&mut self, id: u64, saver: Saver, lifetime: Weak<()>) {
        let tracked = lifetime.upgrade().is_some();
        self.savers.entry(id).or_insert(SaverEntry { saver, lifetime, tracked });
    }

    pub fn clear_all_savers(&mut self) {
        self.wait_for_pending_save();
        self.savers.clear();
    }

    pub fn saver_count(&self) -> usize {
        self.savers.len()
    }

    fn prune_expired_savers(&mut self) {
        self.savers.retain(|_, entry| !(entry.tracked && entry.lifetime.strong_count() == 0));
    }

    fn collect(&self) -> Vec<HistoryFileData> {
        let mut data = Vec::new();
        for entry in self.savers.values() {
            (entry.saver)(&self.history.project, &mut data);
        }
        data
    }

    fn collect_valid(&mut self) -> Vec<HistoryFileData> {
        self.prune_expired_savers();
        let mut data = self.collect();
        data.retain(|entry| !invalid_path(&entry.relative_path));
        data
    }

    pub(super) fn commit_save_under_draft(&mut self, title: &str, tags: &[&str], draft: &[HistoryFileData]) -> bool {
        if !is_project_directory(&self.history.project) || self.savers.is_empty() {
            return false;
        }
        self.history.init();
        let data = self.collect_valid();
        if data.is_empty() {
            return false;
        }
        match self.history.commit_under_draft(title, tags, &data, draft) {
            Ok(()) => true,
            Err(error) => {
                eprintln!("kelvin: local history: {error}");
                false
            }
        }
    }

    pub fn wait_for_pending_save(&mut self) -> bool {
        match self.pending.take().map(JoinHandle::join) {
            None | Some(Ok(Ok(_))) => true,
            Some(Ok(Err(error))) => {
                eprintln!("kelvin: local history: {error}");
                false
            }
            Some(Err(_)) => false,
        }
    }

    pub fn run_registered_savers_and_commit(&mut self, title: &str, tag_file_type: &str) -> bool {
        if !self.config().enabled {
            return true;
        }
        if !is_project_directory(&self.history.project) {
            return false;
        }
        self.history.init();
        if self.savers.is_empty() {
            return false;
        }
        if !tag_file_type.is_empty() {
            self.wait_for_pending_save();
        } else if self.in_progress.load(Ordering::Acquire) {
            return false;
        }
        let data = self.collect_valid();
        if data.is_empty() {
            return false;
        }
        self.in_progress.store(true, Ordering::Release);
        let (history, flag, title, tag) = (self.history.clone(), self.in_progress.clone(), title.to_string(), tag_file_type.to_string());
        let spawned = std::thread::Builder::new().spawn(move || {
            let result = history.commit_in_background(&title, &data, !tag.is_empty());
            if !tag.is_empty() && result.is_ok() {
                history.tag_save(&tag);
            }
            flag.store(false, Ordering::Release);
            result
        });
        match spawned {
            Ok(handle) => self.pending = Some(handle),
            Err(_) => {
                self.in_progress.store(false, Ordering::Release);
                return false;
            }
        }
        tag_file_type.is_empty() || self.wait_for_pending_save()
    }

    pub fn run_registered_savers_as_autosave_files(&mut self) -> bool {
        if !self.config().backup_enabled {
            return true;
        }
        if self.savers.is_empty() {
            return false;
        }
        let location = self.config().location;
        let root = autosave_root(self.config(), &self.history.project);
        if std::fs::create_dir_all(&root).is_err() {
            return false;
        }
        self.prune_expired_savers();
        let mut pending = BTreeMap::new();
        for entry in self.collect() {
            if invalid_path(&entry.relative_path) {
                return false;
            }
            let destination = resolve_autosave_destination(&root, &entry.relative_path, location);
            let Some(bytes) = payload(&entry) else { return false };
            pending.insert(destination, bytes);
        }
        if pending.is_empty() {
            return false;
        }
        let boards: Vec<_> = pending.keys().filter(|path| path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("kicad_pcb"))).cloned().collect();
        for board in boards {
            let Some(file) = crate::core::distances::sidecar(&board) else { return false };
            if let Some(locks) = pending.remove(&file) {
                if crate::core::distances::autosave(&board, &pending.remove(&board).unwrap(), &file, &locks).is_err() {
                    return false;
                }
            } else if file.exists() {
                return false;
            }
        }
        pending.into_iter().all(|(destination, bytes)| {
            destination.parent().is_some_and(|parent| std::fs::create_dir_all(parent).is_ok())
                && crate::atomic_file::write(&destination, &bytes).is_ok()
        })
    }

    pub(super) fn autosave_pairs(&self) -> Vec<(PathBuf, PathBuf)> {
        let config = self.config();
        collect_autosave_file_pairs(&autosave_root(config, &self.history.project), &self.history.project, config.location)
    }

    pub fn find_stale_autosave_files(&self, extensions: &[&str]) -> Vec<(PathBuf, PathBuf)> {
        if extensions.is_empty() {
            return Vec::new();
        }
        self.autosave_pairs()
            .into_iter()
            .filter(|(autosave, source)| {
                let extension = source.extension().map(|ext| ext.to_string_lossy().into_owned()).unwrap_or_default();
                if !extensions.iter().any(|wanted| wanted.eq_ignore_ascii_case(&extension)) {
                    return false;
                }
                if newer(autosave, source) && !files_content_equal(autosave, source) {
                    return true;
                }
                if extension.eq_ignore_ascii_case("kicad_pcb")
                    && let (Some(copy), Some(file)) = (crate::core::distances::sidecar(autosave), crate::core::distances::sidecar(source)) {
                    return newer(&copy, &file) && !files_content_equal(&copy, &file) && files_content_equal(autosave, source);
                }
                false
            })
            .collect()
    }

    pub fn remove_autosave_files(&self) {
        for (autosave, _) in self.autosave_pairs() {
            let _ = std::fs::remove_file(autosave);
        }
    }

    pub fn remove_autosave_files_of(&self, sources: &[PathBuf]) {
        if sources.is_empty() {
            return;
        }
        for (autosave, source) in self.autosave_pairs() {
            if sources.iter().any(|target| target == &source) {
                let _ = std::fs::remove_file(autosave);
            }
        }
    }
}

impl Drop for HistoryManager {
    fn drop(&mut self) {
        self.wait_for_pending_save();
    }
}
