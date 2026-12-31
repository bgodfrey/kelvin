use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use super::*;
use crate::import::common::wx_log::WxLog;

pub(super) struct Temp(PathBuf);

impl Temp {
    pub(super) fn new() -> Temp {
        let dir = crate::test_ref::scratch("vcs");
        Temp(dir)
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(super) fn git_in(dir: &Path, args: &[&str]) -> String {
    git_dated(dir, args, "")
}

fn git_dated(dir: &Path, args: &[&str], date: &str) -> String {
    let mut command = Command::new("git");
    command.arg("-C").arg(dir).args(args).env("LC_ALL", "C");
    if !date.is_empty() {
        command.env("GIT_AUTHOR_DATE", date).env("GIT_COMMITTER_DATE", date);
    }
    let output = command.output().expect("git runs");
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8_lossy(&output.stdout).into_owned()
}

pub(super) fn write(dir: &Path, name: &str, text: &str) {
    let path = dir.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

pub(super) fn repository(dir: &Path, files: &[(&str, &str)]) -> Repo {
    git_in(dir, &["init", "-q", "-b", "main"]);
    git_in(dir, &["config", "user.name", "Test Author"]);
    git_in(dir, &["config", "user.email", "author@example.com"]);
    git_in(dir, &["config", "commit.gpgsign", "false"]);
    git_in(dir, &["config", "core.autocrlf", "false"]);
    for (name, text) in files {
        write(dir, name, text);
    }
    if !files.is_empty() {
        git_in(dir, &["add", "-A"]);
        git_dated(dir, &["commit", "-q", "-m", "first"], "2020-01-01T00:00:00Z");
    }
    Repo::discover(dir).unwrap()
}

fn statuses(repo: &Repo, pathspec: &str) -> BTreeMap<String, (GitStatus, u32)> {
    repo.file_status(pathspec).unwrap().into_iter().map(|(path, file)| (path, (file.status, file.flags))).collect()
}

#[test]
fn status_gives_every_file_and_agrees_with_plain_git() {
    let temp = Temp::new();
    let repo = repository(
        temp.path(),
        &[("kept.txt", "kept\n"), ("edited.txt", "v1\n"), ("staged.txt", "v1\n"), ("gone.txt", "gone\n"), ("sub/deep.txt", "deep\n")],
    );
    write(temp.path(), "edited.txt", "v2\n");
    write(temp.path(), "staged.txt", "v2\n");
    git_in(temp.path(), &["add", "staged.txt"]);
    std::fs::remove_file(temp.path().join("gone.txt")).unwrap();
    write(temp.path(), "new_staged.txt", "new\n");
    git_in(temp.path(), &["add", "new_staged.txt"]);
    write(temp.path(), "sub/untracked.txt", "x\n");
    write(temp.path(), "other/untracked_too.txt", "x\n");
    let found = statuses(&repo, "");
    let expect = |path: &str, status: GitStatus, bits: u32| assert_eq!(found[path], (status, bits), "{path}");
    expect("kept.txt", GitStatus::Current, 0);
    expect("sub/deep.txt", GitStatus::Current, 0);
    expect("edited.txt", GitStatus::Modified, flags::WT_MODIFIED);
    expect("staged.txt", GitStatus::Modified, flags::INDEX_MODIFIED);
    expect("gone.txt", GitStatus::Deleted, flags::WT_DELETED);
    expect("new_staged.txt", GitStatus::Added, flags::INDEX_NEW);
    expect("sub/untracked.txt", GitStatus::Added, flags::WT_NEW);
    expect("other/untracked_too.txt", GitStatus::Added, flags::WT_NEW);
    assert_eq!(found.len(), 8);
    let porcelain = git_in(temp.path(), &["status", "--porcelain=v1", "-z", "--untracked-files=all", "--no-renames"]);
    let plain: BTreeSet<String> = porcelain.split('\0').filter(|line| !line.is_empty()).map(|line| line[3..].to_string()).collect();
    let ours: BTreeSet<String> = found.iter().filter(|(_, (status, _))| *status != GitStatus::Current).map(|(path, _)| path.clone()).collect();
    assert_eq!(ours, plain);
    let in_sub = statuses(&repo, "sub/");
    assert_eq!(in_sub.keys().map(String::as_str).collect::<Vec<_>>(), ["sub/deep.txt", "sub/untracked.txt"]);
    assert!(repo.has_changed_files());
}

#[test]
fn a_merge_conflict_is_conflicted() {
    let temp = Temp::new();
    let repo = repository(temp.path(), &[("f.txt", "base\n")]);
    git_in(temp.path(), &["checkout", "-q", "-b", "side"]);
    write(temp.path(), "f.txt", "side\n");
    git_in(temp.path(), &["commit", "-q", "-am", "side"]);
    git_in(temp.path(), &["checkout", "-q", "main"]);
    write(temp.path(), "f.txt", "main\n");
    git_in(temp.path(), &["commit", "-q", "-am", "main"]);
    let _ = Command::new("git").arg("-C").arg(temp.path()).args(["merge", "side"]).output().unwrap();
    assert_eq!(statuses(&repo, "")["f.txt"], (GitStatus::Conflicted, flags::CONFLICTED));
}

#[test]
fn log_agrees_with_plain_git() {
    let temp = Temp::new();
    let repo = repository(temp.path(), &[("a.txt", "a\n")]);
    write(temp.path(), "a.txt", "b\n");
    git_in(temp.path(), &["commit", "-q", "-a", "-m", "second line\n\nbody text"]);
    let commits = repo.log("HEAD", 10).unwrap();
    assert_eq!(commits.len(), 2);
    let hashes: Vec<String> = git_in(temp.path(), &["log", "--format=%H"]).lines().map(str::to_string).collect();
    assert_eq!(commits.iter().map(|commit| commit.sha.clone()).collect::<Vec<_>>(), hashes);
    assert_eq!(commits[0].first_line, "second line");
    assert_eq!(commits[0].author, "Test Author");
    assert_eq!(commits[1].first_line, "first");
    assert_eq!(commits[1].date, 1_577_836_800);
    assert_eq!(commits[1].date_text, "2020-Jan-01 00:00:00");
    assert_eq!(repo.log("HEAD", 1).unwrap().len(), 1);
    assert!(repo.log("--output=x", 1).is_err());
    assert!(repository(Temp::new().path(), &[]).log("HEAD", 5).unwrap().is_empty());
}

#[test]
fn add_and_remove_from_the_index_follow_the_handlers() {
    let temp = Temp::new();
    let repo = repository(temp.path(), &[("tracked.txt", "t\n"), (".gitignore", "ignored.txt\n")]);
    write(temp.path(), "new.txt", "n\n");
    write(temp.path(), "ignored.txt", "i\n");
    std::fs::create_dir_all(temp.path().join("dir")).unwrap();
    let paths: Vec<String> = ["new.txt", "tracked.txt", "ignored.txt", "missing.txt", "dir"].map(String::from).to_vec();
    let change = repo.add_to_index(&paths);
    assert_eq!(change.done, ["new.txt", "ignored.txt"]);
    assert_eq!(change.skipped, ["tracked.txt"]);
    assert_eq!(change.failed, ["missing.txt", "dir"]);
    let staged = git_in(temp.path(), &["ls-files", "--cached"]);
    assert_eq!(staged.lines().collect::<Vec<_>>(), [".gitignore", "ignored.txt", "new.txt", "tracked.txt"]);
    let change = repo.remove_from_index(&["new.txt".to_string(), "nothing.txt".to_string()]);
    assert_eq!((change.done, change.skipped), (vec!["new.txt".to_string()], vec!["nothing.txt".to_string()]));
    assert!(temp.path().join("new.txt").is_file());
    assert!(!git_in(temp.path(), &["ls-files", "--cached"]).contains("new.txt"));
}

#[test]
fn a_commit_keeps_the_message_and_signs_with_the_author() {
    let temp = Temp::new();
    let repo = repository(temp.path(), &[("a.txt", "a\n")]);
    let before = git_in(temp.path(), &["rev-parse", "HEAD"]).trim().to_string();
    write(temp.path(), "a.txt", "changed\n");
    write(temp.path(), "b.txt", "new\n");
    repo.commit(&["a.txt".to_string(), "b.txt".to_string()], "Second\n\nBody without final newline", "Ada", "ada@example.com").unwrap();
    assert_eq!(git_in(temp.path(), &["rev-parse", "HEAD^"]).trim(), before);
    assert_eq!(git_in(temp.path(), &["log", "-1", "--format=%an|%ae|%cn|%ce"]).trim(), "Ada|ada@example.com|Ada|ada@example.com");
    assert_eq!(git_in(temp.path(), &["cat-file", "commit", "HEAD"]).split_once("\n\n").unwrap().1, "Second\n\nBody without final newline");
    assert!(!repo.has_changed_files());
    let unchanged = repo.commit(&["a.txt".to_string()], "nothing new", "Ada", "ada@example.com").unwrap_err();
    assert!(unchanged.0.starts_with("Nothing to commit"), "{unchanged}");
    assert_eq!(git_in(temp.path(), &["rev-list", "--count", "HEAD"]).trim(), "2");
}

#[test]
fn an_amend_follows_the_two_modes_of_kicad() {
    let temp = Temp::new();
    let repo = repository(temp.path(), &[("a.txt", "a\n")]);
    write(temp.path(), "b.txt", "b\n");
    write(temp.path(), "c.txt", "c\n");
    repo.commit(&["b.txt".to_string()], "second", "Ada", "ada@example.com").unwrap();
    let parent = git_in(temp.path(), &["rev-parse", "HEAD^"]);
    let tree_before = git_in(temp.path(), &["rev-parse", "HEAD^{tree}"]);
    repo.amend(&[], "second, reworded", "Bob", "bob@example.com").unwrap();
    assert_eq!(git_in(temp.path(), &["rev-parse", "HEAD^"]), parent);
    assert_eq!(git_in(temp.path(), &["rev-parse", "HEAD^{tree}"]), tree_before);
    assert_eq!(git_in(temp.path(), &["log", "-1", "--format=%s|%an|%cn"]).trim(), "second, reworded|Bob|Bob");
    assert_eq!(git_in(temp.path(), &["rev-list", "--count", "HEAD"]).trim(), "2");
    repo.amend(&["c.txt".to_string()], "only c", "Bob", "bob@example.com").unwrap();
    assert_eq!(git_in(temp.path(), &["ls-tree", "-r", "--name-only", "HEAD"]).lines().collect::<Vec<_>>(), ["a.txt", "c.txt"]);
    std::fs::remove_file(temp.path().join("a.txt")).unwrap();
    repo.amend(&["a.txt".to_string()], "drop a", "Bob", "bob@example.com").unwrap();
    assert_eq!(git_in(temp.path(), &["ls-tree", "-r", "--name-only", "HEAD"]).lines().collect::<Vec<_>>(), Vec::<&str>::new());
    let fresh = Temp::new();
    assert_eq!(repository(fresh.path(), &[]).amend(&[], "x", "a", "b").unwrap_err().0, "Cannot amend: the branch has no commits yet.");
}

#[test]
fn revert_restores_files_from_head() {
    let temp = Temp::new();
    let repo = repository(temp.path(), &[("a.txt", "a\n"), ("b.txt", "b\n")]);
    write(temp.path(), "a.txt", "changed\n");
    write(temp.path(), "b.txt", "changed\n");
    write(temp.path(), "untracked.txt", "u\n");
    repo.revert(&["a.txt".to_string()]).unwrap();
    assert_eq!(std::fs::read_to_string(temp.path().join("a.txt")).unwrap(), "a\n");
    assert_eq!(std::fs::read_to_string(temp.path().join("b.txt")).unwrap(), "changed\n");
    repo.revert(&[]).unwrap();
    assert_eq!(std::fs::read_to_string(temp.path().join("b.txt")).unwrap(), "b\n");
    assert!(temp.path().join("untracked.txt").is_file());
}

#[test]
fn switching_branches_follows_the_cases_of_kicad() {
    let temp = Temp::new();
    let repo = repository(temp.path(), &[("a.txt", "a\n")]);
    repo.create_branch("feature").unwrap();
    assert_eq!(repo.current_branch_name(), "main");
    assert!(repo.create_branch("feature").is_err());
    assert!(repo.branch_exists("feature") && repo.branch_exists("refs/heads/feature") && !repo.branch_exists("nope"));
    repo.switch_to_branch("feature").unwrap();
    assert_eq!(repo.current_branch_name(), "feature");
    git_in(temp.path(), &["tag", "v1"]);
    repo.switch_to_branch("v1").unwrap();
    assert_eq!(repo.current_branch_name(), "HEAD");
    assert!(matches!(repo.switch_to_branch("nope"), Err(SwitchError::BranchNotFound(_))));
    assert!(matches!(repo.switch_to_branch("--all"), Err(SwitchError::BranchNotFound(_))));
    repo.switch_to_branch("main").unwrap();
    write(temp.path(), "a.txt", "main edit\n");
    git_in(temp.path(), &["commit", "-q", "-a", "-m", "main moves on"]);
    write(temp.path(), "a.txt", "dirty\n");
    assert!(matches!(repo.switch_to_branch("feature"), Err(SwitchError::CheckoutFailed(_))));
    assert_eq!(repo.current_branch_name(), "main");
    assert_eq!(std::fs::read_to_string(temp.path().join("a.txt")).unwrap(), "dirty\n");
    git_in(temp.path(), &["checkout", "-q", "--", "a.txt"]);
    repo.switch_to_branch("feature").unwrap();
    assert_eq!(std::fs::read_to_string(temp.path().join("a.txt")).unwrap(), "a\n");
}

#[test]
fn a_remote_branch_gets_a_local_branch_with_an_upstream() {
    let temp = Temp::new();
    let bare = temp.path().join("remote.git");
    std::fs::create_dir_all(&bare).unwrap();
    git_in(&bare, &["init", "-q", "--bare", "-b", "main"]);
    let work = temp.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    let repo = repository(&work, &[("a.txt", "a\n")]);
    git_in(&work, &["remote", "add", "origin", bare.to_str().unwrap()]);
    git_in(&work, &["checkout", "-q", "-b", "topic"]);
    write(&work, "t.txt", "t\n");
    git_in(&work, &["add", "-A"]);
    git_in(&work, &["commit", "-q", "-m", "topic"]);
    git_in(&work, &["push", "-q", "origin", "main", "topic"]);
    git_in(&work, &["checkout", "-q", "main"]);
    git_in(&work, &["branch", "-q", "-D", "topic"]);
    git_in(&work, &["fetch", "-q", "origin"]);
    repo.switch_to_branch("origin/topic").unwrap();
    assert_eq!(repo.current_branch_name(), "topic");
    assert_eq!(git_in(&work, &["rev-parse", "--abbrev-ref", "topic@{upstream}"]).trim(), "origin/topic");
    assert!(work.join("t.txt").is_file());
    assert_eq!(git_in(&work, &["status", "--porcelain"]), "");
}

#[test]
fn initializing_seeds_the_gitignore_once() {
    let temp = Temp::new();
    let project = temp.path().join("new/project");
    assert_eq!(initialize_repository(&project, &mut WxLog::default()).unwrap(), InitResult::Success);
    assert!(is_repository(&project));
    let ignore = std::fs::read_to_string(project.join(".gitignore")).unwrap();
    assert_eq!(ignore, "# KiCad-generated files and directories.\n.history/\n*-backups/\n_autosave-*\nfp-info-cache\n~*.lck\n*.kicad_prl\n");
    assert_eq!(initialize_repository(&project, &mut WxLog::default()).unwrap(), InitResult::AlreadyExists);
    assert_eq!(std::fs::read_to_string(project.join(".gitignore")).unwrap(), ignore);
    let inside = project.join("inner");
    std::fs::create_dir_all(&inside).unwrap();
    assert!(!is_repository(&inside));
    write(&inside, ".gitignore", "build/\n  fp-info-cache  \n# *.kicad_prl\n*.kicad_prl");
    assert_eq!(initialize_repository(&inside, &mut WxLog::default()).unwrap(), InitResult::Success);
    assert_eq!(
        std::fs::read_to_string(inside.join(".gitignore")).unwrap(),
        "build/\n  fp-info-cache  \n# *.kicad_prl\n*.kicad_prl\n.history/\n*-backups/\n_autosave-*\n~*.lck\n"
    );
}

pub(super) fn tracked(temp: &Temp) -> (Repo, PathBuf, PathBuf) {
    let bare = temp.path().join("remote.git");
    std::fs::create_dir_all(&bare).unwrap();
    git_in(&bare, &["init", "-q", "--bare", "-b", "main"]);
    let work = temp.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    let repo = repository(&work, &[("shared.txt", "s\n"), ("local.txt", "l\n"), ("remote.txt", "r\n")]);
    git_in(&work, &["remote", "add", "origin", bare.to_str().unwrap()]);
    git_in(&work, &["push", "-q", "-u", "origin", "main"]);
    let other = temp.path().join("other");
    git_in(temp.path(), &["clone", "-q", "-c", "core.autocrlf=false", bare.to_str().unwrap(), other.to_str().unwrap()]);
    git_in(&other, &["config", "user.name", "Other"]);
    git_in(&other, &["config", "user.email", "other@example.com"]);
    git_in(&other, &["config", "core.autocrlf", "false"]);
    (repo, work, other)
}

#[test]
fn ahead_and_behind_files_come_from_the_upstream_branch() {
    let temp = Temp::new();
    let (repo, work, other) = tracked(&temp);
    assert_eq!(repo.different_files(), DifferentFiles::default());
    assert!(!repo.has_local_commits());
    assert!(repo.has_push_and_pull_remote());
    assert_eq!((repo.remote_name().as_str(), repo.upstream_shorthand().as_str()), ("origin", "origin/main"));
    write(&work, "local.txt", "local change\n");
    git_in(&work, &["commit", "-q", "-a", "-m", "local"]);
    write(&other, "remote.txt", "remote change\n");
    git_in(&other, &["commit", "-q", "-a", "-m", "remote"]);
    git_in(&other, &["push", "-q", "origin", "main"]);
    git_in(&work, &["fetch", "-q", "origin"]);
    let different = repo.different_files();
    assert_eq!(different.ahead.iter().collect::<Vec<_>>(), ["local.txt"]);
    assert_eq!(different.behind.iter().collect::<Vec<_>>(), ["remote.txt"]);
    assert!(repo.has_local_commits());
    let mut files = repo.file_status("").unwrap();
    update_remote_status(&different.ahead, &different.behind, &mut files);
    let states: Vec<(&str, GitStatus)> = files.values().map(|file| (file.path.as_str(), file.status)).collect();
    assert_eq!(states, [("local.txt", GitStatus::Ahead), ("remote.txt", GitStatus::Behind), ("shared.txt", GitStatus::Current)]);
}

#[test]
fn the_diff_lists_files_and_the_patch() {
    let temp = Temp::new();
    let repo = repository(temp.path(), &[("a.txt", "a\n"), ("b.txt", "b\n")]);
    write(temp.path(), "a.txt", "a2\n");
    write(temp.path(), "b.txt", "b2\n");
    git_in(temp.path(), &["add", "b.txt"]);
    let (files, patch) = repo.diff(None, None, false, &[]).unwrap();
    assert_eq!(files, [("a.txt".to_string(), "M".to_string())]);
    assert_eq!(patch, git_in(temp.path(), &["diff", "--no-color"]));
    let (files, patch) = repo.diff(None, None, true, &[]).unwrap();
    assert_eq!(files, [("b.txt".to_string(), "M".to_string())]);
    assert_eq!(patch, git_in(temp.path(), &["diff", "--cached", "--no-color"]));
    let (files, _) = repo.diff(Some("HEAD"), None, false, &[]).unwrap();
    assert_eq!(files.len(), 2);
    let (files, _) = repo.diff(Some("HEAD"), None, false, &["b.txt".to_string()]).unwrap();
    assert_eq!(files, [("b.txt".to_string(), "M".to_string())]);
    git_in(temp.path(), &["commit", "-q", "-a", "-m", "second"]);
    let (files, patch) = repo.diff(Some("HEAD^"), Some("HEAD"), false, &[]).unwrap();
    assert_eq!(files.len(), 2);
    assert_eq!(patch, git_in(temp.path(), &["diff", "--no-color", "HEAD^", "HEAD"]));
    assert!(repo.diff(Some("--output=x"), None, false, &[]).is_err());
}

#[test]
fn commit_candidates_leave_out_lock_backup_and_outside_files() {
    let temp = Temp::new();
    let project = temp.path().join("proj");
    let _repo = repository(temp.path(), &[("outside.txt", "o\n"), ("proj/p.kicad_pro", "{}"), ("proj/b.kicad_pcb", "b\n")]);
    write(&project, "b.kicad_pcb", "changed\n");
    write(&project, "new.kicad_sch", "n\n");
    write(&project, "~new.kicad_sch.lck", "");
    write(&project, "x.kicad_pcb-bak", "");
    write(&project, "foo-bak.kicad_pcb", "");
    write(&project, "proj-backups/old.zip", "");
    write(&project, "p.kicad_prl", "{}");
    write(&project, ".history/README.txt", "h\n");
    git_in(&project.join(".history"), &["init", "-q"]);
    write(temp.path(), "outside.txt", "changed\n");
    let repo_in_project = Repo::discover(&project).unwrap();
    let listed = repo_in_project.commit_candidates("proj", false).unwrap();
    let names: Vec<&str> = listed.iter().map(|(path, _)| path.as_str()).collect();
    assert_eq!(names, ["proj/b.kicad_pcb", "proj/new.kicad_sch", "proj/p.kicad_prl", "proj/x.kicad_pcb-bak"]);
}

#[test]
fn removing_the_repository_deletes_only_the_git_directory_when_asked() {
    let temp = Temp::new();
    repository(temp.path(), &[("a.txt", "a
")]);
    remove_vcs(temp.path(), false).unwrap();
    assert!(temp.path().join(".git").is_dir());
    remove_vcs(temp.path(), true).unwrap();
    assert!(!temp.path().join(".git").exists());
    assert!(temp.path().join("a.txt").is_file());
    assert!(!is_repository(temp.path()));
    assert!(remove_vcs(temp.path(), true).is_err());
    write(temp.path(), ".git", "gitdir: elsewhere\n");
    assert!(remove_vcs(temp.path(), true).is_err());
    assert!(temp.path().join(".git").is_file());
}

#[cfg(unix)]
#[test]
fn programs_named_by_a_project_s_own_git_settings_do_not_run() {
    use std::os::unix::fs::PermissionsExt;
    let temp = Temp::new();
    let ran = temp.path().join("ran");
    let project = temp.path().join("project");
    let program = temp.path().join("program.sh");
    write(temp.path(), "program.sh", &format!("#!/bin/sh\necho \"$1\" >> '{}'\ncat\n", ran.display()));
    std::fs::create_dir_all(&project).unwrap();
    let make_executable = |file: &Path| std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755)).unwrap();
    make_executable(&program);
    let named = |word: &str| format!("'{}' {word}", program.display());
    let submodule = project.join("parts");
    std::fs::create_dir_all(&submodule).unwrap();
    repository(&submodule, &[("part.txt", "one\n")]);
    let repo = repository(&project, &[("a.kicad_pro", "{}\n"), ("a.kicad_pcb", "one\n")]);
    git_in(&submodule, &["config", "core.fsmonitor", &named("monitor")]);
    write(&submodule, "part.txt", "two\n");
    git_in(&submodule, &["config", "diff.w.command", &named("diff")]);
    write(&submodule, ".gitattributes", "part.txt diff=w\n");
    git_in(&project, &["config", "diff.submodule", "diff"]);
    assert_eq!(statuses(&repo, "")["parts"].0, GitStatus::Modified);
    assert!(repo.diff(None, None, false, &[]).unwrap().1.contains("-dirty"));
    assert!(!ran.exists(), "{:?}", std::fs::read_to_string(&ran));
    let plant = |dir: &Path| {
        git_in(dir, &["config", "core.fsmonitor", &named("monitor")]);
        for hook in ["post-index-change", "reference-transaction", "pre-push"] {
            std::fs::copy(&program, dir.join(".git/hooks").join(hook)).unwrap();
            make_executable(&dir.join(".git/hooks").join(hook));
        }
    };
    plant(&project);
    write(&project, "a.kicad_pcb", "two\n");
    assert_eq!(statuses(&repo, "")["a.kicad_pcb"].0, GitStatus::Modified);
    write(&project, "b.kicad_pcb", "new\n");
    assert_eq!(repo.add_to_index(&["b.kicad_pcb".to_owned()]).done, ["b.kicad_pcb"]);
    assert!(!ran.exists(), "{:?}", std::fs::read_to_string(&ran));
    let pushed = Repo::discover(&project).unwrap().git().run(&["push", "origin", "main"]).unwrap_err().to_string();
    assert!(pushed.contains("pre-push hook") && pushed.contains("kelvin.trustedRepository"), "{pushed}");

    assert!(LocalHistory::new(&project).commit_full_project_snapshot("before"));
    let kept = project.join(".history");
    plant(&kept);
    git_in(&kept, &["config", "filter.x=y.clean", &named("clean")]);
    git_in(&kept, &["config", "filter.x=y.required", "true"]);
    for dir in [&project, &kept] {
        write(dir, ".gitattributes", "*.kicad_pcb filter=x=y\n");
    }
    write(&project, "a.kicad_pcb", "three\n");
    assert!(LocalHistory::new(&project).commit_full_project_snapshot("after"));
    assert!(!ran.exists(), "{:?}", std::fs::read_to_string(&ran));

    git_in(&submodule, &["config", "filter.z.clean", &named("clean")]);
    let refused = Repo::discover(&project).unwrap().file_status("").unwrap_err().to_string();
    assert!(refused.contains("filter.z.clean in the submodule parts"), "{refused}");

    git_in(&project, &["config", "filter.x=y.clean", &named("clean")]);
    let refused = Repo::discover(&project).unwrap().file_status("").unwrap_err().to_string();
    assert!(refused.contains("filter.x=y.clean"), "{refused}");
    assert!(!ran.exists(), "{:?}", std::fs::read_to_string(&ran));
}
