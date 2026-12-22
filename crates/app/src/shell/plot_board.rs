// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_plot.cpp (DIALOG_PLOT: the options of each plot format, the layer list, and transferPlotParamsToJob, which maps the dialog's controls to the parameters of the plot jobs): File > Plot of the board view as the argument form of the plot job.

use std::path::Path;

use kelvin_engine::core::setup::LAST_PLOT_PATH;
use kelvin_engine::core::{ArgDef, ArgKind, Call, Engine};
use kelvin_engine::jobs::{ExportPcbDxf, ExportPcbGerbers, ExportPcbPdf, ExportPcbPs, ExportPcbSvg, Job};
use kelvin_engine::pcb::footprint_bbox::BoardVisibility;
use kelvin_engine::pcb::layer::{Lset, PcbLayerId};
use kelvin_engine::pcb::plot::jobs::{run_print_pdf, run_with_text_mode};
use kelvin_engine::pcb::plot::layers::{seq_stackup_for_plotting, ui_order};
use kelvin_engine::pcb::plot::pcbplot::{build_plot_file_name, gerber_protel_extension};
use kelvin_engine::pcb::plot::{FULL_DRILL_SHAPE, SMALL_DRILL_SHAPE};
use kelvin_engine::plot::PlotTextMode;
use kelvin_engine::print::board::items_hidden_by_visibility;
use rune::{El, col, row, text};
use serde_json::{Map, Value, json};

use super::job_run;
use super::palette::form::{ExportSpec, Extras, Form, JobOption, JobSpec, Runner, Task};
use super::palette::hotkeys::button;
use super::State;
use crate::theme::{Colors, text as ty};
use crate::shell::feedback::Kind;

const ARGS: [ArgDef; 45] = [
    ArgDef::new("format", ArgKind::Text, "").values(&["gerber", "post", "svg", "dxf", "pdf"]).default("\"gerber\""),
    ArgDef::new("layers", ArgKind::Texts, "").required(),
    ArgDef::new("layers_to_include_on_all_layers", ArgKind::Texts, "Use the arrows to change the plotting order."),
    ArgDef::new("mirror", ArgKind::Bool, "").default("false"),
    ArgDef::new("negative", ArgKind::Bool, "").default("false"),
    ArgDef::new("black_and_white", ArgKind::Text, "").values(&["Color", "Black and white"]).default("\"Color\""),
    ArgDef::new("use_x2_format", ArgKind::Bool, "Include the attributes as X2 attributes; unchecked, they are comments (X1)").default("true"),
    ArgDef::new("include_netlist_attributes", ArgKind::Bool, "Netlist metadata and aperture attributes, to check connectivity in CAM tools").default("true"),
    ArgDef::new("use_protel_file_extension", ArgKind::Bool, "Use .GTL, .GBL and the like. The official extension is .gbr").default("false"),
    ArgDef::new("create_gerber_job_file", ArgKind::Bool, "A job file with the board and the list of the Gerber files").default("true"),
    ArgDef::new("drill_shape", ArgKind::Text, "").values(&["none", "small", "full"]).default("\"full\""),
    ArgDef::new("scale", ArgKind::Text, "").values(&["0", "1", "1.5", "2", "3"]).default("\"1\""),
    ArgDef::new("print_scale", ArgKind::Text, "").values(&["0", "1", "custom"]).default("\"1\""),
    ArgDef::new("custom_scale", ArgKind::Number, "The scale of a print that is not 1:1 and not fitted to the page").default("1.0"),
    ArgDef::new("use_drill_origin", ArgKind::Bool, "Use the drill and place file origin as the origin of the plotted files").default("false"),
    ArgDef::new("svg_precision", ArgKind::Integer, "How many digits below 1 mm are exported. Choose 4 if you are not sure").default("4"),
    ArgDef::new("fit_page_to_board", ArgKind::Bool, "").default("false"),
    ArgDef::new("dxf_units", ArgKind::Text, "").values(&["in", "mm"]).default("\"in\""),
    ArgDef::new("polygon_mode", ArgKind::Bool, "Unchecked, graphic items plot as their center lines").default("true"),
    ArgDef::new("dxf_stroke_font", ArgKind::Bool, "Check to use KiCad stroke font. Uncheck to plot single-line ASCII texts as editable text (using DXF font)").default("true"),
    ArgDef::new("single_file", ArgKind::Bool, "").default("false"),
    ArgDef::new("background_color", ArgKind::Text, "A CSS color, such as #ffffff or rgba(255,255,255,1); transparent when it is left as it is").default("\"rgba(0,0,0,0)\""),
    ArgDef::new("pdf_metadata", ArgKind::Bool, "Document properties from the AUTHOR and SUBJECT text variables").default("true"),
    ArgDef::new("front_fp_property_popups", ArgKind::Bool, "").default("true"),
    ArgDef::new("back_fp_property_popups", ArgKind::Bool, "").default("true"),
    ArgDef::new("x_scale_factor", ArgKind::Number, "Global X scale adjust for exact scale PostScript output").default("1.0"),
    ArgDef::new("y_scale_factor", ArgKind::Number, "Global Y scale adjust for exact scale PostScript output").default("1.0"),
    ArgDef::new("track_width_correction", ArgKind::Integer, "Compensates the size of tracks, pads and vias for exact width PostScript output. A length in nanometres.").default("0"),
    ArgDef::new("force_a4", ArgKind::Bool, "").default("false"),
    ArgDef::new("plot_drawing_sheet", ArgKind::Bool, "").default("false"),
    ArgDef::new("subtract_solder_mask_from_silk", ArgKind::Bool, "Remove silkscreen from areas without soldermask").default("false"),
    ArgDef::new("dnp", ArgKind::Text, "Hide or cross out do-not-populate footprints on the fabrication layers").values(&["show", "hide", "crossout"]).default("\"show\""),
    ArgDef::new("sketch_pads_on_fab_layers", ArgKind::Bool, "Include pad outlines on F.Fab and B.Fab").default("false"),
    ArgDef::new("plot_pad_numbers", ArgKind::Bool, "").default("false"),
    ArgDef::new("check_zones", ArgKind::Bool, "").default("false"),
    ArgDef::new("disable_aperture_macros", ArgKind::Bool, "Use only for broken Gerber viewers").default("false"),
    ArgDef::new("gerber_precision", ArgKind::Text, "").values(&["5", "6"]).default("\"5\""),
    ArgDef::new("variant", ArgKind::Text, "None chosen plots the default variant."),
    ArgDef::new("print_edges_on_all_pages", ArgKind::Bool, "").default("false"),
    ArgDef::new("print_page_per_layer", ArgKind::Bool, "").default("true"),
    ArgDef::new("as_item_checkboxes", ArgKind::Bool, "").default("false"),
    ArgDef::new("send_to_printer", ArgKind::Bool, "Hands the written PDF file to the print command of the system").default("false"),
    ArgDef::new("printer_name", ArgKind::Text, "The printer of the print job; empty is the default printer"),
    ArgDef::new("print_output_file", ArgKind::Text, "The output file of the print job; empty prints on the printer"),
    ArgDef::new("color_theme", ArgKind::Text, ""),
];

pub(super) const JOB: JobSpec = JobSpec {
    title: "Plot",
    name: "pcb.plot",
    args: &ARGS,
    output: "Output folder",
    output_note: "Absolute, or relative to the board file. Created when it does not exist. Files with the same names are replaced.",
    default_output: output_directory,
    notice,
    run: Runner::Worker(run),
    opens: false,
    report: "",
    file: false,
    options,
    verb: "Plot",
    placeholder: "Path of the output folder",
    preview,
    suffix: |_| None,
    asks_before_replacing: None,
    extras: Some(&EXTRAS),
};

pub(super) const SPEC: ExportSpec = ExportSpec {
    shown,
    job: Some(&JOB),
    query: "",
    files: &[],
    initial: &[],
    about: "Writes the layers that you tick as the files that your fab or your printer takes.",
    labels: &[
        ("format", "Plot format"),
        ("layers", "Include layers"),
        ("layers_to_include_on_all_layers", "Also plot on each layer"),
        ("plot_drawing_sheet", "Plot drawing sheet"),
        ("subtract_solder_mask_from_silk", "Subtract soldermask from silkscreen"),
        ("dnp", "DNP footprints on fabrication layers"),
        ("sketch_pads_on_fab_layers", "Sketch pads on fabrication layers"),
        ("plot_pad_numbers", "Include pad numbers"),
        ("check_zones", "Check zone fills before plotting"),
        ("drill_shape", "Drill marks"),
        ("scale", "Scaling"),
        ("custom_scale", "Custom scale"),
        ("use_drill_origin", "Use drill/place file origin"),
        ("mirror", "Mirrored plot"),
        ("negative", "Negative plot"),
        ("black_and_white", "Output mode"),
        ("use_x2_format", "Use extended X2 format (recommended)"),
        ("include_netlist_attributes", "Include netlist attributes"),
        ("use_protel_file_extension", "Use Protel filename extensions"),
        ("create_gerber_job_file", "Generate Gerber job file"),
        ("disable_aperture_macros", "Disable aperture macros (not recommended)"),
        ("gerber_precision", "Coordinate format"),
        ("svg_precision", "Precision"),
        ("fit_page_to_board", "Fit page to board"),
        ("dxf_units", "Export units"),
        ("polygon_mode", "Plot graphic items using their contours"),
        ("dxf_stroke_font", "Use KiCad font to plot text"),
        ("single_file", "Single document"),
        ("background_color", "Background color"),
        ("pdf_metadata", "Generate metadata from AUTHOR and SUBJECT variables"),
        ("front_fp_property_popups", "Generate property popups for front footprints"),
        ("back_fp_property_popups", "Generate property popups for back footprints"),
        ("x_scale_factor", "X scale factor"),
        ("y_scale_factor", "Y scale factor"),
        ("track_width_correction", "Track width correction"),
        ("force_a4", "Force A4 output"),
        ("variant", "Design variant"),
    ],
    choices: &[
        ("format", &["Gerber", "PostScript", "SVG", "DXF", "PDF"]),
        ("dnp", &["Show", "Hide", "Cross out"]),
        ("drill_shape", &["None", "Small", "Actual size"]),
        ("scale", &["Auto", "1:1", "3:2", "2:1", "3:1"]),
        ("gerber_precision", &["4.5, unit mm", "4.6, unit mm"]),
        ("dxf_units", &["Inches", "Millimeters"]),
        ("black_and_white", &["Color", "Black and white"]),
    ],
};

pub(super) fn shown(values: &Value, name: &str) -> bool {
    let format = values["format"].as_str().unwrap_or("gerber");
    let is = |formats: &[&str]| formats.contains(&format);
    match name {
        "drill_shape" | "scale" => format != "gerber",
        "mirror" | "negative" => is(&["pdf", "svg", "post"]),
        "black_and_white" => is(&["pdf", "svg"]),
        "use_drill_origin" => format != "post",
        "use_x2_format" | "include_netlist_attributes" | "use_protel_file_extension" | "create_gerber_job_file" | "disable_aperture_macros" | "gerber_precision" => format == "gerber",
        "svg_precision" | "fit_page_to_board" => format == "svg",
        "dxf_units" | "polygon_mode" => format == "dxf",
        "dxf_stroke_font" => format == "dxf" && values["polygon_mode"].as_bool() != Some(true),
        "print_edges_on_all_pages" | "print_page_per_layer" | "as_item_checkboxes" | "send_to_printer" | "printer_name" | "print_output_file" | "color_theme" | "custom_scale" | "print_scale" => false,
        "single_file" => is(&["pdf", "dxf"]),
        "pdf_metadata" | "front_fp_property_popups" | "back_fp_property_popups" => format == "pdf",
        "background_color" => format == "pdf" && values["black_and_white"].as_str() != Some("Black and white"),
        "x_scale_factor" | "y_scale_factor" | "track_width_correction" | "force_a4" => format == "post",
        _ => true,
    }
}

fn board_of(engine: &Engine) -> Option<(&Path, &kelvin_engine::pcb::board::Board)> {
    engine.design().board.as_ref().map(|(path, board)| (path.as_path(), &**board))
}

fn plot_layers(board: &kelvin_engine::pcb::board::Board) -> Vec<PcbLayerId> {
    ui_order(board.enabled_layers)
}

pub(super) fn options(engine: &Engine) -> Vec<JobOption> {
    let Some((_, board)) = board_of(engine) else { return Vec::new() };
    let layers = plot_layers(board);
    let ticked = layers.iter().map(|layer| board.plot_params.layer_selection.contains(*layer)).collect();
    let all_layers = seq_stackup_for_plotting(board.enabled_layers);
    let on_all_layers = all_layers.iter().map(|layer| board.plot_params.plot_on_all_layers.contains(*layer)).collect();
    let variants: Vec<String> = board.variants.iter().map(|variant| variant.name.clone()).collect();
    vec![
        JobOption { arg: "layers", values: layers.iter().map(|layer| layer.name()).collect(), chosen: None, follows: Vec::new(), ticked: Some(ticked) },
        JobOption { arg: "layers_to_include_on_all_layers", values: all_layers.iter().map(|layer| layer.name()).collect(), chosen: None, follows: Vec::new(), ticked: Some(on_all_layers) },
        JobOption { arg: "variant", values: variants, chosen: None, follows: Vec::new(), ticked: None },
    ]
}

pub(super) fn output_directory(engine: &Engine) -> Option<String> {
    let (path, board) = board_of(engine)?;
    let directory = path.parent()?;
    let last_path = engine.project.as_ref().and_then(|project| project.file.get(LAST_PLOT_PATH)).and_then(Value::as_str).unwrap_or_default();
    let chosen = if last_path.is_empty() { board.plot_params.output_directory.trim() } else { last_path };
    Some(if chosen.is_empty() { directory.to_path_buf() } else { directory.join(chosen) }.to_string_lossy().into_owned())
}

fn notice(engine: &Engine) -> Option<String> {
    super::plot::unsaved(engine).then(|| "Unsaved changes are not in the plot: save first.".to_owned())
}

const EXTRAS: Extras = Extras { remember: |engine, values, path| Some(remember(engine, values, path)), movable: &["layers_to_include_on_all_layers"], below: plot_alert, risk };

const REMEMBERED: [&str; 26] = [
    "format",
    "layers",
    "layers_to_include_on_all_layers",
    "drill_shape",
    "dnp",
    "dxf_units",
    "svg_precision",
    "plot_drawing_sheet",
    "subtract_solder_mask_from_silk",
    "sketch_pads_on_fab_layers",
    "plot_pad_numbers",
    "use_drill_origin",
    "mirror",
    "negative",
    "use_x2_format",
    "include_netlist_attributes",
    "use_protel_file_extension",
    "create_gerber_job_file",
    "disable_aperture_macros",
    "fit_page_to_board",
    "polygon_mode",
    "single_file",
    "pdf_metadata",
    "front_fp_property_popups",
    "back_fp_property_popups",
    "force_a4",
];

fn remember(engine: &Engine, values: &Value, output: &Path) -> Call {
    let mut args = Map::new();
    for name in REMEMBERED {
        if let Some(value) = values.get(name).filter(|value| !value.is_null()) {
            args.insert(name.into(), value.clone());
        }
    }
    let text = |name: &str| values[name].as_str().unwrap_or_default();
    if let Some(selection) = ["0", "1", "1.5", "2", "3"].iter().position(|scale| *scale == text("scale")) {
        args.insert("scale_selection".into(), json!(selection));
    }
    if let Ok(precision) = text("gerber_precision").parse::<i64>() {
        args.insert("gerber_precision".into(), json!(precision));
    }
    let black_and_white = !matches!(text("format"), "svg" | "pdf") || text("black_and_white") == "Black and white";
    args.insert("black_and_white".into(), json!(black_and_white));
    let directory = board_of(engine).and_then(|(path, _)| path.parent()).unwrap_or(Path::new(""));
    let relative = output.strip_prefix(directory).unwrap_or(output);
    args.insert("output_directory".into(), json!(relative.to_string_lossy().replace('\\', "/")));
    Call { command: "plot_settings.set".into(), args: Value::Object(args) }
}

pub(super) fn drc_summary(s: &State) -> Option<String> {
    let markers = &s.checks.drc.as_ref()?.markers;
    let (known, exclusions) = (markers.errors + markers.warnings, markers.exclusions);
    (known > 0 || exclusions > 0).then(|| format!("({known} known DRC violations; {exclusions} exclusions)"))
}

fn risk(s: &State) -> Option<String> {
    if s.checks.updated_after_edit() {
        return job_run::notice_for(s).map(|notice| notice.sentence);
    }
    let violations = s.checks.drc.as_ref().is_some_and(|drc| drc.markers.errors + drc.markers.warnings > 0);
    if violations {
        return drc_summary(s);
    }
    if mask_alert_shown(s) {
        return Some("The solder mask settings need a check.".to_owned());
    }
    s.engine.as_ref().and_then(notice)
}

pub(super) fn generate_drill_files(s: &mut State) {
    if let Some(call) = super::palette::form_export::remembered(s)
        && let Err(error) = s.engine_apply(call)
    {
        s.say(Kind::Refusal { near: None }, "Generate Drill Files", error);
    }
    super::palette::form::close(s);
    s.fab_board(super::Action::GenerateDrill);
}

fn unresolved_checks(s: &State, c: &Colors, with_errors: bool) -> Option<El> {
    let notice = job_run::notice_for(s).filter(|notice| with_errors || notice.run_drc)?;
    Some(text(notice.sentence).font(ty::LABEL).color(c.warning).wrap())
}

pub(super) const CHECKS_ONLY: Extras = Extras { remember: |_, _, _| None, movable: &[], below: checks_below, risk: |_| None };

fn checks_below(s: &State, c: &Colors) -> Option<(El, f32)> {
    unresolved_checks(s, c, true).map(|line| (line, crate::theme::space::ROW_H))
}

fn plot_alert(s: &State, c: &Colors) -> Option<(El, f32)> {
    let alert = mask_alert(s, c);
    let counts = drc_summary(s).map(|summary| text(summary).font(ty::LABEL).color(c.ink_muted));
    let unresolved = unresolved_checks(s, c, false);
    if alert.is_none() && counts.is_none() && unresolved.is_none() {
        return None;
    }
    let height = if alert.is_some() { 64.0 } else { 0.0 } + if counts.is_some() { crate::theme::space::ROW_H } else { 0.0 } + if unresolved.is_some() { crate::theme::space::ROW_H } else { 0.0 };
    Some((col().w_full().gap(4.0).children(alert).children(unresolved).children(counts), height))
}

pub(super) fn mask_alert_shown(s: &State) -> bool {
    let gerber = s.palette.form.as_ref().and_then(|form| form.values().get("format").and_then(Value::as_str).map(|format| format == "gerber"));
    let design = s.engine.as_ref().and_then(|engine| board_of(engine)).map(|(_, board)| (board.design.solder_mask_expansion, board.design.solder_mask_min_width));
    gerber == Some(true) && design.is_some_and(|(expansion, minimum)| expansion != 0 || minimum != 0)
}

fn mask_alert(s: &State, c: &Colors) -> Option<El> {
    mask_alert_shown(s).then(|| {
        let setup = button("plot-board-setup", "Board setup", false, &s.theme.kit).on_press(|s: &mut State| super::setup_page(s, super::Action::BoardSetup, "Solder Mask/Paste"));
        row().gap(12.0).items_center().child(
            col().grow(1.0).min_w(0.0).gap(2.0)
                .child(text("Global solder mask minimum width and/or margin are not set to 0.").font(ty::LABEL).color(c.warning))
                .child(text("Most board manufacturers expect 0 and use their own constraints for solder mask minimum width.").font(ty::LABEL).color(c.ink_muted).max_lines(2)),
        ).child(setup)
    })
}

fn job_settings(args: &Value) -> Value {
    let mut settings: Map<String, Value> = args.as_object().cloned().unwrap_or_default();
    let format = args["format"].as_str().unwrap_or("gerber");
    let text = |name: &str| args[name].as_str().unwrap_or_default().to_owned();
    let single = args["single_file"].as_bool() == Some(true);
    let number = |name: &str| text(name).parse::<f64>().unwrap_or(1.0);
    settings.insert("hide_dnp_footprints_on_fab_layers".into(), json!(text("dnp") == "hide"));
    settings.insert("sketch_dnp_footprints_on_fab_layers".into(), json!(text("dnp") == "crossout"));
    settings.insert("crossout_dnp_footprints_on_fab_layers".into(), json!(text("dnp") == "crossout"));
    settings.insert("black_and_white".into(), json!(text("black_and_white") == "Black and white" || args["black_and_white"].as_bool() == Some(true)));
    settings.insert("scale".into(), json!(number("scale")));
    settings.insert("track_width_correction".into(), json!(args["track_width_correction"].as_f64().unwrap_or(0.0) / 1e6));
    match format {
        "gerber" => {
            settings.insert("precision".into(), json!(text("gerber_precision").parse::<i64>().unwrap_or(5)));
        }
        "svg" => {
            settings.insert("precision".into(), args["svg_precision"].clone());
            settings.insert("gen_mode".into(), json!("multi"));
        }
        "dxf" => {
            settings.insert("units".into(), json!(text("dxf_units")));
            settings.insert("gen_mode".into(), json!(if single { "single" } else { "multi" }));
        }
        "post" => {
            settings.insert("gen_mode".into(), json!("multi"));
            settings.insert("use_global_settings".into(), json!(false));
        }
        _ => {
            if !settings.contains_key("pdf_gen_mode") {
                settings.insert("pdf_gen_mode".into(), json!(if single { "one-page-per-layer-one-file" } else { "all-layers-separate-files" }));
            }
            settings.insert("single_document".into(), json!(single));
        }
    }
    Value::Object(settings)
}

fn extension(format: &str) -> &'static str {
    match format {
        "post" => "ps",
        "svg" => "svg",
        "dxf" => "dxf",
        "pdf" => "pdf",
        _ => "gbr",
    }
}

fn text_mode(args: &Value) -> PlotTextMode {
    let editable_text = args["format"].as_str() == Some("dxf") && args["polygon_mode"].as_bool() != Some(true) && args["dxf_stroke_font"].as_bool() == Some(false);
    if editable_text { PlotTextMode::Native } else { PlotTextMode::Default }
}

fn single_file(args: &Value) -> bool {
    (args["single_file"].as_bool() == Some(true) || args["pdf_gen_mode"].as_str() == Some("all-layers-one-file")) && matches!(args["format"].as_str(), Some("pdf" | "dxf"))
}

pub(super) fn run(engine: &Engine, args: &Value, directory: &Path) -> Result<Task, String> {
    let (board_path, _) = board_of(engine).ok_or("The project has no board.")?;
    let format = args["format"].as_str().unwrap_or("gerber");
    let settings = job_settings(args);
    let stem = board_path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    let output = if single_file(args) { directory.join(format!("{stem}.{}", extension(format))) } else { directory.to_path_buf() };
    let filename = board_path.to_string_lossy().into_owned();
    let output_path = output.to_string_lossy().into_owned();
    let variant = args["variant"].as_str().unwrap_or_default().to_owned();
    let hidden_items = match (args["as_item_checkboxes"].as_bool(), engine.project.as_ref().and_then(|project| project.local_settings.as_ref())) {
        (Some(true), Some(local)) => items_hidden_by_visibility(&BoardVisibility::from_local_settings(local)),
        _ => Vec::new(),
    };
    let error = |error: kelvin_engine::jobs::JobError| error.to_string();
    let job = match format {
        "pdf" => {
            let mut job = ExportPcbPdf::default();
            job.read_params(&settings).map_err(error)?;
            (job.plot.filename, job.plot.variant, job.base.output_path) = (filename, variant, output_path);
            Job::ExportPcbPdf(job)
        }
        "svg" => {
            let mut job = ExportPcbSvg::default();
            job.read_params(&settings).map_err(error)?;
            (job.plot.filename, job.plot.variant, job.base.output_path) = (filename, variant, output_path);
            Job::ExportPcbSvg(job)
        }
        "dxf" => {
            let mut job = ExportPcbDxf::default();
            job.read_params(&settings).map_err(error)?;
            (job.plot.filename, job.plot.variant, job.base.output_path) = (filename, variant, output_path);
            Job::ExportPcbDxf(job)
        }
        "post" => {
            let mut job = ExportPcbPs::default();
            job.read_params(&settings).map_err(error)?;
            (job.plot.filename, job.plot.variant, job.base.output_path) = (filename, variant, output_path);
            Job::ExportPcbPs(job)
        }
        _ => {
            let mut job = ExportPcbGerbers::default();
            job.read_params(&settings).map_err(error)?;
            (job.plot.filename, job.plot.variant, job.base.output_path) = (filename, variant, output_path);
            job.use_board_plot_params = false;
            Job::ExportPcbGerbers(job)
        }
    };
    let directory = directory.to_path_buf();
    let single = single_file(args);
    let text_mode = text_mode(args);
    Ok(Box::new(move || {
        let started = job_run::started();
        let outcome = match &job {
            Job::ExportPcbPdf(pdf) => Some(run_print_pdf(pdf, &hidden_items)),
            _ => run_with_text_mode(&job, text_mode),
        }
        .ok_or("This format is not plotted here.")?;
        job_run::finish(outcome, &directory, started, single.then_some(output.as_path()))
    }))
}

pub(super) fn preview(engine: &Engine, args: &Value) -> Vec<String> {
    let Some((path, board)) = board_of(engine) else { return Vec::new() };
    let format = args["format"].as_str().unwrap_or("gerber");
    let stem = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    if single_file(args) {
        return vec![format!("{stem}.{}", extension(format))];
    }
    let chosen: Vec<PcbLayerId> = args["layers"].as_array().into_iter().flatten().filter_map(|name| PcbLayerId::name_to_layer(name.as_str()?)).collect();
    let layers = ui_order(Lset::of(&chosen).and(board.enabled_layers));
    let name = |layer: PcbLayerId, ext: &str| build_plot_file_name(&stem, Path::new(""), &board.layer_name(layer), ext).to_string_lossy().into_owned();
    let mut files: Vec<String> = layers
        .iter()
        .map(|layer| match (format, args["use_protel_file_extension"].as_bool() == Some(true)) {
            ("gerber", true) => name(*layer, &gerber_protel_extension(*layer)),
            _ => name(*layer, extension(format)),
        })
        .collect();
    if format == "gerber" && args["create_gerber_job_file"].as_bool() != Some(false) && !files.is_empty() {
        files.push(build_plot_file_name(&stem, Path::new(""), "job", "gbrjob").to_string_lossy().into_owned());
    }
    files
}

pub(super) fn board_defaults(form: &mut Form, engine: &Engine) {
    let Some((_, board)) = board_of(engine) else { return };
    let params = &board.plot_params;
    for (name, on) in [
        ("plot_drawing_sheet", params.plot_drawing_sheet),
        ("subtract_solder_mask_from_silk", params.subtract_mask_from_silk),
        ("sketch_pads_on_fab_layers", params.sketch_pads_on_fab_layers),
        ("plot_pad_numbers", params.plot_pad_numbers),
        ("use_drill_origin", params.use_aux_origin),
        ("mirror", params.mirror),
        ("negative", params.negative),
        ("use_x2_format", params.use_gerber_x2_format),
        ("include_netlist_attributes", params.include_gerber_netlist_info),
        ("use_protel_file_extension", params.use_gerber_protel_extensions),
        ("create_gerber_job_file", params.create_gerber_job_file),
        ("disable_aperture_macros", params.gerber_disable_apert_macros),
        ("fit_page_to_board", params.svg_fit_page_to_board),
        ("polygon_mode", params.dxf_polygon_mode),
        ("single_file", params.pdf_single),
        ("pdf_metadata", params.pdf_metadata),
        ("front_fp_property_popups", params.pdf_front_fp_property_popups),
        ("back_fp_property_popups", params.pdf_back_fp_property_popups),
        ("force_a4", params.a4_output),
    ] {
        form.toggle(name, on);
    }
    form.choose("black_and_white", if params.black_and_white { "Black and white" } else { "Color" });
    form.choose("dnp", if params.hide_dnp_fps_on_fab_layers { "hide" } else if params.crossout_dnp_fps_on_fab_layers || params.sketch_dnp_fps_on_fab_layers { "crossout" } else { "show" });
    form.choose("drill_shape", match params.drill_marks {
        SMALL_DRILL_SHAPE => "small",
        FULL_DRILL_SHAPE => "full",
        _ => "none",
    });
    form.choose("gerber_precision", if params.gerber_precision == 6 { "6" } else { "5" });
    form.choose("dxf_units", if params.dxf_units_inch { "in" } else { "mm" });
    form.fill("svg_precision", &params.svg_precision.to_string());
    form.fill("background_color", &params.pdf_background_color.to_css_string());
    form.fill("x_scale_factor", &params.fine_scale_adjust_x.to_string());
    form.fill("y_scale_factor", &params.fine_scale_adjust_y.to_string());
}

impl State {
    pub(super) fn plot_board(&mut self) {
        let Some(mut form) = Form::of_export(self, &SPEC) else {
            self.say(Kind::Refusal { near: None }, "Plot", "The project has no board.");
            return;
        };
        if let Some(engine) = self.engine.as_ref() {
            board_defaults(&mut form, engine);
        }
        self.ui.palette_open = true;
        self.palette.form = Some(form);
        super::palette::form::check(self);
    }
}

pub mod scenes {
    use super::super::State;
    use super::super::palette::form;

    pub fn produce(s: &mut State) {
        use super::super::confirm::{self, Dialog, Reply};

        s.set_view(super::super::View::Board);
        let dialog = Dialog::new("Produce PCB with Kelvin", "Choose the layers and output folder in Kelvin, then send the production files to your manufacturer.", |s, answer| {
            if answer.reply == Reply::Ok {
                s.plot_board();
            }
        }).buttons(&[(Reply::Ok, "Generate production files…"), (Reply::Cancel, "Cancel")], Some(Reply::Ok));
        confirm::show(s, dialog);
    }

    pub fn open(s: &mut State) {
        s.set_view(super::super::View::Board);
        s.plot_board();
    }

    pub fn mask(s: &mut State) {
        let call = kelvin_engine::core::Call { command: "mask_paste.set".into(), args: serde_json::json!({ "solder_mask_min_width": 100_000 }) };
        s.engine_apply(call).expect("scene plot-board-mask: mask_paste.set");
        open(s);
    }

    pub fn drc(s: &mut State) {
        open(s);
        s.run_drc();
        s.wait_for_check();
        if let Some(finished) = &mut s.checks.drc {
            finished.seconds = 0.0;
        }
    }

    pub fn pdf(s: &mut State) {
        open(s);
        if let Some(form) = s.palette.form.as_mut() {
            form.choose("format", "pdf");
            form.choose("black_and_white", "Color");
        }
        form::check(s);
    }

    pub fn dxf(s: &mut State) {
        open(s);
        if let Some(form) = s.palette.form.as_mut() {
            form.choose("format", "dxf");
            form.toggle("polygon_mode", false);
            form.toggle("dxf_stroke_font", false);
        }
        form::check(s);
    }

    pub fn none(s: &mut State) {
        open(s);
        if let Some(form) = s.palette.form.as_mut() {
            form.tick_all("layers", false);
        }
        form::check(s);
    }
}
