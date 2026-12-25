// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_export_2581.cpp (DIALOG_EXPORT_2581) and pcbnew/dialogs/dialog_export_odbpp.cpp (DIALOG_EXPORT_ODBPP) and pcbnew/dialogs/dialog_export_step.cpp (DIALOG_EXPORT_STEP): Export IPC-2581, Export ODB++ and Export 3D Model as the argument forms of their jobs.

use std::path::Path;

use kelvin_engine::core::{ArgDef, ArgKind, Engine};
use kelvin_engine::jobs::{ExportPcbIpc2581, ExportPcbOdb, Job};
use kelvin_engine::pcb::export::jobs::run as run_export_job;
use kelvin_engine::core::Call;
use serde_json::{Value, json};

use super::fab_board::board_path;
use super::job_run;
use super::keymap::Action;
use super::palette::form::{ExportSpec, Extras, Form, Input, JobOption, JobSpec, Runner, Task};
use super::State;

const IPC_ARGS: [ArgDef; 10] = [
    ArgDef::new("units", ArgKind::Text, "").values(&["mm", "in"]).default("\"mm\""),
    ArgDef::new("version", ArgKind::Text, "").values(&["C", "B"]).default("\"C\""),
    ArgDef::new("precision", ArgKind::Integer, "Digits after the decimal point").default("6"),
    ArgDef::new("compress", ArgKind::Bool, "Writes a zip archive that holds the XML file").default("false"),
    ArgDef::new("field_bom_map.internal_id", ArgKind::Text, "The symbol field that holds your internal part number"),
    ArgDef::new("field_bom_map.mfg_pn", ArgKind::Text, "The symbol field that holds the manufacturer part number"),
    ArgDef::new("field_bom_map.mfg", ArgKind::Text, "The symbol field that holds the manufacturer"),
    ArgDef::new("field_bom_map.dist_pn", ArgKind::Text, "The symbol field that holds the distributor part number"),
    ArgDef::new("field_bom_map.dist", ArgKind::Text, "The symbol field that holds the distributor"),
    ArgDef::new("bom_rev", ArgKind::Text, "The revision of the bill of materials in the file"),
];

const IPC_JOB: JobSpec = JobSpec {
    notice,
    options: ipc_options,
    suffix: ipc_suffix,
    extras: Some(&IPC_EXTRAS),
    ..JobSpec::to_file("Export IPC-2581", "pcb.export_ipc2581", &IPC_ARGS, ipc_file, Runner::Worker(run_ipc))
};

static IPC_EXTRAS: Extras = Extras { remember: |engine, values, path| Some(ipc_remember(engine, values, path)), movable: &[], below: |_, _| None, risk: |_| None };

fn ipc_shown(values: &Value, name: &str) -> bool {
    let part = |part: &str| values[part].as_str().is_some_and(|value| !value.is_empty() && value != NO_FIELD);
    match name {
        MFG => part(MFG_PN),
        DIST => part(DIST_PN),
        _ => true,
    }
}

pub(super) const IPC: ExportSpec = ExportSpec {
    shown: ipc_shown,
    job: Some(&IPC_JOB),
    initial: &[("field_bom_map.dist", NOT_AVAILABLE)],
    about: "Writes the board as one IPC-2581 file for a fab that takes a single data package.",
    labels: &[
        ("units", "Units"),
        ("version", "Standard version"),
        ("precision", "Precision"),
        ("compress", "Compress the output"),
        ("field_bom_map.internal_id", "Internal ID field"),
        ("field_bom_map.mfg_pn", "Manufacturer part number field"),
        ("field_bom_map.mfg", "Manufacturer field"),
        ("field_bom_map.dist_pn", "Distributor part number field"),
        ("field_bom_map.dist", "Distributor field"),
        ("bom_rev", "BOM revision"),
    ],
    choices: &[("units", &["Millimeters", "Inches"]), ("version", &["C", "B"])],
    ..ExportSpec::EMPTY
};

const ODB_ARGS: [ArgDef; 4] = [
    ArgDef::new("units", ArgKind::Text, "").values(&["mm", "in"]).default("\"mm\""),
    ArgDef::new("precision", ArgKind::Integer, "Digits after the decimal point").default("4"),
    ArgDef::new("compression", ArgKind::Text, "").values(&["zip", "tgz", "none"]).default("\"zip\""),
    ArgDef::new("check_zones", ArgKind::Bool, "Fills the zones again before the export").default("false"),
];

const ODB_JOB: JobSpec = JobSpec {
    output: "Output",
    output_note: "A file for zip and tgz; a folder for none.",
    notice,
    placeholder: "Path of the file or folder to write",
    ..JobSpec::to_file("Export ODB++", "pcb.export_odb", &ODB_ARGS, odb_output, Runner::Worker(run_odb))
};

pub(super) const ODB: ExportSpec = ExportSpec {
    job: Some(&ODB_JOB),
    about: "Writes the board as an ODB++ data package for a fab that takes ODB++.",
    labels: &[("units", "Units"), ("precision", "Precision"), ("compression", "Output compression"), ("check_zones", "Check zone fills before the export")],
    choices: &[("units", &["Millimeters", "Inches"]), ("compression", &["ZIP", "TGZ", "None"])],
    ..ExportSpec::EMPTY
};

const NO_FIELD: &str = "<none>";
const NOT_AVAILABLE: &str = "N/A";
const MFG_PN: &str = "field_bom_map.mfg_pn";
const MFG: &str = "field_bom_map.mfg";
const DIST_PN: &str = "field_bom_map.dist_pn";
const DIST: &str = "field_bom_map.dist";
const FIELD_CHOICES: [&str; 4] = ["field_bom_map.internal_id", MFG_PN, MFG, DIST_PN];
const DISTRIBUTORS: [(&str, &str); 10] = [
    ("DIGIKEY", "Digi-Key"),
    ("DIGI-KEY", "Digi-Key"),
    ("MOUSER", "Mouser"),
    ("NEWARK", "Newark"),
    ("RS COMPONENTS", "RS Components"),
    ("FARNELL", "Farnell"),
    ("ARROW", "Arrow"),
    ("AVNET", "Avnet"),
    ("TME", "TME"),
    ("LCSC", "LCSC"),
];

fn saved(engine: &Engine, key: &str) -> String {
    engine.project.as_ref().and_then(|project| project.file.get(&format!("board.ipc2581.{key}"))).and_then(Value::as_str).unwrap_or_default().to_owned()
}

fn ipc_options(engine: &Engine) -> Vec<JobOption> {
    let names: std::collections::BTreeSet<String> = engine.design().board.as_ref().map(|(_, board)| board.footprints.iter().flat_map(|footprint| footprint.fields.iter().map(|field| field.name())).collect()).unwrap_or_default();
    let values: Vec<String> = std::iter::once(NO_FIELD.to_owned()).chain(names).collect();
    let position = |key: &str| values.iter().position(|value| *value == saved(engine, key)).filter(|_| !saved(engine, key).is_empty());
    let manufacturer_part = position("mpn");
    FIELD_CHOICES
        .iter()
        .map(|arg| {
            let chosen = match *arg {
                MFG_PN => manufacturer_part,
                MFG => manufacturer_part.and(position("mfg")),
                DIST_PN => position("distpn"),
                _ => None,
            };
            JobOption::new(arg, values.clone(), Some(chosen.unwrap_or(0)))
        })
        .collect()
}

fn ipc_restore(engine: &Engine, form: &mut Form) {
    let revision = Some(saved(engine, "bom_rev")).filter(|revision| !revision.is_empty()).unwrap_or_else(|| saved(engine, "sch_revision"));
    form.fill("bom_rev", &revision);
    if chosen_field(form, DIST_PN).is_some() {
        form.fill(DIST, &saved(engine, "dist"));
    }
}

fn ipc_remember(_: &Engine, values: &Value, _: &Path) -> Call {
    let field = |name: &str| values[name].as_str().filter(|value| !value.is_empty() && *value != NO_FIELD).unwrap_or_default().to_owned();
    let manufacturer_part = field(MFG_PN);
    let manufacturer = if manufacturer_part.is_empty() { String::new() } else { field(MFG) };
    let distributor_part = field(DIST_PN);
    let distributor = values[DIST].as_str().filter(|value| !distributor_part.is_empty() && *value != NOT_AVAILABLE).unwrap_or_default();
    let args = json!({ "internal_id": field("field_bom_map.internal_id"), "mpn": manufacturer_part, "mfg": manufacturer, "distpn": distributor_part, "dist": distributor, "bom_rev": values["bom_rev"].as_str().unwrap_or_default() });
    Call { command: "project.set_ipc2581_bom".into(), args }
}

fn chosen_field(form: &Form, name: &str) -> Option<String> {
    let field = form.fields.iter().find(|field| field.def.name == name)?;
    let Input::Choice(Some(at)) = field.input else { return None };
    field.choices().get(at).and_then(Value::as_str).map(str::to_owned).filter(|value| value != NO_FIELD)
}

pub(crate) fn ipc_changed(form: &mut Form, name: &str) {
    if name == MFG_PN && chosen_field(form, MFG_PN).is_some() && chosen_field(form, MFG).is_none() {
        if let Some(field) = form.fields.iter_mut().find(|field| field.def.name == MFG) {
            let guess = ["manufacturer", "mfg"].iter().find_map(|word| field.choices().iter().position(|choice| choice.as_str().is_some_and(|choice| choice.eq_ignore_ascii_case(word))));
            if let Some(at) = guess {
                field.input = Input::Choice(Some(at));
            }
        }
    }
    if name == DIST_PN {
        let current = form.values().get(DIST).and_then(Value::as_str).unwrap_or_default().to_owned();
        match chosen_field(form, DIST_PN) {
            None => {
                form.fill(DIST, NOT_AVAILABLE);
            }
            Some(part_number) if current == NOT_AVAILABLE => {
                let upper = part_number.to_uppercase();
                if let Some((_, distributor)) = DISTRIBUTORS.iter().find(|(word, _)| upper.contains(word)) {
                    form.fill(DIST, distributor);
                }
            }
            Some(_) => {}
        }
    }
}

fn ipc_suffix(values: &Value) -> Option<&'static str> {
    Some(if values["compress"].as_bool() == Some(true) { "zip" } else { "xml" })
}

fn ipc_file(engine: &Engine) -> Option<String> {
    Some(board_path(engine)?.with_extension("xml").to_string_lossy().into_owned())
}

fn odb_output(engine: &Engine) -> Option<String> {
    let board = board_path(engine)?;
    let stem = board.file_stem()?.to_string_lossy().into_owned();
    Some(board.with_file_name(format!("{stem}-odb.zip")).to_string_lossy().into_owned())
}

fn notice(engine: &Engine) -> Option<String> {
    super::plot::unsaved(engine).then(|| "Unsaved changes are not in the file: save first.".to_owned())
}

fn run_ipc(engine: &Engine, args: &Value, file: &Path) -> Result<Task, String> {
    let board = board_path(engine).ok_or("The project has no board.")?;
    let mut job = ExportPcbIpc2581::default();
    let mut args = args.clone();
    let none = |args: &Value, name: &str| args[name].as_str().is_none_or(|value| value.is_empty() || value == NO_FIELD);
    let (manufacturer_off, distributor_off) = (none(&args, MFG_PN), none(&args, DIST_PN) || args[DIST].as_str() == Some(NOT_AVAILABLE));
    for name in FIELD_CHOICES {
        if none(&args, name) {
            args[name] = Value::String(String::new());
        }
    }
    if manufacturer_off {
        args[MFG] = Value::String(String::new());
    }
    if distributor_off {
        args[DIST] = Value::String(String::new());
    }
    job.read_params(&args).map_err(|error| error.to_string())?;
    job.filename = board.to_string_lossy().into_owned();
    job.base.output_path = file.to_string_lossy().into_owned();
    let file = file.to_path_buf();
    Ok(Box::new(move || {
        let outcome = run_export_job(&Job::ExportPcbIpc2581(job)).ok_or("The IPC-2581 job is not run here.")?;
        job_run::finish(outcome, file.parent().unwrap_or(&file), job_run::started(), Some(&file))
    }))
}

fn run_odb(engine: &Engine, args: &Value, output: &Path) -> Result<Task, String> {
    let board = board_path(engine).ok_or("The project has no board.")?;
    let mut job = ExportPcbOdb::default();
    job.read_params(args).map_err(|error| error.to_string())?;
    job.filename = board.to_string_lossy().into_owned();
    job.base.output_path = output.to_string_lossy().into_owned();
    let output = output.to_path_buf();
    Ok(Box::new(move || {
        let outcome = run_export_job(&Job::ExportPcbOdb(job)).ok_or("The ODB++ job is not run here.")?;
        job_run::finish(outcome, output.parent().unwrap_or(&output), job_run::started(), Some(&output))
    }))
}

fn spec_of(action: Action) -> Option<&'static ExportSpec> {
    match action {
        Action::ExportIpc2581 => Some(&IPC),
        Action::ExportOdb => Some(&ODB),
        _ => None,
    }
}

impl State {
    pub(super) fn board_files(&mut self, action: Action) {
        let Some(spec) = spec_of(action) else { return };
        let Some(mut form) = self.export_form(spec, spec.job.map_or("Export", |job| job.title), "The project has no board.") else { return };
        if action == Action::ExportIpc2581
            && let Some(engine) = self.engine.as_ref()
        {
            ipc_restore(engine, &mut form);
        }
        self.show_form(form);
    }
}

pub mod scenes {
    use super::super::{State, View};
    use super::Action;

    pub fn ipc2581(s: &mut State) {
        s.set_view(View::Board);
        s.board_files(Action::ExportIpc2581);
    }

    pub fn odb(s: &mut State) {
        s.set_view(View::Board);
        s.board_files(Action::ExportOdb);
    }
}
