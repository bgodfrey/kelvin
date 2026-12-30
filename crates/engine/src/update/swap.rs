use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use super::journal::{self, Guard, Txn, Work};
use super::target::{app_program, cli_program, installed_version, lock_beside, validate_unit};
use super::unpack;
use crate::update_check;

const RENAME_LIMIT: Duration = Duration::from_secs(90);
const SMOKE_LIMIT: Duration = Duration::from_secs(60);
const POLL: Duration = Duration::from_millis(100);

pub(super) struct Limits {
    pub exit: Duration,
    pub verify: fn(&Path) -> Result<(), String>,
}

pub(super) const LIMITS: Limits = Limits { exit: Duration::from_secs(60), verify: intact };

pub(super) struct Stop {
    pub refuse: bool,
    pub reason: String,
}

pub(super) fn note(log: &Path, message: &str) {
    use std::io::Write;
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs());
    if let Some(parent) = log.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(log) {
        let _ = writeln!(file, "{at} {message}");
    }
}

pub(super) fn refuse(refused: &Path, version: &str, reason: &str) {
    use std::io::Write;
    if let Some(parent) = refused.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(refused) {
        let _ = writeln!(file, "{version}\t{}", reason.replace(['\n', '\t'], " "));
    }
}

pub(super) fn stopped(work: &Work, version: &str, reason: &str) {
    if let Err(error) = std::fs::create_dir_all(&work.0).and_then(|()| std::fs::write(work.stopped(), format!("{version}\t{}", reason.replace(['\n', '\t'], " ")))) {
        note(&work.log(), &named("could not write", &work.stopped(), error));
    }
}

fn retry<T>(limit: Duration, mut operation: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    let started = Instant::now();
    let mut pause = Duration::from_millis(50);
    loop {
        match operation() {
            Ok(done) => return Ok(done),
            Err(error) if !cfg!(windows) || error.kind() == std::io::ErrorKind::NotFound || started.elapsed() >= limit => return Err(error),
            Err(_) => {
                std::thread::sleep(pause);
                pause = (pause * 2).min(Duration::from_secs(2));
            }
        }
    }
}

fn named(action: &str, path: &Path, error: std::io::Error) -> String {
    format!("{action} {}: {error}", path.display())
}

pub(super) fn remove(path: &Path) -> Result<(), String> {
    match std::fs::symlink_metadata(path) {
        Err(_) => Ok(()),
        Ok(meta) if meta.is_dir() => retry(RENAME_LIMIT, || std::fs::remove_dir_all(path).or_else(|_| crate::fs_retry::remove_entrywise(path))).map_err(|error| named("could not remove", path, error)),
        Ok(_) => retry(RENAME_LIMIT, || std::fs::remove_file(path)).map_err(|error| named("could not remove", path, error)),
    }
}

#[cfg(unix)]
fn exchange_atomically(a: &Path, b: &Path) -> std::io::Result<bool> {
    use std::ffi::{CString, c_char, c_int, c_uint};
    use std::os::unix::ffi::OsStrExt;
    let (a, b) = (CString::new(a.as_os_str().as_bytes())?, CString::new(b.as_os_str().as_bytes())?);
    #[cfg(target_os = "macos")]
    let status = {
        unsafe extern "C" {
            fn renamex_np(from: *const c_char, to: *const c_char, flags: c_uint) -> c_int;
        }
        unsafe { renamex_np(a.as_ptr(), b.as_ptr(), 2) }
    };
    #[cfg(target_os = "linux")]
    let status = {
        unsafe extern "C" {
            fn renameat2(old_directory: c_int, old: *const c_char, new_directory: c_int, new: *const c_char, flags: c_uint) -> c_int;
        }
        unsafe { renameat2(-100, a.as_ptr(), -100, b.as_ptr(), 2) }
    };
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let status: c_int = {
        let _ = (&a, &b, std::mem::size_of::<*const c_char>(), std::mem::size_of::<c_uint>());
        return Ok(false);
    };
    if status != 0 {
        let error = std::io::Error::last_os_error();
        let unsupported: [i32; 3] = if cfg!(target_os = "macos") { [45, 22, 78] } else { [95, 22, 38] };
        return match error.raw_os_error() {
            Some(code) if unsupported.contains(&code) => Ok(false),
            _ => Err(error),
        };
    }
    for path in [a, b] {
        if let Some(parent) = Path::new(std::ffi::OsStr::from_bytes(path.as_bytes())).parent() {
            journal::sync_dir(parent).map_err(std::io::Error::other)?;
        }
    }
    Ok(true)
}

#[cfg(windows)]
fn exchange_atomically(_a: &Path, _b: &Path) -> std::io::Result<bool> {
    Ok(false)
}

fn exchange(txn: &Txn) -> Result<(), String> {
    let done = exchange_atomically(&txn.root, &txn.staged()).map_err(|error| format!("could not exchange {} and {}: {error}", txn.root.display(), txn.staged().display()))?;
    if done { Ok(()) } else { Err("this volume cannot exchange two folders in one step, so Kelvin does not replace the app by itself".to_owned()) }
}

fn finished(child: &mut Child, limit: Duration) -> Option<std::process::ExitStatus> {
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) if started.elapsed() >= limit => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            Ok(None) => std::thread::sleep(POLL),
            Err(_) => return None,
        }
    }
}

fn smoke(root: &Path) -> Result<(), Stop> {
    for (program, argument) in [(cli_program(root), "version"), (app_program(root), "--version")] {
        let mut child = crate::command_line::without_a_window(&mut Command::new(&program)).arg(argument).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|error| Stop { refuse: false, reason: format!("{} cannot be started on this computer: {error}", program.display()) })?;
        match finished(&mut child, SMOKE_LIMIT) {
            Some(status) if status.success() => {}
            Some(status) => return Err(Stop { refuse: true, reason: format!("the new version stopped at once ({status})") }),
            None => return Err(Stop { refuse: false, reason: "the new version did not answer in time".to_owned() }),
        }
    }
    Ok(())
}

pub(super) fn spawn_detached(program: &Path, arguments: &[String], directory: Option<&Path>, variable: Option<(&str, &str)>) -> std::io::Result<Child> {
    let mut command = Command::new(program);
    command.args(arguments).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    if let Some(directory) = directory {
        command.current_dir(directory);
    }
    if let Some((name, value)) = variable {
        command.env(name, value);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0000_0008 | 0x0000_0200);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command.spawn()
}

pub(super) fn intact(bundle: &Path) -> Result<(), String> {
    unpack::verify_bundle(bundle).map_err(|fault| fault.to_string())
}

fn moved(from: &Path, to: &Path) -> Result<(), String> {
    match std::fs::rename(from, to) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::CrossesDevices => {
            let status = Command::new("/usr/bin/ditto").arg(from).arg(to).status().map_err(|error| format!("could not copy {} to {}: {error}", from.display(), to.display()))?;
            if !status.success() {
                let _ = remove(to);
                return Err(format!("could not copy {} to {}", from.display(), to.display()));
            }
            remove(from)?;
        }
        Err(error) => return Err(format!("could not move {} to {}: {error}", from.display(), to.display())),
    }
    for path in [from, to] {
        if let Some(parent) = path.parent() {
            journal::sync_dir(parent)?;
        }
    }
    Ok(())
}

fn is_previous(name: &str) -> bool {
    name.starts_with("Kelvin-") && name.ends_with(".app")
}

pub(super) fn retire(txn: &Txn, previous: &Path, verify: &dyn Fn(&Path) -> Result<(), String>) -> Vec<String> {
    let mut problems = Vec::new();
    if let Err(error) = std::fs::create_dir_all(previous) {
        return vec![format!("{}: {error}; the previous version stays in {}", previous.display(), txn.stage().display())];
    }
    for entry in std::fs::read_dir(previous).into_iter().flatten().flatten() {
        if !is_previous(&entry.file_name().to_string_lossy()) {
            continue;
        }
        match verify(&entry.path()) {
            Ok(()) => {
                if let Err(error) = remove(&entry.path()) {
                    problems.push(error);
                }
            }
            Err(error) => problems.push(format!("{} was kept: {error}", entry.path().display())),
        }
    }
    let mut target = previous.join(format!("Kelvin-{}.app", txn.old_version));
    for number in 2.. {
        if std::fs::symlink_metadata(&target).is_err() {
            break;
        }
        target = previous.join(format!("Kelvin-{}-{number}.app", txn.old_version));
    }
    match moved(&txn.staged(), &target) {
        Ok(()) => {
            if let Err(error) = remove(&txn.stage()) {
                problems.push(error);
            }
        }
        Err(error) => problems.push(format!("{error}; the previous version stays in {}", txn.stage().display())),
    }
    problems
}

fn recheck(txn: &Txn) -> Result<(), String> {
    validate_unit(&txn.root)?;
    let installed = installed_version(&txn.root)?;
    if installed != txn.old_version {
        return Err(format!("the install is version {installed} and no longer the {} that the update was made for", txn.old_version));
    }
    if !update_check::is_later(&txn.version, &installed) {
        return Err(format!("{} is not newer than the installed {installed}", txn.version));
    }
    Ok(())
}

fn give_up(guard: &Guard, txn: &Txn, reason: String, refuse_it: bool) -> Result<(), String> {
    let log = guard.work.log();
    note(&log, &format!("nothing was changed: {reason}"));
    if let Err(error) = remove(&txn.stage()) {
        note(&log, &error);
    }
    if refuse_it {
        refuse(&guard.work.refused(), &txn.version, &reason);
    }
    if let Err(error) = journal::clear(guard) {
        note(&log, &error);
    }
    if txn.relaunch.is_some() && !refuse_it {
        stopped(&guard.work, &txn.version, &reason);
    }
    Err(reason)
}

fn open_again(txn: &Txn, log: &Path) {
    let Some(arguments) = &txn.relaunch else { return };
    let directory = txn.cwd.as_deref().filter(|directory| directory.is_dir()).or(txn.root.parent());
    if let Err(error) = spawn_detached(&app_program(&txn.root), arguments, directory, None) {
        note(log, &format!("Kelvin did not start again: {error}"));
    }
}

pub(super) fn run(guard: &Guard, txn: Txn, limits: &Limits, previous: &Path, fill: impl FnOnce(&Txn) -> Result<(), Stop>) -> Result<(), String> {
    let outcome = replace(guard, &txn, limits, previous, fill);
    open_again(&txn, &guard.work.log());
    outcome
}

fn replace(guard: &Guard, txn: &Txn, limits: &Limits, previous: &Path, fill: impl FnOnce(&Txn) -> Result<(), Stop>) -> Result<(), String> {
    let (work, log) = (&guard.work, guard.work.log());
    note(&log, &format!("installing {} over {}", txn.version, txn.root.display()));
    let Some(_alone) = journal::wait_alone(&lock_beside(&txn.root), limits.exit) else {
        return give_up(guard, txn, "another Kelvin is still open or a kelvin command is still running".to_owned(), false);
    };
    if let Err(error) = recheck(txn) {
        return give_up(guard, txn, error, false);
    }
    if let Err(error) = std::fs::create_dir(txn.stage()) {
        return give_up(guard, txn, format!("{}: {error}", txn.stage().display()), false);
    }
    if let Err(Stop { refuse, reason }) = fill(txn) {
        return give_up(guard, txn, reason, refuse);
    }
    if let Err(Stop { refuse, reason }) = smoke(&txn.staged()) {
        return give_up(guard, txn, reason, refuse);
    }
    if let Err(error) = recheck(txn).and_then(|()| exchange(txn)) {
        return give_up(guard, txn, error, false);
    }
    note(&log, "the new version is in place");
    for problem in retire(txn, previous, &limits.verify) {
        note(&log, &format!("cleaning up: {problem}"));
    }
    if let Err(error) = remove(&work.0.join(&txn.version)).and_then(|()| journal::clear(guard)) {
        note(&log, &format!("cleaning up: {error}"));
    }
    Ok(())
}

pub(super) fn spawn_helper(helper: &Path, folder: &Path, id: &str) -> Result<(), String> {
    spawn_detached(helper, &["update".to_owned(), "--swap".to_owned(), id.to_owned()], Some(folder), None).map(|_| ()).map_err(|error| format!("{}: {error}", helper.display()))
}

#[cfg(test)]
#[path = "swap_tests.rs"]
mod tests;
