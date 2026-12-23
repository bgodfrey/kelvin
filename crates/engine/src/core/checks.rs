use crate::core::ReadScope;
use crate::pcb::drc::report::note_unread;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{Value, json};

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::queries::QueryDef;
use super::{CommandError, Design, Engine};
use crate::jobs::{RPT_SEVERITY_ERROR, RPT_SEVERITY_EXCLUSION, RPT_SEVERITY_WARNING};
use crate::libeval::drc_rule::Severity;
use crate::libeval::units::EdaUnits;
use crate::pcb::component_class::ComponentClassSettings;
use crate::geom::box2::Box2I;
use crate::pcb::board::Board;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::drc::cache::{MaxClearances, RunCaches};
use crate::pcb::drc::geometry::Courtyard;
use crate::pcb::expr::{ExprBoard, ItemLayers};
use crate::pcb::drc::code::DrcCode;
use crate::kiid::Kiid;
use crate::pcb::drc::describe::item_description;
use crate::pcb::drc::engine::{DrcEngine, RulesError};
use crate::pcb::drc::incremental::{self, Checked, Outcome, Refused, Source, Wanted};
use crate::pcb::drc::inspection::Inspector;
use crate::pcb::drc::interactive_courtyard_clearance::interactive_courtyard_conflicts;
use crate::pcb::layer::{F_CU, PcbLayerId};
use crate::pcb::zone::Zone;
use crate::pcb::zone_fill::{FillReport, kept_zone_warning};
use crate::pcb::drc::job::{BoardSettings, DrcBoard, board_drawing_sheet, schematic_netlist};
use crate::pcb::drc::marker_list::{DrcLists, DrcMarkers, drc_lists};
use crate::pcb::drc::phase::phase;
use crate::pcb::drc::provider::RunOptions;
use crate::pcb::drc::report::{Providers, ReportContext, Violation, effective_exclusions, resolve_exclusions};
use crate::backplane::{erc_exclusion, exclusion};
use crate::pcb::drc::silk_clearance::{SilkCarry, SilkHits};
use crate::pcb::drc::run::run_tests;
use crate::pcb::drc::show_matches::get_items_matching_rule;
use crate::pcb::export::{BoardFile, DateTime, Reporter};
use crate::pcb::text_vars;
use crate::project::drawing_sheet::DrawingSheet;
use crate::progress_reporter::ProgressReporter;
use crate::project::Project;
use crate::project::project_file::ProjectFile;
use crate::rc_tree::{MarkerNode, Page};
use crate::sch::eeschema_helpers::{LoadedSchematic, same_file};
use crate::sch::erc::describe::Units;
use crate::sch::erc::item::{ErcCode, Marker, RPT_SEVERITY_IGNORE};
use crate::sch::erc::marker_list::{ErcLists, erc_lists};
use crate::sch::erc::settings::ErcSettings;
use crate::sch::erc::{self, report};
use crate::sch::hierarchy::compare_page_num;
use crate::sch::netlist::{Netlist, with_loaded};
use crate::sch::project_top_level_sheets;

#[derive(Debug, Clone, PartialEq)]
pub struct CheckSettings {
    pub drc_exclusions: BTreeMap<String, String>,
    pub drc_severities: BTreeMap<DrcCode, Severity>,
    pub erc_exclusions: BTreeMap<String, String>,
    pub erc_severities: BTreeMap<ErcCode, i32>,
}

impl CheckSettings {
    pub fn load(project: &ProjectFile) -> CheckSettings {
        let drc = BoardDesignSettings::load(Some(project), &Board::default());
        let erc = ErcSettings::from_project(Some(project));
        CheckSettings {
            drc_exclusions: with_comments(&drc.drc_exclusions, &drc.drc_exclusion_comments),
            drc_severities: DrcCode::with_severities().iter().copied().map(|code| (code, drc.severity(code))).collect(),
            erc_exclusions: with_comments(&erc.exclusions, &erc.exclusion_comments),
            erc_severities: ErcCode::WITH_SEVERITIES.iter().map(|&code| (code, erc.severity(code))).collect(),
        }
    }

    pub fn write(&self, project: &mut ProjectFile) {
        let saved = CheckSettings::load(project);
        if saved.drc_exclusions != self.drc_exclusions {
            let exclusions = match crate::backplane::compatible() {
                true => exclusion::write(project.get(exclusion::PATH), &self.drc_exclusions),
                false => exclusions_json(&self.drc_exclusions),
            };
            project.set(exclusion::PATH, exclusions);
        }
        if saved.drc_severities != self.drc_severities {
            let severities = self.drc_severities.iter().map(|(code, severity)| (code.settings_key(), *severity as i32));
            project.set("board.design_settings.rule_severities", severities_json(severities));
        }
        if saved.erc_exclusions != self.erc_exclusions {
            let exclusions = match crate::backplane::compatible() && erc_exclusion::stored_as_messages(project) {
                true => erc_exclusion::write(project.get(erc_exclusion::PATH), &self.erc_exclusions),
                false => exclusions_json(&self.erc_exclusions),
            };
            project.set(erc_exclusion::PATH, exclusions);
        }
        if saved.erc_severities != self.erc_severities {
            project.set("erc.rule_severities", severities_json(self.erc_severities.iter().map(|(code, severity)| (code.key(), *severity))));
        }
    }
}

fn with_comments(exclusions: &BTreeSet<String>, comments: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    exclusions.iter().map(|entry| (entry.clone(), comments.get(entry).cloned().unwrap_or_default())).collect()
}

fn exclusions_json(exclusions: &BTreeMap<String, String>) -> Value {
    Value::Array(exclusions.iter().map(|(entry, comment)| json!([entry, comment])).collect())
}

fn severities_json<'a>(severities: impl Iterator<Item = (&'a str, i32)>) -> Value {
    let name = |severity: i32| match severity {
        RPT_SEVERITY_IGNORE => "ignore",
        RPT_SEVERITY_WARNING => "warning",
        _ => "error",
    };
    Value::Object(severities.map(|(key, severity)| (key.to_string(), json!(name(severity)))).collect())
}

fn project_file(engine: &Engine) -> Option<ProjectFile> {
    engine.project.as_ref().map(|project| project.file.clone())
}

fn edit_checks(commit: &mut Commit, change: impl FnOnce(&mut CheckSettings)) -> Result<(), CommandError> {
    commit.edit_project(|file| {
        let mut checks = CheckSettings::load(file);
        change(&mut checks);
        checks.write(file);
        Ok(())
    })
}

const SEVERITIES: ArgDef = ArgDef::new("severities", ArgKind::Texts, "Which markers the result holds, a list from \"error\", \"warning\" and \"exclusion\" (excluded markers). Left out, [\"error\",\"warning\"]; [] selects none.")
    .default(r#"["error", "warning"]"#);
const UNITS: ArgDef = ArgDef::new("units", ArgKind::Text, "The units of the item descriptions.").values(&["mm", "mils", "in"]).default(r#""mm""#);
const ALL_TRACK_ERRORS: ArgDef = ArgDef::new("all_track_errors", ArgKind::Bool, "Report all errors of each track, not only the first.").default("false");
const SHOW_ALL_ERRORS: ArgDef = ArgDef::new("show_all_errors", ArgKind::Bool, "Mark every pin of a net that no pin drives, not only the first (the option Show all errors of the ERC window).").default("false");
const PARITY: ArgDef =
    ArgDef::new("parity", ArgKind::Bool, "Test the parity of the board with the open schematic, unsaved edits included; with no schematic open, with the schematic file beside the board.").default("false");
const REFILL: ArgDef = ArgDef::new("refill", ArgKind::Bool, "Refill every board zone on a scratch copy of the board before the check, so the check sees current fills; the open board, its revision and the files do not change. The result has zone_fill, the fill coverage. Fills with the open rules text and the saved project file's settings; slow on a large board.").default("false");
const FORMAT: ArgDef = ArgDef::new("format", ArgKind::Text, "The format of the returned report text: report is KiCad's text report, json its JSON report. Left out, report.").values(&["report", "json"]).default(r#""report""#);
const MARKER: ArgDef = ArgDef::new("marker", ArgKind::Text, "The key of the marker, as the markers query gives it.").required();
const COMMENT: ArgDef = ArgDef::new("comment", ArgKind::Text, "The comment stored with the exclusion. Left out, it is empty and replaces the comment of a marker that is already excluded.").default(r#""""#);
const SEVERITY: ArgDef = ArgDef::new("severity", ArgKind::Text, "The new severity of the test.").required().values(&["error", "warning", "ignore"]);
const DRC_CODE: ArgDef = ArgDef::new("code", ArgKind::Text, "The test, by its key in the report, such as clearance.").required();
const ERC_CODE: ArgDef = ArgDef::new("code", ArgKind::Text, "The test, by its key in the report, such as pin_not_connected.").required();

pub(super) const DRC_MARKERS: QueryDef = QueryDef {
    name: "drc.markers",
    effects: &[],
    scope: ReadScope::Board,
    title: "Run DRC",
    description: "Runs the design rules check of the board as the DRC window runs it, with the zones as they are \
                  filled, and returns the window's lists. Each page (violations, unconnected items, schematic parity) \
                  holds the markers that the severity filter shows, errors before warnings, at most 1,000, in the \
                  order of next and previous marker; a marker has its key for the exclusion commands, its text, its \
                  items, and the comment of its exclusion. Also the error, warning and exclusion counts of the \
                  badges, and the ignored tests.",
    args: &[SEVERITIES, UNITS, ALL_TRACK_ERRORS, PARITY, REFILL],
    run: drc_markers,
};

pub(super) const DRC_REPORT: QueryDef = QueryDef {
    name: "drc.report",
    effects: &[],
    scope: ReadScope::Board,
    title: "DRC report",
    description: "Runs the design rules check and returns the report file that Save of the DRC window writes, in the \
                  text or JSON format of kicad-cli pcb drc, with the markers that the severity filter shows.",
    args: &[FORMAT, SEVERITIES, UNITS, ALL_TRACK_ERRORS, PARITY],
    run: drc_report,
};

pub(super) const ERC_MARKERS: QueryDef = QueryDef {
    name: "erc.markers",
    effects: &[],
    scope: ReadScope::Schematic,
    title: "Run ERC",
    description: "Runs the electrical rules check of the schematic as the ERC window runs it, with the annotation \
                  check, and returns the window's lists: the violations that the severity filter shows, errors before \
                  warnings, in the order of next and previous marker, each with its key for the exclusion commands, \
                  its text, its items, and the comment of its exclusion; the error, warning and exclusion counts; \
                  and the ignored tests.",
    args: &[SEVERITIES, UNITS, SHOW_ALL_ERRORS],
    run: erc_markers,
};

pub(super) const ERC_REPORT: QueryDef = QueryDef {
    name: "erc.report",
    effects: &[],
    scope: ReadScope::Schematic,
    title: "ERC report",
    description: "Runs the electrical rules check and returns the report file that Save of the ERC window writes, in \
                  the text or JSON format of kicad-cli sch erc, with the markers that the severity filter shows.",
    args: &[FORMAT, SEVERITIES, UNITS, SHOW_ALL_ERRORS],
    run: erc_report,
};

pub(super) const DRC_EXCLUDE: CommandDef = CommandDef {
    name: "drc.exclude",
    effects: &[],
    title: "Exclude DRC violation",
    description: "Excludes a DRC marker, with a comment, as Exclude this violation of the DRC window does. The \
                  exclusion lives in the project file.",
    args: &[MARKER, COMMENT],
    kicad_actions: &[],
    run: drc_exclude,
};

pub(super) const DRC_INCLUDE: CommandDef = CommandDef {
    name: "drc.include",
    effects: &[],
    title: "Remove DRC exclusion",
    description: "Removes the exclusion of a DRC marker and its comment, as Remove exclusion of the DRC window does.",
    args: &[MARKER],
    kicad_actions: &[],
    run: drc_include,
};

pub(super) const DRC_SET_SEVERITY: CommandDef = CommandDef {
    name: "drc.set_severity",
    effects: &[],
    title: "Change DRC severity",
    description: "Sets the severity of a design rules test: error, warning, or ignore, which moves it to the ignored \
                  tests. The severities live in the project file.",
    args: &[DRC_CODE, SEVERITY],
    kicad_actions: &[],
    run: drc_set_severity,
};

pub(super) const ERC_EXCLUDE: CommandDef = CommandDef {
    name: "erc.exclude",
    effects: &[],
    title: "Exclude ERC violation",
    description: "Excludes an ERC marker, with a comment, as Exclude this violation of the ERC window does. The \
                  exclusion lives in the project file.",
    args: &[MARKER, COMMENT],
    kicad_actions: &[],
    run: erc_exclude,
};

pub(super) const ERC_INCLUDE: CommandDef = CommandDef {
    name: "erc.include",
    effects: &[],
    title: "Remove ERC exclusion",
    description: "Removes the exclusion of an ERC marker and its comment, as Remove exclusion of the ERC window does.",
    args: &[MARKER],
    kicad_actions: &[],
    run: erc_include,
};

pub(super) const ERC_SET_SEVERITY: CommandDef = CommandDef {
    name: "erc.set_severity",
    effects: &[],
    title: "Change ERC severity",
    description: "Sets the severity of an electrical rules test: error, warning, or ignore, which moves it to the \
                  ignored tests. The severities live in the project file.",
    args: &[ERC_CODE, SEVERITY],
    kicad_actions: &[],
    run: erc_set_severity,
};

fn severity_bits(args: &Args) -> Result<i32, CommandError> {
    let mut bits = 0;
    for name in args.texts("severities") {
        bits |= match name.as_str() {
            "error" => RPT_SEVERITY_ERROR,
            "warning" => RPT_SEVERITY_WARNING,
            "exclusion" => RPT_SEVERITY_EXCLUSION,
            other => return Err(CommandError::argument("severities", format!("'{other}' is not error, warning or exclusion."))),
        };
    }
    Ok(bits)
}

fn severity_name(severity: i32) -> &'static str {
    match severity {
        RPT_SEVERITY_EXCLUSION => "exclusion",
        RPT_SEVERITY_WARNING => "warning",
        _ => "error",
    }
}

fn marker_json(node: &MarkerNode) -> Value {
    let items: Vec<Value> = node.items.iter().map(|(id, text)| json!({ "id": id.to_string(), "text": text })).collect();
    let mut entry = json!({ "key": node.key, "severity": severity_name(node.severity), "text": node.text, "items": items });
    if let Some(comment) = &node.comment {
        entry["comment"] = json!(comment);
    }
    entry
}

fn page_json(page: &Page) -> Value {
    json!({ "title": page.title, "markers": page.markers.iter().map(marker_json).collect::<Vec<_>>() })
}

fn ignored_json<C: Copy>(title: &str, tests: &[(C, String)], key: impl Fn(C) -> &'static str) -> Value {
    json!({ "title": title, "tests": tests.iter().map(|(code, text)| json!({ "code": key(*code), "text": text })).collect::<Vec<_>>() })
}

#[derive(Debug, Clone, PartialEq)]
pub enum DrcRefused {
    CustomRules(String),
    Parity(String),
}

impl fmt::Display for DrcRefused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DrcRefused::CustomRules(text) => write!(f, "DRC incomplete: could not compile custom design rules. {text}"),
            DrcRefused::Parity(text) => write!(f, "parity: {text}"),
        }
    }
}

impl std::error::Error for DrcRefused {}

pub(super) fn rules_error_text(error: RulesError) -> String {
    error.to_string()
}

#[derive(Clone)]
pub struct DrcInput {
    path: PathBuf,
    pub(super) board: Arc<Board>,
    project: Option<ProjectFile>,
    rules: Option<String>,
    rules_file: String,
    netlist: Option<crate::pcb::netlist_reader::Netlist>,
}

impl DrcInput {
    pub fn use_open_schematic(&mut self, engine: &Engine) -> Result<(), CommandError> {
        self.netlist = Some(super::sync::netlist_of_schematic(engine.design(), engine.project.as_ref())?);
        Ok(())
    }

    pub fn new(engine: &Engine) -> Result<DrcInput, CommandError> {
        let board = engine.design().board.as_ref().map(|(_, board)| board.clone());
        DrcInput::sharing(engine, board.ok_or_else(|| CommandError::Refused("the design has no board to check".to_string()))?)
    }

    pub fn with_board(engine: &Engine, board: Board) -> Result<DrcInput, CommandError> {
        DrcInput::sharing(engine, Arc::new(board))
    }

    fn sharing(engine: &Engine, board: Arc<Board>) -> Result<DrcInput, CommandError> {
        DrcInput::of(engine.design(), engine.project.as_ref(), board)
    }

    pub(super) fn of(design: &Design, project: Option<&Project>, board: Arc<Board>) -> Result<DrcInput, CommandError> {
        let Some((path, _)) = &design.board else {
            return Err(CommandError::Refused("the design has no board to check".to_string()));
        };
        Ok(DrcInput {
            path: path.clone(),
            board,
            project: project.map(|project| project.file.clone()),
            rules: design.drc_rules.clone(),
            rules_file: design.drc_rules_file().map(|file| file.to_string_lossy().into_owned()).unwrap_or_default(),
            netlist: None,
        })
    }

    pub(super) fn on(&self, board: Arc<Board>) -> DrcInput {
        DrcInput { path: self.path.clone(), board, project: self.project.clone(), rules: self.rules.clone(), rules_file: self.rules_file.clone(), netlist: None }
    }

    pub(super) fn never_ignore(&mut self, codes: &[DrcCode]) {
        let Some(project) = &mut self.project else { return };
        let mut settings = CheckSettings::load(project);
        for code in codes {
            if let Some(severity) = settings.drc_severities.get_mut(code)
                && *severity == Severity::Ignore
            {
                *severity = Severity::Warning;
            }
        }
        settings.write(project);
    }

    pub fn refill_zones(&mut self, progress: &ProgressReporter) -> Option<(Board, Vec<Kiid>)> {
        self.refill_zones_reporting(progress).filter(|report| report.rules_error.is_none()).map(|report| ((*self.board).clone(), report.refused))
    }

    pub fn refill_zones_reporting(&mut self, progress: &ProgressReporter) -> Option<FillReport> {
        progress.advance_phase("Refilling all zones…");
        let board = Arc::make_mut(&mut self.board);
        let unfilled = board.clone();
        let report = crate::pcb::zone_fill::fill_board_zones_with_progress(board, &self.path, self.project.as_ref(), progress, self.rules.as_deref(), &self.rules_file);
        if progress.is_cancelled() {
            *board = unfilled;
            return None;
        }
        Some(report)
    }

    pub fn run<T>(self, mut options: RunOptions, progress: Option<&ProgressReporter>, use_run: impl FnOnce(&ReportContext, &DrcEngine, &[Violation], bool) -> T) -> Result<T, DrcRefused> {
        let DrcInput { path, board, project, rules, rules_file, netlist } = self;
        let mut board = Arc::unwrap_or_clone(board);
        text_vars::set_project(&mut board, &path);
        board.synchronize_properties();
        let drawing_sheet = board_drawing_sheet(&path, &board, project.as_ref(), &mut Reporter::default());
        let mut drc = DrcBoard::new(&path, board, project);
        drc.state.drawing_sheet = Some(drawing_sheet);
        if netlist.is_some() {
            drc.state.netlist = netlist;
            options.test_footprints = true;
        } else if options.test_footprints {
            let file = path.with_extension("kicad_sch");
            match schematic_netlist(&file) {
                Ok(netlist) => drc.state.netlist = Some(netlist),
                Err(error) => return Err(DrcRefused::Parity(format!("cannot read {}: {error}", file.display()))),
            }
        }
        drc.finish_connectivity();
        let expr = drc.expr_board();
        let (checker, error) = DrcEngine::with_rules_text(&expr, rules.as_deref(), &rules_file);
        if let Some(error) = error {
            return Err(DrcRefused::CustomRules(rules_error_text(error)));
        }
        let exclusions = effective_exclusions(&expr);
        let mut violations = run_tests(&checker, &expr, &drc.state, options, progress);
        resolve_exclusions(&mut violations, &exclusions);
        note_unread(expr.board, &mut violations);
        let context = ReportContext::new(&expr, options.units, drc.state.board_uuid, BoardFile::new(&path).full_name(), DateTime::now().iso8601());
        Ok(use_run(&context, &checker, &violations, options.test_footprints))
    }
}

#[derive(Default)]
pub struct Narrowing {
    pub ignored: Vec<DrcCode>,
    pub tracks: Option<Arc<HashSet<Kiid>>>,
    pub nets: Option<Arc<HashSet<i32>>>,
    pub items: Option<Arc<HashSet<Kiid>>>,
    pub courtyards: Vec<Option<Arc<Courtyard>>>,
    pub layers: Option<LayersCarry>,
    pub hidden_zones: Vec<bool>,
    pub near: Option<Arc<Vec<Box2I>>>,
}

pub struct LayersCarry {
    pub previous: Arc<ItemLayers>,
    pub same_drawings: bool,
    pub tracks: Vec<usize>,
    pub footprints: Vec<usize>,
}

pub struct Ran<T> {
    pub result: T,
    pub board: Board,
    pub connectivity: ConnectivityData,
    pub silk: Option<Arc<SilkHits>>,
    pub courtyards: Vec<Arc<Courtyard>>,
    pub layers: Arc<ItemLayers>,
    pub refused: Option<DrcRefused>,
}

#[derive(Default)]
pub struct Examining {
    pub board_max_clearances: Option<MaxClearances>,
}

pub struct ScopedDrc {
    path: PathBuf,
    project: Option<ProjectFile>,
    settings: BoardSettings,
    drawing_sheet: DrawingSheet,
    rules: Option<String>,
    rules_file: String,
    run_caches: Arc<RunCaches>,
    board_uuid: Kiid,
}

impl DrcInput {
    pub fn rules_text(&self) -> Option<&str> {
        self.rules.as_deref()
    }

    pub fn scoped(self) -> (ScopedDrc, Board) {
        let DrcInput { path, board, project, rules, rules_file, netlist: _ } = self;
        let mut board = Arc::unwrap_or_clone(board);
        let projecting = phase("scoped: project vars");
        text_vars::set_project(&mut board, &path);
        drop(projecting);
        let synchronizing = phase("scoped: synchronize properties");
        board.synchronize_properties();
        drop(synchronizing);
        let sheeting = phase("scoped: drawing sheet");
        let drawing_sheet = board_drawing_sheet(&path, &board, project.as_ref(), &mut Reporter::default());
        drop(sheeting);
        let _settings = phase("scoped: settings");
        let settings = BoardSettings::for_board(&path, &board, project.as_ref());
        (ScopedDrc { path, project, settings, drawing_sheet, rules, rules_file, run_caches: Arc::default(), board_uuid: Kiid::random() }, board)
    }
}

impl ScopedDrc {
    pub fn share_run_caches(&mut self, caches: Arc<RunCaches>) {
        self.run_caches = caches;
    }

    pub fn run_caches(&self) -> Arc<RunCaches> {
        self.run_caches.clone()
    }

    pub fn board_uuid(&self) -> Kiid {
        self.board_uuid
    }

    pub fn keep_board_uuid(&mut self, board_uuid: Kiid) {
        self.board_uuid = board_uuid;
    }

    pub fn rules_text(&self) -> Option<&str> {
        self.rules.as_deref()
    }

    pub fn component_class_conditions(&self) -> Vec<String> {
        ComponentClassSettings::load(self.project.as_ref()).custom_conditions()
    }

    pub fn same_source(&self, other: &ScopedDrc) -> bool {
        self.path == other.path && self.project == other.project && self.rules == other.rules && self.rules_file == other.rules_file
    }

    #[allow(clippy::too_many_arguments)]
    pub fn run<T>(&self, board: Board, whole: bool, ignored: &[DrcCode], carried: Option<ConnectivityData>, silk: Option<SilkCarry>, board_max_clearances: Option<MaxClearances>, narrow: impl FnOnce(&Board, &BoardDesignSettings) -> Narrowing, examine: impl FnOnce(&ExprBoard, &DrcEngine) -> Examining, use_run: impl FnOnce(&ReportContext, &DrcEngine, &[Violation]) -> T) -> Ran<T> {
        let loading = phase("run: load and connectivity");
        let mut drc = DrcBoard::with_loaded_settings(&self.path, board, self.project.clone(), self.settings.clone(), !whole, carried);
        drop(loading);
        drc.state.drawing_sheet = Some(self.drawing_sheet.clone());
        drc.state.board_uuid = self.board_uuid;
        if whole {
            let _islands = phase("run: isolated islands");
            drc.find_isolated_islands();
        }
        let narrowing = {
            let _narrow = phase("run: narrow");
            narrow(&drc.board, &drc.design)
        };
        for &code in ignored.iter().chain(&narrowing.ignored) {
            drc.design.set_severity(code, Severity::Ignore);
        }
        let result = {
            let building = phase("run: expr board and rules");
            let mut expr = drc.expr_board_carrying(&narrowing.courtyards);
            expr.hide_zones(narrowing.hidden_zones);
            if let Some(carry) = narrowing.layers {
                expr.carry_item_layers(&carry.previous, carry.same_drawings, &carry.tracks, &carry.footprints);
            }
            let ruling = phase("run: rules");
            let (mut checker, broken) = DrcEngine::with_rules_text(&expr, self.rules.as_deref(), &self.rules_file);
            drop(ruling);
            if let Some(tracks) = narrowing.tracks {
                checker.examine_only(tracks);
            }
            if let Some(nets) = narrowing.nets {
                checker.examine_only_nets(nets);
            }
            if let Some(items) = narrowing.items {
                checker.examine_items(items);
            }
            if let Some(near) = narrowing.near {
                checker.examine_near(near);
            }
            checker.report_every_error();
            checker.skip_ignored_providers();
            checker.share_run_caches(self.run_caches.clone());
            checker.keep_silk_hits(silk);
            let examining = examine(&expr, &checker);
            checker.use_board_max_clearances(board_max_clearances.or(examining.board_max_clearances));
            let exclusions = effective_exclusions(&expr);
            let options = RunOptions { units: EdaUnits::Mm, report_all_track_errors: true, test_footprints: false };
            drop(building);
            let mut violations = {
                let _tests = phase("run: tests");
                run_tests(&checker, &expr, &drc.state, options, None)
            };
            resolve_exclusions(&mut violations, &exclusions);
            let reporting = phase("run: report context");
            let context = ReportContext::new(&expr, options.units, drc.state.board_uuid, BoardFile::new(&self.path).full_name(), DateTime::now().iso8601());
            context.prime(&violations);
            drop(reporting);
            let _collecting = phase("run: collect");
            (use_run(&context, &checker, &violations), checker.take_silk_hits(), expr.courtyards.clone(), expr.shared_item_layers(), broken.map(|error| DrcRefused::CustomRules(rules_error_text(error))))
        };
        Ran { result: result.0, board: drc.board, connectivity: drc.connectivity, silk: result.1, courtyards: result.2, layers: result.3, refused: result.4 }
    }
}

impl DrcInput {
    pub fn item_texts(self, units: EdaUnits, items: &[Kiid]) -> Vec<String> {
        let DrcInput { path, board, project, .. } = self;
        let mut board = Arc::unwrap_or_clone(board);
        text_vars::set_project(&mut board, &path);
        board.synchronize_properties();
        let drc = DrcBoard::new(&path, board, project);
        let expr = drc.expr_board();
        let context = ReportContext::new(&expr, units, drc.state.board_uuid, String::new(), String::new());
        items.iter().map(|&uuid| context.item_text(uuid)).collect()
    }

    pub fn footprint_move_conflicts(mut self, moved: &[Kiid], offset: crate::geom::V2) -> Vec<Kiid> {
        for footprint in Arc::make_mut(&mut self.board).footprints.iter_mut().filter(|footprint| moved.contains(&footprint.uuid)) {
            super::pcb_item::move_footprint(footprint, offset);
        }
        let DrcInput { path, board, project, rules, rules_file, netlist: _ } = self;
        let mut board = Arc::unwrap_or_clone(board);
        text_vars::set_project(&mut board, &path);
        board.synchronize_properties();
        let moving: Vec<usize> = board.footprints.iter().enumerate().filter(|(_, footprint)| moved.contains(&footprint.uuid)).map(|(index, _)| index).collect();
        let mut drc = DrcBoard::new(&path, board, project);
        drc.finish_connectivity();
        let expr = drc.expr_board();
        let (engine, _) = DrcEngine::with_rules_text(&expr, rules.as_deref(), &rules_file);
        interactive_courtyard_conflicts(&engine, &expr, &moving).into_iter().map(|item| item.uuid(expr.board)).collect()
    }

    pub fn matching_items(self, text: Option<&str>, index: usize, units: EdaUnits) -> Result<(String, Vec<(Kiid, String)>), CommandError> {
        let DrcInput { path, board, project, rules, rules_file, netlist: _ } = self;
        let mut board = Arc::unwrap_or_clone(board);
        text_vars::set_project(&mut board, &path);
        board.synchronize_properties();
        let mut drc = DrcBoard::new(&path, board, project);
        drc.finish_connectivity();
        let expr = drc.expr_board();
        let (engine, error) = match text {
            Some(draft) => DrcEngine::with_unexpanded_rules_text(&expr, Some(draft), &rules_file),
            None => DrcEngine::with_rules_text(&expr, rules.as_deref(), &rules_file),
        };
        if let Some(error) = error {
            return Err(CommandError::argument("text", rules_error_text(error)));
        }
        expr.rebuild_from_to_cache();
        let rule = engine
            .rules
            .iter()
            .filter(|rule| !rule.is_implicit())
            .nth(index)
            .ok_or_else(|| CommandError::argument("index", format!("the rules have no rule {index}")))?;
        let items = get_items_matching_rule(&expr, rule)
            .into_iter()
            .map(|item| (item.uuid(expr.board), item_description(expr.board, item, units)))
            .collect();
        Ok((rule.name.clone(), items))
    }

    pub fn inspect<T>(self, units: EdaUnits, active: &str, use_inspector: impl FnOnce(&Inspector) -> T) -> T {
        let DrcInput { path, board, project, rules, rules_file, netlist: _ } = self;
        let mut board = Arc::unwrap_or_clone(board);
        text_vars::set_project(&mut board, &path);
        board.synchronize_properties();
        let mut drc = DrcBoard::new(&path, board, project);
        drc.finish_connectivity();
        let expr = drc.expr_board();
        let (engine, error) = DrcEngine::with_rules_text(&expr, rules.as_deref(), &rules_file);
        let courtyard_error = expr.courtyards.iter().any(|courtyard| courtyard.is_malformed());
        let active = super::pcb_property::layer_by_name(expr.board, active).unwrap_or(F_CU);
        let inspector = Inspector { engine: &engine, board: &expr, units, active, compile_error: error.is_some(), courtyard_error, libraries: &drc.state.footprint_libraries };
        use_inspector(&inspector)
    }

    pub fn marker_report(self, markers: &DrcMarkers, units: EdaUnits, severities: i32, json: bool) -> String {
        let DrcInput { path, board, project, .. } = self;
        let mut board = Arc::unwrap_or_clone(board);
        text_vars::set_project(&mut board, &path);
        board.synchronize_properties();
        let mut drc = DrcBoard::new(&path, board, project);
        drc.finish_connectivity();
        let expr = drc.expr_board();
        let context = ReportContext::new(&expr, units, drc.state.board_uuid, BoardFile::new(&path).full_name(), DateTime::now().iso8601());
        let violations = markers.violations();
        report_text(&context, &violations, severities, json)
    }

    pub fn full_report(mut self, refill: bool, options: RunOptions, severities: i32, json: bool) -> Result<String, DrcRefused> {
        if refill {
            self.refill_zones(&ProgressReporter::new(0));
        }
        self.report(options, severities, json, None)
    }

    pub fn check_after_edit<T>(self, base: Option<&Checked>, wanted: Wanted, progress: Option<&ProgressReporter>, use_run: impl FnOnce(&ReportContext, &DrcEngine, &[Violation]) -> T) -> Result<Outcome<T>, Refused> {
        let source = Source { path: &self.path, project: self.project.as_ref(), rules: self.rules.as_deref(), rules_file: &self.rules_file };
        incremental::check(&source, self.board.clone(), wanted, base, progress, use_run)
    }

    pub fn report(self, options: RunOptions, severities: i32, json: bool, progress: Option<&ProgressReporter>) -> Result<String, DrcRefused> {
        self.run(options, progress, |context, _, violations, _| report_text(context, violations, severities, json))
    }
}

fn report_text(context: &ReportContext, violations: &[Violation], severities: i32, json: bool) -> String {
    let providers = Providers::new(violations, context.board.design, severities);
    if json { context.json_report(violations, &providers, severities) } else { context.text_report(violations, &providers, severities) }
}

pub fn erc_report_file(loaded: &LoadedSchematic, severities: i32, units: Units, json: bool, show_all_errors: bool, progress: Option<&ProgressReporter>) -> Result<String, CommandError> {
    run_erc(loaded, progress, show_all_errors, |netlist, settings, markers| {
        if json {
            report::json_report(netlist, settings, markers, severities, units)
        } else {
            report::text_report(netlist, settings, markers, severities, units)
        }
    })
}

fn drc_options(args: &Args) -> RunOptions {
    let units = match args.text("units") {
        "mils" => EdaUnits::Mils,
        "in" => EdaUnits::Inch,
        _ => EdaUnits::Mm,
    };
    RunOptions { units, report_all_track_errors: args.bool("all_track_errors"), test_footprints: args.bool("parity") }
}

fn drc_input(engine: &Engine, args: &Args) -> Result<(DrcInput, RunOptions), CommandError> {
    let mut input = DrcInput::new(engine)?;
    let options = drc_options(args);
    if options.test_footprints && engine.design().schematic.is_some() {
        input.use_open_schematic(engine)?;
    }
    Ok((input, options))
}

fn with_drc<T>(engine: &Engine, args: &Args, use_run: impl FnOnce(&ReportContext, &DrcEngine, &[Violation], bool) -> T) -> Result<T, CommandError> {
    let progress = engine.interrupt();
    let (input, options) = drc_input(engine, args)?;
    input.run(options, progress.as_deref(), use_run).map_err(|refused| CommandError::Refused(refused.to_string()))
}

fn zone_fill_json(filled: &Board, report: &FillReport) -> Value {
    let fillable = |zone: &&Zone| !zone.is_rule_area;
    let zones: Vec<&Zone> = filled.zones.iter().map(|zone| &**zone).filter(fillable).collect();
    let empty: Vec<String> = zones.iter().filter(|zone| zone.fills.values().all(|fill| fill.outlines.is_empty())).map(|zone| zone.uuid.to_string()).collect();
    let footprint_zones = filled.footprints.iter().flat_map(|footprint| &footprint.zones).filter(fillable).count();
    let complete = report.refill_converged && report.refused.is_empty();
    let mut listed = json!({
        "refilled": true,
        "complete": complete,
        "zones": zones.len(),
        "filled": zones.len() - empty.len(),
        "empty": empty,
        "refused": report.refused.iter().map(Kiid::to_string).collect::<Vec<_>>(),
        "refill_converged": report.refill_converged,
        "footprint_zones_as_filled": footprint_zones,
    });
    if !complete {
        let mut warnings: Vec<String> = report.refused.iter().map(|&zone| kept_zone_warning(filled, zone)).collect();
        if !report.refill_converged {
            warnings.push("The zone refill did not converge: some fills may still be stale.".to_string());
        }
        listed["warnings"] = json!(warnings);
    }
    listed
}

fn drc_markers(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let severities = severity_bits(args)?;
    if !args.bool("refill") {
        return with_drc(engine, args, |context, checker, violations, parity| drc_lists_json(&drc_lists(context, checker, violations, severities, parity)));
    }
    let progress = engine.interrupt();
    let reporter = progress.clone().unwrap_or_else(|| Arc::new(ProgressReporter::new(0)));
    let (mut input, options) = drc_input(engine, args)?;
    let Some(report) = input.refill_zones_reporting(&reporter) else {
        return Err(CommandError::Refused("the zone refill was stopped: no DRC ran".to_string()));
    };
    if let Some(error) = &report.rules_error {
        return Err(CommandError::Refused(format!("the zones were not refilled, the custom rules do not compile: {error}")));
    }
    let zone_fill = zone_fill_json(&input.board, &report);
    let mut listed = input.run(options, progress.as_deref(), |context, checker, violations, parity| drc_lists_json(&drc_lists(context, checker, violations, severities, parity))).map_err(|refused| CommandError::Refused(refused.to_string()))?;
    listed["zone_fill"] = zone_fill;
    Ok(listed)
}

pub(crate) fn drc_lists_json(lists: &DrcLists) -> Value {
    json!({
        "pages": [page_json(&lists.violations), page_json(&lists.unconnected), page_json(&lists.parity)],
        "errors": lists.errors,
        "errors_overflowed": lists.errors_overflowed,
        "warnings": lists.warnings,
        "warnings_overflowed": lists.warnings_overflowed,
        "exclusions": lists.exclusions,
        "ignored": ignored_json(&lists.ignored_title, &lists.ignored, DrcCode::settings_key),
    })
}

fn drc_report(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let progress = engine.interrupt();
    let mut input = DrcInput::new(engine)?;
    let options = drc_options(args);
    if options.test_footprints && engine.design().schematic.is_some() {
        input.use_open_schematic(engine)?;
    }
    let text = input
        .report(options, severity_bits(args)?, args.text("format") == "json", progress.as_deref())
        .map_err(|refused| CommandError::Refused(refused.to_string()))?;
    Ok(json!({ "format": args.text("format"), "text": text }))
}

pub fn top_names(engine: &Engine) -> Vec<String> {
    let design = engine.design();
    let schematic = design.schematic();
    let root = &schematic.screens[schematic.top_levels[0].screen].file;
    let sheets = engine
        .project
        .as_ref()
        .filter(|project| project.file.get("meta.version").is_some_and(Value::is_number))
        .and_then(|project| std::fs::read_to_string(&project.path).ok().map(|text| project_top_level_sheets(&text, &design.dir, &project.name)))
        .unwrap_or_default();
    let named = sheets.iter().find(|info| same_file(&design.dir.join(&info.file_name), root));
    if sheets.len() > 1 && named.is_some() {
        return sheets.iter().filter(|info| design.dir.join(&info.file_name).exists()).map(|info| info.name.clone()).collect();
    }
    vec![named.map(|info| info.name.clone()).filter(|name| !name.is_empty()).unwrap_or_else(|| "Root".to_string())]
}

pub fn erc_input(engine: &Engine) -> Result<LoadedSchematic, CommandError> {
    let Some(schematic) = engine.design().schematic.clone() else {
        return Err(CommandError::Refused("the design has no schematic to check".to_string()));
    };
    let mut hierarchy: Vec<usize> = (0..schematic.hierarchy.len()).collect();
    hierarchy.sort_by(|&a, &b| compare_page_num(&schematic.hierarchy[a].page_number, &schematic.hierarchy[b].page_number));
    Ok(LoadedSchematic { top_names: top_names(engine), schematic, hierarchy, project: project_file(engine), project_dir: engine.design().dir.clone(), parsed_symbols: None })
}

pub fn run_erc<T>(
    loaded: &LoadedSchematic,
    progress: Option<&ProgressReporter>,
    show_all_errors: bool,
    use_run: impl FnOnce(&Netlist, &ErcSettings, &[Marker]) -> T,
) -> Result<T, CommandError> {
    with_loaded(loaded, |netlist| {
        let settings = ErcSettings::from_project(netlist.loaded.project.as_ref());
        let markers = erc::run_dialog(netlist, &settings, progress, show_all_errors);
        Ok(use_run(netlist, &settings, &markers))
    })
    .map_err(CommandError::Refused)
}

fn with_erc<T>(engine: &Engine, show_all_errors: bool, use_run: impl FnOnce(&Netlist, &ErcSettings, &[Marker]) -> T) -> Result<T, CommandError> {
    let progress = engine.interrupt();
    run_erc(&erc_input(engine)?, progress.as_deref(), show_all_errors, use_run)
}

fn erc_units(args: &Args) -> Units {
    match args.text("units") {
        "mils" => Units::Mils,
        "in" => Units::Inch,
        _ => Units::Mm,
    }
}

fn erc_markers(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let severities = severity_bits(args)?;
    with_erc(engine, args.bool("show_all_errors"), |netlist, settings, markers| erc_lists_json(&erc_lists(netlist, settings, markers, severities, erc_units(args))))
}

pub(crate) fn erc_lists_json(lists: &ErcLists) -> Value {
    json!({
        "pages": [page_json(&lists.violations)],
        "errors": lists.errors,
        "warnings": lists.warnings,
        "exclusions": lists.exclusions,
        "ignored": ignored_json(&lists.ignored_title, &lists.ignored, ErcCode::key),
    })
}

fn erc_report(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let progress = engine.interrupt();
    let text = erc_report_file(&erc_input(engine)?, severity_bits(args)?, erc_units(args), args.text("format") == "json", args.bool("show_all_errors"), progress.as_deref())?;
    Ok(json!({ "format": args.text("format"), "text": text }))
}

fn layer_key(text: &str) -> bool {
    text == "undefined" || PcbLayerId::name_to_layer(text).is_some()
}

fn parse_drc_key(key: &str) -> bool {
    use DrcCode::*;
    let props: Vec<&str> = key.split('|').collect();
    let Some(code) = DrcCode::from_settings_key(props.first().copied().unwrap_or_default()) else { return false };
    let position = |index: usize| props.get(index).is_some_and(|text| text.parse::<i32>().is_ok());
    let item = |index: usize| props.get(index).is_some_and(|text| Kiid::parse(text).is_some());
    if !position(1) || !position(2) {
        return false;
    }
    match code {
        CopperSliver | GenericWarning | GenericError => props.len() == 5 && item(3) && layer_key(props[4]),
        UnconnectedItems => (props.len() == 7 && layer_key(props[3]) && position(4) && item(5) && item(6)) || (props.len() == 5 && item(3) && item(4)),
        StarvedThermal => props.len() == 6 && item(3) && item(4) && layer_key(props[5]),
        UnresolvedVariable if props.len() == 5 && props[3].is_empty() && props[4].is_empty() => true,
        _ => props.len() == 5 && item(3) && item(4),
    }
}

fn parse_erc_key(key: &str) -> Option<ErcCode> {
    let props: Vec<&str> = key.split('|').collect();
    if props.len() != 8 {
        return None;
    }
    let code = ErcCode::from_key(props[0])?;
    if props[1].parse::<i32>().is_err() || props[2].parse::<i32>().is_err() || Kiid::parse(props[3]).is_none() {
        return None;
    }
    let generic = matches!(code, ErcCode::GenericWarning | ErcCode::GenericError | ErcCode::UnresolvedVariable);
    if !generic && Kiid::parse(props[4]).is_none() {
        return None;
    }
    Some(code)
}

fn drc_marker(args: &Args) -> Result<&str, CommandError> {
    let marker = args.text("marker");
    if parse_drc_key(marker) && Violation::deserialize(marker).is_some() {
        Ok(marker)
    } else {
        Err(CommandError::argument("marker", "not the key of a DRC marker".to_string()))
    }
}

fn erc_marker(args: &Args) -> Result<&str, CommandError> {
    let marker = args.text("marker");
    parse_erc_key(marker).map(|_| marker).ok_or_else(|| CommandError::argument("marker", "not a marker key; use a key listed by erc.markers".to_string()))
}

fn severity_arg(args: &Args) -> i32 {
    match args.text("severity") {
        "ignore" => RPT_SEVERITY_IGNORE,
        "warning" => RPT_SEVERITY_WARNING,
        _ => RPT_SEVERITY_ERROR,
    }
}

fn drc_exclude(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let marker = drc_marker(args)?;
    edit_checks(commit, |checks| {
        checks.drc_exclusions.insert(marker.to_string(), args.text("comment").to_string());
    })
}

fn drc_include(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let marker = drc_marker(args)?;
    edit_checks(commit, |checks| {
        checks.drc_exclusions.remove(marker);
    })
}

fn drc_set_severity(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let code = DrcCode::from_settings_key(args.text("code"))
        .filter(|code| DrcCode::with_severities().contains(code))
        .ok_or_else(|| CommandError::argument("code", "not a design rules test with a severity".to_string()))?;
    let severity = match severity_arg(args) {
        RPT_SEVERITY_IGNORE => Severity::Ignore,
        RPT_SEVERITY_WARNING => Severity::Warning,
        _ => Severity::Error,
    };
    edit_checks(commit, |checks| {
        checks.drc_severities.insert(code, severity);
    })
}

fn erc_exclude(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let marker = erc_marker(args)?;
    edit_checks(commit, |checks| {
        checks.erc_exclusions.insert(marker.to_string(), args.text("comment").to_string());
    })
}

fn erc_include(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let marker = erc_marker(args)?;
    edit_checks(commit, |checks| {
        checks.erc_exclusions.remove(marker);
    })
}

fn erc_set_severity(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let code = ErcCode::from_key(args.text("code"))
        .filter(|code| ErcCode::WITH_SEVERITIES.contains(code))
        .ok_or_else(|| CommandError::argument("code", "not an electrical rules test with a severity".to_string()))?;
    edit_checks(commit, |checks| {
        checks.erc_severities.insert(code, severity_arg(args));
    })
}
