// Port of KiCad 10.0.8 eeschema/printing/dialog_print.cpp: the print dialog of the schematic (Print drawing sheet, Output mode, Print background color, color theme for printing), written as one PDF through the PDF plot job.

use std::path::Path;

use kelvin_engine::core::{ArgDef, ArgKind, Engine};
use serde_json::{Value, json};

use super::palette::form::{ExportSpec, JobOption, JobSpec, Runner, Task};
use super::plot;
use super::State;

const ARGS: [ArgDef; 4] = [
    ArgDef::new("plot_drawing_sheet", ArgKind::Bool, "").default("true"),
    ArgDef::new("black_and_white", ArgKind::Text, "").values(&["Color", "Black and white"]).default("\"Color\""),
    ArgDef::new("use_background_color", ArgKind::Bool, "").default("true"),
    ArgDef::new("color_theme", ArgKind::Text, ""),
];

const JOB: JobSpec = JobSpec { title: "Print", name: "sch.print", args: &ARGS, verb: "Print", run: Runner::Worker(run), options, ..plot::JOB };

const SPEC: ExportSpec = ExportSpec {
    shown,
    job: Some(&JOB),
    initial: &[],
    about: "Writes every sheet of the schematic as the pages of one PDF file that you print.",
    labels: &[
        ("plot_drawing_sheet", "Print drawing sheet"),
        ("black_and_white", "Output mode"),
        ("use_background_color", "Print background color"),
        ("color_theme", "Use a different color theme for printing"),
    ],
    choices: &[("black_and_white", &["Color", "Black and white"])],
    ..plot::SPEC
};

pub(super) fn shown(values: &Value, name: &str) -> bool {
    match name {
        "use_background_color" => values["black_and_white"].as_str() != Some("Black and white"),
        _ => true,
    }
}

fn options(engine: &Engine) -> Vec<JobOption> {
    plot::options(engine).into_iter().filter(|option| option.arg == "color_theme").collect()
}

fn prepared(args: &Value) -> Value {
    let mut args = args.clone();
    args["format"] = json!("pdf");
    args["black_and_white"] = json!(args["black_and_white"].as_str() == Some("Black and white"));
    args
}

fn run(engine: &Engine, args: &Value, directory: &Path) -> Result<Task, String> {
    plot::run(engine, &prepared(args), directory)
}

impl State {
    pub(super) fn print_schematic(&mut self) {
        let Some(form) = self.export_form(&SPEC, "Print", "The project has no schematic.") else { return };
        self.show_form(form);
        super::palette::form::check(self);
    }
}

pub mod scenes {
    use super::super::{State, View};

    pub fn open(s: &mut State) {
        s.set_view(View::Schematic);
        s.print_schematic();
    }
}
