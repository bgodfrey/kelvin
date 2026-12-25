use std::fs::{File, OpenOptions, TryLockError};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::version::{Version, valid_version};

pub const APP_PREFIX: &str = "app-";
pub const STATE: &str = "state";
pub const LAUNCH_VARIABLE: &str = "KELVIN_UPDATE_LAUNCH";
pub const AFTER_VARIABLE: &str = "KELVIN_UPDATE_AFTER";

pub fn app_folder_name(version: &str) -> String {
    format!("{APP_PREFIX}{version}")
}

pub fn version_of_folder(name: &str) -> Option<&str> {
    name.strip_prefix(APP_PREFIX).filter(|version| valid_version(version))
}

pub fn program_name(name: &str) -> String {
    if cfg!(windows) { format!("{name}.exe") } else { name.to_owned() }
}

pub fn gui_launcher(root: &Path) -> PathBuf {
    root.join(if cfg!(windows) { "Kelvin.exe" } else { "kelvin" })
}

pub fn cli_launcher(root: &Path) -> PathBuf {
    root.join(program_name("kelvin-cli"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Trusted,
    Confirmed,
    Pending,
    Bad,
    Unreadable,
}

impl Standing {
    pub fn known_good(self) -> bool {
        matches!(self, Standing::Trusted | Standing::Confirmed)
    }
}

pub const MARKS: &str = "marks";

pub fn mark(state: &Path, version: &str, kind: &str) -> PathBuf {
    state.join(MARKS).join(format!("{version}.{kind}"))
}

pub fn presence(state: &Path, version: &str) -> PathBuf {
    state.join(format!("running-{version}"))
}

pub fn marked(state: &Path, version: &str, kind: &str) -> Result<bool, std::io::Error> {
    match std::fs::symlink_metadata(mark(state, version, kind)) {
        Ok(meta) if meta.is_file() => Ok(true),
        Ok(_) => Err(std::io::Error::other("it is not a plain file")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

pub fn standing(state: &Path, version: &str) -> Standing {
    let there = |kind: &str| marked(state, version, kind);
    match (there("ok"), there("bad"), there("pending")) {
        (Err(_), _, _) | (_, Err(_), _) | (_, _, Err(_)) => Standing::Unreadable,
        (Ok(true), _, _) => Standing::Confirmed,
        (_, Ok(true), _) => Standing::Bad,
        (_, _, Ok(true)) => Standing::Pending,
        _ => Standing::Trusted,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub version: String,
    pub folder: PathBuf,
    pub standing: Standing,
}

fn regular(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file())
}

pub fn runnable(folder: &Path, version: &str) -> bool {
    std::fs::read_to_string(folder.join("VERSION")).is_ok_and(|text| text.trim() == version)
        && ["KELVIN-PACKAGE", "KELVIN-FILES"].iter().all(|name| regular(&folder.join(name)))
        && ["kelvin-app", "kelvin"].iter().all(|name| regular(&folder.join("bin").join(program_name(name))))
}

pub fn candidates(root: &Path) -> Vec<Candidate> {
    let state = root.join(STATE);
    let mut found: Vec<(Version, Candidate)> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let version = version_of_folder(&name)?.to_owned();
            entry.file_type().ok()?.is_dir().then_some(())?;
            let ordered = Version::parse(&version)?;
            runnable(&entry.path(), &version).then_some(())?;
            Some((ordered, Candidate { standing: standing(&state, &version), folder: entry.path(), version }))
        })
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.into_iter().map(|(_, candidate)| candidate).collect()
}

pub fn sync_dir(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        File::open(path)?.sync_all()
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        OpenOptions::new().write(true).custom_flags(0x0200_0000).open(path)?.sync_all()
    }
}

pub fn write_mark(state: &Path, version: &str, kind: &str, text: &str) -> std::io::Result<()> {
    let path = mark(state, version, kind);
    std::fs::create_dir_all(state.join(MARKS))?;
    let mut file = OpenOptions::new().create(true).truncate(true).write(true).open(&path)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    sync_dir(&state.join(MARKS))
}

pub fn remove_mark(state: &Path, version: &str, kind: &str) -> std::io::Result<()> {
    match std::fs::remove_file(mark(state, version, kind)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

pub fn confirm(state: &Path, version: &str) -> std::io::Result<()> {
    write_mark(state, version, "ok", "")?;
    forgive(state, version)
}

fn forgive(state: &Path, version: &str) -> std::io::Result<()> {
    remove_mark(state, version, "bad")?;
    let path = state.join("refused.txt");
    let Ok(text) = std::fs::read_to_string(&path) else { return Ok(()) };
    let own = format!("{version}\t");
    if !text.lines().any(|line| line.starts_with(&own)) {
        return Ok(());
    }
    let kept: String = text.lines().filter(|line| !line.starts_with(&own)).map(|line| format!("{line}\n")).collect();
    let next = state.join("refused.txt.new");
    std::fs::write(&next, kept)?;
    std::fs::rename(&next, &path)
}

pub fn refuse(state: &Path, version: &str, reason: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(state)?;
    let mut file = OpenOptions::new().create(true).append(true).open(state.join("refused.txt"))?;
    writeln!(file, "{version}\t{}", reason.replace(['\n', '\t', '\r'], " "))
}

pub fn mark_bad(state: &Path, version: &str, reason: &str) -> std::io::Result<()> {
    write_mark(state, version, "bad", reason)?;
    refuse(state, version, reason)?;
    if marked(state, version, "ok")? {
        forgive(state, version)?;
    }
    Ok(())
}

pub fn hold(state: &Path, version: &str, limit: Duration) -> Result<File, String> {
    std::fs::create_dir_all(state).map_err(|error| format!("{}: {error}", state.display()))?;
    let path = presence(state, version);
    let file = OpenOptions::new().create(true).read(true).write(true).open(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    let started = Instant::now();
    loop {
        match file.try_lock_shared() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) if started.elapsed() < limit => std::thread::sleep(Duration::from_millis(50)),
            Err(TryLockError::WouldBlock) => return Err(format!("{} is locked", path.display())),
            Err(TryLockError::Error(error)) => return Err(format!("{}: {error}", path.display())),
        }
    }
}

pub fn in_use(presence_file: &Path) -> bool {
    let Ok(file) = OpenOptions::new().read(true).open(presence_file) else { return false };
    match file.try_lock() {
        Ok(()) => {
            let _ = file.unlock();
            false
        }
        Err(TryLockError::WouldBlock) => true,
        Err(TryLockError::Error(_)) => false,
    }
}

pub fn wait_gone(state: &Path, version: &str, limit: Duration) -> bool {
    let started = Instant::now();
    while in_use(&presence(state, version)) {
        if started.elapsed() >= limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("kelvin-layout-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    pub(crate) fn unit(root: &Path, version: &str) -> PathBuf {
        let folder = root.join(app_folder_name(version));
        std::fs::create_dir_all(folder.join("bin")).unwrap();
        for name in ["kelvin-app", "kelvin"] {
            std::fs::write(folder.join("bin").join(program_name(name)), "").unwrap();
        }
        for (name, text) in [("VERSION", format!("{version}\n")), ("KELVIN-PACKAGE", "dev.kelvin.Kelvin\n".to_owned()), ("KELVIN-FILES", "kelvin-files 2\n".to_owned())] {
            std::fs::write(folder.join(name), text).unwrap();
        }
        folder
    }

    #[test]
    fn versions_are_found_newest_first_by_number_and_only_by_a_plain_folder_name() {
        let root = folder("order");
        for version in ["0.2.1", "0.10.0", "0.2.0", "1.0.0-rc.1", "1.0.0"] {
            unit(&root, version);
        }
        for name in ["app-1.2", "app-0.2.1.old", "other"] {
            std::fs::create_dir_all(root.join(name)).unwrap();
        }
        std::fs::write(root.join("app-9.9.9"), "a file").unwrap();
        let found: Vec<String> = candidates(&root).into_iter().map(|candidate| candidate.version).collect();
        assert_eq!(found, ["1.0.0", "1.0.0-rc.1", "0.10.0", "0.2.1", "0.2.0"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_folder_is_trusted_only_when_its_layout_its_version_and_its_programs_check_out() {
        let root = folder("runnable");
        unit(&root, "0.2.1");
        std::fs::create_dir_all(root.join("app-0.2.3")).unwrap();
        let wrong = unit(&root, "0.2.4");
        std::fs::write(wrong.join("VERSION"), "0.2.5\n").unwrap();
        let no_program = unit(&root, "0.2.6");
        std::fs::remove_file(no_program.join("bin").join(program_name("kelvin-app"))).unwrap();
        let program_is_a_folder = unit(&root, "0.2.7");
        std::fs::remove_file(program_is_a_folder.join("bin").join(program_name("kelvin"))).unwrap();
        std::fs::create_dir_all(program_is_a_folder.join("bin").join(program_name("kelvin"))).unwrap();
        let no_list = unit(&root, "0.2.8");
        std::fs::remove_file(no_list.join("KELVIN-FILES")).unwrap();
        let found: Vec<String> = candidates(&root).into_iter().map(|candidate| candidate.version).collect();
        assert_eq!(found, ["0.2.1"], "an empty, half written or mislabelled folder is not a version to start");
        assert!(root.join("app-0.2.3").is_dir() && wrong.is_dir() && no_program.is_dir() && no_list.is_dir(), "and it is left alone");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_marker_decides_what_a_version_is_and_an_ok_mark_wins_over_a_bad_one() {
        let root = folder("standing");
        let state = root.join(STATE);
        assert_eq!(standing(&state, "0.2.1"), Standing::Trusted);
        write_mark(&state, "0.2.1", "pending", "").unwrap();
        assert_eq!(standing(&state, "0.2.1"), Standing::Pending);
        confirm(&state, "0.2.1").unwrap();
        assert_eq!(standing(&state, "0.2.1"), Standing::Confirmed);
        mark_bad(&state, "0.2.1", "a copy died").unwrap();
        assert_eq!(standing(&state, "0.2.1"), Standing::Confirmed, "a copy that opened settles it, in either order");
        assert!(std::fs::read_to_string(state.join("refused.txt")).unwrap_or_default().is_empty() && !mark(&state, "0.2.1", "bad").exists(), "and the bad mark and refusal it wrote are taken back");
        write_mark(&state, "0.2.6", "ok", "").unwrap();
        write_mark(&state, "0.2.6", "bad", "an older launcher wrote this").unwrap();
        assert_eq!(standing(&state, "0.2.6"), Standing::Confirmed, "both marks on disk read as confirmed");
        write_mark(&state, "0.2.4", "pending", "").unwrap();
        mark_bad(&state, "0.2.4", "it did not open\nat all").unwrap();
        assert_eq!(standing(&state, "0.2.4"), Standing::Bad);
        assert_eq!(std::fs::read_to_string(state.join("refused.txt")).unwrap(), "0.2.4\tit did not open at all\n");
        refuse(&state, "0.2.5", "another").unwrap();
        write_mark(&state, "0.2.4", "bad", "late").unwrap();
        confirm(&state, "0.2.4").unwrap();
        assert_eq!(standing(&state, "0.2.4"), Standing::Confirmed);
        assert!(!mark(&state, "0.2.4", "bad").exists(), "a copy that opened takes back the bad mark an older launcher would read");
        assert_eq!(std::fs::read_to_string(state.join("refused.txt")).unwrap(), "0.2.5\tanother\n", "and the refusal of that version only");
        assert!(Standing::Trusted.known_good() && Standing::Confirmed.known_good() && !Standing::Pending.known_good() && !Standing::Bad.known_good() && !Standing::Unreadable.known_good());
        std::fs::create_dir_all(mark(&state, "0.2.2", "ok")).unwrap();
        assert_eq!(standing(&state, "0.2.2"), Standing::Unreadable, "a folder where a marker should be is not a confirmation and not an absence");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn waiting_for_a_version_to_leave_ends_when_its_last_copy_closes_and_gives_up_at_the_limit() {
        let root = folder("wait");
        let state = root.join(STATE);
        assert!(wait_gone(&state, "0.2.0", Duration::from_millis(100)));
        let held = hold(&state, "0.2.0", Duration::from_millis(200)).unwrap();
        assert!(!wait_gone(&state, "0.2.0", Duration::from_millis(150)));
        let closer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            drop(held);
        });
        assert!(wait_gone(&state, "0.2.0", Duration::from_secs(5)));
        closer.join().unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_presence_waits_for_a_cleanup_that_holds_the_version_for_a_moment_and_gives_up_at_its_limit() {
        let root = folder("hold");
        let state = root.join(STATE);
        std::fs::create_dir_all(&state).unwrap();
        let cleanup = OpenOptions::new().create(true).read(true).write(true).open(presence(&state, "0.2.0")).unwrap();
        cleanup.try_lock().unwrap();
        assert!(hold(&state, "0.2.0", Duration::from_millis(100)).is_err(), "a version that stays held is not waited for for good");
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            drop(cleanup);
        });
        assert!(hold(&state, "0.2.0", Duration::from_secs(5)).is_ok(), "a short hold of the cleanup is waited for");
        release.join().unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    pub(crate) fn comes_free(presence_file: &Path) -> bool {
        // Forced by Unix: a process that a parallel test forks holds a copy of the lock until it runs its program.
        (0..100).any(|_| {
            let free = !in_use(presence_file);
            if !free {
                std::thread::sleep(Duration::from_millis(20));
            }
            free
        })
    }

    #[test]
    fn a_version_is_in_use_while_any_copy_of_it_holds_its_presence() {
        let root = folder("presence");
        let state = root.join(STATE);
        let first = hold(&state, "0.2.0", Duration::from_millis(200)).unwrap();
        let second = hold(&state, "0.2.0", Duration::from_millis(200)).unwrap();
        assert!(in_use(&presence(&state, "0.2.0")) && !in_use(&presence(&state, "0.2.1")));
        drop(first);
        assert!(in_use(&presence(&state, "0.2.0")), "a second copy of the same version still runs");
        drop(second);
        assert!(comes_free(&presence(&state, "0.2.0")));
        let _ = std::fs::remove_dir_all(&root);
    }
}
