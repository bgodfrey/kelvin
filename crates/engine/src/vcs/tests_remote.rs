use std::path::Path;
use std::time::{Duration, Instant};

use super::tests::{Temp, git_in, repository, tracked, write};
use super::remote::conn_type_where;
use super::*;

const LIMIT: Duration = Duration::from_secs(300);

fn head(dir: &Path) -> String {
    git_in(dir, &["rev-parse", "HEAD"]).trim().to_string()
}

fn commit_file(dir: &Path, name: &str, text: &str, message: &str) {
    write(dir, name, text);
    git_in(dir, &["add", name]);
    git_in(dir, &["commit", "-q", "-m", message]);
}

fn diverged(temp: &Temp) -> (Repo, std::path::PathBuf, std::path::PathBuf) {
    let (repo, work, other) = tracked(temp);
    commit_file(&work, "local.txt", "local change\n", "local");
    commit_file(&other, "remote.txt", "remote change\n", "remote");
    git_in(&other, &["push", "-q", "origin", "main"]);
    (repo, work, other)
}

const OPENSSH_ENCRYPTED: &str = "-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEAAAAACmFlczI1Ni1jdHIAAAAGYmNyeXB0AAAAGAAAABAxS2G8mY\n+85LKkVcFtJi1GAAAAGAAAAAEAAAAzAAAAC3NzaC1lZDI1NTE5AAAAIKB0oSTjiyvxC+qh\ncJ2zEnPDzZWArHcl90v2Se1SkmoGAAAAkKKrIYipMtR+JUEsuoYSmnfD0b/ng57Fq2uj25\noHDRqrDyPKS0xqQJa9+IQvPeM+E3G1fAGvsOYTQXsLJzXuQDiLX3vceEuN9AmJkA9Naea4\nqAPy8CTlBx/ktdd4YgnYXBETi6Ab1f/h7LAVlLJTOc9Ta9HilKzO8Vl5p3EUS1PWkfGGqe\nQLo1/ryfJjC3ZZbA==\n-----END OPENSSH PRIVATE KEY-----\n";
const OPENSSH_PLAIN: &str = "-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAAMwAAAAtzc2gtZW\nQyNTUxOQAAACD4Xd9qfxjO+vpBXO94Otoa0kg/p5H8kMYhN6eFe7v8MgAAAIjYZhWO2GYV\njgAAAAtzc2gtZWQyNTUxOQAAACD4Xd9qfxjO+vpBXO94Otoa0kg/p5H8kMYhN6eFe7v8Mg\nAAAEBNlyz61Kiufy1a3WO6i2I7vB+7W2iQc8R81H0qrBheSfhd32p/GM76+kFc73g62hrS\nSD+nkfyQxiE3p4V7u/wyAAAAAXQBAgME\n-----END OPENSSH PRIVATE KEY-----\n";
const OPENSSH_TRUNCATED: &str = "-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1r\n-----END OPENSSH PRIVATE KEY-----\n";
const PEM_ENCRYPTED: &str = "-----BEGIN EC PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\nDEK-Info: AES-128-CBC,10297828DB5031A5C22276D18E077B61\n\nrHfBqMZtByvcsRb7zgNtkSjhFgnRY3jpyyagjM8jxNoEDRaSSHNSugON80psxytE\nHBTGShcJbDXOC7EER7QZOTjM/d+3DB+FEL4EwnJxgnVfWN/5p9hP3CoJLgeItkQV\n-----END EC PRIVATE KEY-----\n";
const PEM_PLAIN: &str = "-----BEGIN EC PRIVATE KEY-----\nMIIBaAIBAQQgGuajOowPzHaTJKkj1W+RQS0p87K8bEkZbgbw5pmVArmggfowgfcC\nAQEwLAYHKoZIzj0BAQIhAP////8AAAABAAAAAAAAAAAAAAAA////////////////\n-----END EC PRIVATE KEY-----\n";
const PKCS8_ENCRYPTED: &str = "-----BEGIN ENCRYPTED PRIVATE KEY-----\nMIIBzzBJBgkqhkiG9w0BBQ0wPDAbBgkqhkiG9w0BBQwwDgQImaRUWsA/SFECAggA\n-----END ENCRYPTED PRIVATE KEY-----\n";

#[test]
fn private_keys_are_encrypted_as_the_qa_vectors_of_kicad_say() {
    assert!(is_private_key_encrypted(OPENSSH_ENCRYPTED));
    assert!(!is_private_key_encrypted(OPENSSH_PLAIN));
    assert!(!is_private_key_encrypted(OPENSSH_TRUNCATED));
    assert!(is_private_key_encrypted(PEM_ENCRYPTED));
    assert!(!is_private_key_encrypted(PEM_PLAIN));
    assert!(is_private_key_encrypted(PKCS8_ENCRYPTED));
    assert!(!is_private_key_encrypted(""));
    assert!(!is_private_key_encrypted("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIKB0 t\n"));
}

#[test]
fn connection_types_and_remote_addresses_follow_kicad() {
    for (address, kind) in [
        ("https://example.com/a/b", ConnType::Https),
        ("http://example.com/a/b", ConnType::Https),
        (" https://example.com/a/b ", ConnType::Https),
        ("ssh://git@example.com/a/b", ConnType::Ssh),
        ("git+ssh://example.com/a/b", ConnType::Ssh),
        ("git@example.com:a/b", ConnType::Ssh),
        ("example.com:a/b.git", ConnType::Ssh),
        ("ada@example.com:a/b", ConnType::Ssh),
        ("/home/ada/board", ConnType::Local),
        ("/home/ada/board.git", ConnType::Local),
        ("ada@host:repo", ConnType::Ssh),
        ("ada@host:repo.git", ConnType::Ssh),
        ("git@host:repo", ConnType::Ssh),
        ("ssh://host/repo", ConnType::Ssh),
        ("git+ssh://host/repo", ConnType::Ssh),
        ("git+https://example.com/a/b", ConnType::Local),
        ("file:///home/ada/remote.git", ConnType::Local),
        ("../remote.git", ConnType::Local),
        ("example.com/a/b.git", ConnType::Local),
    ] {
        assert_eq!(address_conn_type(address), kind, "{address}");
    }
    use ConnType::{Local, Ssh};
    for (address, on_windows, elsewhere) in [
        ("D:/remotes/board", Local, Ssh),
        ("d:./a/../b", Local, Ssh),
        ("d:console/lpt/com0/aux_1", Local, Ssh),
        (r"d:a\prn  .x", Ssh, Ssh),
        ("d:what?", Ssh, Ssh),
        ("d:com1", Ssh, Ssh),
        ("d:lpt0/x", Ssh, Ssh),
        ("d:trailing./x", Ssh, Ssh),
        ("dd:board", Ssh, Ssh),
        ("/home/a:b", Local, Local),
    ] {
        assert_eq!(conn_type_where(address, true), on_windows, "{address} on Windows");
        assert_eq!(conn_type_where(address, false), elsewhere, "{address} elsewhere");
        assert_eq!(address_conn_type(address), if cfg!(windows) { on_windows } else { elsewhere }, "{address}");
    }
    assert_eq!(remote_url("https://example.com/a/b", "ada", ConnType::Https), "https://ada@example.com/a/b");
    assert_eq!(remote_url("example.com/a/b", "", ConnType::Https), "http://example.com/a/b");
    assert_eq!(remote_url("example.com/a/b", "ada", ConnType::Ssh), "ssh://ada@example.com/a/b");
    assert_eq!(remote_url("git@example.com:a/b.git", "ada", ConnType::Ssh), "git@example.com:a/b.git");
    assert_eq!(remote_url("example.com:a/b.git", "ada", ConnType::Ssh), "ada@example.com:a/b.git");
    assert_eq!(remote_url("ssh://example.com/a/b", "ada", ConnType::Ssh), "ssh://ada@example.com/a/b");
    assert_eq!(remote_url("D:/remotes/board", "ada", ConnType::Local), "D:/remotes/board");
}

#[test]
fn setup_remote_creates_then_updates_origin() {
    let temp = Temp::new();
    let repo = repository(temp.path(), &[("a.txt", "a\n")]);
    repo.setup_remote("").unwrap();
    assert_eq!(git_in(temp.path(), &["remote"]), "");
    repo.setup_remote("D:/remotes/one").unwrap();
    assert_eq!(git_in(temp.path(), &["remote", "get-url", "origin"]).trim(), "D:/remotes/one");
    assert_eq!(git_in(temp.path(), &["config", "remote.origin.fetch"]).trim(), "+refs/heads/*:refs/remotes/origin/*");
    repo.setup_remote("D:/remotes/two").unwrap();
    assert_eq!(git_in(temp.path(), &["remote"]).trim(), "origin");
    assert_eq!(git_in(temp.path(), &["remote", "get-url", "origin"]).trim(), "D:/remotes/two");
}

#[test]
fn a_pull_fast_forwards_and_lists_the_branch() {
    let temp = Temp::new();
    let (repo, work, other) = tracked(&temp);
    commit_file(&other, "remote.txt", "remote change\n", "remote");
    git_in(&other, &["push", "-q", "origin", "main"]);
    let outcome = repo.pull(LIMIT);
    assert_eq!(outcome.result, PullResult::FastForward);
    assert_eq!(head(&work), head(&other));
    assert_eq!(std::fs::read_to_string(work.join("remote.txt")).unwrap(), "remote change\n");
    assert_eq!(outcome.fetched.len(), 1);
    let (branch, commits) = &outcome.fetched[0];
    assert_eq!(branch, "refs/heads/main");
    let plain: Vec<String> = git_in(&work, &["log", "--format=%H"]).lines().map(str::to_string).collect();
    assert_eq!(commits.iter().map(|commit| commit.sha.clone()).collect::<Vec<_>>(), plain);
    assert_eq!(commits[0].first_line, "remote");
}

#[test]
fn a_pull_merges_diverged_branches() {
    let temp = Temp::new();
    let (repo, work, other) = diverged(&temp);
    let local = head(&work);
    let outcome = repo.pull(LIMIT);
    assert_eq!(outcome.result, PullResult::Success);
    let parents = git_in(&work, &["rev-list", "--parents", "-n", "1", "HEAD"]);
    assert_eq!(parents.split_whitespace().count(), 3);
    assert!(parents.contains(&local) && parents.contains(&head(&other)));
    assert_eq!(git_in(&work, &["log", "-1", "--format=%s"]).trim(), "Merge remote-tracking branch into main");
    assert_eq!(std::fs::read_to_string(work.join("remote.txt")).unwrap(), "remote change\n");
    assert_eq!(std::fs::read_to_string(work.join("local.txt")).unwrap(), "local change\n");
}

#[test]
fn a_conflicting_pull_leaves_the_repository_as_it_was() {
    let temp = Temp::new();
    let (repo, work, other) = tracked(&temp);
    commit_file(&work, "shared.txt", "local side\n", "local");
    commit_file(&other, "shared.txt", "remote side\n", "remote");
    git_in(&other, &["push", "-q", "origin", "main"]);
    let local = head(&work);
    assert_eq!(repo.pull(LIMIT).result, PullResult::Conflict);
    assert_eq!(head(&work), local);
    assert_eq!(git_in(&work, &["status", "--porcelain"]), "");
    assert_eq!(std::fs::read_to_string(work.join("shared.txt")).unwrap(), "local side\n");
    assert!(!work.join(".git").join("MERGE_HEAD").exists());
}

#[test]
fn a_merge_with_unstaged_changes_is_refused() {
    let temp = Temp::new();
    let (repo, work, _) = diverged(&temp);
    write(&work, "shared.txt", "unstaged\n");
    let outcome = repo.pull(LIMIT);
    assert_eq!(outcome.result, PullResult::DirtyWorkdir);
    assert_eq!(outcome.message, "Cannot merge: you have unstaged changes. Please commit or stash them before pulling.");
}

#[test]
fn a_pull_rebases_when_the_configuration_asks() {
    let temp = Temp::new();
    let (repo, work, other) = diverged(&temp);
    git_in(&work, &["config", "pull.rebase", "true"]);
    assert_eq!(repo.pull(LIMIT).result, PullResult::Success);
    assert_eq!(git_in(&work, &["rev-list", "--merges", "--count", "HEAD"]).trim(), "0");
    assert_eq!(git_in(&work, &["rev-parse", "HEAD^"]).trim(), head(&other));
    assert_eq!(git_in(&work, &["log", "-1", "--format=%s"]).trim(), "local");
}

#[test]
fn rebasing_onto_the_upstream_replays_local_commits_or_restores_on_conflict() {
    let temp = Temp::new();
    let (repo, work, other) = diverged(&temp);
    git_in(&work, &["fetch", "-q", "origin"]);
    assert_eq!(repo.rebase_onto_upstream().result, PullResult::Success);
    assert_eq!(git_in(&work, &["rev-parse", "HEAD^"]).trim(), head(&other));
    let conflict = Temp::new();
    let (repo, work, other) = tracked(&conflict);
    commit_file(&work, "shared.txt", "local side\n", "local");
    commit_file(&other, "shared.txt", "remote side\n", "remote");
    git_in(&other, &["push", "-q", "origin", "main"]);
    git_in(&work, &["fetch", "-q", "origin"]);
    let local = head(&work);
    let outcome = repo.rebase_onto_upstream();
    assert_eq!(outcome.result, PullResult::Conflict);
    assert_eq!(head(&work), local);
    assert_eq!(git_in(&work, &["status", "--porcelain"]), "");
    assert!(!work.join(".git").join("rebase-merge").exists());
}

#[test]
fn a_reset_to_the_upstream_discards_local_work() {
    let temp = Temp::new();
    let (repo, work, other) = diverged(&temp);
    write(&work, "shared.txt", "scribble\n");
    git_in(&work, &["fetch", "-q", "origin"]);
    repo.reset_to_upstream().unwrap();
    assert_eq!(head(&work), head(&other));
    assert_eq!(git_in(&work, &["status", "--porcelain"]), "");
    assert_eq!(std::fs::read_to_string(work.join("shared.txt")).unwrap(), "s\n");
    let alone = Temp::new();
    let repo = repository(alone.path(), &[("a.txt", "a\n")]);
    assert_eq!(repo.reset_to_upstream(), Err("Could not find the matching remote branch.".to_string()));
}

#[test]
fn a_forced_push_replaces_only_the_old_versions_of_your_own_commits() {
    let temp = Temp::new();
    let (repo, work, other) = tracked(&temp);
    let bare = temp.path().join("remote.git");
    commit_file(&work, "local.txt", "local change\n", "mine");
    assert_eq!(repo.push(None, LIMIT), (PushResult::Success, String::new()));
    git_in(&other, &["pull", "-q", "--ff-only"]);
    commit_file(&other, "remote.txt", "remote change\n", "theirs");
    git_in(&other, &["push", "-q", "origin", "main"]);
    let theirs = head(&other);

    git_in(&work, &["commit", "-q", "--amend", "-m", "mine, rewritten"]);
    assert_eq!(repo.push(None, LIMIT).0, PushResult::NonFastForward);
    assert_eq!(repo.replaceable(LIMIT), None);
    assert_eq!(repo.push(Some(&theirs), LIMIT).0, PushResult::NonFastForward);
    assert_eq!(head(&bare), theirs);
    assert_eq!(repo.pull(LIMIT).result, PullResult::Success);
    assert_eq!(repo.push(None, LIMIT).0, PushResult::Success);
    git_in(&bare, &["merge-base", "--is-ancestor", &theirs, "main"]);
    git_in(&bare, &["merge-base", "--is-ancestor", &head(&work), "main"]);

    git_in(&other, &["pull", "-q", "--ff-only"]);
    git_in(&other, &["switch", "-q", "-c", "side"]);
    commit_file(&other, "side.txt", "their side branch\n", "side");
    git_in(&other, &["push", "-q", "origin", "side"]);
    git_in(&work, &["fetch", "-q", "origin"]);
    let before = head(&work);
    git_in(&work, &["merge", "-q", "--ff-only", "origin/side"]);
    assert_eq!(repo.push(None, LIMIT).0, PushResult::Success);
    git_in(&work, &["reset", "-q", "--hard", &before]);
    assert_eq!(repo.replaceable(LIMIT), None);

    git_in(&work, &["pull", "-q", "--ff-only"]);
    commit_file(&work, "local.txt", "pushed, then amended\n", "draft");
    assert_eq!(repo.push(None, LIMIT).0, PushResult::Success);
    let old = head(&work);
    git_in(&work, &["commit", "-q", "--amend", "-m", "final"]);
    assert_eq!(repo.push(None, LIMIT).0, PushResult::NonFastForward);
    assert_eq!(repo.replaceable(LIMIT), Some(old.clone()));

    git_in(&other, &["switch", "-q", "main"]);
    git_in(&other, &["pull", "-q", "--ff-only"]);
    commit_file(&other, "remote.txt", "arrives after the check\n", "late");
    git_in(&other, &["push", "-q", "origin", "main"]);
    let (result, message) = repo.push(Some(&old), LIMIT);
    assert_eq!(result, PushResult::NonFastForward, "{message}");
    assert_eq!(head(&bare), head(&other));

    git_in(&other, &["reset", "-q", "--hard", &old]);
    git_in(&other, &["push", "-q", "--force", "origin", "main"]);
    assert_eq!(repo.push(Some(&old), LIMIT), (PushResult::Success, String::new()));
    assert_eq!(head(&bare), head(&work));
}

#[test]
fn the_first_push_of_a_branch_sets_its_upstream() {
    let temp = Temp::new();
    let (repo, work, _) = tracked(&temp);
    repo.create_branch("topic").unwrap();
    repo.switch_to_branch("topic").unwrap();
    commit_file(&work, "topic.txt", "t\n", "topic");
    let upstream = || repo.git().try_run(&["rev-parse", "--abbrev-ref", "@{upstream}"]).map(|name| name.trim().to_string());
    assert_eq!(upstream(), None);
    assert_eq!(repo.push(None, LIMIT).0, PushResult::Success);
    assert_eq!(upstream(), Some("origin/topic".to_string()));
    assert_eq!(git_in(&temp.path().join("remote.git"), &["rev-parse", "topic"]).trim(), head(&work));
}

#[test]
fn the_clone_command_returns_the_name_and_the_projects_of_the_repository() {
    let temp = Temp::new();
    let (_, work, _) = tracked(&temp);
    commit_file(&work, "board/board.kicad_pro", "{}
", "a project");
    git_in(&work, &["push", "-q", "origin", "main"]);
    let remote = temp.path().join("remote.git");
    let target = temp.path().join("clone");
    let answer = crate::core::vcs_call(None, "vcs.clone", &serde_json::json!({ "url": remote.to_str().unwrap().replace('\\', "/"), "path": target.to_str().unwrap() })).unwrap();
    assert_eq!(answer["name"], "remote");
    assert_eq!(answer["projects"], serde_json::json!(["board/board.kicad_pro"]));
    assert!(target.join("board").join("board.kicad_pro").is_file());
}

#[test]
fn a_command_that_outlives_its_limit_is_killed() {
    let temp = Temp::new();
    let repo = repository(temp.path(), &[("a.txt", "a\n")]);
    let started = Instant::now();
    let result = repo.git().run_with(&["-c", "alias.slow=!sleep 60", "slow"], &[], b"", Some(Duration::from_millis(500)));
    assert!(result.is_err());
    assert!(started.elapsed() < Duration::from_secs(30), "{:?}", started.elapsed());
}
