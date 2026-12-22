// Port of the index, commit, and revert functions of KiCad 10.0.8 common/git/libgit_backend.cpp, with the file
// selection of kicad/project_tree_pane.cpp.

use std::collections::BTreeMap;
use std::fmt;

use super::status::{FileStatus, GitStatus};
use super::{Git, Repo, VcsError, flags, is_within_project_path};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UserConfig {
    pub name: Option<String>,
    pub email: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IndexChange {
    pub done: Vec<String>,
    pub skipped: Vec<String>,
    pub failed: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitError(pub String);

impl fmt::Display for CommitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CommitError {}

pub(crate) fn failure(what: &str, error: VcsError) -> CommitError {
    let detail = match &error {
        VcsError::Git { message, .. } => message.clone(),
        other => other.to_string(),
    };
    CommitError(format!("{what}: {detail}"))
}

impl Repo {
    pub fn user_config(&self) -> UserConfig {
        let value = |key: &str| self.git().try_run(&["config", "--get", key]).map(|text| text.trim_end().to_string());
        UserConfig { name: value("user.name"), email: value("user.email") }
    }

    fn is_in_index(&self, path: &str) -> bool {
        self.git().try_run(&["ls-files", "-z", "--cached", "--", path]).is_some_and(|list| list.split('\0').any(|entry| entry == path))
    }

    fn add_by_path(&self, path: &str) -> Result<(), VcsError> {
        let full = self.workdir().join(path);
        if !full.symlink_metadata().is_ok_and(|meta| !meta.is_dir()) {
            return Err(VcsError::Io { path: full, error: std::io::Error::from(std::io::ErrorKind::NotFound) });
        }
        self.git().run(&["add", "--force", "--", path]).map(drop)
    }

    fn remove_by_path(&self, path: &str) -> Result<(), VcsError> {
        self.git().run(&["update-index", "--force-remove", "--", path]).map(drop)
    }

    pub fn add_to_index(&self, paths: &[String]) -> IndexChange {
        let mut change = IndexChange::default();
        for path in paths {
            if self.is_in_index(path) {
                change.skipped.push(path.clone());
            } else if self.add_by_path(path).is_ok() {
                change.done.push(path.clone());
            } else {
                change.failed.push(path.clone());
            }
        }
        change
    }

    pub fn remove_from_index(&self, paths: &[String]) -> IndexChange {
        let mut change = IndexChange::default();
        for path in paths {
            if !self.is_in_index(path) {
                change.skipped.push(path.clone());
            } else if self.remove_by_path(path).is_ok() {
                change.done.push(path.clone());
            } else {
                change.failed.push(path.clone());
            }
        }
        change
    }

    pub(crate) fn write_commit(git: &Git, message: &str, name: &str, email: &str, parents: &[String]) -> Result<String, CommitError> {
        if name.is_empty() || email.is_empty() {
            return Err(CommitError("Failed to create author signature: the name and the email must not be empty".to_string()));
        }
        let tree = git.run(&["write-tree"]).map_err(|error| failure("Failed to write tree", error))?;
        let mut args = vec!["commit-tree", tree.trim()];
        for parent in parents {
            args.extend(["-p", parent]);
        }
        let env = [("GIT_AUTHOR_NAME", name), ("GIT_AUTHOR_EMAIL", email), ("GIT_COMMITTER_NAME", name), ("GIT_COMMITTER_EMAIL", email)];
        let commit = git.run_with(&args, &env, message.as_bytes(), None).map_err(|error| failure("Failed to create commit", error))?;
        Ok(commit.trim().to_string())
    }

    pub(crate) fn move_head(git: &Git, commit: &str, message: &str, amend: bool, old: Option<&str>) -> Result<(), CommitError> {
        let first_line = message.lines().next().unwrap_or_default();
        let reflog = format!("{}: {first_line}", if amend { "commit (amend)" } else { "commit" });
        let mut update = vec!["update-ref", "-m", &reflog, "HEAD", commit];
        if let Some(old) = old {
            update.push(old);
        }
        git.run(&update).map_err(|error| failure("Failed to create commit", error)).map(drop)
    }

    pub(crate) fn commit_index(git: &Git, message: &str, name: &str, email: &str, amend: bool) -> Result<(), CommitError> {
        let old = git.try_run(&["rev-parse", "--verify", "-q", "HEAD"]).map(|oid| oid.trim().to_string());
        let parents: Vec<String> = match (&old, amend) {
            (Some(_), true) => git.try_run(&["rev-parse", "HEAD^@"]).unwrap_or_default().lines().map(str::to_string).collect(),
            (Some(old), false) => vec![old.clone()],
            (None, _) => Vec::new(),
        };
        let commit = Self::write_commit(git, message, name, email, &parents)?;
        Self::move_head(git, &commit, message, amend, old.as_deref())
    }

    pub fn commit(&self, files: &[String], message: &str, author_name: &str, author_email: &str) -> Result<(), CommitError> {
        for file in files {
            self.add_by_path(file).map_err(|error| failure("Failed to add file to index", error))?;
        }
        let git = self.git();
        let staged = match git.try_run(&["rev-parse", "--verify", "-q", "HEAD^{tree}"]) {
            Some(head) => git.run(&["write-tree"]).map_err(|error| failure("Failed to write tree", error))? != head,
            None => !git.run(&["ls-files", "--cached"]).map_err(|error| failure("Failed to read index", error))?.is_empty(),
        };
        if !staged {
            return Err(CommitError("Nothing to commit: no staged change.".to_string()));
        }
        Repo::commit_index(self.git(), message, author_name, author_email, false)
    }

    pub fn amend(&self, files: &[String], message: &str, author_name: &str, author_email: &str) -> Result<(), CommitError> {
        if self.git().head_is_unborn() {
            return Err(CommitError("Cannot amend: the branch has no commits yet.".to_string()));
        }
        let reset = |args: &[&str]| self.git().run(args).map(drop).map_err(|error| failure("Failed to reset index", error));
        if files.is_empty() {
            reset(&["read-tree", "HEAD"])?;
        } else {
            match self.git().try_run(&["rev-parse", "--verify", "-q", "HEAD^"]) {
                Some(parent) => reset(&["read-tree", parent.trim()])?,
                None => reset(&["read-tree", "--empty"])?,
            }
            for file in files {
                let result = if self.workdir().join(file).is_file() { self.add_by_path(file) } else { self.remove_by_path(file) };
                result.map_err(|error| failure("Failed to add file to index", error))?;
            }
        }
        Repo::commit_index(self.git(), message, author_name, author_email, true)
    }

    pub fn revert(&self, paths: &[String]) -> Result<(), VcsError> {
        if self.git().head_is_unborn() {
            return Ok(());
        }
        let mut args = vec!["checkout", "HEAD", "--"];
        if paths.is_empty() {
            args.push(if self.prefix().is_empty() { "." } else { self.prefix() });
        } else {
            args.extend(paths.iter().map(String::as_str));
        }
        self.git().run(&args).map(drop)
    }

    pub fn commit_candidates(&self, project_name: &str, amend: bool) -> Result<Vec<(String, u32)>, VcsError> {
        let workdir = format!("{}/", self.workdir().to_string_lossy().replace('\\', "/").trim_end_matches('/'));
        let project_path = format!("{workdir}{}", self.prefix());
        let mut listed: BTreeMap<String, u32> = BTreeMap::new();
        for (path, file) in self.file_status("")? {
            if offered(&workdir, &path, &file, &project_path, project_name) {
                listed.insert(path, file.flags);
            }
        }
        if amend && !self.git().head_is_unborn() {
            let args = ["diff-tree", "-r", "-z", "--no-renames", "--root", "--no-commit-id", "--name-status", "HEAD"];
            let output = self.git().run(&args)?;
            let fields: Vec<&str> = output.split('\0').filter(|field| !field.is_empty()).collect();
            for pair in fields.chunks_exact(2) {
                if !is_within_project_path(&format!("{workdir}{}", pair[1]), &project_path) {
                    continue;
                }
                let bit = match pair[0] {
                    "A" => flags::INDEX_NEW,
                    "D" => flags::INDEX_DELETED,
                    _ => flags::INDEX_MODIFIED,
                };
                *listed.entry(pair[1].to_string()).or_default() |= bit;
            }
        }
        Ok(listed.into_iter().collect())
    }
}

fn stem_and_extension(path: &str) -> (&str, &str) {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rfind('.').filter(|dot| *dot > 0) {
        Some(dot) => (&name[..dot], &name[dot + 1..]),
        None => (name, ""),
    }
}

fn offered(workdir: &str, path: &str, file: &FileStatus, project_path: &str, project_name: &str) -> bool {
    if matches!(file.status, GitStatus::Current | GitStatus::Conflicted | GitStatus::Ignored) {
        return false;
    }
    if !is_within_project_path(&format!("{workdir}{path}"), project_path) {
        return false;
    }
    let (stem, extension) = stem_and_extension(path);
    if extension.eq_ignore_ascii_case("lck") || stem.starts_with('~') || stem.ends_with("-bak") {
        return false;
    }
    let directory = path.rsplit_once('/').map_or("", |(directory, _)| directory);
    if directory.contains(&format!("{project_name}-backups")) {
        return false;
    }
    !path.strip_suffix('/').is_some_and(|directory| directory.rsplit('/').next().is_some_and(|last| last.starts_with(".history")))
}
