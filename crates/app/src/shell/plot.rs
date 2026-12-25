// Port of KiCad 10.0.8 eeschema/dialogs/dialog_plot_schematic.cpp (DIALOG_PLOT_SCHEMATIC, plotSchematic) and eeschema/sch_plotter.cpp: File > Plot of the schematic view as the argument form of the plot job, whose parameters are the dialog's controls.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use kelvin_engine::core::{ArgDef, ArgKind, DocId, Engine};
use kelvin_engine::jobs::{ExportSchPlot, SchPlotFormat};
use kelvin_engine::project::{Project, env_vars::stock_data_dir, user_settings_dir};
use kelvin_engine::plot::dxf::DxfUnits;
use kelvin_engine::sch::plot::job::run_export_in;
use kelvin_engine::settings::eeschema_settings::new_eeschema_settings;
use kelvin_engine::settings::settings_manager::SettingsManager;
use serde_json::{Value, json};

use super::palette::form::{ExportSpec, JobOption, JobSpec, Runner, Task, Written};
use super::{State, View};
use crate::shell::feedback::Kind;

const IU_PER_MM: f64 = 10_000.0;

const ARGS: [ArgDef; 14] = [
    ArgDef::new("format", ArgKind::Text, "").values(&["pdf", "svg", "dxf", "post"]).default("\"pdf\""),
    ArgDef::new("plot_all", ArgKind::Bool, "").default("true"),
    ArgDef::new("plot_drawing_sheet", ArgKind::Bool, "").default("true"),
    ArgDef::new("page_size", ArgKind::Text, "").values(&["auto", "A4", "A"]).default("\"auto\""),
    ArgDef::new("black_and_white", ArgKind::Bool, "").default("false"),
    ArgDef::new("use_background_color", ArgKind::Bool, "").default("true"),
    ArgDef::new("min_pen_width", ArgKind::Integer, "A length in nanometres.").default("84700"),
    ArgDef::new("color_theme", ArgKind::Text, ""),
    ArgDef::new("variant_name", ArgKind::Text, "None chosen plots the default variant."),
    ArgDef::new("dxf_units", ArgKind::Text, "").values(&["inch", "mm"]).default("\"inch\""),
    ArgDef::new("pdf_property_popups", ArgKind::Bool, "").default("true"),
    ArgDef::new("pdf_hierarchical_links", ArgKind::Bool, "").default("true"),
    ArgDef::new("pdf_metadata", ArgKind::Bool, "").default("true"),
    ArgDef::new("open_file_after_plot", ArgKind::Bool, "Open the output file with its associated application after the plot.").default("false"),
];

pub(super) const JOB: JobSpec = JobSpec {
    output_note: "A PDF takes the name of the project.",
    options,
    verb: "Plot",
    ..JobSpec::to_folder("Plot Schematic", "sch.plot", &ARGS, output_directory, Runner::Worker(run))
};

pub(super) const SPEC: ExportSpec = ExportSpec {
    shown,
    job: Some(&JOB),
    about: "Writes every sheet of the schematic as one PDF, or as one SVG, DXF or PostScript file for each sheet.",
    labels: &[
        ("format", "Output mode"),
        ("plot_all", "Plot all pages"),
        ("plot_drawing_sheet", "Plot drawing sheet"),
        ("page_size", "Page size"),
        ("black_and_white", "Black and white"),
        ("use_background_color", "Plot background color"),
        ("min_pen_width", "Minimum line width"),
        ("color_theme", "Color theme"),
        ("variant_name", "Design variant"),
        ("dxf_units", "DXF export units"),
        ("pdf_property_popups", "Generate property popups"),
        ("pdf_hierarchical_links", "Generate clickable links for hierarchical elements"),
        ("pdf_metadata", "Generate metadata from AUTHOR and SUBJECT variables"),
        ("open_file_after_plot", "Open file after plot"),
    ],
    choices: &[("format", &["PDF", "SVG", "DXF", "PostScript"]), ("page_size", &["Each sheet's size", "A4", "A"]), ("dxf_units", &["Inches", "Millimeters"])],
    ..ExportSpec::EMPTY
};

pub(super) fn theme_option(current: &str) -> JobOption {
    let directory = user_settings_dir();
    let mut manager = SettingsManager::new(directory.unwrap_or_default());
    manager.stock_colors_path = stock_data_dir().map(|dir| dir.join("colors"));
    manager.load_all_color_settings();
    let themes = manager.get_color_settings_list();
    let chosen = themes.iter().position(|theme| theme.filename == current);
    JobOption::new("color_theme", themes.iter().map(|theme| theme.values.name().to_owned()).collect(), chosen)
}

pub(super) fn options(engine: &Engine) -> Vec<JobOption> {
    let mut editor = new_eeschema_settings();
    let _ = editor.load_from_file(user_settings_dir().as_deref());
    vec![theme_option(&editor.values.base.params.appearance_color_theme), variants(engine, "variant_name")]
}

pub(super) fn variants(engine: &Engine, arg: &'static str) -> JobOption {
    let values = engine.design().schematic.as_ref().map(|_| engine.design().schematic().variants.names.iter().cloned().collect()).unwrap_or_default();
    JobOption::new(arg, values, None)
}

fn shown(values: &Value, name: &str) -> bool {
    let format = values["format"].as_str().unwrap_or("pdf");
    match name {
        "dxf_units" => format == "dxf",
        "open_file_after_plot" => format == "pdf",
        _ => !name.starts_with("pdf_") || format == "pdf",
    }
}

pub(super) fn root_file(engine: &Engine) -> Option<PathBuf> {
    engine.design().schematic.as_ref()?;
    Some(engine.design().file(DocId::Screen(0)).to_path_buf())
}

pub(super) fn output_directory(engine: &Engine) -> Option<String> {
    Some(root_file(engine)?.parent()?.to_string_lossy().into_owned())
}

pub(super) fn unsaved(engine: &Engine) -> bool {
    let documents = engine.design().documents();
    engine.modified().iter().any(|doc| documents.contains(doc))
}

struct Snapshot {
    directory: PathBuf,
    root: PathBuf,
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

impl Snapshot {
    fn of(engine: &Engine, root: &Path) -> Result<Self, String> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let design = engine.design();
        let screens: Vec<PathBuf> = (0..design.schematic().screens.len()).map(|index| design.file(DocId::Screen(index)).to_path_buf()).collect();
        let mut base = root.parent().ok_or("The schematic has no folder.")?.to_path_buf();
        for file in &screens {
            base = base.ancestors().find(|ancestor| file.starts_with(ancestor)).ok_or("The sheets are on different drives.")?.to_path_buf();
        }
        let directory = std::env::temp_dir().join(format!("kelvin-plot-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let snapshot = Snapshot { root: directory.join(root.strip_prefix(&base).map_err(|error| error.to_string())?), directory };
        let write = |relative: &Path, text: &[u8]| -> Result<(), String> {
            let target = snapshot.directory.join(relative);
            std::fs::create_dir_all(target.parent().unwrap_or(&snapshot.directory)).map_err(|error| error.to_string())?;
            std::fs::write(&target, text).map_err(|error| format!("Failed to write the copy of {}: {error}", relative.display()))
        };
        for (index, file) in screens.iter().enumerate() {
            write(file.strip_prefix(&base).map_err(|error| error.to_string())?, design.render(DocId::Screen(index)).as_bytes())?;
        }
        let project = root.with_extension("kicad_pro");
        if let Ok(text) = std::fs::read(&project) {
            write(project.strip_prefix(&base).map_err(|error| error.to_string())?, &text)?;
        }
        Ok(snapshot)
    }
}

fn project_drawing_sheet(root: &Path) -> String {
    let Ok(project) = Project::open(&root.with_extension("kicad_pro")) else { return String::new() };
    let name = project.file.schematic_drawing_sheet_file();
    if name.is_empty() || name.starts_with(kelvin_engine::project::EMBED_PREFIX) {
        return name;
    }
    let expanded = project.environment.expand(&name, true);
    root.parent().unwrap_or(Path::new("")).join(expanded).to_string_lossy().into_owned()
}

pub(super) fn to_open(args: &Value, files: &[String]) -> Option<PathBuf> {
    let wanted = args["format"].as_str().unwrap_or("pdf") == "pdf" && args["open_file_after_plot"].as_bool() == Some(true);
    wanted.then(|| files.first().map(PathBuf::from)).flatten()
}

pub(super) fn run(engine: &Engine, args: &Value, directory: &Path) -> Result<Task, String> {
    let root = root_file(engine).ok_or("The project has no schematic.")?;
    let edited = unsaved(engine).then(|| engine.aside());
    let (args, directory) = (args.clone(), directory.to_path_buf());
    Ok(Box::new(move || write(edited.as_ref(), &root, &args, &directory)))
}

fn write(edited: Option<&Engine>, root: &Path, args: &Value, directory: &Path) -> Result<Written, String> {
    let format = args["format"].as_str().unwrap_or("pdf");
    let plot_format = match format {
        "svg" => SchPlotFormat::Svg,
        "dxf" => SchPlotFormat::Dxf,
        "post" => SchPlotFormat::Post,
        _ => SchPlotFormat::Pdf,
    };
    let mut settings = args.clone();
    settings["min_pen_width"] = json!((args["min_pen_width"].as_f64().unwrap_or(84_700.0) * (IU_PER_MM / 1e6)).round() as i64);
    let mut job = ExportSchPlot::new(plot_format);
    job.plot.read_params(&settings).map_err(|error| error.to_string())?;
    let snapshot = edited.map(|engine| Snapshot::of(engine, root)).transpose()?;
    job.plot.filename = snapshot.as_ref().map_or(root, |snapshot| &snapshot.root).to_string_lossy().into_owned();
    if snapshot.is_some() {
        job.plot.drawing_sheet = project_drawing_sheet(root);
    }
    let variant = args["variant_name"].as_str().unwrap_or_default();
    job.plot.variant_names = if variant.is_empty() { Vec::new() } else { vec![variant.to_owned()] };
    if !job.plot.plot_all {
        job.plot.plot_pages = args["current_page"].as_str().map(|page| vec![page.to_owned()]).unwrap_or_default();
    }
    let output = if plot_format == SchPlotFormat::Pdf { directory.join(root.with_extension("pdf").file_name().unwrap_or_default()) } else { directory.to_path_buf() };
    job.base.output_path = output.to_string_lossy().into_owned();
    let units = if args["dxf_units"].as_str() == Some("mm") { DxfUnits::Mm } else { DxfUnits::Inch };
    let (files, notes) = run_export_in(&job, units).map_err(|error| error.to_string())?;
    if let Some(file) = to_open(args, &files) {
        crate::project_manager::files::launch(&file);
    }
    Ok((files, notes))
}

impl State {
    pub(super) fn print(&mut self) {
        if self.ui.view == View::Gerber {
            self.open_gerber_print();
            return;
        }
        if self.ui.view == View::Board {
            self.print_board();
            return;
        }
        if self.ui.view == View::Schematic {
            self.print_schematic();
            return;
        }
        self.plot();
        self.fill_form(|form| {
            form.choose("format", "pdf");
        });
    }

    pub(super) fn plot(&mut self) {
        if self.ui.view == View::Board {
            self.plot_board();
            return;
        }
        if self.ui.view != View::Schematic {
            self.say(Kind::Refusal { near: None }, "Plot", "Open the schematic or the board to plot it.");
            return;
        }
        self.open_export_form(&SPEC, "Plot", "The project has no schematic.");
    }
}

pub mod scenes {
    use super::super::{State, View};

    pub fn open(s: &mut State) {
        s.set_view(View::Schematic);
        s.plot();
    }

    pub fn current(s: &mut State) {
        open(s);
        s.fill_form(|form| {
            form.toggle("plot_all", false);
            form.choose("format", "svg");
        });
    }
}
