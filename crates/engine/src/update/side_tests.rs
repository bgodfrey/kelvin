use std::path::PathBuf;

use kelvin_launcher::layout::{self, Standing};

use super::super::tests::{NEW, OLD, build};
use super::*;

fn prepared(name: &str) -> (super::super::tests::Fixture, Ready) {
    let fixture = build(name, NEW);
    let ready = fixture.prepare(&fixture.key).unwrap();
    (fixture, ready)
}

fn add(install: &Install, version: &str, standing: Standing) -> PathBuf {
    let unit = install.root.join(layout::app_folder_name(version));
    super::super::target::fake_unit(&unit, version);
    match standing {
        Standing::Confirmed => layout::confirm(&install.state, version).unwrap(),
        Standing::Pending => layout::write_mark(&install.state, version, "pending", "").unwrap(),
        Standing::Bad => {
            layout::mark_bad(&install.state, version, "it did not open").unwrap();
            marked_an_hour_ago(install, version);
        }
        Standing::Unreadable => std::fs::create_dir_all(layout::mark(&install.state, version, "bad")).unwrap(),
        Standing::Trusted => {}
    }
    unit
}

fn marked_an_hour_ago(install: &Install, version: &str) {
    let mark = std::fs::File::options().write(true).open(layout::mark(&install.state, version, "bad")).unwrap();
    mark.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(3600)).unwrap();
}

fn versions(install: &Install) -> Vec<String> {
    layout::candidates(&install.root).into_iter().map(|candidate| candidate.version).collect()
}

#[test]
fn installing_puts_the_new_version_beside_the_old_one_marks_it_pending_and_leaves_the_old_one_byte_for_byte_alone() {
    let (fixture, ready) = prepared("side-install");
    install(&fixture.install, &fixture.work, OLD, &ready, None).unwrap();
    let placed = fixture.install.root.join(layout::app_folder_name(NEW));
    assert_eq!(super::super::target::installed_version(&placed).unwrap(), NEW);
    assert_eq!(super::super::target::differences(&placed, true).unwrap(), Vec::<String>::new());
    assert_eq!(layout::standing(&fixture.install.state, NEW), Standing::Pending, "the new version is not trusted until it opens");
    assert_eq!(versions(&fixture.install), [NEW, OLD]);
    assert!(!fixture.downloaded().exists(), "the unpacked copy was moved and the rest of the download is deleted");
    assert_eq!(super::super::target::installed_version(&fixture.install.unit).unwrap(), OLD);
    assert_eq!(super::super::target::differences(&fixture.install.unit, true).unwrap(), Vec::<String>::new(), "no file of the running version was touched");
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn an_update_that_is_not_newer_than_the_newest_folder_or_the_running_version_is_refused_under_the_lock_even_when_the_download_was_made_before() {
    let (fixture, ready) = prepared("side-order");
    add(&fixture.install, "9.9.10", Standing::Confirmed);
    let Failure::Interrupted(reason) = install(&fixture.install, &fixture.work, OLD, &ready, None).unwrap_err() else { panic!("an older release is not installed over a newer one") };
    assert!(reason.contains("not newer than the installed 9.9.10"), "{reason}");
    assert!(!fixture.install.root.join(layout::app_folder_name(NEW)).exists());
    std::fs::remove_dir_all(fixture.install.root.join(layout::app_folder_name("9.9.10"))).unwrap();
    let Failure::Interrupted(reason) = install(&fixture.install, &fixture.work, "9.9.9", &ready, None).unwrap_err() else { panic!("the running version counts too") };
    assert!(reason.contains("not newer"), "{reason}");
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn the_version_that_holds_the_place_is_the_newest_folder_when_it_is_newer_than_the_running_copy_and_the_running_copy_when_it_is_not() {
    let (fixture, _) = prepared("side-held");
    assert_eq!(held(&fixture.install, OLD), OLD, "only the running version is installed");
    add(&fixture.install, "9.9.10", Standing::Pending);
    assert_eq!(held(&fixture.install, OLD), "9.9.10", "a version that was installed after this copy started");
    assert_eq!(held(&fixture.install, "9.9.11"), "9.9.11", "an older folder is not what holds the place");
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn two_copies_that_install_at_once_do_not_both_run_and_a_busy_lock_is_not_waited_for() {
    let (fixture, ready) = prepared("side-lock");
    let held = journal::lock(&fixture.work).unwrap().expect("the lock is free");
    let Failure::Interrupted(reason) = install(&fixture.install, &fixture.work, OLD, &ready, None).unwrap_err() else { panic!("a busy lock stops the install") };
    assert!(reason.contains("another Kelvin"), "{reason}");
    assert!(!fixture.install.root.join(layout::app_folder_name(NEW)).exists());
    drop(held);
    install(&fixture.install, &fixture.work, OLD, &ready, None).unwrap();
    let Failure::Interrupted(reason) = install(&fixture.install, &fixture.work, OLD, &ready, None).unwrap_err() else { panic!("the second install of the same version is refused") };
    assert!(reason.contains("not newer"), "{reason}");
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn files_that_changed_after_unpacking_even_by_one_bit_or_a_version_that_was_found_bad_are_not_installed() {
    let (fixture, ready) = prepared("side-changed");
    let staged = fixture.downloaded().join("unit").join("share").join("stock.txt");
    let mut bytes = std::fs::read(&staged).unwrap();
    bytes[0] ^= 1;
    std::fs::write(&staged, bytes).unwrap();
    let Failure::Interrupted(reason) = install(&fixture.install, &fixture.work, OLD, &ready, None).unwrap_err() else { panic!("changed files are not installed") };
    assert!(reason.contains("changed") && reason.contains("downloaded again"), "{reason}");
    assert!(!fixture.install.root.join(layout::app_folder_name(NEW)).exists() && !fixture.downloaded().exists(), "the unpacked copy that changed is deleted");
    let _ = std::fs::remove_dir_all(&fixture.directory);

    let (fixture, ready) = prepared("side-bad");
    layout::mark_bad(&fixture.install.state, NEW, "it did not open on this computer").unwrap();
    let Failure::Interrupted(reason) = install(&fixture.install, &fixture.work, OLD, &ready, None).unwrap_err() else { panic!("a version that did not open is not installed again") };
    assert!(reason.contains("did not open"), "{reason}");
    assert!(!fixture.install.root.join(layout::app_folder_name(NEW)).exists());
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn a_folder_that_is_already_in_the_way_of_the_new_version_stops_the_install_and_nothing_in_it_is_touched() {
    let (fixture, ready) = prepared("side-in-the-way");
    let target = fixture.install.root.join(layout::app_folder_name(NEW));
    std::fs::create_dir_all(&target).unwrap();
    std::fs::write(target.join("mine"), "not Kelvin's").unwrap();
    let Failure::Interrupted(reason) = install(&fixture.install, &fixture.work, OLD, &ready, None).unwrap_err() else { panic!("a folder in the way stops the install") };
    assert!(reason.contains("in the way"), "{reason}");
    assert_eq!(std::fs::read_to_string(target.join("mine")).unwrap(), "not Kelvin's");
    assert!(!layout::mark(&fixture.install.state, NEW, "pending").exists(), "no marker is written for a version that was not installed");
    assert!(fixture.downloaded().join("unit").exists(), "the download stays for the next try");
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn a_version_whose_record_cannot_be_read_is_not_installed_over() {
    let (fixture, ready) = prepared("side-unreadable-record");
    std::fs::create_dir_all(layout::mark(&fixture.install.state, NEW, "bad")).unwrap();
    let Failure::Interrupted(reason) = install(&fixture.install, &fixture.work, OLD, &ready, None).unwrap_err() else { panic!("a record that cannot be read is not a clean slate") };
    assert!(reason.contains("cannot be read"), "{reason}");
    assert!(!fixture.install.root.join(layout::app_folder_name(NEW)).exists());
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn a_crash_between_the_steps_of_an_install_leaves_the_old_version_whole_and_the_next_install_and_tidy_repair_the_rest() {
    let (fixture, ready) = prepared("side-crash");
    layout::write_mark(&fixture.install.state, NEW, "pending", "").unwrap();
    assert_eq!(versions(&fixture.install), [OLD], "a pending marker without a folder starts nothing");
    tidy(&fixture.install, &fixture.work, OLD);
    assert!(!layout::mark(&fixture.install.state, NEW, "pending").exists(), "the marker of an install that never happened is dropped");
    layout::write_mark(&fixture.install.state, NEW, "pending", "").unwrap();
    install(&fixture.install, &fixture.work, OLD, &ready, None).unwrap();
    assert_eq!((versions(&fixture.install), layout::standing(&fixture.install.state, NEW)), (vec![NEW.to_owned(), OLD.to_owned()], Standing::Pending), "an install after a crash after the marker completes");

    let leftover = fixture.downloaded();
    std::fs::create_dir_all(&leftover).unwrap();
    std::fs::write(leftover.join("ready.json"), b"{}").unwrap();
    tidy(&fixture.install, &fixture.work, NEW);
    assert!(!leftover.exists(), "the leftover of a download that was installed is deleted");
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[cfg(unix)]
#[test]
fn a_restart_starts_the_launcher_from_the_install_folder_with_the_arguments_the_folder_and_the_version_to_wait_for() {
    use std::os::unix::fs::PermissionsExt;
    let (fixture, ready) = prepared("side-relaunch");
    let report = fixture.directory.join("report");
    let launcher = layout::gui_launcher(&fixture.install.root);
    std::fs::write(&launcher, format!("#!/bin/sh\necho \"$KELVIN_UPDATE_AFTER|$1|$2|$(pwd)\" > '{}'\n", report.display())).unwrap();
    std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o755)).unwrap();
    install(&fixture.install, &fixture.work, OLD, &ready, Some(vec!["a.kicad_pro".to_owned(), "b b".to_owned()])).unwrap();
    let started = std::time::Instant::now();
    while !report.exists() && started.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(20));
    }
    let said = std::fs::read_to_string(&report).unwrap();
    let here = std::env::current_dir().unwrap().canonicalize().unwrap();
    assert_eq!(said.trim(), format!("{OLD}|a.kicad_pro|b b|{}", here.display()));
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn a_new_version_that_was_not_started_by_the_launcher_for_it_does_not_confirm_itself() {
    let (fixture, _) = prepared("side-confirm");
    let marked = || layout::mark(&fixture.install.state, NEW, "ok").exists();
    assert!(!confirm_for(&fixture.install, NEW, None) && !marked(), "a start without the launcher's variable confirms nothing");
    assert!(!confirm_for(&fixture.install, NEW, Some("9.9.8")) && !marked(), "the variable of another version confirms nothing");
    assert!(confirm_for(&fixture.install, NEW, Some(NEW)) && marked());
    assert_eq!(layout::standing(&fixture.install.state, NEW), Standing::Confirmed);
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn tidying_keeps_the_running_version_the_nearest_older_good_one_and_anything_newer_and_deletes_the_rest_only_when_it_matches_its_file_list() {
    let (fixture, _) = prepared("side-tidy");
    let install = &fixture.install;
    let oldest = add(install, "0.1.0", Standing::Confirmed);
    let older_bad = add(install, "0.1.5", Standing::Bad);
    let older = add(install, "0.2.0", Standing::Confirmed);
    let pending = add(install, "0.4.0", Standing::Pending);
    let running = install.root.join(layout::app_folder_name("0.3.0"));
    super::super::target::fake_unit(&running, "0.3.0");
    layout::confirm(&install.state, "0.3.0").unwrap();
    tidy(install, &fixture.work, "0.3.0");
    for gone in [&oldest, &older_bad, &older] {
        assert!(!gone.exists(), "{} is deleted", gone.display());
    }
    for kept in [&pending, &running, &install.unit] {
        assert!(kept.exists(), "{} stays", kept.display());
    }
    assert!(layout::mark(&install.state, "0.1.5", "bad").exists(), "the record that a version did not open stays");
    assert!(std::fs::read_dir(&install.state).unwrap().flatten().all(|entry| !entry.file_name().to_string_lossy().starts_with("retired-")));
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn a_folder_with_a_users_file_a_changed_file_or_no_readable_list_is_kept_and_the_user_is_told_about_each_once() {
    let (fixture, _) = prepared("side-keep");
    let install = &fixture.install;
    let with_file = add(install, "0.1.0", Standing::Confirmed);
    std::fs::write(with_file.join("my-notes.txt"), "a user's file").unwrap();
    let changed = add(install, "0.1.1", Standing::Confirmed);
    let mut bytes = std::fs::read(changed.join("share").join("stock.txt")).unwrap();
    bytes[0] ^= 1;
    std::fs::write(changed.join("share").join("stock.txt"), bytes).unwrap();
    let unlisted = add(install, "0.1.2", Standing::Confirmed);
    std::fs::write(unlisted.join(super::super::target::INVENTORY), "damaged\n").unwrap();
    let python = add(install, "0.1.3", Standing::Confirmed);
    std::fs::create_dir_all(python.join("share").join("__pycache__")).unwrap();
    std::fs::write(python.join("share").join("__pycache__").join("a.cpython-313.pyc"), b"python's own cache").unwrap();
    let newest = add(install, "0.3.0", Standing::Confirmed);
    layout::confirm(&install.state, "0.3.0").unwrap();
    tidy(install, &fixture.work, "0.3.0");
    for kept in [&with_file, &changed, &unlisted] {
        assert!(kept.exists(), "{} is kept", kept.display());
    }
    assert!(std::fs::read_dir(&install.state).unwrap().flatten().all(|entry| !entry.file_name().to_string_lossy().starts_with("retired-")), "the folders were put back and no retired folder is left");
    assert!(!python.exists(), "a python cache that the program made is not a user's file");
    assert_eq!(std::fs::read_to_string(with_file.join("my-notes.txt")).unwrap(), "a user's file", "the file is not lost");
    let told: Vec<String> = (0..3).flat_map(|_| notices(install)).collect();
    assert_eq!(told.len(), 3, "each kept folder is reported, one note each time the user can read one: {told:?}");
    assert!(told[0].contains("my-notes.txt") && told[0].contains("0.1.0"), "{told:?}");
    assert!(told[1].contains("stock.txt") && told[1].contains("0.1.1"), "{told:?}");
    assert!(told[2].contains("0.1.2") && told[2].contains("file list cannot be checked"), "a folder that cannot be checked is reported and not only logged: {told:?}");
    assert!(notices(install).is_empty(), "each note is shown once");
    tidy(install, &fixture.work, "0.3.0");
    assert!(notices(install).is_empty(), "and is not written again");
    assert!(newest.exists());
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn a_version_that_runs_is_never_deleted_and_a_busy_lock_stops_the_tidy() {
    let (fixture, _) = prepared("side-running");
    let install = &fixture.install;
    let old = add(install, "0.1.0", Standing::Confirmed);
    let newest = add(install, "0.3.0", Standing::Confirmed);
    layout::confirm(&install.state, "0.3.0").unwrap();
    let runs = layout::hold(&install.state, "0.1.0", Duration::from_millis(200)).unwrap();
    tidy(install, &fixture.work, "0.3.0");
    assert!(old.exists(), "a copy of that version is open");
    runs.unlock().unwrap();
    let held = journal::lock(&fixture.work).unwrap().unwrap();
    tidy(install, &fixture.work, "0.3.0");
    assert!(old.exists(), "another copy holds the lock");
    drop(held);
    tidy(install, &fixture.work, "0.3.0");
    assert!(!old.exists() && newest.exists());
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

fn retired(install: &Install, version: &str, id: &str, with_unit: Option<&str>) -> PathBuf {
    let home = install.state.join(format!("retired-{id}"));
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("from"), record(version, id)).unwrap();
    if let Some(unit_version) = with_unit {
        super::super::target::fake_unit(&home.join("unit"), unit_version);
    }
    home
}

#[test]
fn a_cleanup_that_stopped_after_it_moved_a_folder_away_is_finished_by_checking_the_files_again_before_anything_is_deleted() {
    let (fixture, _) = prepared("side-resume");
    let install = &fixture.install;
    let clean = retired(install, "0.1.0", "00000000000000a1", Some("0.1.0"));
    let edited = retired(install, "0.1.1", "00000000000000a2", Some("0.1.1"));
    std::fs::write(edited.join("unit").join("my-notes.txt"), "a user's file added after the first check").unwrap();
    let only_record = retired(install, "0.1.2", "00000000000000a3", None);
    layout::confirm(&install.state, OLD).unwrap();
    tidy(install, &fixture.work, OLD);
    assert!(!clean.exists(), "files that match their list are deleted");
    assert!(!only_record.exists(), "a record with nothing moved under it is dropped");
    assert!(!edited.exists());
    let back = install.root.join(layout::app_folder_name("0.1.1"));
    assert_eq!(std::fs::read_to_string(back.join("my-notes.txt")).unwrap(), "a user's file added after the first check", "the folder with a file that is not Kelvin's is put back whole");
    assert!(notices(install).iter().any(|text| text.contains("my-notes.txt")));
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn only_a_folder_that_the_cleanup_made_with_its_own_record_is_ever_deleted_and_never_one_that_is_named_like_a_leftover() {
    let (fixture, _) = prepared("side-ownership");
    let install = &fixture.install;
    let state = &install.state;
    let named_trash = state.join("trash-0123456789abcdef");
    std::fs::create_dir_all(named_trash.join("inner")).unwrap();
    std::fs::write(named_trash.join("inner").join("user-file"), "mine").unwrap();
    let wrong_owner = retired(install, "0.1.0", "00000000000000b1", Some("0.1.0"));
    std::fs::write(wrong_owner.join("from"), record("0.1.0", "00000000000000ff")).unwrap();
    let extra = retired(install, "0.1.1", "00000000000000b2", Some("0.1.1"));
    std::fs::write(extra.join("notes.txt"), "mine").unwrap();
    layout::confirm(state, OLD).unwrap();
    tidy(install, &fixture.work, OLD);
    for stays in [named_trash.join("inner").join("user-file"), wrong_owner.join("unit"), extra.join("notes.txt"), extra.join("unit")] {
        assert!(stays.exists(), "{} is left alone", stays.display());
    }
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn a_folder_that_is_deleted_is_checked_after_it_was_moved_away_so_a_file_added_before_the_move_is_never_lost() {
    let (fixture, _) = prepared("side-retire");
    let install = &fixture.install;
    let old = add(install, "0.1.0", Standing::Confirmed);
    let running = add(install, "0.3.0", Standing::Confirmed);
    layout::confirm(&install.state, "0.3.0").unwrap();
    retire(install, &old, "0.1.0").unwrap();
    assert!(!old.exists() && running.exists());
    assert!(std::fs::read_dir(&install.state).unwrap().flatten().all(|entry| !entry.file_name().to_string_lossy().starts_with("retired-")), "a clean folder is gone with its record");

    let busy = add(install, "0.1.1", Standing::Confirmed);
    let _runs = layout::hold(&install.state, "0.1.1", Duration::from_millis(200)).unwrap();
    assert!(retire(install, &busy, "0.1.1").unwrap_err().contains("is running"));
    assert!(busy.exists(), "a folder that a copy of Kelvin has open is not even moved");
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn a_folder_that_a_cleanup_cannot_settle_stays_where_it_is_and_the_user_is_told_where() {
    let (fixture, _) = prepared("side-stuck");
    let install = &fixture.install;
    let home = retired(install, "0.1.0", "00000000000000c1", Some("0.1.0"));
    std::fs::write(home.join("unit").join("my-notes.txt"), "mine").unwrap();
    let in_the_way = install.root.join(layout::app_folder_name("0.1.0"));
    std::fs::create_dir_all(&in_the_way).unwrap();
    std::fs::write(in_the_way.join("something"), "a folder that is not the one that was moved").unwrap();
    layout::confirm(&install.state, OLD).unwrap();
    tidy(install, &fixture.work, OLD);
    assert_eq!(std::fs::read_to_string(home.join("unit").join("my-notes.txt")).unwrap(), "mine");
    assert!(notices(install).iter().any(|text| text.contains(&home.join("unit").display().to_string())), "the note names the folder that holds the files");
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn a_version_whose_marks_cannot_be_read_is_not_cleaned_up_and_marks_and_downloads_that_nothing_needs_are_dropped() {
    let (fixture, _) = prepared("side-marks");
    let install = &fixture.install;
    let unreadable = add(install, "0.1.0", Standing::Unreadable);
    layout::confirm(&install.state, OLD).unwrap();
    layout::write_mark(&install.state, "0.1.1", "pending", "").unwrap();
    layout::write_mark(&install.state, "0.1.1", "window", "").unwrap();
    layout::write_mark(&install.state, "0.1.1", "forwarded", "").unwrap();
    layout::write_mark(&install.state, "0.1.2", "bad", "no").unwrap();
    marked_an_hour_ago(&install, "0.1.2");
    let (old_download, new_download) = (install.state.join("0.0.9"), install.state.join("9.9.8"));
    std::fs::create_dir_all(old_download.join("unit")).unwrap();
    std::fs::create_dir_all(new_download.join("unit")).unwrap();
    tidy(install, &fixture.work, OLD);
    assert!(!old_download.exists() && new_download.exists(), "a download of a version that is not newer is dropped and a newer one stays");
    assert!(unreadable.exists(), "a folder that Kelvin cannot read the standing of is kept");
    for gone in ["pending", "window", "forwarded"] {
        assert!(!layout::mark(&install.state, "0.1.1", gone).exists(), "{gone} of a version that is not installed is dropped");
    }
    assert!(layout::mark(&install.state, "0.1.2", "bad").exists() && layout::mark(&install.state, OLD, "ok").exists());
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn a_new_version_marks_the_start_of_its_window_and_a_forwarded_start_only_when_the_launcher_asked_for_it() {
    let (fixture, _) = prepared("side-launch-marks");
    let state = &fixture.install.state;
    let there = |kind: &str| layout::mark(state, NEW, kind).exists();
    mark_launch_for(&fixture.install, NEW, None, "window");
    mark_launch_for(&fixture.install, NEW, Some("9.9.8"), "window");
    assert!(!there("window"), "a start that the launcher did not watch writes nothing");
    mark_launch_for(&fixture.install, NEW, Some(NEW), "window");
    mark_launch_for(&fixture.install, NEW, Some(NEW), "forwarded");
    assert!(there("window") && there("forwarded"));
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn a_staged_copy_is_reused_only_for_the_archive_it_was_unpacked_from_and_only_while_every_file_still_matches() {
    let (fixture, _) = prepared("side-reuse");
    let folder = fixture.downloaded();
    let unit = folder.join("unit");
    let from = std::fs::read_to_string(folder.join("staged-from")).unwrap();
    assert!(staged(&folder, &from, NEW));
    assert!(!staged(&folder, &"0".repeat(64), NEW), "another archive under the same version number does not reuse it");
    assert!(!staged(&folder, &from, "9.9.10"), "and neither does another version");
    let stock = unit.join("share").join("stock.txt");
    let mut bytes = std::fs::read(&stock).unwrap();
    bytes[0] ^= 1;
    std::fs::write(&stock, bytes).unwrap();
    assert!(!staged(&folder, &from, NEW), "a file changed by one bit is not reused");
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn a_version_marked_bad_while_a_copy_of_it_is_still_starting_keeps_its_folder_until_a_later_cleanup() {
    let (fixture, _) = prepared("side-spawned-bad");
    let install = &fixture.install;
    let unit = add(install, "0.3.1", Standing::Pending);
    let program = super::super::target::app_program(&unit);
    let (real, arguments): (PathBuf, &[&str]) = if cfg!(windows) { (PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32").join("PING.EXE"), &["-n", "30", "127.0.0.1"]) } else { (PathBuf::from("/bin/sleep"), &["30"]) };
    std::fs::copy(real, &program).unwrap();
    super::super::target::write_inventory(&unit).unwrap();
    let mut spawned = std::process::Command::new(&program).args(arguments).stdout(std::process::Stdio::null()).spawn().unwrap();
    layout::mark_bad(&install.state, "0.3.1", "another copy of it did not open").unwrap();
    tidy(install, &fixture.work, OLD);
    let kept = program.exists();
    spawned.kill().unwrap();
    spawned.wait().unwrap();
    assert!(kept, "the folder was taken from under a copy that had not yet said it runs");
    marked_an_hour_ago(install, "0.3.1");
    tidy(install, &fixture.work, OLD);
    assert!(!unit.exists(), "a later cleanup removes it");
    let _ = std::fs::remove_dir_all(&fixture.directory);
}
