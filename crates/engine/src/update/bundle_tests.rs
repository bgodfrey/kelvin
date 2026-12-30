use std::process::Command;

use ed25519_compact::{KeyPair, Seed};

use super::super::target::{fake_unit, installed_version};
use super::*;

const NEW: &str = "9.9.9";
const OLD: &str = "0.2.1";

struct Fixture {
    directory: PathBuf,
    root: PathBuf,
    work: Work,
    key: PublicKey,
}

fn pair() -> KeyPair {
    KeyPair::from_seed(Seed::from_slice(&[5; 32]).unwrap())
}

fn tar() -> PathBuf {
    if cfg!(windows) { PathBuf::from(std::env::var_os("SystemRoot").unwrap_or("C:\\Windows".into())).join("System32").join("tar.exe") } else { PathBuf::from("tar") }
}

fn like_ditto(archive: &Path, container: &Path, name: &std::ffi::OsStr, _version: &str, _scratch: &Path) -> Result<PathBuf, unpack::Fault> {
    let fault = |error: String| unpack::Fault::Io(error);
    let status = Command::new(tar()).arg("-xf").arg(archive).arg("-C").arg(container).status().map_err(|error| fault(error.to_string()))?;
    if !status.success() {
        return Err(fault("the archive could not be read".to_owned()));
    }
    let staged = container.join(name);
    std::fs::rename(container.join("Kelvin"), &staged).map_err(|error| fault(error.to_string()))?;
    Ok(staged)
}

fn build(name: &str, package_version: &str) -> Fixture {
    let directory = std::env::temp_dir().join(format!("kelvin-bundle-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    fake_unit(&directory.join("package").join("Kelvin"), package_version);
    let work = Work(directory.join("cache"));
    let folder = work.0.join(NEW);
    std::fs::create_dir_all(&folder).unwrap();
    let asset = unpack::ASSET.unwrap();
    assert!(Command::new(tar()).arg("-cJf").arg(folder.join(asset)).arg("-C").arg(directory.join("package")).arg("Kelvin").status().unwrap().success());
    let sums = format!("{}  {asset}\n", trust::hash_of(&folder.join(asset)).unwrap());
    std::fs::write(folder.join("SHA256SUMS"), &sums).unwrap();
    let signature: String = pair().sk.sign(sums.as_bytes(), None).iter().map(|byte| format!("{byte:02x}")).collect();
    std::fs::write(folder.join("SHA256SUMS.sig"), format!("{signature}\n")).unwrap();
    let root = directory.join("installed").join("Kelvin");
    fake_unit(&root, OLD);
    Fixture { root, work, key: pair().pk, directory }
}

fn backdate(work: &Work) {
    let file = std::fs::OpenOptions::new().write(true).open(work.journal()).unwrap();
    file.set_modified(std::time::SystemTime::now() - Duration::from_secs(3600)).unwrap();
}

impl Fixture {
    fn transaction(&self) -> Txn {
        Txn::new(NEW, OLD, &self.root, None)
    }

    fn lock(&self) -> Guard {
        journal::lock(&self.work).unwrap().expect("the install lock is free")
    }

    fn install(&self) -> Install {
        Install { root: self.root.clone(), unit: self.root.clone(), state: self.work.0.clone() }
    }

    fn previous(&self) -> PathBuf {
        self.directory.join("previous")
    }

    fn exchanged(&self, guard: &Guard) -> Txn {
        let txn = self.transaction();
        std::fs::create_dir_all(txn.stage()).unwrap();
        fake_unit(&txn.staged(), OLD);
        fake_unit(&self.root, NEW);
        journal::write(guard, &txn).unwrap();
        backdate(&self.work);
        txn
    }

    fn recover(&self) {
        recover_in(&self.install(), &self.work, Ok(self.previous()), &|_| Ok(()));
    }

    fn fill(&self, txn: &Txn) -> Result<(), Stop> {
        std::fs::create_dir_all(txn.stage()).unwrap();
        fill(&self.work, &self.key, txn, like_ditto)
    }
}

#[test]
fn the_installer_copies_the_verified_archive_into_the_folder_of_its_own_request_and_unpacks_that_copy() {
    let fixture = build("fill", NEW);
    let txn = fixture.transaction();
    fixture.fill(&txn).unwrap_or_else(|stop| panic!("{}", stop.reason));
    assert_eq!(installed_version(&txn.staged()).unwrap(), NEW);
    assert!(txn.stage().join("archive").is_file(), "the archive that was unpacked is the private copy that was hashed");
    assert_eq!(installed_version(&fixture.root).unwrap(), OLD);
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn an_app_that_was_unpacked_early_is_installed_without_the_archive_and_a_damaged_one_is_unpacked_again_from_it() {
    for damaged in [false, true] {
        let fixture = build("early", NEW);
        let folder = fixture.work.0.join(NEW);
        let archive = folder.join(unpack::ASSET.unwrap());
        let hash = trust::hash_of(&archive).unwrap();
        unpack_early(&folder, &archive, &hash, NEW, &fixture.work.0, like_ditto).unwrap();
        if damaged {
            std::fs::write(folder.join("unit").join(EARLY).join("VERSION"), "9.9.8\n").unwrap();
        } else {
            std::fs::remove_file(&archive).unwrap();
        }
        let txn = fixture.transaction();
        fixture.fill(&txn).unwrap_or_else(|stop| panic!("damaged {damaged}: {}", stop.reason));
        assert_eq!(installed_version(&txn.staged()).unwrap(), NEW, "damaged {damaged}");
        assert_eq!(txn.stage().join("archive").exists(), damaged, "the archive is read only when the early copy cannot be used");
        let _ = std::fs::remove_dir_all(&fixture.directory);
    }
}

#[test]
fn an_archive_changed_after_the_download_check_a_changed_sums_file_or_an_unreadable_archive_never_unpacks() {
    let fixture = build("fill-changed", NEW);
    let archive = fixture.work.0.join(NEW).join(unpack::ASSET.unwrap());
    let mut bytes = std::fs::read(&archive).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 1;
    std::fs::write(&archive, bytes).unwrap();
    let txn = fixture.transaction();
    let stop = fixture.fill(&txn).unwrap_err();
    assert!(stop.refuse && stop.reason.contains("checksum"), "{}", stop.reason);
    assert_eq!(std::fs::read_dir(txn.stage()).unwrap().count(), 1, "only the private copy was made, and nothing was unpacked from it");
    let _ = std::fs::remove_dir_all(&fixture.directory);

    let fixture = build("fill-sums", NEW);
    std::fs::write(fixture.work.0.join(NEW).join("SHA256SUMS"), format!("{}  {}\n", "0".repeat(64), unpack::ASSET.unwrap())).unwrap();
    let stop = fixture.fill(&fixture.transaction()).unwrap_err();
    assert!(stop.refuse && stop.reason.contains("signature"), "{}", stop.reason);
    let _ = std::fs::remove_dir_all(&fixture.directory);

    let fixture = build("fill-missing", NEW);
    std::fs::remove_file(fixture.work.0.join(NEW).join(unpack::ASSET.unwrap())).unwrap();
    let stop = fixture.fill(&fixture.transaction()).unwrap_err();
    assert!(!stop.refuse, "a read error is not a verdict on the release: {}", stop.reason);
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn a_package_that_says_it_is_another_version_is_a_verdict_on_the_release() {
    let fixture = build("fill-version", "0.2.5");
    let stop = fixture.fill(&fixture.transaction()).unwrap_err();
    assert!(stop.refuse && stop.reason.contains("says it is version"), "{}", stop.reason);
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn a_helper_runs_only_the_request_it_was_started_for_and_only_in_the_folder_of_its_own_install() {
    let fixture = build("claimed", NEW);
    let guard = fixture.lock();
    assert_eq!(claimed(&guard, "0000000000000000").unwrap_err(), "there is no update waiting");
    let txn = fixture.transaction();
    journal::write(&guard, &txn).unwrap();
    assert!(claimed(&guard, "0000000000000000").unwrap_err().contains("no longer the one waiting"), "a request that another copy replaced is not run by this helper");
    assert!(claimed(&guard, &txn.id).unwrap_err().contains("another install"), "the work folder of this fixture is not the state folder of that root");
    let (one, two) = (fixture.directory.join("a").join("Kelvin"), fixture.directory.join("b").join("Kelvin"));
    let owned = |root: &Path| Txn::new(NEW, OLD, root, None);
    assert!(belongs_here(&owned(&one), &Work(target::bundle_state(&one).unwrap())));
    assert!(!belongs_here(&owned(&one), &Work(target::bundle_state(&two).unwrap())), "a request that names another install is not run by this install's helper");
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn a_new_request_waits_for_a_young_one_and_for_an_interrupted_stage_and_replaces_an_abandoned_one() {
    let fixture = build("publish", NEW);
    let guard = fixture.lock();
    let ready = Ready { version: NEW.to_owned(), root: fixture.root.clone() };
    let first = publish(&guard, &fixture.root, &ready, None).unwrap();
    let Err(Failure::Interrupted(reason)) = publish(&guard, &fixture.root, &ready, None) else { panic!("a request that was just made is not replaced") };
    assert!(reason.contains("started a moment ago"), "{reason}");
    backdate(&fixture.work);
    std::fs::create_dir_all(first.stage()).unwrap();
    let Err(Failure::Interrupted(reason)) = publish(&guard, &fixture.root, &ready, None) else { panic!("an interrupted stage is repaired first") };
    assert!(reason.contains("interrupted"), "{reason}");
    std::fs::remove_dir_all(first.stage()).unwrap();
    let second = publish(&guard, &fixture.root, &ready, None).unwrap();
    assert_ne!(second.id, first.id);
    assert_eq!(journal::read(&guard).unwrap().unwrap().id, second.id);
    let older = Ready { version: "0.2.0".to_owned(), root: fixture.root.clone() };
    backdate(&fixture.work);
    let Err(Failure::Interrupted(reason)) = publish(&guard, &fixture.root, &older, None) else { panic!("an older version is not installed over a newer one") };
    assert!(reason.contains("not newer than the installed"), "{reason}");
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn a_helper_that_cannot_start_clears_the_request_and_says_so() {
    let fixture = build("no-helper", NEW);
    let ready = Ready { version: NEW.to_owned(), root: fixture.root.clone() };
    let Err(Failure::Interrupted(reason)) = install(&fixture.install(), &fixture.work, &ready, None) else { panic!("a program that cannot run cannot be the helper") };
    assert!(!reason.is_empty());
    let guard = fixture.lock();
    assert!(journal::read(&guard).unwrap().is_none(), "the request is removed, so the next try is not blocked by it");
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn an_update_whose_old_version_is_still_installed_or_whose_new_version_has_no_leftover_is_cleaned_and_the_request_is_cleared() {
    let fixture = build("recover-clean", NEW);
    let guard = fixture.lock();
    let txn = Txn::new(NEW, OLD, &fixture.root, Some(Vec::new()));
    std::fs::create_dir_all(txn.stage()).unwrap();
    fake_unit(&txn.staged(), NEW);
    journal::write(&guard, &txn).unwrap();
    backdate(&fixture.work);
    drop(guard);
    fixture.recover();
    assert_eq!((txn.stage().exists(), installed_version(&fixture.root).unwrap()), (false, OLD.to_owned()), "a helper that stopped before the exchange leaves the old version whole");
    assert!(std::fs::read_to_string(fixture.work.stopped()).unwrap().starts_with(NEW), "the user hears that the update they asked for did not finish");
    assert!(!fixture.work.journal().exists());

    let guard = fixture.lock();
    let txn = fixture.exchanged(&guard);
    std::fs::remove_dir_all(txn.staged()).unwrap();
    drop(guard);
    fixture.recover();
    assert_eq!((txn.stage().exists(), fixture.work.journal().exists()), (false, false), "a helper that stopped after it moved the old version away leaves only the empty folder");
    assert_eq!(installed_version(&fixture.root).unwrap(), NEW);
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn a_helper_that_stopped_after_the_exchange_leaves_the_new_version_in_place_and_the_old_one_is_moved_to_the_previous_folder() {
    let fixture = build("recover-retire", NEW);
    let guard = fixture.lock();
    let txn = fixture.exchanged(&guard);
    drop(guard);
    fixture.recover();
    assert_eq!(installed_version(&fixture.root).unwrap(), NEW);
    assert_eq!(installed_version(&fixture.previous().join(format!("Kelvin-{OLD}.app"))).unwrap(), OLD);
    assert!(!txn.stage().exists() && !fixture.work.journal().exists());
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn an_install_in_a_state_that_kelvin_does_not_recognise_keeps_every_folder_and_the_request() {
    let fixture = build("recover-unknown", NEW);
    let guard = fixture.lock();
    let txn = fixture.exchanged(&guard);
    drop(guard);
    std::fs::write(fixture.root.join("VERSION"), "9.9.10\n").unwrap();
    fixture.recover();
    assert!(txn.staged().exists() && fixture.work.journal().exists(), "an install that someone replaced by hand is not touched");
    assert!(std::fs::read_to_string(fixture.work.log()).unwrap().contains(&txn.stage().display().to_string()));
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn a_request_that_a_helper_is_about_to_take_or_one_that_names_another_install_or_one_while_kelvin_is_open_is_not_touched() {
    let fixture = build("recover-hands-off", NEW);
    let guard = fixture.lock();
    let txn = fixture.transaction();
    std::fs::create_dir_all(txn.stage()).unwrap();
    journal::write(&guard, &txn).unwrap();
    drop(guard);
    fixture.recover();
    assert!(txn.stage().exists() && fixture.work.journal().exists(), "a young request belongs to the helper that was just started");

    backdate(&fixture.work);
    let open = journal::join(&target::lock_beside(&fixture.root), Duration::from_millis(100)).unwrap();
    fixture.recover();
    assert!(txn.stage().exists() && fixture.work.journal().exists(), "an install that a copy of Kelvin has open is not repaired under it");
    drop(open);

    let other = fixture.directory.join("elsewhere").join("Kelvin");
    fake_unit(&other, OLD);
    let guard = fixture.lock();
    let theirs = Txn::new(NEW, OLD, &other, None);
    std::fs::create_dir_all(theirs.stage()).unwrap();
    journal::write(&guard, &theirs).unwrap();
    backdate(&fixture.work);
    drop(guard);
    fixture.recover();
    assert!(theirs.stage().exists() && std::fs::read_to_string(fixture.work.journal()).unwrap().contains(&theirs.id), "a request for another install is left to that install");
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn tidying_removes_only_what_the_updater_made_and_no_longer_needs_and_nothing_when_the_record_cannot_be_read() {
    let fixture = build("tidy", NEW);
    let work = &fixture.work;
    let version = |name: &str| {
        let folder = work.0.join(name);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    };
    let (old, current, newer, refused, waiting) = (version("0.2.0"), version(OLD), version("9.9.8"), version("9.9.7"), version(NEW));
    swap::refuse(&work.refused(), "9.9.7", "it did not open");
    let guard = fixture.lock();
    journal::write(&guard, &fixture.transaction()).unwrap();
    let (helper, mount) = (version("helper-4242"), version("mount-4242"));
    let stranger = work.0.join("notes.txt");
    std::fs::write(&stranger, b"keep").unwrap();
    drop(guard);
    std::fs::write(work.journal(), b"damaged record").unwrap();
    tidy(work, OLD);
    for kept in [&old, &refused, &helper, &mount] {
        assert!(kept.exists(), "{} stays while the record cannot be read", kept.display());
    }
    assert!(work.0.join("transaction.damaged").exists(), "the damaged record was set aside and not read as nothing");
    let guard = fixture.lock();
    journal::write(&guard, &fixture.transaction()).unwrap();
    drop(guard);
    tidy(work, OLD);
    for gone in [&old, &current, &refused, &helper, &mount] {
        assert!(!gone.exists(), "{} is removed", gone.display());
    }
    for kept in [&newer, &waiting, &stranger, &work.journal(), &work.lock()] {
        assert!(kept.exists(), "{} stays", kept.display());
    }
    let _ = std::fs::remove_dir_all(&fixture.directory);
}

#[test]
fn the_state_of_a_bundle_install_is_in_the_home_folder_and_does_not_follow_a_cache_variable() {
    let (one, two) = (Path::new("/Applications/Kelvin.app"), Path::new("/Users/me/Kelvin.app"));
    let (a, b) = (target::bundle_state(one).unwrap(), target::bundle_state(two).unwrap());
    assert_ne!(a, b);
    assert!(a.ends_with(Path::new("Library/Caches/kelvin/updates").join(target::install_key(one))));
    assert_eq!(target::install_key(Path::new("a")), "af63dc4c8601ec8c", "the key is the published FNV-1a hash, so every version of Kelvin finds the same folder");
}
