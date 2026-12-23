// Port of KiCad 10.0.8 pcbnew/pcbnew_jobs_handler.cpp (getBoard, loadOverrideDrawingSheet, convertLayerArg,
// JobExportSvg, JobExportDxf, JobExportPdf, JobExportPs, JobExportGerbers).

use crate::pcb::design_settings::BoardDesignSettings;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use rayon::prelude::*;

use crate::jobs::{
    DxfGenMode, ExportPcbDxf, FpExportSvg, ExportPcbGerbers, ExportPcbPdf, ExportPcbPos, ExportPcbPs, ExportPcbSvg, Job, JobBase, LayerRef, PcbPlot, PdfGenMode, PosFormat,
    PosSide, PsGenMode, SvgGenMode,
};
use crate::geom::V2;
use crate::kicad11::{Output, refused};
use crate::pcb::board::Board;
use crate::pcb::footprint::{Footprint, LibId};
use crate::pcb::board_cache::{BoardCache, parse_cached};
use crate::pcb::connectivity::{build_connectivity, layer_reads_connectivity, ConnectivityData};
use crate::pcb::export::jobs::{absolute, ensure_path_exists, fill_all_zones, full_output_path, native, output_file_path, JobOutcome, ERR_INVALID_INPUT_FILE, ERR_INVALID_OUTPUT_CONFLICT, ERR_UNKNOWN, OK};
use crate::pcb::export::{BoardFile, DateTime, Reporter, Severity};
use crate::pcb::layer::*;
use crate::pcb::units::mm_to_iu;
use crate::plot::PlotTextMode;
use crate::settings::layer_ids::{LAYER_FP_REFERENCES, LAYER_FP_TEXT, LAYER_FP_VALUES};
use crate::pcb::footprint_bbox::BoardVisibility;
use crate::project::drawing_sheet::DrawingSheet;
use crate::project::embedded_sheet::embedded_sheet_path;
use crate::project::local_settings::LocalSettings;
use crate::project::project_file::ProjectFile;

use crate::threads::DropLater;
use super::gerber_jobfile::GerberJobfileWriter;
use super::gerber_placefile::{place_file_name, PlacefileGerberWriter};
use super::layers::{plot_board_layers, seq_stackup_for_plotting, ui_order, PlotBoard, PlotConnectivity};
use super::params::PlotParams;
use super::pcb_plotter::{plot, plot_job_to_plot_opts, PlotJob, PlotNames};
use super::pcbplot::{build_plot_file_name, gerber_protel_extension};
use super::start::{start_plot_board, PlotPage, KICAD_VERSION};

pub fn run(job: &Job) -> Option<JobOutcome> {
    run_with_text_mode(job, PlotTextMode::Default)
}

pub fn run_with_text_mode(job: &Job, text_mode: PlotTextMode) -> Option<JobOutcome> {
    let mut reporter = Reporter::default();
    let code = match job {
        Job::ExportPcbSvg(job) => job_export_svg(job, &mut reporter),
        Job::ExportPcbDxf(job) => job_export_dxf(job, text_mode, &mut reporter),
        Job::ExportPcbPdf(job) => job_export_pdf(job, &[], &mut reporter),
        Job::ExportPcbPs(job) => job_export_ps(job, &mut reporter),
        Job::ExportPcbGerbers(job) => job_export_gerbers(job, &mut reporter),
        Job::ExportPcbPos(job) if job.format == PosFormat::Gerber => job_export_pos_gerber(job, &mut reporter),
        Job::FpExportSvg(job) => job_export_fp_svg(job, &mut reporter),
        _ => return None,
    };
    Some(JobOutcome { code, reporter })
}

pub struct LoadedBoard {
    pub board: Board,
    pub file: BoardFile,
    pub project: Option<ProjectFile>,
    pub drawing_sheet: DrawingSheet,
    pub visibility: BoardVisibility,
    pub connectivity: ConnectivityData,
    connected: bool,
    pub fab_line_width: i32,
    pub hidden_items: Vec<i32>,
}

impl LoadedBoard {
    pub fn plot_connectivity(&self) -> PlotConnectivity<'_> {
        if self.connected { PlotConnectivity::Built(&self.connectivity) } else { PlotConnectivity::Unbuilt }
    }

    pub fn plot_board<'a>(&'a self, variant: &'a str) -> PlotBoard<'a> {
        PlotBoard {
            board: &self.board,
            board_path: &self.file.path,
            project: self.project.as_ref(),
            drawing_sheet: &self.drawing_sheet,
            visibility: &self.visibility,
            connectivity: self.plot_connectivity(),
            variant,
            fab_line_width: self.fab_line_width,
            hidden_items: &self.hidden_items,
            kicad_version: Some(KICAD_VERSION),
        }
    }

    fn select_variant(&mut self, variant: &str) {
        if !variant.is_empty() {
            self.board.current_variant = variant.to_string();
        }
    }

    fn fill_all_zones(&mut self, reporter: &mut Reporter) -> Result<(), i32> {
        if !self.connected {
            build_connectivity(&mut self.board);
        }
        self.connectivity = fill_all_zones(&mut self.board, &self.file.path, reporter)?;
        self.connected = true;
        Ok(())
    }

    fn connect(&mut self) {
        if !self.connected {
            self.connectivity = build_connectivity(&mut self.board);
            self.connected = true;
        }
    }

    fn connect_for(&mut self, layers: &[PcbLayerId], common_layers: &[PcbLayerId]) {
        if layers.iter().chain(common_layers).any(|&layer| layer_reads_connectivity(layer)) {
            self.connect();
        }
    }

    pub fn load_override_drawing_sheet(&mut self, sheet_path: &str, reporter: &mut Reporter) {
        if sheet_path.is_empty() {
            return;
        }
        match load_drawing_sheet(&self.file.path, &self.board, sheet_path) {
            Some(sheet) => self.drawing_sheet = sheet,
            None => reporter.report(format!("Error loading drawing sheet '{sheet_path}'.\n"), Severity::Error),
        }
    }
}

fn load_drawing_sheet(board_path: &Path, board: &Board, name: &str) -> Option<DrawingSheet> {
    let embedded = embedded_sheet_path(name, |embedded| board.embedded_files.get(embedded).map(|file| (file.data_hash.clone(), file.compressed_encoded_data.clone())));
    let path = Path::new(name);
    let path = match embedded {
        Some((_, path)) => path,
        None if path.is_absolute() => path.to_path_buf(),
        None => board_path.parent().unwrap_or(Path::new("")).join(path),
    };
    fs::read_to_string(path).ok().and_then(|text| DrawingSheet::parse(&text).ok())
}

pub fn get_board(path: &str, reporter: &mut Reporter) -> Option<LoadedBoard> {
    read_board(None, path, reporter, true)
}

fn get_board_deferred(cache: Option<&BoardCache>, path: &str, reporter: &mut Reporter) -> Option<LoadedBoard> {
    read_board(cache, path, reporter, false)
}

fn read_board(cache: Option<&BoardCache>, path: &str, reporter: &mut Reporter, connect: bool) -> Option<LoadedBoard> {
    let file = Path::new(path);
    let loaded = parse_cached(cache, file, || {
        crate::richio::read_utf8_text(file)
            .map_err(|error| error.to_string())
            .and_then(|text| crate::pcb::parse_board(&text).map(|board| (board, true)).map_err(|error| error.to_string()))
    });
    match loaded {
        Ok(board) => {
            let project = fs::read_to_string(BoardFile::new(&absolute(file)).path.with_extension("kicad_pro"))
                .ok()
                .and_then(|text| ProjectFile::load(&text).ok());
            Some(loaded_with(board, file, project, connect))
        }
        Err(error) => {
            reporter.report(format!("Failed to load board: {error}\n"), Severity::Error);
            None
        }
    }
}

pub fn loaded_from(board: Board, file: &Path, project: Option<ProjectFile>) -> LoadedBoard {
    loaded_with(board, file, project, true)
}

fn loaded_with(mut board: Board, file: &Path, project: Option<ProjectFile>, connect: bool) -> LoadedBoard {
    crate::pcb::text_vars::set_project(&mut board, file);
    board.synchronize_properties();
    let board_file = BoardFile::new(&absolute(file));
    if let Some(project) = &project {
        board.design.max_error = project_max_error(project);
        BoardDesignSettings::load(Some(project), &board).write_margins_to(&mut board);
    }
    let connectivity = if connect { build_connectivity(&mut board) } else { ConnectivityData::default() };
    let fab_line_width = project_fab_line_width(project.as_ref());
    let sheet_name = project.as_ref().map(ProjectFile::board_drawing_sheet_file).unwrap_or_default();
    let drawing_sheet = if sheet_name.is_empty() { None } else { load_drawing_sheet(&board_file.path, &board, &sheet_name) };
    let drawing_sheet = drawing_sheet.unwrap_or_else(DrawingSheet::default_sheet);
    let mut local = fs::read_to_string(board_file.path.with_extension("kicad_prl"))
        .ok()
        .and_then(|text| LocalSettings::parse(&text).ok())
        .unwrap_or_else(|| LocalSettings::parse("{}").expect("an empty object is local settings"));
    local.set_legacy_view(board.legacy.visible_layers, board.legacy.visible_items.as_ref());
    let visibility = BoardVisibility::from_local_settings(&local);
    LoadedBoard { board, file: board_file, project, drawing_sheet, visibility, connectivity, connected: connect, fab_line_width, hidden_items: Vec::new() }
}

fn project_max_error(project: &ProjectFile) -> i32 {
    const ARC_HIGH_DEF: i32 = 5000;
    let Some(mm) = project.get("board.design_settings.rules.max_error").and_then(|v| v.as_f64()) else {
        return ARC_HIGH_DEF;
    };
    let value = (mm * 1e6).round() as i32;
    if !(100..=1_000_000).contains(&value) { ARC_HIGH_DEF } else { value }
}

fn project_fab_line_width(project: Option<&ProjectFile>) -> i32 {
    let width = project.and_then(|file| file.get("board.design_settings.defaults.fab_line_width").and_then(|v| v.as_f64()));
    mm_to_iu(width.unwrap_or(0.1))
}

pub fn convert_layer_arg(layer_string: &str, board: &Board, reporter: &mut Reporter) -> Vec<PcbLayerId> {
    let all_layers = all_layers_mask();
    let mut layer_user_masks: BTreeMap<String, Lset> = BTreeMap::new();
    let mut layer_masks: BTreeMap<String, Lset> = BTreeMap::new();
    let mut layer_gui_masks: BTreeMap<String, Lset> = BTreeMap::new();
    for layer in all_layers.seq() {
        layer_user_masks.insert(board.layer_name(layer), Lset::of(&[layer]));
        layer_masks.insert(layer.name(), Lset::of(&[layer]));
        layer_gui_masks.insert(layer.standard_name(), Lset::of(&[layer]));
    }
    layer_masks.insert("*".into(), all_layers);
    layer_masks.insert("*.Cu".into(), Lset::all_cu());
    layer_masks.insert("*In.Cu".into(), Lset::internal_cu());
    layer_masks.insert("F&B.Cu".into(), Lset::of(&[F_CU, B_CU]));
    layer_masks.insert("*.Adhes".into(), Lset::of(&[B_ADHES, F_ADHES]));
    layer_masks.insert("*.Paste".into(), Lset::of(&[B_PASTE, F_PASTE]));
    layer_masks.insert("*.Mask".into(), Lset::of(&[B_MASK, F_MASK]));
    layer_masks.insert("*.SilkS".into(), Lset::of(&[B_SILKS, F_SILKS]));
    layer_masks.insert("*.Fab".into(), Lset::of(&[B_FAB, F_FAB]));
    layer_masks.insert("*.CrtYd".into(), Lset::of(&[B_CRTYD, F_CRTYD]));
    layer_gui_masks.insert("*.Adhesive".into(), Lset::of(&[B_ADHES, F_ADHES]));
    layer_gui_masks.insert("*.Silkscreen".into(), Lset::of(&[B_SILKS, F_SILKS]));
    layer_gui_masks.insert("*.Courtyard".into(), Lset::of(&[B_CRTYD, F_CRTYD]));
    let mut layer_mask = Vec::new();
    if !layer_string.is_empty() {
        for token in layer_string.split(',') {
            let token = token.trim_matches(|c| c == ' ' || c == '\t' || c == '\r' || c == '\n');
            let set = layer_user_masks.get(token).or_else(|| layer_masks.get(token)).or_else(|| layer_gui_masks.get(token));
            match set {
                Some(set) => layer_mask.extend(set.seq()),
                None => reporter.report(format!("Invalid layer name '{token}'\n"), Severity::Info),
            }
        }
    }
    layer_mask
}

pub fn all_layers_mask() -> Lset {
    let mut set = Lset::EMPTY;
    for id in 0..PCB_LAYER_ID_COUNT {
        set.set(PcbLayerId(id));
    }
    set
}

pub fn resolve_layer_refs(refs: &[LayerRef]) -> Vec<PcbLayerId> {
    refs.iter()
        .filter_map(|r| match r {
            LayerRef::Name(name) => PcbLayerId::name_to_layer(name),
            LayerRef::Id(id) => Some(PcbLayerId(*id as i32)),
        })
        .collect()
}

fn job_export_pos_gerber(job: &ExportPcbPos, reporter: &mut Reporter) -> i32 {
    let Some(loaded) = read_board(job.base.board_cache.as_ref(), &job.filename, reporter, true) else { return ERR_INVALID_INPUT_FILE };
    let loaded = DropLater::new(loaded);
    if refused(&loaded.board.unread(), Output::PartsList, reporter) || job.gerber_board_edge && refused(&loaded.board.unread(), Output::BoardOutline, reporter) {
        return ERR_INVALID_OUTPUT_CONFLICT;
    }
    let out_path = output_file_path(&job.base, &loaded.file, "gbr");
    if !ensure_path_exists(&out_path, true) {
        reporter.report("Failed to create output directory\n", Severity::Error);
        return ERR_INVALID_OUTPUT_CONFLICT;
    }
    let date = DateTime::now();
    let mut exporter = PlacefileGerberWriter::new(&loaded.board, &loaded.file.path);
    exporter.set_variant(&job.variant);
    for (side, layer, label) in [(PosSide::Front, F_CU, "front"), (PosSide::Back, B_CU, "back")] {
        if job.side != side && job.side != PosSide::Both {
            continue;
        }
        let mut path = out_path.clone();
        if job.side == PosSide::Both || !job.naked_filename {
            path = place_file_name(&out_path, layer);
        }
        if exporter.create_place_file(&path, layer, job.gerber_board_edge, job.exclude_dnp, job.exclude_bom, &date).is_none() {
            return ERR_INVALID_OUTPUT_CONFLICT;
        }
        reporter.report(format!("Wrote {label} position data to '{}'.\n", native(&path)), Severity::Action);
    }
    OK
}

const ERR_ARGS: i32 = 1;

fn job_plot_layers(plot: &PcbPlot, board: &Board, reporter: &mut Reporter) -> (Vec<PcbLayerId>, Vec<PcbLayerId>) {
    let mut plot_layer_sequence = resolve_layer_refs(&plot.plot_layer_sequence);
    let mut plot_on_all_layers_sequence = resolve_layer_refs(&plot.plot_on_all_layers_sequence);
    if let Some(arg_layers) = &plot.arg_layers {
        plot_layer_sequence = convert_layer_arg(arg_layers, board, reporter);
    }
    if let Some(arg_common) = &plot.arg_common_layers {
        plot_on_all_layers_sequence = convert_layer_arg(arg_common, board, reporter);
    }
    (plot_layer_sequence, plot_on_all_layers_sequence)
}

fn job_plot_output_path(base: &JobBase, loaded: &mut LoadedBoard, drawing_sheet: &str, single: bool, ext: &str, reporter: &mut Reporter) -> PathBuf {
    let mut base = base.clone();
    if single && base.output_path.is_empty() {
        base.working_output_path = format!("{}.{ext}", loaded.file.name());
    }
    loaded.load_override_drawing_sheet(drawing_sheet, reporter);
    full_output_path(&base)
}

fn no_layers(reporter: &mut Reporter) -> i32 {
    reporter.report("At least one layer must be specified\n", Severity::Error);
    ERR_ARGS
}

fn output_directory_failed(reporter: &mut Reporter) -> i32 {
    reporter.report("Failed to create output directory\n", Severity::Error);
    ERR_INVALID_OUTPUT_CONFLICT
}

fn job_export_svg(job: &ExportPcbSvg, reporter: &mut Reporter) -> i32 {
    let Some(loaded) = get_board_deferred(job.base.board_cache.as_ref(), &job.plot.filename, reporter) else { return ERR_INVALID_INPUT_FILE };
    let loaded = DropLater::new(loaded);
    plot_svg(job, loaded, reporter)
}

pub fn export_svg_of(job: &ExportPcbSvg, loaded: LoadedBoard) -> JobOutcome {
    let mut reporter = Reporter::default();
    let code = plot_svg(job, DropLater::new(loaded), &mut reporter);
    JobOutcome { code, reporter }
}

fn plot_svg(job: &ExportPcbSvg, mut loaded: DropLater<LoadedBoard>, reporter: &mut Reporter) -> i32 {
    loaded.select_variant(&job.plot.variant);
    let single = job.gen_mode == SvgGenMode::Single;
    let out_path = job_plot_output_path(&job.base, &mut loaded, &job.plot.drawing_sheet, single, "svg", reporter);
    if !ensure_path_exists(&out_path, single) {
        return output_directory_failed(reporter);
    }
    if job.plot.check_zones_before_plot {
        if let Err(code) = loaded.fill_all_zones(reporter) {
            return code;
        }
    }
    let (layers, common_layers) = job_plot_layers(&job.plot, &loaded.board, reporter);
    if layers.is_empty() {
        return no_layers(reporter);
    }
    if refused(&loaded.board.unread(), Output::Plot(&[layers.as_slice(), &common_layers].concat()), reporter) {
        return ERR_INVALID_OUTPUT_CONFLICT;
    }
    let mut plot_opts = PlotParams::default();
    plot_job_to_plot_opts(&mut plot_opts, &PlotJob::Svg(job), &layers, &common_layers, reporter);
    let names = if single { PlotNames::from_overrides(&job.base) } else { PlotNames::default() };
    loaded.connect_for(&layers, &common_layers);
    if !plot(&mut loaded, &job.plot.variant, &mut plot_opts, &out_path, &layers, &common_layers, single, &names, reporter) {
        return ERR_UNKNOWN;
    }
    OK
}

fn job_export_dxf(job: &ExportPcbDxf, text_mode: PlotTextMode, reporter: &mut Reporter) -> i32 {
    let Some(loaded) = get_board_deferred(job.base.board_cache.as_ref(), &job.plot.filename, reporter) else { return ERR_INVALID_INPUT_FILE };
    let mut loaded = DropLater::new(loaded);
    loaded.select_variant(&job.plot.variant);
    let (layers, common_layers) = job_plot_layers(&job.plot, &loaded.board, reporter);
    if layers.is_empty() {
        return no_layers(reporter);
    }
    if refused(&loaded.board.unread(), Output::Plot(&[layers.as_slice(), &common_layers].concat()), reporter) {
        return ERR_INVALID_OUTPUT_CONFLICT;
    }
    let single = job.gen_mode == DxfGenMode::Single;
    let out_path = job_plot_output_path(&job.base, &mut loaded, &job.plot.drawing_sheet, single, "dxf", reporter);
    if !ensure_path_exists(&out_path, single) {
        return output_directory_failed(reporter);
    }
    if job.plot.check_zones_before_plot {
        if let Err(code) = loaded.fill_all_zones(reporter) {
            return code;
        }
    }
    let mut plot_opts = PlotParams::default();
    plot_job_to_plot_opts(&mut plot_opts, &PlotJob::Dxf(job), &layers, &common_layers, reporter);
    plot_opts.text_mode = text_mode;
    let names = if single { PlotNames::from_overrides(&job.base) } else { PlotNames::default() };
    loaded.connect_for(&layers, &common_layers);
    if !plot(&mut loaded, &job.plot.variant, &mut plot_opts, &out_path, &layers, &common_layers, single, &names, reporter) {
        return ERR_UNKNOWN;
    }
    OK
}

pub fn run_print_pdf(job: &ExportPcbPdf, hidden_items: &[i32]) -> JobOutcome {
    let mut reporter = Reporter::default();
    let code = job_export_pdf(job, hidden_items, &mut reporter);
    JobOutcome { code, reporter }
}

fn job_export_pdf(job: &ExportPcbPdf, hidden_items: &[i32], reporter: &mut Reporter) -> i32 {
    let Some(loaded) = get_board_deferred(job.base.board_cache.as_ref(), &job.plot.filename, reporter) else { return ERR_INVALID_INPUT_FILE };
    let mut loaded = DropLater::new(loaded);
    loaded.select_variant(&job.plot.variant);
    let (layers, common_layers) = job_plot_layers(&job.plot, &loaded.board, reporter);
    let plot_all_layers_one_file = job.pdf_gen_mode == PdfGenMode::AllLayersOneFile;
    if layers.is_empty() {
        return no_layers(reporter);
    }
    if refused(&loaded.board.unread(), Output::Plot(&[layers.as_slice(), &common_layers].concat()), reporter) {
        return ERR_INVALID_OUTPUT_CONFLICT;
    }
    let output_is_single = plot_all_layers_one_file || job.pdf_single;
    let out_path = job_plot_output_path(&job.base, &mut loaded, &job.plot.drawing_sheet, output_is_single, "pdf", reporter);
    let mut plot_opts = PlotParams::default();
    plot_job_to_plot_opts(&mut plot_opts, &PlotJob::Pdf(job), &layers, &common_layers, reporter);
    plot_opts.plot_reference &= !hidden_items.contains(&LAYER_FP_REFERENCES);
    plot_opts.plot_value &= !hidden_items.contains(&LAYER_FP_VALUES);
    plot_opts.plot_fp_text = !hidden_items.contains(&LAYER_FP_TEXT);
    loaded.hidden_items = hidden_items.to_vec();
    if !ensure_path_exists(&out_path, output_is_single) {
        return output_directory_failed(reporter);
    }
    if job.plot.check_zones_before_plot {
        if let Err(code) = loaded.fill_all_zones(reporter) {
            return code;
        }
    }
    let names = if plot_all_layers_one_file { PlotNames::from_overrides(&job.base) } else { PlotNames::default() };
    loaded.connect_for(&layers, &common_layers);
    if !plot(&mut loaded, &job.plot.variant, &mut plot_opts, &out_path, &layers, &common_layers, output_is_single, &names, reporter) {
        return ERR_UNKNOWN;
    }
    OK
}

fn job_export_ps(job: &ExportPcbPs, reporter: &mut Reporter) -> i32 {
    let Some(loaded) = get_board_deferred(job.base.board_cache.as_ref(), &job.plot.filename, reporter) else { return ERR_INVALID_INPUT_FILE };
    let mut loaded = DropLater::new(loaded);
    loaded.select_variant(&job.plot.variant);
    let (layers, common_layers) = job_plot_layers(&job.plot, &loaded.board, reporter);
    if layers.is_empty() {
        return no_layers(reporter);
    }
    if refused(&loaded.board.unread(), Output::Plot(&[layers.as_slice(), &common_layers].concat()), reporter) {
        return ERR_INVALID_OUTPUT_CONFLICT;
    }
    let single = job.gen_mode == PsGenMode::Single;
    let out_path = job_plot_output_path(&job.base, &mut loaded, &job.plot.drawing_sheet, single, "ps", reporter);
    if !ensure_path_exists(&out_path, single) {
        return output_directory_failed(reporter);
    }
    if job.plot.check_zones_before_plot {
        if let Err(code) = loaded.fill_all_zones(reporter) {
            return code;
        }
    }
    let mut plot_opts = PlotParams::default();
    plot_job_to_plot_opts(&mut plot_opts, &PlotJob::Ps(job), &layers, &common_layers, reporter);
    let names = if single { PlotNames::from_overrides(&job.base) } else { PlotNames::default() };
    loaded.connect_for(&layers, &common_layers);
    if !plot(&mut loaded, &job.plot.variant, &mut plot_opts, &out_path, &layers, &common_layers, single, &names, reporter) {
        return ERR_UNKNOWN;
    }
    OK
}

struct GerberLayerPlan {
    layer: PcbLayerId,
    layer_name: String,
    plot_sequence: Vec<PcbLayerId>,
    plot_opts: PlotParams,
    path: PathBuf,
    reporter: Reporter,
}

fn job_export_gerbers(job: &ExportPcbGerbers, reporter: &mut Reporter) -> i32 {
    let Some(loaded) = get_board_deferred(job.base.board_cache.as_ref(), &job.plot.filename, reporter) else { return ERR_INVALID_INPUT_FILE };
    let mut loaded = DropLater::new(loaded);
    loaded.select_variant(&job.plot.variant);
    loaded.load_override_drawing_sheet(&job.plot.drawing_sheet, reporter);
    let out_path = full_output_path(&job.base);
    if !ensure_path_exists(&out_path, false) {
        reporter.report("Failed to create output directory\n", Severity::Error);
        return ERR_INVALID_OUTPUT_CONFLICT;
    }
    if job.plot.check_zones_before_plot {
        if let Err(code) = loaded.fill_all_zones(reporter) {
            return code;
        }
    }
    let (plot_layer_sequence, plot_on_all_layers_sequence, verbatim_sequence, layers_to_plot) = {
        let board = &loaded.board;
        let mut plot_layer_sequence = resolve_layer_refs(&job.plot.plot_layer_sequence);
        let mut plot_on_all_layers_sequence = resolve_layer_refs(&job.plot.plot_on_all_layers_sequence);
        let mut has_layer_list_specified = false;
        if let Some(arg_layers) = &job.plot.arg_layers {
            if !arg_layers.is_empty() {
                plot_layer_sequence = convert_layer_arg(arg_layers, board, reporter);
                has_layer_list_specified = true;
            } else {
                plot_layer_sequence = seq_stackup_for_plotting(all_layers_mask());
            }
        }
        if let Some(arg_common) = &job.plot.arg_common_layers {
            plot_on_all_layers_sequence = convert_layer_arg(arg_common, board, reporter);
        }
        let board_plot_options = &board.plot_params;
        if job.use_board_plot_params {
            let plot_layers = board_plot_options
                .layer_selection
                .without(Lset::all_cu())
                .or(board.enabled_layers.and(Lset::all_cu()));
            plot_layer_sequence = seq_stackup_for_plotting(plot_layers);
            plot_on_all_layers_sequence = board_plot_options.plot_on_all_layers.seq();
        } else if plot_layer_sequence.is_empty() && !has_layer_list_specified {
            plot_layer_sequence = seq_stackup_for_plotting(board.enabled_layers);
        }
        let verbatim_sequence = job.plot_sequence.as_ref().map(|names| convert_layer_arg(names, board, reporter)).filter(|sequence| !sequence.is_empty());
        if let Some(sequence) = &verbatim_sequence {
            plot_layer_sequence = vec![sequence[0]];
        }
        let layers_to_plot = if verbatim_sequence.is_some() { Lset::of(&plot_layer_sequence) } else { Lset::of(&plot_layer_sequence).and(board.enabled_layers) };
        (plot_layer_sequence, plot_on_all_layers_sequence, verbatim_sequence, layers_to_plot)
    };
    let verbatim_layers = verbatim_sequence.as_deref().unwrap_or(&[]);
    let plotted: Vec<PcbLayerId> = layers_to_plot.seq().into_iter().chain(verbatim_layers.iter().copied()).collect();
    if refused(&loaded.board.unread(), Output::Plot(&[plotted.as_slice(), &plot_on_all_layers_sequence].concat()), reporter) {
        return ERR_INVALID_OUTPUT_CONFLICT;
    }
    if job.create_jobs_file {
        loaded.connect();
    } else {
        loaded.connect_for(&plotted, &plot_on_all_layers_sequence);
    }
    let board = &loaded.board;
    let board_plot_options = &board.plot_params;
    let mut jobfile_writer = GerberJobfileWriter::new(board, &loaded.file, loaded.project.as_ref(), loaded.plot_connectivity());
    let date = DateTime::now();
    let ctx = loaded.plot_board(&job.plot.variant);
    let sheet_name = job.base.var_overrides.get("SHEETNAME").map(String::as_str).unwrap_or("");
    let sheet_path = job.base.var_overrides.get("SHEETPATH").map(String::as_str).unwrap_or("");
    let page = PlotPage { sheet_name, sheet_path, page_name: "1", page_number: "", page_count: 1 };
    let mut exit_code = OK;
    let mut plans = Vec::new();
    for layer in ui_order(layers_to_plot) {
        let mut layer_reporter = Reporter::default();
        let mut plot_sequence = vec![layer];
        for &layer_all in &plot_on_all_layers_sequence {
            if !plot_sequence.contains(&layer_all) {
                plot_sequence.push(layer_all);
            }
        }
        if let Some(sequence) = &verbatim_sequence {
            plot_sequence = sequence.clone();
        }
        let mut layer_name = board.layer_name(layer);
        let plot_opts = if job.use_board_plot_params {
            board_plot_options.clone()
        } else {
            let mut opts = PlotParams::default();
            plot_job_to_plot_opts(&mut opts, &PlotJob::Gerber(job), &plot_layer_sequence, &plot_on_all_layers_sequence, &mut layer_reporter);
            opts
        };
        let file_ext = if plot_opts.use_gerber_protel_extensions { gerber_protel_extension(layer) } else { "gbr".to_string() };
        let path = build_plot_file_name(&loaded.file.name(), &out_path, &layer_name, &file_ext);
        let full_name = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        jobfile_writer.add_gbr_file(layer, &full_name);
        if let Some(value) = job.base.var_overrides.get("LAYER") {
            layer_name = value.clone();
        }
        plans.push(GerberLayerPlan { layer, layer_name, plot_sequence, plot_opts, path, reporter: layer_reporter });
    }
    let results: Vec<(bool, bool)> = plans
        .par_iter()
        .map(|plan| match start_plot_board(&ctx, &plan.plot_opts, plan.layer, &plan.layer_name, &plan.path, &page, &date) {
            Some(mut plotter) => {
                plot_board_layers(&mut plotter, &ctx, &plan.plot_sequence, &plan.plot_opts);
                plotter.p().end_plot();
                (true, plotter.write_output(&plan.path).is_ok())
            }
            None => (false, false),
        })
        .collect();
    for (plan, (started, written)) in plans.into_iter().zip(results) {
        reporter.messages.extend(plan.reporter.messages);
        if started {
            reporter.report(format!("Plotted to '{}'.\n", native(&plan.path)), Severity::Action);
        }
        if !written {
            reporter.report(format!("Failed to plot to '{}'.\n", native(&plan.path)), Severity::Error);
            exit_code = ERR_INVALID_OUTPUT_CONFLICT;
        }
    }
    if job.create_jobs_file {
        let path = build_plot_file_name(&loaded.file.name(), &out_path, "job", "gbrjob");
        jobfile_writer.create_job_file(&path, &date);
    }
    exit_code
}

fn load_footprint_library(library_path: &Path) -> Result<BTreeMap<String, Footprint>, String> {
    let entries = fs::read_dir(library_path).map_err(|_| format!("Footprint library '{}' not found.", native(library_path)))?;
    let mut footprints = BTreeMap::new();
    let mut cache_error = String::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("kicad_mod")) {
            continue;
        }
        let parsed = crate::richio::read_utf8_text(&path)
            .map_err(|error| error.to_string())
            .and_then(|text| crate::pcb::parse_footprint(&text).map_err(|error| error.to_string()));
        match parsed {
            Ok(mut footprint) => {
                let fp_name = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
                footprint.fpid = LibId { library: String::new(), item: fp_name.clone() };
                footprints.insert(fp_name, footprint);
            }
            Err(error) => {
                if !cache_error.is_empty() {
                    cache_error += "\n\n";
                }
                cache_error += &format!("Unable to read file '{}'\n{error}", native(&path));
            }
        }
    }
    if cache_error.is_empty() { Ok(footprints) } else { Err(cache_error) }
}

fn job_export_fp_svg(job: &FpExportSvg, reporter: &mut Reporter) -> i32 {
    let mut layers = resolve_layer_refs(&job.plot.plot_layer_sequence);
    if let Some(arg_layers) = &job.plot.arg_layers {
        layers = if arg_layers.is_empty() {
            seq_stackup_for_plotting(all_layers_mask())
        } else {
            convert_layer_arg(arg_layers, &Board::default(), reporter)
        };
    }
    let Ok(footprints) = load_footprint_library(Path::new(&job.library_path)) else {
        reporter.report("Unable to load library\n", Severity::Error);
        return ERR_UNKNOWN;
    };
    let out_path = full_output_path(&job.base);
    if !ensure_path_exists(&out_path, true) {
        return output_directory_failed(reporter);
    }
    let mut single_fp_plotted = false;
    for (fp_name, footprint) in &footprints {
        if !job.footprint.is_empty() {
            if *fp_name != job.footprint {
                continue;
            }
            single_fp_plotted = true;
        }
        if refused(&footprint.unread(), Output::Plot(&layers), reporter) {
            return ERR_INVALID_OUTPUT_CONFLICT;
        }
        if do_fp_export_svg(job, footprint, &out_path, &layers, reporter) != OK {
            break;
        }
    }
    if !job.footprint.is_empty() && !single_fp_plotted {
        reporter.report("The given footprint could not be found to export.\n", Severity::Error);
    }
    OK
}

fn do_fp_export_svg(job: &FpExportSvg, footprint: &Footprint, out_path: &Path, layers: &[PcbLayerId], reporter: &mut Reporter) -> i32 {
    let mut board = Board::default();
    let mut fp = footprint.clone();
    for pad in &mut fp.pads {
        pad.net = 0;
    }
    if fp.pos != V2::default() || fp.orient.degrees() != 0.0 {
        reporter.report(format!("The footprint '{}' is not at the origin of its library; Kelvin exports only footprints that are.\n", footprint.fpid.item), Severity::Error);
        return ERR_UNKNOWN;
    }
    board.footprints.push(fp.into());
    let output_file = out_path.join(format!("{}.svg", footprint.fpid.item));
    reporter.report(format!("Plotting footprint '{}' to '{}'\n", footprint.fpid.item, native(&output_file)), Severity::Action);
    let mut plot_opts = PlotParams::default();
    plot_job_to_plot_opts(&mut plot_opts, &PlotJob::FpSvg(job), layers, &[], reporter);
    plot_opts.plot_drawing_sheet = false;
    plot_opts.svg_fit_page_to_board = true;
    plot_opts.mirror = false;
    plot_opts.skip_npth_pads = false;
    if plot_opts.sketch_pads_on_fab_layers {
        plot_opts.plot_pad_numbers = true;
    }
    let connectivity = build_connectivity(&mut board);
    let mut loaded = LoadedBoard {
        board,
        file: BoardFile::new(Path::new("")),
        project: None,
        drawing_sheet: DrawingSheet::default_sheet(),
        visibility: BoardVisibility::default(),
        connectivity,
        connected: true,
        fab_line_width: project_fab_line_width(None),
        hidden_items: Vec::new(),
    };
    if !plot(&mut loaded, "", &mut plot_opts, &output_file, layers, &[], true, &PlotNames::default(), reporter) {
        reporter.report("Error creating svg file\n", Severity::Error);
        return ERR_UNKNOWN;
    }
    OK
}
