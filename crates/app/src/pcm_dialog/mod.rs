// Port of KiCad 10.0.8 kicad/pcm/dialogs/dialog_pcm.cpp (the repository choice, the package lists, the pending actions, Apply and Discard, Install from File), kicad/pcm/dialogs/panel_packages_view.cpp (the details, the versions, the action of a version, Update All, Download), kicad/pcm/dialogs/dialog_manage_repositories.cpp and kicad/pcm/pcm_task_manager.cpp (RunQueue): Tools > Plugin and Content Manager.


mod manage;
pub mod scenes;
#[cfg(test)]
mod tests;
mod view;
mod work;

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::mpsc::Receiver;

use kelvin_engine::project::archiver::Report;
use kelvin_engine::project::pcm::{PackageState, search_rank};
use kelvin_engine::project::pcm_data::{Package, PackageType, PluginCategory};
use kelvin_engine::bitmap2component::image::SourceImage;
use rune::{FileDialogOptions, Pixels, TextEdit, Tx};
use rune_kit::Kit;

pub use view::view;
pub use work::{Setup, poll};

use crate::shell::State;
use crate::theme::kit;

pub const TITLE: &str = "Plugin and Content Manager";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Plugins,
    Fab,
    Libraries,
    DataSources,
    ColorThemes,
    Installed,
    Pending,
}

impl Category {
    pub const ALL: [Category; 7] = [Category::Plugins, Category::Fab, Category::Libraries, Category::DataSources, Category::ColorThemes, Category::Installed, Category::Pending];

    pub fn label(self) -> &'static str {
        match self {
            Category::Plugins => "Plugins",
            Category::Fab => "Fabrication plugins",
            Category::Libraries => "Libraries",
            Category::DataSources => "Data sources",
            Category::ColorThemes => "Color themes",
            Category::Installed => "Installed",
            Category::Pending => "Pending",
        }
    }
}

pub fn installed_data_source_labels(setup: &Setup) -> Vec<String> {
    let mut labels: Vec<String> = work::installed_rows(setup)
        .into_iter()
        .filter(|row| category_of(&row.package) == Category::DataSources)
        .map(|row| {
            let mut label = row.package.name;
            if !row.current.is_empty() {
                label.push_str(&format!(" ({})", row.current));
            }
            if !row.repository_name.is_empty() {
                label.push_str(&format!(" \u{2014} {}", row.repository_name));
            }
            label
        })
        .collect();
    labels.sort_by_key(|label| label.to_lowercase());
    labels
}

pub fn category_of(package: &Package) -> Category {
    if package.category == Some(PluginCategory::Fab) {
        return Category::Fab;
    }
    match package.kind {
        PackageType::Fab => Category::Fab,
        PackageType::Library => Category::Libraries,
        PackageType::Datasource => Category::DataSources,
        PackageType::Colortheme => Category::ColorThemes,
        _ => Category::Plugins,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Install,
    Update,
    Uninstall,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Install => "Install",
            Kind::Update => "Update",
            Kind::Uninstall => "Uninstall",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Row {
    pub package: Package,
    pub state: PackageState,
    pub current: String,
    pub update: Option<String>,
    pub pinned: bool,
    pub repository_id: String,
    pub repository_name: String,
}

#[derive(Clone, Debug)]
pub struct Pending {
    pub kind: Kind,
    pub repository_id: String,
    pub repository_name: String,
    pub package: Package,
    pub version: String,
    pub from: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Waiting,
    Running,
    Done,
    Failed,
    Cancelled,
}

pub struct Progress {
    pub steps: Vec<(String, Step)>,
    pub reports: Vec<Report>,
    pub finished: bool,
    pub downloaded: u64,
    pub download_total: u64,
}

pub struct Pcm {
    pub setup: Setup,
    pub repositories: Vec<(String, String, String)>,
    pub selected_repository: usize,
    pub repository_rows: Vec<Row>,
    pub installed_rows: Vec<Row>,
    pub repository_icons: HashMap<String, Pixels>,
    pub installed_icons: HashMap<String, Pixels>,
    pub category: Category,
    pub filter: TextEdit,
    pub selected: Option<String>,
    pub version: Option<String>,
    pub version_confirm: Option<String>,
    pub show_all_versions: bool,
    pub pending: Vec<Pending>,
    pub status: Option<(String, bool)>,
    pub repository_menu: bool,
    pub loading: bool,
    pub progress: Option<Progress>,
    pub cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub confirm_close: bool,
    pub manage: Option<manage::Manage>,
    pub inbox: Option<Receiver<work::Message>>,
    pub kit: Kit,
}

fn panel(s: &mut State) -> &mut Pcm {
    s.pcm.as_mut().expect("the package manager is open")
}

pub fn decode_icons(png: &BTreeMap<String, Vec<u8>>) -> HashMap<String, Pixels> {
    png.iter()
        .filter_map(|(package, bytes)| {
            let image = SourceImage::from_png(bytes).ok()?;
            let mut rgba = Vec::with_capacity((image.width * image.height * 4) as usize);
            for y in 0..image.height {
                for x in 0..image.width {
                    rgba.extend_from_slice(&image.pixel_rgba(x, y));
                }
            }
            let pixels = Pixels::new();
            pixels.set(image.width as u32, image.height as u32, rgba);
            Some((package.clone(), pixels))
        })
        .collect()
}

impl Pcm {
    pub fn icon(&self, package: &str) -> Option<&Pixels> {
        if self.category == Category::Installed {
            self.installed_icons.get(package)
        } else {
            self.repository_icons.get(package).or_else(|| self.installed_icons.get(package))
        }
    }

    pub fn rows(&self) -> Vec<&Row> {
        let wanted: Option<Category> = match self.category {
            Category::Installed | Category::Pending => None,
            other => Some(other),
        };
        let mut rows: Vec<&Row> = match self.category {
            Category::Installed => self.installed_rows.iter().collect(),
            Category::Pending => self.repository_rows.iter().chain(self.installed_rows.iter()).filter(|row| self.pending.iter().any(|p| p.package.identifier == row.package.identifier)).collect(),
            _ => self.repository_rows.iter().filter(|row| Some(category_of(&row.package)) == wanted).collect(),
        };
        let search = self.filter.text.trim();
        if search.chars().count() > 2 {
            let mut ranked: Vec<(i32, usize, &Row)> = rows.iter().enumerate().map(|(index, row)| (search_rank(&row.package, search), index, *row)).filter(|(rank, ..)| *rank > 0).collect();
            ranked.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
            rows = ranked.into_iter().map(|(.., row)| row).collect();
        }
        rows.retain(|row| !row.package.versions.is_empty());
        let mut seen = std::collections::HashSet::new();
        rows.retain(|row| seen.insert(row.package.identifier.as_str()));
        rows
    }

    pub fn count(&self, category: Category) -> usize {
        match category {
            Category::Installed => self.installed_rows.len(),
            Category::Pending => self.pending.len(),
            other => self.repository_rows.iter().filter(|row| category_of(&row.package) == other).count(),
        }
    }

    pub fn selected_row(&self) -> Option<&Row> {
        let id = self.selected.as_deref()?;
        self.rows().into_iter().find(|row| row.package.identifier == id)
    }

    pub fn state_of(&self, row: &Row) -> PackageState {
        match self.pending.iter().find(|p| p.package.identifier == row.package.identifier).map(|p| p.kind) {
            Some(Kind::Install) => PackageState::PendingInstall,
            Some(Kind::Update) => PackageState::PendingUpdate,
            Some(Kind::Uninstall) => PackageState::PendingUninstall,
            None => row.state,
        }
    }

    pub fn action_for(&self, row: &Row, version: &str) -> Option<Kind> {
        match self.state_of(row) {
            PackageState::Available | PackageState::Unavailable => Some(Kind::Install),
            PackageState::Installed | PackageState::UpdateAvailable => Some(if version == row.current { Kind::Uninstall } else { Kind::Update }),
            _ => None,
        }
    }

    pub fn updatable(&self) -> Vec<&Row> {
        self.repository_rows.iter().filter(|row| self.state_of(row) == PackageState::UpdateAvailable && !row.pinned).collect()
    }

    pub fn preferred_version(&self, row: &Row) -> Option<String> {
        if !row.current.is_empty() {
            return Some(row.current.clone());
        }
        if let Some(update) = &row.update {
            return Some(update.clone());
        }
        row.package.versions.iter().find(|v| v.compatible).or_else(|| row.package.versions.first()).map(|v| v.version.clone())
    }
}

impl State {
    pub fn open_pcm(&mut self) {
        match Setup::from_environment() {
            Ok(setup) => self.open_pcm_with(setup),
            Err(message) => self.say(crate::shell::feedback::Kind::Refusal { near: None }, TITLE, message),
        }
    }

    pub fn open_pcm_with(&mut self, setup: Setup) {
        let (manager, _) = setup.manager();
        let last = kelvin_engine::project::history::ManagerSettings::load().settings.values.pcm_last_selected_repo_id;
        let repositories = manager.repositories;
        let selected_repository = repositories.iter().position(|(id, ..)| *id == last).unwrap_or(0);
        let mut pcm = Pcm {
            setup,
            repositories,
            selected_repository,
            repository_rows: Vec::new(),
            installed_rows: Vec::new(),
            repository_icons: HashMap::new(),
            installed_icons: HashMap::new(),
            category: Category::Libraries,
            filter: TextEdit::new(""),
            selected: None,
            version: None,
            version_confirm: None,
            show_all_versions: false,
            pending: Vec::new(),
            status: None,
            repository_menu: false,
            loading: false,
            progress: None,
            cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            confirm_close: false,
            manage: None,
            inbox: None,
            kit: kit(&self.theme.c),
        };
        pcm.installed_rows = work::installed_rows(&pcm.setup);
        pcm.installed_icons = decode_icons(&work::installed_icons(&pcm.setup));
        self.pcm = Some(Box::new(pcm));
        self.ui.palette_open = false;
        self.pcm_load(false);
    }

    pub fn close_pcm(&mut self) {
        if let Some(preferences) = self.preferences.as_ref() {
            preferences.data_sources.replace(None);
        }
        let Some(pcm) = self.pcm.as_mut() else { return };
        if pcm.progress.as_ref().is_some_and(|progress| !progress.finished) {
            return;
        }
        if pcm.manage.is_some() {
            pcm.manage = None;
            return;
        }
        if !pcm.pending.is_empty() && !pcm.confirm_close {
            pcm.confirm_close = true;
            return;
        }
        self.pcm = None;
    }

    pub fn pcm_keep_open(&mut self) {
        panel(self).confirm_close = false;
    }

    pub fn pcm_load(&mut self, discard: bool) {
        let pcm = panel(self);
        let Some((id, ..)) = pcm.repositories.get(pcm.selected_repository).cloned() else {
            pcm.repository_rows.clear();
            return;
        };
        pcm.loading = true;
        pcm.status = None;
        work::spawn(pcm, work::Job::Load { repository: id, discard });
        self.pcm_drain();
    }

    pub fn pcm_select_repository(&mut self, index: usize) {
        let pcm = panel(self);
        pcm.repository_menu = false;
        if index < pcm.repositories.len() && index != pcm.selected_repository {
            pcm.selected_repository = index;
            pcm.selected = None;
            let id = pcm.repositories[index].0.clone();
            let mut settings = kelvin_engine::project::history::ManagerSettings::load();
            settings.settings.values.pcm_last_selected_repo_id = id;
            settings.save();
            self.pcm_load(false);
        }
    }

    pub fn pcm_category(&mut self, category: Category) {
        let pcm = panel(self);
        pcm.category = category;
        let first = pcm.rows().first().map(|row| row.package.identifier.clone());
        pcm.selected = first;
        pcm.version = None;
        pcm.sync_version();
    }

    pub fn pcm_filter_changed(&mut self) {
        let pcm = panel(self);
        let first = pcm.rows().first().map(|row| row.package.identifier.clone());
        pcm.selected = first;
        pcm.version = None;
        pcm.sync_version();
    }

    pub fn pcm_select_package(&mut self, id: &str) {
        let pcm = panel(self);
        pcm.selected = Some(id.to_owned());
        pcm.version = None;
        pcm.version_confirm = None;
        pcm.sync_version();
    }

    pub fn pcm_select_version(&mut self, version: &str) {
        let pcm = panel(self);
        pcm.version = Some(version.to_owned());
        pcm.version_confirm = None;
    }

    pub fn pcm_show_all_versions(&mut self) {
        let pcm = panel(self);
        pcm.show_all_versions = !pcm.show_all_versions;
    }

    pub fn pcm_run_action(&mut self, confirmed: bool) {
        let pcm = panel(self);
        let Some(row) = pcm.selected_row().cloned() else { return };
        let Some(version) = pcm.version.clone() else { return };
        let Some(kind) = pcm.action_for(&row, &version) else { return };
        let compatible = row.package.versions.iter().find(|v| v.version == version).is_some_and(|v| v.compatible);
        let confirmed = confirmed || pcm.version_confirm.as_deref() == Some(version.as_str());
        if kind != Kind::Uninstall && !compatible && !confirmed {
            pcm.status = Some(("This package version is incompatible with your Kelvin version or platform. Press Install again to install it anyway.".to_owned(), true));
            pcm.version_confirm = Some(version);
            return;
        }
        self.pcm_queue(&row, kind, &version);
    }

    fn pcm_queue(&mut self, row: &Row, kind: Kind, version: &str) {
        let pcm = panel(self);
        pcm.pending.retain(|p| p.package.identifier != row.package.identifier);
        pcm.version_confirm = None;
        pcm.pending.push(Pending { kind, repository_id: row.repository_id.clone(), repository_name: row.repository_name.clone(), package: row.package.clone(), version: version.to_owned(), from: row.current.clone() });
        pcm.status = None;
    }

    pub fn pcm_update_all(&mut self) {
        let pcm = panel(self);
        let rows: Vec<Row> = pcm.updatable().into_iter().cloned().collect();
        for row in rows {
            if let Some(version) = &row.update {
                self.pcm_queue(&row, Kind::Update, &version);
            }
        }
    }

    pub fn pcm_pin(&mut self) {
        let pcm = panel(self);
        let Some(row) = pcm.selected_row().cloned() else { return };
        if !matches!(row.state, PackageState::Installed | PackageState::UpdateAvailable) {
            return;
        }
        let pinned = !row.pinned;
        let (mut manager, _) = pcm.setup.manager();
        manager.set_pinned(&row.package.identifier, pinned);
        let saved = manager.save_installed_packages();
        for rows in [&mut pcm.repository_rows, &mut pcm.installed_rows] {
            for entry in rows.iter_mut().filter(|entry| entry.package.identifier == row.package.identifier) {
                entry.pinned = pinned;
            }
        }
        if let Err(error) = saved {
            self.say(crate::shell::feedback::Kind::Refusal { near: None }, TITLE, format!("Could not save the list of installed packages: {error}"));
        }
    }

    pub fn pcm_discard(&mut self, index: Option<usize>) {
        let pcm = panel(self);
        match index {
            Some(index) if index < pcm.pending.len() => {
                pcm.pending.remove(index);
            }
            Some(_) => {}
            None => pcm.pending.clear(),
        }
    }

    pub fn pcm_apply(&mut self) {
        let pcm = panel(self);
        if pcm.pending.is_empty() || pcm.progress.is_some() {
            return;
        }
        let queue = pcm.pending.clone();
        pcm.cancel.store(false, std::sync::atomic::Ordering::Relaxed);
        pcm.progress = Some(Progress { steps: queue.iter().map(|p| (format!("{} {}", p.kind.label(), p.package.name), Step::Waiting)).collect(), reports: Vec::new(), finished: false, downloaded: 0, download_total: 0 });
        let cancel = pcm.cancel.clone();
        work::spawn(pcm, work::Job::Apply(queue, cancel));
        self.pcm_drain();
    }

    pub fn pcm_finish_progress(&mut self) {
        let pcm = panel(self);
        let failed = pcm.progress.as_ref().filter(|progress| progress.finished).and_then(|progress| {
            let names: Vec<&str> = progress.steps.iter().filter(|(_, step)| *step == Step::Failed).map(|(name, _)| name.as_str()).collect();
            if names.is_empty() {
                return None;
            }
            let cause = progress.reports.iter().rev().find_map(|report| match report {
                Report::Error(message) => Some(view::error_words(&*pcm, message)),
                Report::Info(_) => None,
            });
            let words = match cause {
                Some(cause) => format!("Not applied: {}. {cause}", names.join(", ")),
                None => format!("Not applied: {}.", names.join(", ")),
            };
            Some((words, true))
        });
        if pcm.progress.as_ref().is_some_and(|progress| progress.finished) {
            pcm.progress = None;
            if failed.is_some() {
                pcm.status = failed;
            }
        }
    }

    pub fn pcm_cancel_apply(&mut self) {
        panel(self).cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn pcm_choose_archive(&mut self, tx: &mut Tx) {
        let options = FileDialogOptions { title: "Install Package".into(), ..FileDialogOptions::default() }.filter("Zip files", &["zip"]);
        tx.open_file(options, |s: &mut State, result, _| match result {
            Ok(Some(path)) => s.pcm_install_file(path),
            Ok(None) => {}
            Err(error) => s.say(crate::shell::feedback::Kind::Refusal { near: None }, "No file dialog", error.to_string()),
        });
    }

    pub fn pcm_install_file(&mut self, path: PathBuf) {
        let pcm = panel(self);
        if pcm.progress.is_some() {
            return;
        }
        pcm.cancel.store(false, std::sync::atomic::Ordering::Relaxed);
        pcm.progress = Some(Progress { steps: vec![(format!("Install {}", path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()), Step::Waiting)], reports: Vec::new(), finished: false, downloaded: 0, download_total: 0 });
        let cancel = pcm.cancel.clone();
        work::spawn(pcm, work::Job::InstallFile(path, cancel));
        self.pcm_drain();
    }

    pub fn pcm_choose_download(&mut self, tx: &mut Tx) {
        let pcm = panel(self);
        let Some(row) = pcm.selected_row() else { return };
        let Some(version) = pcm.version.as_deref().and_then(|v| row.package.versions.iter().find(|candidate| candidate.version == v)) else { return };
        let Some(url) = version.download_url.clone() else {
            pcm.status = Some(("Package download url is not specified".to_owned(), true));
            return;
        };
        let hash = version.download_sha256.clone();
        let last = kelvin_engine::project::history::ManagerSettings::load().settings.values.pcm_last_download_dir;
        let directory = (!last.is_empty()).then(|| PathBuf::from(last));
        let options = FileDialogOptions { title: "Save Package".into(), directory, file_name: Some(format!("{}_v{}.zip", row.package.identifier, version.version)), ..FileDialogOptions::default() }.filter("ZIP files", &["zip"]);
        tx.save_file(options, move |s: &mut State, result, _| match result {
            Ok(Some(path)) => s.pcm_download(&url, hash.as_deref(), &path),
            Ok(None) => {}
            Err(error) => s.say(crate::shell::feedback::Kind::Refusal { near: None }, "No file dialog", error.to_string()),
        });
    }

    pub fn pcm_download(&mut self, url: &str, hash: Option<&str>, path: &std::path::Path) {
        let pcm = panel(self);
        pcm.status = Some(match work::download_to(url, hash, path) {
            Ok(()) => (format!("Saved '{}'", path.display()), false),
            Err(message) => (message, true),
        });
        if let Some(parent) = path.parent() {
            let mut settings = kelvin_engine::project::history::ManagerSettings::load();
            settings.settings.values.pcm_last_download_dir = parent.to_string_lossy().into_owned();
            settings.save();
        }
    }

    pub fn pcm_drain(&mut self) {
        work::drain(self);
    }
}

impl Pcm {
    pub fn sync_version(&mut self) {
        let Some(row) = self.selected_row().cloned() else { return };
        if self.version.is_none() {
            self.version = self.preferred_version(&row);
        }
    }
}
