// Port of KiCad 10.0.8 include/lockfile.h.

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde_json::Value;

use super::platform::{host_name, user_id};

pub const LOCK_FILE_PREFIX: &str = "~";
pub const LOCK_FILE_EXTENSION: &str = "lck";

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
    let documents = ["kicad_sch", "kicad_pcb"].map(|extension| file.with_extension(extension));
    std::iter::once(file.to_path_buf()).chain(documents.into_iter().filter(|document| document.is_file())).collect()
}

fn held_here() -> MutexGuard<'static, BTreeMap<PathBuf, usize>> {
    static HELD: Mutex<BTreeMap<PathBuf, usize>> = Mutex::new(BTreeMap::new());
    HELD.lock().unwrap_or_else(PoisonError::into_inner)
}

fn held_key(lock: &Path) -> PathBuf {
    std::fs::canonicalize(lock).unwrap_or_else(|_| lock.to_path_buf())
}

fn held_by_a_live_process(lock: &Path) -> bool {
    File::open(lock).is_ok_and(|file| matches!(file.try_lock(), Err(TryLockError::WouldBlock)))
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

#[derive(Debug)]
struct Hold {
    path: PathBuf,
    _shared: Option<File>,
}

impl Hold {
    // Forced by Windows: an exclusive lock stops KiCad and Kelvin from reading the owner, so the holder shares the lock and a probe asks for it exclusively.
    fn new(path: &Path) -> Hold {
        let key = held_key(path);
        *held_here().entry(key.clone()).or_default() += 1;
        Hold { path: key, _shared: File::open(path).ok().filter(|file| file.try_lock_shared().is_ok()) }
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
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
        match OpenOptions::new().write(true).create_new(true).open(&lock.lock_filename) {
            Ok(mut file) => {
                lock.file_created = true;
                lock.status = true;
                lock.username = user_id();
                lock.hostname = host_name();
                if file.write_all(lock_info(&lock.username, &lock.hostname).as_bytes()).is_err() {
                    let _ = std::fs::remove_file(&lock.lock_filename);
                    lock.file_created = false;
                    lock.status = false;
                    lock.error_msg = "Failed to access lock file".into();
                } else {
                    drop(file);
                    lock.hold = Some(Hold::new(&lock.lock_filename));
                }
            }
            Err(_) if lock.lock_filename.is_file() => {
                let (username, hostname) = read_owner(&lock.lock_filename).unwrap_or_default();
                lock.username = username;
                lock.hostname = hostname;
                lock.error_msg = "Lock file already exists".into();
            }
            Err(_) => lock.error_msg = "Failed to access lock file".into(),
        }
        lock
    }

    pub fn override_lock(&mut self, remove_on_release: bool) -> bool {
        if self.file_created {
            self.remove_on_release = remove_on_release;
            return true;
        }
        let user = user_id();
        let host = host_name();
        let ours = held_here().contains_key(&held_key(&self.lock_filename));
        if !ours && std::fs::write(&self.lock_filename, lock_info(&user, &host)).is_err() {
            let borrowed = held_by_a_live_process(&self.lock_filename);
            self.status |= borrowed;
            return borrowed;
        }
        self.hold = Some(Hold::new(&self.lock_filename));
        self.username = user;
        self.hostname = host;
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
            if self.remove_on_release && held_here().get(&held_key(&self.lock_filename)).is_none_or(|count| *count == 1) {
                let _ = std::fs::remove_file(&self.lock_filename);
            }
            self.hold = None;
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
