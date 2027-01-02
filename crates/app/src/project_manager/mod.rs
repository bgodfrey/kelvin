use crate::shell::feedback::Kind;
pub(crate) mod demo;
pub mod files;
#[cfg(test)]
mod control_tests;
mod jobs;
pub mod jobset;
mod jobset_options;
#[cfg(test)]
mod jobset_tests;
#[cfg(test)]
mod lock_tests;
mod new;
pub(crate) mod plate;
mod template_list;
pub(crate) mod repository;
pub mod tree_ops;
mod view;
pub mod welcome;
pub(crate) mod wordmark;

use std::path::{Path, PathBuf};
use std::sync::mpsc;

use kelvin_engine::core::project_op;
use kelvin_engine::project::backup::{self, AutoBackup, BackupOutcome};
use kelvin_engine::project::history::ManagerSettings;
use kelvin_engine::project::lockfile::{Lockfile, held_by_another_process_in, project_lock_files};
use kelvin_engine::project::platform::{LocalTime, default_user_projects_path};
use kelvin_engine::vcs::{HistoryConfig, LocalHistory};
use kelvin_engine::project::template::{ProjectTemplate, TemplateFolders};
use rune::{FileDialogOptions, TextEdit, Tx};
use serde_json::json;

use crate::shell::classified::classified;
use crate::shell::keymap::Action;
use crate::shell::palette::form_export;
use crate::shell::{State, View};

pub use files::Files;
pub use view::{prompt, tree, view};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    Welcome,
    New,
    Clone,
    Files,
    Jobset,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recent {
    pub file: PathBuf,
    pub name: String,
    pub folder: String,
    pub exists: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Prompt {
    Locked { file: PathBuf, user: String, host: String },
    Overwrite { project: PathBuf, files: Vec<PathBuf> },
    Missing { file: String },
    Failed { title: String, message: String },
    ChooseEditor { files: Vec<PathBuf> },
    UnsavedJobset { file: String, next: PathBuf, create: bool },
    Name { kind: NameKind, path: PathBuf },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameKind {
    NewDirectory,
    Rename,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    Convert,
    CheckOldFiles,
    OpenProject,
    NewAssembly,
    OpenDemo,
    Folder,
    TemplateFolder,
    Archive,
    Unarchive,
    Editor,
    NewJobset,
    OpenJobset,
    SharedFolder,
}

classified! {
pub struct Manager {
    Window pub shown: bool,
    Tab pub run_example_when_loaded: Option<PathBuf>,
    Window pub pane: Pane,
    Window pub recent: Vec<Recent>,
    Window pub templates: Vec<ProjectTemplate>,
    Window pub template: Option<usize>,
    Window pub template_folders: TemplateFolders,
    Window pub template_filter: template_list::Filter,
    Window pub template_search: TextEdit,
    Window pub template_browsed: Option<PathBuf>,
    Window pub template_recent: Vec<PathBuf>,
    Window pub fab_choice: usize,
    Window pub fab_menu_open: bool,
    Window pub copy_from: Option<usize>,
    Window pub copy_menu_open: bool,
    Window pub name: TextEdit,
    Window pub folder: TextEdit,
    Window suggested_folder: String,
    Window pub new_folder: bool,
    Window pub cloning: Box<repository::Form>,
    Window pub form_error: Option<String>,
    Window pub entry: TextEdit,
    Window pub entry_error: Option<String>,
    Window pub entry_extension_asked: bool,
    Tab pub files: Option<Files>,
    Window pub prompt: Option<Prompt>,
    Window jobs: Option<jobs::Run>,
    Tab pub(crate) old_files: Option<crate::shell::old_files::Running>,
    Window pub(crate) converted: Option<(std::path::PathBuf, crate::report_dialog::Report)>,
    Window pub run_logs: Vec<(PathBuf, kelvin_ax::cli::jobset_run::DestinationRunLog)>,
    Tab pub editor: Option<Box<jobset::Editor>>,
    Window pub scene_dir: Option<crate::shell::scene_dir::SceneDir>,
    Window pub welcome: welcome::Welcome,
    Window editing: Vec<PathBuf>,
    Window ask: Option<Ask>,
    Window pub(crate) shared_file: Option<PathBuf>,
    Tab pub(crate) locks: Vec<Lockfile>,
    Tab pub(crate) held_elsewhere: bool,
    Window backup_failures: (mpsc::Sender<String>, mpsc::Receiver<String>),
}
}

impl Default for Manager {
    fn default() -> Manager {
        Manager {
            shown: false,
            pane: Pane::New,
            run_example_when_loaded: None,
            recent: Vec::new(),
            templates: Vec::new(),
            template: None,
            template_folders: TemplateFolders::default(),
            template_filter: template_list::Filter::All,
            template_search: TextEdit::new(""),
            template_browsed: None,
            template_recent: Vec::new(),
            fab_choice: 1,
            fab_menu_open: false,
            copy_from: None,
            copy_menu_open: false,
            name: TextEdit::new(""),
            folder: TextEdit::new(""),
            suggested_folder: String::new(),
            new_folder: true,
            cloning: Box::default(),
            form_error: None,
            entry: TextEdit::new(""),
            entry_error: None,
            entry_extension_asked: false,
            files: None,
            prompt: None,
            jobs: None,
            old_files: None,
            converted: None,
            run_logs: Vec::new(),
            editor: None,
            scene_dir: None,
            welcome: welcome::Welcome::default(),
            editing: Vec::new(),
            ask: None,
            shared_file: None,
            locks: Vec::new(),
            held_elsewhere: false,
            backup_failures: mpsc::channel(),
        }
    }
}

fn session() -> bool {
    !rune::is_headless() && !cfg!(test)
}

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_LOCKING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn locking() -> bool {
    #[cfg(test)]
    if TEST_LOCKING.get() {
        return true;
    }
    session()
}

pub(crate) fn project_of(path: &Path) -> PathBuf {
    crate::shell::open::project_file(path).unwrap_or_else(|_| path.to_path_buf())
}

impl Manager {
    pub fn jobs_running(&self) -> bool {
        self.jobs.is_some()
    }

    pub(crate) fn edited_by_another_process(&self, directory: &Path) -> bool {
        held_by_another_process_in(directory) || self.locks.iter().any(Lockfile::shared_with_another_process)
    }

    pub fn load_recent(&mut self) {
        let settings = ManagerSettings::load();
        self.recent = settings
            .file_history()
            .iter()
            .map(|f| {
                let file = PathBuf::from(f);
                Recent {
                    name: file.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                    folder: file.parent().map(|p| p.display().to_string()).unwrap_or_default(),
                    exists: file.is_file(),
                    file,
                }
            })
            .collect();
    }

    pub fn project(&self) -> Option<&Path> {
        self.files.as_ref().map(|f| f.project.as_path())
    }
}

pub fn launch(s: &mut State) {
    welcome::open(s);
}

pub fn welcome_shown(s: &State) -> bool {
    s.manager.shown && s.manager.pane == Pane::Welcome && s.manager.files.is_none()
}

pub fn start(s: &mut State) {
    s.manager.load_recent();
    new::load_templates(s);
    s.manager.shown = true;
    s.manager.pane = Pane::New;
}

fn claim(s: &mut State, file: &Path, override_foreign: bool) -> Option<Vec<Lockfile>> {
    if !locking() {
        return Some(Vec::new());
    }
    let mut locks = Vec::new();
    let mut held_elsewhere = false;
    for (i, path) in project_lock_files(file).iter().enumerate() {
        let mut lock = Lockfile::new(path);
        if !lock.valid() {
            held_elsewhere |= lock.held_by_other_process();
            if override_foreign {
                lock.override_lock(true);
            } else if lock.is_locked_by_me() && !lock.held_by_other_process() {
                lock.reclaim(true);
            }
        }
        if !lock.valid() && i == 0 {
            s.manager.prompt = Some(Prompt::Locked { file: file.to_path_buf(), user: lock.username.clone(), host: lock.hostname.clone() });
            s.manager.shown = true;
            return None;
        }
        locks.push(lock);
    }
    s.manager.held_elsewhere = held_elsewhere;
    Some(locks)
}

pub fn claim_at_launch(s: &mut State, path: &Path) -> bool {
    let file = project_of(path);
    match claim(s, &file, false) {
        Some(locks) => {
            remember(&file);
            s.manager.locks = locks;
            s.manager.files = Some(Files::load(&file));
            s.manager.pane = Pane::Files;
            true
        }
        None => {
            s.manager.load_recent();
            new::load_templates(s);
            false
        }
    }
}

fn remember(file: &Path) {
    if session() && file.extension().is_some_and(|e| e == "kicad_pro") {
        let _ = project_op("project.remember", &json!({ "project": file }));
    }
}

pub(crate) fn close_current(s: &mut State) {
    s.autosave.stop_packing();
    if let Some(project) = s.manager.project().map(Path::to_path_buf)
        && session()
        && project.extension().is_some_and(|e| e == "kicad_pro")
    {
        back_up(&project, &AutoBackup::load(), &s.manager.backup_failures.0);
        report_backup_failures(s);
        if let Some(directory) = project.parent().filter(|_| !s.autosave.unanswered())
            && !s.manager.edited_by_another_process(directory)
        {
            LocalHistory::with_config(directory, HistoryConfig::load()).close_project(AutoBackup::load().limit_total_size);
        }
    }
    s.manager.locks.clear();
    s.manager.held_elsewhere = false;
    s.manager.files = None;
}

pub fn open(s: &mut State, path: &Path, override_foreign: bool) {
    if s.tour_closed() {
        return;
    }
    if kelvin_engine::flatpak::shared_alone(path) {
        let name = name_of(path);
        s.manager.shared_file = Some(path.to_path_buf());
        s.manager.ask = Some(Ask::SharedFolder);
        s.say(Kind::Info, "Choose the project folder", format!("Flatpak shared only {name}. Kelvin needs its folder to open and save the whole project."));
        return;
    }
    if kelvin_engine::flatpak::running() && !path.exists() {
        s.say(Kind::Refusal { near: None }, format!("Kelvin cannot reach {}", name_of(path)), "Flatpak shares only the files and folders you choose. Use Open Project to choose this one.");
        return;
    }
    if crate::shell::assembly::matches(path) { return crate::shell::assembly::open(s, path.to_owned()); }
    if crate::shell::os_open::is_altium(path) {
        return crate::shell::old_files::offer_altium(s, path);
    }
    demo::prepare(s, path.to_owned(), move |s, file| open_prepared(s, file, override_foreign));
}

pub(crate) fn open_prepared(s: &mut State, file: PathBuf, override_foreign: bool) {
    if s.tour_closed() {
        return;
    }
    if s.manager.project() == Some(file.as_path()) {
        s.manager.shown = false;
        return;
    }
    if crate::shell::workspace::open_project(s, file.clone(), override_foreign) {
        return;
    }
    s.before_leaving_the_project(move |s| open_in_place(s, file, override_foreign));
}

pub(crate) fn open_in_place(s: &mut State, file: PathBuf, override_foreign: bool) {
    if s.tour_closed() {
        return;
    }
    close_current(s);
    let Some(locks) = claim(s, &file, override_foreign) else { return };
    remember(&file);
    s.manager.locks = locks;
    s.manager.files = Some(Files::load(&file));
    s.manager.pane = Pane::Files;
    s.manager.shown = false;
    s.manager.prompt = None;
    s.switch_project(Some(file));
    s.manager.load_recent();
}


pub fn release(s: &mut State, keep_history_open: bool) {
    if keep_history_open {
        s.manager.locks.clear();
    } else {
        close_current(s);
    }
}

pub fn saved(s: &State) {
    let Some(project) = s.manager.project().map(Path::to_path_buf) else { return };
    if !session() || project.extension().is_none_or(|e| e != "kicad_pro") {
        return;
    }
    let (failures, waker) = (s.manager.backup_failures.0.clone(), s.waker.clone());
    std::thread::spawn(move || {
        back_up(&project, &AutoBackup::load(), &failures);
        if let Some(waker) = waker {
            waker();
        }
    });
}

fn back_up(project: &Path, settings: &AutoBackup, failures: &mpsc::Sender<String>) {
    let failure = match backup::trigger_backup_if_needed(project, settings, LocalTime::now()) {
        Err(error) => error.to_string(),
        Ok(BackupOutcome::Written { unread, .. }) if !unread.is_empty() => unread.join("\n"),
        Ok(_) => return,
    };
    eprintln!("kelvin: backup of {}: {failure}", project.display());
    let _ = failures.send(failure);
}

fn report_backup_failures(s: &mut State) -> bool {
    let Some(latest) = s.manager.backup_failures.1.try_iter().last() else { return false };
    s.say(Kind::Info, "Project backup failed", latest);
    true
}

fn browse_directory(project: Option<&Path>) -> Option<PathBuf> {
    project.and_then(Path::parent).map(Path::to_path_buf).or_else(default_user_projects_path)
}

fn last_project() -> Option<PathBuf> {
    ManagerSettings::load().file_history().iter().map(PathBuf::from).find(|file| file.parent().is_some_and(Path::is_dir))
}

fn open_directory(ask: Ask, project: Option<&Path>, stock: Option<PathBuf>) -> Option<PathBuf> {
    let browsed = || browse_directory(project.map(Path::to_path_buf).or_else(last_project).as_deref());
    match ask {
        Ask::OpenDemo => welcome::demo_folder_in(stock).or_else(browsed),
        _ => browsed(),
    }
}

fn suggest_folder(s: &mut State) {
    if !s.manager.folder.text.is_empty() && s.manager.folder.text != s.manager.suggested_folder {
        return;
    }
    let open = s.manager.project().and_then(Path::parent).map(Path::to_path_buf);
    let recent = || last_project().and_then(|file| file.parent().map(Path::to_path_buf)).or_else(default_user_projects_path);
    let folder = open.or_else(|| recent().filter(|_| !kelvin_engine::flatpak::running())).unwrap_or_default();
    s.manager.suggested_folder = folder.display().to_string();
    s.manager.folder = TextEdit::new(s.manager.suggested_folder.clone());
}

pub fn run(s: &mut State, action: Action) {
    match action {
        Action::ProjectManager => {
            s.manager.shown = !s.manager.shown || s.engine.is_none();
            if s.manager.shown {
                s.manager.load_recent();
                if let Some(files) = s.manager.files.as_mut() {
                    files.refresh();
                    s.manager.pane = Pane::Files;
                } else {
                    new::load_templates(s);
                    s.manager.pane = Pane::New;
                }
            }
        }
        Action::NewProject => start(s),
        Action::CloneProject => repository::show(s),
        Action::OpenProject => s.manager.ask = Some(Ask::OpenProject),
        Action::NewAssembly => s.manager.ask = Some(Ask::NewAssembly),
        Action::OpenDemoProject => s.manager.ask = Some(Ask::OpenDemo),
        Action::CloseProject => {
            if crate::shell::workspace::nothing_to_close(s) {
                crate::shell::leaving::asked(s, &mut rune::Tx::default());
            } else {
                crate::shell::workspace::close_active(s);
            }
        }
        Action::ConvertOldProjects => s.manager.ask = Some(Ask::Convert),
        Action::CheckOldFactoryFiles => s.manager.ask = Some(Ask::CheckOldFiles),
        Action::ArchiveProject if s.manager.project().is_some() => s.manager.ask = Some(Ask::Archive),
        Action::UnarchiveProject => s.manager.ask = Some(Ask::Unarchive),
        Action::BrowseProject => {
            let assembly = s.product.as_ref().and_then(|product| product.path.parent()).map(std::path::Path::to_path_buf);
            if let Some(dir) = assembly.or_else(|| browse_directory(s.manager.project())) {
                files::launch(&dir);
            }
        }
        Action::NewJobset => s.manager.ask = Some(Ask::NewJobset),
        Action::OpenJobset => s.manager.ask = Some(Ask::OpenJobset),
        Action::ManagerSymbolEditor if s.ui.view == View::Symbol && s.manager.project().is_some() => s.manager.shown = false,
        Action::ManagerSymbolEditor => show_editor(s, action, Action::SymbolEditor, "Create (or open) a project to edit a symbol."),
        Action::ManagerFootprintEditor if s.ui.view == View::Footprint && s.manager.project().is_some() => s.manager.shown = false,
        Action::ManagerFootprintEditor => show_editor(s, action, Action::FootprintEditor, "Create (or open) a project to edit a footprint."),
        Action::OpenTextEditor => tree_ops::edit_in_text_editor(s, &[]),
        Action::EditDrawingSheet => files::edit_drawing_sheet(s),
        Action::EditSchematic => show_editor(s, action, Action::ViewSchematic, "Create (or open) a project to edit a schematic."),
        Action::EditPcb => show_editor(s, action, Action::ViewBoard, "Create (or open) a project to edit a pcb."),
        Action::ManagerCalculator => {
            if s.calculator.is_none() {
                s.calculator = Some(Box::new(crate::calculator::Calculator::new(None, false)));
            }
        }
        _ => {}
    }
}

fn show_editor(s: &mut State, action: Action, view: Action, inactive: &str) {
    if s.manager.project().is_none() {
        let title = s.action_name(action);
        s.say(Kind::Info, title, inactive);
        return;
    }
    s.manager.shown = false;
    s.run(view);
}

pub fn ask_folder(s: &mut State) {
    s.manager.ask = Some(Ask::Folder);
}

pub fn ask_template_folder(s: &mut State) {
    s.manager.ask = Some(Ask::TemplateFolder);
}

fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned())
}

pub(crate) fn shared_folder(tx: &mut Tx, path: &Path, then: impl FnOnce(&mut State, PathBuf) + 'static) {
    let name = name_of(path);
    let options = FileDialogOptions { title: format!("Choose the folder that holds {name}"), directory: path.parent().map(Path::to_path_buf), ..Default::default() };
    tx.open_folder(options, move |s: &mut State, result, _| match result {
        Ok(Some(folder)) => then(s, folder.join(&name)),
        Ok(None) => {}
        Err(error) => {
            eprintln!("kelvin: {error}");
            s.say(Kind::Refusal { near: None }, "Could not open the folder picker", format!("Try choosing the folder containing {name} again."));
        }
    });
}

fn report(s: &mut State, title: &str, result: Result<serde_json::Value, kelvin_engine::core::CommandError>, done: impl FnOnce(&serde_json::Value) -> String) {
    match result {
        Ok(value) => {
            let errors: Vec<String> = value["report"].as_array().into_iter().flatten().filter(|r| r["severity"] == "error").filter_map(|r| r["message"].as_str().map(str::to_owned)).collect();
            if errors.is_empty() {
                s.say(Kind::Info, title, done(&value));
            } else {
                s.manager.prompt = Some(Prompt::Failed { title: title.to_string(), message: errors.join("\n") });
            }
        }
        Err(error) => s.manager.prompt = Some(Prompt::Failed { title: title.to_string(), message: error.to_string() }),
    }
}

pub(crate) fn archive(s: &mut State, project: &Path, zip: PathBuf) {
    let args = json!({ "project": project, "output": zip });
    let refused = form_export::off_the_frame(s, "Archive Project", zip, move || project_op("project.archive", &args), |s, result| {
        report(s, "Project archived", result, |v| v["archive"].as_str().unwrap_or_default().to_string());
        if let Some(files) = s.manager.files.as_mut() {
            files.refresh();
        }
    });
    if let Err(refusal) = refused {
        s.say(Kind::Info, "Archive Project", refusal);
    }
}

pub fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    let visible = s.manager.shown || crate::shell::dock::files::shown(s);
    let watched = visible && !s.vcs_reading() && s.manager.files.as_mut().is_some_and(|files| files.changed(now));
    if watched {
        s.vcs_refresh();
    }
    let finished = jobs::take(s) | crate::shell::old_files::take(s) | repository::take(s) | welcome::poll(s) | report_backup_failures(s) | watched;
    let Some(ask) = s.manager.ask.take() else { return finished };
    let project = s.manager.project().map(Path::to_path_buf);
    match ask {
        Ask::Editor => {
            let mask = if cfg!(target_os = "windows") { "exe" } else { "*" };
            let options = FileDialogOptions { title: "Select Preferred Editor".into(), ..Default::default() }.filter("Executable file", &[mask]);
            tx.open_file(options, |s: &mut State, result, _| {
                let files = std::mem::take(&mut s.manager.editing);
                match result {
                    Ok(Some(editor)) => {
                        let editor = editor.to_string_lossy().into_owned();
                        tree_ops::set_text_editor(&editor);
                        if !files.is_empty() && s.refused_view_only("Text editor not opened") {
                            return;
                        }
                        if let Err(error) = tree_ops::open_with(&editor, &files) {
                            s.say(Kind::Info, "Text editor", format!("Could not start the text editor: {error}"));
                        }
                    }
                    _ => s.manager.prompt = Some(Prompt::Failed { title: "No text editor selected".to_owned(), message: "No text editor is selected. Choose one in Preferences.".to_owned() }),
                }
            });
        }
        Ask::OpenProject | Ask::OpenDemo => {
            let directory = open_directory(ask, project.as_deref(), kelvin_engine::project::env_vars::stock_data_dir());
            let title = if ask == Ask::OpenDemo { "Open Demo Project" } else { "Open Existing Project" };
            let options = FileDialogOptions { title: title.into(), directory, ..Default::default() }.filter("Projects and assemblies", &["kicad_pro", "pro", "kelvin-assembly"]).filter("Altium Files", &["PrjPcb", "PcbDoc", "SchDoc", "prjpcb", "pcbdoc", "schdoc"]);
            tx.open_file(options, |s: &mut State, result, _| {
                if let Ok(Some(path)) = result {
                    open(s, &path, false);
                }
            });
        }
        Ask::NewAssembly => {
            let board = s.board().is_some().then(|| crate::shell::workspace::opened_file(s)).flatten().map(|file| file.with_extension("kicad_pro"));
            crate::shell::assembly::new(s, tx, board.into_iter().collect());
        }
        Ask::NewJobset => {
            let options = FileDialogOptions { title: "Create New Jobset".into(), directory: project.as_deref().and_then(Path::parent).map(Path::to_path_buf), ..Default::default() }.filter("Jobset file", &["kicad_jobset"]);
            tx.save_file(options, |s: &mut State, result, _| {
                if let Ok(Some(path)) = result {
                    jobset::create(s, &path);
                }
            });
        }
        Ask::OpenJobset => {
            let options = FileDialogOptions { title: "Open Jobset".into(), directory: project.as_deref().and_then(Path::parent).map(Path::to_path_buf), ..Default::default() }.filter("Jobset file", &["kicad_jobset"]);
            tx.open_file(options, |s: &mut State, result, _| {
                if let Ok(Some(path)) = result {
                    jobset::open(s, &path);
                }
            });
        }
        Ask::SharedFolder => {
            let Some(path) = s.manager.shared_file.take() else { return true };
            shared_folder(tx, &path, move |s, target| {
                if target.is_file() {
                    open(s, &target, false);
                    return;
                }
                let folder = target.parent().map(name_of).unwrap_or_default();
                s.say(Kind::Refusal { near: None }, format!("{} is not in {folder}", name_of(&target)), "Choose the folder that holds it.");
            });
        }
        Ask::Folder => {
            let options = FileDialogOptions { title: "New Project Folder".into(), directory: Some(PathBuf::from(&s.manager.folder.text)), ..Default::default() };
            tx.open_folder(options, |s: &mut State, result, _| {
                if let Ok(Some(path)) = result {
                    s.manager.folder = TextEdit::new(path.display().to_string());
                }
            });
        }
        Ask::TemplateFolder => {
            let directory = s.manager.template_browsed.clone().or_else(|| s.manager.template_folders.user.clone());
            let options = FileDialogOptions { title: "Select Templates Directory".into(), directory, ..Default::default() };
            tx.open_folder(options, |s: &mut State, result, _| {
                if let Ok(Some(path)) = result {
                    template_list::browse_to(s, &path);
                }
            });
        }
        Ask::Convert => s.convert_old_projects(tx),
        Ask::CheckOldFiles => s.check_old_factory_files(tx),
        Ask::Archive => {
            let Some(project) = project else { return true };
            let options = FileDialogOptions {
                title: "Archive Project Files".into(),
                directory: project.parent().map(Path::to_path_buf),
                file_name: Some(format!("{}.zip", project.file_stem().unwrap_or_default().to_string_lossy())),
                ..Default::default()
            }
            .filter("Zip file", &["zip"]);
            tx.save_file(options, move |s: &mut State, result, _| {
                if let Ok(Some(zip)) = result {
                    archive(s, &project, zip);
                }
            });
        }
        Ask::Unarchive => {
            if s.refused_view_only("Project not unarchived") {
                return true;
            }
            let options = FileDialogOptions { title: "Unarchive Project".into(), directory: project.as_deref().and_then(Path::parent).map(Path::to_path_buf), ..Default::default() }.filter("Zip file", &["zip"]);
            tx.open_file(options, |s: &mut State, result, tx| {
                let Ok(Some(zip)) = result else { return };
                let directory = s.manager.project().and_then(Path::parent).map(Path::to_path_buf).or_else(|| zip.parent().map(Path::to_path_buf));
                let options = FileDialogOptions { title: "Target Directory".into(), directory, ..Default::default() };
                tx.open_folder(options, move |s: &mut State, result, _| {
                    let Ok(Some(dest)) = result else { return };
                    if s.refused_view_only("Project not unarchived") {
                        return;
                    }
                    let result = project_op("project.unarchive", &json!({ "archive": zip, "dest": dest }));
                    report(s, "Project unarchived", result, |_| dest.display().to_string());
                    if let Some(files) = s.manager.files.as_mut() {
                        files.refresh();
                    }
                });
            });
        }
    }
    true
}

const SCENE_FILES: [&str; 4] = ["notes.txt", "todo.txt", "plot.gbr", "run.kicad_jobset"];

fn scene_files(s: &mut State) {
    let Some(directory) = s.manager.files.as_ref().and_then(|files| files.project.parent().map(Path::to_path_buf)) else { return };
    let _ = std::fs::create_dir_all(directory.join("out"));
    for name in SCENE_FILES {
        let file = directory.join(name);
        if !file.exists() {
            let _ = std::fs::write(&file, if name.ends_with("jobset") { "{}" } else { "scene\n" });
        }
    }
    if let Some(files) = s.manager.files.as_mut() {
        files.refresh();
    }
}

pub fn scene(s: &mut State, name: &str) {
    start(s);
    let tree = name.starts_with("tree-") || name == "vcs-menu";
    if tree {
        s.manager.pane = if s.manager.files.is_some() { Pane::Files } else { Pane::New };
        scene_files(s);
    }
    let find = |s: &State, name: &str| s.manager.files.as_ref().and_then(|f| f.rows.iter().find(|r| r.item.path.file_name().is_some_and(|n| n == name)).map(|r| r.item.path.clone()));
    match name {
        "jobset" => jobset::scene(s),
        "jobset-plot" => {
            jobset::scene(s);
            for layer in ["F.Cu", "B.Cu", "F.SilkS", "Edge.Cuts"] {
                jobset::toggle_option_layer(s, "layers", layer);
            }
        }
        "jobset-drill" => jobset::scene_job(s, 2),
        "jobset-pos" => jobset::scene_job(s, 3),
        "jobset-log" => jobset::scene_log(s),
        "clone" | "clone-ssh" | "clone-local" | "clone-error" => repository::scene(s, name),
        "jobset-unsaved" => jobset::scene_unsaved(s),
        "files" => {
            s.manager.pane = if s.manager.files.is_some() { Pane::Files } else { Pane::New };
        }
        "locked" => {
            let file = s.manager.files.as_ref().map_or_else(|| PathBuf::from("pic_programmer.kicad_pro"), |f| f.project.clone());
            s.manager.prompt = Some(Prompt::Locked { file, user: "jlee".into(), host: "BENCH-04".into() });
            s.manager.pane = if s.manager.files.is_some() { Pane::Files } else { Pane::New };
        }
        "overwrite" => {
            let project = PathBuf::from("my-board.kicad_pro");
            s.manager.prompt = Some(Prompt::Overwrite { project, files: vec!["my-board.kicad_pro".into(), "my-board.kicad_sch".into(), "my-board.kicad_pcb".into()] });
        }
        "error" => {
            s.manager.name = TextEdit::new("");
            new::create(s, false);
            let missing = s.manager.recent.iter().find(|r| !r.exists).map(|r| r.file.display().to_string());
            if let Some(file) = missing {
                s.manager.prompt = Some(Prompt::Missing { file });
            }
        }
        "template" => {
            new::select_template(s, "Arduino_Uno");
            s.manager.name = TextEdit::new("shield-rev-b");
        }
        "template-recent" => {
            new::select_template(s, "Arduino_Uno");
            s.manager.name = TextEdit::new("shield-rev-b");
            let named = |name: &str| s.manager.templates.iter().find(|t| t.title == name).map(|t| t.base_path.clone());
            s.manager.template_recent = ["Arduino_Uno", "RaspberryPi-HAT", "default"].iter().filter_map(|name| named(name)).collect();
            s.manager.template_browsed = Some(std::env::temp_dir().join("my-templates"));
            s.manager.template_search = TextEdit::new("");
        }
        "template-search" => {
            new::select_template(s, "Arduino_Uno");
            s.manager.name = TextEdit::new("shield-rev-b");
            s.manager.template_search = TextEdit::new("arduino");
            template_list::refilter(s);
        }
        "new-fab" => {
            s.manager.name = TextEdit::new("my-board");
        }
        "new-fab-user" => {
            if let Some(at) = s.manager.templates.iter().position(|t| t.title != "default") {
                s.manager.template = Some(at);
            }
            s.manager.name = TextEdit::new("my-board");
        }
        "calculator" => s.run(Action::ManagerCalculator),
        "vcs-menu" => {
            s.vcs.info = Some(crate::vcs::Info {
                repository: true,
                prefix: "boards/pic/".into(),
                branch: "main".into(),
                has_head: true,
                changes: vec![crate::vcs::Change { path: "boards/pic/notes.txt".into(), status: "Modified", staged: false }],
                branches: vec!["main".into(), "rev-b".into()],
                marks: std::collections::BTreeMap::from([("boards/pic/notes.txt".to_owned(), crate::vcs::Mark::Modified)]),
                ..crate::vcs::Info::default()
            });
            if let Some(path) = find(s, "notes.txt") {
                files::context_menu(s, &path, [820.0, 300.0]);
            }
            if let Some(menu) = s.palette.menu.as_mut() {
                menu.open = menu.rows.iter().position(|r| matches!(r, crate::shell::palette::menu::Row::Submenu { .. }));
                menu.open_sub = menu.open.and_then(|i| match &menu.rows[i] {
                    crate::shell::palette::menu::Row::Submenu { rows, .. } => rows.iter().position(|r| matches!(r, crate::shell::palette::menu::Row::Submenu { .. })),
                    _ => None,
                });
            }
        }
        "tree-select" => {
            let ctrl = rune::Mods { cmd: true, ctrl: true, ..Default::default() };
            for (file, mods) in [("notes.txt", rune::Mods::default()), ("todo.txt", ctrl)] {
                if let Some(path) = find(s, file) {
                    files::press(s, &path, mods);
                }
            }
            if let Some(path) = find(s, "todo.txt") {
                files::context_menu(s, &path, [820.0, 300.0]);
            }
        }
        "tree-jobs" => {
            if let Some(path) = find(s, "run.kicad_jobset") {
                files::press(s, &path, rune::Mods::default());
                files::context_menu(s, &path, [820.0, 300.0]);
            }
        }
        "tree-editor" => s.manager.prompt = find(s, "notes.txt").map(|file| Prompt::ChooseEditor { files: vec![file] }),
        "tree-menu" => {
            if let Some(path) = find(s, "notes.txt") {
                files::context_menu(s, &path, [820.0, 300.0]);
            }
        }
        "tree-rename" => {
            if let Some(path) = find(s, "notes.txt") {
                tree_ops::ask_rename(s, &path);
            }
        }
        "tree-folder" => {
            if let Some(path) = find(s, "out") {
                tree_ops::ask_new_directory(s, &path);
                s.manager.entry = TextEdit::new("svg");
            }
        }
        _ => {}
    }
}
