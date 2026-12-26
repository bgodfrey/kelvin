// Port of the remote functions of KiCad 10.0.8 common/git/libgit_backend.cpp (`Clone`, `Push`, `PerformFetch`,
// `PerformPull` with its merge, fast-forward, and rebase paths, `ResetToUpstream`, `RebaseOntoUpstream`,
// `SetupRemote`), of `KIGIT::IsPrivateKeyEncrypted` of common/git/kicad_git_common.cpp, and of `get_repo_name` and
// `updateURLData` of common/dialogs/git/dialog_git_repository.cpp.
//
// KiCad runs libgit2 with its own credential callbacks. Here the `git` program runs, and the credential helper of
// the system answers: an SSH agent, the SSH configuration, or `credential.helper`. A command never prompts.

use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

use super::history::CommitDetails;
use super::three_way::{Clash, Take};
use super::{Git, Repo, VcsError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PullResult {
    Conflict,
    DirtyWorkdir,
    MergeFailed,
    Error,
    Success,
    UpToDate,
    FastForward,
}

impl PullResult {
    pub fn name(self) -> &'static str {
        match self {
            PullResult::Conflict => "conflict",
            PullResult::DirtyWorkdir => "dirty_workdir",
            PullResult::MergeFailed => "merge_failed",
            PullResult::Error => "error",
            PullResult::Success => "success",
            PullResult::UpToDate => "up_to_date",
            PullResult::FastForward => "fast_forward",
        }
    }

    pub fn is_success(self) -> bool {
        matches!(self, PullResult::Success | PullResult::UpToDate | PullResult::FastForward)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PullOutcome {
    pub result: PullResult,
    pub message: String,
    pub fetched: Vec<(String, Vec<CommitDetails>)>,
    pub clashes: Vec<(String, Clash)>,
    pub new_errors: Vec<String>,
    pub theirs: Option<String>,
}

impl PullOutcome {
    pub(super) fn new(result: PullResult) -> PullOutcome {
        PullOutcome { result, message: String::new(), fetched: Vec::new(), clashes: Vec::new(), new_errors: Vec::new(), theirs: None }
    }

    pub(super) fn failed(result: PullResult, message: impl Into<String>) -> PullOutcome {
        PullOutcome { message: message.into(), ..PullOutcome::new(result) }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushResult {
    Success,
    NonFastForward,
    Error,
}

impl PushResult {
    pub fn name(self) -> &'static str {
        match self {
            PushResult::Success => "success",
            PushResult::NonFastForward => "non_fast_forward",
            PushResult::Error => "error",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnType {
    Https,
    Ssh,
    Local,
}

impl ConnType {
    pub fn name(self) -> &'static str {
        match self {
            ConnType::Https => "https",
            ConnType::Ssh => "ssh",
            ConnType::Local => "local",
        }
    }

    pub fn from_name(name: &str) -> Option<ConnType> {
        match name {
            "https" => Some(ConnType::Https),
            "ssh" => Some(ConnType::Ssh),
            "local" => Some(ConnType::Local),
            _ => None,
        }
    }
}

pub fn address_conn_type(address: &str) -> ConnType {
    conn_type_where(address, cfg!(windows))
}

pub(super) fn conn_type_where(address: &str, windows: bool) -> ConnType {
    let address = address.trim();
    let colon_first = address.find(':').is_some_and(|colon| address.find('/').is_none_or(|slash| colon < slash));
    let scp_like = colon_first && !(windows && is_drive_path_git_accepts(address));
    match address.split_once("://").map(|(scheme, _)| scheme) {
        Some("https" | "http") => ConnType::Https,
        Some("ssh" | "git+ssh") => ConnType::Ssh,
        Some(_) => ConnType::Local,
        None if address.starts_with("git@") || scp_like => ConnType::Ssh,
        None => ConnType::Local,
    }
}

// Forced by git: Git for Windows reads `x:...` as a path on drive x, not as host x, only when every part of it is a name Windows accepts.
fn is_drive_path_git_accepts(address: &str) -> bool {
    let mut chars = address.chars();
    if chars.next().is_none() || chars.next() != Some(':') {
        return false;
    }
    chars.as_str().split(['/', '\\']).all(|part| {
        let legal = part.chars().all(|c| !matches!(c, '\u{1}'..='\u{1f}' | ':' | '<' | '>' | '"' | '|' | '?' | '*'));
        let bad_end = part.ends_with([' ', '.']) && part != "." && part != "..";
        legal && !bad_end && !starts_with_device_name(part)
    })
}

fn starts_with_device_name(part: &str) -> bool {
    let upper = part.to_ascii_uppercase();
    let numbered = |stem: &str, digits: std::ops::RangeInclusive<char>| upper.strip_prefix(stem).and_then(|rest| rest.strip_prefix(|c| digits.contains(&c)));
    ["AUX", "CONIN$", "CONOUT$", "CON", "NUL", "PRN"]
        .iter()
        .filter_map(|name| upper.strip_prefix(name))
        .chain(numbered("COM", '1'..='9'))
        .chain(numbered("LPT", '0'..='9'))
        .any(|rest| matches!(rest.trim_start_matches(' ').chars().next(), None | Some('.' | ':')))
}

pub fn remote_url(url: &str, username: &str, conn_type: ConnType) -> String {
    match conn_type {
        ConnType::Ssh => {
            let prefix = if !url.contains('@') && !username.is_empty() { format!("{username}@") } else { String::new() };
            if let Some(rest) = url.strip_prefix("ssh://") {
                format!("ssh://{prefix}{rest}")
            } else if url.contains(':') {
                format!("{prefix}{url}")
            } else {
                format!("ssh://{prefix}{url}")
            }
        }
        ConnType::Https => {
            let scheme = if url.starts_with("https") { "https://" } else { "http://" };
            let bare = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")).unwrap_or(url);
            let user = if username.is_empty() { String::new() } else { format!("{username}@") };
            format!("{scheme}{user}{bare}")
        }
        ConnType::Local => url.to_string(),
    }
}

pub fn is_private_key_encrypted(key_text: &str) -> bool {
    let lines: Vec<&str> = key_text.split('\n').collect();
    if lines.is_empty() || !lines[0].contains("PRIVATE KEY") {
        return false;
    }
    if lines[0].contains("ENCRYPTED") {
        return true;
    }
    for line in &lines[1..] {
        if line.trim().is_empty() {
            break;
        }
        if line.starts_with("Proc-Type:") && line.contains("ENCRYPTED") {
            return true;
        }
    }
    if !lines[0].contains("OPENSSH PRIVATE KEY") {
        return false;
    }
    let body: String = lines[1..].iter().take_while(|line| !line.starts_with("-----")).copied().collect();
    let Some(raw) = base64_decode(&body) else { return false };
    const MAGIC: &[u8] = b"openssh-key-v1\0";
    if raw.len() < MAGIC.len() + 4 || &raw[..MAGIC.len()] != MAGIC {
        return false;
    }
    let at = MAGIC.len();
    let name_length = u32::from_be_bytes([raw[at], raw[at + 1], raw[at + 2], raw[at + 3]]) as usize;
    if name_length == 0 || raw.len() < at + 4 + name_length {
        return false;
    }
    &raw[at + 4..at + 4 + name_length] != b"none"
}

fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut bits, mut count) = (0u32, 0);
    for byte in text.bytes().filter(|byte| !byte.is_ascii_whitespace()) {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => return None,
        };
        bits = bits << 6 | u32::from(value);
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
            bits &= (1 << count) - 1;
        }
    }
    Some(out)
}

fn text_of(error: &VcsError) -> String {
    match error {
        VcsError::Git { message, .. } => message.clone(),
        other => other.to_string(),
    }
}

const NETWORK_ENV: [(&str, &str); 1] = [("GIT_SSH_COMMAND", "ssh -o BatchMode=yes -o ConnectTimeout=10")];
const NETWORK_CONFIG: [&str; 4] = ["-c", "http.lowSpeedLimit=1", "-c", "http.lowSpeedTime=30"];

fn network(git: &Git, args: &[&str], limit: Duration) -> Result<String, VcsError> {
    network_as(git, args, limit, None)
}

fn network_as(git: &Git, args: &[&str], limit: Duration, typed: Option<(String, String)>) -> Result<String, VcsError> {
    let login = match typed {
        Some((user, secret)) => Some(super::secrets::login_helper(user, secret)),
        None => super::secrets::address_of(git, args).and_then(|url| super::secrets::login_arguments(&url)),
    };
    let mut full: Vec<&str> = NETWORK_CONFIG.to_vec();
    if let Some((config, _)) = &login {
        full.extend(config.iter().map(String::as_str));
    }
    full.extend(args);
    let key_login = super::secrets::address_of(git, args).and_then(|url| super::ssh::ssh_environment(&url));
    let mut env: Vec<(&str, &str)> = if std::env::var_os("GIT_SSH_COMMAND").is_some() { Vec::new() } else { NETWORK_ENV.to_vec() };
    if let Some((_, variables)) = &login {
        env.extend(variables.iter().map(|(name, value)| (name.as_str(), value.as_str())));
    }
    if let Some(variables) = &key_login {
        env.retain(|(name, _)| *name != "GIT_SSH_COMMAND");
        env.extend(variables.iter().map(|(name, value)| (name.as_str(), value.as_str())));
    }
    let forbidden = crate::offline::network_is_forbidden();
    if forbidden {
        env.push(("GIT_ALLOW_PROTOCOL", "file"));
    }
    let result = git.run_with(&full, &env, b"", Some(limit));
    if forbidden && matches!(&result, Err(VcsError::Git { message, .. }) if message.contains("not allowed")) {
        crate::offline::record_refusal(&format!("git {}", args.join(" ")));
    }
    result
}

pub fn repository_name(address: &str) -> String {
    static WEB_SUFFIX: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"(/-)?/(tree|blob|commits?|raw|releases|tags|branches|pulls|pull|issues|merge_requests|wiki|actions)/.*$").expect("a valid pattern"));
    let mut address = WEB_SUFFIX.replace_all(address, "").into_owned();
    while address.ends_with('/') {
        address.pop();
    }
    if let Some(stripped) = address.strip_suffix(".git") {
        address.truncate(stripped.len());
    }
    match address.rfind('/') {
        Some(last_slash) => address[last_slash + 1..].to_string(),
        None => address,
    }
}

pub fn clone_repository(url: &str, path: &Path, limit: Duration, login: Option<(String, String)>) -> Result<(), String> {
    let path = &std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    std::fs::create_dir_all(path).map_err(|_| format!("Could not create directory '{}'", path.display()))?;
    let target = path.to_string_lossy();
    network_as(&Git::new(path), &["clone", "--", url, &target], limit, login).map(drop).map_err(|error| format!("Could not clone repository '{url}' : {}", text_of(&error)))
}

impl Repo {
    fn is_dirty(&self) -> bool {
        self.git().output(&["diff", "--quiet"]).is_ok_and(|output| output.status.code() == Some(1))
    }

    fn default_signature(&self) -> bool {
        let user = self.user_config();
        user.name.as_deref().is_some_and(|name| !name.is_empty()) && user.email.as_deref().is_some_and(|email| !email.is_empty())
    }

    pub fn setup_remote(&self, url: &str) -> Result<(), String> {
        if url.is_empty() {
            return Ok(());
        }
        let exists = self.git().succeeds(&["remote", "get-url", "origin"]);
        let args = if exists { ["remote", "set-url", "origin", url] } else { ["remote", "add", "origin", url] };
        self.git().run(&args).map(drop).map_err(|error| format!("Failed to set up remote: {}", text_of(&error)))
    }

    fn remote_exists(&self, name: &str) -> bool {
        self.git().succeeds(&["remote", "get-url", name])
    }

    pub fn fetch(&self, limit: Duration) -> Result<(), String> {
        let remote = self.remote_name_or_default();
        if !self.remote_exists(&remote) {
            return Err(format!("Could not lookup remote '{remote}'"));
        }
        network(self.git(), &["fetch", &remote], limit).map(drop).map_err(|error| format!("Could not fetch data from remote '{remote}': {}", text_of(&error)))
    }

    fn fetch_head_merge(&self) -> Option<String> {
        let path = self.git().try_run(&["rev-parse", "--git-path", "FETCH_HEAD"])?;
        let text = std::fs::read_to_string(self.workdir().join(path.trim())).ok()?;
        text.lines().filter(|line| !line.contains("\tnot-for-merge\t")).filter_map(|line| line.split('\t').next()).next_back().map(str::to_string)
    }

    pub fn pull(&self, limit: Duration) -> PullOutcome {
        self.pull_taking(limit, &Take::default())
    }

    pub fn pull_taking(&self, limit: Duration, take: &Take) -> PullOutcome {
        if let Err(message) = self.fetch(limit) {
            return PullOutcome::failed(PullResult::Error, message);
        }
        let mut target = self.fetch_head_merge();
        if target.is_none()
            && let Some(branch) = self.git().try_run(&["symbolic-ref", "-q", "--short", "HEAD"])
        {
            let branch = branch.trim();
            let remote = self.remote_name_or_default();
            if let Some(oid) = self.git().try_run(&["rev-parse", "--verify", "-q", &format!("refs/remotes/{remote}/{branch}")]) {
                let _ = self.git().run(&["branch", &format!("--set-upstream-to={remote}/{branch}"), branch]);
                target = Some(oid.trim().to_string());
            }
        }
        let Some(target) = target else {
            return PullOutcome::failed(PullResult::Error, "Nothing to pull: the remote has no branch matching the current local branch.");
        };
        if self.git().head_is_unborn() {
            return PullOutcome::failed(PullResult::MergeFailed, "Invalid HEAD.  Cannot merge.");
        }
        if self.git().succeeds(&["merge-base", "--is-ancestor", &target, "HEAD"]) {
            return PullOutcome::new(PullResult::UpToDate);
        }
        if self.git().succeeds(&["merge-base", "--is-ancestor", "HEAD", &target]) {
            return self.fast_forward();
        }
        let rebase = self.git().try_run(&["config", "--type=bool", "--get", "pull.rebase"]).is_some_and(|value| value.trim() == "true");
        if rebase { self.handle_rebase(&target) } else { self.handle_merge(&target, take) }
    }

    fn fast_forward(&self) -> PullOutcome {
        let Some(branch) = self.git().try_run(&["symbolic-ref", "-q", "HEAD"]) else {
            return PullOutcome::failed(PullResult::Error, "Could not get repository head");
        };
        let branch = branch.trim().to_string();
        let short = branch.strip_prefix("refs/heads/").unwrap_or(&branch).to_string();
        let tracking = format!("refs/remotes/{}/{short}", self.remote_name());
        let Some(oid) = self.git().try_run(&["rev-parse", "--verify", "-q", &tracking]) else {
            return PullOutcome::failed(PullResult::Error, format!("Could not get reference OID for reference '{tracking}'"));
        };
        if self.git().run(&["merge", "--ff-only", "--quiet", oid.trim()]).is_err() {
            return PullOutcome::failed(PullResult::Error, "Failed to perform checkout operation.");
        }
        let commits = self.log(&branch, 1_000_000).unwrap_or_default();
        PullOutcome { fetched: vec![(branch, commits)], ..PullOutcome::new(PullResult::FastForward) }
    }

    fn handle_merge(&self, target: &str, take: &Take) -> PullOutcome {
        if self.git().succeeds(&["rev-parse", "--verify", "-q", "MERGE_HEAD"]) {
            return PullOutcome::failed(PullResult::DirtyWorkdir, "Cannot merge: another merge is not finished. Commit or cancel it before pulling.");
        }
        if self.is_dirty() {
            return PullOutcome::failed(PullResult::DirtyWorkdir, "Cannot merge: you have unstaged changes. Please commit or stash them before pulling.");
        }
        if !self.default_signature() {
            return PullOutcome::failed(PullResult::MergeFailed, "Could not create a commit signature.  Set user.name and user.email in your git configuration.");
        }
        let branch = self.current_branch_name();
        let message = format!("Merge remote-tracking branch into {branch}");
        if let Some(outcome) = self.merge_with_designs(target, &message, take) {
            return outcome;
        }
        let merged = self.git().run(&["-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null", "merge", "--no-ff", "--no-edit", "-m", &message, target]);
        match merged {
            Ok(_) => PullOutcome::new(PullResult::Success),
            Err(error) => {
                if self.git().succeeds(&["rev-parse", "--verify", "-q", "MERGE_HEAD"]) {
                    let _ = self.git().run(&["reset", "--hard", "HEAD"]);
                    let _ = self.git().run(&["merge", "--abort"]);
                    PullOutcome::new(PullResult::Conflict)
                } else {
                    PullOutcome::failed(PullResult::MergeFailed, format!("Merge failed: {}", text_of(&error)))
                }
            }
        }
    }

    fn rebase_onto(&self, onto: &str) -> PullOutcome {
        if !self.default_signature() {
            return PullOutcome::failed(PullResult::Error, "Could not create a commit signature.  Set user.name and user.email in your git configuration.");
        }
        let rebased = self.git().run_with(
            &["-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null", "rebase", onto],
            &[("GIT_EDITOR", "true"), ("GIT_SEQUENCE_EDITOR", "true")],
            b"",
            None,
        );
        match rebased {
            Ok(_) => PullOutcome::new(PullResult::Success),
            Err(error) => {
                let unmerged = self.git().try_run(&["diff", "--name-only", "--diff-filter=U"]).is_some_and(|names| !names.trim().is_empty());
                let _ = self.git().run(&["rebase", "--abort"]);
                if unmerged {
                    PullOutcome::failed(PullResult::Conflict, "The rebase ran into conflicts.  This is best resolved from a git command line.")
                } else {
                    PullOutcome::failed(PullResult::Error, format!("Rebase failed: {}", text_of(&error)))
                }
            }
        }
    }

    fn handle_rebase(&self, onto: &str) -> PullOutcome {
        if self.is_dirty() {
            return PullOutcome::failed(PullResult::DirtyWorkdir, "Cannot pull with rebase: you have unstaged changes. Please commit or stash them before pulling.");
        }
        self.rebase_onto(onto)
    }

    fn upstream_ref(&self) -> Option<String> {
        let branch = self.git().try_run(&["symbolic-ref", "-q", "--short", "HEAD"])?;
        let name = format!("refs/remotes/{}/{}", self.remote_name_or_default(), branch.trim());
        self.git().succeeds(&["rev-parse", "--verify", "-q", &name]).then_some(name)
    }

    pub fn reset_to_upstream(&self) -> Result<(), String> {
        let Some(upstream) = self.upstream_ref() else { return Err("Could not find the matching remote branch.".to_string()) };
        self.git().run(&["reset", "--hard", &upstream]).map(drop).map_err(|error| format!("Could not reset to the remote branch: {}", text_of(&error)))
    }

    pub fn rebase_onto_upstream(&self) -> PullOutcome {
        if self.is_dirty() {
            return PullOutcome::failed(PullResult::DirtyWorkdir, "Cannot rebase: you have unstaged changes.  Please commit or stash them first.");
        }
        match self.upstream_ref() {
            Some(upstream) => self.rebase_onto(&upstream),
            None => PullOutcome::failed(PullResult::Error, "Could not find the matching remote branch."),
        }
    }

    fn tracking_of_head(&self) -> Option<String> {
        let branch = self.git().try_run(&["symbolic-ref", "-q", "--short", "HEAD"])?;
        Some(format!("refs/remotes/{}/{}", self.remote_name_or_default(), branch.trim()))
    }

    pub fn replaceable(&self, limit: Duration) -> Option<String> {
        self.fetch(limit).ok()?;
        let tip = self.git().try_run(&["rev-parse", "--verify", "-q", &self.tracking_of_head()?])?.trim().to_string();
        self.holds_only_rewritten(&tip).then_some(tip)
    }

    fn holds_only_rewritten(&self, tip: &str) -> bool {
        let lines = |args: &[&str]| self.git().try_run(args).map(|text| text.lines().map(str::to_string).collect::<Vec<_>>());
        let reflog = |name: &str| lines(&["log", "-g", "--no-show-signature", "--format=%H %gs", name, "--"]);
        let Some(mut dropped) = lines(&["rev-list", tip, "^HEAD", "--"]).map(HashSet::<String>::from_iter) else { return false };
        let (Some(local), Some(remote)) = (reflog("HEAD"), self.tracking_of_head().and_then(|name| reflog(&name))) else { return false };
        let made: HashSet<&str> = local.iter().filter_map(|line| line.split_once(' ')).filter(|(_, action)| makes_a_commit(action)).map(|(commit, _)| commit).collect();
        if dropped.is_empty() || !dropped.iter().all(|commit| made.contains(commit.as_str())) {
            return false;
        }
        let seen: Vec<(&str, &str)> = remote.iter().filter_map(|line| line.split_once(' ')).collect();
        for (at, (new, action)) in seen.iter().enumerate() {
            if *action != "update by push" {
                continue;
            }
            let before = seen.get(at + 1).map(|(old, _)| format!("^{old}"));
            let mut args = vec!["rev-list", new];
            args.extend(before.as_deref());
            args.push("--");
            for commit in lines(&args).unwrap_or_default() {
                dropped.remove(&commit);
            }
            if dropped.is_empty() {
                return true;
            }
        }
        false
    }

    pub fn push(&self, replace: Option<&str>, limit: Duration) -> (PushResult, String) {
        let remote = self.remote_name_or_default();
        if !self.remote_exists(&remote) {
            return (PushResult::Error, format!("Could not lookup remote '{remote}'"));
        }
        if self.git().head_is_unborn() {
            return (PushResult::Error, "Could not get repository head".to_string());
        }
        let head = self.git().try_run(&["symbolic-ref", "-q", "HEAD"]).map_or_else(|| "HEAD".to_string(), |name| name.trim().to_string());
        let lease = match replace {
            Some(tip) if tip.bytes().all(|byte| byte.is_ascii_hexdigit()) && self.holds_only_rewritten(tip) => Some(format!("--force-with-lease={head}:{tip}")),
            Some(_) => return (PushResult::NonFastForward, "Could not push to remote: a forced push would remove commits that are not old versions of yours. Pull first.".to_string()),
            None => None,
        };
        let mut args = vec!["push"];
        args.extend(lease.as_deref());
        args.extend([remote.as_str(), head.as_str()]);
        if let Err(error) = network(self.git(), &args, limit) {
            let message = text_of(&error);
            let lower = message.to_lowercase();
            let refused = ["non-fast-forward", "fetch first", "non-fastforwardable", "would not be", "stale info"];
            let result = if refused.iter().any(|sign| lower.contains(sign)) { PushResult::NonFastForward } else { PushResult::Error };
            return (result, format!("Could not push to remote: {message}"));
        }
        if let Some(branch) = head.strip_prefix("refs/heads/")
            && self.git().try_run(&["rev-parse", "--verify", "-q", "@{upstream}"]).is_none()
        {
            let _ = self.git().run(&["branch", &format!("--set-upstream-to={remote}/{branch}"), branch]);
        }
        (PushResult::Success, String::new())
    }
}

fn makes_a_commit(action: &str) -> bool {
    let made = ["commit", "cherry-pick:", "revert:", "rebase (pick)", "rebase (reword)", "rebase (edit)", "rebase (squash)", "rebase (fixup)", "rebase (continue)"];
    !action.to_lowercase().contains("fast-forward") && (made.iter().any(|start| action.starts_with(start)) || (action.starts_with("merge ") && action.contains("Merge made by")))
}
