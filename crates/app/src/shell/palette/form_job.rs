use std::path::Path;

use kelvin_engine::core::{ArgDef, Call, Engine};
use rune::{El, TextEdit};
use serde_json::Value;

use super::super::State;
use crate::theme::Colors;

pub struct Export {
    pub spec: &'static ExportSpec,
    pub path: TextEdit,
    pub replace: bool,
    pub notice: Option<String>,
    pub log: Option<Vec<String>>,
    pub running: Option<u64>,
    pub suffix: Option<&'static str>,
}

impl Export {
    pub fn verb(&self) -> &'static str {
        self.spec.job.map_or("Export", |job| job.verb)
    }
}

pub struct JobOption {
    pub arg: &'static str,
    pub values: Vec<String>,
    pub chosen: Option<usize>,
    pub follows: Vec<(&'static str, Vec<String>)>,
    pub ticked: Option<Vec<bool>>,
}

impl JobOption {
    pub fn new(arg: &'static str, values: Vec<String>, chosen: Option<usize>) -> JobOption {
        JobOption { arg, values, chosen, follows: Vec::new(), ticked: None }
    }
}

pub type Written = (Vec<String>, Vec<String>);

pub type Task = Box<dyn FnOnce() -> Result<Written, String> + Send>;

pub enum Runner {
    Now(fn(&Engine, &Value, &Path) -> Result<Written, String>),
    Worker(fn(&Engine, &Value, &Path) -> Result<Task, String>),
}

pub struct Running {
    pub id: u64,
    pub title: &'static str,
    pub target: std::path::PathBuf,
    pub has_report: bool,
    pub drc_notice: bool,
    pub done: std::sync::mpsc::Receiver<Result<Written, String>>,
    pub files: Vec<std::path::PathBuf>,
    pub then: Option<Then>,
    pub job: std::sync::Arc<kelvin_engine::background_jobs::BackgroundJob>,
}

pub type Then = Box<dyn FnOnce(&mut State, Result<Written, String>)>;

pub struct JobSpec {
    pub title: &'static str,
    pub name: &'static str,
    pub args: &'static [ArgDef],
    pub output: &'static str,
    pub output_note: &'static str,
    pub default_output: fn(&Engine) -> Option<String>,
    pub notice: fn(&Engine) -> Option<String>,
    pub run: Runner,
    pub opens: bool,
    pub report: &'static str,
    pub file: bool,
    pub options: fn(&Engine) -> Vec<JobOption>,
    pub verb: &'static str,
    pub placeholder: &'static str,
    pub preview: fn(&Engine, &Value) -> Vec<String>,
    pub suffix: fn(&Value) -> Option<&'static str>,
    pub asks_before_replacing: Option<&'static str>,
    pub extras: Option<&'static Extras>,
}

impl JobSpec {
    pub const fn to_file(title: &'static str, name: &'static str, args: &'static [ArgDef], default_output: fn(&Engine) -> Option<String>, run: Runner) -> JobSpec {
        JobSpec {
            title,
            name,
            args,
            output: "Output file",
            output_note: "",
            default_output,
            notice: |_| None,
            run,
            opens: false,
            report: "",
            file: true,
            options: |_| Vec::new(),
            verb: "Export",
            placeholder: "Path of the file to write",
            preview: |_, _| Vec::new(),
            suffix: |_| None,
            asks_before_replacing: None,
            extras: None,
        }
    }

    pub const fn to_folder(title: &'static str, name: &'static str, args: &'static [ArgDef], default_output: fn(&Engine) -> Option<String>, run: Runner) -> JobSpec {
        JobSpec { output: "Output folder", file: false, placeholder: "Path of the output folder", ..JobSpec::to_file(title, name, args, default_output, run) }
    }
}

pub struct Extras {
    pub remember: fn(&Engine, &Value, &Path) -> Option<Call>,
    pub movable: &'static [&'static str],
    pub below: fn(&State, &Colors) -> Option<(El, f32)>,
    pub risk: fn(&State) -> Option<String>,
}

pub type Shown = fn(&Value, &str) -> bool;

pub struct ExportSpec {
    pub shown: Shown,
    pub job: Option<&'static JobSpec>,
    pub query: &'static str,
    pub files: &'static [(&'static str, &'static str)],
    pub initial: &'static [(&'static str, &'static str)],
    pub about: &'static str,
    pub labels: &'static [(&'static str, &'static str)],
    pub choices: &'static [(&'static str, &'static [&'static str])],
}

impl ExportSpec {
    pub const EMPTY: ExportSpec = ExportSpec { shown: |_, _| true, job: None, query: "", files: &[], initial: &[], about: "", labels: &[], choices: &[] };
}
