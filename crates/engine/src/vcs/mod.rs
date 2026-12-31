mod autosave_write;
mod baseline_copy;
mod branch;
pub mod diff;
pub(crate) mod history;
mod history_config;
mod history_limit;
mod history_savers;
mod index;
mod integration;
mod init;
mod local_history;
mod pcb_merge;
mod preferences;
mod programs;
mod recovery_offer;
mod remote;
pub mod review;
mod secrets;
pub mod sha256;
mod ssh;
mod status;
pub mod three_way;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_history;
#[cfg(test)]
mod tests_merge;
#[cfg(test)]
mod tests_remote;
#[cfg(test)]
mod tests_savers;

use std::fmt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

pub use crate::core::distances::sidecar as distance_sidecar;
pub use autosave_write::{AUTOSAVE_BASELINE, AutosaveBlobs, Snapshot as AutosaveSnapshot, autosave_snapshot, autosave_write, commit_save_under_draft, keep_autosave_files_newer, keep_beside, relative_to_project, restore_autosave_files, saved_after_the_copy};
pub use baseline_copy::{Baseline, BaselineCopy};
pub use branch::{BranchData, SwitchError};
pub use history::{CommitDetails, DifferentFiles, format_commit_date, format_iso_combined};
pub use history_config::{BackupLocation, HistoryConfig, autosave_root, local_history_dir, project_key_suffix};
pub use history_savers::{HistoryFileData, HistoryManager, Saver, collect_autosave_file_pairs};
pub use index::{CommitError, IndexChange, UserConfig};
pub use integration::{git_enabled, integration_disabled, set_integration_disabled};
pub use init::{InitResult, initialize_repository, is_repository, remove_vcs};
pub use local_history::{LocalHistory, Snapshot, SnapshotResult, is_project_file, project_file_names};
pub use recovery_offer::{DraftState, RecoveryOffer, SaveJournal};
pub use pcb_merge::{PcbDifferences, PcbMerge, PcbMergeError, compare_boards, merge_boards, merge_pcb_text};
pub use preferences::{GitPreferences, UPDATE_INTERVAL_MAX, default_git_author, default_ssh_key, git_preferences, repositories, repository_problem, repository_ssh_key, save_repositories, set_git_preferences, set_repository_login, Repository};
pub use secrets::{address_without_user, delete_secret, get_secret, remote_user, store_secret, stored_password};
pub use ssh::{KEY_PASSWORD_ACCOUNT, forget_key_password, has_key_password, ssh_command, store_key_password};
pub use remote::{ConnType, PullOutcome, PullResult, PushResult, address_conn_type, clone_repository, is_private_key_encrypted, remote_url, repository_name};
pub use status::{FileStatus, GitStatus, convert_status, flags, update_remote_status};

#[derive(Debug)]
pub enum VcsError {
    Launch(std::io::Error),
    Git { command: String, code: Option<i32>, message: String },
    NotRepository(PathBuf),
    Io { path: PathBuf, error: std::io::Error },
}

impl fmt::Display for VcsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VcsError::Launch(error) => write!(f, "the git program did not start: {error}"),
            VcsError::Git { command, code, message } => match code {
                Some(code) => write!(f, "git {command} failed with exit code {code}: {message}"),
                None => write!(f, "git {command} was stopped: {message}"),
            },
            VcsError::NotRepository(path) => write!(f, "{} is not inside a Git repository", path.display()),
            VcsError::Io { path, error } => write!(f, "{}: {error}", path.display()),
        }
    }
}

impl std::error::Error for VcsError {}

#[derive(Debug, Clone)]
pub struct Git {
    dir: PathBuf,
    git_dir: Option<PathBuf>,
    index: Option<PathBuf>,
    programs: Arc<OnceLock<programs::Programs>>,
}

impl Git {
    pub fn new(dir: &Path) -> Git {
        Git { dir: dir.to_path_buf(), git_dir: None, index: None, programs: Arc::default() }
    }

    pub fn with_git_dir(git_dir: &Path, work_tree: &Path) -> Git {
        Git { dir: work_tree.to_path_buf(), git_dir: Some(git_dir.to_path_buf()), index: None, programs: Arc::default() }
    }

    pub(crate) fn with_index(&self, index: &Path) -> Git {
        Git { index: Some(index.to_path_buf()), ..self.clone() }
    }

    pub(crate) fn command(&self, args: &[&str]) -> Result<Command, VcsError> {
        let mut words = args.iter().copied();
        let mut verb = words.next().unwrap_or_default();
        while verb == "-c" {
            words.next();
            verb = words.next().unwrap_or_default();
        }
        let for_history = self.git_dir.is_some();
        let programs = self.programs.get_or_init(|| programs::Programs::read(&self.dir, self.git_dir.as_deref()));
        if !for_history && let Some(message) = programs.refusal(verb, &self.dir) {
            return Err(VcsError::Git { command: verb.to_string(), code: None, message });
        }
        let (before, after) = args.split_at(args.len() - words.len());
        let plain: &[&str] = match verb {
            "diff" => programs.diff_options(for_history),
            "status" if for_history => &["--ignore-submodules=dirty"],
            _ => &[],
        };
        crate::frame_guard::touch("process", || format!("git {}", args.join(" ")));
        let mut command = Command::new("git");
        command.arg("-C").arg(&self.dir);
        if let Some(git_dir) = &self.git_dir {
            command.arg("--git-dir").arg(git_dir).arg("--work-tree").arg(&self.dir);
        }
        command
            .args(["-c", "core.quotepath=false"])
            .args(before)
            .args(plain)
            .args(after)
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_LITERAL_PATHSPECS", "1")
            .env("LC_ALL", "C")
            .stdin(Stdio::null());
        if let Some(index) = &self.index {
            command.env("GIT_INDEX_FILE", index);
        }
        programs.quiet(&mut command, for_history);
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
        Ok(command)
    }

    pub(crate) fn output(&self, args: &[&str]) -> Result<Output, VcsError> {
        self.command(args)?.output().map_err(VcsError::Launch)
    }

    pub fn run(&self, args: &[&str]) -> Result<String, VcsError> {
        self.run_with(args, &[], b"", None)
    }

    pub(crate) fn run_with(&self, args: &[&str], env: &[(&str, &str)], input: &[u8], limit: Option<Duration>) -> Result<String, VcsError> {
        use std::io::{Read, Write};
        let mut command = self.command(args)?;
        command.envs(env.iter().copied());
        if input.is_empty() && limit.is_none() {
            let output = command.output().map_err(VcsError::Launch)?;
            return checked(args, output).map(|output| String::from_utf8_lossy(&output.stdout).into_owned());
        }
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn().map_err(VcsError::Launch)?;
        let mut stdin = child.stdin.take().expect("standard input is piped");
        let input = input.to_vec();
        let writer = std::thread::spawn(move || stdin.write_all(&input));
        let reader = |pipe: Option<Box<dyn Read + Send>>| {
            std::thread::spawn(move || {
                let mut bytes = Vec::new();
                if let Some(mut pipe) = pipe {
                    let _ = pipe.read_to_end(&mut bytes);
                }
                bytes
            })
        };
        let stdout = reader(child.stdout.take().map(|pipe| Box::new(pipe) as Box<dyn Read + Send>));
        let stderr = reader(child.stderr.take().map(|pipe| Box::new(pipe) as Box<dyn Read + Send>));
        let deadline = limit.map(|limit| Instant::now() + limit);
        let status = loop {
            let exited = match deadline {
                Some(_) => child.try_wait(),
                None => child.wait().map(Some),
            };
            match exited.map_err(VcsError::Launch)? {
                Some(status) => break status,
                None if deadline.is_some_and(|deadline| Instant::now() >= deadline) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    let seconds = limit.map_or(0, |limit| limit.as_secs());
                    let command = args.first().copied().unwrap_or_default().to_string();
                    return Err(VcsError::Git { command, code: None, message: format!("no answer after {seconds} seconds") });
                }
                None => std::thread::sleep(Duration::from_millis(20)),
            }
        };
        let _ = writer.join();
        let output = Output { status, stdout: stdout.join().unwrap_or_default(), stderr: stderr.join().unwrap_or_default() };
        checked(args, output).map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
    }

    pub(crate) fn succeeds(&self, args: &[&str]) -> bool {
        self.output(args).is_ok_and(|output| output.status.success())
    }

    pub(crate) fn try_run(&self, args: &[&str]) -> Option<String> {
        let output = self.output(args).ok().filter(|output| output.status.success())?;
        Some(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    pub(crate) fn head_is_unborn(&self) -> bool {
        !self.succeeds(&["rev-parse", "--verify", "-q", "HEAD"])
    }
}

fn checked(args: &[&str], output: Output) -> Result<Output, VcsError> {
    if output.status.success() {
        return Ok(output);
    }
    let message = String::from_utf8_lossy(&output.stderr).trim().to_string();
    Err(VcsError::Git { command: args.first().copied().unwrap_or_default().to_string(), code: output.status.code(), message })
}

#[derive(Debug, Clone)]
pub struct Repo {
    git: Git,
    workdir: PathBuf,
    prefix: String,
}

impl Repo {
    pub fn discover(dir: &Path) -> Result<Repo, VcsError> {
        let here = Git::new(dir);
        let output = here.try_run(&["rev-parse", "--show-toplevel", "--show-prefix"]).ok_or_else(|| VcsError::NotRepository(dir.to_path_buf()))?;
        let mut lines = output.lines();
        let top = lines.next().unwrap_or_default();
        let prefix = lines.next().unwrap_or_default();
        let (workdir, prefix) = if lines.next().is_some() {
            let top = here.try_run(&["rev-parse", "--show-toplevel"]).ok_or_else(|| VcsError::NotRepository(dir.to_path_buf()))?;
            let prefix = here.try_run(&["rev-parse", "--show-prefix"]).unwrap_or_default();
            (PathBuf::from(top.trim_end_matches(['\n', '\r'])), prefix.trim_end_matches(['\n', '\r']).to_string())
        } else {
            (PathBuf::from(top), prefix.to_string())
        };
        Ok(Repo { git: Git::new(&workdir), workdir, prefix })
    }

    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    pub fn workdir(&self) -> &Path {
        &self.workdir
    }

    pub fn git(&self) -> &Git {
        &self.git
    }

    pub fn current_hash(&self, short: bool) -> String {
        let hash = self.git.try_run(&["rev-parse", "--verify", "-q", "HEAD"]).unwrap_or_default();
        let hash = hash.trim();
        if hash.is_empty() {
            return "no hash".to_string();
        }
        if short { hash[..8.min(hash.len())].to_string() } else { hash.to_string() }
    }
}

pub fn is_within_project_path(abs_path: &str, project_path: &str) -> bool {
    if project_path.is_empty() {
        return false;
    }
    let mut project = project_path.to_string();
    if !project.ends_with('/') && !project.ends_with('\\') {
        project.push('/');
    }
    abs_path.starts_with(&project)
}
