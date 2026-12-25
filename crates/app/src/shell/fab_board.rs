// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_gendrill.cpp (DIALOG_GENDRILL) and pcbnew/dialogs/dialog_gen_footprint_position.cpp (DIALOG_GEN_FOOTPRINT_POSITION): Generate Drill Files and Generate Placement Files of the board as the argument forms of the drill and position jobs, whose parameters are the dialogs' controls.

use std::path::Path;

use kelvin_engine::core::{ArgDef, ArgKind, Engine};
use kelvin_engine::jobs::{ExportPcbDrill, ExportPcbPos, Job};
use kelvin_engine::pcb::export::jobs::run as run_export_job;
use kelvin_engine::pcb::plot::jobs::run as run_plot_job;
use serde_json::{Value, json};

use super::keymap::Action;
use super::job_run;
use super::palette::form::{ExportSpec, JobSpec, Runner, Task};
use super::State;

const DRILL_ARGS: [ArgDef; 12] = [
    ArgDef::new("format", ArgKind::Text, "").values(&["excellon", "gerber"]).default("\"excellon\""),
    ArgDef::new("excellon.mirror_y", ArgKind::Bool, "Not recommended. Used mostly by users who make the boards themselves").default("false"),
    ArgDef::new("excellon.minimal_header", ArgKind::Bool, "Not recommended. Only for board houses which do not accept fully featured headers").default("false"),
    ArgDef::new("excellon.combine_pth_npth", ArgKind::Bool, "Not recommended. Only for board houses which ask for merged PTH and NPTH in a single file").default("false"),
    ArgDef::new("alt_drill_mode", ArgKind::Bool, "").default("true"),
    ArgDef::new("generate_tenting", ArgKind::Bool, "").default("false"),
    ArgDef::new("units", ArgKind::Text, "").values(&["mm", "in"]).default("\"mm\""),
    ArgDef::new("zero_format", ArgKind::Text, "").values(&["decimal", "surpress_leading", "surpress_trailing", "keep_zeros"]).default("\"decimal\""),
    ArgDef::new("drill_origin", ArgKind::Text, "").values(&["abs", "plot"]).default("\"abs\""),
    ArgDef::new("generate_map", ArgKind::Bool, "").default("true"),
    ArgDef::new("map_format", ArgKind::Text, "").values(&["postscript", "gerberx2", "dxf", "svg", "pdf"]).default("\"gerberx2\""),
    ArgDef::new("generate_report", ArgKind::Bool, "").default("false"),
];

const DRILL_JOB: JobSpec = JobSpec {
    output_note: "Absolute, or relative to the board file. Created when it does not exist. Files with the same names are replaced.",
    notice,
    placeholder: "Path of the folder to write",
    preview: drill_preview,
    extras: Some(&super::plot_board::CHECKS_ONLY),
    ..JobSpec::to_folder("Generate Drill Files", "pcb.drill", &DRILL_ARGS, super::plot_board::output_directory, Runner::Worker(run_drill))
};

const DRILL: ExportSpec = ExportSpec {
    shown: drill_shown,
    job: Some(&DRILL_JOB),
    about: "Writes the drill files that your fab needs: the holes of the board, and a map of them to check.",
    labels: &[
        ("format", "Drill file format"),
        ("excellon.mirror_y", "Mirror Y axis"),
        ("excellon.minimal_header", "Minimal header"),
        ("excellon.combine_pth_npth", "PTH and NPTH in single file"),
        ("alt_drill_mode", "Use alternate drill mode for oval holes"),
        ("generate_tenting", "Generate tenting layers"),
        ("units", "Drill units"),
        ("zero_format", "Zeros format"),
        ("drill_origin", "Drill origin"),
        ("generate_map", "Generate map file"),
        ("map_format", "Map file format"),
        ("generate_report", "Generate report file"),
    ],
    choices: &[
        ("format", &["Excellon", "Gerber X2"]),
        ("units", &["Millimeters", "Inches"]),
        ("zero_format", &["Decimal format (recommended)", "Suppress leading zeros", "Suppress trailing zeros", "Keep zeros"]),
        ("drill_origin", &["Absolute", "Drill/place file origin"]),
        ("map_format", &["PostScript", "Gerber X2", "DXF", "SVG", "PDF"]),
    ],
    ..ExportSpec::EMPTY
};

const POS_ARGS: [ArgDef; 11] = [
    ArgDef::new("format", ArgKind::Text, "").values(&["ascii", "csv", "gerber"]).default("\"ascii\""),
    ArgDef::new("units", ArgKind::Text, "").values(&["mm", "in"]).default("\"mm\""),
    ArgDef::new("smd_only", ArgKind::Bool, "").default("false"),
    ArgDef::new("exclude_footprints_with_th", ArgKind::Bool, "").default("false"),
    ArgDef::new("exclude_dnp", ArgKind::Bool, "").default("false"),
    ArgDef::new("exclude_bom", ArgKind::Bool, "").default("false"),
    ArgDef::new("gerber_board_edge", ArgKind::Bool, "").default("true"),
    ArgDef::new("use_drill_place_file_origin", ArgKind::Bool, "").default("true"),
    ArgDef::new("negate_bottom_x", ArgKind::Bool, "").default("false"),
    ArgDef::new("single_file", ArgKind::Bool, "").default("false"),
    ArgDef::new("variant", ArgKind::Text, "None chosen exports the default variant."),
];

const POS_JOB: JobSpec = JobSpec {
    output_note: "Absolute, or relative to the board file. Created when it does not exist. Files with the same names are replaced.",
    notice,
    options: position_options,
    preview: position_preview,
    extras: Some(&super::plot_board::CHECKS_ONLY),
    ..JobSpec::to_folder("Generate Placement Files", "pcb.position", &POS_ARGS, output_directory, Runner::Worker(run_position))
};

const POSITION: ExportSpec = ExportSpec {
    shown: position_shown,
    job: Some(&POS_JOB),
    about: "Writes the position of each footprint, as the pick and place machine of your assembler takes it.",
    labels: &[
        ("format", "Format"),
        ("units", "Units"),
        ("smd_only", "Include only SMD footprints"),
        ("exclude_footprints_with_th", "Exclude all footprints with through hole pads"),
        ("exclude_dnp", "Exclude all footprints with the Do Not Populate flag set"),
        ("exclude_bom", "Exclude all footprints with the Exclude from BOM flag set"),
        ("gerber_board_edge", "Include board edge layer"),
        ("use_drill_place_file_origin", "Use drill/place file origin"),
        ("negate_bottom_x", "Use negative X coordinates for footprints on bottom layer"),
        ("single_file", "Generate single file with both front and back positions"),
        ("variant", "Design variant"),
    ],
    choices: &[("format", &["Plain text", "CSV", "Gerber X3"]), ("units", &["Millimeters", "Inches"])],
    ..ExportSpec::EMPTY
};

fn position_options(engine: &Engine) -> Vec<super::palette::form::JobOption> {
    let variants = engine.design().board.as_ref().map(|(_, board)| board.variants.iter().map(|variant| variant.name.clone()).collect()).unwrap_or_default();
    vec![super::palette::form::JobOption::new("variant", variants, None)]
}

pub(super) fn board_path(engine: &Engine) -> Option<&Path> {
    engine.design().board.as_ref().map(|(path, _)| path.as_path())
}

pub(super) fn board_stem(engine: &Engine) -> Option<String> {
    Some(board_path(engine)?.file_stem()?.to_string_lossy().into_owned())
}

pub(super) fn output_directory(engine: &Engine) -> Option<String> {
    Some(board_path(engine)?.parent()?.to_string_lossy().into_owned())
}

fn notice(engine: &Engine) -> Option<String> {
    super::plot::unsaved(engine).then(|| "Unsaved changes are not in the files: save first.".to_owned())
}

fn drill_shown(values: &Value, name: &str) -> bool {
    let excellon = values["format"].as_str().unwrap_or("excellon") == "excellon";
    match name {
        "excellon.mirror_y" | "excellon.minimal_header" | "excellon.combine_pth_npth" | "alt_drill_mode" | "units" | "zero_format" => excellon,
        "generate_tenting" => !excellon,
        "map_format" => values["generate_map"].as_bool() != Some(false),
        _ => true,
    }
}

fn drill_preview(_: &Engine, args: &Value) -> Vec<String> {
    let gerber = args["format"].as_str() == Some("gerber");
    let mut files = vec![if gerber { "Gerber X2 drill files (.gbr)" } else if args["excellon.combine_pth_npth"].as_bool() == Some(true) { "one Excellon drill file (.drl)" } else { "Excellon drill files (.drl)" }.to_owned()];
    if args["generate_map"].as_bool() != Some(false) {
        files.push("the drill map".to_owned());
    }
    if args["generate_report"].as_bool() == Some(true) {
        files.push("the drill report".to_owned());
    }
    files
}

fn run_drill(engine: &Engine, args: &Value, directory: &Path) -> Result<Task, String> {
    let board = board_path(engine).ok_or("The project has no board.")?;
    let mut settings = args.clone();
    settings["excellon.oval_drill_route"] = json!(args["alt_drill_mode"].as_bool() == Some(false));
    if let Some((_, board)) = engine.design().board.as_ref() {
        settings["gerber_precision"] = json!(board.plot_params.gerber_precision);
    }
    let mut job = ExportPcbDrill::default();
    job.read_params(&settings).map_err(|error| error.to_string())?;
    job.filename = board.to_string_lossy().into_owned();
    job.base.output_path = directory.to_string_lossy().into_owned();
    let directory = directory.to_path_buf();
    Ok(Box::new(move || {
        let started = job_run::started();
        let outcome = run_export_job(&Job::ExportPcbDrill(job)).ok_or("The drill job is not run here.")?;
        job_run::finish(outcome, &directory, started, None)
    }))
}

fn position_shown(values: &Value, name: &str) -> bool {
    let gerber = values["format"].as_str() == Some("gerber");
    match name {
        "units" | "negate_bottom_x" | "single_file" => !gerber,
        "smd_only" | "exclude_footprints_with_th" | "use_drill_place_file_origin" => !gerber,
        "gerber_board_edge" => gerber,
        _ => true,
    }
}

fn position_names(stem: &str, args: &Value) -> Vec<String> {
    match args["format"].as_str().unwrap_or("ascii") {
        "gerber" => vec![format!("{stem}-pnp_top.gbr"), format!("{stem}-pnp_bottom.gbr")],
        format => {
            let (extension, tail) = if format == "csv" { ("csv", "-pos") } else { ("pos", "") };
            if args["single_file"].as_bool() == Some(true) {
                vec![format!("{stem}-all{tail}.{extension}")]
            } else {
                vec![format!("{stem}-front{tail}.{extension}"), format!("{stem}-back{tail}.{extension}")]
            }
        }
    }
}

fn position_preview(engine: &Engine, args: &Value) -> Vec<String> {
    board_stem(engine).map(|stem| position_names(&stem, args)).unwrap_or_default()
}

fn run_position(engine: &Engine, args: &Value, directory: &Path) -> Result<Task, String> {
    let board = board_path(engine).ok_or("The project has no board.")?;
    let format = args["format"].as_str().unwrap_or("ascii").to_owned();
    let stem = board_stem(engine).unwrap_or_default();
    let extension = match format.as_str() {
        "csv" => "csv",
        "gerber" => "gbr",
        _ => "pos",
    };
    let mut settings = args.clone();
    settings["side"] = json!("both");
    let mut job = ExportPcbPos::default();
    job.read_params(&settings).map_err(|error| error.to_string())?;
    job.filename = board.to_string_lossy().into_owned();
    job.base.output_path = directory.join(format!("{stem}.{extension}")).to_string_lossy().into_owned();
    let directory = directory.to_path_buf();
    let job = Job::ExportPcbPos(job);
    Ok(Box::new(move || {
        let started = job_run::started();
        let outcome = if format == "gerber" { run_plot_job(&job) } else { run_export_job(&job) }.ok_or("The position job is not run here.")?;
        job_run::finish(outcome, &directory, started, None)
    }))
}

fn spec_of(action: Action) -> Option<&'static ExportSpec> {
    match action {
        Action::GenerateDrill => Some(&DRILL),
        Action::GeneratePosition => Some(&POSITION),
        _ => None,
    }
}

impl State {
    pub(super) fn fab_board(&mut self, action: Action) {
        let Some(spec) = spec_of(action) else { return };
        self.open_export_form(spec, spec.job.map_or("Export", |job| job.title), "The project has no board.");
    }
}

pub mod scenes {
    use super::super::State;
    use super::Action;
    use crate::shell::View;

    pub fn drill(s: &mut State) {
        s.set_view(View::Board);
        s.fab_board(Action::GenerateDrill);
    }

    pub fn drill_gerber(s: &mut State) {
        drill(s);
        s.fill_form(|form| {
            form.choose("format", "gerber");
        });
    }

    pub fn position(s: &mut State) {
        s.set_view(View::Board);
        s.fab_board(Action::GeneratePosition);
    }
}
