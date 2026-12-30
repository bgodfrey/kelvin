use std::ffi::OsStr;
use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;

use kelvin_launcher::layout::{self, AFTER_VARIABLE, LAUNCH_VARIABLE, Standing};
use kelvin_launcher::version::{Version, valid_version};

use super::journal::{self, Work};
use super::target::{Install, differences, installed_version};
use super::{Failure, Ready, swap, trust, unpack};

static PRESENT: OnceLock<File> = OnceLock::new();

pub(super) fn failpoint(step: &str) {
    #[cfg(test)]
    super::gate::reach(step);
    if super::local_source().is_ok_and(|source| source.is_some()) && std::env::var("KELVIN_UPDATE_CRASH_AT").is_ok_and(|at| at == step) {
        std::process::exit(86);
    }
}

fn failure(fault: unpack::Fault) -> Failure {
    if fault.refuses() { Failure::Rejected(fault.to_string()) } else { Failure::Interrupted(fault.to_string()) }
}

fn named(path: &Path, error: impl std::fmt::Display) -> String {
    format!("{}: {error}", path.display())
}

fn sync_file(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        std::fs::OpenOptions::new().write(true).open(path)?.sync_all()
    }
    #[cfg(not(windows))]
    {
        File::open(path)?.sync_all()
    }
}

pub(super) fn sync_tree(root: &Path) -> Result<(), String> {
    let mut stack = vec![root.to_path_buf()];
    while let Some(directory) = stack.pop() {
        for entry in std::fs::read_dir(&directory).map_err(|error| named(&directory, error))? {
            let entry = entry.map_err(|error| named(&directory, error))?;
            if entry.file_type().map_err(|error| named(&entry.path(), error))?.is_dir() {
                stack.push(entry.path());
            } else {
                sync_file(&entry.path()).map_err(|error| named(&entry.path(), error))?;
            }
        }
        layout::sync_dir(&directory).map_err(|error| named(&directory, error))?;
    }
    Ok(())
}

fn private(folder: &Path) -> std::io::Result<()> {
    std::fs::create_dir(folder)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

pub(super) const STAGED_FROM: &str = "staged-from";

pub(super) fn staged(folder: &Path, expected: &str, version: &str) -> bool {
    let unit = folder.join("unit");
    std::fs::read_to_string(folder.join(STAGED_FROM)).is_ok_and(|from| from == expected) && installed_version(&unit).is_ok_and(|found| found == version) && differences(&unit, true).is_ok_and(|found| found.is_empty())
}

pub(super) fn stage(folder: &Path, archive: &Path, expected: &str, version: &str) -> Result<(), Failure> {
    let (interrupted, unit) = (Failure::Interrupted, folder.join("unit"));
    super::forget(&folder.join(STAGED_FROM));
    failpoint("from-forgotten");
    super::forget(&unit);
    failpoint("unit-forgotten");
    for entry in std::fs::read_dir(folder).map_err(|error| interrupted(named(folder, error)))?.flatten() {
        if entry.file_name().to_string_lossy().starts_with("stage-") {
            super::forget(&entry.path());
        }
    }
    let scratch = folder.join(format!("stage-{}", journal::fresh_id()));
    private(&scratch).map_err(|error| interrupted(named(&scratch, error)))?;
    let copy = scratch.join("archive");
    if trust::copy_hashed(archive, &copy).map_err(interrupted)? != expected {
        super::forget(&scratch);
        return Err(Failure::Interrupted(format!("{} changed after it was checked", archive.display())));
    }
    let extracted = scratch.join("x");
    std::fs::create_dir(&extracted).map_err(|error| interrupted(named(&extracted, error)))?;
    let staged = unpack::extract(&copy, &extracted, OsStr::new(""), version, folder).map_err(failure)?;
    let found = unpack::staged_version(&staged).map_err(failure)?;
    if found != version {
        return Err(Failure::Rejected(format!("the package says it is version {found}, not {version}")));
    }
    failpoint("extracted");
    sync_tree(&staged).map_err(interrupted)?;
    failpoint("synced");
    std::fs::rename(&staged, &unit).map_err(|error| interrupted(named(&unit, error)))?;
    failpoint("unit-staged");
    super::write_file(&folder.join(STAGED_FROM), expected.as_bytes())?;
    layout::sync_dir(folder).map_err(|error| interrupted(named(folder, error)))?;
    failpoint("from-written");
    super::forget(&scratch);
    Ok(())
}

pub(super) fn join(install: &Install, version: &str) -> Result<(), String> {
    if PRESENT.get().is_some() {
        return Ok(());
    }
    let file = layout::hold(&install.state, version, Duration::from_secs(20)).inspect_err(|error| swap::note(&Work(install.state.clone()).log(), &format!("this copy could not record that it runs: {error}")))?;
    let _ = PRESENT.set(file);
    Ok(())
}

fn mark_launch(install: &Install, running: &str, kind: &str) {
    mark_launch_for(install, running, std::env::var(LAUNCH_VARIABLE).ok().as_deref(), kind);
}

fn mark_launch_for(install: &Install, running: &str, launched: Option<&str>, kind: &str) {
    if launched == Some(running)
        && let Err(error) = layout::write_mark(&install.state, running, kind, "")
    {
        swap::note(&Work(install.state.clone()).log(), &format!("the new version could not record that it {kind}: {}", named(&install.state, error)));
    }
}

pub(super) fn begin(install: &Install, running: &str) {
    mark_launch(install, running, "window");
    if let Err(error) = join(install, running) {
        eprintln!("kelvin: {error}");
    }
}

pub(super) fn forwarded(install: &Install, running: &str) {
    mark_launch(install, running, "forwarded");
}

fn newest(install: &Install) -> Option<String> {
    layout::candidates(&install.root).into_iter().next().map(|candidate| candidate.version)
}

pub(super) fn held(install: &Install, running: &str) -> String {
    newest(install).filter(|installed| newer(installed, running)).unwrap_or_else(|| running.to_owned())
}

fn newer(version: &str, than: &str) -> bool {
    matches!((Version::parse(version), Version::parse(than)), (Some(version), Some(than)) if version > than)
}

pub(super) fn install(install: &Install, work: &Work, running: &str, ready: &Ready, relaunch: Option<Vec<String>>) -> Result<(), Failure> {
    let interrupted = Failure::Interrupted;
    std::fs::create_dir_all(&work.0).map_err(|error| interrupted(named(&work.0, error)))?;
    let _guard = journal::lock(work).map_err(interrupted)?.ok_or_else(|| interrupted("another Kelvin is working on an update".to_owned()))?;
    failpoint("install-locked");
    let held = newest(install).into_iter().chain([running.to_owned()]).find(|held| !newer(&ready.version, held));
    if let Some(held) = held {
        return Err(interrupted(format!("{} is not newer than the installed {held}", ready.version)));
    }
    if matches!(layout::standing(&install.state, &ready.version), Standing::Bad | Standing::Unreadable) {
        return Err(interrupted(format!("{} did not open on this computer, or its record cannot be read, and it is not installed again", ready.version)));
    }
    let (folder, target) = (work.0.join(&ready.version), install.root.join(layout::app_folder_name(&ready.version)));
    if std::fs::symlink_metadata(&target).is_ok() {
        return Err(interrupted(format!("{} is in the way of the new version", target.display())));
    }
    failpoint("checked");
    let unit = folder.join("unit");
    let found = installed_version(&unit).map_err(|error| interrupted(format!("the downloaded version cannot be read: {error}")))?;
    let changed = differences(&unit, true).map_err(interrupted)?;
    if found != ready.version || !changed.is_empty() {
        super::forget(&folder);
        return Err(interrupted("the downloaded files changed; the update is downloaded again".to_owned()));
    }
    failpoint("unit-checked");
    layout::write_mark(&install.state, &ready.version, "pending", "").map_err(|error| interrupted(named(&install.state, error)))?;
    failpoint("marked");
    std::fs::rename(&unit, &target).map_err(|error| {
        let _ = layout::remove_mark(&install.state, &ready.version, "pending");
        interrupted(named(&target, error))
    })?;
    failpoint("renamed");
    layout::sync_dir(&install.root).map_err(|error| interrupted(named(&install.root, error)))?;
    failpoint("moved");
    super::forget(&folder);
    failpoint("forgotten");
    match relaunch {
        Some(arguments) => start(install, running, &arguments),
        None => Ok(()),
    }
}

pub(super) fn start(install: &Install, running: &str, arguments: &[String]) -> Result<(), Failure> {
    let directory = std::env::current_dir().ok().filter(|directory| directory.is_dir());
    let launcher = layout::gui_launcher(&install.root);
    swap::spawn_detached(&launcher, arguments, directory.as_deref().or(Some(&install.root)), Some((AFTER_VARIABLE, running)))
        .map(|_| ())
        .map_err(|error| Failure::Interrupted(format!("the new version is installed but could not be started: {}", named(&launcher, error))))
}

pub(super) fn confirm(install: &Install, running: &str) -> bool {
    confirm_for(install, running, std::env::var(LAUNCH_VARIABLE).ok().as_deref())
}

fn confirm_for(install: &Install, running: &str, launched: Option<&str>) -> bool {
    if launched == Some(running) || layout::standing(&install.state, running) == Standing::Pending {
        match layout::confirm(&install.state, running) {
            Ok(()) => return true,
            Err(error) => swap::note(&Work(install.state.clone()).log(), &format!("the new version could not record that it opened: {}", named(&install.state, error))),
        }
    }
    false
}

const RETIRED: &str = "retired-";
const OWNER: &str = "kelvin-retired 1";
const CONDEMNED: &str = "deleting";

fn claim(install: &Install, version: &str) -> Result<journal::Held, String> {
    let holder = layout::presence(&install.state, version);
    let file = std::fs::OpenOptions::new().create(true).read(true).write(true).truncate(false).open(&holder).map_err(|error| named(&holder, error))?;
    file.try_lock().map_err(|_| format!("Kelvin {version} is running"))?;
    Ok(journal::Held(file))
}

fn record(version: &str, id: &str) -> String {
    format!("{OWNER}\n{version}\n{id}\n")
}

fn keep_note(install: &Install, version: &str, folder: &Path, reason: &str) {
    let (seen, shown) = (install.state.join(format!("kept-{version}")), install.state.join(format!("kept-{version}.shown")));
    if seen.exists() || shown.exists() {
        return;
    }
    let text = format!("Kelvin {version} was replaced, and its old folder {} stays because {reason}.", folder.display());
    if let Err(error) = std::fs::write(&seen, text) {
        swap::note(&Work(install.state.clone()).log(), &named(&seen, error));
    }
}

fn put_back(install: &Install, home: &Path, version: &str, reason: &str) {
    let (unit, target) = (home.join("unit"), install.root.join(layout::app_folder_name(version)));
    match std::fs::rename(&unit, &target) {
        Ok(()) => {
            failpoint("put-back");
            keep_note(install, version, &target, reason);
            if let Err(error) = std::fs::remove_file(home.join("from")).and_then(|()| std::fs::remove_dir(home)) {
                swap::note(&Work(install.state.clone()).log(), &named(home, error));
            }
        }
        Err(error) => {
            keep_note(install, version, &unit, reason);
            swap::note(&Work(install.state.clone()).log(), &format!("cleaning up: {} is kept where it is: {}", unit.display(), named(&target, error)));
        }
    }
}

fn condemn(install: &Install, home: &Path) {
    let condemned = home.join(CONDEMNED);
    let removed = match std::fs::rename(home.join("unit"), &condemned) {
        Ok(()) => {
            failpoint("unit-condemned");
            swap::remove(&condemned)
        }
        Err(_) if condemned.exists() => swap::remove(&condemned),
        Err(error) => Err(named(home, error)),
    };
    failpoint("unit-removed");
    if let Err(error) = removed.and_then(|()| swap::remove(home)) {
        swap::note(&Work(install.state.clone()).log(), &format!("cleaning up: {error}"));
    }
}

fn settle(install: &Install, home: &Path, version: &str) {
    let unit = home.join("unit");
    let checked = differences(&unit, true);
    failpoint("settle-checked");
    match checked {
        Ok(found) if found.is_empty() => condemn(install, home),
        Ok(found) => put_back(install, home, version, &format!("it holds files that are not Kelvin's ({})", found.iter().take(3).cloned().collect::<Vec<_>>().join(", "))),
        Err(error) => put_back(install, home, version, &format!("its file list cannot be checked ({error})")),
    }
}

fn write_record(install: &Install, home: &Path, text: &str) -> std::io::Result<()> {
    let mut file = File::create(home.join("from"))?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    layout::sync_dir(home)?;
    layout::sync_dir(&install.state)
}

fn retire(install: &Install, folder: &Path, version: &str) -> Result<(), String> {
    let holder = claim(install, version)?;
    failpoint("retire-claimed");
    let id = journal::fresh_id();
    let home = install.state.join(format!("{RETIRED}{id}"));
    std::fs::create_dir(&home).map_err(|error| named(&home, error))?;
    failpoint("retire-home");
    if let Err(error) = write_record(install, &home, &record(version, &id)).and_then(|()| {
        failpoint("retire-recorded");
        std::fs::rename(folder, home.join("unit"))
    }) {
        let _ = std::fs::remove_file(home.join("from"));
        let _ = std::fs::remove_dir(&home);
        return Err(named(folder, error));
    }
    failpoint("retire-moved");
    layout::sync_dir(&install.root).map_err(|error| named(&install.root, error))?;
    failpoint("retire-synced");
    settle(install, &home, version);
    drop(holder);
    Ok(())
}

fn resume(install: &Install) {
    let log = Work(install.state.clone()).log();
    for entry in std::fs::read_dir(&install.state).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(id) = name.strip_prefix(RETIRED) else { continue };
        let home = entry.path();
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) || std::fs::remove_dir(&home).is_ok() {
            continue;
        }
        let version = std::fs::read_to_string(home.join("from")).ok().and_then(|text| {
            let mut lines = text.lines();
            (lines.next() == Some(OWNER)).then_some(())?;
            let version = lines.next()?.to_owned();
            (lines.next() == Some(id) && lines.next().is_none() && valid_version(&version)).then_some(version)
        });
        let Some(version) = version else {
            swap::note(&log, &format!("cleaning up: {} is not a folder that Kelvin made and is left alone", home.display()));
            continue;
        };
        let names: Vec<String> = std::fs::read_dir(&home).into_iter().flatten().flatten().map(|inside| inside.file_name().to_string_lossy().into_owned()).collect();
        if names.iter().any(|inside| inside != "from" && inside != "unit" && inside != CONDEMNED) {
            swap::note(&log, &format!("cleaning up: {} holds more than Kelvin put there and is left alone", home.display()));
            continue;
        }
        let holder = match claim(install, &version) {
            Ok(holder) => holder,
            Err(error) => {
                swap::note(&log, &format!("cleaning up: {error}"));
                continue;
            }
        };
        failpoint("resume-claimed");
        if names.iter().any(|inside| inside == CONDEMNED) {
            condemn(install, &home);
        } else if names.iter().any(|inside| inside == "unit") {
            settle(install, &home, &version);
        } else if let Err(error) = std::fs::remove_file(home.join("from")).and_then(|()| std::fs::remove_dir(&home)) {
            swap::note(&log, &named(&home, error));
        }
        drop(holder);
    }
}

pub(super) fn notices(install: &Install) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(&install.state).into_iter().flatten().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).filter(|name| name.starts_with("kept-") && !name.ends_with(".shown")).collect();
    names.sort();
    for name in names {
        let (path, shown) = (install.state.join(&name), install.state.join(format!("{name}.shown")));
        if let Ok(text) = std::fs::read_to_string(&path)
            && std::fs::rename(&path, shown).is_ok()
        {
            return vec![text];
        }
    }
    Vec::new()
}

fn drop_stale(install: &Install, work: &Work, running: &str) {
    let refused = super::refused_versions(work);
    let installed = newest(install).filter(|installed| newer(installed, running)).unwrap_or_else(|| running.to_owned());
    let log = |error: String| swap::note(&work.log(), &format!("cleaning up: {error}"));
    for entry in std::fs::read_dir(&install.state).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) && valid_version(&name) && (!newer(&name, &installed) || refused.contains(&name)) {
            if let Err(error) = swap::remove(&entry.path()) {
                log(error);
            }
        }
    }
    failpoint("downloads-dropped");
    for entry in std::fs::read_dir(install.state.join(layout::MARKS)).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let stale = match name.rsplit_once('.') {
            Some((version, "pending" | "ok" | "window" | "forwarded")) if valid_version(version) => !install.root.join(layout::app_folder_name(version)).is_dir(),
            _ => false,
        };
        if stale && entry.file_type().is_ok_and(|kind| kind.is_file()) && let Err(error) = std::fs::remove_file(entry.path()) {
            log(named(&entry.path(), error));
        }
    }
}

fn a_copy_may_still_start(install: &Install, version: &str) -> bool {
    let marked = std::fs::metadata(layout::mark(&install.state, version, "bad")).and_then(|meta| meta.modified());
    marked.is_ok_and(|at| at.elapsed().map_or(true, |age| age < kelvin_launcher::LIMITS.confirm))
}

pub(super) fn tidy(install: &Install, work: &Work, running: &str) {
    let guard = match journal::lock(work) {
        Ok(Some(guard)) => guard,
        Ok(None) => return,
        Err(error) => {
            swap::note(&work.log(), &error);
            return;
        }
    };
    failpoint("tidy-locked");
    resume(install);
    failpoint("resumed");
    drop_stale(install, work, running);
    failpoint("stale-dropped");
    let all = layout::candidates(&install.root);
    let previous = all.iter().filter(|candidate| candidate.standing.known_good() && newer(running, &candidate.version)).map(|candidate| candidate.version.clone()).next();
    for candidate in &all {
        let kept = candidate.version == running || matches!(candidate.standing, Standing::Pending | Standing::Unreadable) || (candidate.standing == Standing::Bad && a_copy_may_still_start(install, &candidate.version)) || (candidate.standing.known_good() && (newer(&candidate.version, running) || Some(&candidate.version) == previous.as_ref()));
        if !kept && let Err(error) = retire(install, &candidate.folder, &candidate.version) {
            swap::note(&work.log(), &format!("cleaning up: {error}"));
        }
    }
    drop(guard);
}

#[cfg(all(test, not(target_os = "macos")))]
#[path = "side_tests.rs"]
mod tests;

#[cfg(all(test, not(target_os = "macos")))]
#[path = "crash_tests.rs"]
mod crash_tests;
