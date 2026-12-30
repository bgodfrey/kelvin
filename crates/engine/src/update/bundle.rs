use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use ed25519_compact::PublicKey;

use super::journal::{self, Guard, Txn, Work};
use super::swap::{self, Stop};
use super::target::{self, Install};
use super::{Failure, Ready, side, trust, unpack};
use crate::update_check;

fn read(folder: &Path, file: &str) -> Result<Vec<u8>, Stop> {
    std::fs::read(folder.join(file)).map_err(|error| Stop { refuse: false, reason: format!("{}: {error}", folder.join(file).display()) })
}

fn signed_hash(folder: &Path, name: &str, key: &PublicKey) -> Result<String, Stop> {
    let bad = |reason: String| Stop { refuse: true, reason };
    let (sums, signature) = (read(folder, trust::SUMS)?, read(folder, trust::SIGNATURE)?);
    trust::verify_sums(&sums, &signature, key).map_err(bad)?;
    trust::expected_hash(&String::from_utf8_lossy(&sums), name).map_err(bad)
}

fn verified_archive(folder: &Path, stage: &Path, name: &str, expected: &str) -> Result<PathBuf, Stop> {
    let copy = stage.join("archive");
    if trust::copy_hashed(&folder.join(name), &copy).map_err(|reason| Stop { refuse: false, reason })? != expected {
        return Err(Stop { refuse: true, reason: format!("{name} does not match its checksum in SHA256SUMS") });
    }
    Ok(copy)
}

const EARLY: &str = "Kelvin.app";

type Extract = fn(&Path, &Path, &std::ffi::OsStr, &str, &Path) -> Result<PathBuf, unpack::Fault>;

fn unpacked_from(folder: &Path, expected: &str) -> bool {
    std::fs::read_to_string(folder.join(side::STAGED_FROM)).is_ok_and(|from| from == expected)
}

pub(super) fn unpack_early(folder: &Path, archive: &Path, expected: &str, version: &str, scratch: &Path, extract: Extract) -> Result<(), String> {
    let unit = folder.join("unit");
    if unpacked_from(folder, expected) && unit.join(EARLY).is_dir() {
        return Ok(());
    }
    swap::remove(&folder.join(side::STAGED_FROM))?;
    swap::remove(&unit)?;
    std::fs::create_dir(&unit).map_err(|error| format!("{}: {error}", unit.display()))?;
    let done = extract(archive, &unit, EARLY.as_ref(), version, scratch)
        .map_err(|fault| fault.to_string())
        .and_then(|app: PathBuf| side::sync_tree(&app))
        .and_then(|()| journal::sync_dir(&unit))
        .and_then(|()| super::write_file(&folder.join(side::STAGED_FROM), expected.as_bytes()).map_err(|failure| failure.to_string()));
    if done.is_err() {
        super::forget(&unit);
    }
    done
}

fn take_early(folder: &Path, expected: &str, txn: &Txn) -> bool {
    let staged = txn.staged();
    if !unpacked_from(folder, expected) || std::fs::rename(folder.join("unit").join(EARLY), &staged).is_err() {
        return false;
    }
    let checked = unpack::check_tree(&staged, true).and_then(|()| unpack::check_package(&staged)).and_then(|()| unpack::check_signature(&staged)).and_then(|()| unpack::staged_version(&staged));
    if checked.is_ok_and(|version| version == txn.version) {
        return true;
    }
    super::forget(&staged);
    false
}

fn fill(work: &Work, key: &PublicKey, txn: &Txn, extract: Extract) -> Result<(), Stop> {
    let keep = |reason: String| Stop { refuse: false, reason };
    let fault = |fault: unpack::Fault| Stop { refuse: fault.refuses(), reason: fault.to_string() };
    let folder = work.0.join(&txn.version);
    let asset = unpack::ASSET.ok_or_else(|| keep("there is no automatic update for this computer".to_owned()))?;
    let expected = signed_hash(&folder, asset, key)?;
    if take_early(&folder, &expected, txn) {
        return Ok(());
    }
    let archive = verified_archive(&folder, &txn.stage(), asset, &expected)?;
    let name = txn.root.file_name().ok_or_else(|| keep("the install folder has no name".to_owned()))?;
    let staged = extract(&archive, &txn.stage(), name, &txn.version, &work.0).map_err(fault)?;
    if staged != txn.staged() {
        return Err(keep("the new version was unpacked to an unexpected place".to_owned()));
    }
    let version = unpack::check_signature(&staged).and_then(|()| unpack::staged_version(&staged)).map_err(fault)?;
    if version != txn.version {
        return Err(Stop { refuse: true, reason: format!("the package says it is version {version}, not {}", txn.version) });
    }
    side::sync_tree(&staged).map_err(keep)
}

static PRESENT: OnceLock<std::fs::File> = OnceLock::new();

pub(super) fn hold(root: &Path) -> Result<(), String> {
    if PRESENT.get().is_some() || root.parent().is_none_or(|parent| target::writable_in(parent).is_err()) {
        return Ok(());
    }
    let file = journal::join(&target::lock_beside(root), Duration::from_secs(20))?;
    let _ = PRESENT.set(file);
    Ok(())
}

pub(super) fn open_elsewhere(root: &Path) -> bool {
    let lock_file = target::lock_beside(root);
    PRESENT.get().map_or_else(|| journal::others_running(&lock_file), |own| journal::others_beside(own, &lock_file))
}

fn start_helper(work: &Work, root: &Path, id: &str) -> Result<(), String> {
    let folder = work.0.join(format!("helper-{}", std::process::id()));
    std::fs::create_dir_all(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    let program = target::cli_program(root);
    let helper = folder.join(program.file_name().ok_or("the command line program has no name")?);
    std::fs::copy(&program, &helper).map_err(|error| format!("{}: {error}", helper.display()))?;
    swap::spawn_helper(&helper, &folder, id)
}

fn publish(guard: &Guard, root: &Path, ready: &Ready, relaunch: Option<Vec<String>>) -> Result<Txn, Failure> {
    if let Some(earlier) = journal::read(guard).map_err(Failure::Interrupted)? {
        if journal::young(guard) {
            return Err(Failure::Interrupted("an update started a moment ago and has not finished, so wait five minutes and try again".to_owned()));
        }
        if earlier.stage().exists() {
            return Err(Failure::Interrupted("an earlier update was interrupted; Kelvin repairs it the next time it opens".to_owned()));
        }
        journal::clear(guard).map_err(Failure::Interrupted)?;
    }
    let installed = target::installed_version(root).map_err(Failure::Manual)?;
    if !update_check::is_later(&ready.version, &installed) {
        return Err(Failure::Interrupted(format!("{} is not newer than the installed {installed}", ready.version)));
    }
    let txn = Txn::new(&ready.version, &installed, root, relaunch);
    journal::write(guard, &txn).map_err(Failure::Interrupted)?;
    Ok(txn)
}

pub(super) fn install(install: &Install, work: &Work, ready: &Ready, relaunch: Option<Vec<String>>) -> Result<(), Failure> {
    let name = unpack::ASSET.ok_or_else(|| Failure::Manual("there is no automatic update for this computer".to_owned()))?;
    if !work.0.join(&ready.version).join(name).is_file() {
        return Err(Failure::Interrupted("the downloaded update no longer fits this install".to_owned()));
    }
    let guard = journal::lock(work).map_err(Failure::Interrupted)?.ok_or_else(|| Failure::Interrupted("another Kelvin is working on an update".to_owned()))?;
    let txn = publish(&guard, &install.root, ready, relaunch)?;
    let _ = hold(&install.root);
    start_helper(work, &install.root, &txn.id).map_err(|error| {
        if let Err(cleared) = journal::clear(&guard) {
            swap::note(&work.log(), &cleared);
        }
        Failure::Interrupted(error)
    })
}

fn helper_work() -> Result<Work, String> {
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    let folder = exe.parent().filter(|folder| folder.file_name().is_some_and(|name| name.to_string_lossy().starts_with("helper-")));
    let work = folder.and_then(Path::parent).ok_or("this command runs only from the copy that Kelvin starts for an update")?;
    Ok(Work(work.to_path_buf()))
}

pub(super) fn belongs_here(txn: &Txn, work: &Work) -> bool {
    target::bundle_state(&txn.root).is_ok_and(|expected| expected == work.0)
}

fn claimed(guard: &Guard, id: &str) -> Result<Txn, String> {
    let txn = match journal::read(guard)? {
        Some(txn) if txn.id == id => txn,
        Some(_) => return Err("the update that this copy was started for is no longer the one waiting".to_owned()),
        None => return Err("there is no update waiting".to_owned()),
    };
    if !belongs_here(&txn, &guard.work) {
        return Err("the update record belongs to another install".to_owned());
    }
    Ok(txn)
}

fn begin(work: &Work, id: &str) -> Result<(Guard, Txn, PathBuf), String> {
    let guard = journal::lock_within(work, Duration::from_secs(30))?.ok_or("another Kelvin is working on an update")?;
    let txn = claimed(&guard, id)?;
    Ok((guard, txn, target::previous_folder()?))
}

pub(super) fn run_helper(id: &str, key: &PublicKey) -> Result<(), String> {
    let work = helper_work()?;
    let (guard, txn, previous) = begin(&work, id).inspect_err(|error| swap::note(&work.log(), &format!("the installer did not begin: {error}")))?;
    swap::run(&guard, txn, &swap::LIMITS, &previous, |txn| fill(&work, key, txn, unpack::extract))
}

pub(super) fn recover(install: &Install, work: &Work) {
    recover_in(install, work, target::previous_folder(), &swap::LIMITS.verify);
}

fn recover_in(install: &Install, work: &Work, previous: Result<PathBuf, String>, verify: &dyn Fn(&Path) -> Result<(), String>) {
    let Ok(Some(guard)) = journal::lock(work) else { return };
    let log = work.log();
    let txn = match journal::read(&guard) {
        Ok(Some(txn)) => txn,
        Ok(None) => return,
        Err(error) => {
            swap::note(&log, &error);
            return;
        }
    };
    if txn.root != install.root || journal::young(&guard) {
        return;
    }
    let Some(_alone) = journal::wait_alone(&target::lock_beside(&txn.root), Duration::ZERO) else { return };
    let kept = || format!("the interrupted update left things in a state that Kelvin does not recognise; nothing was changed and everything is kept in {}", txn.stage().display());
    let problems = match target::installed_version(&txn.root) {
        Ok(version) if version == txn.old_version => vec![swap::remove(&txn.stage()).err()],
        Ok(version) if version == txn.version && !txn.staged().exists() => vec![swap::remove(&txn.stage()).err()],
        Ok(version) if version == txn.version && target::installed_version(&txn.staged()).is_ok_and(|old| old == txn.old_version) => match &previous {
            Ok(previous) => swap::retire(&txn, previous, verify).into_iter().map(Some).collect(),
            Err(error) => vec![Some(error.clone())],
        },
        _ => {
            swap::note(&log, &kept());
            return;
        }
    };
    if txn.relaunch.is_some() && !txn.staged().exists() && target::installed_version(&txn.root).is_ok_and(|version| version == txn.old_version) {
        swap::stopped(work, &txn.version, "the installer ended before it was done");
    }
    for problem in problems.into_iter().flatten() {
        swap::note(&log, &format!("cleaning up: {problem}"));
    }
    if let Err(error) = journal::clear(&guard) {
        swap::note(&log, &error);
    }
}

pub(super) fn begin_launch(install: &Install, work: &Work) {
    recover(install, work);
    if let Err(error) = hold(&install.root) {
        eprintln!("kelvin: {error}");
    }
}

pub(super) fn tidy(work: &Work, running: &str) {
    let Ok(Some(guard)) = journal::lock(work) else { return };
    if let Err(error) = journal::read(&guard) {
        swap::note(&work.log(), &error);
        return;
    }
    let refused = super::refused_versions(work);
    for entry in std::fs::read_dir(&work.0).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
        if name.starts_with("mount-") && is_folder {
            let _ = std::fs::remove_dir(&path);
        } else if name.starts_with("helper-") && is_folder {
            let _ = std::fs::remove_dir_all(&path);
        } else if kelvin_launcher::version::valid_version(&name) && is_folder && (!update_check::is_later(&name, running) || refused.contains(&name)) {
            super::forget(&path);
        }
    }
}

#[cfg(all(test, not(target_os = "macos")))]
#[path = "bundle_tests.rs"]
mod tests;
