use serde::Serialize;

use crate::geom::box2::Box2I;
use crate::library::search::{FootprintFilter, SearchHit, search as library_search};
use crate::library::tables::LibraryScopeName;
use crate::library::{SymbolLibrary, LibraryError, LibraryKind, LibraryManager, split_lib_id};
use crate::pcb::footprint_courtyard::courtyard;
use crate::pcb::item::Drawing;
use crate::pcb::item_bbox::pad_bbox;
use crate::pcb::layer::{B_CRTYD, CMTS_USER, DWGS_USER, F_CRTYD};
use crate::sch::bounding_box::lib_body_bbox;
use crate::sch::lib_symbol::{LibItem, Pin, PinOrientation};
use crate::sch::pin_type_token;

use super::error::{AxError, Fault};
use super::find::{Glob, hull};
use super::{mm, sch_mm, toon};

pub const SYMBOL_CARD_BYTES: usize = 3700;
pub const FOOTPRINT_CARD_BYTES: usize = 2000;
pub const FIND_CARDS_BYTES: usize = 1500;
const MAX_PIN_ROWS: usize = 60;
const MAX_PAD_ROWS: usize = 40;
const MAX_NOTES: usize = 3;
const MAX_MODELS: usize = 3;
const MAX_UNREAD: usize = 3;
const MAX_ALTERNATIVES: usize = 3;
const MAX_FOOTPRINT_VARIANTS: usize = 2;
const MAX_CHOICES: usize = 5;
const MAX_FILTERS: usize = 4;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PinRow {
    pub n: String,
    pub name: String,
    pub kind: &'static str,
    pub unit: i32,
    pub side: &'static str,
    pub x_mm: f64,
    pub y_mm: f64,
    pub length_mm: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SymbolCard {
    pub id: String,
    #[serde(skip_serializing_if = "is_false")]
    pub project: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub keywords: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub datasheet: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub footprint: String,
    #[serde(skip_serializing_if = "is_false")]
    pub footprint_missing: bool,
    pub units: i32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unit_names: Vec<String>,
    pub pins: Vec<PinRow>,
    #[serde(skip_serializing_if = "is_zero")]
    pub pins_more: usize,
    pub w_mm: f64,
    pub h_mm: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LibPadRow {
    pub n: String,
    pub kind: &'static str,
    pub shape: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drill: Option<f64>,
    #[serde(skip_serializing_if = "is_one")]
    pub count: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModelRow {
    pub name: String,
    pub present: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Keepout {
    pub layers: Vec<String>,
    pub box_mm: [f64; 4],
    pub forbids: Vec<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GuideLine {
    pub layer: String,
    pub start_mm: [f64; 2],
    pub end_mm: [f64; 2],
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FootprintCard {
    pub id: String,
    #[serde(skip_serializing_if = "is_false")]
    pub project: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub pads: Vec<LibPadRow>,
    #[serde(skip_serializing_if = "is_zero")]
    pub pads_more: usize,
    pub size_mm: [f64; 2],
    pub courtyard_mm: [f64; 2],
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<ModelRow>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub keepouts: Vec<Keepout>,
    #[serde(skip_serializing_if = "is_zero")]
    pub keepouts_more: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub guide_lines: Vec<GuideLine>,
    #[serde(skip_serializing_if = "is_zero")]
    pub guide_lines_more: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Hit {
    pub id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pins: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pads: Option<usize>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub footprint: String,
    #[serde(skip_serializing_if = "is_false")]
    pub footprint_missing: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub project: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LibHits {
    pub total: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_from: Option<usize>,
    pub hits: Vec<Hit>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unread: Vec<String>,
    #[serde(skip_serializing_if = "is_zero")]
    pub unread_more: usize,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub filters: Vec<String>,
    #[serde(skip_serializing_if = "is_zero")]
    pub filter_pins: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Pick {
    pub symbol: String,
    pub footprint: String,
    pub value: String,
    pub model: bool,
    pub note: String,
    #[serde(skip_serializing_if = "is_false")]
    pub assumed: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub alternatives: Vec<Alternative>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Alternative {
    pub symbol: String,
    pub footprint: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LibRow {
    pub name: String,
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unread: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LibList {
    pub libraries: Vec<LibRow>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_from: Option<usize>,
    #[serde(skip_serializing_if = "is_zero")]
    pub more: usize,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
}

fn is_zero(value: &usize) -> bool {
    *value == 0
}

fn is_one(value: &usize) -> bool {
    *value == 1
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn from_project(manager: &LibraryManager, kind: LibraryKind, nickname: &str) -> bool {
    manager.row(kind, nickname).is_ok_and(|row| row.scope == LibraryScopeName::Project)
}

fn unconfigured(manager: &LibraryManager, kind: LibraryKind) -> String {
    if manager.chooser_rows(kind).next().is_some() {
        return String::new();
    }
    let file = kind.table_file();
    let stock = if cfg!(target_os = "macos") { "KiCad.app/Contents/SharedSupport" } else { "share/kicad" };
    let remedy = match manager.global_table_file(kind).filter(|table| table.is_file()) {
        Some(table) => format!("add or repair a row in {} or in the project's {file}", table.display()),
        None => format!("install KiCad 10, set KICAD_STOCK_DATA_HOME to its {stock} folder, or add a library to the project's {file}"),
    };
    format!("no {} library table lists a library, so nothing was searched; {remedy}", kind.name())
}

fn not_found(manager: &LibraryManager, lib_id: &str, kind: LibraryKind, error: LibraryError) -> AxError {
    let name = lib_id.rsplit(':').next().unwrap_or(lib_id);
    let hint = match unconfigured(manager, kind) {
        note if note.is_empty() => format!("kelvin.lib.find({name:?}, {{kind: {:?}}}) searches the libraries; kelvin.lib.libraries() lists them", kind.name()),
        note => note,
    };
    let own = match &error {
        LibraryError::NoSuchItem { library, .. } => closest_in_library(manager, kind, library, name),
        _ => Vec::new(),
    };
    let choices = if own.is_empty() { closest_ranked(manager, kind, name) } else { own };
    AxError::new(Fault::NotFound, Some(lib_id), error.to_string(), hint).choices(choices)
}

pub(crate) fn pin_side(pin: &Pin) -> &'static str {
    match pin.orientation {
        PinOrientation::Right => "left",
        PinOrientation::Left => "right",
        PinOrientation::Up => "bottom",
        PinOrientation::Down => "top",
    }
}

fn pin_matches(pattern: &str, pin: &Pin) -> bool {
    pattern.split('|').any(|one| {
        let glob = Glob(one.trim());
        let name = if pin.name == "~" { "" } else { pin.name.as_str() };
        glob.matches(name) || glob.matches(&pin.number)
    })
}

fn shown(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(limit).collect();
    if let Some(at) = cut.rfind(' ') {
        cut.truncate(at);
    }
    cut.push('…');
    cut
}

fn bytes_of<T: Serialize>(value: &T) -> usize {
    toon::to_string(value).len()
}

pub fn symbol_card(manager: &LibraryManager, lib_id: &str, pin_pattern: Option<&str>) -> Result<SymbolCard, AxError> {
    symbol_card_from(manager, |nickname| manager.symbol_library(nickname), lib_id, pin_pattern)
}

pub fn symbol_card_from(manager: &LibraryManager, load: impl Fn(&str) -> Result<std::sync::Arc<SymbolLibrary>, LibraryError>, lib_id: &str, pin_pattern: Option<&str>) -> Result<SymbolCard, AxError> {
    let missing = |error: LibraryError| not_found(manager, lib_id, LibraryKind::Symbol, error);
    let (nickname, name) = split_lib_id(lib_id).map_err(missing)?;
    let library = load(nickname).map_err(missing)?;
    let detail = library.detail(name).map_err(missing)?;
    let flat = library.flattened(name).map_err(missing)?;
    let mut pins: Vec<PinRow> = flat
        .items
        .iter()
        .filter_map(|item| match item {
            LibItem::Pin(pin) => Some(pin),
            _ => None,
        })
        .filter(|pin| pin_pattern.is_none_or(|pattern| pin_matches(pattern, pin)))
        .map(|pin| PinRow {
            n: pin.number.clone(),
            name: if pin.name == "~" { String::new() } else { pin.name.clone() },
            kind: pin_type_token(pin.kind),
            unit: pin.unit,
            side: pin_side(pin),
            x_mm: sch_mm(i64::from(pin.position.x)),
            y_mm: sch_mm(i64::from(-pin.position.y)),
            length_mm: sch_mm(i64::from(pin.length)),
        })
        .collect();
    pins.sort_by(|a, b| crate::sch::lib_symbol::str_num_cmp(&a.n, &b.n));
    let total = pins.len();
    pins.truncate(MAX_PIN_ROWS);
    let bbox = lib_body_bbox(&flat, 0, 1, true, 100);
    let mut card = SymbolCard {
        id: lib_id.to_owned(),
        project: from_project(manager, LibraryKind::Symbol, nickname),
        footprint_missing: !detail.default_footprint.is_empty() && !footprint_exists(manager, &detail.default_footprint),
        description: shown(&detail.info.description, 160),
        keywords: detail.info.keywords.clone(),
        datasheet: detail.datasheet.clone(),
        footprint: detail.default_footprint.clone(),
        units: detail.info.units,
        unit_names: detail.unit_names.iter().map(|unit| unit.name.clone()).filter(|name| !name.is_empty()).collect(),
        pins,
        pins_more: total.saturating_sub(MAX_PIN_ROWS),
        w_mm: sch_mm(bbox.width()),
        h_mm: sch_mm(bbox.height()),
    };
    while bytes_of(&card) > SYMBOL_CARD_BYTES && card.pins.pop().is_some() {
        card.pins_more += 1;
    }
    Ok(card)
}

pub fn footprint_card(manager: &LibraryManager, lib_id: &str) -> Result<FootprintCard, AxError> {
    let missing = |error: LibraryError| not_found(manager, lib_id, LibraryKind::Footprint, error);
    let (nickname, name) = split_lib_id(lib_id).map_err(missing)?;
    let library = manager.footprint_library(nickname).map_err(missing)?;
    let detail = library.detail(name).map_err(missing)?;
    let footprint = library.footprint(name).map_err(missing)?;
    let mut grouped: Vec<LibPadRow> = Vec::new();
    for pad in &detail.pads {
        let kind = match pad.pad_type {
            "thru_hole" => "thru",
            "np_thru_hole" => "npth",
            "connect" => "connect",
            _ => "smd",
        };
        let drill = (pad.drill_width > 0).then(|| mm(pad.drill_width));
        let row = LibPadRow {
            n: pad.number.clone(),
            kind,
            shape: pad.shape.to_owned(),
            x: mm(pad.x),
            y: mm(pad.y),
            w: mm(pad.width),
            h: mm(pad.height),
            drill,
            count: 1,
        };
        match grouped.iter_mut().find(|held| held.n == row.n && held.kind == row.kind && held.shape == row.shape && held.w == row.w && held.h == row.h && held.drill == row.drill) {
            Some(held) => held.count += 1,
            None => grouped.push(row),
        }
    }
    let total = grouped.len();
    grouped.truncate(MAX_PAD_ROWS);
    let court = courtyard(&footprint, if footprint.layer == crate::pcb::layer::B_CU { B_CRTYD } else { F_CRTYD });
    let court_box = (court.outline_count() > 0).then(|| court.bbox(0));
    let bounds = hull(footprint.pads.iter().map(|pad| pad_bbox(pad, 0)).chain(court_box));
    let size = |item: Option<Box2I>| item.map_or([0.0, 0.0], |item| [mm(item.width()), mm(item.height())]);
    let notes: Vec<String> = footprint
        .drawings
        .iter()
        .filter_map(|drawing| match drawing {
            Drawing::Text(text) if text.layer == DWGS_USER || text.layer == CMTS_USER => Some(text.base.text.clone()),
            Drawing::TextBox(textbox) if textbox.layer == DWGS_USER || textbox.layer == CMTS_USER => Some(textbox.text.text.clone()),
            _ => None,
        })
        .filter(|text| !text.trim().is_empty())
        .take(MAX_NOTES)
        .map(|text| shown(text.trim(), 120))
        .collect();
    let models: Vec<ModelRow> = footprint
        .models
        .iter()
        .take(MAX_MODELS)
        .map(|model| {
            let expanded = manager.environment.expand(&model.filename, false);
            let present = std::path::Path::new(&expanded).exists() || library.dir.join(&model.filename).exists();
            ModelRow { name: model.filename.clone(), present }
        })
        .collect();
    let mut keepouts = Vec::new();
    let mut keepouts_more = 0;
    for zone in footprint.zones.iter().filter(|zone| zone.is_rule_area && zone.has_keepout_parameters_set()) {
        if keepouts.len() == 8 || zone.outline.iter().all(|chain| chain.points.is_empty()) {
            keepouts_more += 1;
            continue;
        }
        let bounds = crate::pcb::board_bbox::zone_bbox(zone);
        let layers = if zone.layers == crate::pcb::layer::Lset::all_cu() {
            vec!["*.Cu".to_owned()]
        } else {
            zone.layers.seq().map(|layer| layer.name()).collect()
        };
        let forbids = [
            ("tracks", zone.do_not_allow_tracks),
            ("vias", zone.do_not_allow_vias),
            ("pads", zone.do_not_allow_pads),
            ("copperpour", zone.do_not_allow_zone_fills),
            ("footprints", zone.do_not_allow_footprints),
        ].into_iter().filter_map(|(kind, blocked)| blocked.then_some(kind)).collect();
        keepouts.push(Keepout { layers, box_mm: [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()].map(|n| mm(i64::from(n))), forbids });
    }
    let mut guide_lines = Vec::new();
    let mut guide_lines_more = 0;
    for drawing in &footprint.drawings {
        let Drawing::Shape(shape) = drawing else { continue };
        if !matches!(shape.layer, DWGS_USER | CMTS_USER) || shape.base.shape != crate::pcb::shape::ShapeType::Segment {
            continue;
        }
        if guide_lines.len() == 4 {
            guide_lines_more += 1;
            continue;
        }
        let point = |p: crate::geom::V2| [mm(i64::from(p.x)), mm(i64::from(p.y))];
        guide_lines.push(GuideLine { layer: shape.layer.name(), start_mm: point(shape.base.start), end_mm: point(shape.base.end) });
    }
    let mut card = FootprintCard {
        guide_lines,
        guide_lines_more,
        keepouts,
        keepouts_more,
        id: lib_id.to_owned(),
        project: from_project(manager, LibraryKind::Footprint, nickname),
        description: shown(&detail.info.description, 160),
        pads: grouped,
        pads_more: total.saturating_sub(MAX_PAD_ROWS),
        size_mm: size(bounds),
        courtyard_mm: size(court_box),
        notes,
        models,
    };
    while bytes_of(&card) > FOOTPRINT_CARD_BYTES && card.guide_lines.pop().is_some() {
        card.guide_lines_more += 1;
    }
    while bytes_of(&card) > FOOTPRINT_CARD_BYTES && card.keepouts.len() > 1 {
        card.keepouts.pop();
        card.keepouts_more += 1;
    }
    while bytes_of(&card) > FOOTPRINT_CARD_BYTES && card.pads.pop().is_some() {
        card.pads_more += 1;
    }
    Ok(card)
}

pub fn find_cards(manager: &LibraryManager, kind: &str, text: &str, from: usize, limit: usize, for_symbol: Option<&str>) -> Result<LibHits, AxError> {
    find_cards_in(manager, kind, text, from, limit, for_symbol, None)
}

pub fn find_cards_in(
    manager: &LibraryManager,
    kind: &str,
    text: &str,
    from: usize,
    limit: usize,
    for_symbol: Option<&str>,
    library: Option<&str>,
) -> Result<LibHits, AxError> {
    let kind = LibraryKind::parse(kind).ok_or_else(|| AxError::argument("kind", format!("{kind:?} is not a library kind"), "pass kind: \"symbol\" or kind: \"footprint\""))?;
    let filter = match for_symbol {
        Some(lib_id) if kind == LibraryKind::Footprint => Some(FootprintFilter::for_symbol(manager, lib_id).map_err(|error| not_found(manager, lib_id, LibraryKind::Symbol, error))?),
        Some(_) => return Err(AxError::argument("for", "only a footprint search takes for", "pass for only with kind: \"footprint\", such as for: \"Device:R\"")),
        None => None,
    };
    let result = crate::library::search::search_in(manager, kind, text, from, limit.max(1), filter.as_ref(), library);
    let hits: Vec<Hit> = result
        .hits
        .iter()
        .map(|hit: &SearchHit| {
            let (pins, pads, footprint) = match kind {
                LibraryKind::Symbol => {
                    let default = manager
                        .symbol_library(&hit.library)
                        .and_then(|library| library.detail(&hit.name))
                        .map_or_else(|_| String::new(), |detail| detail.default_footprint);
                    (Some(hit.pins), None, default)
                }
                LibraryKind::Footprint => (None, Some(hit.pins), String::new()),
            };
            let footprint_missing = !footprint.is_empty() && !footprint_exists(manager, &footprint);
            Hit { id: hit.lib_id.clone(), description: shown(&hit.description, 90), pins, pads, footprint, footprint_missing, project: from_project(manager, kind, &hit.library) }
        })
        .collect();
    let mut unread: Vec<String> = manager.problems().iter().map(|problem| format!("{}: {}", problem.table.display(), problem.message)).chain(result.problems).map(|problem| shown(&problem, 120)).collect();
    let unread_more = unread.len().saturating_sub(MAX_UNREAD);
    unread.truncate(MAX_UNREAD);
    let filters: Vec<String> = filter.as_ref().map(|held| held.patterns.iter().take(MAX_FILTERS).cloned().collect()).unwrap_or_default();
    let filter_pins = filter.as_ref().map_or(0, |held| held.pin_count);
    let mut found = LibHits { total: result.total, next_from: None, hits, unread, unread_more, note: unconfigured(manager, kind), filters, filter_pins };
    loop {
        let end = from.saturating_add(found.hits.len());
        found.next_from = (end < found.total).then_some(end);
        if bytes_of(&found) <= FIND_CARDS_BYTES || found.hits.len() <= 1 {
            return Ok(found);
        }
        found.hits.pop();
    }
}

pub fn libraries_list(manager: &LibraryManager, kind: Option<&str>, needle: Option<&str>) -> Result<LibList, AxError> {
    libraries_page(manager, kind, needle, 0, 40, true)
}

pub fn libraries_page(
    manager: &LibraryManager,
    kind: Option<&str>,
    needle: Option<&str>,
    from: usize,
    limit: usize,
    counts: bool,
) -> Result<LibList, AxError> {
    if limit == 0 {
        return Err(AxError::argument("limit", "the limit must be positive", "omit limit for 40 libraries per page"));
    }
    let kinds: &[LibraryKind] = match kind {
        Some("symbol") => &[LibraryKind::Symbol],
        Some("footprint") => &[LibraryKind::Footprint],
        None => &[LibraryKind::Symbol, LibraryKind::Footprint],
        Some(other) => return Err(AxError::argument("kind", format!("{other:?} is not a library kind"), "pass kind: \"symbol\" or kind: \"footprint\", or leave it out for both")),
    };
    let needle = needle.map(str::to_lowercase);
    let mut libraries = Vec::new();
    let mut total = 0;
    for &kind in kinds {
        for row in manager.chooser_rows(kind) {
            if needle.as_ref().is_some_and(|needle| !row.nickname.to_lowercase().contains(needle)) {
                continue;
            }
            total += 1;
            if total <= from || libraries.len() == limit.min(40) {
                continue;
            }
            let mut entry = LibRow { name: row.nickname.clone(), kind: kind.name(), count: None, unread: None };
            if counts {
                match manager.with_names(kind, &row.nickname, |names| names.count()) {
                    Ok(n) => entry.count = Some(n),
                    Err(error) => entry.unread = Some(error.to_string()),
                }
            }
            libraries.push(entry);
        }
    }
    let end = from + libraries.len();
    let note = kinds.iter().map(|&kind| unconfigured(manager, kind)).filter(|note| !note.is_empty()).collect::<Vec<_>>().join(". ");
    Ok(LibList { libraries, next_from: (end < total).then_some(end), more: total.saturating_sub(end), note })
}

const IMPERIAL_TO_METRIC: [(&str, &str); 7] = [
    ("0402", "1005"), ("0603", "1608"), ("0805", "2012"), ("1206", "3216"), ("1210", "3225"), ("1812", "4532"), ("2512", "6432"),
];

pub(super) fn metric_of(token: &str) -> Option<String> {
    pair_of(token).map(|(_, metric)| metric.to_owned())
}

fn pair_of(token: &str) -> Option<(&'static str, &'static str)> {
    IMPERIAL_TO_METRIC.iter().find(|(imperial, _)| *imperial == token).or_else(|| IMPERIAL_TO_METRIC.iter().find(|(_, metric)| *metric == token)).copied()
}

pub(super) fn smd_name(prefix: &str, token: &str) -> String {
    match pair_of(token) {
        Some((imperial, metric)) => format!("{prefix}_{imperial}_{metric}Metric"),
        None => format!("{prefix}_{token}Metric"),
    }
}

pub(super) fn exists(manager: &LibraryManager, kind: LibraryKind, lib_id: &str) -> bool {
    split_lib_id(lib_id).is_ok_and(|(nickname, name)| manager.with_names(kind, nickname, |mut names| Iterator::any(&mut names, |held| held == name)).unwrap_or(false))
}

pub(super) fn footprint_exists(manager: &LibraryManager, lib_id: &str) -> bool {
    exists(manager, LibraryKind::Footprint, lib_id)
}

fn closest(manager: &LibraryManager, kind: LibraryKind, text: &str) -> Vec<String> {
    library_search(manager, kind, text, MAX_CHOICES, None).hits.into_iter().map(|hit| hit.lib_id).collect()
}

fn fold(text: &str) -> Vec<char> {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn edit_distance(a: &[char], b: &[char]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (above + 1).min(row[j] + 1).min(diagonal + usize::from(x != y));
            diagonal = above;
        }
    }
    row[b.len()]
}

fn rank_near<'a, T>(items: impl Iterator<Item = (&'a str, T)>, wanted: &str) -> Vec<T> {
    let want = fold(wanted);
    if want.len() < 2 {
        return Vec::new();
    }
    let reach = (want.len() / 3).max(2);
    let mut near: Vec<(usize, usize, &str, T)> = items
        .filter_map(|(name, payload)| {
            let held = fold(name);
            let starts = held.starts_with(&want) || (held.len() >= 3 && want.starts_with(&held));
            if held.len().abs_diff(want.len()) > reach && !starts {
                return None;
            }
            let distance = edit_distance(&want, &held);
            let shared = want.iter().zip(&held).take_while(|(a, b)| a == b).count();
            (distance <= reach || starts).then_some((distance, shared, name, payload))
        })
        .collect();
    near.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)).then_with(|| crate::sch::lib_symbol::str_num_cmp_ignore_case(a.2, b.2)));
    near.into_iter().take(MAX_CHOICES).map(|(_, _, _, payload)| payload).collect()
}

fn closest_in_library(manager: &LibraryManager, kind: LibraryKind, nickname: &str, wanted: &str) -> Vec<String> {
    manager.with_names(kind, nickname, |names| rank_near(names.map(|name| (name, format!("{nickname}:{name}"))), wanted)).unwrap_or_default()
}

fn shortened(text: &str) -> Option<&str> {
    let at = text.rfind(['-', '_'])?;
    (text[..at].chars().count() >= 4).then(|| &text[..at])
}

fn closest_ranked(manager: &LibraryManager, kind: LibraryKind, wanted: &str) -> Vec<String> {
    let mut text = Some(wanted);
    for _ in 0..3 {
        let Some(searched) = text else { break };
        let hits = library_search(manager, kind, searched, MAX_CHOICES * 5, None).hits;
        if !hits.is_empty() {
            let near = rank_near(hits.iter().map(|hit| (hit.name.as_str(), hit.lib_id.as_str())), wanted);
            let ids: Vec<&str> = if near.is_empty() { hits.iter().take(MAX_CHOICES).map(|hit| hit.lib_id.as_str()).collect() } else { near };
            return ids.into_iter().map(str::to_owned).collect();
        }
        text = shortened(searched);
    }
    Vec::new()
}

pub(super) fn miss(manager: &LibraryManager, what: &str, wanted: &str, kind: LibraryKind, text: &str) -> AxError {
    let near = closest(manager, kind, text);
    let hint = format!("pass a closest name, or search with kelvin.lib.find({text:?}, {{kind: {:?}}})", kind.name());
    AxError::new(Fault::NotFound, Some(what), format!("{wanted} is not in the libraries"), hint).choices(near)
}

pub(super) fn search_names(manager: &LibraryManager, kind: LibraryKind, text: &str) -> Vec<(String, String, String)> {
    search_names_to(manager, kind, text, 60)
}

pub(super) fn search_names_to(manager: &LibraryManager, kind: LibraryKind, text: &str, most: usize) -> Vec<(String, String, String)> {
    library_search(manager, kind, text, most, None)
        .hits
        .into_iter()
        .map(|hit| {
            let footprint = if kind == LibraryKind::Symbol { manager.symbol_library(&hit.library).and_then(|library| library.detail(&hit.name)).map_or_else(|_| String::new(), |detail| detail.default_footprint) } else { String::new() };
            (hit.lib_id, hit.name, footprint)
        })
        .collect()
}

pub(super) fn find_footprint(manager: &LibraryManager, symbol: &str, package: &str) -> Option<String> {
    let filter = FootprintFilter::for_symbol(manager, symbol).ok()?;
    let hits = library_search(manager, LibraryKind::Footprint, package, 200, Some(&filter)).hits;
    hits.into_iter().filter(|hit| hit.name.to_lowercase().contains(package)).min_by_key(|hit| hit.name.len()).map(|hit| hit.lib_id)
}

fn footprint_variants(manager: &LibraryManager, footprint: &str) -> Vec<(String, String)> {
    let Ok((nickname, name)) = split_lib_id(footprint) else { return Vec::new() };
    let Ok(library) = manager.footprint_library(nickname) else { return Vec::new() };
    let stem = format!("{}_", name.strip_suffix("_Vertical").unwrap_or(name));
    library
        .infos
        .iter()
        .filter(|info| info.name != name)
        .filter_map(|info| Some((format!("{nickname}:{}", info.name), info.name.strip_prefix(&stem)?.to_owned())))
        .take(MAX_FOOTPRINT_VARIANTS)
        .collect()
}

pub(super) fn alternatives(manager: &LibraryManager, symbol: &str, footprint: &str) -> Vec<Alternative> {
    let mut found: Vec<Alternative> = footprint_variants(manager, footprint)
        .into_iter()
        .map(|(id, variant)| Alternative { symbol: symbol.to_owned(), footprint: id, reason: format!("{variant} variant; the pick takes the plain footprint") })
        .collect();
    let other = match symbol {
        "Device:C" => Some(("Device:C_Polarized", "polarized; the need does not ask for it")),
        "Device:R" => Some(("Device:R_Small", "the same part drawn smaller")),
        "Device:LED" => Some(("Device:LED_Small", "the same part drawn smaller")),
        "Device:L" => Some(("Device:L_Small", "the same part drawn smaller")),
        "Device:D" => Some(("Device:D_Schottky", "Schottky; the need does not ask for it")),
        "Switch:SW_Push" => Some(("Switch:SW_Push_Dual", "two contacts; the need does not ask for them")),
        _ => None,
    };
    if let Some((id, reason)) = other.filter(|(id, _)| exists(manager, LibraryKind::Symbol, id)) {
        found.push(Alternative { symbol: id.to_owned(), footprint: footprint.to_owned(), reason: reason.to_owned() });
    }
    found.truncate(MAX_ALTERNATIVES);
    found
}
