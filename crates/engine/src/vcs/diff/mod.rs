mod board;
mod brief;
mod entries;
mod footprint;
mod identity;
mod nets;
mod pad;
mod report;
mod schematic;
mod schematic_nets;
mod source;
#[cfg(test)]
mod tests;

use std::fmt;
use std::path::PathBuf;

use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::kiid::Kiid;

pub use board::{diff_boards, layer_name};
pub use brief::{brief_boards, brief_cross, brief_schematics};
pub use report::{json_report, markdown_report, text_report, NO_CHANGES};
pub use schematic::diff_schematics;
pub use source::{absent_sides, named_design, resolve_pair, DocKind, Pair, Revision, Side, Version};

const RENAMED_FROM: &str = "renamed from";

pub const BOARD_IU_PER_MM: f64 = 1_000_000.0;
pub const SCHEMATIC_IU_PER_MM: f64 = 10_000.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Status {
    Added,
    Removed,
    Moved,
    Changed,
}

impl Status {
    pub const ALL: [Status; 4] = [Status::Added, Status::Removed, Status::Moved, Status::Changed];

    pub fn word(self) -> &'static str {
        match self {
            Status::Added => "added",
            Status::Removed => "removed",
            Status::Moved => "moved",
            Status::Changed => "changed",
        }
    }

    pub fn mark(self) -> &'static str {
        match self {
            Status::Added => "+",
            Status::Removed => "\u{2212}",
            Status::Moved => "\u{2192}",
            Status::Changed => "~",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Category {
    Rename,
    Part,
    Net,
    Routing,
    Zone,
    Drawing,
    Setup,
}

impl Category {
    pub const ALL: [Category; 7] = [Category::Rename, Category::Part, Category::Net, Category::Routing, Category::Zone, Category::Drawing, Category::Setup];

    pub fn title(self) -> &'static str {
        match self {
            Category::Rename => "Renamed nets",
            Category::Part => "Parts",
            Category::Net => "Nets",
            Category::Routing => "Routing",
            Category::Zone => "Zones",
            Category::Drawing => "Drawings",
            Category::Setup => "Setup",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    Footprint,
    Segment,
    Arc,
    Via,
    Zone,
    Teardrop,
    Graphic,
    Text,
    Dimension,
    Image,
    Point,
    Group,
    Symbol,
    Wire,
    Bus,
    BusEntry,
    Junction,
    NoConnect,
    Label,
    Sheet,
    Net,
    Setup,
}

impl ItemKind {
    pub fn noun(self) -> &'static str {
        match self {
            ItemKind::Footprint => "footprint",
            ItemKind::Segment => "track segment",
            ItemKind::Arc => "track arc",
            ItemKind::Via => "via",
            ItemKind::Zone => "zone",
            ItemKind::Teardrop => "teardrop",
            ItemKind::Graphic => "graphic",
            ItemKind::Text => "text",
            ItemKind::Dimension => "dimension",
            ItemKind::Image => "image",
            ItemKind::Point => "point",
            ItemKind::Group => "group",
            ItemKind::Symbol => "symbol",
            ItemKind::Wire => "wire",
            ItemKind::Bus => "bus",
            ItemKind::BusEntry => "bus entry",
            ItemKind::Junction => "junction",
            ItemKind::NoConnect => "no-connect flag",
            ItemKind::Label => "label",
            ItemKind::Sheet => "sheet",
            ItemKind::Net => "net",
            ItemKind::Setup => "setting",
        }
    }

    pub fn category(self) -> Category {
        match self {
            ItemKind::Footprint | ItemKind::Symbol | ItemKind::Sheet => Category::Part,
            ItemKind::Net => Category::Net,
            ItemKind::Segment | ItemKind::Arc | ItemKind::Via | ItemKind::Wire | ItemKind::Bus | ItemKind::BusEntry | ItemKind::Junction | ItemKind::NoConnect | ItemKind::Label => Category::Routing,
            ItemKind::Zone | ItemKind::Teardrop => Category::Zone,
            ItemKind::Graphic | ItemKind::Text | ItemKind::Dimension | ItemKind::Image | ItemKind::Point | ItemKind::Group => Category::Drawing,
            ItemKind::Setup => Category::Setup,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    pub from: V2,
    pub to: V2,
    pub turn: f64,
    pub flipped: bool,
}

impl Motion {
    pub fn by(&self) -> V2 {
        self.to - self.from
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Property {
    pub name: String,
    pub before: String,
    pub after: String,
}

impl Property {
    pub fn new(name: impl Into<String>, before: impl Into<String>, after: impl Into<String>) -> Property {
        Property { name: name.into(), before: before.into(), after: after.into() }
    }

    pub fn sentence(&self) -> String {
        match (self.before.is_empty(), self.after.is_empty()) {
            (true, true) => self.name.clone(),
            (true, false) => format!("{} {}", self.name, self.after),
            (false, true) => format!("{} {} \u{2192} none", self.name, self.before),
            (false, false) => format!("{} {} \u{2192} {}", self.name, self.before, self.after),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Change {
    pub status: Status,
    pub kind: ItemKind,
    pub name: String,
    pub description: String,
    pub net: String,
    pub layer: String,
    pub sheet: usize,
    pub motion: Option<Motion>,
    pub properties: Vec<Property>,
    pub before: Vec<Kiid>,
    pub after: Vec<Kiid>,
    pub before_area: Option<Box2I>,
    pub after_area: Option<Box2I>,
}

impl Change {
    pub fn new(status: Status, kind: ItemKind, name: impl Into<String>) -> Change {
        Change {
            status,
            kind,
            name: name.into(),
            description: String::new(),
            net: String::new(),
            layer: String::new(),
            sheet: 0,
            motion: None,
            properties: Vec::new(),
            before: Vec::new(),
            after: Vec::new(),
            before_area: None,
            after_area: None,
        }
    }

    pub fn area(&self) -> Option<Box2I> {
        joined(self.before_area, self.after_area)
    }

    pub fn renamed_from(&self) -> Option<&str> {
        self.properties.iter().find(|property| self.kind == ItemKind::Net && property.name == RENAMED_FROM).map(|property| property.after.as_str())
    }
}

pub fn joined(a: Option<Box2I>, b: Option<Box2I>) -> Option<Box2I> {
    match (a, b) {
        (Some(mut a), Some(b)) => {
            a.merge(&b);
            Some(a)
        }
        (a, b) => a.or(b),
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub status: Status,
    pub category: Category,
    pub name: String,
    pub headline: String,
    pub details: Vec<String>,
    pub changes: Vec<usize>,
    pub sheet: usize,
    pub area: Option<Box2I>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SheetPair {
    pub file: PathBuf,
    pub title: String,
    pub before: Option<usize>,
    pub after: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct Diff {
    pub iu_per_mm: f64,
    pub changes: Vec<Change>,
    pub entries: Vec<Entry>,
    pub sheets: Vec<SheetPair>,
}

impl Diff {
    pub(crate) fn of(iu_per_mm: f64, changes: Vec<Change>, sheets: Vec<SheetPair>) -> Diff {
        let entries = entries::group(&changes, iu_per_mm);
        Diff { iu_per_mm, changes, entries, sheets }
    }

    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }

    pub fn count(&self, status: Status) -> usize {
        self.entries.iter().filter(|entry| entry.status == status).count()
    }

    pub fn headline(&self) -> String {
        report::headline(self)
    }
}

pub fn millimetres(iu: f64, iu_per_mm: f64) -> String {
    let mm = iu / iu_per_mm;
    let digits = if mm.abs() >= 10.0 { 2 } else { 3 };
    let text = format!("{mm:.digits$}");
    let text = if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.') } else { &text };
    let text = if text == "-0" { "0" } else { text };
    format!("{text} mm")
}

pub fn degrees(angle: f64) -> String {
    let text = format!("{angle:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    format!("{}\u{b0}", if text == "-0" { "0" } else { text })
}

#[derive(Debug)]
pub enum DiffError {
    Argument(String),
    Git(crate::vcs::VcsError),
    Missing { path: String, revision: String },
    Io { path: PathBuf, error: std::io::Error },
    Parse { path: String, message: String },
}

impl fmt::Display for DiffError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DiffError::Argument(message) => f.write_str(message),
            DiffError::Git(error) => write!(f, "{error}"),
            DiffError::Missing { path, revision } => write!(f, "{path} does not exist in {revision}; `git log --oneline -- {path}` lists the commits that have it"),
            DiffError::Io { path, error } => write!(f, "{}: {error}", path.display()),
            DiffError::Parse { path, message } => write!(f, "{path} did not parse: {message}"),
        }
    }
}

impl std::error::Error for DiffError {}

impl From<crate::vcs::VcsError> for DiffError {
    fn from(error: crate::vcs::VcsError) -> DiffError {
        DiffError::Git(error)
    }
}
