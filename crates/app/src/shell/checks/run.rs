// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_drc.cpp and eeschema/dialogs/dialog_erc.cpp for the checks panel:
// a run with its progress and cancel (OnRunDRCClick, OnRunERCClick, OnCancelClick), the severity filter
// (OnSeverity, getSeverities), the selection of a marker (OnDRCItemSelected, OnERCItemSelected) and
// RC_TREE_MODEL::PrevMarker and NextMarker of common/rc_item.cpp.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use kelvin_engine::kiid::Kiid;
use kelvin_engine::core::checks::{DrcInput, DrcRefused, erc_input, run_erc};
use kelvin_engine::core::Stamp;
use kelvin_engine::geom::V2;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::jobs::{RPT_SEVERITY_ERROR, RPT_SEVERITY_EXCLUSION, RPT_SEVERITY_WARNING};
use kelvin_engine::libeval::units::EdaUnits;
use kelvin_engine::pcb::drc::incremental::{Checked, Refused, Wanted};
use kelvin_engine::pcb::drc::marker_list::{DrcMarker, DrcMarkers, DrcPage};
use kelvin_engine::pcb::drc::provider::RunOptions;
use kelvin_engine::pcb::drc::run::phase_count;
use kelvin_engine::pcb::zone_fill::REFILL_PHASES;
use kelvin_engine::progress_reporter::ProgressReporter;
use kelvin_engine::settings::eeschema_settings::new_eeschema_settings;
use kelvin_engine::settings::pcbnew_settings::new_pcbnew_settings;
use kelvin_engine::rc_tree::{MarkerNode, TREE_LIMIT, next_marker, prev_marker};
use kelvin_engine::sch::erc::describe::Units as ErcUnits;
use kelvin_engine::sch::erc::marker_list::ErcMarkers;
use kelvin_render::sch::ScreenMarker;
use rune::{Tx, Waker};

use super::super::model::{Place, Severity, Units, Violation};
use super::super::{BOARD, MARKER_REACH_NM, SCH_IU_NM, State, View};
use super::edit::CommentEdit;
use super::row_key;
use crate::dialogs::save_app_settings;
use crate::theme::motion;

const HEADLESS_WAIT: f64 = 0.25;
pub(super) const PROGRESS_REPAINT: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Checker {
    Electrical,
    Design,
}

impl Checker {
    pub fn short(self) -> &'static str {
        match self {
            Checker::Electrical => "ERC",
            Checker::Design => "DRC",
        }
    }

    fn index(self) -> usize {
        match self {
            Checker::Electrical => 0,
            Checker::Design => 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    Violations,
    Unconnected,
    Parity,
    Ignored,
}

impl Section {
    pub fn full_title(self) -> &'static str {
        match self {
            Section::Violations => "Violations",
            Section::Unconnected => "Unconnected items",
            Section::Parity => "Schematic parity",
            Section::Ignored => "Ignored tests",
        }
    }

    fn of_page(page: DrcPage) -> Section {
        match page {
            DrcPage::Violations => Section::Violations,
            DrcPage::Unconnected => Section::Unconnected,
            DrcPage::Parity => Section::Parity,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Marker(u32),
    Group { first: u32, count: u32 },
    Page { section: Section, count: u32 },
    CauseHeading { first: usize, count: u32 },
    Cause(usize),
    Ignored(usize),
}

pub(super) fn grouped(ids: &[u32], violations: &[Violation]) -> Vec<Row> {
    let by_id: HashMap<u32, &Violation> = violations.iter().map(|v| (v.id, v)).collect();
    let listed: Vec<&Violation> = ids.iter().filter_map(|id| by_id.get(id).copied()).collect();
    let mut rows = Vec::new();
    let mut start = 0;
    while start < listed.len() {
        let rule = &listed[start].rule;
        let end = listed[start..].iter().position(|v| &v.rule != rule).map_or(listed.len(), |n| start + n);
        let run = &listed[start..end];
        if run.len() > 1 {
            rows.push(Row::Group { first: run[0].id, count: run.len() as u32 });
        }
        rows.extend(run.iter().map(|v| Row::Marker(v.id)));
        start = end;
    }
    rows
}

pub(super) fn without_severity(message: &str) -> &str {
    ["Excluded warning: ", "Excluded error: ", "Warning: ", "Error: "].iter().find_map(|prefix| message.strip_prefix(prefix)).unwrap_or(message)
}

pub struct Finished<T> {
    pub markers: T,
    pub seconds: f64,
    pub cancelled: bool,
}

struct CheckFailure {
    text: String,
    rules: bool,
}

pub struct Problem {
    pub checker: Checker,
    pub text: String,
    pub rules: bool,
}

enum Outcome {
    Design(Finished<DrcMarkers>, Option<(Board, Vec<Kiid>)>, Stamp, u64, Option<Checked>),
    Electrical(Finished<ErcMarkers>, Vec<Option<ScreenMarker>>),
    Failed(CheckFailure),
}

pub struct Running {
    pub checker: Checker,
    pub progress: Arc<ProgressReporter>,
    result: Receiver<Result<Outcome, String>>,
    pub(super) started: f64,
    pub phases: u64,
    pub busy: bool,
    of: Option<(Stamp, u64)>,
}

pub struct Checks {
    pub shown: Checker,
    pub datasheets: Box<super::datasheets::Datasheets>,
    pub signals: Box<super::signals::Signals>,
    pub old_files: Box<super::old_files::OldFilesTab>,
    pub running: Option<Running>,
    pub(in crate::shell) fill: Option<super::super::zone_fill::Run>,
    pub(in crate::shell) after_edit: Box<super::after_edit::AfterEdit>,
    pub drc: Option<Finished<DrcMarkers>>,
    pub erc: Option<Finished<ErcMarkers>>,
    severities: [i32; 2],
    pages: [Section; 2],
    pub refill_zones: bool,
    pub test_footprints: bool,
    pub rows: Vec<Row>,
    pub more_open: bool,
    pub done_at: f64,
    pub ran_at: Box<Option<u64>>,
    pub(super) updated_after_edit: bool,
    ran_for: [Option<Stamp>; 2],
    pub(super) followed: Option<(u32, String)>,
    pub released: Option<String>,
    scroll_to: Option<u32>,
    pub(super) erc_drawn: Vec<Option<ScreenMarker>>,
    pub(super) deleted: Option<Box<super::edit::Deleted>>,
    pub comment: Option<CommentEdit>,
    pub inspection: Option<super::inspect::Inspection>,
    pub library: Box<super::library::LibraryRepair>,
    pub(super) save_asked: bool,
    pub(super) saving: Vec<Receiver<super::edit::SavedReport>>,
    pub picked: Vec<u32>,
    pub problem: Option<Problem>,
    pub(super) for_the_host: bool,
    ids: HashMap<(Checker, String, u32), u32>,
    listed: [Vec<u32>; 2],
    next_id: u32,
}

impl Default for Checks {
    fn default() -> Checks {
        Checks {
            shown: Checker::Electrical,
            datasheets: Default::default(),
            signals: Default::default(), old_files: Default::default(),
            running: None,
            fill: None,
            after_edit: Default::default(),
            drc: None,
            erc: None,
            severities: [RPT_SEVERITY_ERROR | RPT_SEVERITY_WARNING; 2],
            pages: [Section::Violations; 2],
            refill_zones: true,
            test_footprints: false,
            rows: Vec::new(),
            more_open: false,
            done_at: 0.0,
            ran_at: Box::new(None),
            updated_after_edit: false,
            ran_for: [None, None],
            followed: None,
            released: None,
            scroll_to: None,
            erc_drawn: Vec::new(),
            deleted: None,
            comment: None,
            inspection: None,
            library: Default::default(),
            save_asked: false,
            saving: Vec::new(),
            picked: Vec::new(),
            problem: None,
            for_the_host: false,
            ids: HashMap::new(),
            listed: Default::default(),
            next_id: 1,
        }
    }
}

impl Checks {
    pub(in crate::shell) fn cleared(&self) -> Checks {
        Checks { severities: self.severities, pages: self.pages, refill_zones: self.refill_zones, test_footprints: self.test_footprints, next_id: self.next_id, ..Checks::default() }
    }

    pub(super) fn list_ids(&mut self, checker: Checker) {
        let keys: Vec<&str> = match checker {
            Checker::Electrical => self.erc.iter().flat_map(|f| f.markers.markers.iter().map(|m| m.node.key.as_str())).collect(),
            Checker::Design => self.drc.iter().flat_map(|f| f.markers.markers.iter().map(|m| m.node.key.as_str())).collect(),
        };
        let mut seen: HashMap<&str, u32> = HashMap::new();
        let mut listed = Vec::with_capacity(keys.len());
        for key in keys {
            let nth = seen.entry(key).or_insert(0);
            let id = *self.ids.entry((checker, key.to_owned(), *nth)).or_insert_with(|| {
                self.next_id += 1;
                self.next_id - 1
            });
            *nth += 1;
            listed.push(id);
        }
        self.listed[checker.index()] = listed;
    }

    pub(super) fn id_at(&self, checker: Checker, index: usize) -> Option<u32> {
        self.listed[checker.index()].get(index).copied()
    }

    pub(super) fn index_of(&self, checker: Checker, id: u32) -> Option<usize> {
        self.listed[checker.index()].iter().position(|&held| held == id)
    }

    pub fn severities(&self) -> i32 {
        self.severities[self.shown.index()]
    }

    pub fn page(&self) -> Section {
        self.pages[self.shown.index()]
    }

    pub(super) fn ran_for(&self, checker: Checker) -> Option<&Stamp> {
        self.ran_for[checker.index()].as_ref()
    }

    pub(super) fn set_ran_for(&mut self, checker: Checker, stamp: Option<Stamp>) {
        self.ran_for[checker.index()] = stamp;
    }

    pub fn stale(&self, revision: u64) -> bool {
        (*self.ran_at).is_some_and(|ran| ran != revision)
    }

    pub fn out_of_date(&self, now: &Stamp) -> bool {
        self.ran_for[self.shown.index()].as_ref().is_some_and(|ran| ran != now)
    }

    pub fn updated_after_edit(&self) -> bool {
        self.updated_after_edit
    }

    pub fn never_ran(&self) -> bool {
        self.ran_at.is_none()
    }

    pub fn ran(&self) -> bool {
        match self.shown {
            Checker::Electrical => self.erc.is_some(),
            Checker::Design => self.drc.is_some(),
        }
    }

    pub fn finished(&self) -> Option<(f64, bool)> {
        match self.shown {
            Checker::Electrical => self.erc.as_ref().map(|f| (f.seconds, f.cancelled)),
            Checker::Design => self.drc.as_ref().map(|f| (f.seconds, f.cancelled)),
        }
    }

    pub fn badges(&self) -> Option<[(usize, bool); 3]> {
        match self.shown {
            Checker::Electrical => self.erc.as_ref().map(|f| {
                let m = &f.markers;
                [(m.errors, false), (m.warnings, false), (m.exclusions, false)]
            }),
            Checker::Design => self.drc.as_ref().map(|f| {
                let m = &f.markers;
                [(m.errors, m.errors_overflowed), (m.warnings, m.warnings_overflowed), (m.exclusions, false)]
            }),
        }
    }

    pub fn page_counts(&self) -> Option<[(usize, bool); 3]> {
        match self.shown {
            Checker::Electrical => self.badges(),
            Checker::Design => {
                let finished = self.drc.as_ref()?;
                let parity = self.page() == Section::Parity;
                let listed = |marker: &&DrcMarker| (marker.page == DrcPage::Parity) == parity && (!parity || finished.markers.footprint_tests_run);
                let count = |severity: i32| finished.markers.markers.iter().filter(listed).filter(|marker| marker.node.severity & severity > 0).count();
                Some([
                    (count(RPT_SEVERITY_ERROR), !parity && finished.markers.errors_overflowed),
                    (count(RPT_SEVERITY_WARNING), !parity && finished.markers.warnings_overflowed),
                    (count(RPT_SEVERITY_EXCLUSION), false),
                ])
            }
        }
    }

    pub fn ignored(&self) -> Vec<&str> {
        match self.shown {
            Checker::Electrical => self.erc.iter().flat_map(|f| &f.markers.ignored).map(|(_, text)| text.as_str()).collect(),
            Checker::Design => self.drc.iter().flat_map(|f| &f.markers.ignored).map(|(_, text)| text.as_str()).collect(),
        }
    }

    pub fn node(&self, id: u32) -> Option<&MarkerNode> {
        let index = self.index_of(self.shown, id)?;
        match self.shown {
            Checker::Electrical => self.erc.as_ref()?.markers.markers.get(index).map(|m| &m.node),
            Checker::Design => self.drc.as_ref()?.markers.markers.get(index).map(|m| &m.node),
        }
    }

    pub(super) fn sections(&self) -> Vec<(Section, Vec<u32>)> {
        let severities = self.severities();
        let shown = |node: &MarkerNode| node.severity & severities != 0;
        match self.shown {
            Checker::Electrical => {
                let ids = self
                    .erc
                    .iter()
                    .flat_map(|f| f.markers.markers.iter().enumerate())
                    .filter(|(_, m)| shown(&m.node))
                    .filter_map(|(i, _)| self.id_at(Checker::Electrical, i));
                vec![(Section::Violations, ids.take(TREE_LIMIT).collect())]
            }
            Checker::Design => DrcPage::ALL
                .into_iter()
                .map(|page| {
                    let markers = self.drc.iter().flat_map(|f| f.markers.markers.iter().enumerate());
                    let ids = markers.filter(|(_, m)| m.page == page && shown(&m.node)).filter_map(|(i, _)| self.id_at(Checker::Design, i));
                    (Section::of_page(page), ids.take(TREE_LIMIT).collect())
                })
                .collect(),
        }
    }

    pub fn hides_markers(&self) -> bool {
        let (severities, page) = (self.severities(), self.page());
        let hidden = |node: &MarkerNode| node.severity & severities == 0;
        match self.shown {
            Checker::Electrical => page == Section::Violations && self.erc.iter().flat_map(|f| &f.markers.markers).any(|m| hidden(&m.node)),
            Checker::Design => {
                let pages: &[Section] = if page == Section::Violations { &[Section::Violations, Section::Unconnected] } else { &[page] };
                self.drc.iter().flat_map(|f| &f.markers.markers).any(|m| pages.contains(&Section::of_page(m.page)) && hidden(&m.node))
            }
        }
    }

    pub(super) fn page_ids(&self) -> Vec<u32> {
        let page = self.page();
        let pages: &[Section] = match (self.shown, page) {
            (Checker::Design, Section::Violations) => &[Section::Violations, Section::Unconnected],
            _ => &[page],
        };
        let sections = self.sections();
        pages.iter().flat_map(|section| sections.iter().find(|(held, _)| held == section).map_or_else(Vec::new, |(_, ids)| ids.clone())).collect()
    }
}

fn severity_of(node: &MarkerNode) -> Severity {
    match node.severity {
        RPT_SEVERITY_EXCLUSION => Severity::Exclusion,
        RPT_SEVERITY_WARNING => Severity::Warning,
        _ => Severity::Error,
    }
}

fn violation(id: u32, node: &MarkerNode, rule: &str, place: Place, at: V2, sheets: Vec<String>) -> Violation {
    Violation {
        id,
        severity: severity_of(node),
        rule: rule.to_owned(),
        message: node.text.clone(),
        items: node.items.iter().map(|(_, text)| text.clone()).collect(),
        ids: node.items.iter().map(|&(id, _)| id).collect(),
        place,
        at,
        sheets,
    }
}

fn spawn(name: &str, waker: Option<Waker>, check: impl FnOnce() -> Result<Outcome, String> + Send + 'static) -> Receiver<Result<Outcome, String>> {
    let (send, result) = channel();
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let _ = send.send(check());
            if let Some(waker) = waker {
                waker();
            }
        })
        .expect("the check thread starts");
    result
}

impl State {
    pub(super) fn report_units(&self) -> (EdaUnits, ErcUnits) {
        match self.doc.cursor.units {
            Units::Mm => (EdaUnits::Mm, ErcUnits::Mm),
            Units::Mil => (EdaUnits::Mils, ErcUnits::Mils),
            Units::Inch => (EdaUnits::Inch, ErcUnits::Inch),
        }
    }

    fn start_check(&mut self, checker: Checker, progress: Arc<ProgressReporter>, result: Receiver<Result<Outcome, String>>, phases: u64) {
        self.forget_deleted_marker();
        let followed = if self.checks.shown == checker { self.followed_finding() } else { None };
        self.show_checker(checker);
        self.checks.library.deselect();
        self.checks.followed = followed;
        self.checks.released = None;
        self.checks.inspection = None;
        self.checks.problem = None;
        let of = self.engine.as_ref().map(|engine| (engine.stamp(), self.engine_nonce));
        self.checks.running = Some(Running { checker, progress, result, started: self.ui.now, phases, busy: false, of });
        self.checks.comment = None;
        if self.checks.for_the_host {
            return;
        }
        self.set_view(match checker {
            Checker::Electrical => View::Schematic,
            Checker::Design => View::Board,
        });
        super::super::dock::open_checks(self, super::super::dock::via_of(self));
    }

    pub(super) fn followed_finding(&self) -> Option<(u32, String)> {
        let id = self.ui.selected_violation?;
        let violation = self.doc.violations.iter().find(|v| v.id == id)?;
        Some((id, super::panel::describe(self, violation)))
    }

    pub(super) fn announce_cleared(&mut self, followed: Option<(u32, String)>) {
        let Some((id, what)) = followed else { return };
        if self.doc.violations.iter().any(|v| v.id == id) {
            return;
        }
        let sentence = format!("{what} is no longer reported.");
        if !self.ui.checks_open {
            self.say(super::super::feedback::Kind::Info, "Finding cleared", sentence.clone());
        }
        self.checks.released = Some(sentence);
    }

    pub(in crate::shell) fn checks_out_of_date(&self) -> bool {
        self.engine.as_ref().is_some_and(|engine| self.checks.out_of_date(&engine.stamp()))
    }

    pub(in crate::shell) fn run_erc(&mut self) {
        super::datasheets::close(self);
        super::signals::close(self);
        super::old_files::close(self);
        if self.checks.running.is_some() {
            return;
        }
        let Some(Ok(loaded)) = self.engine.as_ref().map(erc_input) else {
            self.say(super::super::feedback::Kind::Refusal { near: None }, "No schematic", "The electrical rules check needs a schematic.");
            return;
        };
        let units = self.report_units().1;
        let show_all_errors = self.ui.eeschema.erc_show_all_errors;
        let progress = Arc::new(ProgressReporter::new(0));
        let reporter = progress.clone();
        let result = spawn("kelvin-erc", self.waker.clone(), move || {
            let started = Instant::now();
            let (markers, shown) = run_erc(&loaded, Some(&reporter), show_all_errors, |netlist, settings, markers| {
                (ErcMarkers::new(netlist, settings, markers, units), markers.iter().map(|marker| ScreenMarker::new(marker, settings)).collect())
            })
            .map_err(|error| error.to_string())?;
            let seconds = started.elapsed().as_secs_f64();
            Ok(Outcome::Electrical(Finished { markers, seconds, cancelled: reporter.is_cancelled() }, shown))
        });
        self.start_check(Checker::Electrical, progress, result, 0);
    }

    pub(in crate::shell) fn run_drc(&mut self) {
        super::datasheets::close(self);
        super::signals::close(self);
        super::old_files::close(self);
        if self.checks.running.is_some() {
            return;
        }
        let refill = self.checks.refill_zones;
        let Some((of, revision, Ok(mut input))) = self.engine.as_ref().map(|engine| (engine.stamp(), engine.revision(), DrcInput::new(engine))) else {
            self.say(super::super::feedback::Kind::Refusal { near: None }, "No board", "The design rules check needs a board.");
            return;
        };
        let mut options = RunOptions {
            units: self.report_units().0,
            report_all_track_errors: self.ui.pcbnew.drc_report_all_track_errors,
            test_footprints: self.checks.test_footprints,
        };
        if options.test_footprints {
            let refused = self.engine.as_ref().filter(|engine| engine.design().schematic.is_some()).and_then(|engine| input.use_open_schematic(engine).err());
            if let Some(error) = refused {
                self.say(super::super::feedback::Kind::Refusal { near: None }, "Parity not tested", error.to_string());
                options.test_footprints = false;
            }
        }
        let phases = phase_count() + if refill { REFILL_PHASES } else { 0 };
        let progress = Arc::new(ProgressReporter::new(phases));
        let reporter = progress.clone();
        self.checks.after_edit.forget();
        let wanted = Wanted { units: options.units, report_all_track_errors: options.report_all_track_errors, refill, parity: false, every: false };
        let fit = self.engine.as_ref().and_then(|engine| super::fit::prepare(engine, self.doc.cursor.units));
        let result = spawn("kelvin-drc", self.waker.clone(), move || {
            let started = Instant::now();
            let with_fit = |mut markers| {
                if !reporter.is_cancelled() && let Some(add) = fit {
                    add(&mut markers);
                }
                markers
            };
            if !options.test_footprints {
                return match input.check_after_edit(None, wanted, Some(&reporter), |context, engine, violations| DrcMarkers::new(context, engine, violations, false)) {
                    Ok(outcome) => {
                        let finished = Finished { markers: with_fit(outcome.result), seconds: started.elapsed().as_secs_f64(), cancelled: reporter.is_cancelled() };
                        Ok(Outcome::Design(finished, outcome.filled.map(|(board, report)| (board, report.refused)), of, revision, outcome.checked))
                    }
                    Err(Refused::Rules(text)) => Ok(Outcome::Failed(CheckFailure { text: DrcRefused::CustomRules(text).to_string(), rules: true })),
                    Err(Refused::Cancelled) => Err("The check was cancelled.".into()),
                };
            }
            let filled = if refill { input.refill_zones(&reporter) } else { None };
            let markers = match input.run(options, Some(&reporter), DrcMarkers::new) {
                Ok(markers) => with_fit(markers),
                Err(refused) => return Ok(Outcome::Failed(CheckFailure { text: refused.to_string(), rules: matches!(refused, DrcRefused::CustomRules(_)) })),
            };
            let seconds = started.elapsed().as_secs_f64();
            Ok(Outcome::Design(Finished { markers, seconds, cancelled: reporter.is_cancelled() }, filled, of, revision, None))
        });
        self.start_check(Checker::Design, progress, result, phases.max(0) as u64);
    }

    pub(in crate::shell) fn list_injected_markers(&mut self, injected: Vec<kelvin_engine::pcb::marker::PcbMarker>) {
        use kelvin_engine::pcb::drc::report::{MarkerLayer, Violation as DrcViolation};
        let units = self.report_units().0;
        let Some(engine) = self.engine.as_ref() else { return };
        let violations: Vec<DrcViolation> = injected
            .into_iter()
            .map(|marker| {
                let mut violation = DrcViolation::new(marker.code, marker.items, marker.position, MarkerLayer::Board(kelvin_engine::pcb::layer::PcbLayerId(marker.layer)));
                violation.message = marker.message;
                violation
            })
            .collect();
        let items: Vec<_> = violations.iter().flat_map(|violation| violation.items.iter().copied()).collect();
        let mut described = DrcInput::new(engine).map(|input| input.item_texts(units, &items)).unwrap_or_default().into_iter();
        let texts: Vec<Vec<String>> = violations.iter().map(|violation| described.by_ref().take(violation.items.len()).collect()).collect();
        let finished = self.checks.drc.get_or_insert_with(|| Finished { markers: DrcMarkers::empty(), seconds: 0.0, cancelled: false });
        for (violation, texts) in violations.iter().zip(&texts) {
            finished.markers.inject(violation, texts);
        }
        self.sync_checks();
        self.show_markers();
    }

    pub(in crate::shell) fn toggle_show_all_errors(&mut self) {
        self.ui.eeschema.erc_show_all_errors ^= true;
        save_app_settings(new_eeschema_settings, &self.ui.eeschema);
    }

    pub(in crate::shell) fn toggle_erc_crossprobe(&mut self) {
        self.ui.eeschema.erc_crossprobe ^= true;
        save_app_settings(new_eeschema_settings, &self.ui.eeschema);
    }

    pub(in crate::shell) fn toggle_erc_scroll_on_crossprobe(&mut self) {
        self.ui.eeschema.erc_scroll_on_crossprobe ^= true;
        save_app_settings(new_eeschema_settings, &self.ui.eeschema);
    }

    pub(in crate::shell) fn toggle_report_all_track_errors(&mut self) {
        self.ui.pcbnew.drc_report_all_track_errors ^= true;
        save_app_settings(new_pcbnew_settings, &self.ui.pcbnew);
    }

    pub(in crate::shell) fn cancel_check(&mut self) {
        if let Some(running) = &self.checks.running {
            running.progress.cancel();
        }
        self.cancel_zone_fill();
    }

    pub(in crate::shell) fn take_check(&mut self, tx: &mut Tx) -> bool {
        if let Some(id) = self.checks.scroll_to.take() {
            tx.scroll_into_view(row_key(id));
        }
        self.ask_report(tx);
        self.take_saved_reports(tx);
        let engine_busy = self.away.is_some() || self.engine.as_ref().is_some_and(|engine| engine.drafting());
        let Some(running) = &mut self.checks.running else { return false };
        if engine_busy {
            tx.wake_after(PROGRESS_REPAINT);
            return true;
        }
        if !running.busy {
            if self.ui.now < running.started + motion::BUSY_AFTER {
                tx.wake_at(running.started + motion::BUSY_AFTER);
            } else {
                running.busy = true;
                tx.animated();
            }
        }
        let received = match (rune::is_headless(), self.ui.now >= running.started + HEADLESS_WAIT) {
            (true, false) => {
                tx.wake_after(PROGRESS_REPAINT);
                return true;
            }
            (true, true) => running.result.recv().map_err(|_| TryRecvError::Disconnected),
            (false, _) => running.result.try_recv(),
        };
        let result = match received {
            Ok(result) => result,
            Err(TryRecvError::Empty) => {
                tx.wake_after(PROGRESS_REPAINT);
                return true;
            }
            Err(TryRecvError::Disconnected) => Err("The check stopped before it finished.".into()),
        };
        self.finish_check(result);
        true
    }

    pub(in crate::shell) fn wait_for_check(&mut self) {
        self.wait_for_saved_reports();
        if let Some(Ok(result)) = self.checks.running.as_ref().map(|running| running.result.recv()) {
            self.finish_check(result);
        }
    }

    pub(in crate::shell) fn checked_fills_merged(&mut self, before: &Stamp) {
        let stamp = &mut self.checks.ran_for[Checker::Design.index()];
        if stamp.as_ref() == Some(before)
            && let Some(engine) = &self.engine {
            *self.checks.ran_at = Some(engine.revision());
            *stamp = Some(engine.stamp());
            if let Some((_, board)) = &engine.design().board {
                self.checks.after_edit.rebase(board.clone());
            }
        }
    }

    fn finish_check(&mut self, result: Result<Outcome, String>) {
        let Some(running) = self.checks.running.take() else { return };
        let checker = running.checker;
        let followed = self.checks.followed.take();
        let current = self.engine.as_ref().map(|_| self.engine_nonce);
        if running.of.as_ref().map(|(_, document)| document) != current.as_ref() {
            self.say(super::super::feedback::Kind::Info, format!("{} result discarded", checker.short()), "The document changed while the check ran. Run it again.");
            return;
        }
        let mut zone_fill = None;
        match result {
            Ok(Outcome::Design(finished, filled, of, revision, checked)) => {
                let finished_seconds = finished.seconds;
                let cancelled = finished.cancelled;
                self.checks.after_edit.seed(checked);
                let violations = finished.markers.errors + finished.markers.warnings;
                self.checks.drc = Some(finished);
                self.checks.updated_after_edit = false;
                self.checks.done_at = self.ui.now;
                *self.checks.ran_at = (!cancelled).then_some(revision);
                self.checks.ran_for[Checker::Design.index()] = (!cancelled).then(|| of.clone());
                if !self.view_only() && !self.checks.library.rechecking() {
                    zone_fill = filled.map(|filled| (filled, of, finished_seconds));
                }
                if !cancelled {
                    crate::receipt::check_finished(self, (finished_seconds * 1000.0).round() as u64, violations);
                    self.list_price_cliffs();
                }
            }
            Ok(Outcome::Electrical(finished, drawn)) => {
                let cancelled = finished.cancelled;
                self.checks.erc = Some(finished);
                self.checks.erc_drawn = drawn;
                self.checks.done_at = self.ui.now;
                self.checks.ran_for[Checker::Electrical.index()] = running.of.map(|(stamp, _)| stamp).filter(|_| !cancelled);
                if !cancelled {
                    crate::usage::counted(self, crate::usage::Counter::Checks);
                }
            }
            Ok(Outcome::Failed(failure)) => {
                self.checks.problem = Some(Problem { checker, text: failure.text, rules: failure.rules });
                match checker {
                    Checker::Design => {
                        self.checks.drc = None;
                        self.checks.updated_after_edit = false;
                        *self.checks.ran_at = None;
                        self.checks.ran_for[Checker::Design.index()] = None;
                    }
                    Checker::Electrical => {
                        self.checks.erc = None;
                        self.checks.ran_for[Checker::Electrical.index()] = None;
                    }
                }
                self.show_markers();
                super::library::checked(self, checker, false);
                return;
            }
            Err(message) => {
                super::library::checked(self, checker, false);
                self.say(super::super::feedback::Kind::Refusal { near: None }, format!("{} not run", checker.short()), message);
                return;
            }
        };
        self.checks.comment = None;
        let cancelled = self.checks.finished().is_some_and(|(_, cancelled)| cancelled);
        self.show_markers();
        super::library::checked(self, checker, !cancelled && !self.checks_out_of_date());
        if let Some((filled, of, seconds)) = zone_fill {
            self.keep_filled_zones(filled, &of, seconds, false);
        }
        if !cancelled {
            self.announce_cleared(followed);
        }
    }

    pub(in crate::shell) fn forget_missing(&mut self) {
        let present: HashSet<u32> = self.doc.violations.iter().map(|v| v.id).collect();
        self.checks.picked.retain(|id| present.contains(id));
        if self.checks.comment.as_ref().is_some_and(|comment| self.checks.index_of(self.checks.shown, comment.id).is_none()) {
            self.checks.comment = None;
        }
        if self.ui.selected_violation.is_some_and(|id| !present.contains(&id)) {
            self.ui.selected_violation = None;
        }
    }

    pub(in crate::shell) fn sync_checks(&mut self) {
        let checker = self.checks.shown;
        self.checks.list_ids(checker);
        let checks = &self.checks;
        let severities = checks.severities();
        let shown = |node: &MarkerNode| node.severity & severities != 0;
        let mut violations: Vec<Violation> = Vec::new();
        match checks.shown {
            Checker::Electrical => {
                for (i, m) in checks.erc.iter().flat_map(|f| f.markers.markers.iter().enumerate()).filter(|(_, m)| shown(&m.node)) {
                    let id = checks.id_at(checker, i).expect("sync lists the id of every marker");
                    violations.push(violation(id, &m.node, m.code.title(), Place::Sheet(m.sheet.clone()), m.position, m.sheets.clone()));
                }
            }
            Checker::Design => {
                for (i, m) in checks.drc.iter().flat_map(|f| f.markers.markers.iter().enumerate()).filter(|(_, m)| shown(&m.node)) {
                    let id = checks.id_at(checker, i).expect("sync lists the id of every marker");
                    let rule = super::fit::row(&m.node.text).map_or_else(|| super::price_cliffs::rule(m.code.title(), &m.node.text), |(title, _)| title.to_owned());
                    violations.push(violation(id, &m.node, &rule, Place::Board { marker: m.drawn() }, m.position, Vec::new()));
                }
            }
        }
        self.checks.library.causes = super::library::collect(self, &violations);
        self.doc.violations = violations;
        self.forget_missing();
        self.update_check_rows();
        super::library::select_first(self);
    }

    pub(in crate::shell) fn checks_follow_view(&mut self, view: View) {
        if self.checks.running.is_none() {
            match view {
                View::Schematic => self.show_checker(Checker::Electrical),
                View::Board => self.show_checker(Checker::Design),
                _ => {}
            }
        }
    }

    pub(in crate::shell) fn clear_checks_for_a_new_document(&mut self) {
        self.forget_deleted_marker();
        *self.checks = self.checks.cleared();
        self.checks_follow_view(self.ui.view);
        self.ui.selected_violation = None;
        self.doc.violations.clear();
    }

    pub(in crate::shell) fn show_checker(&mut self, checker: Checker) {
        if self.checks.shown != checker {
            self.forget_deleted_marker();
            self.checks.shown = checker;
            self.checks.released = None;
            self.checks.inspection = None;
            self.checks.library.deselect();
            self.ui.selected_violation = None;
            self.sync_checks();
        }
    }

    pub(in crate::shell) fn toggle_severity(&mut self, severity: i32) {
        self.checks.severities[self.checks.shown.index()] ^= severity;
        self.sync_checks();
    }

    pub(in crate::shell) fn show_page(&mut self, section: Section) {
        self.checks.pages[self.checks.shown.index()] = section;
        self.sync_checks();
    }

    pub(in crate::shell) fn mark_board(&mut self) {
        let markers: Vec<(V2, Severity)> = self.checks.datasheets.board_marks().or_else(|| self.checks.signals.board_marks()).or_else(|| self.checks.old_files.board_marks()).unwrap_or_else(|| {
            self.checks.drc.iter().flat_map(|f| &f.markers.markers).filter(|m| m.drawn()).map(|m| (m.position, severity_of(&m.node))).collect()
        });
        if let Some(pcb) = self.pcb.as_mut() {
            pcb.mark(&mut self.canvases[BOARD].scene, markers);
        }
        self.sync_marker_path();
    }

    pub(in crate::shell) fn sync_marker_path(&mut self) {
        let selected = if self.checks.shown == Checker::Design { self.ui.selected_violation } else { None };
        let path = selected
            .and_then(|id| self.checks.index_of(Checker::Design, id))
            .and_then(|index| self.checks.drc.as_ref()?.markers.markers.get(index))
            .filter(|m| m.drawn())
            .and_then(|m| Some((m.path?, severity_of(&m.node))));
        if let Some(pcb) = self.pcb.as_mut() {
            pcb.show_path(&mut self.canvases[BOARD].scene, path);
        }
    }

    pub(in crate::shell) fn step_marker(&mut self, forward: bool) {
        let ids = self.checks.page_ids();
        let current = self.ui.selected_violation.and_then(|id| ids.iter().position(|&x| x == id));
        let step = if forward { next_marker(ids.len(), current) } else { prev_marker(ids.len(), current) };
        if let Some(index) = step {
            self.travel_to_violation(ids[index]);
            self.checks.scroll_to = Some(ids[index]);
        }
    }

    pub fn travel_to_violation(&mut self, id: u32) {
        self.locate_violation(id, true, false);
    }

    pub(in crate::shell) fn zoom_to_violation(&mut self, id: u32) {
        self.locate_violation(id, true, true);
    }

    pub(in crate::shell) fn click_violation(&mut self, id: u32) {
        let electrical = self.checks.shown == Checker::Electrical;
        if electrical && !self.ui.eeschema.erc_crossprobe {
            self.checks.inspection = None;
            self.checks.released = None;
            self.ui.selected_violation = Some(id);
            return;
        }
        let scroll = !electrical || self.ui.eeschema.erc_scroll_on_crossprobe;
        self.locate_violation(id, scroll, false);
    }

    fn locate_violation(&mut self, id: u32, scroll: bool, zoom: bool) {
        self.checks.inspection = None;
        self.checks.released = None;
        self.ui.selected_violation = Some(id);
        super::library::reveal(self, id);
        let Some(v) = self.doc.violations.iter().find(|v| v.id == id).cloned() else { return };
        let section = self.checks.sections().into_iter().find(|(_, ids)| ids.contains(&id)).map(|(section, _)| section);
        if let Some(section) = section.filter(|&section| section != self.checks.page()) {
            self.show_page(section);
        }
        let reach_nm = match &v.place {
            Place::Sheet(path) => {
                let Some(sheet) = self.sheets.as_ref().and_then(|s| s.entries.iter().position(|e| e.path == *path)) else { return };
                self.set_view(View::Schematic);
                self.go_to_sheet(sheet);
                MARKER_REACH_NM / SCH_IU_NM
            }
            Place::Board { .. } => {
                self.set_view(View::Board);
                MARKER_REACH_NM
            }
        };
        super::super::dock::open_checks(self, super::super::dock::via_of(self));
        self.set_selection(v.ids.iter().copied().collect());
        if !scroll {
            return;
        }
        let at = if matches!(v.place, Place::Board { .. }) { crate::shell::tools::board::mirror(self, v.at) } else { v.at };
        if zoom {
            match self.selection_bounds() {
                Some((lo, hi)) => self.go_to(lo, hi, !self.ui.by_key),
                None => {
                    let reach = V2::new(reach_nm, reach_nm);
                    self.go_to(at - reach, at + reach, !self.ui.by_key);
                }
            }
        } else {
            self.reveal_finding([f64::from(at.x), f64::from(at.y)]);
        }
        if self.ui.by_key {
            self.ui.ring = None;
            return;
        }
        let canvas = &self.canvases[self.ui.view.canvas()];
        let (centre, scale) = canvas.destination();
        let [vp_x, vp_y] = canvas.viewport();
        if vp_x > 0.0 && vp_y > 0.0 {
            let mirror = if canvas.scene.mirror { -1.0 } else { 1.0 };
            let [off_x, off_y] = canvas.turn().apply([f64::from(at.x) - centre[0], f64::from(at.y) - centre[1]]);
            let [ring_x, ring_y] = [vp_x / 2.0 + mirror * off_x * scale, vp_y / 2.0 + off_y * scale];
            self.ui.ring = Some(([ring_x as f32, ring_y as f32], self.ui.now));
        }
    }
}

pub fn seed_erc_error(s: &mut State, scene_name: &str) {
    let Some(document) = super::super::palette::form::sheet_of(s).0 else {
        eprintln!("kelvin: scene set-up {scene_name}: no current sheet document");
        return;
    };
    s.run_command("symbol.place", serde_json::json!({ "document": document, "lib_id": "power:GND", "at": [20_000_000, 100_000_000], "annotate": false }));
}

pub fn erc_scene_finish(s: &mut State, close_panel: bool, zoom_error: bool, scene_name: &str) {
    s.wait_for_check();
    if s.checks.erc.is_none() {
        eprintln!("kelvin: scene set-up {scene_name}: the ERC run produced no markers");
        return;
    }
    if !close_panel && let Some(finished) = &mut s.checks.erc {
        finished.seconds = 0.0;
    }
    let current = s.sheets.as_ref().map(|sheets| sheets.entries[sheets.current].path.clone());
    let at = s.checks.erc.as_ref().and_then(|finished| {
        let errors = || finished.markers.markers.iter().filter(|marker| marker.node.severity & RPT_SEVERITY_ERROR != 0).find(|marker| Some(&marker.sheet) == current.as_ref()).map(|marker| marker.position).or_else(|| finished.markers.markers.iter().find(|marker| marker.node.severity & RPT_SEVERITY_ERROR != 0).map(|marker| marker.position));
        if zoom_error {
            errors().or_else(|| finished.markers.markers.first().map(|marker| marker.position))
        } else {
            finished.markers.markers.iter().find(|marker| Some(&marker.sheet) == current.as_ref()).map(|marker| marker.position)
                .or_else(|| finished.markers.markers.first().map(|marker| marker.position))
        }
    });
    if let Some(at) = at {
        s.probe_to(V2::new(at.x - 60_000, at.y - 60_000), V2::new(at.x + 60_000, at.y + 60_000), false);
    }
    if close_panel {
        s.run(super::super::keymap::Action::ToggleChecks);
    }
}

#[cfg(test)]
#[path = "run_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "edit_tests.rs"]
mod edit_tests;
