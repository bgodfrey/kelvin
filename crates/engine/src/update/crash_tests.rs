use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use kelvin_launcher::layout::{self, Standing};

use super::super::gate;
use super::super::{Context, fetch, prepare_in, remembered_in};
use super::super::target::{self, fake_install, fake_unit};
use super::super::tests::{NEW, OLD, build};
use super::*;

const NOTES: &str = "my-notes.txt";

fn starts(install: &Install) -> bool {
    layout::candidates(&install.root).iter().any(|candidate| candidate.standing.known_good())
}

fn found(folder: &Path, name: &str) -> bool {
    std::fs::read_dir(folder).into_iter().flatten().flatten().any(|entry| entry.file_name() == name || (entry.file_type().is_ok_and(|kind| kind.is_dir()) && found(&entry.path(), name)))
}

fn scratch(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("kelvin-crash-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn staged_release(install: &Install, work: &Work, version: &str) -> Ready {
    let folder = work.0.join(version);
    fake_unit(&folder.join("unit"), version);
    let ready = Ready { version: version.to_owned(), root: install.root.clone() };
    std::fs::write(folder.join("ready.json"), serde_json::to_vec(&ready).unwrap()).unwrap();
    std::fs::write(folder.join("staged-from"), "0").unwrap();
    ready
}

fn setup(name: &str) -> (PathBuf, Install, Work, Ready) {
    let directory = scratch(name);
    let install = fake_install(&directory, OLD);
    std::fs::write(install.unit.join(NOTES), "a user's file").unwrap();
    let work = Work(install.state.clone());
    let ready = staged_release(&install, &work, NEW);
    (directory, install, work, ready)
}

fn running_install(install: &Install, work: &Work, ready: &Ready) -> gate::Actor<Result<(), Failure>> {
    let (install, work, ready) = (install.clone(), work.clone(), ready.clone());
    gate::run(move || super::install(&install, &work, OLD, &ready, None))
}

const INSTALL_STEPS: [&str; 7] = ["install-locked", "checked", "unit-checked", "marked", "renamed", "moved", "forgotten"];

#[test]
fn a_kill_at_each_step_of_an_install_leaves_a_version_that_starts_and_the_next_start_and_update_finish_the_job() {
    let (directory, install, work, ready) = setup("install-all");
    let (done, seen) = running_install(&install, &work, &ready).finish();
    done.unwrap();
    assert_eq!(seen, INSTALL_STEPS, "the failpoints of install are the steps of the model");
    let _ = std::fs::remove_dir_all(&directory);
    for (at, step) in INSTALL_STEPS.iter().enumerate() {
        let (directory, install, work, ready) = setup(&format!("install-{at}"));
        let mut actor = running_install(&install, &work, &ready);
        for _ in 0..=at {
            actor.advance();
        }
        actor.crash();
        let moved = install.root.join(layout::app_folder_name(NEW)).exists();
        assert!(starts(&install), "no version starts after a kill at {step}");
        tidy(&install, &work, OLD);
        assert!(starts(&install) && install.unit.join(NOTES).exists(), "after a kill at {step} and the next cleanup");
        if moved {
            assert_eq!(layout::standing(&install.state, NEW), Standing::Pending, "a version that is in place is pending after a kill at {step}");
            assert_eq!(target::differences(&install.root.join(layout::app_folder_name(NEW)), true).unwrap(), Vec::<String>::new());
        }
        let again = if work.0.join(NEW).join("ready.json").exists() { ready.clone() } else { staged_release(&install, &work, NEW) };
        match super::install(&install, &work, OLD, &again, None) {
            Ok(()) => assert!(!moved, "the version was installed twice after a kill at {step}"),
            Err(Failure::Interrupted(reason)) => assert!(moved && reason.contains("not newer"), "{step}: {reason}"),
            Err(other) => panic!("{step}: {other}"),
        }
        let versions: Vec<String> = layout::candidates(&install.root).into_iter().map(|candidate| candidate.version).collect();
        assert_eq!(versions, [NEW, OLD], "after a kill at {step} and the next update");
        assert_eq!(layout::standing(&install.state, NEW), Standing::Pending);
        let _ = std::fs::remove_dir_all(&directory);
    }
}

#[test]
fn an_install_whose_rename_was_not_synced_and_is_lost_in_a_power_cut_leaves_the_staged_unit_and_a_pending_mark_that_the_next_cleanup_drops() {
    let (directory, install, work, ready) = setup("install-revert");
    let mut actor = running_install(&install, &work, &ready);
    actor.until("renamed");
    actor.crash();
    let placed = install.root.join(layout::app_folder_name(NEW));
    std::fs::rename(&placed, work.0.join(NEW).join("unit")).unwrap();
    assert!(starts(&install));
    tidy(&install, &work, OLD);
    assert!(!layout::mark(&install.state, NEW, "pending").exists(), "the pending mark of a folder that is not there is dropped");
    super::install(&install, &work, OLD, &ready, None).unwrap();
    assert_eq!(layout::standing(&install.state, NEW), Standing::Pending);
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn two_copies_that_install_at_once_do_not_both_install_and_an_older_download_never_goes_over_a_newer_version() {
    let (directory, install, work, ready) = setup("install-two");
    let older = staged_release(&install, &work, "9.9.8");
    let mut first = running_install(&install, &work, &ready);
    first.until("marked");
    let Err(Failure::Interrupted(reason)) = super::install(&install, &work, OLD, &older, None) else { panic!("the second install is refused while the first holds the lock") };
    assert!(reason.contains("another Kelvin"), "{reason}");
    let (done, _) = first.finish();
    done.unwrap();
    let Err(Failure::Interrupted(reason)) = super::install(&install, &work, OLD, &older, None) else { panic!("an older version is not installed over a newer one") };
    assert!(reason.contains("not newer"), "{reason}");
    let versions: Vec<String> = layout::candidates(&install.root).into_iter().map(|candidate| candidate.version).collect();
    assert_eq!(versions, [NEW, OLD]);
    let _ = std::fs::remove_dir_all(&directory);
}

fn tidy_setup(name: &str) -> (PathBuf, Install, Work) {
    let directory = scratch(name);
    let install = fake_install(&directory, OLD);
    let work = Work(install.state.clone());
    for version in ["0.1.0", "0.1.1", "0.3.0"] {
        fake_unit(&install.root.join(layout::app_folder_name(version)), version);
        layout::confirm(&install.state, version).unwrap();
    }
    std::fs::write(install.root.join(layout::app_folder_name("0.1.0")).join(NOTES), "a user's file").unwrap();
    (directory, install, work)
}

fn running_tidy(install: &Install, work: &Work) -> gate::Actor<()> {
    let (install, work) = (install.clone(), work.clone());
    gate::run(move || super::tidy(&install, &work, "0.3.0"))
}

fn retired_homes(install: &Install) -> Vec<PathBuf> {
    std::fs::read_dir(&install.state).unwrap().flatten().filter(|entry| entry.file_name().to_string_lossy().starts_with("retired-")).map(|entry| entry.path()).collect()
}

#[test]
fn a_kill_at_each_step_of_a_cleanup_keeps_a_version_that_starts_and_the_users_file_and_the_next_cleanup_finishes() {
    let (directory, install, work) = tidy_setup("tidy-all");
    let ((), seen) = running_tidy(&install, &work).finish();
    assert!(!install.root.join(layout::app_folder_name("0.1.1")).exists() && install.root.join(layout::app_folder_name("0.1.0")).join(NOTES).exists());
    let expected = ["tidy-locked", "resumed", "downloads-dropped", "stale-dropped"].into_iter().chain(["retire-claimed", "retire-home", "retire-recorded", "retire-moved", "retire-synced", "settle-checked", "unit-condemned", "unit-removed"]).chain(["retire-claimed", "retire-home", "retire-recorded", "retire-moved", "retire-synced", "settle-checked", "put-back"]);
    assert_eq!(seen, expected.collect::<Vec<_>>(), "the failpoints of tidy are the steps of the model");
    let _ = std::fs::remove_dir_all(&directory);
    for at in 0..seen.len() {
        let (directory, install, work) = tidy_setup(&format!("tidy-{at}"));
        let mut actor = running_tidy(&install, &work);
        for _ in 0..=at {
            actor.advance();
        }
        actor.crash();
        assert!(starts(&install) && layout::candidates(&install.root).iter().any(|candidate| candidate.version == "0.3.0"), "no version starts after a kill at step {at} ({})", seen[at]);
        assert!(found(&install.root, NOTES), "the user's file was lost by a kill at step {at} ({})", seen[at]);
        super::tidy(&install, &work, "0.3.0");
        assert!(found(&install.root, NOTES), "the user's file was lost by the cleanup after a kill at step {at} ({})", seen[at]);
        assert!(install.root.join(layout::app_folder_name("0.1.0")).join(NOTES).exists(), "the folder with the user's file is back in place after a kill at step {at} ({})", seen[at]);
        assert!(!install.root.join(layout::app_folder_name("0.1.1")).exists(), "the clean old version is deleted after a kill at step {at} ({})", seen[at]);
        assert_eq!(retired_homes(&install), Vec::<PathBuf>::new(), "a retired folder is left after a kill at step {at} ({})", seen[at]);
        let _ = std::fs::remove_dir_all(&directory);
    }
}

fn prepare_actor(fixture: &super::super::tests::Fixture) -> gate::Actor<Result<Ready, Failure>> {
    let (release, install, work, key) = (fixture.release.clone(), fixture.install.clone(), fixture.work.clone(), fixture.key);
    gate::run(move || {
        let context = Context { running: OLD, install: &install, work: &work, key: &key, stop: &AtomicBool::new(false), chunk: fetch::CHUNK, pauses: &[] };
        prepare_in(&release, &context)
    })
}

#[test]
fn a_kill_at_each_step_of_a_download_and_unpack_leaves_the_running_version_whole_and_the_next_run_finishes_the_download() {
    let fixture = build("crash-prepare-all", NEW);
    let (ready, seen) = prepare_actor(&fixture).finish();
    ready.unwrap();
    let steps = ["downloaded", "archive-verified", "from-forgotten", "unit-forgotten", "extracted", "synced", "unit-staged", "from-written", "ready-written"];
    assert_eq!(seen, steps, "the failpoints of the download are the steps of the model");
    let _ = std::fs::remove_dir_all(&fixture.directory);
    for (at, step) in steps.iter().enumerate() {
        let fixture = build(&format!("crash-prepare-{at}"), NEW);
        let mut actor = prepare_actor(&fixture);
        for _ in 0..=at {
            actor.advance();
        }
        actor.crash();
        fixture.untouched();
        if let Some(offered) = remembered_in(&fixture.work, &fixture.install.root, OLD) {
            let unit = fixture.work.0.join(&offered.version).join("unit");
            assert_eq!(target::differences(&unit, true).unwrap(), Vec::<String>::new(), "a version that is offered after a kill at {step} is whole");
        }
        let ready = fixture.prepare(&fixture.key).unwrap_or_else(|failure| panic!("the next download after a kill at {step}: {failure}"));
        super::install(&fixture.install, &fixture.work, OLD, &ready, None).unwrap();
        assert_eq!(target::differences(&fixture.install.root.join(layout::app_folder_name(NEW)), true).unwrap(), Vec::<String>::new(), "after a kill at {step}");
        let _ = std::fs::remove_dir_all(&fixture.directory);
    }
}

const SETTLE_HOME: &str = "KELVIN_CRASH_SETTLE_HOME";
const BULK: &str = "bulk";

fn bulk_unit(unit: &Path, version: &str) {
    fake_unit(unit, version);
    for folder in 0..40 {
        let inside = unit.join("share").join(BULK).join(format!("d{folder}"));
        std::fs::create_dir_all(&inside).unwrap();
        for file in 0..150 {
            std::fs::write(inside.join(format!("f{file}")), b"x").unwrap();
        }
    }
    target::write_inventory(unit).unwrap();
}

fn settle_in_child(home: &Path) {
    let state = home.parent().unwrap().to_path_buf();
    let root = state.parent().unwrap().to_path_buf();
    let install = Install { unit: root.join(layout::app_folder_name("0.3.0")), root, state };
    settle(&install, home, "0.1.1");
}

#[test]
fn a_kill_in_the_middle_of_deleting_a_retired_folder_leaves_nothing_that_the_next_cleanup_cannot_remove() {
    if let Ok(home) = std::env::var(SETTLE_HOME) {
        settle_in_child(Path::new(&home));
        return;
    }
    for (name, remaining) in [("first", 39), ("last", 8)] {
        let directory = scratch(&format!("settle-{name}"));
        let install = fake_install(&directory, OLD);
        let work = Work(install.state.clone());
        fake_unit(&install.root.join(layout::app_folder_name("0.3.0")), "0.3.0");
        layout::confirm(&install.state, "0.3.0").unwrap();
        let id = journal::fresh_id();
        let home = install.state.join(format!("{RETIRED}{id}"));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("from"), record("0.1.1", &id)).unwrap();
        bulk_unit(&home.join("unit"), "0.1.1");
        let test = format!("{}::a_kill_in_the_middle_of_deleting_a_retired_folder_leaves_nothing_that_the_next_cleanup_cannot_remove", module_path!().split_once("::").unwrap().1);
        let mut child = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", &test, "--nocapture", "--test-threads=1"]).env(SETTLE_HOME, &home).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
        let started = std::time::Instant::now();
        while !["unit", "deleting"].iter().any(|folder| std::fs::read_dir(home.join(folder).join("share").join(BULK)).is_ok_and(|entries| entries.count() <= remaining)) {
            assert!(child.try_wait().unwrap().is_none() && started.elapsed().as_secs() < 60, "the child ended before its deletion could be seen ({name})");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(home.exists(), "the kill came after the deletion ended ({name})");
        super::tidy(&install, &work, "0.3.0");
        assert_eq!(retired_homes(&install), Vec::<PathBuf>::new(), "a retired folder is left after a kill with {remaining} subfolders left to delete ({name})");
        assert!(starts(&install));
        let _ = std::fs::remove_dir_all(&directory);
    }
}
