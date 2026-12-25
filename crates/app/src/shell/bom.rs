// Port of KiCad 10.0.8 eeschema/dialogs/dialog_symbol_fields_table.cpp (the Export tab: OnExport, GetCurrentBomFmtSettings) and eeschema/eeschema_jobs_handler.cpp (JobExportBom): Tools > Generate BOM as the argument form of the BOM job.

use std::path::Path;

use kelvin_engine::core::{ArgDef, ArgKind, Engine};
use kelvin_engine::jobs::{ExportSchBom, Job, sch_bom};
use kelvin_engine::pcb::export::Severity;
use kelvin_engine::settings::bom_settings::BomFmtPreset;
use kelvin_engine::settings::params::ParamValue;
use serde_json::{Value, json};

use super::palette::form::{ExportSpec, JobOption, JobSpec, Runner, Task};
use super::plot::{root_file, unsaved};
use super::{State, View};
use crate::shell::feedback::Kind;

const ARGS: [ArgDef; 8] = [
    ArgDef::new("bom_preset_name", ArgKind::Text, "Sets the fields, their order, the grouping and the sort.").default("\"Grouped By Value\""),
    ArgDef::new("bom_format_preset_name", ArgKind::Text, "Sets the delimiters.").default("\"CSV\""),
    ArgDef::new("exclude_dnp", ArgKind::Bool, "").default("false"),
    ArgDef::new("variant_name", ArgKind::Text, "None chosen takes the current variant."),
    ArgDef::new("field_delimiter", ArgKind::Text, "Separates the fields of a line."),
    ArgDef::new("string_delimiter", ArgKind::Text, "Wraps each field."),
    ArgDef::new("ref_delimiter", ArgKind::Text, "Separates the references of one group."),
    ArgDef::new("ref_range_delimiter", ArgKind::Text, "Joins the ends of a run of references."),
];

const JOB: JobSpec = JobSpec {
    notice,
    options,
    ..JobSpec::to_file("Generate BOM", "sch.bom", &ARGS, output_file, Runner::Worker(run))
};

const SPEC: ExportSpec = ExportSpec {
    job: Some(&JOB),
    about: "Writes the bill of materials as a delimited text file, one line for each group of symbols.",
    labels: &[
        ("bom_preset_name", "BOM preset"),
        ("bom_format_preset_name", "Format preset"),
        ("exclude_dnp", "Exclude DNP"),
        ("variant_name", "Design variant"),
        ("field_delimiter", "Field delimiter"),
        ("string_delimiter", "String delimiter"),
        ("ref_delimiter", "Reference delimiter"),
        ("ref_range_delimiter", "Reference range delimiter"),
    ],
    ..ExportSpec::EMPTY
};

fn presets(engine: &Engine, arg: &'static str, list: &str, built_in: &[&str], chosen: usize) -> JobOption {
    let saved = engine.query("setup", &json!({ "page": "bom_presets" })).unwrap_or_default();
    let mut values: Vec<String> = built_in.iter().map(|name| (*name).to_owned()).collect();
    for preset in saved[list].as_array().into_iter().flatten() {
        if let Some(name) = preset["name"].as_str().filter(|name| !values.iter().any(|value| value == name)) {
            values.push(name.to_owned());
        }
    }
    JobOption::new(arg, values, Some(chosen))
}

fn delimiter_hints(engine: &Engine, option: &mut JobOption) {
    let saved = engine.query("setup", &json!({ "page": "bom_presets" })).unwrap_or_default();
    let built_in: Vec<Value> = BomFmtPreset::built_in_presets().iter().map(ParamValue::to_json).collect();
    let preset_of = |name: &str| built_in.iter().chain(saved["bom_fmt_presets"].as_array().into_iter().flatten()).find(|preset| preset["name"] == name).cloned().unwrap_or_default();
    let shown = |preset: &Value, key: &str| match preset[key].as_str().unwrap_or_default() {
        "" => "none".to_owned(),
        "\t" => "\\t (tab)".to_owned(),
        "," => ", (comma)".to_owned(),
        ";" => "; (semicolon)".to_owned(),
        "\"" => "\" (double quote)".to_owned(),
        "'" => "' (single quote)".to_owned(),
        text => text.to_owned(),
    };
    let presets: Vec<Value> = option.values.iter().map(|name| preset_of(name)).collect();
    option.follows = ["field_delimiter", "string_delimiter", "ref_delimiter", "ref_range_delimiter"].into_iter().map(|arg| (arg, presets.iter().map(|preset| shown(preset, arg)).collect())).collect();
}

fn options(engine: &Engine) -> Vec<JobOption> {
    vec![
        presets(engine, "bom_preset_name", "bom_presets", &["Default Editing", "Grouped By Value", "Grouped By Value and Footprint", "Attributes"], 1),
        {
            let mut formats = presets(engine, "bom_format_preset_name", "bom_fmt_presets", &["CSV", "TSV", "Semicolons"], 0);
            delimiter_hints(engine, &mut formats);
            formats
        },
        super::plot::variants(engine, "variant_name"),
    ]
}

fn output_file(engine: &Engine) -> Option<String> {
    Some(root_file(engine)?.with_extension("csv").to_string_lossy().into_owned())
}

fn notice(engine: &Engine) -> Option<String> {
    unsaved(engine).then(|| "Unsaved changes are not in the BOM: save first.".to_owned())
}

fn run(engine: &Engine, args: &Value, file: &Path) -> Result<Task, String> {
    let root = root_file(engine).ok_or("The project has no schematic.")?;
    let mut job = ExportSchBom::default();
    job.read_params(args).map_err(|error| error.to_string())?;
    job.filename = root.to_string_lossy().into_owned();
    job.base.output_path = file.to_string_lossy().into_owned();
    let variant = args["variant_name"].as_str().unwrap_or_default();
    job.variant_names = if variant.is_empty() { Vec::new() } else { vec![variant.to_owned()] };
    let file = file.to_string_lossy().into_owned();
    Ok(Box::new(move || {
        let outcome = sch_bom::run(&Job::ExportSchBom(job)).ok_or("The BOM job did not run.")?;
        let message = |wanted: Severity| outcome.reporter.messages.iter().filter(|(severity, _)| *severity == wanted).map(|(_, text)| text.trim().to_owned()).collect::<Vec<_>>();
        if outcome.code != 0 {
            return Err(message(Severity::Error).join(" "));
        }
        Ok((vec![file], Vec::new()))
    }))
}

impl State {
    pub(super) fn generate_bom(&mut self) {
        if self.ui.view != View::Schematic {
            self.say(Kind::Refusal { near: None }, "Generate BOM", "The bill of materials is made from the schematic here; the board's BOM is not in the shell yet.");
            return;
        }
        self.open_export_form(&SPEC, "Generate BOM", "The project has no schematic.");
    }
}

pub mod scenes {
    use super::super::{State, View};

    pub fn open(s: &mut State) {
        s.set_view(View::Schematic);
        s.generate_bom();
    }
}
