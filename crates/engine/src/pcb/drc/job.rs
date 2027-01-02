// Port of KiCad 10.0.8 pcbnew/pcbnew_jobs_handler.cpp (JobExportDrc), with the board load of
// pcbnew/python/scripting/pcbnew_scripting_helpers.cpp (LoadBoard), the connectivity step of
// pcbnew/drc/drc_cache_generator.cpp, the schematic read of eeschema/eeschema.cpp (readSchematicFromFile) and the
// messages of common/exceptions.cpp (PARSE_ERROR, FUTURE_FORMAT_ERROR).

use crate::io_error::IoError;
use crate::pcb::drc::report::note_unread;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::jobs::{Job, PcbDrc, RcFormat, RcUnits};
use crate::kiid::Kiid;
use crate::pcb::board_cache::{BoardCache, parse_cached};
use crate::libeval::units::EdaUnits;
use crate::project::drawing_sheet::DrawingSheet;
use crate::project::embedded_sheet::embedded_sheet_path;
use crate::project::env_vars::Environment;
use crate::project::project_file::ProjectFile;
use crate::sch::eeschema_helpers::{loaded_from, same_file, LoadedSchematic};
use crate::sch::hierarchy::{load_schematic, load_top_level_sheets, project_top_level_sheets, LoadError};
use crate::sch::netlist::with_loaded;
use crate::sch::netlist::xml::{XmlExporter, GNL_ALL, GNL_OPT_KICAD};
use crate::sch::netlist::xnode::Syntax;
use crate::sch::SchError;
use crate::sexpr::{ParseError, ParseErrorKind};

use super::super::board::Board;
use super::super::component_class::{combined_component_classes, ComponentClassSettings};
use super::super::connectivity::algo::cache_zone_triangulations;
use super::super::connectivity::{build_connectivity, ConnectivityData};
use super::super::design_settings::BoardDesignSettings;
use super::super::export::jobs::{absolute, ensure_path_exists, full_output_path, JobOutcome, ERR_INVALID_INPUT_FILE, ERR_INVALID_OUTPUT_CONFLICT, OK};
use super::super::export::{BoardFile, DateTime, Reporter, Severity};
use super::super::expr::ExprBoard;
use super::super::length_delay::length_delay_calculation::LengthDelayCalculation;
use super::super::length_delay::tuning_profiles::read_tuning_profiles;
use crate::router::pns_kicad_iface::length_board;
use super::super::lexer::PcbError;
use super::super::net_settings::NetSettings;
use super::super::netlist_reader::{read_netlist, Netlist};
use super::super::text_vars;
use super::super::write_board;
use super::super::zone::TeardropType;
use super::super::zone_fill::{fill_board_zones, refused_zone_warning, FillReport, MAX_REFILL_ITERATIONS};
use super::engine::{DrcEngine, RulesError};
use super::phase::phase;
use super::library_parity::FootprintLibraries;
use super::provider::{BoardState, RunOptions};
use super::report::{effective_exclusions, resolve_exclusions, Providers, ReportContext};
use super::run::run_tests;

pub const ERR_RC_VIOLATIONS: i32 = 5;

const ERR_EXCEPTION: i32 = -1;

pub fn run(job: &Job) -> Option<JobOutcome> {
    let Job::PcbDrc(job) = job else { return None };
    let mut reporter = Reporter::default();
    let code = job_export_drc(job, &mut reporter);
    Some(JobOutcome { code, reporter })
}

fn future_format_text(required_version: &str, required_generator: &str) -> String {
    let head = "KiCad was unable to open this file because it was created with a more recent version than the one you are running.\n\n";
    if required_generator.is_empty() {
        format!("{head}To open it you will need to upgrade KiCad to a version dated {required_version} or later.")
    } else {
        format!("{head}To open it you will need to upgrade KiCad to version {required_generator} or later (file format dated {required_version} or later).")
    }
}

fn dsn_problem(message: &str) -> String {
    message.replace("'('", "''(''").replace("')'", "'')''")
}

fn header_generator_version(text: &str) -> String {
    let Some(start) = text.find("(generator_version") else { return String::new() };
    let rest = text[start + "(generator_version".len()..].trim_start();
    match rest.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next().unwrap_or_default().to_string(),
        None => rest.split([')', ' ']).next().unwrap_or_default().to_string(),
    }
}

fn board_load_error(error: &PcbError, source: &str, text: &str) -> String {
    const NEWER: &str = "this file was written by a newer KiCad (format ";
    if let Some(rest) = error.message.strip_prefix(NEWER) {
        let version = rest.split(')').next().unwrap_or_default();
        return future_format_text(version, &header_generator_version(text));
    }
    format!("{} in '{source}', line {}, offset {}.", dsn_problem(&error.message), error.line, error.offset + 1)
}

fn read_board(cache: Option<&BoardCache>, path: &Path) -> Result<Board, String> {
    parse_cached(cache, path, || {
        let bytes = fs::read(path).map_err(|_| format!("Unable to open {} for reading.", path.display()))?;
        let text = crate::richio::utf8_text(&bytes);
        let unchanged = matches!(text, std::borrow::Cow::Borrowed(_));
        super::super::parse_board(&text).map(|board| (board, unchanged)).map_err(|error| board_load_error(&error, &path.to_string_lossy(), &text))
    })
}

fn schematic_load_error(error: &LoadError) -> String {
    match error {
        LoadError::Parse { error: SchError::FutureFormat { version, generator_version }, .. } => {
            future_format_text(&version.to_string(), generator_version)
        }
        LoadError::Parse { file, error: SchError::Syntax(ParseError { offset, kind: ParseErrorKind::NoRootList }) } => {
            let text = fs::read(file).unwrap_or_default();
            let before = &text[..*offset];
            let line = before.iter().filter(|&&byte| byte == b'\n').count() + 1;
            let column = offset - before.iter().rposition(|&byte| byte == b'\n').map_or(0, |newline| newline + 1) + 1;
            format!("Expecting ''('' in '{}', line {line}, offset {column}.", file.display())
        }
        LoadError::Parse { file, error } =>format!("{} in '{}'.", dsn_problem(&error.to_string()), file.display()),
        LoadError::Io { error, .. } => error.to_string(),
    }
}

fn log_time() -> String {
    let now = DateTime::now();
    format!("{:02}:{:02}:{:02}", now.hour, now.minute, now.second)
}

#[derive(Clone)]
pub struct BoardSettings {
    design: BoardDesignSettings,
    net_settings: NetSettings,
    footprint_libraries: FootprintLibraries,
}

impl BoardSettings {
    fn load(project: Option<&ProjectFile>, board: &Board, full: &Path) -> BoardSettings {
        BoardSettings {
            design: BoardDesignSettings::load(project, board),
            net_settings: NetSettings::load(project, &board.legacy),
            footprint_libraries: FootprintLibraries::load(full.parent().unwrap_or(Path::new(""))),
        }
    }

    pub fn for_board(path: &Path, board: &Board, project: Option<&ProjectFile>) -> BoardSettings {
        BoardSettings::load(project, board, &absolute(path))
    }
}

pub struct DrcBoard {
    pub path: PathBuf,
    pub board: Board,
    pub project: Option<ProjectFile>,
    pub design: BoardDesignSettings,
    pub net_settings: NetSettings,
    pub connectivity: ConnectivityData,
    pub state: BoardState,
}

impl DrcBoard {
    pub fn load(path: &Path) -> Result<DrcBoard, String> {
        DrcBoard::load_in(None, path)
    }

    pub fn load_in(cache: Option<&BoardCache>, path: &Path) -> Result<DrcBoard, String> {
        let mut board = read_board(cache, path)?;
        text_vars::set_project(&mut board, path);
        let full = absolute(path);
        let ((project, settings), ()) = rayon::join(
            || {
                let project = fs::read_to_string(full.with_extension("kicad_pro")).ok().and_then(|text| ProjectFile::load(&text).ok());
                let settings = BoardSettings::load(project.as_ref(), &board, &full);
                (project, settings)
            },
            || cache_zone_triangulations(&board),
        );
        Ok(DrcBoard::with_settings(path, board, project, settings))
    }

    pub fn new(path: &Path, board: Board, project: Option<ProjectFile>) -> DrcBoard {
        DrcBoard::keeping(path, board, project, None)
    }

    pub(crate) fn keeping(path: &Path, mut board: Board, project: Option<ProjectFile>, kept: Option<(ConnectivityData, bool)>) -> DrcBoard {
        let full = absolute(path);
        let loading = phase("load: settings and triangulations");
        let (settings, ()) = rayon::join(|| BoardSettings::load(project.as_ref(), &board, &full), || cache_zone_triangulations(&board));
        drop(loading);
        let Some((mut connectivity, carried)) = kept else { return DrcBoard::with_settings(path, board, project, settings) };
        let propagating = phase("load: kept connectivity");
        connectivity.propagate_nets(&mut board);
        if carried {
            connectivity.rebuild_ratsnest_as_built(&mut board);
        }
        drop(propagating);
        DrcBoard::with_connectivity(path, board, project, settings, connectivity)
    }

    pub fn with_loaded_settings(path: &Path, mut board: Board, project: Option<ProjectFile>, settings: BoardSettings, keep_nets: bool, carried: Option<ConnectivityData>) -> DrcBoard {
        let triangulating = phase("load: zone triangulations");
        cache_zone_triangulations(&board);
        drop(triangulating);
        let propagating = phase("load: connectivity");
        let connectivity = match (keep_nets, carried) {
            (true, _) => ConnectivityData::build_keeping_nets(&mut board),
            (false, None) => ConnectivityData::build_before_ratsnest(&mut board).0,
            (false, Some(mut carried)) => {
                carried.propagate_nets_before_ratsnest(&mut board);
                carried.renumber_when_mostly_deleted();
                carried
            }
        };
        drop(propagating);
        let _state = phase("load: state");
        DrcBoard::with_connectivity(path, board, project, settings, connectivity)
    }

    fn with_settings(path: &Path, mut board: Board, project: Option<ProjectFile>, settings: BoardSettings) -> DrcBoard {
        let connecting = phase("load: board connectivity");
        let connectivity = build_connectivity(&mut board);
        drop(connecting);
        let _state = phase("load: state");
        DrcBoard::with_connectivity(path, board, project, settings, connectivity)
    }

    fn with_connectivity(path: &Path, mut board: Board, project: Option<ProjectFile>, settings: BoardSettings, connectivity: ConnectivityData) -> DrcBoard {
        let BoardSettings { design, net_settings, footprint_libraries } = settings;
        design.write_margins_to(&mut board);
        let profiles = project.as_ref().map(read_tuning_profiles).unwrap_or_default();
        let mut length_calculation = LengthDelayCalculation::new(length_board(&board, &design));
        length_calculation.synchronize_tuning_profile_properties(&profiles);
        let tuning_profile_names = profiles.into_iter().map(|profile| profile.profile_name).filter(|name| !name.is_empty()).collect();
        let state = BoardState {
            isolated_islands: BTreeMap::new(),
            unconnected: Vec::new(),
            netlist: None,
            footprint_libraries,
            tuning_profile_names,
            board_uuid: Kiid::random(),
            length_calculation,
            drawing_sheet: None,
        };
        DrcBoard { path: path.to_path_buf(), board, project, design, net_settings, connectivity, state }
    }

    pub fn from_board(mut board: Board) -> DrcBoard {
        let design = BoardDesignSettings::load(None, &board);
        let net_settings = NetSettings::load(None, &board.legacy);
        let connectivity = build_connectivity(&mut board);
        let state = BoardState {
            isolated_islands: BTreeMap::new(),
            unconnected: Vec::new(),
            netlist: None,
            footprint_libraries: FootprintLibraries::default(),
            tuning_profile_names: Default::default(),
            board_uuid: Kiid::random(),
            length_calculation: LengthDelayCalculation::new(length_board(&board, &design)),
            drawing_sheet: None,
        };
        DrcBoard { path: PathBuf::new(), board, project: None, design, net_settings, connectivity, state }
    }

    pub fn rebuild_connectivity(&mut self) {
        self.connectivity = ConnectivityData::default();
        self.connectivity = ConnectivityData::build(&mut self.board);
        self.finish_connectivity();
    }

    pub fn finish_connectivity(&mut self) {
        self.find_isolated_islands();
        self.state.unconnected = self.connectivity.unconnected_edges();
    }

    pub fn find_isolated_islands(&mut self) {
        let mut map = BTreeMap::new();
        for (index, zone) in (0..).zip(self.board.zones.iter()) {
            if !zone.is_rule_area && zone.teardrop_type == TeardropType::None {
                let layers: &mut BTreeMap<_, _> = map.entry(index).or_default();
                for layer in zone.layers.seq() {
                    layers.insert(layer, Default::default());
                }
            }
        }
        self.connectivity.fill_isolated_islands_map(&mut self.board, &mut map);
        self.state.isolated_islands = map;
    }

    pub fn expr_board(&self) -> ExprBoard<'_> {
        self.expr_board_carrying(&[])
    }

    pub fn expr_board_carrying(&self, carried: &[Option<std::sync::Arc<super::geometry::Courtyard>>]) -> ExprBoard<'_> {
        let building = phase("expr: board");
        let mut board = ExprBoard::carrying_courtyards(&self.board, &self.design, &self.net_settings, &self.connectivity, carried);
        drop(building);
        let _classes = phase("expr: component classes");
        let classes = combined_component_classes(&board, &ComponentClassSettings::load(self.project.as_ref()));
        board.set_component_classes(classes);
        board
    }

    pub fn engine(&self, board: &ExprBoard) -> DrcEngine {
        self.checked_engine(board).0
    }

    fn checked_engine(&self, board: &ExprBoard) -> (DrcEngine, Option<RulesError>) {
        let rules = absolute(&self.path).with_extension("kicad_dru");
        DrcEngine::new(board, rules.exists().then_some(rules.as_path()))
    }

    pub fn engine_with_rules(&self, board: &ExprBoard, rules_text: Option<&str>, rules_name: &str) -> DrcEngine {
        DrcEngine::with_rules_text(board, rules_text, rules_name).0
    }

    pub fn refill_zones(&mut self) -> FillReport {
        fill_board_zones(&mut self.board, &absolute(&self.path))
    }
}

pub fn refill_warning(max_iterations: usize) -> String {
    format!(
        "{}: Warning: Zone fills may be incorrect: iterative refill did not converge after {max_iterations} passes.\n\nThis can happen with complex overlapping zones.  Consider simplifying your zones.\n",
        log_time()
    )
}

pub fn schematic_netlist(schematic: &Path) -> Result<Netlist, IoError> {
    let loaded = read_schematic_from_file(schematic)?;
    with_loaded(&loaded, |netlist| read_netlist(XmlExporter::new(netlist).make_root(GNL_ALL | GNL_OPT_KICAD, Syntax::Sexpr)).map_err(|error| IoError::new(error.0)))
}

fn read_schematic_from_file(file: &Path) -> Result<LoadedSchematic, LoadError> {
    let sch_file = std::path::absolute(file).map_err(|error| LoadError::Io { file: file.to_path_buf(), error })?;
    let pro = sch_file.with_extension("kicad_pro");
    let project_text = fs::read_to_string(&pro).ok();
    let project = project_text.as_deref().and_then(|text| ProjectFile::load(text).ok());
    let project_dir = sch_file.parent().map(Path::to_path_buf).unwrap_or_default();
    let stem = |path: &Path| path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let project_name = if project.is_some() { stem(&pro) } else { String::new() };
    let top_name = match (&project_text, &project) {
        (Some(text), Some(_)) => project_top_level_sheets(text, &project_dir, &project_name)
            .into_iter()
            .find(|info| same_file(&project_dir.join(&info.file_name), &sch_file))
            .map(|info| info.name)
            .filter(|name| !name.is_empty()),
        _ => None,
    };
    let schematic = load_top_level_sheets(&[(sch_file.clone(), Kiid::NIL)], &project_name)?;
    let instance_project = if project_name.is_empty() { stem(&sch_file) } else { project_name };
    Ok(loaded_from(schematic, vec![top_name.unwrap_or_else(|| "Root".to_string())], &instance_project, project, project_dir, false))
}

pub fn drawing_sheet_file(board: &Path, name: &str) -> PathBuf {
    let dir = absolute(board).parent().map(Path::to_path_buf).unwrap_or_default();
    dir.join(Environment::from_process().expand(name, true))
}

pub fn board_drawing_sheet(board: &Path, contents: &Board, project: Option<&ProjectFile>, reporter: &mut Reporter) -> DrawingSheet {
    let name = project.map(ProjectFile::board_drawing_sheet_file).unwrap_or_default();
    if name.is_empty() {
        return DrawingSheet::default_sheet();
    }
    let embedded = embedded_sheet_path(&name, |embedded| contents.embedded_files.get(embedded));
    let path = match embedded {
        Some((_, path)) => path,
        None => drawing_sheet_file(board, &name),
    };
    let loaded = match fs::read_to_string(&path) {
        Ok(text) => DrawingSheet::parse(&text).map_err(|error| error.to_string()),
        Err(_) => Err("File not found.".to_string()),
    };
    loaded.unwrap_or_else(|message| {
        reporter.report(format!("Error loading drawing sheet '{name}': {message}"), Severity::Error);
        DrawingSheet::default_sheet()
    })
}

fn incomplete_drc(error: &RulesError) -> String {
    let what = match error {
        RulesError::Parse(error) => format!("{} in '{}', line {}, offset {}.", error.message, error.source, error.line_number, error.offset),
        RulesError::Compile { rule, .. } => format!("Parse error in '{rule}', line 0, offset 0."),
    };
    format!("DRC incomplete: could not compile custom design rules.\n{what}\n")
}

fn job_export_drc(job: &PcbDrc, reporter: &mut Reporter) -> i32 {
    let input = Path::new(&job.rc.filename);
    crate::jobs::project_files::load_project(&job.rc.filename);
    let mut drc = match DrcBoard::load_in(job.base.board_cache.as_ref(), input) {
        Ok(drc) => drc,
        Err(failure) => {
            reporter.report(format!("Failed to load board: {failure}\n"), Severity::Error);
            return ERR_INVALID_INPUT_FILE;
        }
    };
    drc.state.drawing_sheet = Some(board_drawing_sheet(input, &drc.board, drc.project.as_ref(), reporter));
    if let Some(project) = drc.board.project.as_mut() {
        project.vars.text_vars.extend(job.base.var_overrides.iter().map(|(name, value)| (name.clone(), value.clone())));
    }
    drc.board.synchronize_properties();
    let board_file = BoardFile::new(&absolute(input));
    let mut base = job.base.clone();
    if base.output_path.is_empty() {
        let ext = if job.rc.format == RcFormat::Json { "json" } else { "rpt" };
        base.working_output_path = format!("{}-drc.{ext}", board_file.name());
    }
    let out_path = full_output_path(&base);
    if !ensure_path_exists(&out_path, true) {
        reporter.report("Failed to create output directory\n", Severity::Error);
        return ERR_INVALID_OUTPUT_CONFLICT;
    }
    let units = match job.rc.units {
        RcUnits::Inch => EdaUnits::Inch,
        RcUnits::Mils => EdaUnits::Mils,
        RcUnits::Mm => EdaUnits::Mm,
    };

    let mut check_parity = job.parity;
    if check_parity {
        let configured = if job.input_was_empty { Path::new("") } else { input };
        let mut schematic = configured.with_extension("kicad_sch");
        if !schematic.exists() {
            schematic = configured.with_extension("sch");
        }
        if !schematic.exists() {
            reporter.report("Failed to fetch schematic netlist for parity tests.\n", Severity::Error);
            reporter.report("Schematic parity tests require a fully annotated schematic.\n", Severity::Error);
            check_parity = false;
        } else {
            let project_name = if drc.project.is_some() { board_file.name() } else { String::new() };
            if let Err(error) = load_schematic(&schematic, &project_name) {
                reporter.report(format!("{}: Error: {}\n", log_time(), schematic_load_error(&error)), Severity::Error);
                return ERR_EXCEPTION;
            }
            match schematic_netlist(&schematic) {
                Ok(netlist) => drc.state.netlist = Some(std::sync::Arc::new(netlist)),
                Err(_) => {
                    reporter.report("Failed to fetch schematic netlist for parity tests.\n", Severity::Error);
                    check_parity = false;
                }
            }
        }
    }

    if job.refill_zones {
        let report = drc.refill_zones();
        if let Some(message) = report.rules_refusal("The zones were not refilled") {
            reporter.report(format!("{message}\n"), Severity::Error);
            return ERR_EXCEPTION;
        }
        if !report.refill_converged {
            reporter.report(refill_warning(MAX_REFILL_ITERATIONS), Severity::Warning);
        }
        for zone in report.refused {
            reporter.report(refused_zone_warning(zone), Severity::Warning);
        }
        drc.rebuild_connectivity();
    } else {
        drc.finish_connectivity();
    }
    let expr = drc.expr_board();
    let (engine, broken_rules) = drc.checked_engine(&expr);
    if let Some(error) = broken_rules.filter(|_| crate::backplane::compatible()) {
        reporter.report(incomplete_drc(&error), Severity::Error);
        return ERR_INVALID_INPUT_FILE;
    }
    let exclusions = effective_exclusions(&expr);
    let options = RunOptions { units, report_all_track_errors: job.report_all_track_errors, test_footprints: check_parity };
    let mut violations = run_tests(&engine, &expr, &drc.state, options, None);
    crate::pcb::flex::check::note_flex(&expr, drc.project.as_ref(), &mut violations);
    resolve_exclusions(&mut violations, &exclusions);
    note_unread(expr.board, &mut violations);

    let providers = Providers::new(&violations, &drc.design, job.rc.severity);
    reporter.report(format!("Found {} violations\n", providers.markers.len()), Severity::Info);
    reporter.report(format!("Found {} unconnected items\n", providers.ratsnest.len()), Severity::Info);
    if check_parity {
        reporter.report(format!("Found {} schematic parity issues\n", providers.parity.len()), Severity::Info);
    }
    let context = ReportContext::new(&expr, units, drc.state.board_uuid, board_file.full_name(), DateTime::now().iso8601());
    let report = if job.rc.format == RcFormat::Json {
        context.json_report(&violations, &providers, job.rc.severity)
    } else {
        context.text_report(&violations, &providers, job.rc.severity)
    };
    let shown = PathBuf::from(&out_path).to_string_lossy().into_owned();
    if crate::richio::write_text_output(out_path.as_ref(), report.as_bytes()).is_err() {
        reporter.report(format!("Unable to save DRC report to {shown}\n"), Severity::Error);
        return ERR_INVALID_OUTPUT_CONFLICT;
    }
    reporter.report(format!("Saved DRC Report to {shown}\n"), Severity::Action);
    if job.refill_zones && job.save_board {
        if crate::atomic_file::write_text(Path::new(&input), &write_board(&drc.board)).is_ok() {
            reporter.report("Saved board\n", Severity::Action);
        } else {
            reporter.report("Failed to save board.\n", Severity::Error);
            return ERR_INVALID_OUTPUT_CONFLICT;
        }
    }
    let any = !providers.markers.is_empty() || !providers.ratsnest.is_empty() || !providers.parity.is_empty();
    if job.rc.exit_code_violations && any {
        return ERR_RC_VIOLATIONS;
    }
    OK
}
