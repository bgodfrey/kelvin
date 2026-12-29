// Port of KiCad 10.0.8 common/text_eval/text_eval_vcs.cpp (TEXT_EVAL_VCS). KiCad reads the repository with libgit2;
// this port runs the `git` program for the same queries.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::command_line::without_a_window;

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let output = without_a_window(&mut Command::new("git")).arg("-C").arg(dir).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let mut text = String::from_utf8(output.stdout).ok()?;
    while text.ends_with('\n') || text.ends_with('\r') {
        text.pop();
    }
    Some(text)
}

fn open_repo(context: &Path, path: &str) -> Option<PathBuf> {
    let effective = if path.is_empty() || path == "." { context.to_path_buf() } else { PathBuf::from(path) };
    if !effective.exists() {
        return None;
    }
    Some(match effective.parent() {
        _ if effective.is_dir() => effective.clone(),
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    })
}

fn git_dirs(dir: &Path) -> Option<(PathBuf, PathBuf)> {
    let dir = std::fs::canonicalize(dir).ok()?;
    for ancestor in dir.ancestors() {
        let dot_git = ancestor.join(".git");
        let git_dir = if dot_git.is_dir() {
            dot_git
        } else if let Ok(link) = std::fs::read_to_string(&dot_git) {
            ancestor.join(link.strip_prefix("gitdir:")?.trim())
        } else {
            continue;
        };
        let common = match std::fs::read_to_string(git_dir.join("commondir")) {
            Ok(common) => git_dir.join(common.trim()),
            Err(_) => git_dir.clone(),
        };
        return Some((git_dir, common));
    }
    None
}

fn head_oid(dir: &Path) -> Option<String> {
    let (git_dir, common) = git_dirs(dir)?;
    let mut target = std::fs::read_to_string(git_dir.join("HEAD")).ok()?.trim().to_string();
    for _ in 0..5 {
        let Some(name) = target.strip_prefix("ref:").map(str::trim) else {
            return (target.len() == 40 && target.chars().all(|c| c.is_ascii_hexdigit())).then_some(target);
        };
        let loose = [&git_dir, &common].iter().find_map(|base| std::fs::read_to_string(base.join(name)).ok());
        target = match loose {
            Some(value) => value.trim().to_string(),
            None => {
                let packed = std::fs::read_to_string(common.join("packed-refs")).ok()?;
                packed.lines().find_map(|line| line.strip_suffix(name).and_then(|oid| oid.strip_suffix(' ')).map(str::to_string))?
            }
        };
    }
    None
}

fn file_commit(repo: &Path, path: &str) -> Option<String> {
    let head = head_oid(repo)?;
    if path.is_empty() || path == "." {
        return Some(head);
    }
    let commits = git(repo, &["rev-list", &head])?;
    let commits: Vec<&str> = commits.lines().collect();
    let entries = batch_check(repo, commits.iter().map(|commit| format!("{commit}:{path}")))?;
    let mut result = None;
    let mut first_blob: Option<&str> = None;
    for (commit, entry) in commits.iter().zip(&entries) {
        match (entry, first_blob) {
            (Some(blob), None) => {
                first_blob = Some(blob);
                result = Some(commit.to_string());
            }
            (Some(blob), Some(first)) if blob != first => break,
            (Some(_), Some(_)) => result = Some(commit.to_string()),
            (None, Some(_)) => break,
            (None, None) => {}
        }
    }
    result
}

fn batch_check(repo: &Path, names: impl Iterator<Item = String>) -> Option<Vec<Option<String>>> {
    let mut child = without_a_window(&mut Command::new("git"))
        .arg("-C")
        .arg(repo)
        .args(["cat-file", "--batch-check=%(objectname)"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut input = String::new();
    for name in names {
        input.push_str(&name);
        input.push('\n');
    }
    child.stdin.take()?.write_all(input.as_bytes()).ok()?;
    let output = child.wait_with_output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    Some(text.lines().map(|line| if line.ends_with(" missing") { None } else { Some(line.to_string()) }).collect())
}

fn describe(context: &Path, pattern: &str, any_tags: bool) -> (String, i32) {
    let Some(repo) = open_repo(context, ".") else { return (String::new(), 0) };
    let pattern = if pattern.is_empty() { "*" } else { pattern };
    let format = "--format=%(refname:strip=2)%00%(objecttype)%00%(objectname)%00%(*objectname)";
    let Some(tags) = git(&repo, &["for-each-ref", format, &format!("refs/tags/{pattern}")]) else { return (String::new(), 0) };
    let mut commit_to_tag: HashMap<String, String> = HashMap::new();
    for line in tags.lines() {
        let fields: Vec<&str> = line.split('\0').collect();
        let [name, kind, object, peeled] = fields[..] else { continue };
        match kind {
            "tag" => {
                commit_to_tag.insert(peeled.to_string(), name.to_string());
            }
            "commit" if any_tags => {
                commit_to_tag.insert(object.to_string(), name.to_string());
            }
            _ => {}
        }
    }
    let Some(walk) = git(&repo, &["rev-list", "--date-order", "HEAD"]) else { return (String::new(), 0) };
    for (distance, commit) in walk.lines().enumerate() {
        if let Some(tag) = commit_to_tag.get(commit) {
            return (tag.clone(), distance as i32);
        }
    }
    (String::new(), 0)
}

pub fn current_hash(project_file: &Path, short: bool) -> String {
    let dir = project_file.parent().unwrap_or(Path::new("."));
    match head_oid(dir) {
        Some(oid) if short => oid[..8].to_string(),
        Some(oid) => oid,
        None => "no hash".to_string(),
    }
}

pub fn commit_hash(context: &Path, path: &str, length: i32) -> String {
    let Some(oid) = open_repo(context, path).and_then(|repo| file_commit(&repo, path)) else { return String::new() };
    let length = length.clamp(4, 40) as usize;
    oid[..length.min(oid.len())].to_string()
}

pub fn nearest_tag(context: &Path, pattern: &str, any_tags: bool) -> String {
    describe(context, pattern, any_tags).0
}

pub fn distance_from_tag(context: &Path, pattern: &str, any_tags: bool) -> i32 {
    describe(context, pattern, any_tags).1
}

pub fn is_dirty(context: &Path, include_untracked: bool) -> bool {
    let Some(repo) = open_repo(context, ".") else { return false };
    let args: &[&str] = if include_untracked {
        &["status", "--porcelain", "--untracked-files=normal", "--ignore-submodules=none"]
    } else {
        &["status", "--porcelain", "--untracked-files=no", "--ignore-submodules=all"]
    };
    git(&repo, args).is_some_and(|status| !status.is_empty())
}

pub fn signature(context: &Path, path: &str, committer: bool, email: bool) -> String {
    let Some(repo) = open_repo(context, path) else { return String::new() };
    let Some(oid) = file_commit(&repo, path) else { return String::new() };
    let format = match (committer, email) {
        (false, false) => "--format=%an",
        (false, true) => "--format=%ae",
        (true, false) => "--format=%cn",
        (true, true) => "--format=%ce",
    };
    git(&repo, &["show", "-s", format, &oid]).unwrap_or_default()
}

pub fn branch(context: &Path) -> String {
    open_repo(context, ".").and_then(|repo| git(&repo, &["symbolic-ref", "--short", "-q", "HEAD"])).unwrap_or_default()
}

pub fn commit_timestamp(context: &Path, path: &str) -> i64 {
    let Some(repo) = open_repo(context, path) else { return 0 };
    let Some(oid) = file_commit(&repo, path) else { return 0 };
    git(&repo, &["show", "-s", "--format=%ct", &oid]).and_then(|time| time.parse().ok()).unwrap_or(0)
}
