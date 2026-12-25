use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use kelvin_launcher::version::valid_version;

use super::target::{shape, sibling};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Txn {
    pub id: String,
    pub version: String,
    pub old_version: String,
    pub root: PathBuf,
    pub relaunch: Option<Vec<String>>,
    pub cwd: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Work(pub PathBuf);

impl Work {
    pub fn journal(&self) -> PathBuf {
        self.0.join("transaction")
    }

    pub fn lock(&self) -> PathBuf {
        self.0.join("lock")
    }

    pub fn log(&self) -> PathBuf {
        self.0.join("helper.log")
    }

    pub fn refused(&self) -> PathBuf {
        self.0.join("refused.txt")
    }
}

pub(super) fn fresh_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u128(SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_nanos()));
    hasher.write_u32(std::process::id());
    format!("{:016x}", hasher.finish())
}

pub(super) fn valid_id(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn plain(text: &str) -> bool {
    !text.contains(['\n', '\r', '\t', '\0'])
}

impl Txn {
    pub fn new(version: &str, old_version: &str, root: &Path, relaunch: Option<Vec<String>>) -> Txn {
        Txn { id: fresh_id(), version: version.to_owned(), old_version: old_version.to_owned(), root: root.to_path_buf(), relaunch, cwd: std::env::current_dir().ok() }
    }

    pub fn stage(&self) -> PathBuf {
        sibling(&self.root, ".", &format!("-update-{}", self.id)).unwrap_or_default()
    }

    pub fn staged(&self) -> PathBuf {
        self.stage().join(self.root.file_name().unwrap_or_default())
    }

    fn text(&self) -> Result<String, String> {
        let root = self.root.to_str().filter(|root| plain(root)).ok_or("the install folder name cannot be recorded")?;
        let mut text = format!("kelvin-update-request 1\nid\t{}\nversion\t{}\nold\t{}\nroot\t{root}\n", self.id, self.version, self.old_version);
        if let Some(cwd) = &self.cwd {
            let cwd = cwd.to_str().filter(|cwd| plain(cwd)).ok_or("the working folder name cannot be recorded")?;
            text.push_str(&format!("cwd\t{cwd}\n"));
        }
        if let Some(arguments) = &self.relaunch {
            text.push_str("relaunch\t1\n");
            for argument in arguments {
                if !plain(argument) {
                    return Err("an argument for the new version cannot be recorded".to_owned());
                }
                text.push_str(&format!("arg\t{argument}\n"));
            }
        }
        Ok(text)
    }

    fn parse(text: &str) -> Result<Txn, String> {
        let mut lines = text.lines();
        if lines.next() != Some("kelvin-update-request 1") {
            return Err("the update record is not one of Kelvin's".to_owned());
        }
        let (mut id, mut version, mut old, mut root, mut relaunch, mut arguments, mut cwd) = (None, None, None, None, false, Vec::new(), None);
        for line in lines {
            let (key, value) = line.split_once('\t').ok_or("the update record is damaged")?;
            match key {
                "id" => id = Some(value.to_owned()),
                "version" => version = Some(value.to_owned()),
                "old" => old = Some(value.to_owned()),
                "root" => root = Some(PathBuf::from(value)),
                "cwd" => cwd = Some(PathBuf::from(value)),
                "relaunch" => relaunch = value == "1",
                "arg" => arguments.push(value.to_owned()),
                _ => return Err("the update record is damaged".to_owned()),
            }
        }
        let (Some(id), Some(version), Some(old_version), Some(root)) = (id, version, old, root) else { return Err("the update record is incomplete".to_owned()) };
        if !valid_id(&id) || !valid_version(&version) || !valid_version(&old_version) {
            return Err("the update record names something that is not an update".to_owned());
        }
        shape(&root, None)?;
        Ok(Txn { id, version, old_version, root, relaunch: relaunch.then_some(arguments), cwd })
    }
}

fn open(path: &Path) -> std::io::Result<File> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    OpenOptions::new().create(true).read(true).write(true).open(path)
}

fn named(path: &Path, error: impl std::fmt::Display) -> String {
    format!("{}: {error}", path.display())
}

pub(super) struct Guard {
    file: File,
    pub work: Work,
}

impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

pub(super) fn lock(work: &Work) -> Result<Option<Guard>, String> {
    let file = open(&work.lock()).map_err(|error| named(&work.lock(), error))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(Guard { file, work: work.clone() })),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(named(&work.lock(), error)),
    }
}

pub(super) fn lock_within(work: &Work, limit: Duration) -> Result<Option<Guard>, String> {
    let started = Instant::now();
    loop {
        if let Some(guard) = lock(work)? {
            return Ok(Some(guard));
        }
        if started.elapsed() >= limit {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

pub(super) struct Held(pub File);

impl Drop for Held {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

pub(super) fn download_slot(work: &Work) -> Result<Option<Held>, String> {
    let path = work.0.join("download.lock");
    let file = open(&path).map_err(|error| named(&path, error))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(Held(file))),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(named(&path, error)),
    }
}

pub(super) fn others_running(lock_file: &Path) -> bool {
    let Ok(file) = open(lock_file) else { return false };
    match file.try_lock() {
        Ok(()) => {
            let _ = file.unlock();
            false
        }
        Err(TryLockError::WouldBlock) => true,
        Err(TryLockError::Error(_)) => false,
    }
}

pub(super) fn wait_alone(lock_file: &Path, limit: Duration) -> Option<Held> {
    let file = open(lock_file).ok()?;
    let started = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Some(Held(file)),
            Err(TryLockError::WouldBlock) if started.elapsed() < limit => std::thread::sleep(Duration::from_millis(100)),
            Err(_) => return None,
        }
    }
}

pub(super) fn join(lock_file: &Path, limit: Duration) -> Result<File, String> {
    let file = open(lock_file).map_err(|error| named(lock_file, error))?;
    let started = Instant::now();
    loop {
        match file.try_lock_shared() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) if started.elapsed() < limit => std::thread::sleep(Duration::from_millis(100)),
            Err(TryLockError::WouldBlock) => return Err("an update is being installed".to_owned()),
            Err(TryLockError::Error(error)) => return Err(named(lock_file, error)),
        }
    }
}

pub(super) fn sync_dir(path: &Path) -> Result<(), String> {
    kelvin_launcher::layout::sync_dir(path).map_err(|error| named(path, error))
}

pub(super) fn young(guard: &Guard) -> bool {
    std::fs::metadata(guard.work.journal()).and_then(|meta| meta.modified()).ok().and_then(|modified| SystemTime::now().duration_since(modified).ok()).is_some_and(|age| age < Duration::from_secs(300))
}

pub(super) fn write(guard: &Guard, txn: &Txn) -> Result<(), String> {
    use std::io::Write;
    let text = txn.text()?;
    let work = &guard.work;
    let temporary = work.0.join("transaction.new");
    let mut file = File::create(&temporary).map_err(|error| named(&temporary, error))?;
    file.write_all(text.as_bytes()).and_then(|()| file.sync_all()).map_err(|error| named(&temporary, error))?;
    drop(file);
    std::fs::rename(&temporary, work.journal()).map_err(|error| named(&work.journal(), error))?;
    sync_dir(&work.0)
}

pub(super) fn read(guard: &Guard) -> Result<Option<Txn>, String> {
    let work = &guard.work;
    let text = match std::fs::read_to_string(work.journal()) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(named(&work.journal(), error)),
    };
    match Txn::parse(&text) {
        Ok(txn) => Ok(Some(txn)),
        Err(error) => {
            let aside = work.0.join("transaction.damaged");
            std::fs::rename(work.journal(), &aside).map_err(|rename| named(&work.journal(), rename))?;
            Err(format!("{error}; the record was set aside as {} and nothing else was touched", aside.display()))
        }
    }
}

pub(super) fn clear(guard: &Guard) -> Result<(), String> {
    let work = &guard.work;
    match std::fs::remove_file(work.journal()) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(named(&work.journal(), error)),
        _ => {}
    }
    sync_dir(&work.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("kelvin-journal-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn root_of(parent: &Path) -> PathBuf {
        parent.join("apps").join(if cfg!(target_os = "macos") { "Kelvin.app" } else { "Kelvin" })
    }

    fn held(work: &Work) -> Guard {
        lock(work).unwrap().unwrap()
    }

    #[test]
    fn a_record_reads_back_as_written_and_a_record_that_names_something_else_is_set_aside_with_everything_kept() {
        let parent = folder("record");
        let work = Work(parent.join("cache"));
        let root = root_of(&parent);
        let guard = held(&work);
        let mut txn = Txn::new("0.3.0", "0.2.1", &root, Some(vec!["--flag".to_owned(), "relative/board.kicad_pro".to_owned()]));
        txn.cwd = Some(parent.join("a folder with spaces"));
        write(&guard, &txn).unwrap();
        assert_eq!(read(&guard).unwrap().unwrap(), txn);
        txn.relaunch = None;
        write(&guard, &txn).unwrap();
        assert_eq!(read(&guard).unwrap().unwrap(), txn);

        let text = std::fs::read_to_string(work.journal()).unwrap();
        for (from, to) in [("version\t0.3.0", "version\t../../x"), (&format!("id\t{}", txn.id), "id\t1234"), ("root\t", "root\trelative/path/"), ("old\t0.2.1", "old\t")] {
            std::fs::write(work.journal(), text.replacen(from, to, 1)).unwrap();
            let error = read(&guard).unwrap_err();
            assert!(error.contains("transaction.damaged") && error.contains("nothing else was touched"), "{to}: {error}");
            assert!(work.0.join("transaction.damaged").exists() && !work.journal().exists(), "the record is kept, not deleted: {to}");
            assert_eq!(read(&guard).unwrap(), None, "a record that was set aside does not block the next update");
        }
        assert!(Txn::new("0.3.0", "0.2.1", &root, Some(vec!["a\nb".to_owned()])).text().is_err(), "an argument with a line break cannot be recorded");
        let _ = std::fs::remove_dir_all(&parent);
    }

    #[test]
    fn a_record_that_cannot_be_read_for_a_passing_reason_stays_where_it_is() {
        let parent = folder("unreadable");
        let work = Work(parent.join("cache"));
        let guard = held(&work);
        std::fs::create_dir_all(work.journal()).unwrap();
        assert!(read(&guard).is_err());
        assert!(work.journal().exists() && !work.0.join("transaction.damaged").exists(), "a read error is not a verdict on the record");
        let _ = std::fs::remove_dir_all(&parent);
    }

    #[test]
    fn every_path_of_a_transaction_is_inside_one_folder_beside_the_install_named_with_its_own_id() {
        let root = root_of(&std::env::temp_dir());
        let (one, two) = (Txn::new("0.3.0", "0.2.1", &root, None), Txn::new("0.3.0", "0.2.1", &root, None));
        assert_ne!(one.id, two.id);
        assert_eq!(one.stage().parent(), root.parent());
        assert!(one.stage().file_name().unwrap().to_string_lossy().ends_with(&one.id));
        assert_eq!(one.staged().parent(), Some(one.stage().as_path()));
        assert_eq!(one.staged(), one.stage().join(root.file_name().unwrap()));
    }

    #[test]
    fn the_install_lock_is_free_as_soon_as_its_holder_lets_go_even_while_a_child_process_still_has_a_copy_of_the_handle() {
        let parent = folder("inherited");
        let work = Work(parent.join("cache"));
        let guard = held(&work);
        let copy = guard.file.try_clone().unwrap();
        drop(guard);
        assert!(lock(&work).unwrap().is_some(), "a tidy or an update right after another one is not skipped");
        drop(copy);
        let _ = std::fs::remove_dir_all(&parent);
    }

    #[test]
    fn the_install_lock_is_held_by_one_handle_at_a_time_and_is_free_again_when_the_handle_is_dropped() {
        let parent = folder("lock");
        let work = Work(parent.join("cache"));
        let first = lock(&work).unwrap().expect("the first handle takes the lock");
        assert!(lock(&work).unwrap().is_none(), "a second handle, here or in another process, does not");
        assert!(lock_within(&work, Duration::from_millis(250)).unwrap().is_none(), "waiting for it ends at the limit");
        let took = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let (work, took) = (work.clone(), took.clone());
                std::thread::spawn(move || {
                    if lock(&work).unwrap().is_some() {
                        took.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    }
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap();
        }
        assert_eq!(took.load(std::sync::atomic::Ordering::SeqCst), 0, "while one holds it, eight contenders at once get nothing");
        drop(first);
        assert!(lock_within(&work, Duration::from_secs(3)).unwrap().is_some(), "and it is free once the holder is done");
        let _ = std::fs::remove_dir_all(&parent);
    }

    #[test]
    fn a_running_copy_keeps_an_installer_waiting_and_several_running_copies_do_not_exclude_each_other() {
        let parent = folder("presence");
        let lock_file = parent.join(".Kelvin.app.lock");
        assert!(!others_running(&lock_file));
        let one = join(&lock_file, Duration::from_millis(100)).unwrap();
        let two = join(&lock_file, Duration::from_millis(100)).unwrap();
        assert!(others_running(&lock_file));
        assert!(wait_alone(&lock_file, Duration::from_millis(250)).is_none(), "the installer waits for every copy and gives up at its limit");
        drop(one);
        assert!(others_running(&lock_file), "one copy is still running");
        drop(two);
        let alone = wait_alone(&lock_file, Duration::from_millis(250)).expect("nobody runs");
        assert!(join(&lock_file, Duration::from_millis(250)).is_err(), "a copy that starts while the installer works waits and then gives way");
        drop(alone);
        assert!(join(&lock_file, Duration::from_millis(250)).is_ok());
        let _ = std::fs::remove_dir_all(&parent);
    }

    #[test]
    fn clearing_a_request_removes_the_record_and_a_record_that_cannot_be_removed_is_reported_and_stays() {
        let parent = folder("clear");
        let work = Work(parent.join("cache"));
        let guard = held(&work);
        let txn = Txn::new("0.3.0", "0.2.1", &root_of(&parent), None);
        write(&guard, &txn).unwrap();
        clear(&guard).unwrap();
        assert_eq!(read(&guard).unwrap(), None);
        clear(&guard).unwrap();
        std::fs::create_dir_all(work.journal().join("inner")).unwrap();
        let error = clear(&guard).unwrap_err();
        assert!(error.contains("transaction"), "{error}");
        assert!(work.journal().exists(), "what could not be removed is still there");
        let _ = std::fs::remove_dir_all(&parent);
    }
}
