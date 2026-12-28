use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DiskStamp {
    len: u64,
    modified: SystemTime,
}

impl DiskStamp {
    fn of(file: &Path) -> Option<DiskStamp> {
        std::fs::metadata(file).ok().and_then(|data| Some(DiskStamp { len: data.len(), modified: data.modified().ok()? }))
    }
}

#[derive(Clone, Default, Debug)]
pub struct DiskStamps(Arc<Mutex<BTreeMap<PathBuf, Option<DiskStamp>>>>);

impl DiskStamps {
    fn held(&self) -> MutexGuard<'_, BTreeMap<PathBuf, Option<DiskStamp>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn note<'a>(&self, files: impl IntoIterator<Item = &'a Path>) {
        let mut held = self.held();
        for file in files {
            held.insert(file.to_path_buf(), DiskStamp::of(file));
        }
    }

    pub fn changed(&self, files: &[PathBuf]) -> Vec<PathBuf> {
        let held = self.held();
        files.iter().filter(|&file| held.get(file).is_some_and(|known| *known != DiskStamp::of(file))).cloned().collect()
    }

    pub fn is_current(&self, file: &Path) -> bool {
        self.held().get(file).is_some_and(|known| known.is_some() && *known == DiskStamp::of(file))
    }

    pub fn renote<'a>(&self, files: impl IntoIterator<Item = &'a Path>) {
        let mut held = self.held();
        for file in files {
            if let Some(known) = held.get_mut(file) {
                *known = DiskStamp::of(file);
            }
        }
    }

    pub(crate) fn renote_holding(&self, file: &Path, text: &str) {
        let stamp = DiskStamp::of(file);
        if std::fs::read(file).is_ok_and(|on_disk| on_disk == text.as_bytes())
            && let Some(known) = self.held().get_mut(file)
        {
            *known = stamp;
        }
    }

    pub(crate) fn note_known(&self) {
        for (file, known) in self.held().iter_mut() {
            *known = DiskStamp::of(file);
        }
    }

    pub(crate) fn keep_earlier(&self, earlier: &DiskStamps) {
        let mut held = self.held();
        for (file, before) in earlier.held().iter() {
            if let Some(known) = held.get_mut(file) {
                *known = *before;
            }
        }
    }
}

#[derive(Debug)]
pub struct ChangedOnDisk(pub Vec<PathBuf>);

impl fmt::Display for ChangedOnDisk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, path) in self.0.iter().enumerate() {
            if index != 0 {
                f.write_str(". ")?;
            }
            match path.try_exists() {
                Ok(false) => write!(f, "{} is missing from disk. Saving would recreate it", path.display())?,
                Ok(true) => write!(f, "{} was written on disk after Kelvin read it. Saving would overwrite that change", path.display())?,
                Err(error) => write!(f, "Cannot verify {} before saving. {error}", path.display())?,
            }
        }
        Ok(())
    }
}

impl std::error::Error for ChangedOnDisk {}
