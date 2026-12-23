// Port of KiCad 10.0.8 kicad/project_tree_pane.cpp (the Version Control menu, its handlers and the tree's Git status),
// common/dialogs/git/dialog_git_commit.cpp, dialog_git_switch.cpp and kicad/local_history_pane.cpp: the state of
// Kelvin's version control panel and the Git calls behind it.

pub mod compare;
mod panel;
pub mod scenes;
#[cfg(test)]
mod tests_dialogs;
mod tree_menu;

use crate::shell::explain::{ErrorKind, explain};
use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use kelvin_engine::core::{REWRITES, VcsProject, vcs_call};
use kelvin_engine::vcs::{ConnType, GitPreferences, Repository, repositories, repository_problem, save_repositories, address_conn_type, flags, git_enabled, git_preferences, integration_disabled, is_private_key_encrypted, set_git_preferences, set_integration_disabled};
use rune::TextEdit;
use serde_json::{Value, json};

pub use panel::{branch, view};
pub use tree_menu::{MenuAction, MenuRow, run_menu, tree_entry};

use crate::shell::State;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Changes,
    Branches,
    Remote,
    Preferences,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub path: String,
    pub status: &'static str,
    pub staged: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub hash: String,
    pub title: String,
    pub when: String,
    pub iso: String,
    pub files: u64,
    pub changed_files: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Branch {
    pub name: String,
    pub line: String,
    pub when: String,
    pub remote: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Modified,
    Added,
    Deleted,
    Conflicted,
    Ahead,
    Behind,
    Untracked,
    Current,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    pub repository: bool,
    pub prefix: String,
    pub branch: String,
    pub upstream: String,
    pub remote_url: String,
    pub has_remote: bool,
    pub has_local_commits: bool,
    pub has_head: bool,
    pub author_name: String,
    pub author_email: String,
    pub changes: Vec<Change>,
    pub branches: Vec<String>,
    pub all_branches: Vec<Branch>,
    pub last_message: String,
    pub snapshots: Vec<Snapshot>,
    pub marks: BTreeMap<String, Mark>,
    pub git_off: bool,
    pub integration_disabled: bool,
    pub connection: String,
    pub remote_user: String,
    pub has_password: bool,
    pub ssh_key: String,
    pub ssh_key_has_password: bool,
    pub default_ssh_key: String,
    pub preferences: Option<GitPreferences>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub ok: bool,
    pub text: String,
    pub force_push: bool,
    details: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum After {
    Nothing,
    Reload,
    ClearCommit,
    ClearSecrets,
}

struct Done {
    outcome: Option<Outcome>,
    info: Result<Info, String>,
    after: After,
}

pub struct Vcs {
    pub open: bool,
    pub section: Section,
    pub info: Option<Info>,
    pub load_error: Option<String>,
    pub busy: Option<String>,
    pub outcome: Option<Outcome>,
    pub message: TextEdit,
    pub author: TextEdit,
    pub amend: bool,
    pub toggled: BTreeMap<String, bool>,
    pub new_branch: TextEdit,
    pub selected_snapshot: Option<String>,
    pub remote_url: TextEdit,
    pub remote_user: TextEdit,
    pub remote_kind: Option<usize>,
    pub remote_password: TextEdit,
    pub remote_key: TextEdit,
    pub remote_key_password: TextEdit,
    pub key: KeyState,
    pub remote_ready: bool,
    pub last_fetch: Instant,
    pub prefs: GitPreferences,
    pub repositories: Vec<Repository>,
    pub repository_form: Option<Box<RepositoryForm>>,
    pub pref_name: TextEdit,
    pub pref_email: TextEdit,
    pub pref_interval: TextEdit,
    pub compare: Option<Box<compare::Compare>>,
    job: Option<Receiver<Done>>,
}

#[derive(Clone, Debug)]
pub struct RepositoryForm {
    pub index: Option<usize>,
    pub name: TextEdit,
    pub path: TextEdit,
    pub kind: usize,
    pub username: TextEdit,
    pub key_path: TextEdit,
    pub problem: Option<&'static str>,
}

pub const REPOSITORY_KINDS: [&str; 3] = ["password", "ssh", "local"];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyState {
    pub path: String,
    pub readable: bool,
    pub encrypted: bool,
}

impl Default for Vcs {
    fn default() -> Vcs {
        Vcs {
            open: false,
            section: Section::Changes,
            info: None,
            load_error: None,
            busy: None,
            outcome: None,
            message: TextEdit::new(""),
            author: TextEdit::new(""),
            amend: false,
            toggled: BTreeMap::new(),
            new_branch: TextEdit::new(""),
            selected_snapshot: None,
            remote_url: TextEdit::new(""),
            remote_user: TextEdit::new(""),
            remote_kind: None,
            remote_password: TextEdit::new(""),
            remote_key: TextEdit::new(""),
            remote_key_password: TextEdit::new(""),
            key: KeyState::default(),
            remote_ready: false,
            last_fetch: Instant::now(),
            prefs: GitPreferences { enable_git: true, update_interval: 5, use_default_author: true, author_name: String::new(), author_email: String::new() },
            repositories: Vec::new(),
            repository_form: None,
            pref_name: TextEdit::new(""),
            pref_email: TextEdit::new(""),
            pref_interval: TextEdit::new(""),
            compare: None,
            job: None,
        }
    }
}

impl Info {
    pub fn head_published(&self) -> bool {
        self.has_head && !self.upstream.is_empty() && !self.has_local_commits
    }
}

impl Snapshot {
    pub fn details(&self) -> String {
        let mut text = format!("{}
{}
{}", self.title, self.iso, self.hash);
        if !self.changed_files.is_empty() {
            text.push_str("

");
            text.push_str(&self.changed_files.join("
"));
        }
        text
    }
}

impl Vcs {
    pub fn selected_snapshot(&self) -> Option<&Snapshot> {
        let hash = self.selected_snapshot.as_ref()?;
        self.info.as_ref()?.snapshots.iter().find(|snapshot| &snapshot.hash == hash)
    }

    pub fn checked(&self, change: &Change) -> bool {
        self.toggled.get(&change.path).copied().unwrap_or(change.staged)
    }

    pub fn selected(&self) -> Vec<String> {
        self.info.iter().flat_map(|info| &info.changes).filter(|change| self.checked(change)).map(|change| change.path.clone()).collect()
    }

    pub fn remote_connection(&self) -> usize {
        self.remote_kind.unwrap_or_else(|| match address_conn_type(self.remote_url.text.trim()) {
            ConnType::Https => 0,
            ConnType::Ssh => 1,
            ConnType::Local => 2,
        })
    }

    pub fn remote_block(&self, info: &Info) -> Option<&'static str> {
        let address = self.remote_url.text.trim();
        let user = self.remote_user.text.trim();
        let password = !self.remote_password.text.is_empty();
        let kind = self.remote_connection();
        if address.is_empty() {
            Some("Enter the address of the remote repository")
        } else if kind == 0 && password && user.is_empty() && kelvin_engine::vcs::remote_user(address).is_empty() {
            Some("Enter the user name that the password belongs to")
        } else if kind == 1 && !self.remote_key.text.trim().is_empty() && !self.key.readable {
            Some("The key file cannot be read")
        } else if kind == 1 && self.key.encrypted && self.remote_key_password.text.is_empty() && !(info.ssh_key == self.key.path && info.ssh_key_has_password) {
            Some("The key is encrypted: enter its password")
        } else if !self.remote_changed(info) {
            Some("This is the default remote")
        } else {
            None
        }
    }

    pub fn remote_changed(&self, info: &Info) -> bool {
        let address = self.remote_url.text.trim();
        let kind = ["https", "ssh", "local"][self.remote_connection()];
        let user = self.remote_user.text.trim();
        address != kelvin_engine::vcs::address_without_user(&info.remote_url)
            || (kind == "https" && user != info.remote_user)
            || kind != info.connection
            || !self.remote_password.text.is_empty()
            || !self.remote_key_password.text.is_empty()
            || (kind == "ssh" && self.remote_key.text.trim() != info.ssh_key && !(info.ssh_key.is_empty() && self.remote_key.text.trim() == info.default_ssh_key))
    }

    pub fn commit_block(&self) -> Option<&'static str> {
        if self.message.text.trim().is_empty() {
            Some("Commit message cannot be empty")
        } else if !self.amend && self.selected().is_empty() {
            Some("Select at least one file to commit")
        } else {
            None
        }
    }
}

fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_owned()
}

fn call(project: &VcsProject, name: &str, args: Value) -> Result<Value, String> {
    vcs_call(Some(project), name, &args).map_err(|error| error.to_string())
}

fn status_word(bits: u32) -> &'static str {
    if bits & (flags::INDEX_NEW | flags::WT_NEW) != 0 {
        "New"
    } else if bits & (flags::INDEX_MODIFIED | flags::WT_MODIFIED) != 0 {
        "Modified"
    } else {
        "Deleted"
    }
}

fn mark(status: &str) -> Option<Mark> {
    match status {
        "modified" => Some(Mark::Modified),
        "added" => Some(Mark::Added),
        "deleted" => Some(Mark::Deleted),
        "conflicted" => Some(Mark::Conflicted),
        "ahead" => Some(Mark::Ahead),
        "behind" => Some(Mark::Behind),
        "untracked" => Some(Mark::Untracked),
        "current" => Some(Mark::Current),
        _ => None,
    }
}

pub(crate) fn when(date: i64, now: i64, date_text: &str) -> String {
    let minutes = (now - date) / 60;
    match minutes {
        ..1 => "Moments ago".to_owned(),
        1..91 => format!("{minutes} minutes ago"),
        _ if minutes / 60 < 24 => format!("{} hours ago", minutes / 60),
        _ => date_text.to_owned(),
    }
}

fn load(project: &VcsProject, amend: bool) -> Result<Info, String> {
    if !git_enabled() {
        return Ok(Info { git_off: true, ..Info::default() });
    }
    if integration_disabled(&project.dir, &project.name) {
        return Ok(Info { integration_disabled: true, ..Info::default() });
    }
    let repo = call(project, "vcs.repository", json!({}))?;
    if repo["repository"] != true {
        return Ok(Info::default());
    }
    let changes = call(project, "vcs.changes", json!({ "amend": amend }))?;
    let changes = changes["files"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|file| {
            let bits = file["flags"].as_u64().unwrap_or(0) as u32;
            Change {
                path: text(file, "path"),
                status: status_word(bits),
                staged: bits & (flags::INDEX_NEW | flags::INDEX_MODIFIED | flags::INDEX_DELETED) != 0,
            }
        })
        .collect();
    let branches = call(project, "vcs.branches", json!({}))?;
    let status = call(project, "vcs.status", json!({}))?;
    let marks = status["files"].as_array().into_iter().flatten().filter_map(|file| Some((text(file, "path"), mark(file["status"].as_str()?)?))).collect();
    let last = call(project, "vcs.log", json!({ "limit": 1 })).ok();
    let history = call(project, "vcs.history", json!({}))?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let snapshots = history["snapshots"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|snapshot| Snapshot {
            hash: text(snapshot, "hash"),
            title: text(snapshot, "summary"),
            when: when(snapshot["date"].as_i64().unwrap_or(0), now, &text(snapshot, "date_text")),
            iso: text(snapshot, "iso_text"),
            files: snapshot["files_changed"].as_u64().unwrap_or(0),
            changed_files: snapshot["changed_files"].as_array().into_iter().flatten().filter_map(|file| file.as_str().map(str::to_owned)).collect(),
        })
        .collect();
    let last_commit = last.as_ref().and_then(|log| log["commits"].get(0));
    let preferences = git_preferences();
    let preferences_read = preferences.clone();
    let (author_name, author_email) = if preferences.use_default_author || (preferences.author_name.is_empty() && preferences.author_email.is_empty()) {
        (text(&repo["author"], "name"), text(&repo["author"], "email"))
    } else {
        (preferences.author_name, preferences.author_email)
    };
    Ok(Info {
        repository: true,
        prefix: text(&repo, "project_prefix"),
        branch: text(&repo, "branch"),
        upstream: text(&repo, "upstream"),
        remote_url: text(&repo, "remote_url"),
        has_remote: repo["has_remote"] == true,
        has_local_commits: repo["has_local_commits"] == true,
        has_head: last_commit.is_some(),
        author_name,
        author_email,
        changes,
        branches: branches["branches"].as_array().into_iter().flatten().filter_map(|b| b.as_str().map(str::to_owned)).collect(),
        all_branches: branches["all"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|branch| Branch {
                name: text(branch, "name"),
                line: text(branch, "message").lines().next().unwrap_or_default().to_owned(),
                when: when(branch["date"].as_i64().unwrap_or(0), now, &text(branch, "date_text")),
                remote: branch["remote"] == true,
            })
            .collect(),
        last_message: last_commit.map(|commit| text(commit, "message")).unwrap_or_default(),
        snapshots,
        marks,
        git_off: false,
        integration_disabled: false,
        connection: text(&repo, "connection"),
        remote_user: text(&repo, "remote_user"),
        has_password: repo["has_password"] == true,
        ssh_key: text(&repo, "ssh_key"),
        ssh_key_has_password: repo["ssh_key_has_password"] == true,
        default_ssh_key: text(&repo, "default_ssh_key"),
        preferences: Some(preferences_read),
    })
}

fn git_failure(raw: &str) -> Outcome {
    let issue = explain(ErrorKind::Network, raw, None);
    Outcome { ok: false, text: issue.cause, force_push: false, details: Some(issue.details) }
}

fn report(name: &str, result: &Value) -> Outcome {
    let ok = result.get("success").is_none_or(|success| success == true);
    if !ok {
        return git_failure(&format!("{name}: {} {}", text(result, "result"), text(result, "message")));
    }
    let text = match name {
        "vcs.push" => format!("Pushed to {}.", text(result, "upstream")),
        "vcs.pull" if result["result"] == "up_to_date" => "Already up to date.".to_owned(),
        "vcs.pull" => "Pulled.".to_owned(),
        "vcs.init" if result["result"] == "already_exists" => "The project is already in a Git repository.".to_owned(),
        "vcs.init" => result["errors"].as_array().into_iter().flatten().filter_map(Value::as_str).fold("The project is now in a Git repository.".to_owned(), |text, error| format!("{text}\n{error}")),
        "vcs.commit" | "vcs.amend" => format!("Committed to {}.", text(result, "branch")),
        "vcs.switch" => format!("Switched to {}.", text(result, "branch")),
        "vcs.branch" => format!("Created {}.", text(result, "branch")),
        "vcs.remote" => format!("The default remote is {}.", kelvin_engine::vcs::address_without_user(&text(result, "origin"))),
        "vcs.history_restore" => "Restored the snapshot. A snapshot before the restore keeps the files it replaced.".to_owned(),
        "vcs.history_snapshot" => "Snapshot taken.".to_owned(),
        _ => "Done.".to_owned(),
    };
    Outcome { ok, text, force_push: false, details: None }
}

fn diverged(upstream: &str) -> Outcome {
    let upstream = if upstream.is_empty() { "the remote" } else { upstream };
    let text = format!(
        "Push rejected: your local branch and {upstream} have diverged. This usually happens after amending or rewriting a commit that was already pushed. Force push to overwrite the remote? Anyone who already pulled the previous version will need to reset their copy."
    );
    Outcome { ok: false, text, force_push: true, details: None }
}

impl State {
    fn vcs_project(&self) -> Option<VcsProject> {
        self.engine.as_ref().map(VcsProject::of)
    }

    fn vcs_spawn(&mut self, busy: Option<String>, job: impl FnOnce(&VcsProject) -> (Option<Outcome>, After) + Send + 'static) {
        self.finish_saving();
        let Some(project) = self.vcs_project() else { return };
        let amend = self.vcs.amend;
        let (send, receive) = channel();
        let work = move || {
            let (outcome, after) = job(&project);
            let _ = send.send(Done { outcome, info: load(&project, amend), after });
        };
        self.vcs.busy = busy;
        self.vcs.job = Some(receive);
        if rune::is_headless() && self.waits_for_loads() {
            work();
            self.vcs_take();
            return;
        }
        let waker = self.waker.clone();
        std::thread::Builder::new()
            .name("kelvin-vcs".into())
            .spawn(move || {
                work();
                if let Some(waker) = waker {
                    waker();
                }
            })
            .expect("the version control thread starts");
    }

    pub fn vcs_refresh(&mut self) {
        if self.vcs.job.is_none() {
            self.vcs_spawn(None, |_| (None, After::Nothing));
        }
    }

    pub fn vcs_run(&mut self, name: &'static str, args: Value, busy: impl Into<String>) {
        if self.vcs.job.is_some() {
            return;
        }
        self.vcs.outcome = None;
        let forced = args["force"] == true;
        self.vcs_spawn(Some(busy.into()), move |project| match call(project, name, args) {
            Ok(result) => {
                let outcome = match name {
                    "vcs.push" if !forced && result["result"] == "non_fast_forward" => diverged(&text(&result, "upstream")),
                    _ => report(name, &result),
                };
                let after = match (outcome.ok, name) {
                    (true, "vcs.commit" | "vcs.amend") => After::ClearCommit,
                    (true, "vcs.remote") => After::ClearSecrets,
                    (true, _) if REWRITES.contains(&name) => After::Reload,
                    _ => After::Nothing,
                };
                (Some(outcome), after)
            }
            Err(error) => (Some(git_failure(&error)), After::Nothing),
        });
    }

    pub fn vcs_take(&mut self) -> bool {
        let Some(job) = &self.vcs.job else { return false };
        let done = match job.try_recv() {
            Ok(done) => done,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => {
                Done { outcome: Some(Outcome { ok: false, text: "The version control thread stopped.".into(), force_push: false, details: None }), info: Err(String::new()), after: After::Nothing }
            }
        };
        self.vcs.job = None;
        self.vcs.busy = None;
        if done.after == After::ClearCommit {
            self.vcs.message = TextEdit::new("");
            self.vcs.toggled.clear();
            self.vcs.amend = false;
        }
        if done.after == After::ClearSecrets {
            self.vcs.remote_password = TextEdit::new("");
            self.vcs.remote_key_password = TextEdit::new("");
        }
        if done.outcome.is_some() {
            self.vcs.outcome = done.outcome;
        }
        match done.info {
            Ok(info) => {
                self.vcs.load_error = None;
                if self.vcs.author.text.is_empty() && !info.author_name.is_empty() {
                    self.vcs.author = TextEdit::new(format!("{} <{}>", info.author_name, info.author_email));
                }
                if let Some(preferences) = &info.preferences {
                    self.vcs.prefs = preferences.clone();
                }
                self.vcs.info = Some(info);
            }
            Err(error) if !error.is_empty() => self.vcs.load_error = Some(error),
            Err(_) => {}
        }
        if done.after == After::ClearSecrets {
            self.vcs_prepare_remote();
        }
        if done.after == After::Reload {
            self.reopen();
        }
        true
    }

    pub fn vcs_tick(&mut self) -> bool {
        let prefs = &self.vcs.prefs;
        let due = Duration::from_secs(prefs.update_interval.max(0) as u64 * 60);
        let watching = prefs.enable_git && prefs.update_interval > 0;
        let has_remote = self.vcs.info.as_ref().is_some_and(|info| info.repository && info.has_remote);
        if self.vcs.job.is_some() || !watching || !has_remote || self.vcs.last_fetch.elapsed() < due {
            return false;
        }
        self.vcs.last_fetch = Instant::now();
        self.vcs_spawn(Some("Checking the remote".to_owned()), |project| {
            let _ = call(project, "vcs.fetch", json!({}));
            (None, After::Nothing)
        });
        true
    }

    pub fn vcs_pick(&mut self, tx: &mut rune::Tx) {
        let options = rune::FileDialogOptions { title: "Choose the SSH private key".into(), ..rune::FileDialogOptions::default() };
        tx.open_file(options, |s: &mut State, result, _| match result {
            Ok(Some(path)) => {
                s.vcs.remote_key = TextEdit::new(path.to_string_lossy().replace('\\', "/"));
                s.vcs_check_key();
            }
            Ok(None) => {}
            Err(error) => s.vcs.outcome = Some(Outcome { ok: false, text: format!("No file dialog: {error}. Type the path of the key."), force_push: false, details: None }),
        });
    }

    pub fn vcs_check_key(&mut self) {
        let path = self.vcs.remote_key.text.trim().to_owned();
        let text = if path.is_empty() { None } else { std::fs::read_to_string(&path).ok() };
        self.vcs.key = KeyState { readable: text.as_ref().is_some_and(|text| text.contains("PRIVATE KEY")), encrypted: text.as_deref().is_some_and(is_private_key_encrypted), path };
    }

    pub fn vcs_prepare_remote(&mut self) {
        let info = self.vcs.info.clone().unwrap_or_default();
        self.vcs.remote_url = TextEdit::new(kelvin_engine::vcs::address_without_user(&info.remote_url));
        self.vcs.remote_user = TextEdit::new(info.remote_user.clone());
        self.vcs.remote_kind = None;
        self.vcs.remote_password = TextEdit::new("");
        self.vcs.remote_key_password = TextEdit::new("");
        let key = if info.ssh_key.is_empty() { info.default_ssh_key } else { info.ssh_key };
        self.vcs.remote_key = TextEdit::new(key);
        self.vcs.remote_ready = true;
        self.vcs_check_key();
    }

    pub fn vcs_set_remote(&mut self) {
        let Some(info) = self.vcs.info.clone() else { return };
        if self.vcs.remote_block(&info).is_some() {
            return;
        }
        let v = &self.vcs;
        let kind = v.remote_connection();
        let kind_name = ["https", "ssh", "local"][kind];
        let mut args = json!({ "url": v.remote_url.text.trim(), "type": kind_name });
        let user = v.remote_user.text.trim();
        if kind != 2 && !user.is_empty() {
            args["username"] = user.into();
        }
        if kind == 0 && !v.remote_password.text.is_empty() {
            args["password"] = v.remote_password.text.clone().into();
        }
        if kind == 1 && !v.remote_key.text.trim().is_empty() {
            args["ssh_key"] = v.remote_key.text.trim().into();
            if !v.remote_key_password.text.is_empty() {
                args["ssh_key_password"] = v.remote_key_password.text.clone().into();
            }
        }
        self.vcs_run("vcs.remote", args, "Saving the remote");
    }

    pub fn vcs_prepare_preferences(&mut self) {
        let prefs = git_preferences();
        let own = !prefs.use_default_author && !(prefs.author_name.is_empty() && prefs.author_email.is_empty());
        let (name, email) = match self.vcs.info.as_ref() {
            Some(info) if !own => (info.author_name.clone(), info.author_email.clone()),
            _ => (prefs.author_name.clone(), prefs.author_email.clone()),
        };
        self.vcs.pref_name = TextEdit::new(name);
        self.vcs.pref_email = TextEdit::new(email);
        self.vcs.pref_interval = TextEdit::new(prefs.update_interval.to_string());
        self.vcs.prefs = prefs;
        self.vcs.repositories = repositories();
    }

    pub fn vcs_repository_form(&mut self, index: Option<usize>) {
        let entry = index.and_then(|at| self.vcs.repositories.get(at)).cloned().unwrap_or_default();
        let kind = REPOSITORY_KINDS.iter().position(|kind| *kind == entry.auth_type).unwrap_or(0);
        self.vcs.repository_form = Some(Box::new(RepositoryForm {
            index,
            name: TextEdit::new(entry.name),
            path: TextEdit::new(entry.path),
            kind,
            username: TextEdit::new(entry.username),
            key_path: TextEdit::new(entry.ssh_path),
            problem: None,
        }));
    }

    fn vcs_store_repositories(&mut self, list: Vec<Repository>) -> bool {
        match save_repositories(&list) {
            Ok(()) => {
                self.vcs.repositories = list;
                true
            }
            Err(error) => {
                self.vcs.outcome = Some(Outcome { ok: false, text: format!("The repositories were not saved: {error}"), force_push: false, details: None });
                false
            }
        }
    }

    pub fn vcs_repository_save(&mut self) {
        let Some(form) = self.vcs.repository_form.as_ref() else { return };
        let path = form.path.text.trim().to_owned();
        let name = form.name.text.trim();
        let auth_type = REPOSITORY_KINDS[form.kind.min(REPOSITORY_KINDS.len() - 1)];
        let own = form.index.and_then(|at| self.vcs.repositories.get(at));
        let entry = Repository {
            name: if name.is_empty() { path.clone() } else { name.to_owned() },
            path,
            auth_type: auth_type.to_owned(),
            username: if auth_type == "local" { String::new() } else { form.username.text.trim().to_owned() },
            ssh_path: if auth_type == "ssh" { form.key_path.text.trim().to_owned() } else { String::new() },
            active: own.is_none_or(|own| own.active),
        };
        let index = form.index;
        if let Some(problem) = repository_problem(&self.vcs.repositories, index, &entry) {
            if let Some(form) = self.vcs.repository_form.as_mut() {
                form.problem = Some(problem);
            }
            return;
        }
        let mut list = self.vcs.repositories.clone();
        match index {
            Some(at) if at < list.len() => list[at] = entry,
            _ => list.push(entry),
        }
        if self.vcs_store_repositories(list) {
            self.vcs.repository_form = None;
        }
    }

    pub fn vcs_repository_remove(&mut self, index: usize) {
        let mut list = self.vcs.repositories.clone();
        if index >= list.len() {
            return;
        }
        list.remove(index);
        if self.vcs_store_repositories(list) {
            self.vcs.repository_form = None;
        }
    }

    pub fn vcs_repository_toggle_active(&mut self, index: usize) {
        let mut list = self.vcs.repositories.clone();
        let Some(entry) = list.get_mut(index) else { return };
        entry.active = !entry.active;
        self.vcs_store_repositories(list);
    }

    pub fn vcs_set_prefs(&mut self, change: impl FnOnce(&mut GitPreferences)) {
        let mut next = self.vcs.prefs.clone();
        change(&mut next);
        if next == self.vcs.prefs {
            return;
        }
        match set_git_preferences(&next) {
            Ok(()) => {
                self.vcs.prefs = next;
                self.vcs_refresh();
            }
            Err(error) => self.vcs.outcome = Some(Outcome { ok: false, text: format!("The Git preferences were not saved: {error}"), force_push: false, details: None }),
        }
    }


    pub fn vcs_open_section(&mut self, section: Section) {
        match section {
            Section::Remote if !self.vcs.remote_ready => self.vcs_prepare_remote(),
            Section::Preferences => self.vcs_prepare_preferences(),
            Section::Branches if self.vcs.new_branch.text.is_empty() => {
                let current = self.vcs.info.as_ref().map(|info| info.branch.clone()).unwrap_or_default();
                self.vcs.new_branch = TextEdit::new(current);
            }
            _ => {}
        }
        self.vcs.open = true;
        self.vcs.section = section;
    }

    pub fn vcs_toggle(&mut self, section: Section) {
        let same = self.vcs.open && self.vcs.section == section;
        self.vcs.open = !same;
        self.vcs.section = section;
        if self.vcs.open {
            self.vcs_refresh();
        }
    }

    pub fn vcs_commit(&mut self) {
        if self.vcs.commit_block().is_some() {
            return;
        }
        let (name, email) = author_parts(&self.vcs.author.text);
        let command = if self.vcs.amend { "vcs.amend" } else { "vcs.commit" };
        let mut args = json!({ "paths": self.vcs.selected(), "message": self.vcs.message.text });
        for (key, value) in [("author_name", name), ("author_email", email)] {
            if !value.is_empty() {
                args[key] = Value::String(value);
            }
        }
        self.vcs_run(command, args, if self.vcs.amend { "Amending the last commit" } else { "Committing" });
    }

    pub fn vcs_set_amend(&mut self, amend: bool) {
        self.vcs.amend = amend;
        if amend && self.vcs.message.text.is_empty() {
            let last = self.vcs.info.as_ref().map(|info| info.last_message.clone()).unwrap_or_default();
            self.vcs.message = TextEdit::new(last);
        }
        self.vcs.toggled.clear();
        self.vcs_refresh();
    }

    pub fn vcs_toggle_integration(&mut self) {
        let Some(project) = self.vcs_project() else { return };
        let disabled = integration_disabled(&project.dir, &project.name);
        if let Err(error) = set_integration_disabled(&project.dir, &project.name, !disabled) {
            self.vcs.outcome = Some(Outcome { ok: false, text: error, force_push: false, details: None });
        }
        self.vcs_refresh();
    }

    pub fn vcs_switch(&mut self, name: String) {
        let exists = self.vcs.info.as_ref().is_some_and(|info| info.all_branches.iter().any(|branch| branch.name == name));
        let busy = format!("Switching to {name}");
        if exists {
            self.vcs_run("vcs.switch", json!({ "name": name }), busy);
            return;
        }
        self.vcs.outcome = None;
        self.vcs.new_branch = TextEdit::new(name.clone());
        self.vcs_spawn(Some(busy), move |project| {
            let result = call(project, "vcs.branch", json!({ "name": name })).and_then(|_| call(project, "vcs.switch", json!({ "name": name })));
            match result {
                Ok(result) => (Some(report("vcs.switch", &result)), After::Reload),
                Err(error) => (Some(git_failure(&error)), After::Nothing),
            }
        });
    }
}

pub fn author_parts(author: &str) -> (String, String) {
    let name = author.find('<').map_or("", |at| author[..at].trim());
    let email = match (author.find('<'), author.find('>')) {
        (Some(start), Some(end)) if start < end => author[start + 1..end].trim(),
        _ => "",
    };
    (name.to_owned(), email.to_owned())
}

#[cfg(test)]
mod tests {
    use super::{Info, KeyState, Repository, Vcs, author_parts, when};
    use rune::TextEdit;

    #[test]
    fn a_snapshot_time_reads_as_the_local_history_pane_writes_it() {
        assert_eq!(when(1_000, 1_030, "d"), "Moments ago");
        assert_eq!(when(0, 60, "d"), "1 minutes ago");
        assert_eq!(when(0, 90 * 60 + 59, "d"), "90 minutes ago");
        assert_eq!(when(0, 91 * 60, "d"), "1 hours ago");
        assert_eq!(when(0, 24 * 3600 - 1, "d"), "23 hours ago");
        assert_eq!(when(0, 24 * 3600, "2026-11-19"), "2026-11-19");
    }

    fn form(address: &str, user: &str, password: &str) -> Vcs {
        Vcs { remote_url: TextEdit::new(address), remote_user: TextEdit::new(user), remote_password: TextEdit::new(password), ..Vcs::default() }
    }

    fn with_remote() -> Info {
        Info {
            repository: true,
            remote_url: "https://ada@example.com/team/board.git".into(),
            connection: "https".into(),
            remote_user: "ada".into(),
            has_remote: true,
            ..Info::default()
        }
    }

    #[test]
    fn the_remote_form_names_what_blocks_it_and_stays_off_when_nothing_changed() {
        let info = with_remote();
        assert_eq!(form("", "", "").remote_block(&info), Some("Enter the address of the remote repository"));
        assert_eq!(form("https://example.com/team/board.git", "ada", "").remote_block(&info), Some("This is the default remote"));
        assert_eq!(form("https://example.com/team/board.git", "ada", "token").remote_block(&info), None);
        assert_eq!(form("https://example.com/team/board.git", "grace", "").remote_block(&info), None);
        assert_eq!(form("https://example.com/other.git", "ada", "").remote_block(&info), None);
        assert_eq!(form("https://example.com/x.git", "", "token").remote_block(&Info::default()), Some("Enter the user name that the password belongs to"));
        assert_eq!(form("https://ada@example.com/x.git", "", "token").remote_block(&Info::default()), None);
    }


    #[test]
    fn an_encrypted_key_needs_its_password_unless_one_is_saved_and_an_unreadable_key_blocks() {
        let mut info = with_remote();
        info.connection = "ssh".into();
        info.remote_url = "git@example.com:team/board.git".into();
        info.remote_user = String::new();
        let mut v = form("git@example.com:team/board.git", "", "");
        v.remote_key = TextEdit::new("C:/keys/id");
        v.key = KeyState { path: "C:/keys/id".into(), readable: false, encrypted: false };
        assert_eq!(v.remote_block(&info), Some("The key file cannot be read"));
        v.key = KeyState { path: "C:/keys/id".into(), readable: true, encrypted: true };
        assert_eq!(v.remote_block(&info), Some("The key is encrypted: enter its password"));
        v.remote_key_password = TextEdit::new("pass phrase");
        assert_eq!(v.remote_block(&info), None);
        v.remote_key_password = TextEdit::new("");
        info.ssh_key = "C:/keys/id".into();
        info.ssh_key_has_password = true;
        assert_eq!(v.remote_block(&info), Some("This is the default remote"));
    }

    #[test]
    fn the_author_field_splits_as_kicad_reads_it() {
        assert_eq!(author_parts("Ada Lovelace <ada@example.com>"), ("Ada Lovelace".into(), "ada@example.com".into()));
        assert_eq!(author_parts("Ada"), (String::new(), String::new()));
        assert_eq!(author_parts("Ada >x< y"), ("Ada >x".into(), String::new()));
    }

    #[test]
    fn the_repository_form_loads_an_entry_checks_it_and_keeps_the_form_when_the_list_is_not_saved() {
        let mut s = crate::shell::State::blank();
        s.vcs.repositories = vec![
            Repository { name: "Board".into(), path: "git@example.com:team/board.git".into(), auth_type: "ssh".into(), username: "git".into(), ssh_path: "C:/keys/id".into(), active: true },
            Repository { name: "Parts".into(), path: "https://example.com/parts.git".into(), auth_type: "password".into(), username: "ada".into(), ssh_path: String::new(), active: true },
        ];
        s.vcs_repository_form(Some(0));
        let form = s.vcs.repository_form.as_ref().expect("the form opens");
        assert_eq!((form.name.text.as_str(), form.path.text.as_str(), form.kind, form.username.text.as_str(), form.key_path.text.as_str()), ("Board", "git@example.com:team/board.git", 1, "git", "C:/keys/id"));
        s.vcs_repository_form(None);
        s.vcs.repository_form.as_mut().unwrap().path = TextEdit::new("https://example.com/parts.git");
        s.vcs_repository_save();
        assert_eq!(s.vcs.repository_form.as_ref().and_then(|form| form.problem), Some("The list has this address already."));
        s.vcs.repository_form.as_mut().unwrap().path = TextEdit::new("https://example.com/new.git");
        s.vcs_repository_save();
        assert!(s.vcs.repository_form.is_some(), "a list that is not written leaves the form open");
        assert!(s.vcs.outcome.as_ref().is_some_and(|outcome| !outcome.ok && outcome.text.starts_with("The repositories were not saved")));
        assert_eq!(s.vcs.repositories.len(), 2, "the list shows what is on disk");
        s.vcs_repository_remove(1);
        s.vcs_repository_toggle_active(0);
        assert!(s.vcs.repositories.iter().all(|repository| repository.active), "a change that is not written is not shown");
    }
}
