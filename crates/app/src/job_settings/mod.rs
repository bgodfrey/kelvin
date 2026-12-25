// Port of KiCad 10.0.8 kicad/dialogs/dialog_copyfiles_job_settings.cpp and kicad/dialogs/dialog_executecommand_job_settings.cpp (TransferDataToWindow, TransferDataFromWindow, populateEnvironReadOnlyTable, onVarGridDClick) over the job of a jobset.
// Forced by Rune: the command is a plain multi-line text area, without the syntax highlighting of the code editor control of wxWidgets; its variable completion is a row of buttons below the area.

mod view;

pub mod scenes;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use kelvin_engine::jobs::{Job, expand_env_substitutions, project_path_variables};
use kelvin_engine::project::env_vars::versioned_env_var_name;
use rune::TextEdit;
use rune_kit::Kit;

use crate::library_tables::{environment, variables_of};
use crate::shell::State;
use crate::theme::kit;

pub use view::view;
pub(crate) use view::path_hint;

pub const OUTPUT_TMP_PATH_VAR_NAME: &str = "JOBSET_OUTPUT_WORK_PATH";
pub const RUNTIME_VALUE: &str = "<value set at runtime>";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    CopyFiles,
    Execute,
}

impl Kind {
    pub fn title(self) -> &'static str {
        match self {
            Kind::CopyFiles => "Copy Files Job Settings",
            Kind::Execute => "Execute Command Job Settings",
        }
    }
}

pub struct JobSettings {
    pub index: usize,
    pub kind: Kind,
    pub source: TextEdit,
    pub dest: TextEdit,
    pub generate_error: bool,
    pub overwrite: bool,
    pub command: TextEdit,
    pub output: TextEdit,
    pub ignore_exit_code: bool,
    pub record_output: bool,
    pub second_field: bool,
    pub variables: Vec<(String, String)>,
    pub error: Option<String>,
    pub kit: Kit,
}

fn panel(s: &mut State) -> &mut JobSettings {
    s.job_settings.as_mut().expect("the job settings are open")
}

fn predefined() -> Vec<String> {
    ["KIPRJMOD".to_owned(), versioned_env_var_name("SYMBOL_DIR"), versioned_env_var_name("3DMODEL_DIR"), versioned_env_var_name("FOOTPRINT_DIR"), versioned_env_var_name("TEMPLATE_DIR"), "KICAD_USER_TEMPLATE_DIR".to_owned(), "KICAD_PTEMPLATES".to_owned(), versioned_env_var_name("3RD_PARTY")].into()
}

fn completion_names(s: &State) -> BTreeSet<String> {
    let project: Option<&Path> = s.engine.as_ref().and_then(|engine| engine.project.as_ref()).map(|project| project.path.as_path());
    let mut names: BTreeSet<String> = predefined().into_iter().collect();
    let own: Vec<String> = project
        .and_then(|path| std::fs::read_to_string(path.with_extension("kicad_pro")).ok())
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|file| file.get("text_variables")?.as_object().map(|entries| entries.keys().cloned().collect()))
        .unwrap_or_default();
    names.extend(own);
    names.insert(OUTPUT_TMP_PATH_VAR_NAME.to_owned());
    names
}

impl JobSettings {
    fn active_field(&mut self) -> &mut TextEdit {
        match self.kind {
            Kind::CopyFiles if self.second_field => &mut self.dest,
            Kind::CopyFiles => &mut self.source,
            Kind::Execute if self.second_field => &mut self.output,
            Kind::Execute => &mut self.command,
        }
    }
}

fn completions(command: &TextEdit, variables: &[(String, String)]) -> Vec<(String, usize)> {
    let (start, end) = command.range();
    let Some(before) = command.text.get(..start).filter(|_| start == end) else { return Vec::new() };
    let word = before.char_indices().rev().find(|&(_, c)| !(c.is_alphanumeric() || c == '_')).map_or(0, |(at, c)| at + c.len_utf8());
    if !before[..word].ends_with("${") {
        return Vec::new();
    }
    let partial = before[word..].to_lowercase();
    let mut found: Vec<_> = variables.iter().filter_map(|(token, _)| {
        let name = token.strip_prefix("${")?.strip_suffix('}')?;
        name.to_lowercase().contains(&partial).then(|| (name.to_owned(), word))
    }).collect();
    found.sort_by_key(|(name, _)| name.to_lowercase());
    found
}

fn variable_table(s: &State, form: &JobSettings) -> Vec<(String, String)> {
    let environment = environment(s);
    let project: Option<&Path> = s.engine.as_ref().and_then(|engine| engine.project.as_ref()).map(|project| project.path.as_path());
    let text_variables: BTreeMap<String, String> = project.map(|path| project_path_variables(path, &BTreeMap::new())).unwrap_or_default();
    let mut unique = completion_names(s);
    for edit in [&form.command, &form.output, &form.source, &form.dest] {
        variables_of(&edit.text, &mut unique);
    }
    unique
        .into_iter()
        .map(|name| {
            let token = format!("${{{name}}}");
            let value = if name == OUTPUT_TMP_PATH_VAR_NAME {
                RUNTIME_VALUE.to_owned()
            } else {
                let expanded = expand_env_substitutions(&environment.expand(&token, true), &text_variables);
                if expanded == token { String::new() } else { expanded }
            };
            (token, value)
        })
        .collect()
}

impl State {
    pub fn job_settings_open(&mut self, index: usize) {
        let Some(entry) = self.manager.editor.as_ref().and_then(|editor| editor.jobset.jobs.get(index)) else { return };
        let mut form = JobSettings {
            index,
            kind: Kind::CopyFiles,
            source: TextEdit::new(""),
            dest: TextEdit::new(""),
            generate_error: false,
            overwrite: true,
            command: TextEdit::new(""),
            output: TextEdit::new(""),
            ignore_exit_code: false,
            record_output: true,
            second_field: false,
            variables: Vec::new(),
            error: None,
            kit: kit(&self.theme.c),
        };
        match &entry.job {
            Job::SpecialCopyFiles(job) => {
                form.source = TextEdit::new(&job.source);
                form.dest = TextEdit::new(&job.dest);
                form.generate_error = job.generate_error_on_no_copy;
                form.overwrite = job.overwrite_dest;
            }
            Job::SpecialExecute(job) => {
                form.kind = Kind::Execute;
                form.command = TextEdit::new(&job.command);
                form.output = TextEdit::new(&job.base.output_path);
                form.ignore_exit_code = job.ignore_exit_code;
                form.record_output = job.record_output;
            }
            _ => return,
        }
        form.variables = variable_table(self, &form);
        self.job_settings = Some(Box::new(form));
        self.ui.palette_open = false;
    }

    pub fn job_settings_close(&mut self) {
        self.job_settings = None;
    }

    pub fn job_settings_set(&mut self, change: impl FnOnce(&mut JobSettings)) {
        let form = panel(self);
        form.error = None;
        change(form);
    }

    pub fn job_settings_command_changed(&mut self) {
        self.job_settings_changed(false);
    }

    fn job_settings_changed(&mut self, second: bool) {
        let table = variable_table(self, self.job_settings.as_deref().expect("open"));
        let form = panel(self);
        form.second_field = second;
        form.error = None;
        form.variables = table;
    }

    pub fn job_settings_use_variable(&mut self, row: usize) {
        let form = panel(self);
        let Some((token, _)) = form.variables.get(row).cloned() else { return };
        form.active_field().insert(&token);
    }

    pub fn job_settings_complete(&mut self, start: usize, name: &str) {
        let command = panel(self).active_field();
        let (_, caret) = command.range();
        let closed = command.text[caret..].starts_with('}');
        command.set_selection(start, caret);
        command.insert(&if closed { name.to_owned() } else { format!("{name}}}") });
    }

    pub fn job_settings_ok(&mut self) {
        let form = panel(self);
        if form.kind == Kind::CopyFiles && form.source.text.is_empty() {
            form.error = Some("Source: The value must not be empty.".to_owned());
            return;
        }
        let index = form.index;
        let Some(entry) = self.manager.editor.as_mut().and_then(|editor| editor.jobset.jobs.get_mut(index)) else { return };
        let form = self.job_settings.as_ref().expect("open");
        match &mut entry.job {
            Job::SpecialCopyFiles(job) => {
                job.source = form.source.text.clone();
                job.dest = form.dest.text.clone();
                job.generate_error_on_no_copy = form.generate_error;
                job.overwrite_dest = form.overwrite;
            }
            Job::SpecialExecute(job) => {
                job.command = form.command.text.clone();
                job.ignore_exit_code = form.ignore_exit_code;
                job.record_output = form.record_output;
                job.base.set_configured_output_path(&form.output.text);
            }
            _ => return,
        }
        self.job_settings = None;
        crate::project_manager::jobset::refresh_options(self, index);
    }
}
