mod bold;
mod merge;
#[cfg(test)]
mod tests;
mod unseen;
mod view;

use crate::pcb::export::{Reporter, Severity};
use crate::sexpr::{FormatMode, ParseError};
use std::borrow::Cow;

pub const SEXPR_BOARD_FILE_VERSION_11: i32 = 20261217;
pub const SEXPR_SCHEMATIC_FILE_VERSION_11: i32 = 20261130;
pub const SEXPR_SYMBOL_LIB_FILE_VERSION_11: i32 = 20261130;

pub use unseen::{Gap, Output, Unseen, incomplete_check, incomplete_copper, blocks_fill, blocks_route, notice, refusal, unplaceable};
pub(crate) use bold::base_width;
pub(crate) use view::Kind;

#[derive(Debug, Clone, PartialEq)]
pub struct Origin {
    kind: Kind,
    original: String,
    renamed: String,
    base: String,
    bold: bool,
    unseen: Vec<Unseen>,
}

// Forced by KiCad: on Windows it writes CRLF, and Kelvin's text writer turns each newline of its own output into CRLF.
fn lf(source: &str) -> String {
    source.replace("\r\n", "\n")
}

pub(crate) struct View {
    pub text: String,
    kind: Kind,
    renamed: String,
    bold: bool,
    unseen: Vec<Unseen>,
}

impl View {
    pub(crate) fn of(source: &str, kind: Kind) -> Result<Option<View>, ViewError> {
        if crate::backplane::compatible() {
            return Ok(None);
        }
        let Some(version) = header_version(source) else { return Ok(None) };
        let (ten, eleven) = kind.versions();
        if version <= ten || version > eleven {
            return Ok(None);
        }
        let renamed = view::rename(&lf(source), kind)?;
        let mut text = view::hide(&renamed, kind, ten)?;
        let bold = version >= bold::VERSION;
        if bold {
            text = bold::bake(&text, kind);
        }
        let unseen = unseen::collect(&view::tree(&renamed)?, kind, version);
        Ok(Some(View { text, kind, renamed, bold, unseen }))
    }

    pub(crate) fn origin(self, source: &str, base: String) -> Origin {
        Origin { kind: self.kind, original: lf(source), renamed: self.renamed, base, bold: self.bold, unseen: self.unseen }
    }
}

impl Origin {
    pub fn unseen(&self) -> &[Unseen] {
        &self.unseen
    }

    pub(crate) fn net_chains(&self) -> Vec<Vec<String>> {
        view::tree(&self.renamed).map(|root| view::net_chains(&root)).unwrap_or_default()
    }

    pub(crate) fn save(&self, written: String, mode: FormatMode) -> String {
        if written == self.base {
            return self.original.clone();
        }
        let stored = |text: &str| if self.bold { bold::unbake(text, self.kind) } else { text.to_owned() };
        let merged = merge::merge(&self.renamed, &stored(&self.base), &stored(&written), self.kind, mode)
            .expect("the original and both written texts parsed when the file was opened or written");
        view::restore(&merged, &self.original, self.kind, mode).expect("the merged text is balanced")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ViewError {
    Syntax(ParseError),
    ScaledFootprint,
}

impl std::fmt::Display for ViewError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ViewError::Syntax(error) => write!(f, "syntax error: {error}"),
            ViewError::ScaledFootprint => write!(f, "this KiCad 11 file has a scaled footprint, which Kelvin cannot open yet"),
        }
    }
}

impl From<ParseError> for ViewError {
    fn from(error: ParseError) -> Self {
        ViewError::Syntax(error)
    }
}

pub fn header_version(source: &str) -> Option<i32> {
    let mut rest = source.trim_start_matches('\u{feff}');
    loop {
        rest = rest.trim_start();
        if !rest.starts_with('#') {
            break;
        }
        rest = rest.split_once('\n')?.1;
    }
    let after = rest.strip_prefix('(')?.trim_start();
    let mut after = after.split_once(|c: char| c.is_whitespace())?.1.trim_start();
    if let Some(name) = after.strip_prefix('"') {
        after = name.split_once('"')?.1.trim_start();
    }
    let digits = after.strip_prefix("(version")?.trim_start();
    digits.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
}

pub fn unseen(origin: &Option<std::sync::Arc<Origin>>) -> &[Unseen] {
    origin.as_deref().map_or(&[], Origin::unseen)
}

pub fn unread(origin: &Option<std::sync::Arc<Origin>>, written: impl FnOnce() -> String) -> Cow<'_, [Unseen]> {
    let Some(origin) = origin.as_deref().filter(|origin| !origin.unseen.is_empty()) else { return Cow::Borrowed(&[]) };
    match View::of(&written(), origin.kind) {
        Ok(Some(view)) => Cow::Owned(view.unseen),
        _ => Cow::Borrowed(&origin.unseen),
    }
}

pub const RULES_NOTE: &str = "Kelvin checked this KiCad 11 file with KiCad 10's rules, so KiCad 11 may report different items.";

pub fn rules_note(origin: &Option<std::sync::Arc<Origin>>) -> Option<&'static str> {
    origin.is_some().then_some(RULES_NOTE)
}

pub fn refused(unread: &[Unseen], output: Output, reporter: &mut Reporter) -> bool {
    let Some(message) = refusal(unread, output) else { return false };
    reporter.report(format!("{message}\n"), Severity::Error);
    true
}
