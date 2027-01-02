use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use crate::sch::hierarchy::normalize;

pub type Ask = Box<dyn FnMut(&Path) -> Option<Vec<u8>> + Send>;

struct Served {
    ask: Ask,
    kept: BTreeMap<PathBuf, Option<Arc<Vec<u8>>>>,
}

static SERVED: OnceLock<Mutex<Served>> = OnceLock::new();

fn view() -> Option<MutexGuard<'static, Served>> {
    SERVED.get().map(|served| served.lock().unwrap_or_else(PoisonError::into_inner))
}

fn fetch(served: &mut Served, path: &Path) -> Option<Arc<Vec<u8>>> {
    let path = normalize(path);
    if !path.is_absolute() {
        return None;
    }
    if let Some(known) = served.kept.get(&path) {
        return known.clone();
    }
    let found = (served.ask)(&path).map(Arc::new);
    served.kept.insert(path, found.clone());
    found
}

pub fn serve_from(ask: Ask) {
    if SERVED.set(Mutex::new(Served { ask, kept: BTreeMap::new() })).is_err() {
        panic!("the file view of the simulation worker is set once");
    }
}

pub fn served() -> bool {
    SERVED.get().is_some()
}

pub fn is_file(path: &Path) -> bool {
    match view() {
        Some(mut served) => fetch(&mut served, path).is_some(),
        None => path.is_file(),
    }
}

pub fn exists(path: &Path) -> bool {
    match view() {
        Some(mut served) => fetch(&mut served, path).is_some(),
        None => path.exists(),
    }
}

pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    match view() {
        Some(mut served) => fetch(&mut served, path).map(|bytes| bytes.to_vec()).ok_or_else(|| io::ErrorKind::NotFound.into()),
        None => std::fs::read(path),
    }
}

pub fn identity(path: &Path) -> PathBuf {
    if served() {
        return normalize(path);
    }
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

pub fn keep(path: &Path, data: &[u8]) -> io::Result<()> {
    if let Some(mut served) = view() {
        served.kept.insert(normalize(path), Some(Arc::new(data.to_vec())));
        return Ok(());
    }
    use std::io::Write;
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    match std::fs::File::create_new(path) {
        Ok(mut file) => file.write_all(data),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            let metadata = path.symlink_metadata()?;
            if metadata.is_file() && metadata.len() == data.len() as u64 && std::fs::read(path)? == data {
                Ok(())
            } else {
                Err(io::Error::new(io::ErrorKind::InvalidData, "The cached simulation model differs from its source."))
            }
        }
        Err(error) => Err(error),
    }
}
