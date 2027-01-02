use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DiskStamp {
    Missing,
    Unreadable,
    Present { len: u64, modified: SystemTime, digest: blake3::Hash },
}

impl DiskStamp {
    fn of(file: &Path) -> Self {
        let data = match std::fs::metadata(file) {
            Ok(data) if data.is_file() => data,
            Ok(_) => return Self::Unreadable,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Self::Missing,
            Err(_) => return Self::Unreadable,
        };
        let Ok(input) = std::fs::File::open(file) else { return Self::Unreadable };
        let Ok(modified) = data.modified() else { return Self::Unreadable };
        let mut hasher = blake3::Hasher::new();
        if hasher.update_reader(input).is_err() {
            return Self::Unreadable;
        }
        Self::Present { len: data.len(), modified, digest: hasher.finalize() }
    }

    fn metadata_changed(&self, file: &Path) -> bool {
        match (self, std::fs::metadata(file)) {
            (Self::Missing, Err(error)) => error.kind() != std::io::ErrorKind::NotFound,
            (Self::Present { len, modified, .. }, Ok(data)) => *len != data.len() || Some(*modified) != data.modified().ok(),
            _ => true,
        }
    }
}

#[derive(Clone, Default, Debug)]
pub struct DiskStamps(Arc<Mutex<BTreeMap<PathBuf, DiskStamp>>>);

impl DiskStamps {
    fn held(&self) -> MutexGuard<'_, BTreeMap<PathBuf, DiskStamp>> {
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
        files.iter().filter(|&file| held.get(file).is_some_and(|known| known.metadata_changed(file))).cloned().collect()
    }

    pub(crate) fn conflicts(&self, files: &[PathBuf]) -> Vec<PathBuf> {
        let held = self.held();
        files.iter().filter(|&file| held.get(file).is_some_and(|known| {
            *known == DiskStamp::Unreadable || *known != DiskStamp::of(file)
        })).cloned().collect()
    }

    pub fn is_current(&self, file: &Path) -> bool {
        self.held().get(file).is_some_and(|known| matches!(known, DiskStamp::Present { .. }) && *known == DiskStamp::of(file))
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
        if let DiskStamp::Present { digest, .. } = stamp
            && digest == blake3::hash(text.as_bytes())
            && let Some(known) = self.held().get_mut(file)
        {
            *known = stamp;
        }
    }

    pub(crate) fn allow_replacement(&self, files: &[PathBuf]) -> impl FnOnce() + use<> {
        let stamps = self.clone();
        let shown: Vec<_> = self.held().keys()
            .filter(|path| files.iter().any(|file| crate::same_file_on_disk(path, file)))
            .map(|file| (file.clone(), DiskStamp::of(file)))
            .collect();
        move || stamps.held().extend(shown)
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
