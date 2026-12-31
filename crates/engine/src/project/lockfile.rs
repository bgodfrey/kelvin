// Port of KiCad 10.0.8 include/lockfile.h.

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::Value;

use super::platform::{host_name, user_id};

pub const LOCK_FILE_PREFIX: &str = "~";
pub const LOCK_FILE_EXTENSION: &str = "lck";

const SHARED_LOCK_TRIES: u32 = 50;
const SHARED_LOCK_PAUSE: Duration = Duration::from_millis(4);

pub fn lock_path(file: &Path) -> PathBuf {
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    file.with_file_name(format!("{LOCK_FILE_PREFIX}{name}.{LOCK_FILE_EXTENSION}"))
}

pub fn lock_info(username: &str, hostname: &str) -> String {
    let quote = |s: &str| serde_json::to_string(s).expect("a string serializes");
    format!("{{\"hostname\":{},\"username\":{}}}", quote(hostname), quote(username))
}

fn read_owner(path: &Path) -> Option<(String, String)> {
    let text = std::fs::read_to_string(path).ok()?;
    let json: Value = serde_json::from_str(&text).ok()?;
    Some((json.get("username")?.as_str()?.to_string(), json.get("hostname")?.as_str()?.to_string()))
}

pub fn is_held_by_this_user(lock: &Path) -> bool {
    read_owner(lock).is_some_and(|(user, host)| user == user_id() && host == host_name())
}

pub fn project_lock_files(file: &Path) -> Vec<PathBuf> {
    if file.extension().is_none_or(|extension| extension != "kicad_pro") {
        return vec![file.to_path_buf()];
    }
    let sheet = std::fs::read(file).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|json| {
            let name = Path::new(json.pointer("/schematic/top_level_sheets/0/filename")?.as_str()?);
            (name.file_name()? == name && name.extension()? == "kicad_sch").then(|| file.with_file_name(name))
        }).filter(|path| path.is_file()).unwrap_or_else(|| file.with_extension("kicad_sch"));
    let documents = [sheet, file.with_extension("kicad_pcb")];
    std::iter::once(file.to_path_buf()).chain(documents.into_iter().filter(|document| document.is_file())).collect()
}

fn held_here() -> MutexGuard<'static, BTreeMap<PathBuf, usize>> {
    static HELD: Mutex<BTreeMap<PathBuf, usize>> = Mutex::new(BTreeMap::new());
    HELD.lock().unwrap_or_else(PoisonError::into_inner)
}

fn held_key(lock: &Path) -> PathBuf {
    std::fs::canonicalize(lock).unwrap_or_else(|_| lock.to_path_buf())
}

// Forced by NFS and SMB: they emulate a file lock with one that an exclusive claim can only take on a handle that may write, and a shared one on a handle that may read.
fn open_to_lock(lock: &Path) -> std::io::Result<File> {
    OpenOptions::new().read(true).write(true).open(lock).or_else(|_| File::open(lock))
}

fn held_by_a_live_process(lock: &Path) -> bool {
    open_to_lock(lock).is_ok_and(|file| matches!(file.try_lock(), Err(TryLockError::WouldBlock)))
}

pub fn held_by_another_process_in(dir: &Path) -> bool {
    std::fs::read_dir(dir).into_iter().flatten().filter_map(Result::ok).map(|entry| entry.path()).any(|path| {
        path.file_name().is_some_and(|name| name.to_string_lossy().starts_with(LOCK_FILE_PREFIX))
            && path.extension().is_some_and(|extension| extension == LOCK_FILE_EXTENSION)
            && !held_here().contains_key(&held_key(&path))
            && held_by_a_live_process(&path)
    })
}

// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) include/lockfile.h (LOCKFILE::Inspect).
pub struct ForeignLock {
    pub lock_file: PathBuf,
    pub username: String,
    pub hostname: String,
    pub held: bool,
}

pub fn inspect(file: &Path) -> Option<ForeignLock> {
    let lock_file = lock_path(file);
    if !lock_file.is_file() {
        return None;
    }
    let (username, hostname) = read_owner(&lock_file).unwrap_or_default();
    let held = held_by_a_live_process(&lock_file);
    Some(ForeignLock { lock_file, username, hostname, held })
}

fn shared_lock_soon(file: &File) -> Result<(), TryLockError> {
    for _ in 1..SHARED_LOCK_TRIES {
        match file.try_lock_shared() {
            Err(TryLockError::WouldBlock) => std::thread::sleep(SHARED_LOCK_PAUSE),
            done => return done,
        }
    }
    file.try_lock_shared()
}

fn remove_unless_held(lock: &Path) {
    if let Ok(file) = open_to_lock(lock)
        && !matches!(file.try_lock(), Err(TryLockError::WouldBlock))
        && !replaced(lock, &file)
    {
        let _ = std::fs::remove_file(lock);
    }
}

fn replaced(lock: &Path, file: &File) -> bool {
    let Ok(ours) = file.try_clone().and_then(same_file::Handle::from_file) else { return false };
    !same_file::Handle::from_path(lock).is_ok_and(|named| named == ours)
}

#[derive(Debug)]
struct Hold {
    path: PathBuf,
    shared: Option<File>,
}

impl Hold {
    // Forced by Windows: an exclusive lock stops KiCad and Kelvin from reading the owner, so the holder shares the lock and a probe asks for it exclusively.
    fn new(path: &Path) -> Option<Hold> {
        let shared = match open_to_lock(path) {
            Ok(file) => match shared_lock_soon(&file) {
                Err(TryLockError::WouldBlock) => return None,
                Ok(()) => Some(file),
                Err(TryLockError::Error(_)) => None,
            },
            Err(_) => None,
        };
        let key = held_key(path);
        *held_here().entry(key.clone()).or_default() += 1;
        Some(Hold { path: key, shared })
    }

    fn created(path: &Path, file: File) -> Option<Hold> {
        match file.try_lock_shared() {
            Err(TryLockError::WouldBlock) => return None,
            Ok(()) | Err(TryLockError::Error(_)) if replaced(path, &file) => return None,
            _ => {}
        }
        let key = held_key(path);
        *held_here().entry(key.clone()).or_default() += 1;
        Some(Hold { path: key, shared: Some(file) })
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        if let Some(file) = &self.shared {
            let _ = file.unlock();
        }
        let mut held = held_here();
        if let Some(count) = held.get_mut(&self.path) {
            *count -= 1;
            if *count == 0 {
                held.remove(&self.path);
            }
        }
    }
}

fn dir_writable(path: &Path) -> bool {
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    std::fs::metadata(dir).is_ok_and(|m| m.is_dir() && !m.permissions().readonly())
}

#[derive(Debug)]
pub struct Lockfile {
    pub original_file: PathBuf,
    pub lock_filename: PathBuf,
    pub username: String,
    pub hostname: String,
    file_created: bool,
    status: bool,
    remove_on_release: bool,
    pub error_msg: String,
    hold: Option<Hold>,
}

impl Lockfile {
    pub fn new(filename: &Path) -> Lockfile {
        let mut lock = Lockfile {
            original_file: filename.to_path_buf(),
            lock_filename: PathBuf::new(),
            username: String::new(),
            hostname: String::new(),
            file_created: false,
            status: false,
            remove_on_release: true,
            error_msg: String::new(),
            hold: None,
        };
        if filename.as_os_str().is_empty() {
            return lock;
        }
        let path = lock_path(filename);
        if !dir_writable(&path) {
            lock.status = true;
            lock.remove_on_release = false;
            return lock;
        }
        lock.lock_filename = path;
        lock.create();
        lock
    }

    fn create(&mut self) {
        match OpenOptions::new().read(true).write(true).create_new(true).open(&self.lock_filename) {
            Ok(mut file) => {
                self.file_created = true;
                self.status = true;
                self.username = user_id();
                self.hostname = host_name();
                if file.write_all(lock_info(&self.username, &self.hostname).as_bytes()).is_err() {
                    if file.try_lock().is_ok() && !replaced(&self.lock_filename, &file) {
                        let _ = std::fs::remove_file(&self.lock_filename);
                    }
                    self.file_created = false;
                    self.status = false;
                    self.error_msg = "Failed to access lock file".into();
                } else if let Some(hold) = Hold::created(&self.lock_filename, file) {
                    self.hold = Some(hold);
                } else {
                    self.file_created = false;
                    self.status = false;
                    self.report_existing();
                }
            }
            Err(_) if self.lock_filename.is_file() => self.report_existing(),
            Err(_) => self.error_msg = "Failed to access lock file".into(),
        }
    }

    fn report_existing(&mut self) {
        let (username, hostname) = read_owner(&self.lock_filename).unwrap_or_default();
        self.username = username;
        self.hostname = hostname;
        self.error_msg = "Lock file already exists".into();
    }

    pub fn reclaim(&mut self, remove_on_release: bool) -> bool {
        if self.file_created || held_here().contains_key(&held_key(&self.lock_filename)) {
            return self.override_lock(remove_on_release);
        }
        let stale = match open_to_lock(&self.lock_filename) {
            Ok(stale) => Some(stale),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return false,
        };
        if let Some(stale) = &stale {
            match stale.try_lock() {
                Ok(()) => {}
                Err(TryLockError::WouldBlock) => return false,
                Err(TryLockError::Error(_)) => return self.override_lock(remove_on_release),
            }
            if replaced(&self.lock_filename, stale) || std::fs::remove_file(&self.lock_filename).is_err() {
                return false;
            }
        }
        self.create();
        if !self.file_created {
            return false;
        }
        self.remove_on_release = remove_on_release;
        self.error_msg.clear();
        true
    }

    pub fn override_lock(&mut self, remove_on_release: bool) -> bool {
        if self.file_created {
            self.remove_on_release = remove_on_release;
            return true;
        }
        let held = held_here().contains_key(&held_key(&self.lock_filename)) || held_by_a_live_process(&self.lock_filename);
        if !held {
            let (user, host) = (user_id(), host_name());
            if std::fs::write(&self.lock_filename, lock_info(&user, &host)).is_err() {
                return false;
            }
            (self.username, self.hostname) = (user, host);
        }
        let Some(hold) = Hold::new(&self.lock_filename) else { return false };
        self.hold = Some(hold);
        self.file_created = true;
        self.status = true;
        self.remove_on_release = remove_on_release;
        self.error_msg.clear();
        true
    }

    pub fn is_locked_by_me(&self) -> bool {
        if self.username.is_empty() && self.hostname.is_empty() {
            return true;
        }
        self.username == user_id() && self.hostname == host_name()
    }

    pub fn held_by_other_process(&self) -> bool {
        !self.file_created && !held_here().contains_key(&held_key(&self.lock_filename)) && held_by_a_live_process(&self.lock_filename)
    }

    pub fn shared_with_another_process(&self) -> bool {
        let Some(file) = self.hold.as_ref().and_then(|hold| hold.shared.as_ref()) else { return false };
        if held_here().get(&held_key(&self.lock_filename)).is_some_and(|count| *count > 1) {
            return false;
        }
        let _ = file.unlock();
        let shared = matches!(file.try_lock(), Err(TryLockError::WouldBlock));
        let _ = file.unlock();
        let _ = shared_lock_soon(file);
        shared
    }

    pub fn locked(&self) -> bool {
        self.file_created
    }

    pub fn valid(&self) -> bool {
        self.status
    }

    fn check_user_and_host(&self) -> bool {
        read_owner(&self.lock_filename).is_some_and(|(user, host)| user == self.username && host == self.hostname)
    }

    pub fn unlock_file(&mut self) {
        if self.file_created && self.check_user_and_host() {
            let last = held_here().get(&held_key(&self.lock_filename)).is_none_or(|count| *count == 1);
            self.hold = None;
            if self.remove_on_release && last {
                remove_unless_held(&self.lock_filename);
            }
            self.file_created = false;
            self.status = false;
            self.error_msg.clear();
        }
    }
}

impl Drop for Lockfile {
    fn drop(&mut self) {
        self.unlock_file();
    }
}
