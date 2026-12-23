use std::path::{Path, PathBuf};
use std::process::Command;

use super::tests::{Temp, write};
use super::*;

fn project(temp: &Temp) -> PathBuf {
    let dir = temp.path().join("board");
    write(&dir, "board.kicad_pro", "{}\n");
    write(&dir, "board.kicad_sch", "(kicad_sch)\n");
    write(&dir, "notes.txt", "not a KiCad file\n");
    write(&dir, "sym-lib-table", "(sym_lib_table)\n");
    dir
}

pub(super) fn history_git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git").arg("--git-dir").arg(dir.join(".history").join(".git")).arg("--work-tree").arg(dir).args(args).output().unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn snapshot_of(dir: &Path, title: &str) -> bool {
    LocalHistory::new(dir).commit_full_project_snapshot(title)
}

#[test]
fn a_directory_without_a_project_file_gets_no_history() {
    let temp = Temp::new();
    write(temp.path(), "board.kicad_sch", "(kicad_sch)\n");
    let history = LocalHistory::new(temp.path());
    assert!(!history.init());
    assert!(!history.commit_full_project_snapshot("x"));
    assert!(!history.history_exists());
}

#[test]
fn the_first_snapshot_creates_the_history_and_commits_the_kicad_files() {
    let temp = Temp::new();
    let dir = project(&temp);
    assert!(snapshot_of(&dir, "Manual"));
    assert!(dir.join(".history").join(".gitignore").is_file());
    assert!(dir.join(".history").join("README.txt").is_file());
    assert_eq!(history_git(&dir, &["ls-tree", "-r", "--name-only", "HEAD"]).lines().collect::<Vec<_>>(), ["board.kicad_pro", "board.kicad_sch", "sym-lib-table"]);
    assert_eq!(history_git(&dir, &["log", "-1", "--format=%an|%ae"]).trim(), "KiCad|noreply@kicad.org");
    let history = LocalHistory::new(&dir);
    let snapshots = history.snapshots();
    assert_eq!(snapshots.len(), 1);
    assert_eq!(snapshots[0].hash, history.head_hash());
    assert_eq!((snapshots[0].summary.as_str(), snapshots[0].files_changed), ("Manual", 3));
    assert_eq!(snapshots[0].changed_files, ["board.kicad_pro 1/0/0", "board.kicad_sch 1/0/0", "sym-lib-table 1/0/0"]);
    assert_eq!(snapshots[0].hash, history_git(&dir, &["rev-parse", "HEAD"]).trim());
}

#[test]
fn a_snapshot_without_a_change_is_not_committed_and_a_change_counts_its_lines() {
    let temp = Temp::new();
    let dir = project(&temp);
    assert!(snapshot_of(&dir, "first"));
    assert!(!snapshot_of(&dir, "again"));
    write(&dir, "board.kicad_sch", "(kicad_sch changed)\n");
    write(&dir, "board.kicad_pcb", "(kicad_pcb)\n(more)\n");
    assert!(snapshot_of(&dir, "second"));
    let snapshots = LocalHistory::new(&dir).snapshots();
    assert_eq!(snapshots.len(), 2);
    assert_eq!((snapshots[0].summary.as_str(), snapshots[0].files_changed), ("second", 2));
    assert_eq!(snapshots[0].changed_files, ["board.kicad_pcb 2/0/0", "board.kicad_sch 0/0/1"]);
    assert_eq!(history_git(&dir, &["rev-list", "--count", "HEAD"]).trim(), "2");
}

#[test]
fn files_in_a_nested_project_and_in_a_backup_directory_stay_out() {
    let temp = Temp::new();
    let dir = project(&temp);
    write(&dir, "nested/nested.kicad_pro", "{}\n");
    write(&dir, "nested/nested.kicad_sch", "(kicad_sch)\n");
    write(&dir, "board-backups/old.kicad_sch", "(kicad_sch)\n");
    write(&dir, "parts/part.kicad_mod", "(footprint)\n");
    write(&dir, "parts/fp-info-cache", "cache\n");
    assert!(snapshot_of(&dir, "all"));
    let files = history_git(&dir, &["ls-tree", "-r", "--name-only", "HEAD"]);
    assert_eq!(files.lines().collect::<Vec<_>>(), ["board.kicad_pro", "board.kicad_sch", "parts/part.kicad_mod", "sym-lib-table"]);
}

#[cfg(windows)]
#[test]
fn an_interrupted_checkpoint_releases_the_history_lock_on_process_exit() {
    use super::local_history::HistoryLock;
    const CHILD: &str = "KELVIN_TEST_HISTORY_LOCK_DIR";
    if let Some(dir) = std::env::var_os(CHILD) {
        let _guard = HistoryLock::acquire(Path::new(&dir)).unwrap();
        assert!(HistoryLock::acquire(Path::new(&dir)).is_err());
        std::process::exit(43);
    }
    let temp = Temp::new();
    let status = Command::new(std::env::current_exe().unwrap())
        .arg("an_interrupted_checkpoint_releases_the_history_lock_on_process_exit")
        .env(CHILD, temp.path())
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(43));
    let _next = HistoryLock::acquire(temp.path()).expect("the next session must be able to read the draft immediately");
}

#[test]
fn a_history_being_swapped_can_be_renamed_and_keeps_other_writers_out() {
    use super::local_history::HistoryLock;
    let temp = Temp::new();
    let history = temp.path().join(".history");
    std::fs::create_dir_all(&history).unwrap();
    let guard = HistoryLock::acquire(&history).unwrap().into_swap_guard(&history).unwrap();
    assert!(HistoryLock::acquire(&history).is_err(), "a writer got in during the swap");
    let moved = temp.path().join(".history_old");
    crate::fs_retry::rename(&history, &moved).expect("no handle is open inside the history");
    crate::fs_retry::rename(&moved, &history).unwrap();
    drop(guard);
    drop(HistoryLock::acquire(&history).expect("the released guard must not block"));
    #[cfg(windows)]
    {
        write(temp.path(), ".history_swap.lock", "unrelated");
        assert!(HistoryLock::acquire(&history).is_err());
        assert_eq!(std::fs::read(temp.path().join(".history_swap.lock")).unwrap(), b"unrelated");
    }
}

#[cfg(unix)]
#[test]
fn a_history_lock_that_a_live_holder_has_kept_past_the_stale_limit_is_not_taken_by_a_second_process() {
    use super::local_history::HistoryLock;
    let temp = Temp::new();
    let history = temp.path().join(".history");
    std::fs::create_dir_all(&history).unwrap();
    let holder = HistoryLock::acquire(&history).unwrap();
    modified_at(&history, ".repo.lock", -301);
    assert!(HistoryLock::acquire(&history).is_err(), "a second process took the lock while its holder still ran");
    drop(holder);
    assert!(!history.join(".repo.lock").exists());
    drop(HistoryLock::acquire(&history).expect("the released lock must not block"));
}

#[test]
fn a_history_lock_left_by_a_holder_that_died_is_broken_after_the_stale_limit() {
    use super::local_history::HistoryLock;
    let temp = Temp::new();
    let history = temp.path().join(".history");
    write(&history, ".repo.lock", "");
    assert!(HistoryLock::acquire(&history).is_err(), "a fresh lock blocks");
    modified_at(&history, ".repo.lock", -301);
    drop(HistoryLock::acquire(&history).expect("a lock older than the limit with no live holder must be broken"));
}

#[test]
fn a_fresh_lock_blocks_a_snapshot() {
    let temp = Temp::new();
    let dir = project(&temp);
    assert!(snapshot_of(&dir, "first"));
    write(&dir, "board.kicad_sch", "(kicad_sch changed)\n");
    write(&dir, ".history/.repo.lock", "");
    assert!(!snapshot_of(&dir, "blocked"));
    std::fs::remove_file(dir.join(".history").join(".repo.lock")).unwrap();
    assert!(snapshot_of(&dir, "free"));
    assert!(!dir.join(".history").join(".repo.lock").exists());
}

#[test]
fn closing_a_project_snapshots_what_is_newer_than_the_last_save_tags_it_and_leaves_a_tagged_head_alone() {
    let temp = Temp::new();
    let dir = project(&temp);
    let history = LocalHistory::new(&dir);
    history.close_project(0);
    assert!(!history.history_exists(), "a project with no history gets none from a close");
    assert!(snapshot_of(&dir, "Autosave"));
    let before = history.head_hash();
    assert!(history.head_newer_than_last_save());
    write(&dir, "board.kicad_sch", "(kicad_sch edited after the autosave)
");
    history.close_project(0);
    assert_ne!(history.head_hash(), before, "the Close snapshot commits what changed since the autosave");
    assert!(history_git(&dir, &["log", "-1", "--format=%s"]).starts_with("Close"));
    assert_eq!(history_git(&dir, &["rev-parse", "Last_Save_project"]).trim(), history.head_hash());
    assert!(!history.head_newer_than_last_save());
    let tagged = history.head_hash();
    history.close_project(0);
    assert_eq!(history.head_hash(), tagged, "a second close changes nothing");
}

#[test]
fn saves_are_tagged_and_a_duplicate_of_the_last_save_takes_its_tree() {
    let temp = Temp::new();
    let dir = project(&temp);
    let history = LocalHistory::new(&dir);
    assert!(!history.tag_save("sch"));
    assert!(snapshot_of(&dir, "saved"));
    assert!(history.head_newer_than_last_save());
    assert!(history.tag_save("sch"));
    assert!(history.tag_save("sch"));
    let saved = history.head_hash();
    for tag in ["Save_sch_1", "Save_sch_2", "Last_Save_sch"] {
        assert_eq!(history_git(&dir, &["rev-parse", tag]).trim(), saved, "{tag}");
    }
    assert!(!history.head_newer_than_last_save());
    write(&dir, "board.kicad_sch", "(kicad_sch unsaved)\n");
    assert!(snapshot_of(&dir, "unsaved"));
    assert!(history.commit_duplicate_of_last_save("sch", ""));
    let tree = |rev: &str| history_git(&dir, &["rev-parse", &format!("{rev}^{{tree}}")]).trim().to_string();
    assert_eq!(tree("HEAD"), tree(&saved));
    assert_eq!(history_git(&dir, &["log", "-1", "--format=%s"]).trim(), "Discard unsaved sch");
    assert_eq!(history_git(&dir, &["rev-parse", "Last_Save_sch"]).trim(), history.head_hash());
    assert!(!history.commit_duplicate_of_last_save("pcb", ""));
}

#[test]
fn a_restore_overlays_the_snapshot_and_keeps_what_it_replaces() {
    let temp = Temp::new();
    let dir = project(&temp);
    assert!(snapshot_of(&dir, "v1"));
    let first = LocalHistory::new(&dir).head_hash();
    write(&dir, "board.kicad_sch", "(kicad_sch v2)\n");
    write(&dir, "later.kicad_pcb", "(kicad_pcb)\n");
    assert!(snapshot_of(&dir, "v2"));
    write(&dir, "board.kicad_sch", "(kicad_sch v3 unsaved)\n");
    let history = LocalHistory::new(&dir);
    history.restore_commit(&first).unwrap();
    assert_eq!(std::fs::read_to_string(dir.join("board.kicad_sch")).unwrap(), "(kicad_sch)\n");
    assert!(dir.join("later.kicad_pcb").is_file());
    let backups: Vec<PathBuf> = std::fs::read_dir(&dir).unwrap().flatten().map(|entry| entry.path()).filter(|path| path.file_name().unwrap().to_string_lossy().starts_with("_restore_backup_")).collect();
    assert_eq!(backups.len(), 1);
    assert_eq!(std::fs::read_to_string(backups[0].join("board.kicad_sch")).unwrap(), "(kicad_sch v3 unsaved)\n");
    assert!(!dir.join("_restore_temp").exists());
    assert!(!dir.join(".history").join(".repo.lock").exists());
    let summaries: Vec<String> = history.snapshots().into_iter().map(|snapshot| snapshot.summary).collect();
    assert_eq!(summaries, [format!("Restored from {first}"), "Pre-restore backup".to_string(), "v2".to_string(), "v1".to_string()]);
    assert_eq!(history_git(&dir, &["rev-parse", "Last_Save_project"]).trim(), history.head_hash());
}

#[test]
fn a_restore_refuses_a_lock_file_and_an_unknown_commit() {
    let temp = Temp::new();
    let dir = project(&temp);
    assert!(snapshot_of(&dir, "v1"));
    let history = LocalHistory::new(&dir);
    let unknown = history.restore_commit("0123456789abcdef0123456789abcdef01234567").unwrap_err();
    assert_eq!(unknown, "Commit not found 0123456789abcdef0123456789abcdef01234567");
    write(&dir, "~board.kicad_sch.lck", "{}\n");
    let locked = history.restore_commit(&history.head_hash()).unwrap_err();
    assert!(locked.starts_with("Cannot restore - the following files are open by another user:"), "{locked}");
    assert!(locked.contains("~board.kicad_sch.lck"));
    std::fs::remove_file(dir.join("~board.kicad_sch.lck")).unwrap();
    let own = crate::project::lockfile::Lockfile::new(&dir.join("board.kicad_sch"));
    assert!(own.locked());
    history.restore_commit(&history.head_hash()).expect("the lock of this user does not stop the restore");
}

#[test]
fn an_interrupted_restore_rolls_back_new_and_replaced_files_without_touching_old_scratch_names() {
    let temp = Temp::new();
    let dir = project(&temp);
    assert!(snapshot_of(&dir, "v1"));
    let history = LocalHistory::new(&dir);
    let first = history.head_hash();
    write(&dir, "board.kicad_sch", "(kicad_sch unsaved)\n");
    std::fs::remove_file(dir.join("sym-lib-table")).unwrap();
    std::fs::create_dir(dir.join("sym-lib-table")).unwrap();
    write(&dir, "_restore_discard", "keep");
    write(&dir, "_restore_temp/notes.txt", "keep");
    std::fs::remove_file(dir.join("board.kicad_pro")).unwrap();
    let error = history.restore_commit(&first).unwrap_err();
    assert!(error.contains("rolled back"), "{error}");
    assert!(!dir.join("board.kicad_pro").exists());
    for path in ["_restore_discard", "_restore_temp/notes.txt"] {
        assert_eq!(std::fs::read_to_string(dir.join(path)).unwrap(), "keep");
    }
    assert_eq!(std::fs::read_to_string(dir.join("board.kicad_sch")).unwrap(), "(kicad_sch unsaved)\n");
}

#[test]
fn a_restore_whose_rollback_fails_keeps_the_originals_and_names_their_folder() {
    let temp = Temp::new();
    let dir = project(&temp);
    let backup = dir.join("_restore_backup_test");
    write(&backup, "board.kicad_sch", "original");
    let blocked = dir.join("blocked");
    std::fs::create_dir(&blocked).unwrap();
    let saved = backup.join("board.kicad_sch");
    let error = super::local_history::rollback(&[(blocked, Some(saved.clone()))], &backup, std::io::Error::other("interrupted")).unwrap_err();
    assert_eq!(std::fs::read_to_string(saved).unwrap(), "original");
    assert!(error.contains("rollback failed") && error.contains(&backup.display().to_string()), "{error}");
}

#[test]
fn restore_rejects_changes_to_the_snapshot_or_the_files_present_and_missing_at_offer_time() {
    let temp = Temp::new();
    let dir = project(&temp);
    let history = LocalHistory::new(&dir);
    assert!(snapshot_of(&dir, "saved"));
    assert!(history.tag_save("project"));
    write(&dir, "board.kicad_sch", "draft");
    write(&dir, "new.kicad_pcb", "new draft");
    assert!(snapshot_of(&dir, "draft"));
    write(&dir, "board.kicad_sch", "edit1");
    std::fs::remove_file(dir.join("new.kicad_pcb")).unwrap();
    let (offer, disk) = history.checked_recovery_offer().unwrap();
    write(&dir, "board.kicad_sch", "edit2");
    assert!(history.restore_offer(&offer, &disk).unwrap_err().contains("refresh"));
    assert_eq!(std::fs::read_to_string(dir.join("board.kicad_sch")).unwrap(), "edit2");
    let (offer, disk) = history.checked_recovery_offer().unwrap();
    write(&dir, "new.kicad_pcb", "outside");
    assert!(history.restore_offer(&offer, &disk).unwrap_err().contains("refresh"));
    assert_eq!(std::fs::read_to_string(dir.join("new.kicad_pcb")).unwrap(), "outside");
    assert_eq!(history.head_hash(), offer.head);
    std::fs::remove_file(dir.join("new.kicad_pcb")).unwrap();
    assert!(snapshot_of(&dir, "later"));
    assert!(history.restore_offer(&offer, &disk).unwrap_err().contains("refresh"));
    assert_eq!(std::fs::read_to_string(dir.join("board.kicad_sch")).unwrap(), "edit2");
}

#[test]
fn restore_and_rollback_refuse_a_link_to_an_unrelated_directory() {
    let temp = Temp::new();
    let dir = project(&temp);
    let history = LocalHistory::new(&dir);
    write(&dir, "parts/other.kicad_sch", "draft");
    assert!(snapshot_of(&dir, "draft"));
    let outside = temp.path().join("outside");
    std::fs::rename(dir.join("parts"), &outside).unwrap();
    write(&outside, "other.kicad_sch", "keep");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, dir.join("parts")).unwrap();
    #[cfg(windows)]
    assert!(Command::new("cmd").current_dir(&dir).args(["/d", "/c", "mklink", "/J", "parts", "..\\outside"]).status().unwrap().success());
    let error = history.restore_commit(&history.head_hash()).unwrap_err();
    assert!(error.contains("Restore path is a link"), "{error}");
    let backup = dir.join("_restore_backup_test");
    write(&backup, "original", "original");
    let to = dir.join("parts/other.kicad_sch");
    let error = super::local_history::rollback(&[(to, Some(backup.join("original")))], &backup, std::io::Error::other("interrupted")).unwrap_err();
    assert!(error.contains("rollback failed") && error.contains("Restore path is a link"), "{error}");
    assert_eq!(std::fs::read_to_string(outside.join("other.kicad_sch")).unwrap(), "keep");
}

fn modified_at(dir: &Path, name: &str, offset_seconds: i64) {
    let now = std::time::SystemTime::now();
    let at = if offset_seconds < 0 { now - Duration::from_secs(offset_seconds.unsigned_abs()) } else { now + Duration::from_secs(offset_seconds.unsigned_abs()) };
    std::fs::File::options().write(true).open(dir.join(name)).unwrap().set_modified(at).unwrap();
}

fn an_autosave_over_a_saved_board(dir: &Path) -> LocalHistory {
    let history = LocalHistory::new(dir);
    write(dir, "board.kicad_sch", "saved");
    assert!(snapshot_of(dir, "saved"));
    assert!(history.tag_save("project"));
    write(dir, "board.kicad_sch", "autosaved");
    assert!(snapshot_of(dir, "Autosave"));
    history
}

#[test]
fn an_autosave_is_offered_after_a_crash_and_with_a_warning_after_a_save_outside_but_not_when_the_files_match_it() {
    let temp = Temp::new();
    let dir = project(&temp);
    let history = an_autosave_over_a_saved_board(&dir);
    assert!(history.recovery_offer().is_none(), "the files on disk are the autosave");

    write(&dir, "board.kicad_sch", "saved headless");
    modified_at(&dir, "board.kicad_sch", 3600);
    let offer = history.recovery_offer().expect("the autosave still holds work that the files do not");
    assert_eq!(offer.changed_since.iter().map(|(file, _)| file.as_str()).collect::<Vec<_>>(), ["board.kicad_sch"]);

    write(&dir, "board.kicad_sch", "saved");
    modified_at(&dir, "board.kicad_sch", -3600);
    let offer = history.recovery_offer().expect("a crash leaves the saved files older than the autosave");
    assert!(offer.changed_since.is_empty() && offer.saved < offer.autosaved);
}

#[test]
fn a_project_file_that_only_moved_in_time_after_the_autosave_stays_offered_without_a_later_saved_time() {
    let temp = Temp::new();
    let dir = project(&temp);
    let history = an_autosave_over_a_saved_board(&dir);
    write(&dir, "board.kicad_sch", "saved");
    modified_at(&dir, "board.kicad_sch", 3600);
    let offer = history.recovery_offer().expect("a sync that moves times is not a save");
    assert!(offer.changed_since.is_empty() && offer.saved <= offer.autosaved, "{offer:?}");
}

#[test]
fn a_view_state_file_rewritten_at_close_does_not_date_the_last_save_of_the_project_files() {
    let temp = Temp::new();
    let dir = project(&temp);
    write(&dir, "board.kicad_prl", "{}");
    let history = an_autosave_over_a_saved_board(&dir);
    write(&dir, "board.kicad_sch", "saved");
    modified_at(&dir, "board.kicad_sch", -3600);
    write(&dir, "board.kicad_prl", "{\"closed\":true}");
    modified_at(&dir, "board.kicad_prl", -60);
    let offer = history.recovery_offer().expect("the autosave is the newer work");
    assert!(offer.saved + Duration::from_secs(1800) < offer.autosaved, "{offer:?}");
}

#[test]
fn a_restore_that_fails_after_its_backup_commit_leaves_the_draft_offered() {
    let temp = Temp::new();
    let dir = project(&temp);
    let history = an_autosave_over_a_saved_board(&dir);
    write(&dir, "board.kicad_sch", "saved");
    let (offer, expected) = history.checked_recovery_offer().expect("a crash leaves the autosave to offer");
    let board = dir.join("board.kicad_sch");
    let writable = std::fs::metadata(&board).unwrap().permissions();
    let mut read_only = writable.clone();
    read_only.set_readonly(true);
    std::fs::set_permissions(&board, read_only).unwrap();
    let failure = history.restore_offer(&offer, &expected).unwrap_err();
    std::fs::set_permissions(&board, writable).unwrap();
    assert!(failure.contains("Overlay failed"), "{failure}");
    assert_eq!(std::fs::read_to_string(&board).unwrap(), "saved");
    assert!(history.recovery_offer().is_some(), "the restore did not finish: the draft {} must still be offered", offer.head);
}

#[test]
fn a_restore_killed_before_its_commit_does_not_offer_the_old_files_back_without_naming_the_restored_one() {
    let temp = Temp::new();
    let dir = project(&temp);
    write(&dir, "board.kicad_pcb", "saved board");
    write(&dir, "board.kicad_sch", "saved");
    assert!(snapshot_of(&dir, "saved"));
    let history = LocalHistory::new(&dir);
    assert!(history.tag_save("project"));
    write(&dir, "board.kicad_sch", "changed outside");
    write(&dir, "board.kicad_pcb", "drafted board");
    assert!(history.commit_snapshot(&[dir.join("board.kicad_pcb")], "Autosave"));
    write(&dir, "board.kicad_pcb", "saved board");
    history.start_save_journal(&[]).unwrap().note(&dir.join("board.kicad_pcb"), "drafted board");
    let (offer, expected) = history.checked_recovery_offer().expect("the drafted board is offered");
    super::history_savers::KILL_AT.lock().unwrap().push((dir.clone(), super::history_savers::KillPoint::RestoreAttached));
    assert!(history.restore_offer(&offer, &expected).unwrap_err().contains("killed"));
    assert_eq!(std::fs::read_to_string(dir.join("board.kicad_pcb")).unwrap(), "drafted board");
    if let Some(next) = history.recovery_offer() {
        assert!(next.changed_since.iter().any(|(file, _)| file == "board.kicad_pcb"), "restoring {next:?} replaces the restored board without naming it");
    }
}
