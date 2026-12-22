use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::history_limit::dir_size;
use super::tests::{Temp, write};
use super::tests_history::history_git;
use super::*;
use crate::core::{Call, Engine};

fn project(temp: &Temp) -> PathBuf {
    let dir = temp.path().join("board");
    write(&dir, "board.kicad_pro", "{}\n");
    dir
}

fn text_saver(relative: &'static str, text: &Arc<Mutex<String>>) -> Saver {
    let text = text.clone();
    Box::new(move |_, files| files.push(HistoryFileData { relative_path: relative.to_string(), content: text.lock().unwrap().clone().into_bytes(), ..Default::default() }))
}

fn manager(dir: &Path, config: HistoryConfig) -> HistoryManager {
    HistoryManager::new(LocalHistory::with_config(dir, config))
}

fn commit_count(dir: &Path) -> usize {
    history_git(dir, &["rev-list", "--count", "HEAD"]).trim().parse().unwrap()
}

#[test]
fn the_key_of_a_project_is_its_name_and_twelve_hex_digits() {
    let temp = Temp::new();
    let dir = project(&temp);
    let key = project_key_suffix(&dir);
    assert!(key.starts_with("board-") && key.len() == "board-".len() + 12 && key["board-".len()..].bytes().all(|byte| byte.is_ascii_hexdigit()), "{key}");
    assert_eq!(project_key_suffix(temp.path()), "");
    let config = HistoryConfig { location: BackupLocation::UserDir, user_settings: temp.path().join("user"), ..HistoryConfig::default() };
    assert_eq!(local_history_dir(&config, &dir), temp.path().join("user").join("local_history").join(&key));
    assert_eq!(autosave_root(&config, &dir), temp.path().join("user").join("autosave").join(&key));
    assert_eq!(local_history_dir(&HistoryConfig::default(), &dir), dir.join(".history"));
    assert_eq!(autosave_root(&HistoryConfig::default(), &dir), dir);
}

#[test]
fn settings_choose_the_format_and_the_location() {
    let config = HistoryConfig::from_settings(true, 0, 1, PathBuf::from("u"));
    assert!(config.enabled && config.backup_enabled && config.location == BackupLocation::UserDir);
    assert!(!HistoryConfig::from_settings(true, 1, 0, PathBuf::new()).enabled);
    assert!(!HistoryConfig::from_settings(false, 0, 0, PathBuf::new()).enabled);
}

#[test]
fn a_disabled_history_does_nothing_and_succeeds() {
    let temp = Temp::new();
    let dir = project(&temp);
    let config = HistoryConfig { enabled: false, ..HistoryConfig::default() };
    let history = LocalHistory::with_config(&dir, config.clone());
    assert!(history.init() && history.tag_save("pcb") && history.commit_duplicate_of_last_save("pcb", ""));
    assert!(history.commit_snapshot(&[dir.join("board.kicad_pro")], "x"));
    assert!(!history.commit_full_project_snapshot("x"));
    let mut manager = manager(&dir, config);
    manager.note_file_change(&dir.join("board.kicad_pro"));
    manager.register_saver(1, text_saver("board.kicad_pcb", &Arc::new(Mutex::new("a".to_string()))), Default::default());
    assert!(manager.run_registered_savers_and_commit("Autosave", ""));
    assert!(!dir.join(".history").exists());
}

#[test]
fn savers_commit_their_files_and_a_manual_save_tags_and_retitles() {
    let temp = Temp::new();
    let dir = project(&temp);
    let text = Arc::new(Mutex::new("(kicad_pcb v1)\n".to_string()));
    let mut manager = manager(&dir, HistoryConfig::default());
    manager.register_saver(1, text_saver("sub/board.kicad_pcb", &text), Default::default());
    manager.register_saver(1, text_saver("ignored.kicad_pcb", &text), Default::default());
    assert_eq!(manager.saver_count(), 1);

    assert!(manager.run_registered_savers_and_commit("", ""));
    manager.wait_for_pending_save();
    assert_eq!(history_git(&dir, &["ls-tree", "-r", "--name-only", "HEAD"]).trim(), "sub/board.kicad_pcb");
    assert_eq!(history_git(&dir, &["log", "-1", "--format=%s|%an|%ae"]).trim(), "Autosave|KiCad|noreply@kicad.org");
    assert_eq!(std::fs::read_to_string(dir.join(".history/sub/board.kicad_pcb")).unwrap(), "(kicad_pcb v1)\n");

    assert!(manager.run_registered_savers_and_commit("Autosave", ""));
    manager.wait_for_pending_save();
    assert_eq!(commit_count(&dir), 1);

    *text.lock().unwrap() = "(kicad_pcb v2)\n".to_string();
    assert!(manager.run_registered_savers_and_commit("Autosave", ""));
    manager.wait_for_pending_save();
    assert_eq!(commit_count(&dir), 2);

    assert!(manager.run_registered_savers_and_commit("Saved by hand", "pcb"));
    assert_eq!(commit_count(&dir), 2);
    assert_eq!(history_git(&dir, &["log", "-1", "--format=%s"]).trim(), "Saved by hand");
    assert_eq!(history_git(&dir, &["rev-parse", "refs/tags/Save_pcb_1"]), history_git(&dir, &["rev-parse", "HEAD"]));
    assert_eq!(history_git(&dir, &["rev-parse", "refs/tags/Last_Save_pcb"]), history_git(&dir, &["rev-parse", "HEAD"]));
}

#[test]
fn an_autosave_that_only_mirrors_the_disk_makes_no_first_commit_but_a_manual_save_does() {
    let temp = Temp::new();
    let dir = project(&temp);
    write(&dir, "board.kicad_pcb", "(kicad_pcb)\n");
    let text = Arc::new(Mutex::new("(kicad_pcb)\n".to_string()));
    let mut manager = manager(&dir, HistoryConfig::default());
    manager.register_saver(1, text_saver("board.kicad_pcb", &text), Default::default());
    assert!(manager.run_registered_savers_and_commit("Autosave", ""));
    manager.wait_for_pending_save();
    assert_eq!(manager.history().head_hash(), "");
    assert!(manager.run_registered_savers_and_commit("Manual", "pcb"));
    assert_eq!(commit_count(&dir), 1);
}

#[test]
fn a_saver_with_an_invalid_path_or_an_expired_lifetime_is_dropped() {
    let temp = Temp::new();
    let dir = project(&temp);
    let mut manager = manager(&dir, HistoryConfig::default());
    let text = Arc::new(Mutex::new("a".to_string()));
    manager.register_saver(1, text_saver("", &text), Default::default());
    manager.register_saver(2, text_saver("/absolute.kicad_pcb", &text), Default::default());
    assert!(!manager.run_registered_savers_and_commit("Autosave", ""));
    assert!(manager.history().head_hash().is_empty());
    manager.clear_all_savers();
    assert_eq!(manager.saver_count(), 0);

    let token = Arc::new(());
    manager.register_saver(3, text_saver("board.kicad_pcb", &text), Arc::downgrade(&token));
    manager.register_saver(4, text_saver("board.kicad_pcb", &text), Default::default());
    drop(token);
    manager.run_registered_savers_and_commit("Autosave", "");
    manager.wait_for_pending_save();
    assert_eq!(manager.saver_count(), 1);
    manager.unregister_saver(4);
    assert_eq!(manager.saver_count(), 0);
}

#[test]
fn changed_files_are_committed_as_an_autosave() {
    let temp = Temp::new();
    let dir = project(&temp);
    write(&dir, "board.kicad_pcb", "(kicad_pcb)\n");
    let mut manager = manager(&dir, HistoryConfig::default());
    manager.note_file_change(&dir.join("board.kicad_pcb"));
    manager.note_file_change(&dir.join("fp-info-cache"));
    assert!(manager.commit_pending());
    assert_eq!(history_git(&dir, &["ls-tree", "-r", "--name-only", "HEAD"]).trim(), "board.kicad_pcb");
    assert!(manager.commit_pending());
}

#[test]
fn autosave_files_sit_next_to_the_source_and_go_stale_when_they_differ() {
    let temp = Temp::new();
    let dir = project(&temp);
    let text = Arc::new(Mutex::new("(kicad_pcb autosaved)\n".to_string()));
    let mut manager = manager(&dir, HistoryConfig::default());
    assert!(!manager.run_registered_savers_as_autosave_files());
    manager.register_saver(1, text_saver("sub/board.kicad_pcb", &text), Default::default());
    assert!(manager.run_registered_savers_as_autosave_files());
    let autosave = dir.join("sub").join("_autosave-board.kicad_pcb");
    let source = dir.join("sub").join("board.kicad_pcb");
    assert_eq!(std::fs::read_to_string(&autosave).unwrap(), "(kicad_pcb autosaved)\n");
    assert_eq!(manager.find_stale_autosave_files(&["KICAD_PCB"]), [(autosave.clone(), source.clone())]);
    assert!(manager.find_stale_autosave_files(&["kicad_sch"]).is_empty());
    assert!(manager.find_stale_autosave_files(&[]).is_empty());

    std::thread::sleep(Duration::from_millis(50));
    write(&dir, "sub/board.kicad_pcb", "(kicad_pcb saved)\n");
    assert!(manager.find_stale_autosave_files(&["kicad_pcb"]).is_empty());
    std::thread::sleep(Duration::from_millis(50));
    assert!(manager.run_registered_savers_as_autosave_files());
    assert_eq!(manager.find_stale_autosave_files(&["kicad_pcb"]).len(), 1);
    write(&dir, "sub/board.kicad_pcb", "(kicad_pcb autosaved)\n");
    std::thread::sleep(Duration::from_millis(50));
    assert!(manager.run_registered_savers_as_autosave_files());
    assert!(manager.find_stale_autosave_files(&["kicad_pcb"]).is_empty());

    manager.remove_autosave_files_of(&[dir.join("other.kicad_pcb")]);
    assert!(autosave.is_file());
    manager.remove_autosave_files_of(&[source]);
    assert!(!autosave.exists());
    assert!(manager.run_registered_savers_as_autosave_files());
    manager.remove_autosave_files();
    assert!(!autosave.exists());
    let off = HistoryConfig { backup_enabled: false, ..HistoryConfig::default() };
    assert!(HistoryManager::new(LocalHistory::with_config(&dir, off)).run_registered_savers_as_autosave_files());
}

#[test]
fn the_user_location_mirrors_the_project_tree_without_a_prefix() {
    let temp = Temp::new();
    let dir = project(&temp);
    let config = HistoryConfig { location: BackupLocation::UserDir, user_settings: temp.path().join("user"), ..HistoryConfig::default() };
    let text = Arc::new(Mutex::new("(kicad_pcb)\n".to_string()));
    let mut manager = manager(&dir, config.clone());
    manager.register_saver(1, text_saver("sub/board.kicad_pcb", &text), Default::default());
    assert!(manager.run_registered_savers_as_autosave_files());
    let autosave = autosave_root(&config, &dir).join("sub").join("board.kicad_pcb");
    assert!(autosave.is_file());
    assert_eq!(manager.find_stale_autosave_files(&["kicad_pcb"]), [(autosave, dir.join("sub").join("board.kicad_pcb"))]);
    assert!(!dir.join("sub").exists());
}

fn symlink_dir(target: &Path, link: &Path) -> bool {
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_dir(target, link);
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(target, link);
    if let Err(error) = &made {
        eprintln!("skipping: symlink creation is unsupported ({error})");
    }
    made.is_ok()
}

fn has_suffix(pairs: &[(PathBuf, PathBuf)], suffix: &str) -> bool {
    pairs.iter().any(|(autosave, _)| autosave.to_string_lossy().ends_with(suffix))
}

#[test]
fn a_self_referencing_link_does_not_stop_the_autosave_walk() {
    let temp = Temp::new();
    let root = temp.path().join("cycle");
    write(&root, "_autosave-board.kicad_pcb", "x");
    if !symlink_dir(&root, &root.join("loop")) {
        return;
    }
    let pairs = collect_autosave_file_pairs(&root, &root, BackupLocation::ProjectDir);
    assert!(has_suffix(&pairs, "_autosave-board.kicad_pcb"));
    assert_eq!(pairs.len(), 1);
}

#[test]
fn a_link_out_of_the_root_is_not_followed() {
    let temp = Temp::new();
    let root = temp.path().join("escape");
    let outside = temp.path().join("outside");
    write(&root, "_autosave-inside.kicad_pcb", "x");
    write(&outside, "_autosave-outside.kicad_pcb", "x");
    std::fs::create_dir_all(root.join("wineprefix").join("dosdevices")).unwrap();
    if !symlink_dir(&outside, &root.join("wineprefix").join("dosdevices").join("z")) {
        return;
    }
    let pairs = collect_autosave_file_pairs(&root, &root, BackupLocation::ProjectDir);
    assert!(has_suffix(&pairs, "_autosave-inside.kicad_pcb"));
    assert!(!has_suffix(&pairs, "_autosave-outside.kicad_pcb"));
}

#[test]
fn the_walk_skips_the_history_and_the_backup_directories() {
    let temp = Temp::new();
    let root = temp.path().join("project");
    write(&root, "_autosave-a.kicad_pcb", "x");
    write(&root, ".history/_autosave-b.kicad_pcb", "x");
    write(&root, "board-backups/_autosave-c.kicad_pcb", "x");
    write(&root, "plain.kicad_pcb", "x");
    let pairs = collect_autosave_file_pairs(&root, &root, BackupLocation::ProjectDir);
    assert_eq!(pairs, [(root.join("_autosave-a.kicad_pcb"), root.join("a.kicad_pcb"))]);
}

fn noise(seed: u64, length: usize) -> String {
    let mut state = seed;
    (0..length)
        .map(|_| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            char::from_digit((state >> 60) as u32, 16).unwrap()
        })
        .collect()
}

#[test]
fn the_size_limit_keeps_the_newest_commits_and_the_tagged_ones() {
    let temp = Temp::new();
    let dir = project(&temp);
    let history = LocalHistory::new(&dir);
    for index in 0..6 {
        write(&dir, "board.kicad_pcb", &noise(index + 1, 200_000));
        assert!(history.commit_full_project_snapshot(&format!("snap {index}")));
        if index == 1 {
            assert!(history.tag_save("pcb"));
        }
    }
    let head_tree = history_git(&dir, &["rev-parse", "HEAD^{tree}"]);
    let tagged_tree = history_git(&dir, &["rev-parse", "Save_pcb_1^{tree}"]);
    let tagged_message = history_git(&dir, &["log", "-1", "--format=%B", "Save_pcb_1"]);
    let hist = dir.join(".history");
    assert!(dir_size(&hist) > 400_000);

    assert!(!history.enforce_size_limit(0));
    assert!(history.enforce_size_limit(10_000_000));
    assert_eq!(commit_count(&dir), 6);

    assert!(history.enforce_size_limit(400_000));
    assert_eq!(commit_count(&dir), 2);
    assert!(dir_size(&hist) <= 400_000, "{} bytes", dir_size(&hist));
    assert_eq!(history_git(&dir, &["rev-parse", "HEAD^{tree}"]), head_tree);
    assert_eq!(history_git(&dir, &["rev-parse", "Save_pcb_1^{tree}"]), tagged_tree);
    assert_eq!(history_git(&dir, &["rev-parse", "Last_Save_pcb^{tree}"]), tagged_tree);
    assert_eq!(history_git(&dir, &["log", "-1", "--format=%B", "Save_pcb_1"]), tagged_message);
    assert_eq!(history_git(&dir, &["log", "-1", "--format=%B", "HEAD"]).lines().next().unwrap(), "snap 5: 1 files changed");
    history_git(&dir, &["fsck", "--strict"]);
    for leftover in [".history_trim", ".history_old"] {
        let path = hist.with_file_name(leftover);
        let entries: Vec<_> = std::fs::read_dir(&path).map(|entries| entries.flatten().map(|entry| entry.file_name()).collect()).unwrap_or_default();
        assert!(!path.exists(), "{leftover} is still there with {entries:?}; removing it now gives {:?}", crate::fs_retry::remove_dir_all(&path));
    }
    assert_eq!(history.snapshots().len(), 2);
}

#[test]
fn a_leftover_old_folder_that_cannot_be_removed_leaves_the_history_whole_and_the_next_call_removes_it() {
    let temp = Temp::new();
    let dir = project(&temp);
    let history = LocalHistory::new(&dir);
    for index in 0..6 {
        write(&dir, "board.kicad_pcb", &noise(index + 11, 200_000));
        assert!(history.commit_full_project_snapshot(&format!("snap {index}")));
    }
    let hist = dir.join(".history");
    let old = hist.with_file_name(".history_old");
    std::fs::create_dir_all(&old).unwrap();
    let held = old.join("held.bin");
    std::fs::write(&held, "old").unwrap();
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 1);
    let handle = options.open(&held).unwrap();

    let trimmed = history.enforce_size_limit(400_000);
    if old.exists() {
        assert!(!trimmed, "a trim cannot swap while the old folder is in the way");
        assert_eq!(commit_count(&dir), 6, "the history is whole");
        history_git(&dir, &["fsck", "--strict"]);
    }
    drop(handle);

    assert!(history.enforce_size_limit(400_000));
    assert!(!old.exists() && !hist.with_file_name(".history_trim").exists());
    assert!((1..6).contains(&commit_count(&dir)), "{} commits", commit_count(&dir));
    assert!(dir_size(&hist) <= 400_000, "{} bytes", dir_size(&hist));
    history_git(&dir, &["fsck", "--strict"]);
}

#[test]
fn an_interrupted_swap_that_lost_the_history_folder_is_restored_from_the_old_one() {
    let temp = Temp::new();
    let dir = project(&temp);
    let history = LocalHistory::new(&dir);
    for index in 0..3 {
        write(&dir, "board.kicad_pcb", &noise(index + 21, 1000));
        assert!(history.commit_full_project_snapshot(&format!("snap {index}")));
    }
    let hist = dir.join(".history");
    let old = hist.with_file_name(".history_old");
    std::fs::rename(&hist, &old).unwrap();
    assert!(history.enforce_size_limit(10_000_000));
    assert!(hist.is_dir() && !old.exists());
    assert_eq!(commit_count(&dir), 3);
}

#[test]
fn a_file_is_stored_as_the_blob_that_its_bytes_make() {
    let temp = Temp::new();
    let dir = project(&temp);
    let history = LocalHistory::with_config(&dir, HistoryConfig::default());
    assert!(history.init());
    let bytes: Vec<u8> = (0..300_000u32).map(|n| (n * 31 % 251) as u8).collect();
    let file = temp.path().join("copy.bin");
    std::fs::write(&file, &bytes).unwrap();
    let by_bytes = history.store_blob(&bytes).expect("the bytes are stored");
    assert_eq!(history.store_file(&file), Some(by_bytes));
    assert_eq!(history.store_file(&temp.path().join("missing.bin")), None);
}

fn history_with_a_file(temp: &Temp, bytes: &[u8]) -> (LocalHistory, PathBuf) {
    let dir = project(temp);
    let history = LocalHistory::with_config(&dir, HistoryConfig::default());
    assert!(history.init());
    let file = temp.path().join("as-opened.kicad_pcb");
    std::fs::write(&file, bytes).unwrap();
    (history, file)
}

#[test]
fn a_baseline_that_could_not_be_copied_is_read_and_stored_as_the_same_blob() {
    let temp = Temp::new();
    let bytes: Vec<u8> = (0..70_000u32).map(|n| (n * 17 % 253) as u8).collect();
    let (history, file) = history_with_a_file(&temp, &bytes);
    let expected = history.store_blob(&bytes).unwrap();
    std::fs::write(super::baseline_copy::copies_directory(&history), b"in the way").unwrap();
    let baseline = history.baseline_of(&file).expect("a baseline is kept");
    assert!(matches!(baseline, Baseline::Read(_)));
    assert_eq!(history.store_baseline(baseline), Some(expected));
}

#[test]
fn a_copied_baseline_is_stored_as_the_blob_of_its_bytes_and_the_copy_goes_on_every_path() {
    let temp = Temp::new();
    let bytes: Vec<u8> = (0..70_000u32).map(|n| (n * 19 % 241) as u8).collect();
    let (history, file) = history_with_a_file(&temp, &bytes);
    let expected = history.store_blob(&bytes).unwrap();
    let copies = super::baseline_copy::copies_directory(&history);
    let leftovers = || std::fs::read_dir(&copies).map(|entries| entries.count()).unwrap_or(0);

    let baseline = history.baseline_of(&file).unwrap();
    assert!(matches!(baseline, Baseline::Copied(_)));
    assert_eq!(leftovers(), 1);
    assert_eq!(history.store_baseline(baseline), Some(expected));
    assert_eq!(leftovers(), 0);

    drop(history.baseline_of(&file).unwrap());
    assert_eq!(leftovers(), 0);

    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _held = history.baseline_of(&file).unwrap();
        panic!("a writer failed while the copy was alive");
    }));
    assert!(panicked.is_err());
    assert_eq!(leftovers(), 0);

    assert!(history.baseline_of(&temp.path().join("missing.kicad_pcb")).is_none());
    assert_eq!(leftovers(), 0);
}

#[cfg(unix)]
#[test]
fn a_planted_link_at_the_destination_of_a_copy_is_not_followed() {
    let temp = Temp::new();
    let (history, file) = history_with_a_file(&temp, b"the document");
    let copies = super::baseline_copy::copies_directory(&history);
    std::fs::create_dir_all(&copies).unwrap();
    let victim = temp.path().join("victim");
    std::fs::write(&victim, b"the user's other file").unwrap();
    std::os::unix::fs::symlink(&victim, copies.join("planted")).unwrap();
    assert!(super::baseline_copy::copy_named(&copies, "planted", &file).is_none());
    assert_eq!(std::fs::read(&victim).unwrap(), b"the user's other file");
}

#[test]
fn copies_of_a_dead_process_are_swept_at_open_and_a_fresh_one_stays() {
    let temp = Temp::new();
    let (history, _) = history_with_a_file(&temp, b"x");
    let copies = super::baseline_copy::copies_directory(&history);
    std::fs::create_dir_all(&copies).unwrap();
    let (stale, fresh) = (copies.join("4242-stale"), copies.join("4243-fresh"));
    std::fs::write(&stale, b"left by a killed process").unwrap();
    std::fs::write(&fresh, b"held by a live one").unwrap();
    let old = std::time::SystemTime::now() - Duration::from_secs(2 * 3600);
    std::fs::File::options().write(true).open(&stale).unwrap().set_modified(old).unwrap();
    history.sweep_baseline_copies();
    assert!(!stale.exists());
    assert!(fresh.exists());
}

fn set_read_only(path: &Path, read_only: bool) {
    let mut permissions = std::fs::metadata(path).unwrap().permissions();
    permissions.set_readonly(read_only);
    std::fs::set_permissions(path, permissions).unwrap();
}

#[test]
fn a_history_write_or_add_that_fails_makes_no_commit_no_save_mark_and_says_so() {
    let temp = Temp::new();
    let dir = project(&temp);
    let (first, second) = (Arc::new(Mutex::new("a1".to_string())), Arc::new(Mutex::new("b1".to_string())));
    let mut manager = manager(&dir, HistoryConfig::default());
    manager.register_saver(1, text_saver("a.kicad_sch", &first), Default::default());
    manager.register_saver(2, text_saver("b.kicad_pcb", &second), Default::default());
    assert!(manager.run_registered_savers_and_commit("Autosave", ""));
    assert!(manager.wait_for_pending_save());
    let head = history_git(&dir, &["rev-parse", "HEAD"]);
    *first.lock().unwrap() = "a2".to_string();
    *second.lock().unwrap() = "b2".to_string();
    let unchanged = |what: &str| {
        assert_eq!(history_git(&dir, &["log", "-1", "--format=%H %s"]).trim(), format!("{} Autosave", head.trim()), "{what}");
        assert_eq!(history_git(&dir, &["tag", "--list"]), "", "{what}");
    };

    let copy = dir.join(".history").join("a.kicad_sch");
    set_read_only(&copy, true);
    assert!(!manager.run_registered_savers_and_commit("PCB Save", "pcb"));
    unchanged("a copy that cannot be written");
    assert!(manager.run_registered_savers_and_commit("Autosave", ""));
    assert!(!manager.wait_for_pending_save());
    set_read_only(&copy, false);

    let attributes = dir.join(".history").join(".git").join("info").join("attributes");
    history_git(&dir, &["config", "filter.refuse.clean", "false"]);
    history_git(&dir, &["config", "filter.refuse.required", "true"]);
    std::fs::create_dir_all(attributes.parent().unwrap()).unwrap();
    std::fs::write(&attributes, "a.kicad_sch filter=refuse\n").unwrap();
    assert!(!manager.run_registered_savers_and_commit("PCB Save", "pcb"));
    unchanged("a git add that fails");
    std::fs::remove_file(&attributes).unwrap();
    assert!(manager.run_registered_savers_and_commit("PCB Save", "pcb"));
    assert_eq!(history_git(&dir, &["show", "Last_Save_pcb:a.kicad_sch"]), "a2");
}

#[test]
fn a_recovery_record_that_cannot_be_written_says_so_and_does_not_hide_the_offer() {
    let temp = Temp::new();
    let dir = project(&temp);
    write(&dir, "board.kicad_pcb", "v1");
    let history = LocalHistory::new(&dir);
    assert!(history.mark_the_files_on_disk_as_saved("Saved"));
    let unsaved = Arc::new(Mutex::new("v2".to_string()));
    let mut manager = manager(&dir, HistoryConfig::default());
    manager.register_saver(1, text_saver("board.kicad_pcb", &unsaved), Default::default());
    assert!(manager.run_registered_savers_and_commit("Autosave", ""));
    assert!(manager.wait_for_pending_save());
    let opened = ["board.kicad_pcb".to_string()];
    assert!(history.note_the_files_under_the_autosave(&opened, &Default::default()));
    write(&dir, "board.kicad_pcb", "v3");
    let record = dir.join(".history").join("kelvin-disk-under-autosave");
    set_read_only(&record, true);
    assert!(!history.note_the_files_under_the_autosave(&opened, &Default::default()));
    assert!(history.recovery_offer().is_some(), "the record of the older tick would say that v3 was written over the auto-save");

    assert_eq!(history.start_save_journal(&[]).unwrap().failure(), None);
    history.drop_save_journal();
    std::fs::create_dir(dir.join(".history").join("kelvin-save-journal")).unwrap();
    let journal = history.start_save_journal(&[]).unwrap();
    assert!(journal.failure().is_some_and(|failure| failure.contains("kelvin-save-journal")), "{:?}", journal.failure());
}

const BOARD: &str = "(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)))";

fn retitled(dir: &Path, title: &str) -> Engine {
    let mut engine = Engine::open(&dir.join("board.kicad_pcb")).unwrap();
    engine.apply_batch(&[Call { command: "board.set_page_settings".into(), args: serde_json::json!({ "title": title }) }]).unwrap();
    engine
}

#[test]
fn a_draft_in_autosave_files_counts_as_unchanged_only_with_its_own_record_and_an_untouched_source() {
    let temp = Temp::new();
    let dir = project(&temp);
    write(&dir, "board.kicad_pcb", BOARD);
    let config = HistoryConfig::from_settings(true, 1, 0, temp.path().join("settings"));
    let history = LocalHistory::with_config(&dir, config.clone());
    let manager = HistoryManager::new(history.clone());
    let kept = |engine: &Engine| {
        std::thread::sleep(Duration::from_millis(50));
        assert!(autosave_write(autosave_snapshot(engine), &config, None, &[]));
        history.autosave_file_draft(&manager.find_stale_autosave_files(&["kicad_pcb"])).unwrap().0
    };
    let engine = retitled(&dir, "one");
    let own = kept(&engine);
    assert_eq!((own.files.as_slice(), own.changed.len()), (["board.kicad_pcb".to_string()].as_slice(), 0));

    write(&dir, "_autosave-board.kicad_pcb", "written by another program");
    let stale = manager.find_stale_autosave_files(&["kicad_pcb"]);
    assert_eq!(history.autosave_file_draft(&stale).unwrap().0.changed, ["board.kicad_pcb"]);

    assert!(kept(&engine).changed.is_empty());
    write(&dir, "board.kicad_pcb", &format!("{BOARD}\n"));
    assert_eq!(kept(&engine).changed, ["board.kicad_pcb"]);
}

#[test]
fn a_file_written_while_its_draft_is_stored_is_reported_changed() {
    let temp = Temp::new();
    let dir = project(&temp);
    write(&dir, "board.kicad_pcb", BOARD);
    let config = HistoryConfig { user_settings: temp.path().join("settings"), ..HistoryConfig::default() };
    let snapshot = autosave_snapshot(&retitled(&dir, "one"));
    write(&dir, "board.kicad_pcb", &format!("{BOARD}\n"));
    assert!(autosave_write(snapshot, &config, Some(Vec::new()), &[]));
    let history = LocalHistory::with_config(&dir, config);
    let offer = history.recovery_offer().unwrap();
    assert_eq!(history.draft_state(&offer).changed, ["board.kicad_pcb"]);
}

#[test]
fn an_autosave_after_a_baseline_mark_that_the_lock_refused_is_still_offered() {
    let temp = Temp::new();
    let dir = project(&temp);
    write(&dir, "board.kicad_pcb", BOARD);
    let config = HistoryConfig { user_settings: temp.path().join("settings"), ..HistoryConfig::default() };
    let history = LocalHistory::with_config(&dir, config.clone());
    assert!(history.init());
    write(&dir, ".history/.repo.lock", "");
    assert!(!autosave_write(autosave_snapshot(&retitled(&dir, "one")), &config, Some(Vec::new()), &[]));
    std::fs::remove_file(dir.join(".history").join(".repo.lock")).unwrap();
    assert!(autosave_write(autosave_snapshot(&retitled(&dir, "two")), &config, None, &[]));
    assert!(history.recovery_offer().is_some(), "the draft of the second autosave holds work that the files do not");
}

fn library_save_over_a_draft(temp: &Temp, kill: Option<super::history_savers::KillPoint>) -> (PathBuf, LocalHistory) {
    let dir = project(temp);
    write(&dir, "s.kicad_sch", "(saved sheet)\n");
    write(&dir, "parts.kicad_sym", "(version one)\n");
    let history = LocalHistory::with_config(&dir, HistoryConfig::default());
    assert!(history.mark_as_saved(Vec::new(), &[], "Saved files"));
    let sheet = |text: &str| HistoryFileData { relative_path: "s.kicad_sch".to_string(), content: text.as_bytes().to_vec(), ..Default::default() };
    let mut manager = manager(&dir, HistoryConfig::default());
    manager.register_saver(1, text_saver("s.kicad_sch", &Arc::new(Mutex::new("(first draft)\n".to_string()))), Default::default());
    assert!(manager.run_registered_savers_and_commit("Autosave", "") && manager.wait_for_pending_save());
    write(&dir, "parts.kicad_sym", "(version two)\n");
    assert!(history.start_save_journal(&[dir.join("parts.kicad_sym")]).is_some());
    let library = HistoryFileData { relative_path: "parts.kicad_sym".to_string(), source_path: Some(dir.join("parts.kicad_sym")), ..Default::default() };
    let saved_sheet = sheet("(saved sheet)\n");
    manager.clear_all_savers();
    manager.register_saver(1, Box::new(move |_, files| files.extend([library.clone(), saved_sheet.clone()])), Default::default());
    if let Some(point) = kill {
        super::history_savers::KILL_AT.lock().unwrap().push((dir.clone(), point));
    }
    assert_eq!(manager.commit_save_under_draft("Project Save", &["project"], &[sheet("(second draft)\n")]), kill.is_none());
    (dir, history)
}

fn offered_sheet(dir: &Path, history: &LocalHistory) -> String {
    let (offer, _) = history.checked_recovery_offer().expect("the unsaved sheet is offered");
    assert_eq!(history.files_of_the_offer(&offer), ["s.kicad_sch"]);
    history_git(dir, &["show", &format!("{}:s.kicad_sch", offer.head)])
}

#[test]
fn a_kill_after_the_save_commit_is_built_leaves_the_old_draft_offered() {
    let temp = Temp::new();
    let (dir, history) = library_save_over_a_draft(&temp, Some(super::history_savers::KillPoint::SaveBuilt));
    assert_eq!(offered_sheet(&dir, &history), "(first draft)\n");
}

#[test]
fn a_kill_before_head_moves_to_the_new_draft_leaves_the_old_draft_offered() {
    let temp = Temp::new();
    let (dir, history) = library_save_over_a_draft(&temp, Some(super::history_savers::KillPoint::DraftBuilt));
    assert_eq!(offered_sheet(&dir, &history), "(first draft)\n");
}

#[test]
fn a_kill_between_the_head_move_and_the_save_tag_offers_the_new_draft() {
    let temp = Temp::new();
    let (dir, history) = library_save_over_a_draft(&temp, Some(super::history_savers::KillPoint::HeadMoved));
    assert_eq!(offered_sheet(&dir, &history), "(second draft)\n");
}

#[test]
fn a_kill_after_the_save_tag_offers_the_new_draft() {
    let temp = Temp::new();
    let (dir, history) = library_save_over_a_draft(&temp, Some(super::history_savers::KillPoint::Tagged));
    assert_eq!(offered_sheet(&dir, &history), "(second draft)\n");
}

#[test]
fn a_save_under_a_draft_leaves_the_commits_and_tags_that_a_save_then_an_autosave_left() {
    let temp = Temp::new();
    let (dir, history) = library_save_over_a_draft(&temp, None);
    let log = history_git(&dir, &["log", "--format=%s"]);
    let subjects: Vec<&str> = log.lines().map(|line| line.split(':').next().unwrap()).collect();
    assert_eq!(subjects, ["Autosave", "Project Save", "Autosave", "Saved files"]);
    let save = history_git(&dir, &["rev-parse", "HEAD^"]);
    assert_eq!(history_git(&dir, &["rev-parse", "refs/tags/Last_Save_project"]), save);
    assert_eq!(history_git(&dir, &["rev-parse", "refs/tags/Save_project_2"]), save);
    assert_eq!(history_git(&dir, &["show", "HEAD^:s.kicad_sch"]), "(saved sheet)\n");
    assert_eq!(history_git(&dir, &["show", "HEAD^:parts.kicad_sym"]), "(version two)\n");
    assert_eq!(offered_sheet(&dir, &history), "(second draft)\n");
}

#[test]
fn a_baseline_kept_after_a_refused_mark_lands_under_the_save_and_not_over_the_new_draft() {
    let temp = Temp::new();
    let dir = project(&temp);
    write(&dir, "s.kicad_sch", "(saved sheet)\n");
    let history = LocalHistory::with_config(&dir, HistoryConfig::default());
    assert!(history.init());
    let opened = history.store_blob(b"(saved sheet)\n").unwrap();
    let library_opened = history.store_blob(b"(version one)\n").unwrap();
    history.keep_baseline(&[("s.kicad_sch".to_string(), opened), ("parts.kicad_sym".to_string(), library_opened)]);
    let mut manager = manager(&dir, HistoryConfig::default());
    write(&dir, "parts.kicad_sym", "(version two)\n");
    let library = HistoryFileData { relative_path: "parts.kicad_sym".to_string(), source_path: Some(dir.join("parts.kicad_sym")), ..Default::default() };
    manager.register_saver(1, Box::new(move |_, files| files.push(library.clone())), Default::default());
    let draft = AutosaveSnapshot::of_rendered(dir.clone(), vec![("s.kicad_sch".to_string(), dir.join("s.kicad_sch"), "(draft)\n".to_string())]);
    assert!(commit_save_under_draft(&mut manager, &[("Project Save", "project")], draft, &[]));
    let log = history_git(&dir, &["log", "--format=%s"]);
    let subjects: Vec<&str> = log.lines().map(|line| line.split(':').next().unwrap()).collect();
    assert_eq!(subjects, ["Autosave", "Project Save", "Saved files"]);
    assert_eq!(history.kept_baseline(), None);
    assert_eq!(offered_sheet(&dir, &history), "(draft)\n");
}
