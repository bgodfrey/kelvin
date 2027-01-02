use std::collections::{HashMap, HashSet, VecDeque};
use crate::kicad11::{incomplete_check, rules_note};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::core::{BoardItems, CommandError, Engine};
use super::sought::Sought;
use crate::core::checks::{DrcInput, DrcRefused, drc_lists_json, erc_input, erc_lists_json, run_erc};
use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::jobs::{RPT_SEVERITY_ERROR, RPT_SEVERITY_WARNING};
use crate::kiid::Kiid;
use crate::libeval::drc_rule::DrcConstraintType;
use crate::libeval::units::EdaUnits;
use crate::pcb::board::Board;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::drc::code::DrcCode;
use crate::pcb::drc::engine::DrcEngine;
use crate::pcb::drc::incremental::{Checked as LiveChecked, Refused, Wanted};
use crate::pcb::drc::marker_list::{DrcMarkers, DrcPage};
use crate::pcb::drc::registry::PROVIDERS;
use crate::pcb::drc::report::{ReportContext, Violation as Marked};
use crate::pcb::expr::item::ItemId;
use crate::pcb::netlist_reader::Netlist;
use crate::progress_reporter::ProgressReporter;
use crate::sch::eeschema_helpers::LoadedSchematic;
use crate::sch::erc::describe::Units;
use crate::sch::erc::marker_list::ErcMarkers;

use super::error::{AxError, Fault};
use super::find::{DEFAULT_RADIUS_MM, Place};
use super::names::{Names, item_name, sch_is_part_or_pin, sch_name};
use super::region::Region;
use super::saved::SavedCheck;
use super::scene::{self, Input};
use super::{Ax, Hint, Slots, mm, nm, sch_mm};

pub const DEFAULT_PER_RULE: usize = 3;
const NETLIST_FAILED: &str = "schematic parity: the netlist of the schematic could not be made";

#[derive(Default)]
pub(super) struct LiveBase(std::sync::Mutex<Option<LiveChecked>>);

impl std::fmt::Debug for LiveBase {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LiveBase")
    }
}

impl LiveBase {
    fn take(&self) -> Option<LiveChecked> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take()
    }

    fn keep(&self, checked: Option<LiveChecked>) {
        *self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = checked;
    }
}
const CAPPED_SPAN_MM: f64 = 10.0;
const FRAME_REACH_NM: i32 = 10_000_000;

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CheckArgs {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub erc: bool,
    #[serde(default, rename = "box", skip_serializing_if = "Option::is_none")]
    pub area: Option<[f64; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub near: Option<Place>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub per_rule: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<usize>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub identities: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub saved: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub every: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Scope {
    Board,
    Area(Box2I),
    Parts(Vec<String>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Checked {
    Drc,
    Erc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Parity {
    Compared,
    ComparedToFile,
    Skipped,
    NetlistFailed,
    NoSchematic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct CheckCoverage {
    pub input: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parity: Option<Parity>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tracks: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zones: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refill: Option<&'static str>,
}

impl CheckCoverage {
    pub fn drc(parity: Parity, every_track_error: bool) -> CheckCoverage {
        let tracks = if every_track_error { "all" } else { "first_per_track" };
        CheckCoverage { input: "live", parity: Some(parity), tracks: Some(tracks), zones: Some("as_filled"), refill: None }
    }

    pub fn erc() -> CheckCoverage {
        CheckCoverage { input: "live", parity: None, tracks: None, zones: None, refill: None }
    }

    pub fn refilled(self, complete: bool) -> CheckCoverage {
        CheckCoverage { zones: Some(if complete { "refilled" } else { "refill_incomplete" }), refill: None, ..self }
    }

    fn may_be_stale(self) -> CheckCoverage {
        CheckCoverage { zones: Some("may_be_stale"), refill: Some("zone.fill_dirty"), ..self }
    }
}

#[cfg(test)]
thread_local! {
    pub(super) static ENGINE_RUNS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub check: Checked,
    pub scope: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub coverage: Option<CheckCoverage>,
    pub revision: u64,
    pub errors: usize,
    pub warnings: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rules_changed: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule_diff: Option<Vec<Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not_checked: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub library_checks: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unread: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub incomplete: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub took_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_from: Option<usize>,
    pub rules: Vec<RuleGroup>,
    #[serde(skip)]
    pub spots: Vec<Spotted>,
    #[serde(skip)]
    pub next: Vec<Hint>,
}

impl Report {
    pub(super) fn of_nothing(check: Checked) -> Report {
        Report { check, scope: String::new(), coverage: None, revision: 0, errors: 0, warnings: 0, rules_changed: Vec::new(), rule_diff: None, project: None, not_checked: None, library_checks: None, unread: None, incomplete: None, note: None, took_ms: Some(0), next_from: None, rules: Vec::new(), spots: Vec::new(), next: Vec::new() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spotted {
    pub sheet: Option<usize>,
    pub at: V2,
    pub frame: Box2I,
}

#[derive(Debug, Clone, Serialize)]
pub struct RuleGroup {
    pub rule: &'static str,
    pub severity: &'static str,
    pub count: usize,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub capped: bool,
    pub hint: &'static str,
    pub violations: Vec<Spot>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Spot {
    pub n: usize,
    pub x: f64,
    pub y: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sheet: Option<String>,
    pub items: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub ids: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub uuids: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open_net: Option<String>,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Totals {
    pub revision: u64,
    pub errors: usize,
    pub warnings: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub capped: Vec<&'static str>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Violation {
    pub check: Checked,
    pub n: usize,
    pub sheet: Option<usize>,
    pub at: V2,
    pub frame: Box2I,
    pub said: String,
}

#[derive(Clone)]
pub(super) struct Found {
    pub(super) uuids: Vec<Kiid>,
    pub(super) loose: Vec<Kiid>,
    pub(super) code: &'static str,
    pub(super) severity: i32,
    pub(super) position: V2,
    pub(super) sheet: Option<usize>,
    pub(super) named: Vec<String>,
    pub(super) frame: Box2I,
    pub(super) detail: String,
    pub(super) open_net: Option<String>,
    pub(super) provider: u8,
}

pub(super) const MAINTAINED: [&str; 8] = ["annular_width", "hole_size", "via_diameter", "track_width", "track_segment_length", "text_dims", "text_mirroring", "line_width"];

pub(super) fn is_maintained(provider: u8) -> bool {
    PROVIDERS.get(usize::from(provider)).is_some_and(|entry| MAINTAINED.contains(&entry.name))
}

pub(super) fn maintained_codes() -> Vec<DrcCode> {
    PROVIDERS.iter().filter(|entry| MAINTAINED.contains(&entry.name)).flat_map(|entry| entry.codes.iter().copied()).collect()
}

pub(super) fn canonical_order(found: &mut [Found]) {
    let outline = DrcCode::InvalidOutline.settings_key();
    let key = |found: &Found| (found.code, found.position.x, found.position.y, found.detail.clone(), found.severity, found.sheet, if found.code == outline { Vec::new() } else { found.uuids.clone() });
    found.sort_by_cached_key(key);
}

pub(super) const REGION_SKIPS: [DrcCode; 18] = [
    DrcCode::UnconnectedItems,
    DrcCode::IsolatedCopper,
    DrcCode::Creepage,
    DrcCode::MissingFootprint,
    DrcCode::DuplicateFootprint,
    DrcCode::ExtraFootprint,
    DrcCode::NetConflict,
    DrcCode::SchematicParity,
    DrcCode::FootprintFilters,
    DrcCode::SchematicFieldsParity,
    DrcCode::LibFootprintIssues,
    DrcCode::LibFootprintMismatch,
    DrcCode::LengthOutOfRange,
    DrcCode::SkewOutOfRange,
    DrcCode::ViaCountOutOfRange,
    DrcCode::DiffPairGapOutOfRange,
    DrcCode::DiffPairUncoupledLengthTooLong,
    DrcCode::CopperSliver,
];

pub(super) const GLOBAL_CODES: [DrcCode; 12] = [
    DrcCode::InvalidOutline,
    DrcCode::DanglingTrack,
    DrcCode::DanglingVia,
    DrcCode::TrackNotCenteredOnVia,
    DrcCode::TrackOnPostMachinedLayer,
    DrcCode::StarvedThermal,
    DrcCode::ConnectionWidth,
    DrcCode::SilkClearance,
    DrcCode::SilkMaskClearance,
    DrcCode::SoldermaskBridge,
    DrcCode::MicroviaStackNotFilled,
    DrcCode::MicroviaStackDepth,
];

pub struct CheckJob {
    run: Run,
    incomplete: Option<String>,
    note: Option<&'static str>,
    per_rule: usize,
    from: Option<usize>,
    scope: String,
    scope_args: Vec<(&'static str, Value)>,
    revision: u64,
    names: Arc<Names>,
    slots: Arc<Slots>,
    drafted: bool,
    identity: Option<Option<String>>,
    handles: Arc<super::handles::HandleIndex>,
    library_checks: Option<String>,
    unmatched_parity: Option<&'static str>,
    coverage: CheckCoverage,
    saved: Option<SavedCheck>,
    progress: Option<Arc<ProgressReporter>>,
}

enum Run {
    Board { input: DrcInput, board: Arc<Board>, items: Arc<BoardItems>, netlist: Option<std::thread::JoinHandle<Result<Netlist, CommandError>>>, every: bool },
    Region { input: Input, region: Region },
    Erc(Box<LoadedSchematic>),
}

#[derive(Debug)]
pub(super) struct Ahead {
    args: CheckArgs,
    revision: u64,
    drafted: bool,
    report: Receiver<Report>,
}

pub struct Started(Receiver<Report>);

impl Started {
    pub fn wait(self) -> Report {
        self.0.recv().expect("a check that ran beside the others did not finish")
    }
}

impl Ax<'_> {
    pub fn check_ahead(&self, wanted: &[CheckArgs]) {
        let mut saved = Vec::new();
        let mut started = Vec::new();
        for live in wanted {
            let Ok(job) = self.check(live) else { continue };
            let aside = CheckArgs { saved: true, ..live.clone() };
            let (to_live, from_live) = mpsc::sync_channel(1);
            let (to_saved, from_saved) = mpsc::sync_channel(1);
            saved.push((SavedCheck::of(self.engine, &aside), to_saved));
            started.extend([(live.clone(), from_live), (aside, from_saved)]);
            std::thread::spawn(move || to_live.send(job.run()).is_ok());
        }
        std::thread::spawn(move || {
            let (checks, senders): (Vec<_>, Vec<_>) = saved.into_iter().unzip();
            senders.into_iter().zip(super::saved::reports(checks)).all(|(sender, report)| sender.send(report).is_ok())
        });
        let (revision, drafted) = (self.engine.revision(), self.engine.drafting());
        let started = started.into_iter().map(|(args, report)| Ahead { args, revision, drafted, report });
        let mut ahead = self.engine.ax_cache.0.ahead.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if wanted.is_empty() {
            ahead.clear();
        }
        ahead.extend(started);
    }

    pub fn hold_saved(&self) {
        *self.engine.ax_cache.0.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = super::saved::Held::of(self.engine);
    }

    pub fn started(&self, args: &CheckArgs) -> Option<Started> {
        let mut ahead = self.engine.ax_cache.0.ahead.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let found = ahead.iter().position(|ahead| ahead.args == *args && ahead.revision == self.engine.revision() && ahead.drafted == self.engine.drafting())?;
        Some(Started(ahead.swap_remove(found).report))
    }

    pub fn scope(&self, args: &CheckArgs) -> Result<Scope, AxError> {
        if args.radius.is_some() && args.near.is_none() {
            return Err(AxError::argument("radius", "radius needs near", "pass near: \"U1\" or near: [x, y] with it"));
        }
        if args.radius.is_some_and(|radius| !(radius >= 0.0)) {
            return Err(AxError::argument("radius", "the radius is a distance in mm, 0 or more", "pass radius: 5 for 5 mm"));
        }
        if args.erc {
            if args.area.is_some() || args.near.is_some() || !args.parts.is_empty() {
                return Err(AxError::argument("erc", "ERC runs on the whole schematic", "leave box, near and parts out, or erc out for a DRC"));
            }
            return Ok(Scope::Board);
        }
        match (args.area, &args.near, args.parts.is_empty()) {
            (None, None, true) => Ok(Scope::Board),
            (Some(area), None, true) => Ok(Scope::Area(mm_area(area))),
            (None, Some(place), true) => {
                let mut area = self.place_box(place)?;
                let radius = nm(args.radius.unwrap_or(DEFAULT_RADIUS_MM));
                area.inflate(radius, radius);
                Ok(Scope::Area(area))
            }
            (None, None, false) => Ok(Scope::Parts(args.parts.clone())),
            _ => Err(AxError::argument("box", "box, near and parts each pick the area", "pass one of them")),
        }
    }

    pub fn check(&self, args: &CheckArgs) -> Result<CheckJob, AxError> {
        let scope = self.scope(args)?;
        if args.saved && !(args.identities && scope == Scope::Board) {
            return Err(AxError::argument("saved", "saved checks the whole of the saved files, with identities", "pass identities: true and no box, near or parts"));
        }
        if args.from.is_some() && args.per_rule == Some(0) {
            return Err(AxError::argument("per_rule", "a page is 1 or more violations", "pass per_rule: 3 or more with from, or leave from out for the overview"));
        }
        if args.from.is_some() && args.saved {
            return Err(AxError::argument("from", "from pages a check that runs now, not a saved one", "leave saved out"));
        }
        let per_rule = args.per_rule.unwrap_or(DEFAULT_PER_RULE);
        let scope_args: Vec<(&'static str, Value)> = match serde_json::to_value(CheckArgs { per_rule: None, ..args.clone() }) {
            Ok(Value::Object(map)) => map.into_iter().filter_map(|(key, value)| ["erc", "box", "near", "radius", "parts"].into_iter().find(|name| *name == key).map(|name| (name, value))).collect(),
            _ => Vec::new(),
        };
        let mut unmatched_parity = None;
        let schematic = self.engine.design().schematic.is_some();
        let mut parity = if schematic { Parity::Skipped } else { Parity::NoSchematic };
        let run = if args.erc {
            if self.engine.design().schematic.is_none() {
                return Err(AxError::no_schematic());
            }
            Run::Erc(Box::new(erc_input(self.engine).map_err(refused)?))
        } else {
            let board = self.engine.design().board.as_ref().map(|(_, board)| board.clone()).ok_or_else(AxError::no_board)?;
            let region = match &scope {
                Scope::Board => None,
                Scope::Area(area) => Some(Region::around(&board, &self.names, *area)),
                Scope::Parts(parts) => {
                    let mut targets = Vec::new();
                    for name in parts {
                        targets.extend(self.board_items_named(name)?);
                    }
                    Some(Region::of_items(&board, &self.names, &targets))
                }
            };
            match region {
                None => {
                    let input = DrcInput::new(self.engine).map_err(refused)?;
                    let mut netlist = None;
                    if args.identities && schematic && !args.saved {
                        if let Ok(loaded) = crate::core::sync::schematic_for_netlist(self.engine) {
                            parity = Parity::Compared;
                            netlist = Some(std::thread::spawn(move || crate::core::sync::netlist_of_loaded(&loaded)));
                        } else {
                            parity = Parity::NetlistFailed;
                            unmatched_parity = Some(NETLIST_FAILED);
                        }
                    }
                    Run::Board { input, board, items: self.engine.board_items(), netlist, every: args.every }
                }
                Some(region) => {
                    self.prepare_check();
                    Run::Region { input: self.scene_input()?, region }
                }
            }
        };
        let coverage = match &run {
            Run::Erc(_) => CheckCoverage::erc(),
            Run::Region { .. } => CheckCoverage::drc(parity, true),
            Run::Board { .. } => CheckCoverage::drc(parity, args.identities),
        };
        let coverage = if !args.erc && self.engine.stale_pours().next().is_some() { coverage.may_be_stale() } else { coverage };
        let library_checks = match &run {
            Run::Region { .. } => "skipped (area check)".to_owned(),
            _ => library_line(self.engine),
        };
        let identity = args.identities.then(|| super::saved::identity(self.engine));
        let saved = args.saved.then(|| SavedCheck::of(self.engine, args));
        let handles = self.engine.ax_cache.0.handles.get(self.engine.revision(), || super::handles::HandleIndex::build(self.engine));
        let incomplete = self.engine.design().board.as_ref().filter(|_| !args.erc).and_then(|(_, board)| incomplete_check(&board.unread()));
        let design = self.engine.design();
        let note = match args.erc {
            true => design.schematic.as_ref().and_then(|schematic| schematic.kicad11_rules_note()),
            false => design.board.as_ref().and_then(|(_, board)| rules_note(&board.kicad11)),
        };
        Ok(CheckJob { incomplete, note, saved, handles, library_checks: Some(library_checks), unmatched_parity, coverage, identity, run, per_rule, from: args.from, scope: scope_text(&scope, args.erc), scope_args, revision: self.engine.revision(), names: self.names.clone(), slots: self.engine.ax_cache.0.clone(), drafted: self.engine.drafting(), progress: self.engine.interrupt() })
    }

    pub(super) fn scene_input(&self) -> Result<Input, AxError> {
        let board = self.engine.design().board.as_ref().map(|(_, board)| board.clone()).ok_or_else(AxError::no_board)?;
        let template = DrcInput::new(self.engine).map_err(refused)?;
        Ok(Input { revision: self.engine.revision(), template, items: Arc::new(Sought::new(board.clone())), board, names: self.names.clone(), #[cfg(test)] unchecked_walks: false })
    }

    pub fn prepare_check(&self) {
        if self.engine.design().board.is_none() || self.engine.ax_cache.0.scenes.has(self.engine.revision()) {
            return;
        }
        if let Ok(input) = self.scene_input() {
            scene::request(&self.engine.ax_cache.0, input);
        }
    }

    pub fn drc(&self, scope: &Scope, per_rule: usize) -> Result<Report, AxError> {
        let args = match scope {
            Scope::Board => CheckArgs::default(),
            Scope::Area(area) => CheckArgs { area: Some([mm(area.left().into()), mm(area.top().into()), mm(area.right().into()), mm(area.bottom().into())]), ..CheckArgs::default() },
            Scope::Parts(parts) => CheckArgs { parts: parts.clone(), ..CheckArgs::default() },
        };
        Ok(self.check(&CheckArgs { per_rule: Some(per_rule), ..args })?.run())
    }

    pub fn erc(&self, per_rule: usize) -> Result<Report, AxError> {
        Ok(self.check(&CheckArgs { erc: true, per_rule: Some(per_rule), ..CheckArgs::default() })?.run())
    }

    pub fn last_check(&self, check: Checked) -> Option<Arc<Report>> {
        let revision = self.engine.revision();
        self.engine.ax_cache.0.held(self.engine.drafting(), |verdicts| verdicts.last_of(check).lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone().filter(|report| report.revision == revision))
    }

    pub fn listed_check(&self, erc: bool) -> Result<Value, AxError> {
        let (report, lists) = self.check(&CheckArgs { erc, per_rule: Some(usize::MAX), identities: true, ..CheckArgs::default() })?.run_held(true);
        if let Some(unread) = &report.unread {
            return Err(did_not_run(None, unread));
        }
        let mut lists = lists.unwrap_or_default();
        number(&mut lists, &report);
        lists["coverage"] = json!(report.coverage);
        Ok(lists)
    }

    pub fn violation(&self, n: usize, check: Checked) -> Result<Violation, AxError> {
        let (report, fresh) = match self.last_check(check) {
            Some(report) => (report, false),
            None => (Arc::new(self.check(&CheckArgs { erc: check == Checked::Erc, per_rule: Some(usize::MAX), ..CheckArgs::default() })?.run()), true),
        };
        if let Some(unread) = &report.unread {
            return Err(did_not_run(Some("violation"), unread));
        }
        let name = match check {
            Checked::Drc => "DRC",
            Checked::Erc => "ERC",
        };
        match report.spots.get(n.wrapping_sub(1)) {
            Some(spot) => {
                let named = report.rules.iter().find_map(|group| group.violations.iter().find(|violation| violation.n == n).map(|violation| format!(": {}: {}", group.rule, violation.detail)));
                let source = if fresh { format!("a new {name}") } else { format!("the {name} at revision {}", report.revision) };
                Ok(Violation { check, n, sheet: spot.sheet, at: spot.at, frame: spot.frame, said: format!("violation {n} of {source}{}", named.unwrap_or_default()) })
            }
            None => {
                let rules: Vec<String> = report.rules.iter().map(|group| format!("{} {}", group.rule, group.count)).collect();
                let counts = if rules.is_empty() { String::new() } else { format!(": {}", rules.join(", ")) };
                Err(AxError::argument("violation", format!("the {name} found {} violations{counts}", report.spots.len()), match check {
                    Checked::Drc => "run kelvin.drc() first, then pass a number from its violations, from 1 up",
                    Checked::Erc => "run kelvin.erc() first, then pass a number from its violations, from 1 up",
                }))
            }
        }
    }
}

fn mm_area([x1, y1, x2, y2]: [f64; 4]) -> Box2I {
    Box2I::by_corners(V2::new(nm(x1.min(x2)), nm(y1.min(y2))), V2::new(nm(x1.max(x2)), nm(y1.max(y2))))
}

impl CheckJob {
    pub fn run(self) -> Report {
        self.run_held(false).0
    }

    fn run_held(self, listing: bool) -> (Report, Option<Value>) {
        let (slots, drafted, saved) = (self.slots.clone(), self.drafted, self.saved.is_some());
        let (report, lists) = self.evaluate(listing);
        if !saved && report.unread.is_none() {
            *slots.verdicts(drafted).last_of(report.check).lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::new(report.clone()));
        }
        (report, lists)
    }

    pub fn run_aside(self) -> Report {
        self.evaluate(false).0
    }

    fn evaluate(self, listing: bool) -> (Report, Option<Value>) {
        let started = Instant::now();
        let CheckJob { run, incomplete, note, per_rule, from, scope, scope_args, revision, names, slots, drafted, identity, handles, mut unmatched_parity, mut coverage, saved, library_checks, progress } = self;
        if let Some(saved) = saved {
            return (saved.report(), None);
        }
        #[cfg(test)]
        ENGINE_RUNS.set(ENGINE_RUNS.get() + 1);
        let did_not_finish = |check, why| Report { scope: scope.clone(), revision, unread: Some(why), took_ms: Some(started.elapsed().as_millis() as u64), ..Report::of_nothing(check) };
        let (check, found, capped, lists) = match run {
            Run::Board { input, board, items, netlist, every } => {
                let items = Sought::with_map(board.clone(), items);
                let wanted = Wanted { units: EdaUnits::Mm, report_all_track_errors: identity.is_some(), refill: false, parity: netlist.is_some(), every };
                let base = slots.live.take();
                let (pending, made) = (std::sync::Mutex::new(netlist), std::sync::OnceLock::new());
                let netlist = || {
                    made.get_or_init(|| {
                        let job = pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
                        job.and_then(|job| job.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)).ok()).map(Arc::new)
                    })
                    .clone()
                };
                let checked = input.check_after_edit_waiting(base.as_ref(), wanted, progress.as_deref(), &netlist, |context, checker, violations| {
                    let parity = made.get().is_some_and(Option::is_some);
                    let markers = DrcMarkers::new(context, checker, violations, parity);
                    let lists = listing.then(|| drc_lists_json(&markers.lists(RPT_SEVERITY_ERROR | RPT_SEVERITY_WARNING)));
                    (found(&markers, context.board_uuid, parity, &board, &names, &items), capped_codes(checker, context.board.design, &markers), lists)
                });
                drop(base);
                if made.get().is_some_and(Option::is_none) {
                    coverage.parity = Some(Parity::NetlistFailed);
                    unmatched_parity = Some(NETLIST_FAILED);
                }
                let (found, capped, lists) = match checked {
                    Ok(outcome) => {
                        slots.live.keep(outcome.checked);
                        outcome.result
                    }
                    Err(Refused::Rules(text)) => return (did_not_finish(Checked::Drc, DrcRefused::CustomRules(text).to_string()), None),
                    Err(Refused::Cancelled) => return (did_not_finish(Checked::Drc, "the check was stopped before it finished".to_owned()), None),
                };
                (Checked::Drc, found, capped, lists)
            }
            Run::Region { input, region } => {
                let scene = scene::scene(&slots, input);
                if let Some(refused) = &scene.refused {
                    return (did_not_finish(Checked::Drc, refused.clone()), None);
                }
                let found = scene.global.iter().chain(&scene.local).filter(|f| region.keeps(f.position, &f.uuids)).cloned().collect();
                (Checked::Drc, found, HashSet::new(), None)
            }
            Run::Erc(loaded) => {
                let (found, lists) = erc_run(&loaded, listing, progress.as_deref());
                (Checked::Erc, found, HashSet::new(), lists)
            }
        };
        if progress.is_some_and(|progress| progress.is_cancelled()) {
            return (did_not_finish(check, "the check was stopped before it finished".to_owned()), None);
        }
        let mut report = report(check, scope, revision, found, &capped, per_rule, from.map(|from| (from, per_rule)), &names, &handles, identity.is_some(), started);
        report.library_checks = library_checks;
        report.incomplete = incomplete;
        report.note = note;
        report.coverage = Some(coverage);
        let identities = identity.is_some();
        report.project = identity.flatten();
        report.not_checked = unmatched_parity;
        for hint in report.next.iter_mut().filter(|hint| hint.tool == "check" && !hint.args.iter().any(|(name, _)| *name == "box")) {
            let mut args = scope_args.clone();
            args.append(&mut hint.args);
            hint.args = args;
        }
        if !scope_args.is_empty() && check == Checked::Drc {
            report.not_checked = Some("unconnected items, parity and other whole-board rules: kelvin.drc() or a check with no scope runs them");
        }
        if (scope_args.is_empty() || check == Checked::Erc) && !identities {
            let capped = report.rules.iter().filter(|group| group.capped).map(|group| group.rule).collect();
            let totals = Totals { revision, errors: report.errors, warnings: report.warnings, capped };
            let verdicts = slots.verdicts(drafted);
            match check {
                Checked::Drc => verdicts.drc.put(revision, totals),
                Checked::Erc => verdicts.erc.put(revision, totals),
            }
        }
        (report, lists)
    }
}

fn number(lists: &mut Value, report: &Report) {
    let mut numbers: HashMap<(String, u64, u64), VecDeque<usize>> = HashMap::new();
    for group in &report.rules {
        for spot in &group.violations {
            numbers.entry((group.rule.to_owned(), spot.x.to_bits(), spot.y.to_bits())).or_default().push_back(spot.n);
        }
    }
    let unit = match report.check {
        Checked::Drc => mm,
        Checked::Erc => sch_mm,
    };
    for marker in lists["pages"].as_array_mut().into_iter().flatten().filter_map(|page| page["markers"].as_array_mut()).flatten() {
        let text = marker["key"].as_str().unwrap_or_default().to_owned();
        let mut key = text.split('|');
        let rule = key.next().unwrap_or_default().to_owned();
        let mut at = key.map_while(|part| part.parse::<i64>().ok()).map(|iu| unit(iu).to_bits());
        let found = at.next().zip(at.next()).and_then(|(x, y)| numbers.get_mut(&(rule, x, y)).and_then(VecDeque::pop_front));
        if let Some(n) = found {
            marker["n"] = json!(n);
        }
    }
}

const NO_TABLE: &str = "skipped (no library table)";

pub(super) fn library_line_at(settings_dir: Option<&std::path::Path>, project_dir: Option<&std::path::Path>) -> String {
    let mut environment = crate::project::env_vars::Environment::from_process();
    crate::library::tables::add_common_settings(&mut environment, settings_dir);
    if let Some(dir) = project_dir {
        let display = dir.to_string_lossy();
        environment.set("KIPRJMOD", &if cfg!(windows) { display.replace('/', "\\") } else { display.into_owned() });
    }
    let count = |kind| {
        crate::library::tables::configured_rows(kind, settings_dir, project_dir, &environment)
            .iter()
            .filter(|row| !row.disabled)
            .count()
    };
    let (symbols, footprints) = (count(crate::library::LibraryKind::Symbol), count(crate::library::LibraryKind::Footprint));
    if symbols == 0 && footprints == 0 {
        NO_TABLE.to_owned()
    } else {
        format!("ran against {symbols} symbol and {footprints} footprint libraries")
    }
}

pub fn library_line(engine: &Engine) -> String {
    let design = engine.design();
    library_line_at(crate::project::user_settings_dir().as_deref(), Some(&design.dir))
}

fn refused(error: CommandError) -> AxError {
    AxError::new(Fault::Refused, None, error.to_string(), "fix what the check named, then run the check again")
}

fn did_not_run(argument: Option<&'static str>, why: &str) -> AxError {
    AxError::new(Fault::Refused, argument, why.to_owned(), "fix what it names, then run the check again")
}

pub(super) fn collect(context: &ReportContext, checker: &DrcEngine, violations: &[Marked], board: &Board, names: &Names, items: &Sought) -> Vec<Found> {
    found(&DrcMarkers::new(context, checker, violations, false), context.board_uuid, false, board, names, items)
}

fn found(markers: &DrcMarkers, board_uuid: Kiid, parity: bool, board: &Board, names: &Names, items: &Sought) -> Vec<Found> {
    let wanted: Vec<Kiid> = markers.markers.iter().flat_map(|marker| marker.node.items.iter().map(|(uuid, _)| *uuid)).collect();
    items.prime(&wanted);
    markers
        .markers
        .iter()
        .filter(|marker| (parity || marker.page != DrcPage::Parity) && marker.node.severity & (RPT_SEVERITY_ERROR | RPT_SEVERITY_WARNING) != 0)
        .map(|marker| {
            let uuids: Vec<Kiid> = marker.node.items.iter().map(|(uuid, _)| *uuid).filter(|uuid| *uuid != board_uuid).collect();
            let resolved: Vec<Option<ItemId>> = uuids.iter().map(|uuid| item_at(items, uuid, marker.position, board, names)).collect();
            let located: Vec<ItemId> = resolved.iter().flatten().copied().collect();
            Found {
                code: marker.code.settings_key(),
                severity: marker.node.severity,
                position: marker.position,
                sheet: None,
                named: uuids.iter().zip(&resolved).map(|(uuid, item)| item.map_or_else(|| uuid.to_string(), |item| item_name(board, item))).collect(),
                frame: spot_frame(board, names, marker.position, &located),
                detail: marker.node.text.clone(),
                loose: uuids.iter().zip(&resolved).filter(|(_, item)| !matches!(item, Some(ItemId::Footprint(_) | ItemId::Pad { .. }))).map(|(uuid, _)| *uuid).collect(),
                provider: marker.provider(),
                open_net: (marker.code.settings_key() == "unconnected_items").then(|| located.iter().find_map(|item| item.net(board))).flatten().map(|net| board.net_name(net).to_owned()),
                uuids,
            }
        })
        .collect()
}

fn item_at(items: &Sought, uuid: &Kiid, at: V2, board: &Board, names: &Names) -> Option<ItemId> {
    match items.sharing_or_first(uuid) {
        (shared, first) if shared.is_empty() => first,
        (shared, _) => shared.iter().copied().min_by_key(|&item| names.item_box(board, item).map_or(i64::MAX, |bbox| squared_gap(bbox, at))),
    }
}

fn squared_gap(bbox: Box2I, at: V2) -> i64 {
    let gap = |low: i64, high: i64, at: i64| (low - at).max(at - high).max(0);
    let (dx, dy) = (gap(i64::from(bbox.left()), i64::from(bbox.right()), i64::from(at.x)), gap(i64::from(bbox.top()), i64::from(bbox.bottom()), i64::from(at.y)));
    dx * dx + dy * dy
}

pub(super) fn reach_needed(checker: &DrcEngine, board: &crate::pcb::expr::ExprBoard, max_clearance: i32) -> i32 {
    let worst = |ty| checker.query_worst_constraint(ty, false).map_or(0, |constraint| constraint.value.min());
    max_clearance.max(worst(DrcConstraintType::SilkClearance)).max(worst(DrcConstraintType::CourtyardClearance)).max(board.design.silk_clearance)
}

fn capped_codes(checker: &DrcEngine, design: &BoardDesignSettings, markers: &DrcMarkers) -> HashSet<&'static str> {
    DrcCode::all()
        .iter().copied()
        .filter(|&code| !design.ignore(code) && checker.is_error_limit_exceeded(code) && markers.markers.iter().any(|marker| marker.code == code))
        .map(DrcCode::settings_key)
        .collect()
}

fn spot_frame(board: &Board, names: &Names, at: V2, items: &[ItemId]) -> Box2I {
    let mut frame = Box2I::by_corners(at, at);
    for &item in items {
        if let Some(bbox) = names.item_box(board, item) {
            frame.merge(&bbox);
        }
    }
    frame.intersect(&Box2I::by_corners(V2::new(at.x - FRAME_REACH_NM, at.y - FRAME_REACH_NM), V2::new(at.x + FRAME_REACH_NM, at.y + FRAME_REACH_NM)))
}

fn erc_run(loaded: &LoadedSchematic, listing: bool, progress: Option<&ProgressReporter>) -> (Vec<Found>, Option<Value>) {
    let found = run_erc(loaded, progress, false, |netlist, settings, markers| {
        let listed = ErcMarkers::new(netlist, settings, markers, Units::Mm);
        let lists = listing.then(|| erc_lists_json(&listed.lists(RPT_SEVERITY_ERROR | RPT_SEVERITY_WARNING)));
        let schematic = &netlist.loaded.schematic;
        let sheet_of = |path: &str| schematic.hierarchy.iter().position(|sheet| sheet.path.as_string() == path);
        let found = listed
            .markers
            .iter()
            .filter(|marker| marker.node.severity & (RPT_SEVERITY_ERROR | RPT_SEVERITY_WARNING) != 0)
            .map(|marker| {
                let items: Vec<Kiid> = marker.node.items.iter().map(|(uuid, _)| *uuid).collect();
                Found {
                    uuids: items.clone(),
                    loose: items.iter().copied().filter(|&uuid| !sch_is_part_or_pin(schematic, uuid)).collect(),
                    code: marker.code.key(),
                    severity: marker.node.severity,
                    position: marker.position,
                    sheet: sheet_of(&marker.sheet),
                    named: items.iter().map(|&uuid| sch_name(schematic, uuid)).collect(),
                    frame: Box2I::by_corners(marker.position, marker.position),
                    detail: marker.node.text.clone(),
                    open_net: None,
                    provider: crate::pcb::drc::report::NO_PROVIDER,
                }
            })
            .collect::<Vec<_>>();
        (found, lists)
    });
    found.unwrap_or_default()
}

fn scope_text(scope: &Scope, erc: bool) -> String {
    match scope {
        _ if erc => "schematic".to_owned(),
        Scope::Board => "board".to_owned(),
        Scope::Area(area) => format!("box {},{},{},{} mm", mm(area.left().into()), mm(area.top().into()), mm(area.right().into()), mm(area.bottom().into())),
        Scope::Parts(parts) => format!("parts {}", parts.join(",")),
    }
}

#[allow(clippy::too_many_arguments)]
fn report(check: Checked, scope: String, revision: u64, mut found: Vec<Found>, capped: &HashSet<&'static str>, per_rule: usize, page: Option<(usize, usize)>, names: &Names, handles: &super::handles::HandleIndex, identities: bool, started: Instant) -> Report {
    let count = |severity: i32| found.iter().filter(|f| f.severity & severity != 0).count();
    let (errors, warnings) = (count(RPT_SEVERITY_ERROR), count(RPT_SEVERITY_WARNING));
    let mut codes: Vec<(&'static str, i32, usize)> = Vec::new();
    for f in &found {
        let severity = if f.severity & RPT_SEVERITY_ERROR != 0 { RPT_SEVERITY_ERROR } else { RPT_SEVERITY_WARNING };
        match codes.iter_mut().find(|(code, s, _)| *code == f.code && *s == severity) {
            Some(entry) => entry.2 += 1,
            None => codes.push((f.code, severity, 1)),
        }
    }
    codes.sort_by(|a, b| b.1.cmp(&a.1).then(about_libraries(a.0).cmp(&about_libraries(b.0))).then(b.2.cmp(&a.2)).then(a.0.cmp(b.0)));
    found.sort_by_key(|f| codes.iter().position(|(code, s, _)| *code == f.code && f.severity & *s != 0).unwrap_or(usize::MAX));
    let mut spots = Vec::with_capacity(found.len());
    let mut rules: Vec<RuleGroup> = codes
        .iter()
        .map(|&(code, severity, count)| RuleGroup {
            rule: code,
            severity: if severity == RPT_SEVERITY_ERROR { "error" } else { "warning" },
            count,
            capped: capped.contains(code),
            hint: rule_hint(check, code),
            violations: Vec::new(),
        })
        .collect();
    let mut first_capped = None;
    for f in found {
        if capped.contains(f.code) && first_capped.is_none() {
            first_capped = Some(f.position);
        }
        spots.push(Spotted { sheet: f.sheet, at: f.position, frame: f.frame });
        let group = rules.iter_mut().find(|group| group.rule == f.code && (group.severity == "error") == (f.severity & RPT_SEVERITY_ERROR != 0)).expect("every finding has its rule");
        if group.violations.len() >= page.map_or(per_rule, |_| usize::MAX) {
            continue;
        }
        let (x, y) = match check {
            Checked::Drc => (mm(f.position.x.into()), mm(f.position.y.into())),
            Checked::Erc => (sch_mm(f.position.x.into()), sch_mm(f.position.y.into())),
        };
        let sheet = f.sheet.map(|k| names.sheet(k).to_owned());
        let detail = f.detail.strip_prefix("Warning: ").or_else(|| f.detail.strip_prefix("Error: ")).unwrap_or(&f.detail).to_owned();
        group.violations.push(Spot { n: spots.len(), x, y, sheet, items: f.named.join(", "), ids: f.loose.iter().map(|uuid| super::handles::handle_in(handles, *uuid)).collect::<Vec<_>>().join(" "), uuids: if identities { f.uuids.iter().map(ToString::to_string).collect() } else { Vec::new() }, open_net: f.open_net.filter(|_| identities), detail });
    }
    let mut next_from = None;
    if let Some((from, size)) = page {
        let total = spots.len();
        let (mut skipped, mut taken) = (0, 0);
        for group in &mut rules {
            let violations = std::mem::take(&mut group.violations);
            let mut kept = Vec::new();
            for spot in violations {
                if skipped < from {
                    skipped += 1;
                    continue;
                }
                if taken >= size {
                    break;
                }
                taken += 1;
                kept.push(spot);
            }
            group.violations = kept;
        }
        rules.retain(|group| !group.violations.is_empty());
        next_from = (from + taken < total).then_some(from + taken);
    }
    let mut next = Vec::new();
    if page.is_none_or(|(from, _)| from == 0) {
        if let Some(first) = rules.first().and_then(|group| group.violations.first()) {
            next.push(Hint::new("render", "look at the first violation").arg("violation", first.n));
        }
    }
    if let Some((_, size)) = page {
        if let Some(next_from) = next_from {
            next.push(Hint::new("check", "the next violations").arg("from", next_from).arg("per_rule", size));
        }
    } else if rules.iter().any(|group| group.count > group.violations.len()) {
        next.push(Hint::new("check", "list more of each rule").arg("per_rule", json!(per_rule.max(5) * 4)));
    }
    if let Some(at) = first_capped {
        let (x, y) = (mm(at.x.into()), mm(at.y.into()));
        let span = CAPPED_SPAN_MM;
        next.push(Hint::new("check", "KiCad stops a rule at 199 (499 for clearance and unconnected items); a box check counts past the limit, here around the first capped violation").arg("box", json!([x - span, y - span, x + span, y + span])));
    }
    Report { check, scope, coverage: None, revision, errors, warnings, rules_changed: Vec::new(), rule_diff: None, project: None, not_checked: None, library_checks: None, unread: None, incomplete: None, note: None, took_ms: Some(started.elapsed().as_millis() as u64), next_from, rules, spots, next }
}

pub fn about_libraries(code: &str) -> bool {
    matches!(code, "lib_footprint_issues" | "lib_footprint_mismatch" | "lib_symbol_issues" | "lib_symbol_mismatch" | "footprint_link_issues")
}

pub fn rule_hint(check: Checked, code: &str) -> &'static str {
    match (check, code) {
        (Checked::Drc, "clearance" | "hole_clearance" | "shorting_items" | "tracks_crossing") => "move one item away or reroute the track; a find near the spot lists what is close",
        (Checked::Drc, "courtyards_overlap" | "pth_inside_courtyard" | "npth_inside_courtyard") => "move one of the parts apart with the item.move command; a find near the part lists its neighbours",
        (Checked::Drc, "unconnected_items") => "check the open endpoints with kelvin.board.opens() before routing",
        (Checked::Drc, "copper_edge_clearance" | "silk_edge_clearance") => "move the item away from the board edge",
        (Checked::Drc, "silk_overlap" | "silk_over_copper" | "text_height" | "text_thickness") => "move or resize the silkscreen text, or lower the rule to a warning",
        (Checked::Drc, "track_width" | "annular_width" | "via_diameter" | "drill_out_of_range" | "connection_width") => "change the size with the item.set command, or in the net class",
        (Checked::Drc, "starved_thermal") => "add copper to the thermal spokes or connect the pad solidly",
        (Checked::Drc, "track_dangling" | "via_dangling") => "delete the stub or finish the connection",
        (Checked::Drc, "lib_footprint_mismatch" | "lib_footprint_issues") => "update the footprint from its library, or exclude the marker",
        (Checked::Erc, "pin_not_connected") => "wire the pin or place a no-connect flag on it",
        (Checked::Erc, "pin_not_driven") => "trace the input net to its intended driver and check the wiring and pin types",
        (Checked::Erc, "power_pin_not_driven") => "check the supply connection and power output pin. Use PWR_FLAG only for a verified supply with no power output pin",
        (Checked::Erc, "pin_to_pin" | "label_dangling" | "wire_dangling") => "inspect the items; fix the wiring or the pin types",
        _ => "inspect the items named; render the violation to see it",
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Measurement {
    pub source: &'static str,
    session_revision: u64,
    unsaved_session_edits: bool,
    files_changed_on_disk: bool,
}

impl Measurement {
    pub fn of(engine: &Engine) -> Self {
        Self {
            source: "session",
            session_revision: engine.revision(),
            unsaved_session_edits: !engine.modified().is_empty() || engine.settings_modified(),
            files_changed_on_disk: !engine.disk_changes().is_empty(),
        }
    }
}
