use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::kiid::Kiid;

use super::LocalHistory;

const COPIES: &str = "baseline-copies";
const STALE: Duration = Duration::from_secs(3600);

pub struct BaselineCopy(PathBuf);

impl BaselineCopy {
    fn copy_into(directory: &Path, name: &str, file: &Path) -> Option<BaselineCopy> {
        std::fs::create_dir_all(directory).ok()?;
        let destination = directory.join(name);
        let mut target = OpenOptions::new().write(true).create_new(true).open(&destination).ok()?;
        let copy = BaselineCopy(destination);
        std::io::copy(&mut File::open(file).ok()?, &mut target).ok()?;
        Some(copy)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for BaselineCopy {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub enum Baseline {
    Copied(BaselineCopy),
    Read(Vec<u8>),
}

impl LocalHistory {
    fn baseline_copies(&self) -> PathBuf {
        self.history.join(COPIES)
    }

    pub fn sweep_baseline_copies(&self) {
        let Ok(entries) = std::fs::read_dir(self.baseline_copies()) else { return };
        for entry in entries.flatten() {
            let old = entry.metadata().and_then(|meta| meta.modified()).ok().and_then(|time| time.elapsed().ok()).is_some_and(|age| age > STALE);
            if old {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    pub fn baseline_of(&self, file: &Path) -> Option<Baseline> {
        let name = format!("{}-{}", std::process::id(), Kiid::random());
        match BaselineCopy::copy_into(&self.baseline_copies(), &name, file) {
            Some(copy) => Some(Baseline::Copied(copy)),
            None => std::fs::read(file).ok().map(Baseline::Read),
        }
    }

    pub fn store_baseline(&self, baseline: Baseline) -> Option<String> {
        match baseline {
            Baseline::Copied(copy) => self.store_file(copy.path()).or_else(|| self.store_blob(&std::fs::read(copy.path()).ok()?)),
            Baseline::Read(bytes) => self.store_blob(&bytes),
        }
    }
}

#[cfg(test)]
pub(super) fn copies_directory(history: &LocalHistory) -> PathBuf {
    history.baseline_copies()
}

#[cfg(all(test, unix))]
pub(super) fn copy_named(directory: &Path, name: &str, file: &Path) -> Option<BaselineCopy> {
    BaselineCopy::copy_into(directory, name, file)
}
