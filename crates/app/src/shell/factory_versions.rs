use std::path::Path;

use kelvin_engine::core::{ArgDef, ArgKind, Engine};
use kelvin_engine::core::variant_compare::version_names;
use kelvin_engine::fab::versions::{self, Request};
use serde_json::Value;

use super::State;
use super::palette::form::{ExportSpec, JobSpec, Runner, Task};

const ARGS: [ArgDef; 2] = [
    ArgDef::new("zip", ArgKind::Bool, "One ZIP file for each version, ready to send.").default("false"),
    ArgDef::new("refill", ArgKind::Bool, "Fill the copper zones again before plotting.").default("true"),
];

const JOB: JobSpec = JobSpec {
    output_note: "Files with the same names are replaced.",
    notice,
    preview,
    verb: "Generate",
    ..JobSpec::to_folder("Factory Files for All Versions", "fab.all_versions", &ARGS, default_output, Runner::Worker(run))
};

const SPEC: ExportSpec = ExportSpec {
    job: Some(&JOB),
    about: "One folder for each version with its parts list, position file and assembly drawings. The Gerber and drill files are written once when every version gives the same ones.",
    labels: &[("zip", "ZIP files"), ("refill", "Refill zones")],
    ..ExportSpec::EMPTY
};

fn default_output(engine: &Engine) -> Option<String> {
    Some(Path::new(&super::plot_board::output_directory(engine)?).join("versions").to_string_lossy().into_owned())
}

fn notice(engine: &Engine) -> Option<String> {
    let mut said = versions::warnings(engine.design());
    if super::plot::unsaved(engine) {
        said.insert(0, "Unsaved changes are not in the files: save first.".to_owned());
    }
    (!said.is_empty()).then(|| said.join(" "))
}

fn preview(engine: &Engine, args: &Value) -> Vec<String> {
    let zip = if args["zip"].as_bool() == Some(true) { ".zip" } else { "" };
    let mut taken = Vec::new();
    for name in std::iter::once(versions::MAIN.to_owned()).chain(version_names(engine.design())) {
        taken.push(versions::folder_name(&name, &taken));
    }
    taken.into_iter().map(|folder| format!("{folder}{zip}")).collect()
}

fn run(engine: &Engine, args: &Value, directory: &Path) -> Result<Task, String> {
    let board = super::fab_board::board_path(engine).ok_or("The project has no board.")?.to_path_buf();
    let schematic = versions::schematic_beside(&board);
    let request = Request::of(engine.design(), board, schematic, args["refill"].as_bool() != Some(false), args["zip"].as_bool() == Some(true));
    let warnings = versions::warnings(engine.design());
    let directory = directory.to_path_buf();
    Ok(Box::new(move || {
        let written = versions::produce(&request).and_then(|produced| produced.write_to(&directory)).map_err(|error| error.to_string())?;
        Ok((written.iter().map(|path| path.to_string_lossy().into_owned()).collect(), warnings))
    }))
}

impl State {
    pub(super) fn export_all_versions(&mut self) {
        if self.engine.as_ref().is_some_and(|engine| version_names(engine.design()).is_empty()) {
            self.say(super::feedback::Kind::Refusal { near: None }, "Factory files for all versions", "This design has one version. Add a version in the symbol fields table first.");
            return;
        }
        self.open_export_form(&SPEC, JOB.title, "The project has no board.");
    }
}

pub(super) mod scenes {
    use super::super::{State, View};

    pub fn open(s: &mut State) {
        s.set_view(View::Board);
        s.export_all_versions();
    }

    pub fn run(s: &mut State) {
        open(s);
        crate::shell::palette::form::apply(s);
    }
}
