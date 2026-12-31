// Port of KiCad 10.0.8 common/libraries/library_manager.cpp and common/libraries/library_table.cpp (rows, nested tables, scopes).

pub mod footprint;
mod index;
pub mod manager;
pub mod migrate;
pub mod part_query;
pub mod pattern;
pub mod search;
pub mod symbol;
pub mod tables;
#[cfg(test)]
mod tests;

use std::fmt;
use std::path::PathBuf;

pub use footprint::{FootprintInfo, FootprintLibrary};
pub use manager::LibraryManager;
pub use symbol::{SymbolInfo, SymbolLibrary};
pub use tables::{LibraryRow, TABLE_ROW_TYPE};

pub use crate::project::LibraryScope;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LibraryKind {
    Symbol,
    Footprint,
}

impl LibraryKind {
    pub const NAMES: &'static [&'static str] = &["symbol", "footprint"];

    pub fn parse(name: &str) -> Option<LibraryKind> {
        match name {
            "symbol" => Some(LibraryKind::Symbol),
            "footprint" => Some(LibraryKind::Footprint),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            LibraryKind::Symbol => "symbol",
            LibraryKind::Footprint => "footprint",
        }
    }

    pub(crate) fn table_file(self) -> &'static str {
        match self {
            LibraryKind::Symbol => "sym-lib-table",
            LibraryKind::Footprint => "fp-lib-table",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum LibraryError {
    NoSuchLibrary { kind: LibraryKind, nickname: String },
    Disabled(String),
    NoSuchItem { library: String, name: String },
    BadLibId(String),
    UnsupportedType { nickname: String, library_type: String },
    Missing(PathBuf),
    Read { path: PathBuf, message: String },
}

impl LibraryError {
    fn awaits_permission(&self) -> bool {
        matches!(self, LibraryError::Read { message, .. } if message.contains(crate::database::permission::REFUSAL))
    }
}

impl fmt::Display for LibraryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LibraryError::NoSuchLibrary { kind, nickname } => {
                write!(f, "no {} library is named {nickname:?}; library.list shows the libraries", kind.name())
            }
            LibraryError::Disabled(nickname) => write!(f, "library {nickname:?} is disabled in its table"),
            LibraryError::NoSuchItem { library, name } => write!(f, "library {library:?} has no item {name:?}"),
            LibraryError::BadLibId(id) => write!(f, "{id:?} is not a library id; write Nickname:Name"),
            LibraryError::UnsupportedType { nickname, library_type } => {
                write!(f, "library {nickname:?} has type {library_type:?}, which is not read")
            }
            LibraryError::Missing(path) => write!(f, "{} does not exist", path.display()),
            LibraryError::Read { path, message } => write!(f, "{}: {message}", path.display()),
        }
    }
}

impl std::error::Error for LibraryError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStamp {
    pub modified: Option<std::time::SystemTime>,
    pub len: u64,
    pub files: usize,
}

impl FileStamp {
    pub fn of(path: &std::path::Path) -> Option<FileStamp> {
        let metadata = std::fs::metadata(path).ok()?;
        Some(FileStamp { modified: metadata.modified().ok(), len: metadata.len(), files: 1 })
    }
}

pub fn split_lib_id(id: &str) -> Result<(&str, &str), LibraryError> {
    match id.split_once(':') {
        Some((nickname, name)) if !nickname.is_empty() && !name.is_empty() => Ok((nickname, name)),
        _ => Err(LibraryError::BadLibId(id.to_string())),
    }
}
