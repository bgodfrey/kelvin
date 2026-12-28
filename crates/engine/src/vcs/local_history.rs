// Port of KiCad 10.0.8 common/local_history.cpp and common/history_lock.cpp: the snapshots of a project in the Git
// repository `<project>/.history`. The Git directory is `.history/.git` and the working directory is the project.
// The saver registry and the autosave files are in `history_savers`, the size limit in `history_limit`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::history::format_commit_date;
use super::history_config::{HistoryConfig, local_history_dir};
use super::{Git, Repo, VcsError};

pub(super) const AUTHOR_NAME: &str = "KiCad";
pub(super) const AUTHOR_EMAIL: &str = "noreply@kicad.org";
const STALE_LOCK_SECONDS: u64 = 300;
const LOCK_ATTEMPTS: usize = 4;
const LOCKED: &str = "History repository is locked";
const BACKUPS_SUFFIX: &str = "-backups";

const GITIGNORE: &str = "# KiCad local history exclusions. Edit to add your own rules.\nfp-info-cache\n*-backups/\n";
const README: &str = "KiCad Local History Directory\n=============================\n\nThis directory contains automatic snapshots of your project files.\nKiCad periodically saves copies of your work here, allowing you to\nrecover from accidental changes or data loss.\n\nYou can browse and restore previous versions through KiCad's\nFile > Local History menu.\n\nTo disable this feature:\n  Preferences > Common > Project Backup > Enable automatic backups\n\nThis directory can be safely deleted if you no longer need the\nhistory, but doing so will permanently remove all saved snapshots.\n";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapshotResult {
    Error,
    NoChanges,
    Committed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub hash: String,
    pub date: i64,
    pub summary: String,
    pub message: String,
    pub files_changed: i32,
    pub changed_files: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct LocalHistory {
    pub(super) project: PathBuf,
    pub(super) history: PathBuf,
    pub(super) git: Git,
    pub(super) config: HistoryConfig,
}

struct DetachedBackup {
    commit: String,
    message: String,
    head: Option<String>,
    index: PathBuf,
}

pub(super) struct HistoryLock {
    _handle: std::fs::File,
    #[cfg(not(windows))]
    path: PathBuf,
}

impl HistoryLock {
    pub(super) fn acquire(history: &Path) -> Result<HistoryLock, String> {
        let path = history.join(".repo.lock");
        for _ in 0..LOCK_ATTEMPTS {
            let age = std::fs::metadata(&path).and_then(|meta| meta.modified()).ok().and_then(|time| time.elapsed().ok());
            if age.is_some_and(|age| age > Duration::from_secs(STALE_LOCK_SECONDS)) && !break_stale_lock(&path) {
                continue;
            }
            let Some(lock) = HistoryLock::hold(path.clone())? else { continue };
            #[cfg(windows)]
            if swap_lock_path(history).try_exists().unwrap_or(true) {
                return Err(LOCKED.to_string());
            }
            return Ok(lock);
        }
        Err(LOCKED.to_string())
    }

    #[cfg(windows)]
    pub(super) fn for_recovery(history: &Path) -> Result<HistoryLock, String> {
        Self::hold(swap_lock_path(history))?.ok_or_else(|| LOCKED.to_string())
    }

    // Forced by Windows: a directory with an open file inside cannot be renamed, so the lock of a swap stands beside it.
    #[cfg(windows)]
    pub(super) fn into_swap_guard(self, history: &Path) -> Result<HistoryLock, String> {
        let guard = HistoryLock::for_recovery(history)?;
        drop(self);
        Ok(guard)
    }

    #[cfg(not(windows))]
    pub(super) fn into_swap_guard(self, _history: &Path) -> Result<HistoryLock, String> {
        Ok(self)
    }

    fn hold(path: PathBuf) -> Result<Option<HistoryLock>, String> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::{DELETE, FILE_FLAG_DELETE_ON_CLOSE, FILE_GENERIC_WRITE, FILE_SHARE_READ};
            options.access_mode(FILE_GENERIC_WRITE | DELETE).share_mode(FILE_SHARE_READ).custom_flags(FILE_FLAG_DELETE_ON_CLOSE);
        }
        let handle = options.open(&path).map_err(|_| LOCKED.to_string())?;
        #[cfg(not(windows))]
        match handle.try_lock() {
            Err(std::fs::TryLockError::WouldBlock) => return Err(LOCKED.to_string()),
            // Forced by file systems without flock: a failed claim leaves the lock to the age rule alone.
            Err(std::fs::TryLockError::Error(_)) => {}
            Ok(()) => {
                if !is_the_file_at(&handle, &path) {
                    return Ok(None);
                }
            }
        }
        Ok(Some(HistoryLock {
            _handle: handle,
            #[cfg(not(windows))]
            path,
        }))
    }
}

#[cfg(not(windows))]
fn is_the_file_at(open: &std::fs::File, path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let (Ok(open), Ok(at_path)) = (open.metadata(), std::fs::metadata(path)) else { return false };
    (open.dev(), open.ino()) == (at_path.dev(), at_path.ino())
}

fn break_stale_lock(path: &Path) -> bool {
    #[cfg(not(windows))]
    {
        let Ok(probe) = std::fs::File::open(path) else { return true };
        match probe.try_lock() {
            Err(std::fs::TryLockError::WouldBlock) => return true,
            Ok(()) if !is_the_file_at(&probe, path) => return false,
            _ => {}
        }
        let _ = std::fs::remove_file(path);
    }
    #[cfg(windows)]
    let _ = std::fs::remove_file(path);
    true
}

#[cfg(not(windows))]
impl Drop for HistoryLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

pub(super) fn swap_lock_path(history: &Path) -> PathBuf {
    let mut path = history.as_os_str().to_owned();
    path.push("_swap.lock");
    PathBuf::from(path)
}

pub fn is_project_file(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == "kicad_pro") && !path.file_name().is_some_and(|name| name.to_string_lossy().starts_with("._"))
}

pub(super) fn is_project_directory(path: &Path) -> bool {
    std::fs::read_dir(path).is_ok_and(|entries| entries.flatten().any(|entry| entry.path().is_file() && is_project_file(&entry.path())))
}

fn is_restore_protected_entry(name: &str) -> bool {
    name == ".history" || name == ".git" || name == "_restore_backup" || name.starts_with("_restore_backup_") || name == "_restore_temp" || name.starts_with("_restore_temp_") || name == "_restore_discard" || name.ends_with(BACKUPS_SUFFIX)
}

fn is_kicad_project_file(name: &str) -> bool {
    if name.starts_with("._") {
        return false;
    }
    if name == "sym-lib-table" || name == "fp-lib-table" {
        return true;
    }
    name.rfind('.').filter(|dot| *dot > 0).is_some_and(|dot| name[dot + 1..].starts_with("kicad_"))
}

pub fn project_file_names(project: &Path) -> Vec<String> {
    collect_project_files(project).iter().filter_map(|file| Some(file.strip_prefix(project).ok()?.to_string_lossy().replace('\\', "/"))).collect()
}

pub(super) fn collect_project_files(project: &Path) -> Vec<PathBuf> {
    fn collect(path: &Path, top_level: bool, files: &mut Vec<PathBuf>) {
        if !top_level && is_project_directory(path) {
            return;
        }
        let Ok(entries) = std::fs::read_dir(path) else { return };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            if top_level && is_restore_protected_entry(&name) {
                continue;
            }
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() && check_restore_path(path, &entry.path()).is_err() { continue; }
            if kind.is_dir() {
                collect(&entry.path(), false, files);
            } else if kind.is_file() && name != "fp-info-cache" && is_kicad_project_file(&name) {
                files.push(entry.path());
            }
        }
    }
    let mut files = Vec::new();
    collect(project, true, &mut files);
    files
}

fn unix_now() -> Duration {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default()
}

impl LocalHistory {
    pub fn new(project: &Path) -> LocalHistory {
        LocalHistory::with_config(project, HistoryConfig::default())
    }

    pub fn with_config(project: &Path, config: HistoryConfig) -> LocalHistory {
        let history = local_history_dir(&config, project);
        LocalHistory { project: project.to_path_buf(), git: Git::with_git_dir(&history.join(".git"), project), history, config }
    }

    pub fn at(project: &Path, history: &Path) -> LocalHistory {
        LocalHistory { project: project.to_path_buf(), history: history.to_path_buf(), git: Git::with_git_dir(&history.join(".git"), project), config: HistoryConfig::default() }
    }

    pub fn history_exists(&self) -> bool {
        self.history.is_dir()
    }

    pub fn init(&self) -> bool {
        if !is_project_directory(&self.project) {
            return false;
        }
        if !self.config.enabled {
            return true;
        }
        #[cfg(windows)]
        if !self.history.is_dir() && swap_lock_path(&self.history).try_exists().unwrap_or(true) {
            return false;
        }
        if !self.history.is_dir() && std::fs::create_dir_all(&self.history).is_err() {
            return false;
        }
        if !super::is_repository(&self.history) {
            let git = Git::new(&self.history);
            if git.run(&["init", "--quiet"]).is_err() || git.run(&["config", "core.autocrlf", "false"]).is_err() {
                return false;
            }
            for (name, text) in [(".gitignore", GITIGNORE), ("README.txt", README)] {
                let file = self.history.join(name);
                if !file.exists() {
                    let _ = std::fs::write(file, text);
                }
            }
        }
        true
    }

    fn relative(&self, file: &Path) -> String {
        match file.strip_prefix(&self.project) {
            Ok(relative) => relative.to_string_lossy().replace('\\', "/"),
            Err(_) => file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default(),
        }
    }

    fn head_tree(&self) -> Result<String, VcsError> {
        if self.git.head_is_unborn() {
            return self.git.run_with(&["hash-object", "-t", "tree", "--stdin"], &[], b"", None).map(|oid| oid.trim().to_string());
        }
        self.git.run(&["rev-parse", "HEAD^{tree}"]).map(|oid| oid.trim().to_string())
    }

    pub(super) fn commit_snapshot_locked(&self, files: &[PathBuf], title: &str) -> SnapshotResult {
        self.commit_holding_locked(files, &[], title)
    }

    fn stage_blob(&self, path: &str, blob: &str) -> Result<(), VcsError> {
        self.git.run(&["update-index", "--add", "--cacheinfo", &format!("100644,{blob},{path}")]).map(drop)
    }

    fn batch_status<'a>(&self, paths: &'a [String]) -> Option<BTreeSet<&'a str>> {
        if paths.len() < 2 {
            return None;
        }
        let mut names = BTreeMap::new();
        let mut args = vec!["status", "--porcelain", "--ignored", "-z", "--"];
        for path in paths {
            if path.split('/').any(|part| matches!(part, "" | "." | "..")) || path.contains('\u{fffd}') {
                return None;
            }
            if names.insert(path.to_lowercase(), path.as_str()).is_some_and(|previous| previous != path.as_str()) {
                return None;
            }
            args.push(path);
        }
        let output = self.git.output(&args).ok().filter(|output| output.status.success())?;
        let status = std::str::from_utf8(&output.stdout).ok()?;
        let mut changed = BTreeSet::new();
        if !status.is_empty() {
            for row in status.strip_suffix('\0')?.split('\0') {
                match row.get(..3)? {
                    "?? " | "!! " | " M " | " D " | " T " | "M  " | "A  " | "D  " | "T  " | "MM " | "AM " => {}
                    _ => return None,
                }
                let path = &row[3..];
                let &name = names.get(&path.to_lowercase())?;
                if name != path {
                    return None;
                }
                changed.insert(name);
            }
        }
        Some(changed)
    }

    fn stage_changes(&self, files: &[PathBuf], held: &[(String, String)], title: &str, over: Option<&str>) -> Result<Option<String>, ()> {
        let paths: Vec<_> = files.iter().map(|file| self.relative(file)).collect();
        let changed = self.batch_status(&paths);
        let mut wanted = Vec::new();
        for relative in &paths {
            let include = match &changed {
                Some(names) => names.contains(relative.as_str()),
                None => self.git.try_run(&["status", "--porcelain", "--ignored", "-z", "--", relative]).is_none_or(|status| !status.is_empty()),
            };
            if include {
                wanted.push(relative);
            }
        }
        if wanted.is_empty() && held.is_empty() {
            return Ok(None);
        }
        let existing: Vec<&str> = wanted.into_iter().map(String::as_str).filter(|path| self.project.join(path).is_file()).collect();
        if !existing.is_empty() {
            let mut args = vec!["add", "--force", "--"];
            args.extend(&existing);
            self.git.run(&args).map_err(drop)?;
        }
        for (path, blob) in held {
            self.stage_blob(path, blob).map_err(drop)?;
        }
        let parent_tree = match over {
            Some(commit) => commit.to_string(),
            None => self.head_tree().map_err(drop)?,
        };
        let numstat = self.git.run(&["diff", "--cached", "--numstat", "-z", "--no-renames", &parent_tree]).map_err(drop)?;
        let changed: Vec<(usize, usize, &str)> = numstat
            .split('\0')
            .filter(|record| !record.is_empty())
            .filter_map(|record| {
                let mut fields = record.splitn(3, '\t');
                let (added, deleted, path) = (fields.next()?, fields.next()?, fields.next()?);
                Some((added.parse().unwrap_or(0), deleted.parse().unwrap_or(0), path))
            })
            .collect();
        if changed.is_empty() {
            return Ok(None);
        }
        let mut message = if title.is_empty() { String::new() } else { format!("{title}: ") };
        message.push_str(&format!("{} files changed", changed.len()));
        for (added, deleted, path) in &changed {
            let updated = added.min(deleted);
            message.push_str(&format!("\n{path} {}/{}/{updated}", added - updated, deleted - updated));
        }
        Ok(Some(message))
    }

    pub(super) fn commit_holding_locked(&self, files: &[PathBuf], held: &[(String, String)], title: &str) -> SnapshotResult {
        match self.stage_changes(files, held, title, None) {
            Err(()) => SnapshotResult::Error,
            Ok(None) => SnapshotResult::NoChanges,
            Ok(Some(message)) => match Repo::commit_index(&self.git, &message, AUTHOR_NAME, AUTHOR_EMAIL, false) {
                Ok(()) => SnapshotResult::Committed,
                Err(_) => SnapshotResult::Error,
            },
        }
    }

    fn detached_backup(&self, files: &[PathBuf]) -> Result<Option<DetachedBackup>, String> {
        let index = self.history.join(".git").join("index.pre-restore");
        let _ = std::fs::remove_file(&index);
        match std::fs::copy(self.history.join(".git").join("index"), &index) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err("Failed to create pre-restore backup".to_string()),
            _ => {}
        }
        let scratch = LocalHistory { git: self.git.with_index(&index), ..self.clone() };
        let outcome = scratch
            .stage_changes(files, &[], "Pre-restore backup", None)
            .and_then(|staged| {
                staged
                    .map(|message| {
                        let head = scratch.git.try_run(&["rev-parse", "--verify", "-q", "HEAD"]).map(|oid| oid.trim().to_string());
                        let parents: Vec<String> = head.iter().cloned().collect();
                        let commit = Repo::write_commit(&scratch.git, &message, AUTHOR_NAME, AUTHOR_EMAIL, &parents).map_err(drop)?;
                        Ok(DetachedBackup { commit, message, head, index: index.clone() })
                    })
                    .transpose()
            });
        if !matches!(outcome, Ok(Some(_))) {
            let _ = std::fs::remove_file(&index);
        }
        outcome.map_err(|()| "Failed to create pre-restore backup".to_string())
    }

    fn commit_over(&self, parent: &str, files: &[PathBuf], title: &str) -> Option<(String, String)> {
        let message = self.stage_changes(files, &[], title, Some(parent)).ok()??;
        let commit = Repo::write_commit(&self.git, &message, AUTHOR_NAME, AUTHOR_EMAIL, &[parent.to_string()]).ok()?;
        Some((commit, message))
    }

    fn attach_backup(&self, backup: &DetachedBackup, restored: &str) -> Result<(), String> {
        let scratch = LocalHistory { git: self.git.with_index(&backup.index), ..self.clone() };
        let (commit, message) = scratch.commit_over(&backup.commit, &collect_project_files(&self.project), restored).unwrap_or_else(|| (backup.commit.clone(), backup.message.clone()));
        let attached = Repo::move_head(&self.git, &commit, &message, false, backup.head.as_deref())
            .map_err(|error| error.to_string())
            .and_then(|()| std::fs::rename(&backup.index, self.history.join(".git").join("index")).map_err(|error| error.to_string()));
        if let Err(error) = attached {
            let _ = std::fs::remove_file(&backup.index);
            return Err(format!("The files were restored, but the history could not record the pre-restore backup: {error}"));
        }
        Ok(())
    }

    fn commit_snapshot_for_project(&self, files: &[PathBuf], title: &str) -> bool {
        let Ok(_lock) = HistoryLock::acquire(&self.history) else { return false };
        self.commit_snapshot_locked(files, title) == SnapshotResult::Committed
    }

    pub fn commit_snapshot(&self, files: &[PathBuf], title: &str) -> bool {
        if files.is_empty() || !self.config.enabled {
            return true;
        }
        if !self.init() {
            return false;
        }
        self.commit_snapshot_for_project(files, title)
    }

    pub fn commit_full_project_snapshot(&self, title: &str) -> bool {
        if !is_project_directory(&self.project) || !self.config.enabled {
            return false;
        }
        let files = collect_project_files(&self.project);
        if files.is_empty() || !self.init() {
            return false;
        }
        self.commit_snapshot_for_project(&files, title)
    }

    pub fn checkpoint_project(&self, title: &str) -> bool {
        if !is_project_directory(&self.project) || !self.config.enabled || !self.init() {
            return false;
        }
        let Ok(_lock) = HistoryLock::acquire(&self.history) else { return false };
        let files = collect_project_files(&self.project);
        if files.is_empty() { return false; }
        match self.stage_changes(&files, &[], title, None) {
            Ok(_) => Repo::commit_index(&self.git, title, AUTHOR_NAME, AUTHOR_EMAIL, false).is_ok(),
            Err(()) => false,
        }
    }

    pub fn head_hash(&self) -> String {
        self.git.try_run(&["rev-parse", "--verify", "-q", "HEAD"]).map(|oid| oid.trim().to_string()).unwrap_or_default()
    }

    pub(super) fn tag_save_at_head(&self, file_type: &str) -> bool {
        let Some(head) = self.git.try_run(&["rev-parse", "--verify", "-q", "HEAD"]).map(|oid| oid.trim().to_string()) else { return false };
        self.tag_save_at(file_type, &head)
    }

    pub(super) fn tag_save_at(&self, file_type: &str, commit: &str) -> bool {
        let mut number = 1;
        let tag = loop {
            let tag = format!("Save_{file_type}_{number}");
            if !self.git.succeeds(&["rev-parse", "--verify", "-q", &format!("refs/tags/{tag}")]) {
                break tag;
            }
            number += 1;
        };
        let last = format!("Last_Save_{file_type}");
        let _ = self.git.run(&["update-ref", &format!("refs/tags/{tag}"), commit]);
        let _ = self.git.run(&["update-ref", &format!("refs/tags/{last}"), commit]);
        true
    }

    pub fn tag_save(&self, file_type: &str) -> bool {
        if !self.config.enabled {
            return true;
        }
        if !is_project_directory(&self.project) {
            return false;
        }
        let Ok(_lock) = HistoryLock::acquire(&self.history) else { return false };
        self.tag_save_at_head(file_type)
    }

    pub fn head_newer_than_last_save(&self) -> bool {
        let Some(head_time) = self.git.try_run(&["log", "-1", "--format=%ct", "HEAD"]).and_then(|time| time.trim().parse::<i64>().ok()) else {
            return false;
        };
        let tags = self.git.try_run(&["tag", "--list", "Last_Save_*"]).unwrap_or_default();
        let save_time = tags
            .lines()
            .filter_map(|tag| self.git.try_run(&["log", "-1", "--format=%ct", &format!("refs/tags/{tag}")]))
            .filter_map(|time| time.trim().parse::<i64>().ok())
            .max()
            .unwrap_or(0);
        save_time == 0 || head_time > save_time
    }

    pub fn close_project(&self, size_limit: u64) {
        if !self.config.enabled {
            return;
        }
        if self.history_exists() && self.head_newer_than_last_save() {
            self.commit_full_project_snapshot("Close");
            self.tag_save("project");
        }
        self.enforce_size_limit(size_limit);
    }

    pub fn commit_duplicate_of_last_save(&self, file_type: &str, message: &str) -> bool {
        if !self.config.enabled {
            return true;
        }
        if !is_project_directory(&self.project) {
            return false;
        }
        let Ok(_lock) = HistoryLock::acquire(&self.history) else { return false };
        let last = format!("refs/tags/Last_Save_{file_type}");
        let Some(tree) = self.git.try_run(&["rev-parse", "--verify", "-q", &format!("{last}^{{tree}}")]).map(|oid| oid.trim().to_string()) else {
            return false;
        };
        let message = if message.is_empty() { format!("Discard unsaved {file_type}") } else { message.to_string() };
        let head = self.git.try_run(&["rev-parse", "--verify", "-q", "HEAD"]).map(|oid| oid.trim().to_string());
        let mut args = vec!["commit-tree", &tree];
        if let Some(head) = &head {
            args.extend(["-p", head]);
        }
        let env = [("GIT_AUTHOR_NAME", AUTHOR_NAME), ("GIT_AUTHOR_EMAIL", AUTHOR_EMAIL), ("GIT_COMMITTER_NAME", AUTHOR_NAME), ("GIT_COMMITTER_EMAIL", AUTHOR_EMAIL)];
        let Ok(commit) = self.git.run_with(&args, &env, message.as_bytes(), None) else { return false };
        let commit = commit.trim().to_string();
        self.git.run(&["update-ref", "HEAD", &commit]).is_ok() && self.git.run(&["update-ref", &last, &commit]).is_ok()
    }

    pub fn snapshots(&self) -> Vec<Snapshot> {
        if self.git.head_is_unborn() {
            return Vec::new();
        }
        let Some(log) = self.git.try_run(&["log", "--format=%H%x1f%ct%x1f%B%x1e", "HEAD", "--"]) else { return Vec::new() };
        log.split('\x1e')
            .map(|record| record.trim_start_matches('\n'))
            .filter(|record| !record.is_empty())
            .map(|record| {
                let mut fields = record.splitn(3, '\x1f');
                let hash = fields.next().unwrap_or_default().to_string();
                let date = fields.next().unwrap_or_default().parse().unwrap_or_default();
                let message = fields.next().unwrap_or_default().to_string();
                let (first_line, rest) = message.split_once('\n').unwrap_or((&message, ""));
                let remainder = first_line.split_once(':').map_or("", |(_, remainder)| remainder.trim());
                let files_changed = if remainder.ends_with("files changed") { remainder.split(' ').next().and_then(|count| count.parse().ok()).unwrap_or(0) } else { 0 };
                let summary = first_line.split(':').next().unwrap_or_default().to_string();
                let changed_files = rest.split('\n').filter(|line| !line.is_empty()).map(str::to_string).collect();
                Snapshot { hash, date, summary, message: message.clone(), files_changed, changed_files }
            })
            .collect()
    }

    fn locked_files(&self) -> Vec<PathBuf> {
        fn find(dir: &Path, found: &mut Vec<PathBuf>) {
            let Ok(entries) = std::fs::read_dir(dir) else { return };
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name == ".history" || name == ".git" {
                    continue;
                }
                let Ok(kind) = entry.file_type() else { continue };
                if kind.is_dir() && check_restore_path(dir, &entry.path()).is_ok() {
                    find(&entry.path(), found);
                } else if kind.is_file() && name.starts_with('~') && name.ends_with(".lck") && !crate::project::lockfile::is_held_by_this_user(&entry.path()) {
                    found.push(entry.path());
                }
            }
        }
        let mut found = Vec::new();
        find(&self.project, &mut found);
        found
    }

    fn extract_commit(&self, hash: &str, target: &Path) -> bool {
        let index = target.with_file_name("index");
        let env = [("GIT_INDEX_FILE", index.to_str().unwrap_or_default())];
        let prefix = format!("{}/", target.to_string_lossy().replace('\\', "/"));
        let read = self.git.run_with(&["read-tree", hash], &env, b"", None);
        let written = read.and_then(|_| self.git.run_with(&["checkout-index", "-a", "-f", &format!("--prefix={prefix}")], &env, b"", None));
        let _ = std::fs::remove_file(index);
        written.is_ok()
    }

    pub fn restore_commit(&self, hash: &str) -> Result<(), String> {
        self.restore_commit_leaving(hash, &[])
    }

    pub fn restore_commit_leaving(&self, hash: &str, left_alone: &[String]) -> Result<(), String> {
        let _lock = HistoryLock::acquire(&self.history)?;
        self.restore_locked(hash, left_alone, None)
    }

    pub(super) fn restore_locked(&self, hash: &str, left_alone: &[String], expected: Option<&BTreeMap<String, Option<String>>>) -> Result<(), String> {
        check_restore_path(&self.project, &self.project).map_err(|error| error.to_string())?;
        let locked = self.locked_files();
        if !locked.is_empty() {
            let list: String = locked.iter().map(|file| format!("\n  - {}", file.display())).collect();
            return Err(format!("Cannot restore - the following files are open by another user:{list}"));
        }
        if hash.starts_with('-') || !self.git.succeeds(&["cat-file", "-e", &format!("{hash}^{{commit}}")]) {
            return Err(format!("Commit not found {hash}"));
        }
        let backup_files = collect_project_files(&self.project);
        let backup = if backup_files.is_empty() { None } else { self.detached_backup(&backup_files)? };
        let temp = reserve_directory(&self.project, "temp")?;
        let result = self.overlay_snapshot(hash, left_alone, expected, &temp.join("files"));
        if check_restore_path(&self.project, &temp).is_ok() {
            let _ = crate::fs_retry::remove_dir_all(&temp);
        }
        if let Err(error) = result {
            if let Some(backup) = &backup {
                let _ = std::fs::remove_file(&backup.index);
            }
            return Err(error);
        }
        if let Some(backup) = &backup {
            self.attach_backup(backup, &format!("Restored from {hash}"))?;
        }
        self.reached(super::history_savers::KillPoint::RestoreAttached)?;
        let result_files = collect_project_files(&self.project);
        self.commit_snapshot_locked(&result_files, &format!("Restored from {hash}"));
        self.tag_save_at_head("project");
        Ok(())
    }

    fn overlay_snapshot(&self, hash: &str, left_alone: &[String], expected: Option<&BTreeMap<String, Option<String>>>, temp: &Path) -> Result<(), String> {
        std::fs::create_dir(temp).map_err(|error| error.to_string())?;
        if !self.extract_commit(hash, temp) {
            return Err("Extraction failed".to_string());
        }
        let mut files = BTreeSet::new();
        relative_files(temp, temp, &mut files).map_err(|error| error.to_string())?;
        let backup = reserve_directory(&self.project, "backup")?;
        if expected.is_some_and(|disk| !self.disk_matches(disk)) {
            return Err(format!("Files changed. Reopen the project to refresh the offer. Draft snapshot: {hash}"));
        }
        let mut replaced = Vec::new();
        for relative in files {
            if left_alone.contains(&relative) {
                continue;
            }
            let to = self.project.join(&relative);
            let saved = backup.join(&relative);
            let install = || -> std::io::Result<()> {
                let source = temp.join(relative);
                check_restore_path(&self.project, &source)?;
                check_restore_path(&self.project, &to)?;
                check_restore_path(&self.project, &saved)?;
                let present = to.try_exists()?;
                if present {
                    if !to.is_file() {
                        return Err(std::io::Error::other(format!("Not a file: {}", to.display())));
                    }
                    std::fs::create_dir_all(saved.parent().unwrap())?;
                    crate::atomic_file::copy(&to, &saved)?;
                }
                std::fs::create_dir_all(to.parent().unwrap())?;
                replaced.push((to.clone(), present.then_some(saved)));
                crate::atomic_file::copy(&source, &to)
            };
            if let Err(error) = install() {
                return rollback(&replaced, &backup, error);
            }
        }
        Ok(())
    }
}

fn check_restore_path(root: &Path, path: &Path) -> std::io::Result<()> {
    let relative = path.strip_prefix(root).map_err(std::io::Error::other)?;
    if relative.components().any(|part| !matches!(part, std::path::Component::Normal(_))) {
        return Err(std::io::Error::other("Invalid restore path"));
    }
    for entry in path.ancestors() {
        match entry.symlink_metadata() {
            Ok(metadata) => {
                #[cfg(windows)]
                let linked = std::os::windows::fs::MetadataExt::file_attributes(&metadata) & 0x400 != 0;
                #[cfg(not(windows))]
                let linked = metadata.is_symlink();
                if linked {
                    return Err(std::io::Error::other(format!("Restore path is a link: {}", entry.display())));
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        if entry == root {
            break;
        }
    }
    Ok(())
}

fn reserve_directory(project: &Path, kind: &str) -> Result<PathBuf, String> {
    let now = unix_now();
    let stamp = format!("{}-{:03}", format_commit_date(now.as_secs() as i64).replace(' ', "T").replace(':', "-"), now.subsec_millis());
    for attempt in 0..128 {
        let mut name = format!("_restore_{kind}_{stamp}");
        if attempt != 0 {
            name.push_str(&format!("_{attempt}"));
        }
        let path = project.join(name);
        match std::fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(format!("{}: {error}", path.display())),
        }
    }
    Err(format!("Cannot reserve a restore {kind} directory"))
}

pub(super) fn rollback(replaced: &[(PathBuf, Option<PathBuf>)], backup: &Path, cause: std::io::Error) -> Result<(), String> {
    let mut failure = None;
    for (to, saved) in replaced.iter().rev() {
        let project = backup.parent().expect("restore backups belong to a project");
        let result = check_restore_path(project, to).and_then(|_| match saved {
            Some(path) => check_restore_path(project, path).and_then(|_| crate::atomic_file::copy(path, to)),
            None => std::fs::remove_file(to).or_else(|error| if error.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(error) }),
        });
        if let Err(error) = result {
            failure = Some(error);
        }
    }
    let outcome = failure.map_or_else(|| "rolled back".to_owned(), |error| format!("rollback failed ({error})"));
    Err(format!("Overlay failed ({cause}), {outcome}. The replaced files are kept in {}", backup.display()))
}

fn relative_files(root: &Path, dir: &Path, found: &mut BTreeSet<String>) -> std::io::Result<()> {
    check_restore_path(root.parent().unwrap(), dir)?;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        check_restore_path(root, &entry.path())?;
        let name = entry.file_name().into_string().map_err(|_| std::io::Error::other("Invalid restore name"))?;
        if name.contains(['\\', ':']) || dir == root && is_restore_protected_entry(&name.to_ascii_lowercase()) {
            return Err(std::io::Error::other(format!("Invalid restore name: {name}")));
        }
        let kind = entry.file_type()?;
        if kind.is_dir() {
            relative_files(root, &entry.path(), found)?;
        } else if kind.is_file() {
            found.insert(entry.path().strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(())
}
