mod fab;
mod layout;
mod parts;
pub mod pins;
mod power;
mod rails;
mod rubric;
mod signals;
#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};

use crate::core::Engine;
use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::track::BoardTrack;

use super::error::{AxError, Fault};
use super::geometry::arc_points;
use super::names::Names;
use super::{Hint, mm};

pub(crate) use parts::{Class, Parts};
pub(crate) use power::{DecouplingPair, decoupling_pairs};
pub(crate) use rails::Rails;
pub(crate) use signals::{interface_of, limit_of, is_crystal};
pub use rails::{Rail, ground_named, volts_of};
pub use rubric::RubricRow;

pub const DECOUPLING_REACH_MM: f64 = 6.35;
pub const USB2_SKEW_MM: f64 = 1.27;
pub const SERIAL_SKEW_MM: f64 = 0.127;
pub const DDR_SKEW_MM: f64 = 0.15;
pub const CRYSTAL_LOOP_MM2: f64 = 50.0;
pub const CRYSTAL_REACH_MM: f64 = 10.0;
pub const POWER_TRACK_MM: f64 = 0.2;
pub const POWER_TRACK_LENGTH_MM: f64 = 3.0;
pub const TOMBSTONE_PAD_MM: f64 = 1.0;

pub const CHECKS: [(&str, &str); 6] = [
    ("power", "rails are nets with power_in or power_out pins or a power symbol; advisory: a rail with one pad, two names for one voltage, power tracks under 0.2 mm and over 3 mm long (Kelvin heuristics)"),
    ("decoupling", "each active part's power_in pin has a capacitor from that rail to ground within 6.35 mm in a straight line (Microchip, Decoupling Capacitors: trace from pin to capacitor within one-quarter inch); connectors and passives are skipped"),
    ("crystal", "advisory: the crystal, its load capacitors and the IC pins on its nets span under 50 mm2, the IC pin within 10 mm (Kelvin heuristics; ST AN2867 gives no number)"),
    ("pairs", "P/N nets routed side by side: USB 2.0 skew 1.27 mm (TI SPRAAR7J: 50 mil), PCIe, SATA, USB 3, HDMI 0.127 mm (SPRAAR7J: 5 mil), DDR strobes and clocks 0.15 mm (Intel Agilex 7 DDR4: under 1 ps, at 6.7 ps/mm); advisory for other pairs"),
    ("thermal", "through-hole leads join pours through thermal reliefs (IPC-2221A 9.1.3), one finding per pour; advisory: two-pad SMD parts with pads up to 1 mm joined solidly on one pad only"),
    ("fab", "every pad on an outer copper layer has a solder mask opening there; no text or graphic of a copper, mask, paste or silkscreen layer lies outside the board outline"),
];

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewArgs {
    #[serde(default)]
    pub checks: Option<Vec<String>>,
    #[serde(default)]
    pub per_rule: Option<usize>,
    #[serde(default)]
    pub pin: Option<bool>,
    #[serde(default, rename = "box")]
    pub area: Option<[f64; 4]>,
    #[serde(default)]
    pub from: Option<usize>,
}

#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Warning,
    Advisory,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Basis {
    Observation,
    Inference,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    RailWithOnePad,
    OneVoltageTwoNames,
    ThinPowerTrack,
    NoCapacitor,
    FarCapacitor,
    CrystalLoop,
    NoLoadCapacitor,
    SkewOverLimit,
    SkewWithoutLimit,
    SolidLead,
    OneSidedPour,
    CoveredPad,
    OutsideBoard,
}

impl Cause {
    fn described(self) -> (&'static str, Basis, Severity) {
        use Basis::{Inference, Observation};
        use Severity::{Advisory, Warning};
        match self {
            Cause::RailWithOnePad => ("power.one_pad", Observation, Advisory),
            Cause::OneVoltageTwoNames => ("power.two_names", Inference, Advisory),
            Cause::ThinPowerTrack => ("power.thin_track", Inference, Advisory),
            Cause::NoCapacitor => ("decoupling.missing", Observation, Warning),
            Cause::FarCapacitor => ("decoupling.far", Observation, Warning),
            Cause::CrystalLoop => ("crystal.loop", Inference, Advisory),
            Cause::NoLoadCapacitor => ("crystal.no_load_capacitor", Inference, Advisory),
            Cause::SkewOverLimit => ("pairs.over_limit", Inference, Warning),
            Cause::SkewWithoutLimit => ("pairs.no_limit", Inference, Advisory),
            Cause::SolidLead => ("thermal.solid_lead", Observation, Warning),
            Cause::OneSidedPour => ("thermal.one_sided", Inference, Advisory),
            Cause::CoveredPad => ("fab.covered_pad", Observation, Warning),
            Cause::OutsideBoard => ("fab.outside_board", Observation, Warning),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct CauseRow {
    pub cause: &'static str,
    pub basis: Basis,
    pub severity: Severity,
    pub findings: Vec<usize>,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Evidence {
    pub measured: f64,
    pub limit: f64,
    pub unit: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct Finding {
    pub id: String,
    pub n: usize,
    pub check: &'static str,
    pub severity: Severity,
    pub refs: Vec<String>,
    pub nets: Vec<String>,
    pub at_mm: [f64; 2],
    pub what: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evidence: Option<Evidence>,
    pub fix: String,
    #[serde(skip)]
    pub at: V2,
    #[serde(skip)]
    pub parts: Vec<String>,
    #[serde(skip)]
    pub label: String,
    #[serde(skip)]
    pub cause: Cause,
}

#[derive(Debug, Clone, Serialize)]
pub struct CheckRow {
    pub check: &'static str,
    pub looked_at: usize,
    pub found: usize,
    pub shown: usize,
    pub rule: &'static str,
    #[serde(skip)]
    pub not_judged: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct RailRow {
    pub net: String,
    pub volts: Option<f64>,
    pub pads: usize,
    pub fed_by: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Review {
    pub warnings: usize,
    pub advisories: usize,
    pub checks: Vec<CheckRow>,
    pub rubric: Vec<RubricRow>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub causes: Vec<CauseRow>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_from: Option<usize>,
    pub findings: Vec<Finding>,
    pub advisory: Vec<Finding>,
    pub rails: Vec<RailRow>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pinned: Option<pins::Pinned>,
    #[serde(skip)]
    pub all: Vec<Finding>,
    #[serde(skip)]
    pub next: Vec<Hint>,
}

struct Raw {
    cause: Cause,
    at: V2,
    refs: Vec<String>,
    nets: Vec<String>,
    label: String,
    what: String,
    fix: String,
    evidence: Option<Evidence>,
    size: f64,
}

impl Raw {
    fn new(cause: Cause, at: V2, refs: Vec<String>, nets: Vec<String>, label: String, what: String, fix: String) -> Raw {
        Raw { cause, at, refs, nets, label, what, fix, evidence: None, size: 0.0 }
    }

    fn sized(mut self, size: f64) -> Raw {
        self.size = size;
        self
    }

    fn with_evidence(mut self, evidence: Evidence) -> Raw {
        self.evidence = Some(evidence);
        self
    }
}

struct Pass {
    looked_at: usize,
    not_judged: usize,
    found: Vec<Raw>,
}

pub fn review(engine: &Engine, names: &Names, args: &ReviewArgs) -> Result<Review, AxError> {
    let board = engine.design().board.as_ref().map(|(_, board)| &**board).ok_or_else(AxError::no_board)?;
    let wanted: Vec<&'static str> = match &args.checks {
        None => CHECKS.iter().map(|(name, _)| *name).collect(),
        Some(asked) => asked
            .iter()
            .map(|name| {
                CHECKS.iter().find(|(known, _)| known == name).map(|(known, _)| *known).ok_or_else(|| {
                    AxError::new(Fault::BadArgument, Some(name), "no review check has this name", format!("pass any of {}", CHECKS.iter().map(|(known, _)| *known).collect::<Vec<_>>().join(", ")))
                })
            })
            .collect::<Result<_, _>>()?,
    };
    let per_rule = args.per_rule.unwrap_or(super::DEFAULT_PER_RULE);
    let design = engine.design();
    let rails = rails::Rails::of(design, board);
    let parts = parts::Parts::of(design, names, board);
    let mut rail_rows = Vec::new();
    let mut rows: Vec<CheckRow> = Vec::new();
    let mut all: Vec<Finding> = Vec::new();
    for (check, rule) in CHECKS.iter().filter(|(name, _)| wanted.contains(name)) {
        let pass = match *check {
            "power" => {
                let (pass, found_rows) = power::power(board, &rails, &parts);
                rail_rows = found_rows;
                pass
            }
            "decoupling" => power::decoupling(board, &rails, &parts),
            "crystal" => signals::crystals(board, &rails, &parts),
            "pairs" => signals::pairs(board, &rails),
            "thermal" => layout::thermal(board),
            _ => fab::fab(board),
        };
        let mut found = pass.found;
        found.sort_by(|a, b| a.cause.described().2.cmp(&b.cause.described().2).then(b.size.total_cmp(&a.size)).then(a.label.cmp(&b.label)));
        for raw in found {
            let id = finding_id(check, &raw.refs, raw.at);
            let parts = raw.refs.clone();
            all.push(Finding { id, n: 0, check, severity: raw.cause.described().2, refs: raw.refs, nets: raw.nets, at_mm: [mm(raw.at.x.into()), mm(raw.at.y.into())], what: raw.what, evidence: raw.evidence, fix: raw.fix, at: raw.at, parts, label: raw.label, cause: raw.cause });
        }
        rows.push(CheckRow { check, looked_at: pass.looked_at, found: 0, shown: 0, rule, not_judged: pass.not_judged });
    }
    unique_ids(all.iter_mut().map(|finding| &mut finding.id));
    if let Some([x1, y1, x2, y2]) = args.area {
        let (lo_x, hi_x, lo_y, hi_y) = (x1.min(x2), x1.max(x2), y1.min(y2), y1.max(y2));
        all.retain(|finding| finding.at_mm[0] >= lo_x && finding.at_mm[0] <= hi_x && finding.at_mm[1] >= lo_y && finding.at_mm[1] <= hi_y);
    }
    for (index, finding) in all.iter_mut().enumerate() {
        finding.n = index + 1;
    }
    for row in &mut rows {
        row.found = all.iter().filter(|finding| finding.check == row.check).count();
    }
    let warnings = all.iter().filter(|finding| finding.severity == Severity::Warning).count();
    let advisories = all.len() - warnings;
    let (findings, advisory, next_from) = match args.from {
        Some(from) => {
            let (page, next_from) = page_of(&all, from);
            (page, Vec::new(), next_from)
        }
        None => {
            let mut shown: std::collections::HashMap<(&'static str, Severity), usize> = std::collections::HashMap::new();
            let mut finds = Vec::new();
            let mut advs = Vec::new();
            for finding in &all {
                let taken = shown.entry((finding.check, finding.severity)).or_default();
                if *taken < per_rule {
                    *taken += 1;
                    match finding.severity {
                        Severity::Warning => finds.push(finding.clone()),
                        Severity::Advisory => advs.push(finding.clone()),
                    }
                }
            }
            (finds, advs, None)
        }
    };
    for row in &mut rows {
        row.shown = findings.iter().chain(&advisory).filter(|finding| finding.check == row.check).count();
    }
    let rubric_rows = rubric::rubric(&rows);
    let causes = if args.from.is_none() { causes_of(&all) } else { Vec::new() };
    let mut next: Vec<Hint> = Vec::new();
    if let Some(first) = findings.first() {
        next.push(Hint::new("render", "the first finding").arg("finding", first.id.as_str()));
    }
    if let Some(next_from) = next_from {
        let mut more = Hint::new("check", "the next findings").arg("review", true).arg("from", next_from);
        if let Some(checks) = &args.checks {
            more = more.arg("checks", serde_json::json!(checks));
        }
        if let Some(area) = &args.area {
            more = more.arg("box", serde_json::json!(area));
        }
        next.push(more);
    } else if args.from.is_none() && findings.len() + advisory.len() < all.len() {
        let mut every = Hint::new("check", "every finding of each check").arg("review", true);
        if let Some(checks) = &args.checks {
            every = every.arg("checks", serde_json::json!(checks));
        }
        if let Some(area) = &args.area {
            every = every.arg("box", serde_json::json!(area));
        }
        next.push(every.arg("per_rule", rows.iter().map(|row| row.found).max().unwrap_or(0)));
    }
    let pinned = if args.pin == Some(true) { Some(pins::pin(engine, names, &findings)?) } else { None };
    Ok(Review { warnings, advisories, checks: rows, rubric: rubric_rows, causes, next_from, findings, advisory, rails: rail_rows, pinned, all, next })
}

fn causes_of(all: &[Finding]) -> Vec<CauseRow> {
    let mut rows: Vec<CauseRow> = Vec::new();
    for finding in all {
        let (cause, basis, severity) = finding.cause.described();
        match rows.iter_mut().find(|row| row.cause == cause) {
            Some(row) => row.findings.push(finding.n),
            None => rows.push(CauseRow { cause, basis, severity, findings: vec![finding.n] }),
        }
    }
    rows
}

const FINDINGS_PAGE_BYTES: usize = 1536;

fn page_of(all: &[Finding], from: usize) -> (Vec<Finding>, Option<usize>) {
    if from >= all.len() {
        return (Vec::new(), None);
    }
    let mut bytes = 0usize;
    let mut page = Vec::new();
    for finding in &all[from..] {
        let size = serde_json::to_string(finding).map_or(0, |text| text.len()) + 1;
        if !page.is_empty() && bytes + size > FINDINGS_PAGE_BYTES {
            break;
        }
        bytes += size;
        page.push(finding.clone());
    }
    let next_from = (from + page.len() < all.len()).then_some(from + page.len());
    (page, next_from)
}

fn unique_ids<'a>(ids: impl Iterator<Item = &'a mut String>) {
    let mut seen: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for id in ids {
        let count = seen.entry(id.clone()).or_default();
        *count += 1;
        if *count > 1 {
            *id = format!("{id}-{count}");
        }
    }
}

fn finding_id(check: &str, refs: &[String], at: V2) -> String {
    let mut sorted: Vec<&String> = refs.iter().collect();
    sorted.sort();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |bytes: &[u8]| {
        for &byte in bytes {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    mix(check.as_bytes());
    mix(&[0xff]);
    for reference in sorted {
        mix(reference.as_bytes());
        mix(&[0xff]);
    }
    mix(&((f64::from(at.x) / 100_000.0).round() as i64).to_le_bytes());
    mix(&((f64::from(at.y) / 100_000.0).round() as i64).to_le_bytes());
    format!("F-{:04x}", hash & 0xffff)
}

fn letters(reference: &str) -> String {
    reference.chars().take_while(|c| c.is_ascii_alphabetic()).collect::<String>().to_ascii_uppercase()
}

fn distance_mm(a: V2, b: V2) -> f64 {
    let (dx, dy) = (f64::from(a.x) - f64::from(b.x), f64::from(a.y) - f64::from(b.y));
    dx.hypot(dy) / 1e6
}

fn round(value: f64, places: i32) -> f64 {
    let scale = 10f64.powi(places);
    (value * scale).round() / scale
}

fn track_length_mm(board: &Board, net: i32) -> (f64, usize) {
    let mut length = 0.0;
    let mut vias = 0;
    for track in &board.tracks {
        match track {
            BoardTrack::Track(track) if track.net == net => {
                length += match track.mid {
                    Some(mid) => arc_points(track.start, mid, track.end).windows(2).map(|pair| distance_mm(pair[0], pair[1])).sum(),
                    None => distance_mm(track.start, track.end),
                };
            }
            BoardTrack::Via(via) if via.net == net => vias += 1,
            _ => {}
        }
    }
    (length, vias)
}

fn listed(items: &[String], most: usize) -> String {
    match items.len() {
        n if n <= most => items.join(", "),
        n => format!("{} and {} more", items[..most].join(", "), n - most),
    }
}

fn count(n: usize, noun: &str) -> String {
    if n == 1 { format!("1 {noun}") } else { format!("{n} {noun}s") }
}
