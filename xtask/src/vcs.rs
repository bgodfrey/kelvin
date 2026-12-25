use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::fs;

use kelvin_engine::vcs::{HistoryConfig, HistoryFileData, HistoryManager, LocalHistory, PullResult, PushResult, Repo, clone_repository, flags, merge_pcb_text};

const LIMIT: Duration = Duration::from_secs(300);
const BASE_TIME: i64 = 1_700_000_000;

type Case = (&'static str, fn(&Path) -> Result<(), String>);

const CASES: &[Case] = &[
    ("status", status),
    ("log", log),
    ("diff", diff),
    ("branches", branches),
    ("commit-and-amend", commit_and_amend),
    ("switch", switch),
    ("revert", revert),
    ("clone", clone),
    ("fetch", fetch),
    ("pull-up-to-date", pull_up_to_date),
    ("pull-fast-forward", pull_fast_forward),
    ("pull-merge", pull_merge),
    ("pull-rebase", pull_rebase),
    ("pull-conflict", pull_conflict),
    ("push", push),
    ("reset-to-upstream", reset_to_upstream),
    ("rebase-onto-upstream", rebase_onto_upstream),
    ("pcb-merge", pcb_merge),
    ("history-snapshot-and-restore", history_snapshot_and_restore),
    ("history-savers", history_savers),
    ("history-size-limit", history_size_limit),
];

pub fn gate() -> ExitCode {
    let root = super::tmp_root().join(super::run_name("vcs-gate"));
    let (mut passed, mut failed) = (0, Vec::new());
    for (name, case) in CASES {
        let dir = root.join(name);
        let _ = fs::remove_dir_all(&dir);
        if let Err(error) = fs::create_dir_all(&dir) {
            failed.push(format!("{name}: {error}"));
            continue;
        }
        let started = Instant::now();
        match case(&dir) {
            Ok(()) => {
                passed += 1;
                println!("ok   {name} ({:.1} s)", started.elapsed().as_secs_f64());
                let _ = fs::remove_dir_all(&dir);
            }
            Err(error) => {
                println!("FAIL {name}: {error}");
                failed.push(format!("{name}: {error}"));
            }
        }
    }
    if failed.is_empty() {
        let _ = fs::remove_dir_all(&root);
    }
    println!("vcs gate: {} cases, {passed} passed, {} failed", CASES.len(), failed.len());
    if failed.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

pub(crate) fn git_with(dir: &Path, args: &[&str], time: Option<i64>) -> Result<String, String> {
    let mut command = Command::new("git");
    command.arg("-C").arg(dir).args(args).env("GIT_TERMINAL_PROMPT", "0").env("GIT_EDITOR", "true");
    for (name, value) in [("NAME", "Gate"), ("EMAIL", "gate@example.com")] {
        command.env(format!("GIT_AUTHOR_{name}"), value).env(format!("GIT_COMMITTER_{name}"), value);
    }
    if let Some(time) = time {
        command.env("GIT_AUTHOR_DATE", format!("{time} +0000")).env("GIT_COMMITTER_DATE", format!("{time} +0000"));
    }
    let output = command.output().map_err(|error| format!("git did not start: {error}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(format!("git {args:?} in {}: {} {}", dir.display(), String::from_utf8_lossy(&output.stdout).trim(), String::from_utf8_lossy(&output.stderr).trim()))
    }
}

pub(crate) fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    git_with(dir, args, None)
}

fn git_refuses(dir: &Path, args: &[&str]) -> Result<String, String> {
    match git(dir, args) {
        Ok(output) => Err(format!("git {args:?} in {} succeeded, and the script expects it to fail: {output}", dir.display())),
        Err(message) => Ok(message),
    }
}

fn write(dir: &Path, name: &str, text: &str) -> Result<(), String> {
    let path = dir.join(name);
    fs::create_dir_all(path.parent().unwrap_or(dir)).map_err(|error| error.to_string())?;
    fs::write(&path, text).map_err(|error| format!("{}: {error}", path.display()))
}

fn commit_at(dir: &Path, message: &str, minute: i64) -> Result<(), String> {
    git(dir, &["add", "-A"])?;
    git_with(dir, &["commit", "-q", "-m", message], Some(BASE_TIME + minute * 60)).map(drop)
}

fn expect<T: PartialEq + std::fmt::Debug>(what: &str, engine: T, reference: T) -> Result<(), String> {
    if engine == reference { Ok(()) } else { Err(format!("{what}: the engine gives {engine:?}, git gives {reference:?}")) }
}

fn check(condition: bool, what: &str) -> Result<(), String> {
    if condition { Ok(()) } else { Err(what.to_string()) }
}

fn init(dir: &Path) -> Result<Repo, String> {
    fs::create_dir_all(dir).map_err(|error| error.to_string())?;
    git(dir, &["init", "-q", "-b", "main"])?;
    configure(dir)?;
    Repo::discover(dir).map_err(|error| error.to_string())
}

fn configure(dir: &Path) -> Result<(), String> {
    for (key, value) in [("core.autocrlf", "false"), ("user.name", "Gate"), ("user.email", "gate@example.com")] {
        git(dir, &["config", key, value])?;
    }
    Ok(())
}

pub(crate) fn path_text(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn state(dir: &Path) -> Result<String, String> {
    let mut text = String::new();
    for args in [&["symbolic-ref", "-q", "HEAD"][..], &["rev-parse", "HEAD^{tree}"], &["ls-files", "-s"], &["status", "--porcelain"]] {
        text.push_str(&git(dir, args).unwrap_or_default());
        text.push('\u{1f}');
    }
    let mut files = BTreeMap::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(current) = pending.pop() {
        for entry in fs::read_dir(&current).map_err(|error| error.to_string())?.flatten() {
            let path = entry.path();
            if entry.file_name() == ".git" {
                continue;
            }
            if path.is_dir() {
                pending.push(path);
            } else {
                files.insert(path_text(path.strip_prefix(dir).unwrap_or(&path)), fs::read_to_string(&path).unwrap_or_default());
            }
        }
    }
    Ok(format!("{text}{files:?}"))
}

fn head(dir: &Path) -> Result<String, String> {
    git(dir, &["rev-parse", "HEAD"]).map(|hash| hash.trim().to_string())
}

fn porcelain_flags(dir: &Path) -> Result<BTreeMap<String, u32>, String> {
    let mut expected: BTreeMap<String, u32> = git(dir, &["ls-files"])?.lines().map(|path| (path.to_string(), 0)).collect();
    let output = git(dir, &["status", "--porcelain=v1", "-z", "-uall", "--no-renames"])?;
    for record in output.split('\0').filter(|record| record.len() > 3) {
        let (xy, path) = record.split_at(2);
        let bytes = xy.as_bytes();
        let bits = if ["DD", "AU", "UD", "UA", "DU", "AA", "UU"].contains(&xy) {
            flags::CONFLICTED
        } else if xy == "??" {
            flags::WT_NEW
        } else {
            let index = match bytes[0] {
                b'A' => flags::INDEX_NEW,
                b'M' => flags::INDEX_MODIFIED,
                b'D' => flags::INDEX_DELETED,
                b'T' => flags::INDEX_TYPECHANGE,
                _ => 0,
            };
            let worktree = match bytes[1] {
                b'M' => flags::WT_MODIFIED,
                b'D' => flags::WT_DELETED,
                b'T' => flags::WT_TYPECHANGE,
                _ => 0,
            };
            index | worktree
        };
        expected.insert(path.trim_start().to_string(), bits);
    }
    Ok(expected)
}

fn status(dir: &Path) -> Result<(), String> {
    let repo = init(dir)?;
    write(dir, ".gitignore", "ignored.txt\n")?;
    for name in ["keep", "modified", "staged", "both", "deleted", "staged_deleted", "conflict"] {
        write(dir, &format!("{name}.txt"), "base\n")?;
    }
    commit_at(dir, "base", 0)?;
    git(dir, &["checkout", "-q", "-b", "topic"])?;
    write(dir, "conflict.txt", "topic\n")?;
    commit_at(dir, "topic", 1)?;
    git(dir, &["checkout", "-q", "main"])?;
    write(dir, "conflict.txt", "main\n")?;
    commit_at(dir, "main", 2)?;
    git_refuses(dir, &["merge", "topic"])?;
    write(dir, "modified.txt", "changed\n")?;
    write(dir, "staged.txt", "changed\n")?;
    git(dir, &["add", "staged.txt"])?;
    write(dir, "both.txt", "first\n")?;
    git(dir, &["add", "both.txt"])?;
    write(dir, "both.txt", "second\n")?;
    fs::remove_file(dir.join("deleted.txt")).map_err(|error| error.to_string())?;
    git(dir, &["rm", "-q", "staged_deleted.txt"])?;
    write(dir, "added.txt", "new\n")?;
    git(dir, &["add", "added.txt"])?;
    write(dir, "untracked.txt", "new\n")?;
    write(dir, "ignored.txt", "ignored\n")?;
    let listed: BTreeMap<String, u32> = repo.file_status("").map_err(|error| error.to_string())?.into_iter().map(|(path, file)| (path, file.flags)).collect();
    expect("the status bits of every file", listed, porcelain_flags(dir)?)?;
    expect("has_changed_files", repo.has_changed_files(), true)?;
    expect("the branch name", repo.current_branch_name(), "main".to_string())
}

fn log(dir: &Path) -> Result<(), String> {
    let repo = init(dir)?;
    for minute in 0..6 {
        write(dir, "a.txt", &format!("{minute}\n"))?;
        commit_at(dir, &format!("commit {minute}\n\nbody {minute}"), minute)?;
    }
    let reference: Vec<(String, String, i64)> = git(dir, &["log", "-n", "4", "--format=%H%x1f%s%x1f%at"])?
        .lines()
        .map(|line| {
            let fields: Vec<&str> = line.split('\u{1f}').collect();
            (fields[0].to_string(), fields[1].to_string(), fields[2].parse().unwrap_or_default())
        })
        .collect();
    let engine: Vec<(String, String, i64)> = repo.log("HEAD", 4).map_err(|error| error.to_string())?.into_iter().map(|commit| (commit.sha, commit.first_line, commit.date)).collect();
    expect("the log of HEAD", engine, reference)
}

fn name_status(dir: &Path, args: &[&str]) -> Result<Vec<(String, String)>, String> {
    let mut full = vec!["diff", "--name-status", "-z", "--no-renames"];
    full.extend(args);
    let output = git(dir, &full)?;
    let fields: Vec<&str> = output.split('\0').filter(|field| !field.is_empty()).collect();
    Ok(fields.chunks_exact(2).map(|pair| (pair[1].to_string(), pair[0].to_string())).collect())
}

fn diff(dir: &Path) -> Result<(), String> {
    let repo = init(dir)?;
    for name in ["a", "b", "c"] {
        write(dir, &format!("{name}.txt"), "one\n")?;
    }
    commit_at(dir, "one", 0)?;
    write(dir, "a.txt", "two\n")?;
    commit_at(dir, "two", 1)?;
    write(dir, "a.txt", "three\nmore\n")?;
    write(dir, "b.txt", "staged\n")?;
    git(dir, &["add", "b.txt"])?;
    fs::remove_file(dir.join("c.txt")).map_err(|error| error.to_string())?;
    let cases: [(Option<&str>, Option<&str>, bool, &[&str]); 4] = [(None, None, false, &[]), (None, None, true, &["--cached"]), (Some("HEAD~1"), Some("HEAD"), false, &["HEAD~1", "HEAD"]), (Some("HEAD~1"), None, false, &["HEAD~1"])];
    for (from, to, staged, reference) in cases {
        let (files, patch) = repo.diff(from, to, staged, &[]).map_err(|error| error.to_string())?;
        expect(&format!("the changed files of {reference:?}"), files, name_status(dir, reference)?)?;
        let mut args = vec!["diff", "--no-renames", "--no-ext-diff", "--no-color"];
        args.extend(reference);
        expect(&format!("the patch of {reference:?}"), patch, git(dir, &args)?)?;
    }
    Ok(())
}

fn branches(dir: &Path) -> Result<(), String> {
    let repo = init(dir)?;
    write(dir, "a.txt", "a\n")?;
    commit_at(dir, "base", 0)?;
    for (index, name) in ["older", "newest", "middle"].iter().enumerate() {
        git(dir, &["checkout", "-q", "-b", name, "main"])?;
        write(dir, "a.txt", name)?;
        commit_at(dir, name, [10, 30, 20][index])?;
    }
    git(dir, &["checkout", "-q", "middle"])?;
    let mut reference: Vec<String> = git(dir, &["for-each-ref", "--sort=-committerdate", "--format=%(refname:short)", "refs/heads"])?.lines().map(str::to_owned).collect();
    reference.retain(|name| name != "middle");
    reference.insert(0, "middle".to_string());
    expect("the branch menu", repo.branch_names(), reference)
}

fn commit_and_amend(dir: &Path) -> Result<(), String> {
    let repo = init(dir)?;
    write(dir, "a.txt", "a\n")?;
    commit_at(dir, "base", 0)?;
    write(dir, "b.txt", "b\n")?;
    repo.commit(&["b.txt".to_string()], "title\nbody line", "Writer", "writer@example.com").map_err(|error| error.to_string())?;
    let raw = git(dir, &["cat-file", "commit", "HEAD"])?;
    expect("the stored message", raw.split_once("\n\n").map(|(_, message)| message), Some("title\nbody line"))?;
    check(raw.contains("author Writer <writer@example.com>"), "the author line is missing")?;
    expect("the tree of the commit", git(dir, &["rev-parse", "HEAD^{tree}"])?, git(dir, &["write-tree"])?)?;
    expect("the status after the commit", git(dir, &["status", "--porcelain"])?, String::new())?;
    let parent = git(dir, &["rev-parse", "HEAD^"])?;
    repo.amend(&[], "amended", "Writer", "writer@example.com").map_err(|error| error.to_string())?;
    expect("the parent after an amend", git(dir, &["rev-parse", "HEAD^"])?, parent)?;
    expect("the commits after an amend", git(dir, &["rev-list", "--count", "HEAD"])?.trim(), "2")?;
    expect("the message after an amend", git(dir, &["log", "-1", "--format=%B"])?.trim(), "amended")
}

fn branched(dir: &Path) -> Result<Repo, String> {
    let repo = init(dir)?;
    write(dir, "x.txt", "main\n")?;
    commit_at(dir, "base", 0)?;
    git(dir, &["checkout", "-q", "-b", "topic"])?;
    write(dir, "x.txt", "topic\n")?;
    write(dir, "y.txt", "topic only\n")?;
    commit_at(dir, "topic", 1)?;
    git(dir, &["checkout", "-q", "main"])?;
    Ok(repo)
}

fn switch(dir: &Path) -> Result<(), String> {
    let engine = branched(&dir.join("engine"))?;
    branched(&dir.join("git"))?;
    engine.switch_to_branch("topic").map_err(|error| error.to_string())?;
    git(&dir.join("git"), &["checkout", "-q", "topic"])?;
    expect("the state after a switch", state(&dir.join("engine"))?, state(&dir.join("git"))?)?;
    engine.switch_to_branch("main").map_err(|error| error.to_string())?;
    git(&dir.join("git"), &["checkout", "-q", "main"])?;
    expect("the state after the switch back", state(&dir.join("engine"))?, state(&dir.join("git"))?)
}

fn revert(dir: &Path) -> Result<(), String> {
    let mut states = Vec::new();
    for side in ["engine", "git"] {
        let path = dir.join(side);
        let repo = init(&path)?;
        write(&path, "a.txt", "a\n")?;
        write(&path, "b.txt", "b\n")?;
        commit_at(&path, "base", 0)?;
        write(&path, "a.txt", "staged\n")?;
        git(&path, &["add", "a.txt"])?;
        write(&path, "a.txt", "worktree\n")?;
        write(&path, "b.txt", "kept\n")?;
        if side == "engine" {
            repo.revert(&["a.txt".to_string()]).map_err(|error| error.to_string())?;
        } else {
            git(&path, &["checkout", "HEAD", "--", "a.txt"])?;
        }
        states.push(state(&path)?);
    }
    expect("the state after a revert", states.remove(0), states.remove(0))
}

fn world(dir: &Path) -> Result<(PathBuf, PathBuf, PathBuf), String> {
    let (origin, work, other) = (dir.join("origin.git"), dir.join("work"), dir.join("other"));
    fs::create_dir_all(dir).map_err(|error| error.to_string())?;
    git(dir, &["init", "-q", "--bare", "-b", "main", "origin.git"])?;
    git(dir, &["clone", "-q", "origin.git", "other"])?;
    configure(&other)?;
    write(&other, "shared.txt", "base\n")?;
    commit_at(&other, "base", 0)?;
    git(&other, &["push", "-q", "-u", "origin", "main"])?;
    git(dir, &["clone", "-q", "origin.git", "work"])?;
    configure(&work)?;
    Ok((origin, work, other))
}

fn push_from_other(other: &Path, name: &str, text: &str, minute: i64) -> Result<(), String> {
    write(other, name, text)?;
    commit_at(other, name, minute)?;
    git(other, &["push", "-q", "origin", "main"]).map(drop)
}

fn clone(dir: &Path) -> Result<(), String> {
    let (origin, _, _) = world(dir)?;
    let url = path_text(&origin);
    clone_repository(&url, &dir.join("deep").join("engine"), LIMIT, None)?;
    git(dir, &["clone", "-q", &url, "plain"])?;
    configure(&dir.join("plain"))?;
    expect("the HEAD of a clone", head(&dir.join("deep").join("engine"))?, head(&dir.join("plain"))?)?;
    expect("the files of a clone", git(&dir.join("deep").join("engine"), &["ls-files", "-s"])?, git(&dir.join("plain"), &["ls-files", "-s"])?)?;
    expect("the branch of a clone", git(&dir.join("deep").join("engine"), &["symbolic-ref", "HEAD"])?, git(&dir.join("plain"), &["symbolic-ref", "HEAD"])?)
}

fn fetch(dir: &Path) -> Result<(), String> {
    let (_, work, other) = world(dir)?;
    let repo = Repo::discover(&work).map_err(|error| error.to_string())?;
    push_from_other(&other, "news.txt", "news\n", 1)?;
    repo.fetch(LIMIT)?;
    expect("origin/main after a fetch", git(&work, &["rev-parse", "origin/main"])?, head(&other)? + "\n")?;
    expect("HEAD after a fetch", head(&work)?, git(&work, &["rev-parse", "main"])?.trim().to_string())
}

fn pull_up_to_date(dir: &Path) -> Result<(), String> {
    let (_, work, _) = world(dir)?;
    let before = head(&work)?;
    let outcome = Repo::discover(&work).map_err(|error| error.to_string())?.pull(LIMIT);
    expect("the pull result", outcome.result, PullResult::UpToDate)?;
    expect("HEAD after a pull without news", head(&work)?, before)
}

fn twins(dir: &Path, local: impl Fn(&Path) -> Result<(), String>, remote: impl Fn(&Path) -> Result<(), String>) -> Result<(PathBuf, PathBuf), String> {
    let mut works = Vec::new();
    for side in ["engine", "git"] {
        let (_, work, other) = world(&dir.join(side))?;
        local(&work)?;
        remote(&other)?;
        works.push(work);
    }
    Ok((works.remove(0), works.remove(0)))
}

fn pull_fast_forward(dir: &Path) -> Result<(), String> {
    let (engine, plain) = twins(dir, |_| Ok(()), |other| push_from_other(other, "news.txt", "news\n", 1))?;
    let outcome = Repo::discover(&engine).map_err(|error| error.to_string())?.pull(LIMIT);
    expect("the pull result", outcome.result, PullResult::FastForward)?;
    git(&plain, &["pull", "-q", "--ff-only"])?;
    expect("the state after a fast-forward", state(&engine)?, state(&plain)?)?;
    expect("the fetched commits", outcome.fetched.first().map(|(branch, commits)| (branch.clone(), commits.len())), Some(("refs/heads/main".to_string(), 2)))
}

fn local_commit(work: &Path) -> Result<(), String> {
    write(work, "local.txt", "local\n")?;
    commit_at(work, "local", 5)
}

fn pull_merge(dir: &Path) -> Result<(), String> {
    let (engine, plain) = twins(dir, local_commit, |other| push_from_other(other, "remote.txt", "remote\n", 6))?;
    let outcome = Repo::discover(&engine).map_err(|error| error.to_string())?.pull(LIMIT);
    expect("the pull result", outcome.result, PullResult::Success)?;
    git(&plain, &["pull", "-q", "--no-rebase", "--no-edit"])?;
    for (what, args) in [("the tree", &["rev-parse", "HEAD^{tree}"][..]), ("the files", &["ls-files", "-s"]), ("the status", &["status", "--porcelain"])] {
        expect(&format!("{what} after a merge pull"), git(&engine, args)?, git(&plain, args)?)?;
    }
    expect("the parents of the merge", git(&engine, &["rev-list", "--parents", "-n", "1", "HEAD"])?.split_whitespace().count(), 3)
}

fn pull_rebase(dir: &Path) -> Result<(), String> {
    let (engine, plain) = twins(dir, local_commit, |other| push_from_other(other, "remote.txt", "remote\n", 6))?;
    for work in [&engine, &plain] {
        git(work, &["config", "pull.rebase", "true"])?;
    }
    expect("the pull result", Repo::discover(&engine).map_err(|error| error.to_string())?.pull(LIMIT).result, PullResult::Success)?;
    git(&plain, &["pull", "-q"])?;
    for (what, args) in [("the tree", &["rev-parse", "HEAD^{tree}"][..]), ("the parent", &["rev-parse", "HEAD^"]), ("the merges", &["rev-list", "--merges", "--count", "HEAD"]), ("the subject", &["log", "-1", "--format=%s"])] {
        expect(&format!("{what} after a rebase pull"), git(&engine, args)?, git(&plain, args)?)?;
    }
    Ok(())
}

fn pull_conflict(dir: &Path) -> Result<(), String> {
    let diverge = |work: &Path| {
        write(work, "shared.txt", "local side\n")?;
        commit_at(work, "local", 5)
    };
    let (engine, plain) = twins(dir, diverge, |other| push_from_other(other, "shared.txt", "remote side\n", 6))?;
    let before = state(&engine)?;
    let outcome = Repo::discover(&engine).map_err(|error| error.to_string())?.pull(LIMIT);
    expect("the pull result", outcome.result, PullResult::Conflict)?;
    let refused = git_refuses(&plain, &["pull", "--no-rebase", "--no-edit"])?;
    check(refused.contains("CONFLICT"), &format!("git does not report a conflict: {refused}"))?;
    expect("the state after a conflicting pull", state(&engine)?, before)
}

fn push(dir: &Path) -> Result<(), String> {
    let mut remotes = Vec::new();
    for side in ["engine", "git"] {
        let (origin, work, _) = world(&dir.join(side))?;
        git(&work, &["checkout", "-q", "-b", "topic"])?;
        write(&work, "topic.txt", "topic\n")?;
        commit_at(&work, "topic", 3)?;
        if side == "engine" {
            let (result, _) = Repo::discover(&work).map_err(|error| error.to_string())?.push(None, LIMIT);
            expect("the result of the first push", result, PushResult::Success)?;
        } else {
            git(&work, &["push", "-q", "-u", "origin", "topic"])?;
        }
        remotes.push((git(&origin, &["rev-parse", "topic"])?, git(&work, &["rev-parse", "--abbrev-ref", "@{upstream}"])?));
    }
    expect("the branch on the remote and its upstream", remotes.remove(0), remotes.remove(0))?;
    let (origin, work, other) = world(&dir.join("rejected"))?;
    let repo = Repo::discover(&work).map_err(|error| error.to_string())?;
    write(&work, "mine.txt", "mine\n")?;
    commit_at(&work, "mine", 4)?;
    push_from_other(&other, "theirs.txt", "theirs\n", 5)?;
    let theirs = git(&origin, &["rev-parse", "main"])?;
    expect("a push that is not a fast-forward", repo.push(None, LIMIT).0, PushResult::NonFastForward)?;
    check(git_refuses(&work, &["push", "-q", "origin", "main"])?.contains("rejected"), "git does not reject the same push")?;
    expect("a forced push over another person's commit", repo.push(Some(theirs.trim()), LIMIT).0, PushResult::NonFastForward)?;
    expect("the remote after both refused pushes", git(&origin, &["rev-parse", "main"])?, theirs)?;
    let (origin, work, _) = world(&dir.join("rewritten"))?;
    let repo = Repo::discover(&work).map_err(|error| error.to_string())?;
    write(&work, "mine.txt", "mine\n")?;
    commit_at(&work, "mine", 4)?;
    expect("the push of the commit to rewrite", repo.push(None, LIMIT).0, PushResult::Success)?;
    let old = head(&work)?;
    git(&work, &["commit", "-q", "--amend", "-m", "mine, rewritten"])?;
    expect("the commit that a forced push may replace", repo.replaceable(LIMIT), Some(old.clone()))?;
    expect("a forced push of a rewrite", repo.push(Some(&old), LIMIT).0, PushResult::Success)?;
    expect("the remote after a forced push", git(&origin, &["rev-parse", "main"])?, git(&work, &["rev-parse", "HEAD"])?)
}

fn reset_to_upstream(dir: &Path) -> Result<(), String> {
    let scribble = |work: &Path| {
        local_commit(work)?;
        write(work, "shared.txt", "scribble\n")
    };
    let (engine, plain) = twins(dir, scribble, |other| push_from_other(other, "remote.txt", "remote\n", 6))?;
    for work in [&engine, &plain] {
        git(work, &["fetch", "-q", "origin"])?;
    }
    Repo::discover(&engine).map_err(|error| error.to_string())?.reset_to_upstream()?;
    git(&plain, &["reset", "-q", "--hard", "origin/main"])?;
    expect("the state after a reset to the upstream", state(&engine)?, state(&plain)?)
}

fn rebase_onto_upstream(dir: &Path) -> Result<(), String> {
    let (engine, plain) = twins(dir, local_commit, |other| push_from_other(other, "remote.txt", "remote\n", 6))?;
    for work in [&engine, &plain] {
        git(work, &["fetch", "-q", "origin"])?;
    }
    expect("the rebase result", Repo::discover(&engine).map_err(|error| error.to_string())?.rebase_onto_upstream().result, PullResult::Success)?;
    git(&plain, &["rebase", "-q", "origin/main"])?;
    for (what, args) in [("the tree", &["rev-parse", "HEAD^{tree}"][..]), ("the parent", &["rev-parse", "HEAD^"]), ("the files", &["ls-files", "-s"])] {
        expect(&format!("{what} after a rebase"), git(&engine, args)?, git(&plain, args)?)?;
    }
    Ok(())
}

fn board_item(number: u32, end: i32) -> String {
    format!("(gr_line (start 0 0) (end {end} 0) (stroke (width 0.1) (type default)) (layer \"F.SilkS\") (uuid \"00000000-0000-4000-8000-{number:012}\"))\n")
}

fn board(items: &[(u32, i32)]) -> String {
    let items: String = items.iter().map(|(number, end)| board_item(*number, *end)).collect();
    format!(
        "(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6) (legacy_teardrops no)) \
         (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (5 \"F.SilkS\" user \"F.Silkscreen\") (7 \"B.SilkS\" user \"B.Silkscreen\") \
         (25 \"Edge.Cuts\" user)) (setup (pad_to_mask_clearance 0)) {items} (embedded_fonts no))\n"
    )
}

fn pcb_merge(dir: &Path) -> Result<(), String> {
    let repo = init(dir)?;
    write(dir, "b.kicad_pcb", &board(&[(1, 10), (2, 10), (3, 10), (4, 10)]))?;
    commit_at(dir, "ancestor", 0)?;
    git(dir, &["checkout", "-q", "-b", "theirs"])?;
    write(dir, "b.kicad_pcb", &board(&[(1, 12), (2, 12), (4, 10)]))?;
    commit_at(dir, "theirs", 1)?;
    git(dir, &["checkout", "-q", "main"])?;
    write(dir, "b.kicad_pcb", &board(&[(1, 11), (3, 11), (4, 10)]))?;
    commit_at(dir, "ours", 2)?;
    git_refuses(dir, &["merge", "theirs"])?;
    check(git(dir, &["ls-files", "-u"])?.lines().count() == 3, "git did not leave the three stages of the board")?;
    let merge = repo.pcb_merge("b.kicad_pcb").map_err(|error| error.to_string())?;
    let ids = |set: &BTreeSet<kelvin_engine::kiid::Kiid>| set.iter().map(ToString::to_string).collect::<Vec<_>>();
    let id = |number: u32| format!("00000000-0000-4000-8000-{number:012}");
    expect("modified by both", ids(&merge.both_modified), vec![id(1)])?;
    expect("modified by them, deleted by us", ids(&merge.they_modified_we_deleted), vec![id(2)])?;
    expect("modified by us, deleted by them", ids(&merge.we_modified_they_deleted), vec![id(3)])?;
    let text = merge_pcb_text(&board(&[(1, 10), (2, 10)]), &board(&[(1, 10)]), &board(&[(1, 10), (2, 12)])).map_err(|error| error.to_string())?;
    expect("the walk that stops with the shorter set", text.both_modified.len() + text.we_modified_they_deleted.len() + text.they_modified_we_deleted.len(), 0)
}

fn project(dir: &Path) -> Result<(), String> {
    write(dir, "board.kicad_pro", "{}\n")?;
    write(dir, "board.kicad_sch", "(kicad_sch)\n")?;
    write(dir, "notes.txt", "not a KiCad file\n")?;
    write(dir, "sym-lib-table", "(sym_lib_table)\n")
}

fn history_git(project: &Path, args: &[&str]) -> Result<String, String> {
    let git_dir = path_text(&project.join(".history").join(".git"));
    let work_tree = path_text(project);
    let mut full = vec!["--git-dir", git_dir.as_str(), "--work-tree", work_tree.as_str()];
    full.extend(args);
    git(project, &full)
}

fn history_snapshot_and_restore(dir: &Path) -> Result<(), String> {
    project(dir)?;
    let history = LocalHistory::new(dir);
    check(history.commit_full_project_snapshot("Manual"), "the first snapshot was not committed")?;
    expect("the files of a snapshot", history_git(dir, &["ls-tree", "-r", "--name-only", "HEAD"])?.lines().map(str::to_owned).collect::<Vec<_>>(), vec!["board.kicad_pro".to_string(), "board.kicad_sch".to_string(), "sym-lib-table".to_string()])?;
    let first = history.head_hash();
    expect("the hash of HEAD", history_git(dir, &["rev-parse", "HEAD"])?.trim().to_string(), first.clone())?;
    write(dir, "board.kicad_sch", "(kicad_sch changed)\n")?;
    check(history.commit_full_project_snapshot("Second"), "the second snapshot was not committed")?;
    check(!history.commit_full_project_snapshot("Again"), "a snapshot without a change was committed")?;
    history.restore_commit(&first)?;
    expect("a restored file", fs::read_to_string(dir.join("board.kicad_sch")).map_err(|error| error.to_string())?, history_git(dir, &["show", &format!("{first}:board.kicad_sch")])?)?;
    check(fs::read_dir(dir).map_err(|error| error.to_string())?.flatten().any(|entry| entry.file_name().to_string_lossy().starts_with("_restore_backup_")), "the restore left no backup of the replaced file")?;
    check(history_git(dir, &["tag", "--list", "Save_project_*"])?.contains("Save_project_1"), "the restore did not tag the result")
}

fn history_savers(dir: &Path) -> Result<(), String> {
    project(dir)?;
    let text = Arc::new(Mutex::new("(kicad_pcb v1)\n".to_string()));
    let mut manager = HistoryManager::new(LocalHistory::with_config(dir, HistoryConfig::default()));
    let source = text.clone();
    manager.register_saver(1, Box::new(move |_, files| files.push(HistoryFileData { relative_path: "sub/board.kicad_pcb".to_string(), content: source.lock().unwrap().clone().into_bytes(), ..Default::default() })), Default::default());
    check(manager.run_registered_savers_and_commit("Autosave", ""), "the autosave did not start")?;
    manager.wait_for_pending_save();
    *text.lock().unwrap() = "(kicad_pcb v2)\n".to_string();
    check(manager.run_registered_savers_and_commit("Saved", "pcb"), "the manual save did not run")?;
    expect("the commits of two saves", history_git(dir, &["rev-list", "--count", "HEAD"])?.trim().to_string(), "2".to_string())?;
    expect("the saved file", history_git(dir, &["show", "HEAD:sub/board.kicad_pcb"])?, "(kicad_pcb v2)\n".to_string())?;
    expect("the tag of the manual save", history_git(dir, &["rev-parse", "Save_pcb_1"])?, history_git(dir, &["rev-parse", "HEAD"])?)
}

fn noise(seed: u64) -> String {
    let mut state = seed;
    (0..200_000)
        .map(|_| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            char::from_digit((state >> 60) as u32, 16).unwrap_or('0')
        })
        .collect()
}

fn history_size_limit(dir: &Path) -> Result<(), String> {
    project(dir)?;
    let history = LocalHistory::new(dir);
    for index in 0..6 {
        write(dir, "board.kicad_pcb", &noise(index + 1))?;
        check(history.commit_full_project_snapshot(&format!("snap {index}")), "a snapshot was not committed")?;
        if index == 1 {
            check(history.tag_save("pcb"), "the save was not tagged")?;
        }
    }
    let head_tree = history_git(dir, &["rev-parse", "HEAD^{tree}"])?;
    let tagged_tree = history_git(dir, &["rev-parse", "Save_pcb_1^{tree}"])?;
    check(history.enforce_size_limit(400_000), "the size limit was not enforced")?;
    expect("the commits that stay", history_git(dir, &["rev-list", "--count", "HEAD"])?.trim(), "2")?;
    expect("the tree of HEAD", history_git(dir, &["rev-parse", "HEAD^{tree}"])?, head_tree)?;
    expect("the tree of the tagged commit", history_git(dir, &["rev-parse", "Save_pcb_1^{tree}"])?, tagged_tree)?;
    history_git(dir, &["fsck", "--strict"]).map(drop)
}
