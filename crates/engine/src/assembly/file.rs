use std::collections::BTreeSet;
use std::path::Path;
use std::{fmt, fs, io};

use super::Assembly;
use crate::atomic_file;

pub const EXTENSION: &str = "kelvin-assembly";
const VERSION: u32 = 1;

#[derive(Debug)]
pub enum FileError {
    Io(io::Error),
    Shape(serde_json::Error),
    Newer(u32),
    Twice(String),
}

impl fmt::Display for FileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => error.fmt(f),
            Self::Shape(error) => write!(f, "The assembly file cannot be read: {error}"),
            Self::Newer(version) => write!(f, "A newer Kelvin made this assembly (file version {version}). Update Kelvin to open it."),
            Self::Twice(id) => write!(f, "Two items in the assembly are named \"{id}\". Give each its own name."),
        }
    }
}

impl std::error::Error for FileError {}

impl From<io::Error> for FileError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

fn check(assembly: &Assembly) -> Result<(), FileError> {
    let mut seen = BTreeSet::new();
    let ids = assembly.boards.iter().map(|board| &board.id).chain(assembly.things.iter().map(|thing| &thing.id)).chain(assembly.links.iter().map(|link| &link.id));
    for id in ids {
        if !seen.insert(id) {
            return Err(FileError::Twice(id.clone()));
        }
    }
    Ok(())
}

pub fn read(path: &Path) -> Result<Assembly, FileError> {
    let value: serde_json::Value = serde_json::from_slice(&fs::read(path)?).map_err(FileError::Shape)?;
    let version = value["version"].as_u64().and_then(|version| u32::try_from(version).ok()).unwrap_or(VERSION);
    if version > VERSION {
        return Err(FileError::Newer(version));
    }
    let assembly = serde_json::from_value(value).map_err(FileError::Shape)?;
    check(&assembly)?;
    Ok(assembly)
}

pub fn write(path: &Path, assembly: &Assembly) -> Result<(), FileError> {
    check(assembly)?;
    let mut text = serde_json::to_string_pretty(&Assembly { version: VERSION, ..assembly.clone() }).map_err(FileError::Shape)?;
    text.push('\n');
    atomic_file::write_text(path, &text).map_err(FileError::Io)
}
