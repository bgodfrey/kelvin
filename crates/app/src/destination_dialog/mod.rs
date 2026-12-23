// Port of KiCad 10.0.8 kicad/dialogs/dialog_destination.cpp (TransferDataToWindow, TransferDataFromWindow, onOutputPathBrowseClicked) and the destination part of kicad/dialogs/panel_jobset.cpp (OnAddDestinationClick, RemoveDestination).

use crate::shell::feedback::Kind;

mod view;

pub mod scenes;

use std::path::{Path, PathBuf};

use kelvin_engine::jobs::jobset::{DestinationType, JobsetDestination};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::project::env_paths::{make_relative_path, normalize_path_for_project};
use rune::{FileDialogOptions, TextEdit, Tx};
use rune_kit::Kit;

use crate::project_manager::jobset;
use crate::shell::State;
use crate::theme::kit;

pub use view::view;

pub struct DestinationDialog {
    pub index: Option<usize>,
    pub destination: JobsetDestination,
    pub description: TextEdit,
    pub path: TextEdit,
    pub jobs: Vec<(String, String, bool)>,
    pub relative: Option<String>,
    pub error: Option<String>,
    pub kit: Kit,
}

pub fn default_description(kind: DestinationType) -> &'static str {
    match kind {
        DestinationType::Folder => "Folder",
        DestinationType::Archive => "Archive",
    }
}

fn panel(s: &mut State) -> &mut DestinationDialog {
    s.destination_dialog.as_mut().expect("the destination dialog is open")
}

impl DestinationDialog {
    pub fn title(&self) -> String {
        format!("{} Destination", default_description(self.destination.destination_type))
    }
}

impl State {
    pub(crate) fn destination_project_dir(&self) -> Option<PathBuf> {
        let from_files = self.manager.files.as_ref().and_then(|files| files.project.parent());
        from_files.or_else(|| self.manager.editor.as_ref().and_then(|editor| editor.path.parent())).map(Path::to_path_buf)
    }

    pub fn destination_new(&mut self, kind: DestinationType) {
        let destination = JobsetDestination { id: Kiid::random().to_string(), destination_type: kind, description: String::new(), only: Vec::new(), output_path: String::new() };
        self.destination_open(None, destination);
    }

    pub fn destination_edit(&mut self, index: usize) {
        let Some(destination) = self.manager.editor.as_ref().and_then(|editor| editor.jobset.destinations.get(index)).cloned() else { return };
        self.destination_open(Some(index), destination);
    }

    fn destination_open(&mut self, index: Option<usize>, destination: JobsetDestination) {
        let Some(editor) = self.manager.editor.as_ref() else { return };
        let everyone = destination.only.is_empty();
        let jobs = editor
            .jobset
            .jobs
            .iter()
            .enumerate()
            .map(|(at, entry)| {
                let description = if entry.description.is_empty() { entry.job.default_description() } else { entry.description.clone() };
                (entry.id.clone(), format!("{}.  {description}", at + 1), everyone || destination.only.contains(&entry.id))
            })
            .collect();
        let description = if destination.description.is_empty() { default_description(destination.destination_type).to_owned() } else { destination.description.clone() };
        let form = DestinationDialog { index, description: TextEdit::new(&description), path: TextEdit::new(&destination.output_path), jobs, relative: None, destination, error: None, kit: kit(&self.theme.c) };
        self.destination_dialog = Some(Box::new(form));
        self.ui.palette_open = false;
    }

    pub fn destination_close(&mut self) {
        self.destination_dialog = None;
    }

    pub fn destination_set(&mut self, change: impl FnOnce(&mut DestinationDialog)) {
        let form = panel(self);
        form.error = None;
        change(form);
    }

    pub fn destination_browse(&mut self, tx: &mut Tx) {
        let project = self.destination_project_dir();
        let form = panel(self);
        let folder = form.destination.destination_type == DestinationType::Folder;
        let id = form.destination.id.clone();
        let typed = form.path.text.replace("${KIPRJMOD}", &project.as_ref().map(|dir| dir.to_string_lossy().into_owned()).unwrap_or_default());
        let current = PathBuf::from(typed);
        let absolute = if current.is_absolute() { current } else { project.clone().unwrap_or_default().join(current) };
        let answer = move |s: &mut State, result: Result<Option<PathBuf>, String>| match result {
            _ if s.destination_dialog.as_ref().is_none_or(|form| form.destination.id != id) => {}
            Ok(Some(path)) => s.destination_choose_path(&path),
            Ok(None) => {}
            Err(error) => s.say(Kind::Refusal { near: None }, "No file dialog", error),
        };
        if folder {
            let options = FileDialogOptions { title: "Select output directory".into(), directory: Some(absolute).filter(|path| path.is_dir()).or(project), ..FileDialogOptions::default() };
            tx.open_folder(options, move |s: &mut State, result, _| answer(s, result.map_err(|error| error.to_string())));
        } else {
            let options = FileDialogOptions { title: "Select output path".into(), directory: absolute.parent().map(Path::to_path_buf), file_name: absolute.file_name().map(|name| name.to_string_lossy().into_owned()), ..FileDialogOptions::default() }.filter("Zip files", &["zip"]);
            tx.save_file(options, move |s: &mut State, result, _| answer(s, result.map_err(|error| error.to_string())));
        }
    }

    pub fn destination_choose_path(&mut self, path: &Path) {
        let project = self.destination_project_dir().map(|dir| dir.to_string_lossy().into_owned()).unwrap_or_default();
        let environment = crate::library_tables::environment(self);
        let form = panel(self);
        let mut path = path.to_path_buf();
        let folder = form.destination.destination_type == DestinationType::Folder;
        if !folder && path.extension().is_none() {
            path.set_extension("zip");
        }
        let mut full = path.to_string_lossy().into_owned();
        if folder && !full.ends_with(['/', '\\']) {
            full.push(std::path::MAIN_SEPARATOR);
        }
        let short = normalize_path_for_project(&full, &environment, &project, false);
        let parent = make_relative_path(&full, &project);
        form.error = None;
        form.relative = (!project.is_empty() && short == full && parent != full).then_some(parent);
        form.path.replace_text(&short);
    }

    pub fn destination_use_relative(&mut self, yes: bool) {
        let form = panel(self);
        if let Some(relative) = form.relative.take().filter(|_| yes) {
            form.path.replace_text(&relative);
        }
    }

    pub fn destination_ok(&mut self) {
        let form = panel(self);
        let output_path = form.path.text.trim().to_owned();
        if output_path.is_empty() {
            form.error = Some("Enter a destination path.".to_owned());
            return;
        }
        let mut destination = form.destination.clone();
        let checked: Vec<String> = form.jobs.iter().filter(|(_, _, on)| *on).map(|(id, ..)| id.clone()).collect();
        if checked.is_empty() && !form.jobs.is_empty() {
            form.error = Some("Include at least one job.".to_owned());
            return;
        }
        destination.only = if checked.len() < form.jobs.len() { checked } else { Vec::new() };
        destination.output_path = output_path;
        let description = form.description.text.clone();
        destination.description = if description == default_description(destination.destination_type) { String::new() } else { description };
        let index = form.index;
        self.destination_dialog = None;
        jobset::store_destination(self, index, destination);
    }
}
