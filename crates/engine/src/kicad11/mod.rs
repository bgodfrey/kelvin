mod bold;
pub mod length;
mod merge;
mod scaled;
pub(crate) mod stitch;
mod untouched;
#[cfg(test)]
mod tests;
mod unseen;
mod view;

use crate::sch::lib_symbol::{LibItem, LibSymbol, SymbolLib};
use crate::sch::line_ending::has_endings;
use crate::sch::screen::SchItem;
use crate::pcb::shape::EdaShape;
use crate::pcb::zone::{Zone, ZoneFillMode};
use crate::core::pcb_item::BoardItem;
use crate::pcb::export::{Reporter, Severity};
use crate::pcb::item::Drawing;
use crate::sexpr::{self, FormatMode, ParseError};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};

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
    scaled: Vec<String>,
    simulation_exclusions: std::collections::BTreeSet<crate::kiid::Kiid>,
    pub(crate) net_chains: BTreeMap<String, String>,
    pub(crate) stitches: Vec<stitch::Area>,
}

// Forced by KiCad: on Windows it writes CRLF, and Kelvin's text writer turns each newline of its own output into CRLF.
fn lf(source: &str) -> String {
    source.replace("\r\n", "\n")
}

const EXACT_IMAGE_PPI_VERSION: i32 = 20260623;

pub(crate) fn exact_image_ppi(source: &str) -> bool {
    header_version(source).is_some_and(|version| version >= EXACT_IMAGE_PPI_VERSION)
}

pub(crate) struct View {
    pub text: String,
    kind: Kind,
    renamed: String,
    bold: bool,
    unseen: Vec<Unseen>,
    scaled: Vec<String>,
    simulation_exclusions: std::collections::BTreeSet<crate::kiid::Kiid>,
    pub(crate) stitches: Vec<stitch::Area>,
}

impl View {
    pub(crate) fn of(source: &str, kind: Kind) -> Result<Option<View>, ViewError> {
        if crate::backplane::compatible() {
            return Ok(None);
        }
        let Some(version) = header_version(source) else { return Ok(None) };
        let (ten, eleven) = kind.versions();
        let extended = version <= ten && kind == Kind::Board && source.contains("net_chains") && view::tree(source)?.child("net_chains").is_some();
        if version <= ten && !extended || version > eleven {
            return Ok(None);
        }
        let renamed = view::rename(&lf(source), kind)?;
        let mut text = view::hide(&renamed, kind, version.min(ten))?;
        let bold = version >= bold::VERSION;
        if bold {
            text = bold::bake(&text, kind);
        }
        let unseen = unseen::collect(&view::tree(&renamed)?, kind);
        let original = view::tree(source)?;
        let scaled = view::scaled_footprints(&original);
        let mut simulation_exclusions = std::collections::BTreeSet::new();
        if kind == Kind::Board && source.contains("exclude_from_sim") {
            for fp in view::footprints(&original) {
                if let Some(attr) = fp.child("attr")
                    && attr.args().iter().any(|arg| arg.as_atom().is_some_and(|a| a.raw == "exclude_from_sim"))
                    && let Some(id) = fp.child("uuid").and_then(|id| id.atom(0)).and_then(|a| crate::kiid::Kiid::parse(&a.text()))
                {
                    simulation_exclusions.insert(id);
                }
            }
        }
        let stitches = if kind == Kind::Board && source.contains("via_stitch") { stitch::read(&view::tree(source)?) } else { Vec::new() };
        Ok(Some(View { text, kind, renamed, bold, unseen, scaled, simulation_exclusions, stitches }))
    }

    pub(crate) fn origin(self, source: &str, base: String) -> Origin {
        let net_chains = if self.kind == Kind::Board && self.renamed.contains("net_chains") {
            view::net_chains(&view::tree(&self.renamed).expect("validated KiCad board"))
        } else {
            BTreeMap::new()
        };
        Origin { kind: self.kind, original: lf(source), net_chains, renamed: self.renamed, base, bold: self.bold, unseen: self.unseen, scaled: self.scaled, simulation_exclusions: self.simulation_exclusions, stitches: self.stitches }
    }
}

impl Origin {
    pub fn unseen(&self) -> &[Unseen] {
        &self.unseen
    }

    pub(crate) fn excluded_from_sim(&self, id: crate::kiid::Kiid) -> bool {
        self.simulation_exclusions.contains(&id)
    }

    pub(crate) fn is_scaled(&self, footprint: &str) -> bool {
        self.scaled.iter().any(|uuid| uuid == footprint)
    }

    pub(crate) fn original(&self) -> &str {
        &self.original
    }

    pub(crate) fn save(&self, written: String, mode: FormatMode) -> String {
        if written == self.base {
            return self.original.clone();
        }
        let stored = |text: &str| if self.bold { bold::unbake(text, self.kind) } else { text.to_owned() };
        let merged = merge::merge(&self.renamed, &stored(&self.base), &stored(&written), self.kind, mode)
            .expect("the original and both written texts parsed when the file was opened or written");
        let merged = stitch::write(merged, &self.stitches);
        view::restore(&merged, &self.original, self.kind, mode).expect("the merged text is balanced")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ViewError {
    Syntax(ParseError),
    ScaledFootprint(&'static str),
}

impl std::fmt::Display for ViewError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ViewError::Syntax(error) => write!(f, "syntax error: {error}"),
            ViewError::ScaledFootprint(what) => write!(f, "this KiCad 11 file has a scaled footprint with {what}, which Kelvin cannot open yet. Unscale that footprint in KiCad 11 to open the file."),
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

const NO_ELLIPSES: &str = "This is a KiCad 10 file, which cannot hold ellipses. Add the item to a KiCad 11 file instead.";
const NO_TURNED_IMAGES: &str = "This is a KiCad 10 file, which cannot hold turned or see-through images. Add the item to a KiCad 11 file instead.";
const NO_LINE_ENDS: &str = "This is a KiCad 10 file, which cannot hold line end shapes. Add the item to a KiCad 11 file instead.";

pub(crate) fn refuse_in_kicad10_schematic(items: &[&SchItem], symbol: Option<&LibSymbol>, kicad11: impl FnOnce() -> bool) -> Option<&'static str> {
    let shapes = items.iter().filter_map(|item| match item {
        SchItem::Shape(shape) => Some(shape),
        SchItem::RuleArea(area) => Some(&area.polyline),
        _ => None,
    });
    let drawn = symbol.into_iter().flat_map(|symbol| &symbol.items).filter_map(|item| match item {
        LibItem::Shape(shape) => Some(shape),
        _ => None,
    });
    let shapes: Vec<_> = shapes.chain(drawn).collect();
    let message = if shapes.iter().any(|shape| shape.is_ellipse()) {
        NO_ELLIPSES
    } else if shapes.iter().any(|shape| has_endings(&shape.endings)) || items.iter().any(|item| matches!(item, SchItem::Line(line) if has_endings(&line.endings))) {
        NO_LINE_ENDS
    } else if items.iter().any(|item| matches!(item, SchItem::Bitmap(bitmap) if bitmap.rotation != 0.0 || bitmap.opacity < 1.0)) {
        NO_TURNED_IMAGES
    } else {
        return None;
    };
    (!crate::backplane::compatible() && !kicad11()).then_some(message)
}

pub(crate) fn mark_pad_maps<'a>(source: &str, symbols: impl Iterator<Item = &'a mut LibSymbol>) {
    if !source.contains("(pin_maps") {
        return;
    }
    let Ok(root) = sexpr::parse(source) else { return };
    let mapped: HashSet<String> = root
        .child("lib_symbols")
        .unwrap_or(&root)
        .children()
        .filter(|list| list.name() == "symbol" && list.child("pin_maps").is_some())
        .filter_map(|list| Some(list.atom(0)?.text().replace("{slash}", "/")))
        .collect();
    for symbol in symbols {
        symbol.has_pad_maps.0 = mapped.contains(&symbol.lib_id.format());
    }
}

pub(crate) fn refuse_lost_pad_maps(symbol: &LibSymbol, held: Option<&LibSymbol>) -> Option<&'static str> {
    (symbol.has_pad_maps.0 && !held.is_some_and(|held| held.has_pad_maps.0)).then_some(
        "This symbol has a KiCad 11 map of its pins to pads, which Kelvin cannot copy. Without it, pins would join the wrong pads. Add this symbol in KiCad 11 instead.",
    )
}

pub(crate) fn refuse_in_kicad10_library(library: &SymbolLib, symbol: &LibSymbol) -> Option<&'static str> {
    refuse_lost_pad_maps(symbol, library.symbol(&symbol.name)).or_else(|| refuse_in_kicad10_schematic(&[], Some(symbol), || library.kicad11.is_some()))
}

pub(crate) fn refuse_in_kicad10(item: &BoardItem, kicad11: impl FnOnce() -> bool) -> Option<&'static str> {
    let drawings: &[Drawing] = match item {
        BoardItem::Drawing(drawing) => std::slice::from_ref(drawing),
        BoardItem::Footprint(footprint) => &footprint.drawings,
        _ => &[],
    };
    let zones: &[Zone] = match item {
        BoardItem::Zone(zone) => std::slice::from_ref(zone),
        BoardItem::Footprint(footprint) => &footprint.zones,
        _ => &[],
    };
    let has = |wanted: fn(&EdaShape) -> bool| drawings.iter().any(|drawing| matches!(drawing, Drawing::Shape(shape) if wanted(&shape.base)));
    let extruded = matches!(item, BoardItem::Footprint(footprint) if footprint.extruded.is_some());
    let message = if extruded {
        "This is a KiCad 10 file, which cannot hold extruded 3D bodies. Add the item to a KiCad 11 file instead."
    } else if has(EdaShape::is_ellipse) {
        NO_ELLIPSES
    } else if has(EdaShape::has_line_endings) {
        NO_LINE_ENDS
    } else if zones.iter().any(|zone| zone.fill_mode == ZoneFillMode::CopperThieving) {
        "This is a KiCad 10 file, which cannot hold copper thieving zones. Add the item to a KiCad 11 file instead."
    } else if drawings.iter().any(|drawing| matches!(drawing, Drawing::Table(table) if table.cells.iter().any(|cell| cell.textbox.knockout))) {
        "This is a KiCad 10 file, which cannot hold knockout table cells. Add the item to a KiCad 11 file instead."
    } else if drawings.iter().any(|drawing| matches!(drawing, Drawing::ReferenceImage(image) if image.rotation != 0.0 || image.opacity < 1.0)) {
        NO_TURNED_IMAGES
    } else {
        return None;
    };
    (!crate::backplane::compatible() && !kicad11()).then_some(message)
}

pub const RULES_NOTE: &str = "Kelvin checked this KiCad 11 file with the rules that KiCad 11 changed. KiCad 11 can still report different items.";

pub fn rules_note(origin: &Option<std::sync::Arc<Origin>>) -> Option<&'static str> {
    origin.is_some().then_some(RULES_NOTE)
}

pub fn refused(unread: &[Unseen], output: Output, reporter: &mut Reporter) -> bool {
    let Some(message) = refusal(unread, output) else { return false };
    reporter.report(format!("{message}\n"), Severity::Error);
    true
}
