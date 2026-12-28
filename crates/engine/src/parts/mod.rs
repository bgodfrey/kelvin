pub mod archive;
pub mod check;
pub mod create;
pub mod datasheet;
pub mod easyeda;
pub mod fetch;
mod footprint;
pub mod import;
pub mod jlc;
mod klc;
pub mod lceda;
pub mod lceda_shop;
pub mod library;
pub mod plan;
mod model;
mod named;
pub mod online;
pub mod partreel;
mod pin_types;
mod step_marks;
mod stock;
mod symbol;
mod text;
#[cfg(test)]
mod tests;

use std::fmt;
use std::path::PathBuf;

pub use create::{CreateReport, PlannedPart, create_part, parse_spec, plan_part, spec_help};
pub use fetch::Fetcher;
pub use import::{ImportOptions, ImportReport, PlannedImport, Prepared, Supply, commit_import, import_part, plan_import, prepare_import};
pub use jlc::{PartData, SearchResult, search};
pub use library::{FileWrite, PartLibrary, write_all};
pub use text::{LibraryText, footprint_text, symbols_text};
pub use named::{NamedReport, NamedSpec, OwnParts, PlannedNamed, plan_named};

pub const LIBRARY_NICKNAME: &str = "kelvin-parts";

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PartNumber(String);

impl PartNumber {
    pub fn parse(text: &str) -> Result<PartNumber, PartError> {
        let text = text.trim();
        let candidate = if text.contains("lcsc.com/") {
            let path = text.split(['?', '#']).next().unwrap_or(text);
            let file = path.trim_end_matches('/').rsplit('/').next().unwrap_or(path);
            file.trim_end_matches(".html").rsplit('_').next().unwrap_or(file)
        } else {
            text
        };
        let digits = candidate.strip_prefix(['C', 'c']).unwrap_or("");
        if digits.is_empty() || digits.starts_with('0') || digits.len() > 12 || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(PartError::BadNumber(text.to_string()));
        }
        Ok(PartNumber(format!("C{digits}")))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PartNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum PartError {
    BadNumber(String),
    EmptyQuery,
    Offline { what: String },
    Network { what: String, message: String },
    NotFound(String),
    BadResponse { what: String, message: String },
    NoDrawing { number: String, missing: &'static str },
    NoProject(PathBuf),
    Library { path: PathBuf, message: String },
    Spec(String),
    Datasheet(String),
    Archive(String),
    Choose(Vec<String>),
    Taken(Vec<String>),
}

impl fmt::Display for PartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PartError::BadNumber(text) => write!(f, "{text:?} is not an LCSC part number; write C followed by digits, such as C25804"),
            PartError::EmptyQuery => write!(f, "the search is empty; give a part number or keywords, such as AMS1117-3.3"),
            PartError::Offline { what } => write!(f, "network access is off and {what} is not in the part cache; connect, then try again"),
            PartError::Network { what, message } => write!(f, "{what} could not be fetched: {message}; check the connection, then try again"),
            PartError::NotFound(number) => write!(f, "LCSC has no drawing for {number}; check the number, or search by name for another listing"),
            PartError::BadResponse { what, message } => write!(f, "{what} has an unexpected form: {message}"),
            PartError::NoDrawing { number, missing } => {
                write!(f, "{number} has no {missing} in the EasyEDA library; draw it with create-part from the datasheet")
            }
            PartError::NoProject(dir) if !dir.exists() => write!(f, "{} does not exist; name a folder that holds a KiCad project (.kicad_pro)", dir.display()),
            PartError::NoProject(dir) => write!(f, "{} holds no KiCad project (.kicad_pro); open or name a project folder", dir.display()),
            PartError::Library { path, message } => write!(f, "{}: {message}", path.display()),
            PartError::Spec(message) => write!(f, "part spec: {message}"),
            PartError::Datasheet(message) => write!(f, "datasheet: {message}"),
            PartError::Archive(message) => f.write_str(message),
            PartError::Choose(names) => write!(f, "the ZIP holds {} parts; name one of: {}", names.len(), names.join(", ")),
            PartError::Taken(names) => write!(f, "kelvin-parts already has another {}; replace it, or import under another name", names.join(" and ")),
        }
    }
}

impl std::error::Error for PartError {}

impl PartError {
    pub(crate) fn recover(self, call: &str) -> PartError {
        match self {
            PartError::BadResponse { what, message } => PartError::BadResponse { what, message: format!("{message}; run `{call}` to fetch it again") },
            other => other,
        }
    }
}

pub(crate) const NAME_BYTES: usize = 120;
const DEVICE_NAMES: [&str; 24] = [
    "CON", "PRN", "AUX", "NUL", "COM0", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT0", "LPT1", "LPT2",
    "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

fn cut(text: &str, bytes: usize) -> &str {
    let mut end = bytes.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn cleaned(name: &str) -> String {
    let replaced: String = name
        .trim()
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '+' | ',' | '(' | ')') { c } else { '_' })
        .collect();
    let trimmed = replaced.trim_matches('.');
    if trimmed.is_empty() {
        return "part".to_string();
    }
    let stem = trimmed.split('.').next().unwrap_or(trimmed);
    if DEVICE_NAMES.iter().any(|device| stem.eq_ignore_ascii_case(device)) { format!("_{trimmed}") } else { trimmed.to_string() }
}

pub(crate) fn file_safe_name(name: &str, keep: &str) -> String {
    let safe = cleaned(name);
    if safe.len() <= NAME_BYTES { safe } else { suffixed_name(&safe, keep) }
}

pub(crate) fn suffixed_name(name: &str, tail: &str) -> String {
    let safe = cleaned(name);
    let tail = cleaned(tail);
    let head = cut(&safe, NAME_BYTES.saturating_sub(tail.len() + 1)).trim_end_matches('.');
    format!("{head}_{tail}")
}
