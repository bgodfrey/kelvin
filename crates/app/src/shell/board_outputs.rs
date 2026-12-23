// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_gencad_export_options.cpp (DIALOG_GENCAD_EXPORT_OPTIONS), pcbnew/exporters/export_d356.cpp (GenD356File), pcbnew/dialogs/dialog_gen_footprint_position.cpp (GenFootprintsReport), pcbnew/exporters/export_footprint_associations.cpp (ExportCmpFile) and pcbnew/build_BOM_from_board.cpp (GenBOMFileFromBoard): the file dialogs of the board outputs without an own dialog class.

use crate::shell::explain::{ErrorKind, explain};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kelvin_engine::atomic_file;
use kelvin_engine::core::{ArgDef, ArgKind, Engine};
use kelvin_engine::kicad11::{Output, refusal};
use kelvin_engine::jobs::{ExportPcbGencad, ExportPcbIpcd356, Job};
use kelvin_engine::pcb::export::build_bom_from_board::gen_bom_file_from_board;
use kelvin_engine::pcb::export::export_footprint_associations::recreate_cmp_file;
use kelvin_engine::pcb::export::jobs::{run as run_export_job, run_ipcd356};
use kelvin_engine::pcb::export::place_file_exporter::PlaceFileExporter;
use kelvin_engine::pcb::footprint_bbox::BoardVisibility;
use serde_json::Value;

use super::job_run;
use super::keymap::Action;
use super::palette::form::{ExportSpec, Form, JobSpec, Runner, Task, Written, always, no_preview};
use super::State;
use super::fab_board::{no_options, output_directory};
use crate::shell::feedback::Kind;

fn board_of(engine: &Engine) -> Option<Arc<kelvin_engine::pcb::board::Board>> {
    engine.design().board.as_ref().map(|(_, board)| board.clone())
}

fn board_path(engine: &Engine) -> Option<&Path> {
    engine.design().board.as_ref().map(|(path, _)| path.as_path())
}

fn with_extension(engine: &Engine, extension: &str) -> Option<String> {
    Some(board_path(engine)?.with_extension(extension).to_string_lossy().into_owned())
}

fn notice(engine: &Engine) -> Option<String> {
    super::plot::unsaved(engine).then(|| "Unsaved changes are not in the file: save first.".to_owned())
}

const D356_ARGS: [ArgDef; 1] = [ArgDef::new("do_not_export_unconnected_pads", ArgKind::Bool, "").default("false")];

const D356_JOB: JobSpec = JobSpec {
    title: "Generate IPC-D-356 Netlist File",
    name: "pcb.export_ipcd356",
    args: &D356_ARGS,
    output: "Output file",
    output_note: "",
    default_output: d356_file,
    notice,
    run: Runner::Worker(run_d356),
    opens: false,
    report: "",
    file: true,
    options: no_options,
    verb: "Generate",
    placeholder: "Path of the file to write",
    preview: no_preview,
    suffix: |_| None,
    asks_before_replacing: None,
    extras: None,
};

const D356: ExportSpec = ExportSpec {
    shown: always,
    job: Some(&D356_JOB),
    query: "",
    files: &[],
    initial: &[],
    about: "Writes the netlist of the board in the IPC-D-356 format, for the bare board test of your fab.",
    labels: &[("do_not_export_unconnected_pads", "Do not export unconnected pads")],
    choices: &[],
};

const GENCAD_ARGS: [ArgDef; 5] = [
    ArgDef::new("flip_bottom_pads", ArgKind::Bool, "").default("false"),
    ArgDef::new("use_unique_pins", ArgKind::Bool, "").default("false"),
    ArgDef::new("use_individual_shapes", ArgKind::Bool, "").default("false"),
    ArgDef::new("use_drill_origin", ArgKind::Bool, "").default("false"),
    ArgDef::new("store_origin_coords", ArgKind::Bool, "").default("false"),
];

const GENCAD_JOB: JobSpec = JobSpec {
    title: "Export to GenCAD",
    name: "pcb.export_gencad",
    args: &GENCAD_ARGS,
    output: "Output file",
    output_note: "",
    default_output: gencad_file,
    notice,
    run: Runner::Worker(run_gencad),
    opens: false,
    report: "",
    file: true,
    options: no_options,
    verb: "Export",
    placeholder: "Path of the file to write",
    preview: no_preview,
    suffix: |_| None,
    asks_before_replacing: Some("replace_existing_file"),
    extras: None,
};

pub(super) const GENCAD: ExportSpec = ExportSpec {
    shown: always,
    job: Some(&GENCAD_JOB),
    query: "",
    files: &[],
    initial: &[],
    about: "Writes the board as a GenCAD file for a tester or an assembly program that reads GenCAD.",
    labels: &[
        ("flip_bottom_pads", "Flip bottom footprint padstacks"),
        ("use_unique_pins", "Generate unique pin names"),
        ("use_individual_shapes", "Generate a new shape for each footprint instance (do not reuse shapes)"),
        ("use_drill_origin", "Use drill/place file origin as origin"),
        ("store_origin_coords", "Save the origin coordinates in the file"),
    ],
    choices: &[],
};

const REPORT_ARGS: [ArgDef; 1] = [ArgDef::new("units", ArgKind::Text, "").values(&["mm", "in"]).default("\"mm\"")];

const REPORT_JOB: JobSpec = JobSpec {
    title: "Footprint Report",
    name: "pcb.footprint_report",
    args: &REPORT_ARGS,
    output: "Output folder",
    output_note: "Absolute, or relative to the board file. Created when it does not exist.",
    default_output: output_directory,
    notice: |_| None,
    run: Runner::Worker(run_report),
    opens: false,
    report: "",
    file: false,
    options: no_options,
    verb: "Create",
    placeholder: "Path of the output folder",
    preview: report_preview,
    suffix: |_| None,
    asks_before_replacing: None,
    extras: None,
};

const REPORT: ExportSpec = ExportSpec {
    shown: always,
    job: Some(&REPORT_JOB),
    query: "",
    files: &[],
    initial: &[],
    about: "Writes a report of all footprints of the board: the position, size and pads of each one.",
    labels: &[("units", "Units")],
    choices: &[("units", &["Millimeters", "Inches"])],
};

const CMP_JOB: JobSpec = JobSpec {
    title: "Save Footprint Association File",
    name: "pcb.footprint_association_file",
    args: &[],
    output: "Output file",
    output_note: "",
    default_output: cmp_file,
    notice: |_| None,
    run: Runner::Worker(run_cmp),
    opens: false,
    report: "",
    file: true,
    options: no_options,
    verb: "Save",
    placeholder: "Path of the file to write",
    preview: no_preview,
    suffix: |_| None,
    asks_before_replacing: None,
    extras: None,
};

const CMP: ExportSpec = ExportSpec {
    shown: always,
    job: Some(&CMP_JOB),
    query: "",
    files: &[],
    initial: &[],
    about: "Writes the footprint of each reference, to give back to the schematic as an annotation of the footprints.",
    labels: &[],
    choices: &[],
};

const BOM_JOB: JobSpec = JobSpec {
    title: "Save Bill of Materials",
    name: "pcb.bill_of_materials",
    args: &[],
    output: "Output file",
    output_note: "",
    default_output: bom_file,
    notice: |_| None,
    run: Runner::Worker(run_bom),
    opens: false,
    report: "",
    file: true,
    options: no_options,
    verb: "Save",
    placeholder: "Path of the file to write",
    preview: no_preview,
    suffix: |_| None,
    asks_before_replacing: None,
    extras: None,
};

const BOM: ExportSpec = ExportSpec {
    shown: always,
    job: Some(&BOM_JOB),
    query: "",
    files: &[],
    initial: &[],
    about: "Writes the footprints of the board as a bill of materials in CSV, with one line for each value and footprint.",
    labels: &[],
    choices: &[],
};

fn d356_file(engine: &Engine) -> Option<String> {
    with_extension(engine, "d356")
}

fn gencad_file(engine: &Engine) -> Option<String> {
    with_extension(engine, "cad")
}

fn cmp_file(engine: &Engine) -> Option<String> {
    with_extension(engine, "cmp")
}

fn bom_file(engine: &Engine) -> Option<String> {
    with_extension(engine, "csv")
}

fn report_preview(engine: &Engine, _: &Value) -> Vec<String> {
    let Some(stem) = board_path(engine).and_then(|path| path.file_stem()).map(|stem| stem.to_string_lossy().into_owned()) else { return Vec::new() };
    vec![format!("{stem}.rpt")]
}

fn run_d356(engine: &Engine, args: &Value, file: &Path) -> Result<Task, String> {
    let board = board_path(engine).ok_or("The project has no board.")?;
    let mut job = ExportPcbIpcd356::default();
    job.filename = board.to_string_lossy().into_owned();
    job.base.output_path = file.to_string_lossy().into_owned();
    let skip_unconnected = args["do_not_export_unconnected_pads"].as_bool() == Some(true);
    let file = file.to_path_buf();
    Ok(Box::new(move || job_run::finish(run_ipcd356(&job, skip_unconnected), file.parent().unwrap_or(&file), job_run::started(), Some(&file))))
}

fn run_gencad(engine: &Engine, args: &Value, file: &Path) -> Result<Task, String> {
    let board = board_path(engine).ok_or("The project has no board.")?;
    let mut job = ExportPcbGencad::default();
    job.read_params(args).map_err(|error| explain(ErrorKind::Job, &error.to_string(), None).cause)?;
    job.filename = board.to_string_lossy().into_owned();
    job.base.output_path = file.to_string_lossy().into_owned();
    let file = file.to_path_buf();
    Ok(Box::new(move || {
        let outcome = run_export_job(&Job::ExportPcbGencad(job)).ok_or("The GenCAD job is not run here.")?;
        job_run::finish(outcome, file.parent().unwrap_or(&file), job_run::started(), Some(&file))
    }))
}

fn write_file(file: &Path, text: &str) -> Result<Written, String> {
    if let Some(directory) = file.parent() {
        std::fs::create_dir_all(directory).map_err(|error| explain(ErrorKind::CannotWrite, &error.to_string(), Some(file)).cause)?;
    }
    atomic_file::write(file, kelvin_engine::richio::text_mode(text).as_bytes()).map_err(|error| explain(ErrorKind::CannotWrite, &error.to_string(), Some(file)).cause)?;
    Ok((vec![file.to_string_lossy().into_owned()], Vec::new()))
}

fn run_report(engine: &Engine, args: &Value, directory: &Path) -> Result<Task, String> {
    let board = board_of(engine).ok_or("The project has no board.")?;
    unread_parts(&board)?;
    let stem = board_path(engine).and_then(|path| path.file_stem()).map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    let units_mm = args["units"].as_str() != Some("in");
    let file = directory.join(format!("{stem}.rpt"));
    Ok(Box::new(move || {
        let exporter = PlaceFileExporter::new(&board, units_mm, false, false, false, false, true, true, false, true, false);
        write_file(&file, &exporter.gen_report_data(&BoardVisibility::default()))
    }))
}

fn run_cmp(engine: &Engine, _: &Value, file: &Path) -> Result<Task, String> {
    let board = board_of(engine).ok_or("The project has no board.")?;
    unread_parts(&board)?;
    let file = PathBuf::from(file);
    Ok(Box::new(move || {
        if let Some(directory) = file.parent() {
            let _ = std::fs::create_dir_all(directory);
        }
        recreate_cmp_file(&board, &file).map_err(|error| explain(ErrorKind::CannotWrite, &error.to_string(), Some(&file)).cause)?;
        Ok((vec![file.to_string_lossy().into_owned()], Vec::new()))
    }))
}

fn run_bom(engine: &Engine, _: &Value, file: &Path) -> Result<Task, String> {
    let board = board_of(engine).ok_or("The project has no board.")?;
    unread_parts(&board)?;
    let file = PathBuf::from(file);
    Ok(Box::new(move || {
        let text = gen_bom_file_from_board(&board).ok_or("Cannot export BOM: there are no footprints on the board.")?;
        write_file(&file, &text)
    }))
}

fn unread_parts(board: &kelvin_engine::pcb::board::Board) -> Result<(), String> {
    refusal(&board.unread(), Output::PartsList).map_or(Ok(()), Err)
}

fn spec_of(action: Action) -> Option<&'static ExportSpec> {
    match action {
        Action::GenerateD356 => Some(&D356),
        Action::ExportGencad => Some(&GENCAD),
        Action::GenerateReport => Some(&REPORT),
        Action::ExportCmp => Some(&CMP),
        Action::GeneratePcbBom => Some(&BOM),
        _ => None,
    }
}

impl State {
    pub(super) fn board_outputs(&mut self, action: Action) {
        let Some(spec) = spec_of(action) else { return };
        let title = spec.job.map_or("Export", |job| job.title);
        let Some(mut form) = Form::of_export(self, spec) else {
            self.say(Kind::Refusal { near: None }, title, "The project has no board.");
            return;
        };
        if action == Action::GenerateReport {
            form.choose("units", if self.doc.cursor.units == super::Units::Mm { "mm" } else { "in" });
        }
        self.ui.palette_open = true;
        self.palette.form = Some(form);
        super::palette::form::check(self);
    }

    pub(super) fn generate_gerbers(&mut self) {
        self.plot_board();
        if let Some(form) = self.palette.form.as_mut() {
            form.choose("format", "gerber");
        }
        super::palette::form::check(self);
    }
}
