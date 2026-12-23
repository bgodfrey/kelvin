// Port of KiCad 10.0.8 pcbnew/drc/drc_item.cpp (DRC_ITEM, DRC_ITEMS_PROVIDER), pcbnew/pcb_marker.cpp
// (SerializeToString, DeserializeFromString, GetSeverity), common/rc_item.cpp (ShowReport, GetJsonViolation),
// pcbnew/drc/drc_report.cpp, include/rc_json_schema.h, common/widgets/report_severity.cpp and the exclusion
// functions of pcbnew/board.cpp (RecordDRCExclusions, ResolveDRCExclusions).

use crate::pcb::board::Board;
use crate::kicad11::{incomplete_check, rules_note};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::{Mutex, OnceLock, PoisonError};

use crate::rc_tree::ItemDetail;
use crate::geom::vector2d::V2;
use crate::kiid::Kiid;
use crate::libeval::drc_rule::Severity;
use crate::libeval::units::{EdaDataType, EdaUnits, PCB_IU_SCALE};
use crate::properties::units::{message_text_from_value, to_user_unit};

use super::super::design_settings::BoardDesignSettings;
use super::super::expr::item::ItemId;
use super::super::expr::ExprBoard;
use super::super::layer::{PcbLayerId, F_CU, PCB_LAYER_ID_COUNT, UNDEFINED_LAYER};
use super::code::DrcCode;
use super::describe::{item_description, item_map, item_position, items_named};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkerType {
    Drc = 2,
    DrawingSheet = 3,
    Ratsnest = 4,
    Parity = 5,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkerLayer {
    Board(PcbLayerId),
    DrawingSheet,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ViolatingRule {
    pub name: String,
    pub severity: Severity,
    pub implicit: bool,
}

pub const NO_PROVIDER: u8 = u8::MAX;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MeasuredBound {
    Min,
    Max,
}

pub(crate) fn note_unread(board: &Board, violations: &mut Vec<Violation>) {
    if let Some(message) = incomplete_check(&board.unread()) {
        let mut violation = Violation::new(DrcCode::GenericError, Vec::new(), V2::default(), MarkerLayer::Board(F_CU));
        violation.message = message;
        violations.push(violation);
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Violation {
    pub(crate) measured_bound: Option<MeasuredBound>,
    pub code: DrcCode,
    pub message: String,
    pub items: Vec<Kiid>,
    pub rule: Option<ViolatingRule>,
    pub position: V2,
    pub layer: MarkerLayer,
    pub excluded: bool,
    pub comment: String,
    pub path: Option<(V2, V2)>,
    pub provider: u8,
}

impl Violation {
    pub fn new(code: DrcCode, items: Vec<Kiid>, position: V2, layer: MarkerLayer) -> Violation {
        Violation { code, measured_bound: None, message: String::new(), items, rule: None, position, layer, excluded: false, comment: String::new(), path: None, provider: NO_PROVIDER }
    }

    pub fn set_error_detail(&mut self, detail: &str) {
        self.message = format!("{} {detail}", self.code.title());
    }

    pub fn error_message(&self) -> &str {
        if self.message.is_empty() { self.code.title() } else { &self.message }
    }

    pub fn main_item(&self) -> Kiid {
        self.items.first().copied().unwrap_or(Kiid::NIL)
    }

    pub fn aux_item(&self) -> Kiid {
        self.items.get(1).copied().unwrap_or(Kiid::NIL)
    }

    pub fn marker_type(&self) -> MarkerType {
        use DrcCode::*;
        match (self.layer, self.code) {
            (MarkerLayer::DrawingSheet, _) => MarkerType::DrawingSheet,
            (_, UnconnectedItems) => MarkerType::Ratsnest,
            (_, MissingFootprint | DuplicateFootprint | ExtraFootprint | NetConflict | SchematicParity | SchematicFieldsParity | FootprintFilters) => {
                MarkerType::Parity
            }
            _ => MarkerType::Drc,
        }
    }

    fn marker_layer(&self) -> PcbLayerId {
        match self.layer {
            MarkerLayer::Board(layer) => layer,
            MarkerLayer::DrawingSheet => F_CU,
        }
    }

    pub fn severity(&self, design: &BoardDesignSettings) -> Severity {
        if self.excluded {
            return Severity::Exclusion;
        }
        match self.code {
            DrcCode::GenericWarning => Severity::Warning,
            DrcCode::GenericError => Severity::Error,
            _ => match &self.rule {
                Some(rule) if rule.severity != Severity::Undefined => rule.severity,
                _ => design.severity(self.code),
            },
        }
    }

    pub fn is_treated_as_excluded(&self, design: &BoardDesignSettings) -> bool {
        self.excluded || self.severity(design) == Severity::Exclusion
    }

    pub fn violating_rule_desc(&self) -> String {
        match &self.rule {
            Some(rule) => format!("Rule: {}", rule.name),
            None => "Local override".to_string(),
        }
    }

    pub fn serialize(&self) -> String {
        use DrcCode::*;
        let key = self.code.settings_key();
        let (x, y) = (self.position.x, self.position.y);
        match self.code {
            CopperSliver | GenericWarning | GenericError => {
                format!("{key}|{x}|{y}|{}|{}", self.main_item(), layer_name(self.marker_layer()))
            }
            UnconnectedItems => {
                let layer = if self.marker_layer() == UNDEFINED_LAYER { F_CU } else { self.marker_layer() };
                format!("{key}|{x}|{y}|{}|{}|{}|{}", layer_name(layer), self.marker_type() as i32, self.main_item(), self.aux_item())
            }
            StarvedThermal => {
                format!("{key}|{x}|{y}|{}|{}|{}", self.main_item(), self.aux_item(), layer_name(self.marker_layer()))
            }
            UnresolvedVariable if self.layer == MarkerLayer::DrawingSheet => format!("{key}|{x}|{y}||"),
            _ => format!("{key}|{x}|{y}|{}|{}", self.main_item(), self.aux_item()),
        }
    }

    pub fn deserialize(data: &str) -> Option<Violation> {
        use DrcCode::*;
        let props = wx_split(data, '|');
        let prop = |i: usize| props.get(i).map(String::as_str).unwrap_or_default();
        let kiid = |i: usize| Kiid::parse(prop(i)).unwrap_or_else(Kiid::random);
        let position = V2::new(strtol(prop(1)), strtol(prop(2)));
        let code = DrcCode::from_settings_key(prop(0))?;
        let mut layer = MarkerLayer::Board(F_CU);
        let items = match code {
            CopperSliver | GenericWarning | GenericError => {
                layer = MarkerLayer::Board(marker_layer_named(prop(4)));
                vec![kiid(3)]
            }
            UnconnectedItems if props.len() < 6 => vec![kiid(3), kiid(4)],
            UnconnectedItems => vec![kiid(5), kiid(6)],
            StarvedThermal => {
                if props.len() == 6 {
                    layer = MarkerLayer::Board(marker_layer_named(prop(5)));
                }
                vec![kiid(3), kiid(4)]
            }
            UnresolvedVariable if prop(3).is_empty() && prop(4).is_empty() => {
                layer = MarkerLayer::DrawingSheet;
                Vec::new()
            }
            _ => vec![kiid(3), kiid(4)],
        };
        Some(Violation::new(code, items, position, layer))
    }
}

fn layer_name(layer: PcbLayerId) -> String {
    if layer == UNDEFINED_LAYER { "undefined".to_string() } else { layer.name() }
}

fn marker_layer_named(name: &str) -> PcbLayerId {
    (0..PCB_LAYER_ID_COUNT).map(PcbLayerId).find(|&layer| layer.name() == name).unwrap_or(F_CU)
}

fn strtol(text: &str) -> i32 {
    let text = text.trim_start();
    let (sign, digits) = match text.as_bytes().first() {
        Some(b'-') => (-1i64, &text[1..]),
        Some(b'+') => (1, &text[1..]),
        _ => (1, text),
    };
    let mut value: i64 = 0;
    for b in digits.bytes().take_while(u8::is_ascii_digit) {
        value = (value * 10 + i64::from(b - b'0')).min(i64::from(i32::MAX) + 1);
    }
    (sign * value) as i32
}

fn wx_split(text: &str, separator: char) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.peek() {
                Some(&next) if next == separator => {
                    current.push(next);
                    chars.next();
                }
                _ => current.push(c),
            }
        } else if c == separator {
            parts.push(std::mem::take(&mut current));
        } else {
            current.push(c);
        }
    }
    if !current.is_empty() || !parts.is_empty() {
        parts.push(current);
    }
    parts
}

pub fn effective_exclusions(board: &ExprBoard) -> BTreeMap<String, String> {
    let design = board.design;
    let mut recorded = BTreeMap::new();
    for serialized in &design.drc_exclusions {
        let Some(marker) = Violation::deserialize(serialized) else { continue };
        if marker.items.iter().any(|uuid| *uuid != Kiid::NIL && board.item_by_uuid(uuid).is_none()) {
            continue;
        }
        let comment = design.drc_exclusion_comments.get(serialized).cloned().unwrap_or_default();
        recorded.insert(marker.serialize(), comment);
    }
    recorded
}

pub fn resolve_exclusions(violations: &mut [Violation], exclusions: &BTreeMap<String, String>) {
    let mut unconnected: BTreeSet<&String> = exclusions.keys().collect();
    for violation in violations.iter_mut() {
        if let Some(key) = matching_exclusion(&violation.serialize(), exclusions, &mut unconnected) {
            violation.excluded = true;
            violation.comment = exclusions[key].clone();
        }
    }
}

pub fn matching_exclusion<'a>(serialized: &str, exclusions: &'a BTreeMap<String, String>, unconnected: &mut BTreeSet<&'a String>) -> Option<&'a String> {
    if !serialized.contains("unconnected_items") {
        return exclusions.get_key_value(serialized).map(|(key, _)| key);
    }
    let prefix = first_fields(serialized, '|', 3);
    let found = unconnected.iter().copied().find(|key| key.starts_with(&format!("{prefix}|")) || **key == prefix);
    if let Some(key) = found {
        unconnected.remove(key);
    }
    found
}

fn first_fields(text: &str, delimiter: char, n: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut count = 0;
    let mut pos = 0;
    while pos < chars.len() && count < n {
        if chars[pos] == delimiter {
            count += 1;
        }
        pos += 1;
    }
    if count == n { chars[..pos - 1].iter().collect() } else { text.to_string() }
}

pub const SEVERITY_ERROR: i32 = Severity::Error as i32;
pub const SEVERITY_WARNING: i32 = Severity::Warning as i32;
pub const SEVERITY_EXCLUSION: i32 = Severity::Exclusion as i32;

pub struct Providers {
    pub markers: Vec<usize>,
    pub ratsnest: Vec<usize>,
    pub parity: Vec<usize>,
}

impl Providers {
    pub fn new(violations: &[Violation], design: &BoardDesignSettings, severities: i32) -> Providers {
        let filtered = |types: &[MarkerType]| {
            let mut list: Vec<usize> = (0..violations.len())
                .filter(|&i| types.contains(&violations[i].marker_type()) && violations[i].severity(design) as i32 & severities > 0)
                .collect();
            list.sort_by_key(|&i| std::cmp::Reverse(violations[i].severity(design) as i32));
            list
        };
        Providers {
            markers: filtered(&[MarkerType::Drc, MarkerType::DrawingSheet]),
            ratsnest: filtered(&[MarkerType::Ratsnest]),
            parity: filtered(&[MarkerType::Parity]),
        }
    }
}

fn severity_string(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Action => "action",
        Severity::Info => "info",
        Severity::Exclusion => "exclusion",
        Severity::Debug => "debug",
        _ => "",
    }
}

fn format_severities(severities: i32) -> String {
    let names: Vec<&str> = [(SEVERITY_ERROR, "Errors"), (SEVERITY_WARNING, "Warnings"), (SEVERITY_EXCLUSION, "Exclusions")]
        .into_iter()
        .filter(|(bit, _)| severities & bit != 0)
        .map(|(_, name)| name)
        .collect();
    if names.is_empty() { "None".to_string() } else { names.join(", ") }
}

pub struct ReportContext<'a> {
    pub board: &'a ExprBoard<'a>,
    pub units: EdaUnits,
    pub board_uuid: Kiid,
    pub source: String,
    pub date: String,
    items: OnceLock<HashMap<Kiid, ItemId>>,
    primed: Mutex<HashMap<Kiid, Option<ItemId>>>,
}

enum Named {
    Board,
    Item(ItemId),
}

impl<'a> ReportContext<'a> {
    pub fn new(board: &'a ExprBoard<'a>, units: EdaUnits, board_uuid: Kiid, source: String, date: String) -> ReportContext<'a> {
        ReportContext { board, units, board_uuid, source, date, items: OnceLock::new(), primed: Mutex::new(HashMap::new()) }
    }

    pub fn prime(&self, violations: &[Violation]) {
        let wanted: HashSet<Kiid> = violations.iter().flat_map(|violation| [violation.main_item(), violation.aux_item()]).collect();
        if wanted.is_empty() {
            return;
        }
        let mut found = items_named(self.board.board, &wanted);
        let mut primed = self.primed.lock().unwrap_or_else(PoisonError::into_inner);
        for uuid in wanted {
            primed.insert(uuid, found.remove(&uuid));
        }
    }

    fn lookup(&self, uuid: Kiid) -> Option<Named> {
        let primed = self.primed.lock().unwrap_or_else(PoisonError::into_inner).get(&uuid).copied();
        let item = match (primed, self.items.get()) {
            (Some(item), _) => item,
            (None, Some(map)) => map.get(&uuid).copied(),
            (None, None) => self.items.get_or_init(|| item_map(self.board.board)).get(&uuid).copied(),
        };
        if let Some(item) = item {
            return Some(Named::Item(item));
        }
        (uuid == self.board_uuid).then_some(Named::Board)
    }

    fn description(&self, named: &Named) -> String {
        match named {
            Named::Board => "PCB".to_string(),
            Named::Item(item) => item_description(self.board.board, *item, self.units),
        }
    }

    pub fn item_text(&self, uuid: Kiid) -> String {
        self.lookup(uuid).map(|named| self.description(&named)).unwrap_or_default()
    }

    pub fn json_items(&self, violation: &Violation) -> Vec<ItemDetail> {
        let item = |id: Kiid| {
            let named = self.lookup(id)?;
            let text = match &named {
                Named::Board => self.description(&named),
                Named::Item(item) => item_description(self.board.board, *item, EdaUnits::Mm),
            };
            Some(ItemDetail { id, text, at: self.position(&named), sheet: String::new() })
        };
        [violation.main_item(), violation.aux_item()].into_iter().filter_map(item).collect()
    }

    pub fn marker_layer_name(&self, violation: &Violation) -> String {
        let layer = violation.marker_layer();
        if layer.0 < 0 { String::new() } else { self.board.board.layer_name(layer) }
    }

    fn position(&self, named: &Named) -> V2 {
        match named {
            Named::Board => V2::default(),
            Named::Item(item) => item_position(self.board, *item),
        }
    }

    fn message_text(&self, value: i32) -> String {
        message_text_from_value(&PCB_IU_SCALE, self.units, value as f64, true, EdaDataType::Distance)
    }

    fn show_report(&self, violation: &Violation, severity: Severity) -> String {
        let excluded = violation.is_treated_as_excluded(self.board.design);
        let mut severity = severity_string(severity).to_string();
        if excluded {
            severity.push_str(" (excluded)");
        }
        let head = format!(
            "[{}]: {}\n    {}; {severity}\n",
            violation.code.settings_key(),
            violation.error_message(),
            violation.violating_rule_desc()
        );
        let main = self.lookup(violation.main_item());
        let aux = self.lookup(violation.aux_item());
        let mut msg = head;
        for named in main.iter().chain(if main.is_some() { aux.iter() } else { None.iter() }) {
            let pos = self.position(named);
            let _ = writeln!(msg, "    @({}, {}): {}", self.message_text(pos.x), self.message_text(pos.y), self.description(named));
        }
        if excluded && !violation.comment.is_empty() {
            let _ = writeln!(msg, "    {}", violation.comment);
        }
        msg
    }

    pub fn text_report(&self, violations: &[Violation], providers: &Providers, severities: i32) -> String {
        let design = self.board.design;
        let mut out = String::new();
        let _ = writeln!(out, "** Drc report for {} **", self.source);
        let _ = writeln!(out, "** Created on {} **", self.date);
        let _ = writeln!(out, "** Report includes: {} **", format_severities(severities));
        if let Some(note) = rules_note(&self.board.board.kicad11) {
            let _ = writeln!(out, "** Note: {note} **");
        }
        let _ = writeln!(out, "\n** Found {} DRC violations **", providers.markers.len());
        for &i in &providers.markers {
            let violation = &violations[i];
            let mut severity = violation.severity(design);
            if severity == Severity::Exclusion {
                severity = design.severity(violation.code);
            }
            out.push_str(&self.show_report(violation, severity));
        }
        let _ = writeln!(out, "\n** Found {} unconnected pads **", providers.ratsnest.len());
        for &i in &providers.ratsnest {
            out.push_str(&self.show_report(&violations[i], design.severity(violations[i].code)));
        }
        let _ = writeln!(out, "\n** Found {} Footprint errors **", providers.parity.len());
        for &i in &providers.parity {
            out.push_str(&self.show_report(&violations[i], design.severity(violations[i].code)));
        }
        out.push_str("\n** Ignored checks **\n");
        let ignored: Vec<DrcCode> = DrcCode::with_severities().iter().copied().filter(|&code| design.ignore(code)).collect();
        for code in &ignored {
            let _ = writeln!(out, "    - {}", code.title());
        }
        if ignored.is_empty() {
            out.push_str("    - None\n");
        }
        out.push_str("\n** End of Report **\n");
        out
    }

    fn json_violation(&self, out: &mut Json, violation: &Violation, severity: Severity) {
        let excluded = violation.is_treated_as_excluded(self.board.design);
        out.open('{');
        if excluded {
            out.key("comment");
            out.string(&violation.comment);
        }
        out.key("description");
        out.string(violation.error_message());
        if excluded {
            out.key("excluded");
            out.raw("true");
        }
        out.key("items");
        let named: Vec<Named> = [violation.main_item(), violation.aux_item()].into_iter().filter_map(|uuid| self.lookup(uuid)).collect();
        let uuids: Vec<Kiid> = [violation.main_item(), violation.aux_item()]
            .into_iter()
            .filter(|uuid| self.lookup(*uuid).is_some())
            .collect();
        out.open('[');
        for (named, uuid) in named.iter().zip(uuids) {
            let pos = self.position(named);
            out.element();
            out.open('{');
            out.key("description");
            out.string(&self.description(named));
            out.key("pos");
            out.open('{');
            out.key("x");
            out.raw(&json_number(to_user_unit(&PCB_IU_SCALE, self.units, pos.x as f64)));
            out.key("y");
            out.raw(&json_number(to_user_unit(&PCB_IU_SCALE, self.units, pos.y as f64)));
            out.close('}');
            out.key("uuid");
            out.string(&uuid.to_string());
            out.close('}');
        }
        out.close(']');
        out.key("severity");
        out.string(severity_string(severity));
        out.key("type");
        out.string(violation.code.settings_key());
        out.close('}');
    }

    pub fn json_report(&self, violations: &[Violation], providers: &Providers, severities: i32) -> String {
        let design = self.board.design;
        let mut out = Json::default();
        out.open('{');
        out.key("$schema");
        out.string("https://schemas.kicad.org/drc.v1.json");
        out.key("coordinate_units");
        out.string(units_label(self.units));
        out.key("date");
        out.string(&self.date);
        out.key("ignored_checks");
        out.open('[');
        for code in DrcCode::with_severities().iter().copied().filter(|&code| design.ignore(code)) {
            out.element();
            out.open('{');
            out.key("description");
            out.string(code.title());
            out.key("key");
            out.string(code.settings_key());
            out.close('}');
        }
        out.close(']');
        out.key("included_severities");
        out.open('[');
        for (bit, name) in [(SEVERITY_ERROR, "error"), (SEVERITY_WARNING, "warning"), (SEVERITY_EXCLUSION, "exclusion")] {
            if severities & bit != 0 {
                out.element();
                out.string(name);
            }
        }
        out.close(']');
        out.key("kicad_version");
        out.string("10.0.8");
        if let Some(note) = rules_note(&self.board.board.kicad11) {
            out.key("note");
            out.string(note);
        }
        let section = |out: &mut Json, list: &[usize], marker_severity: bool| {
            out.open('[');
            for &i in list {
                let violation = &violations[i];
                let mut severity = if marker_severity { violation.severity(design) } else { design.severity(violation.code) };
                if severity == Severity::Exclusion {
                    severity = design.severity(violation.code);
                }
                out.element();
                self.json_violation(out, violation, severity);
            }
            out.close(']');
        };
        out.key("schematic_parity");
        section(&mut out, &providers.parity, false);
        out.key("source");
        out.string(&self.source);
        out.key("unconnected_items");
        section(&mut out, &providers.ratsnest, false);
        out.key("violations");
        section(&mut out, &providers.markers, true);
        out.close('}');
        out.text.push('\n');
        out.text
    }
}

fn units_label(units: EdaUnits) -> &'static str {
    match units {
        EdaUnits::Inch => "in",
        EdaUnits::Mils => "mils",
        _ => "mm",
    }
}

#[derive(Default)]
struct Json {
    text: String,
    depth: usize,
    filled: Vec<bool>,
}

impl Json {
    fn newline(&mut self) {
        self.text.push('\n');
        for _ in 0..self.depth {
            self.text.push_str("    ");
        }
    }

    fn open(&mut self, bracket: char) {
        self.text.push(bracket);
        self.depth += 1;
        self.filled.push(false);
    }

    fn close(&mut self, bracket: char) {
        self.depth -= 1;
        if self.filled.pop().unwrap_or(false) {
            self.newline();
        }
        self.text.push(bracket);
    }

    fn separator(&mut self) {
        if let Some(filled) = self.filled.last_mut() {
            if *filled {
                self.text.push(',');
            }
            *filled = true;
        }
        self.newline();
    }

    fn key(&mut self, key: &str) {
        self.separator();
        self.string(key);
        self.text.push_str(": ");
    }

    fn element(&mut self) {
        self.separator();
    }

    fn raw(&mut self, text: &str) {
        self.text.push_str(text);
    }

    fn string(&mut self, value: &str) {
        self.text.push('"');
        for c in value.chars() {
            match c {
                '"' => self.text.push_str("\\\""),
                '\\' => self.text.push_str("\\\\"),
                '\u{8}' => self.text.push_str("\\b"),
                '\u{c}' => self.text.push_str("\\f"),
                '\n' => self.text.push_str("\\n"),
                '\r' => self.text.push_str("\\r"),
                '\t' => self.text.push_str("\\t"),
                c if (c as u32) < 0x20 => {
                    let _ = write!(self.text, "\\u{:04x}", c as u32);
                }
                c => self.text.push(c),
            }
        }
        self.text.push('"');
    }
}

pub fn json_number(value: f64) -> String {
    if !value.is_finite() {
        return "null".to_string();
    }
    if value == 0.0 {
        return if value.is_sign_negative() { "-0.0".to_string() } else { "0.0".to_string() };
    }
    let scientific = format!("{:e}", value.abs());
    let (mantissa, exponent) = scientific.split_once('e').expect("an exponent");
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let k = digits.len() as i32;
    let n = exponent.parse::<i32>().expect("an integer exponent") + 1;
    let mut out = String::new();
    if value < 0.0 {
        out.push('-');
    }
    if k <= n && n <= 15 {
        out.push_str(&digits);
        out.push_str(&"0".repeat((n - k) as usize));
        out.push_str(".0");
    } else if 0 < n && n <= 15 {
        out.push_str(&digits[..n as usize]);
        out.push('.');
        out.push_str(&digits[n as usize..]);
    } else if -4 < n && n <= 0 {
        out.push_str("0.");
        out.push_str(&"0".repeat((-n) as usize));
        out.push_str(&digits);
    } else {
        out.push_str(&digits[..1]);
        if k > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        let e = n - 1;
        let _ = write!(out, "e{}{:02}", if e < 0 { '-' } else { '+' }, e.abs());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{json_number, strtol, wx_split, Violation};

    #[test]
    fn nlohmann_numbers() {
        assert_eq!(json_number(141.605), "141.605");
        assert_eq!(json_number(100.0), "100.0");
        assert_eq!(json_number(0.0), "0.0");
        assert_eq!(json_number(-12.5), "-12.5");
        assert_eq!(json_number(0.0001), "0.0001");
        assert_eq!(json_number(0.00001), "1e-05");
        assert_eq!(json_number(1e20), "1e+20");
    }

    #[test]
    fn marker_strings() {
        assert_eq!(strtol(" 120x"), 120);
        assert_eq!(strtol("-5"), -5);
        assert_eq!(wx_split("a|b||c", '|'), vec!["a", "b", "", "c"]);
        let text = "clearance|1000|-2000|00000000-0000-0000-0000-0000000000aa|00000000-0000-0000-0000-000000000000";
        assert_eq!(Violation::deserialize(text).expect("a known key").serialize(), text);
        assert!(Violation::deserialize("no_such_check|1|2|3|4").is_none());
    }
}
