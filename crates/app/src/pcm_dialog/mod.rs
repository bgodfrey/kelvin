// Port of KiCad 10.0.8 kicad/pcm/dialogs/dialog_pcm.cpp (the repository choice, the package lists, the pending actions, Apply and Discard, Install from File), kicad/pcm/dialogs/panel_packages_view.cpp (the details, the versions, the action of a version, Update All, Download), kicad/pcm/dialogs/dialog_manage_repositories.cpp and kicad/pcm/pcm_task_manager.cpp (RunQueue): Tools > Plugin and Content Manager.


mod manage;
pub mod preflight;
mod recovery;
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
    let mut labels: Vec<String> = work::installed_rows(&setup.manager().0)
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
    pub download_dir: Option<PathBuf>,
    pub repository_rows: Vec<Row>,
    pub installed: work::Inventory,
    pub repository_icons: HashMap<String, Pixels>,
    pub category: Category,
    pub filter: TextEdit,
    pub selected: Option<String>,
    pub version: Option<String>,
    pub version_confirm: Option<String>,
    pub versions_open: bool,
    pub show_all_versions: bool,
    pub pending: Vec<Pending>,
    pub status: Option<(String, bool)>,
    pub repository_menu: bool,
    pub loading: bool,
    pub progress: Option<Progress>,
    pub cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub confirm_close: bool,
    pub manage: Option<manage::Manage>,
    pub probe: Option<preflight::Probe>,
    pub java: Option<u32>,
    pub wake: Option<rune::Waker>,
    pub side: Vec<Receiver<recovery::Side>>,
    pub working: Option<recovery::Working>,
    pub offer_python: bool,
    pub install_after_setup: Option<Pending>,
    pub failed_log: Option<PathBuf>,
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
            self.installed.icons.get(package)
        } else {
            self.repository_icons.get(package).or_else(|| self.installed.icons.get(package))
        }
    }

    pub fn rows(&self) -> Vec<&Row> {
        let wanted: Option<Category> = match self.category {
            Category::Installed | Category::Pending => None,
            other => Some(other),
        };
        let mut rows: Vec<&Row> = match self.category {
            Category::Installed => self.installed.rows.iter().collect(),
            Category::Pending => self.repository_rows.iter().chain(self.installed.rows.iter()).filter(|row| self.pending.iter().any(|p| p.package.identifier == row.package.identifier)).collect(),
            _ => self.repository_rows.iter().filter(|row| Some(category_of(&row.package)) == wanted).collect(),
        };
        let search = self.filter.text.trim();
        if !search.is_empty() && search.chars().count() < 3 {
            let partial = search.to_lowercase();
            rows.retain(|row| row.package.name.to_lowercase().contains(&partial) || row.package.identifier.rsplit('.').next().is_some_and(|name| name.to_lowercase().contains(&partial)));
        } else if !search.is_empty() {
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
            Category::Installed => self.installed.rows.len(),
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
            Ok(setup) => {
                self.pcm_begin(setup, Category::Plugins);
                let pcm = panel(self);
                pcm.loading = true;
                work::spawn(pcm, work::Job::Open);
                self.pcm_drain();
            }
            Err(message) => self.say(crate::shell::feedback::Kind::Refusal { near: None }, TITLE, message),
        }
    }

    pub fn open_pcm_with(&mut self, setup: Setup) {
        self.pcm_begin(setup, Category::Libraries);
        self.pcm_load(false);
    }

    fn pcm_begin(&mut self, setup: Setup, category: Category) {
        let repositories = setup.sources();
        let mut pcm = Pcm {
            setup,
            repositories,
            selected_repository: 0,
            download_dir: None,
            repository_rows: Vec::new(),
            installed: work::Inventory::default(),
            repository_icons: HashMap::new(),
            category,
            filter: TextEdit::new(""),
            selected: None,
            version: None,
            version_confirm: None,
            versions_open: false,
            show_all_versions: false,
            pending: Vec::new(),
            status: None,
            repository_menu: false,
            loading: false,
            progress: None,
            cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            confirm_close: false,
            manage: None,
            probe: None,
            java: None,
            wake: self.waker.clone(),
            side: Vec::new(),
            working: None,
            offer_python: false,
            install_after_setup: None,
            failed_log: None,
            inbox: None,
            kit: kit(&self.theme.c),
        };
        recovery::start_probe(&mut pcm, self.python_interpreter());
        self.pcm = Some(Box::new(pcm));
        self.ui.palette_open = false;
    }

    pub fn close_pcm(&mut self) {
        if let Some(preferences) = self.preferences.as_ref() {
            preferences.data_sources.replace(None);
        }
        let Some(pcm) = self.pcm.as_mut() else { return };
        if recovery::saving(pcm) || pcm.progress.as_ref().is_some_and(|progress| !progress.finished) {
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
        let repository = pcm.repositories.get(pcm.selected_repository).map(|(id, ..)| id.clone());
        if repository.is_none() {
            pcm.repository_rows.clear();
            pcm.repository_icons.clear();
        }
        pcm.loading = repository.is_some();
        pcm.status = None;
        work::spawn(pcm, work::Job::Load { repository, discard });
        self.pcm_drain();
    }

    pub fn pcm_category(&mut self, category: Category) {
        let pcm = panel(self);
        pcm.category = category;
        pcm.select_first();
    }

    pub fn pcm_filter_changed(&mut self) {
        panel(self).select_first();
    }

    pub fn pcm_select_package(&mut self, id: &str) {
        panel(self).select(id);
    }

    pub fn pcm_toggle_versions(&mut self) {
        let pcm = panel(self);
        pcm.versions_open = !pcm.versions_open;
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

    pub fn pcm_primary(&mut self) {
        let pcm = panel(self);
        let install = pcm.pending.is_empty() && pcm.selected_row().is_some_and(|row| {
            preflight::is_plugin(&row.package) && row.state == PackageState::Available
        });
        self.pcm_run_action(false);
        if install && !panel(self).pending.is_empty() {
            self.pcm_apply();
        }
    }

    pub fn pcm_run_action(&mut self, confirmed: bool) {
        let pcm = panel(self);
        let Some(row) = pcm.selected_row().cloned() else { return };
        let Some(version) = pcm.version.clone() else { return };
        let Some(kind) = pcm.action_for(&row, &version) else { return };
        let compatible = row.package.versions.iter().find(|v| v.version == version).is_some_and(|v| v.compatible);
        let confirmed = confirmed || pcm.version_confirm.as_deref() == Some(version.as_str());
        if kind != Kind::Uninstall && !compatible && !confirmed {
            pcm.status = Some(("This version may not work on your system. Choose a compatible version or confirm to continue.".to_owned(), true));
            pcm.version_confirm = Some(version);
            return;
        }
        self.pcm_queue(&row, kind, &version);
    }

    pub(super) fn pcm_queue(&mut self, row: &Row, kind: Kind, version: &str) {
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
        if pcm.working.is_some() { return; }
        let Some(row) = pcm.selected_row() else { return };
        if !matches!(row.state, PackageState::Installed | PackageState::UpdateAvailable) { return; }
        let id = row.package.identifier.clone();
        let pinned = !row.pinned;
        let current = row.current.clone();
        let setup = pcm.setup.clone();
        pcm.working = Some(recovery::Working::Pin);
        recovery::background(pcm, move || {
            let (mut manager, _) = setup.manager();
            let result = if manager.installed.get(&id).is_some_and(|entry| entry.current_version == current) {
                manager.set_pinned(&id, pinned);
                manager.save_installed_packages().map(|()| manager.installed_revision().map(str::to_owned)).map_err(|e| e.to_string())
            } else {
                Err("The installed version changed. Refresh and try again.".to_owned())
            };
            recovery::Side::Pin { id, pinned, result }
        });
        self.pcm_drain();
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
        if pcm.category == Category::Pending && pcm.selected_row().is_none() { pcm.select_first(); }
    }

    pub fn pcm_apply(&mut self) {
        let pcm = panel(self);
        if pcm.pending.is_empty() || pcm.progress.is_some() {
            return;
        }
        let queue = pcm.pending.clone();
        pcm.cancel.store(false, std::sync::atomic::Ordering::Relaxed);
        pcm.failed_log = None;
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
            let again = if pcm.pending.is_empty() { "" } else { " The change is still pending, so you can retry it." };
            let words = match cause {
                Some(cause) => format!("Not applied: {}. {cause}{again}", names.join(", ")),
                None => format!("Not applied: {}.{again}", names.join(", ")),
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
        if pcm.progress.is_some() || recovery::saving(pcm) {
            return;
        }
        pcm.failed_log = None;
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
        if work::offline(&url) {
            pcm.status = Some(("Reconnect to download this package.".to_owned(), true));
            return;
        }
        let hash = version.download_sha256.clone();
        let directory = pcm.download_dir.clone();
        let options = FileDialogOptions { title: "Save Package".into(), directory, file_name: Some(format!("{}_v{}.zip", row.package.identifier, version.version)), ..FileDialogOptions::default() }.filter("ZIP files", &["zip"]);
        tx.save_file(options, move |s: &mut State, result, _| match result {
            Ok(Some(path)) => s.pcm_download(url, hash, path),
            Ok(None) => {}
            Err(error) => s.say(crate::shell::feedback::Kind::Refusal { near: None }, "No file dialog", error.to_string()),
        });
    }

    fn pcm_download(&mut self, url: String, hash: Option<String>, path: PathBuf) {
        let Some(pcm) = self.pcm.as_mut() else { return };
        if pcm.working.is_some() { return; }
        let dir = pcm.setup.settings_dir.clone();
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        pcm.working = Some(recovery::Working::Download(cancel.clone()));
        recovery::background(pcm, move || {
            let result = work::download_to(&url, hash.as_deref(), &path, &cancel).map(|()| {
                path.parent().and_then(|folder| manage::remember_directory(&dir, folder).err())
            });
            recovery::Side::Download { path, result }
        });
        self.pcm_drain();
    }

    pub fn pcm_drain(&mut self) {
        work::poll(self);
    }
}

impl Pcm {
    pub fn installed_plugin(&self) -> Option<&preflight::Installed> {
        self.installed.plugins.get(self.selected.as_ref()?)
    }

    pub fn select_first(&mut self) {
        let first = self.rows().first().map(|row| row.package.identifier.clone());
        self.set_selection(first);
    }

    pub fn select(&mut self, identifier: &str) {
        self.set_selection(Some(identifier.to_owned()));
    }

    fn set_selection(&mut self, id: Option<String>) {
        self.selected = id;
        self.version_confirm = None;
        self.versions_open = false;
        self.version = self.selected_row().and_then(|row| self.preferred_version(row));
    }
}
