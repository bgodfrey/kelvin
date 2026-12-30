#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use super::*;
use crate::update::journal::Work;
use crate::update::target::{fake_unit, lock_beside};

const LIMITS: Limits = Limits { exit: Duration::from_millis(400), verify: trusting };

fn trusting(_: &Path) -> Result<(), String> {
    Ok(())
}

fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("kelvin-swap-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn root_of(parent: &Path) -> PathBuf {
    parent.join("apps").join(if cfg!(target_os = "macos") { "Kelvin.app" } else { "Kelvin" })
}

fn seen_version(root: &Path) -> String {
    installed_version(root).unwrap_or_else(|_| "nothing".to_owned())
}

fn program(root: &Path, which: &str, script: &str) {
    let path = if which == "cli" { cli_program(root) } else { app_program(root) };
    std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

struct Setup {
    parent: PathBuf,
    work: Work,
    txn: Txn,
}

fn setup(name: &str, relaunch: Option<Vec<String>>) -> Setup {
    let parent = folder(name);
    let work = Work(parent.join("cache"));
    let txn = Txn::new("0.3.0", "0.2.1", &root_of(&parent), relaunch);
    fake_unit(&txn.root, "0.2.1");
    program(&txn.root, "cli", "exit 0");
    program(&txn.root, "app", "exit 0");
    std::fs::create_dir_all(work.0.join("0.3.0")).unwrap();
    std::fs::write(work.0.join("0.3.0").join("ready.json"), b"{}").unwrap();
    Setup { parent, work, txn }
}

fn new_version(cli: &str, app: &str) -> impl FnOnce(&Txn) -> Result<(), Stop> {
    let (cli, app) = (cli.to_owned(), app.to_owned());
    move |txn| {
        fake_unit(&txn.staged(), "0.3.0");
        program(&txn.staged(), "cli", &cli);
        program(&txn.staged(), "app", &app);
        Ok(())
    }
}

fn install(setup: &Setup, previous: &Path, limits: &Limits, fill: impl FnOnce(&Txn) -> Result<(), Stop>) -> Result<(), String> {
    std::fs::create_dir_all(&setup.work.0).unwrap();
    let guard = journal::lock(&setup.work).unwrap().expect("the lock is free");
    journal::write(&guard, &setup.txn).unwrap();
    run(&guard, setup.txn.clone(), limits, previous, fill)
}

fn log_of(setup: &Setup) -> String {
    std::fs::read_to_string(setup.work.log()).unwrap_or_default()
}

fn request_left(setup: &Setup) -> bool {
    let guard = journal::lock(&setup.work).unwrap().unwrap();
    journal::read(&guard).unwrap().is_some()
}

fn wait_for(path: &Path) -> bool {
    let started = Instant::now();
    while !path.exists() && started.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(20));
    }
    path.exists()
}

#[test]
fn a_new_version_replaces_the_install_in_one_exchange_and_the_old_one_is_kept_whole_in_the_previous_folder() {
    let setup = setup("replace", None);
    let previous = setup.parent.join("previous");
    install(&setup, &previous, &LIMITS, new_version("exit 0", "exit 0")).unwrap();
    let kept = previous.join("Kelvin-0.2.1.app");
    assert_eq!((seen_version(&setup.txn.root), seen_version(&kept)), ("0.3.0".to_owned(), "0.2.1".to_owned()));
    assert!(!setup.txn.stage().exists(), "the folder of this install is gone");
    assert!(!setup.work.0.join("0.3.0").exists(), "the download is deleted");
    assert!(!request_left(&setup), "the request is answered");
    assert!(log_of(&setup).contains("the new version is in place"));
    let _ = std::fs::remove_dir_all(&setup.parent);
}

#[test]
fn the_new_version_is_started_after_the_exchange_with_the_arguments_and_in_the_folder_of_the_request() {
    let setup = setup("relaunch", Some(vec!["a.kicad_pro".to_owned(), "b b".to_owned()]));
    let report = setup.parent.join("report");
    let app = format!("[ \"$1\" = --version ] && exit 0; echo \"$1|$2|$(pwd)\" > '{}'", report.display());
    install(&setup, &setup.parent.join("previous"), &LIMITS, new_version("exit 0", &app)).unwrap();
    assert!(wait_for(&report));
    std::thread::sleep(Duration::from_millis(100));
    let said = std::fs::read_to_string(&report).unwrap();
    let here = setup.txn.cwd.clone().unwrap().canonicalize().unwrap();
    assert_eq!(said.trim(), format!("a.kicad_pro|b b|{}", here.display()));
    let _ = std::fs::remove_dir_all(&setup.parent);
}

#[test]
fn an_earlier_previous_version_is_deleted_only_when_it_is_still_whole_and_nothing_else_in_the_folder_is_touched() {
    let setup = setup("prune", None);
    let previous = setup.parent.join("previous");
    for version in ["0.1.0", "0.1.5"] {
        fake_unit(&previous.join(format!("Kelvin-{version}.app")), version);
    }
    std::fs::write(previous.join("notes.txt"), "mine").unwrap();
    fn whole_unless_edited(app: &Path) -> Result<(), String> {
        if app.ends_with("Kelvin-0.1.5.app") { Err("a file was added".to_owned()) } else { Ok(()) }
    }
    install(&setup, &previous, &Limits { exit: LIMITS.exit, verify: whole_unless_edited }, new_version("exit 0", "exit 0")).unwrap();
    assert!(!previous.join("Kelvin-0.1.0.app").exists(), "a whole earlier previous version is deleted");
    assert!(previous.join("Kelvin-0.1.5.app").exists(), "an earlier previous version that fails the check stays");
    assert!(previous.join("Kelvin-0.2.1.app").exists());
    assert_eq!(std::fs::read_to_string(previous.join("notes.txt")).unwrap(), "mine");
    assert!(log_of(&setup).contains("Kelvin-0.1.5.app was kept: a file was added"));
    let _ = std::fs::remove_dir_all(&setup.parent);
}

#[test]
fn a_previous_version_of_the_same_number_that_stays_is_not_overwritten() {
    let setup = setup("same-number", None);
    let previous = setup.parent.join("previous");
    fake_unit(&previous.join("Kelvin-0.2.1.app"), "0.2.1");
    std::fs::write(previous.join("Kelvin-0.2.1.app").join("mine.txt"), "mine").unwrap();
    fn never_whole(_: &Path) -> Result<(), String> {
        Err("edited".to_owned())
    }
    install(&setup, &previous, &Limits { exit: LIMITS.exit, verify: never_whole }, new_version("exit 0", "exit 0")).unwrap();
    assert_eq!(std::fs::read_to_string(previous.join("Kelvin-0.2.1.app").join("mine.txt")).unwrap(), "mine");
    assert_eq!(seen_version(&previous.join("Kelvin-0.2.1-2.app")), "0.2.1");
    let _ = std::fs::remove_dir_all(&setup.parent);
}

#[test]
fn a_previous_folder_that_cannot_be_made_leaves_the_old_version_in_the_folder_of_the_install_and_the_new_one_in_place() {
    let setup = setup("no-previous", None);
    let blocked = setup.parent.join("blocked");
    std::fs::write(&blocked, "a file").unwrap();
    install(&setup, &blocked.join("previous"), &LIMITS, new_version("exit 0", "exit 0")).unwrap();
    assert_eq!((seen_version(&setup.txn.root), seen_version(&setup.txn.staged())), ("0.3.0".to_owned(), "0.2.1".to_owned()));
    assert!(log_of(&setup).contains("the previous version stays in"));
    let _ = std::fs::remove_dir_all(&setup.parent);
}

#[test]
fn an_install_waits_while_a_copy_of_kelvin_is_open_then_changes_nothing_opens_kelvin_again_with_the_reason_and_is_not_blamed_on_the_release() {
    let setup = setup("open", Some(vec!["a.kicad_pro".to_owned()]));
    let report = setup.parent.join("report");
    program(&setup.txn.root, "app", &format!("echo \"$1\" > '{}'", report.display()));
    let _open = journal::join(&lock_beside(&setup.txn.root), Duration::from_millis(100)).unwrap();
    let reason = install(&setup, &setup.parent.join("previous"), &LIMITS, new_version("exit 0", "exit 0")).unwrap_err();
    assert!(reason.contains("still open"), "{reason}");
    assert_eq!(seen_version(&setup.txn.root), "0.2.1");
    assert!(!setup.txn.stage().exists() && !request_left(&setup));
    assert!(!setup.work.refused().exists());
    assert!(wait_for(&report), "the installed version opens again");
    assert!(std::fs::read_to_string(setup.work.stopped()).unwrap().starts_with("0.3.0\tanother Kelvin is still open"), "and can say why nothing changed");
    let _ = std::fs::remove_dir_all(&setup.parent);
}

#[test]
fn a_release_that_is_not_newer_than_the_installed_version_is_left_alone_before_anything_is_built() {
    let mut setup = setup("not-newer", None);
    setup.txn = Txn::new("0.2.0", "0.2.1", &root_of(&setup.parent), None);
    let reason = install(&setup, &setup.parent.join("previous"), &LIMITS, |_| panic!("nothing is unpacked for a release that is not newer")).unwrap_err();
    assert!(reason.contains("0.2.0 is not newer than the installed 0.2.1"), "{reason}");
    assert_eq!(seen_version(&setup.txn.root), "0.2.1");
    let _ = std::fs::remove_dir_all(&setup.parent);
}

#[test]
fn an_install_that_another_update_replaced_while_this_one_unpacked_is_not_exchanged() {
    let setup = setup("raced", None);
    let root = setup.txn.root.clone();
    let reason = install(&setup, &setup.parent.join("previous"), &LIMITS, move |txn| {
        new_version("exit 0", "exit 0")(txn)?;
        fake_unit(&root, "0.2.9");
        Ok(())
    })
    .unwrap_err();
    assert!(reason.contains("no longer the 0.2.1"), "{reason}");
    assert_eq!(seen_version(&setup.txn.root), "0.2.9");
    assert!(!setup.txn.stage().exists() && !request_left(&setup));
    let _ = std::fs::remove_dir_all(&setup.parent);
}

#[test]
fn a_stage_that_fails_changes_nothing_and_records_a_refusal_only_for_a_bad_package() {
    let setup = setup("stage-fails", None);
    let reason = install(&setup, &setup.parent.join("previous"), &LIMITS, |_| Err(Stop { refuse: true, reason: "the package is damaged".to_owned() })).unwrap_err();
    assert_eq!(reason, "the package is damaged");
    assert_eq!(seen_version(&setup.txn.root), "0.2.1");
    assert!(std::fs::read_to_string(setup.work.refused()).unwrap().starts_with("0.3.0\tthe package is damaged"));
    assert!(!setup.txn.stage().exists() && !request_left(&setup));

    let other = Setup { txn: Txn::new("0.3.0", "0.2.1", &root_of(&setup.parent), None), ..setup };
    std::fs::remove_file(other.work.refused()).unwrap();
    install(&other, &other.parent.join("previous"), &LIMITS, |_| Err(Stop { refuse: false, reason: "the disk is full".to_owned() })).unwrap_err();
    assert!(!other.work.refused().exists(), "a fault of this computer is not held against the release");
    let _ = std::fs::remove_dir_all(&other.parent);
}

#[test]
fn a_new_version_whose_program_stops_at_once_is_refused_and_one_that_cannot_be_started_is_not_blamed_on_the_release() {
    let setup = setup("smoke", None);
    let reason = install(&setup, &setup.parent.join("previous"), &LIMITS, new_version("exit 3", "exit 0")).unwrap_err();
    assert!(reason.contains("stopped at once"), "{reason}");
    assert_eq!(seen_version(&setup.txn.root), "0.2.1");
    assert!(std::fs::read_to_string(setup.work.refused()).unwrap().starts_with("0.3.0\t"));
    assert!(!setup.txn.stage().exists());

    let again = Setup { txn: Txn::new("0.3.0", "0.2.1", &root_of(&setup.parent), None), ..setup };
    std::fs::remove_file(again.work.refused()).unwrap();
    let reason = install(&again, &again.parent.join("previous"), &LIMITS, |txn| {
        new_version("exit 0", "exit 0")(txn)?;
        std::fs::set_permissions(app_program(&txn.staged()), std::fs::Permissions::from_mode(0o644)).unwrap();
        Ok(())
    })
    .unwrap_err();
    assert!(reason.contains("cannot be started on this computer"), "{reason}");
    assert!(!again.work.refused().exists());
    assert_eq!(seen_version(&again.txn.root), "0.2.1");
    let _ = std::fs::remove_dir_all(&again.parent);
}

#[cfg(target_os = "macos")]
mod signed {
    use super::*;

    fn signed_app(path: &Path, version: &str) {
        fake_unit(path, version);
        for program in [app_program(path), cli_program(path)] {
            std::fs::copy("/usr/bin/true", program).unwrap();
        }
        let status = std::process::Command::new("codesign").args(["--force", "--sign", "-"]).arg(path).status().unwrap();
        assert!(status.success(), "the test app is signed ad hoc");
    }

    #[test]
    fn a_previous_version_with_a_file_added_to_it_breaks_its_seal_and_is_kept_while_an_untouched_one_is_deleted() {
        let setup = setup("real-seal", None);
        let previous = setup.parent.join("previous");
        signed_app(&previous.join("Kelvin-0.1.0.app"), "0.1.0");
        signed_app(&previous.join("Kelvin-0.1.5.app"), "0.1.5");
        std::fs::write(previous.join("Kelvin-0.1.5.app").join("Contents").join("my-notes.txt"), "mine").unwrap();
        install(&setup, &previous, &Limits { exit: LIMITS.exit, verify: intact }, new_version("exit 0", "exit 0")).unwrap();
        assert!(!previous.join("Kelvin-0.1.0.app").exists(), "an untouched previous version is deleted");
        assert_eq!(std::fs::read_to_string(previous.join("Kelvin-0.1.5.app").join("Contents").join("my-notes.txt")).unwrap(), "mine", "a user's file keeps the version it was added to");
        let _ = std::fs::remove_dir_all(&setup.parent);
    }
}
