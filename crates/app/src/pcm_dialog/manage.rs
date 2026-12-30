// Port of KiCad 10.0.8 kicad/pcm/dialogs/dialog_manage_repositories.cpp (OnAdd, addRepository, OnAddDefault, remove, move up and down, OnSaveClicked) and pcm/dialogs/dialog_pcm.cpp (OnManageRepositoriesClicked).

use kelvin_engine::project::pcm::repository_id;
use kelvin_engine::settings::{json_settings::JsonSettings, kicad_settings::{KicadSettings, read_manager_settings}};
use rune::TextEdit;
use serde_json::json;

use super::{Pcm, panel, recovery};
use std::sync::Arc;
use crate::shell::State;

pub const DEFAULT_REPOSITORY_URL: &str = "https://repository.kicad.org/repository.json";

pub struct Sources {
    repositories: Vec<(String, String)>,
    selected: usize,
}

impl Sources {
    fn save(&self, dir: &std::path::Path, before: &[(String, String)]) -> Result<(), String> {
        let mut settings = settings(dir)?;
        if &self.repositories != before {
            if repositories(&settings.values) != before {
                return Err("The repository list changed. Close the manager and reopen it.".to_owned());
            }
            settings.values.pcm_repositories = serde_json::Value::Array(self.repositories.iter().map(|(name, url)| json!({ "name": name, "url": url })).collect());
        }
        let selected = self.repositories.get(self.selected).map(|(_, url)| repository_id(url)).unwrap_or_default();
        if &self.repositories == before && settings.values.pcm_last_selected_repo_id == selected { return Ok(()); }
        settings.values.pcm_last_selected_repo_id = selected;
        persist(dir, &mut settings)
    }

    pub fn apply(self, p: &mut Pcm) {
        p.manage = None;
        p.setup.repositories = self.repositories;
        p.repositories = p.setup.sources();
        p.selected_repository = self.selected;
        if !matches!(p.category, super::Category::Installed | super::Category::Pending) { p.set_selection(None); }
        p.repository_rows.clear();
        p.repository_icons.clear();
    }
}

fn settings(dir: &std::path::Path) -> Result<JsonSettings<KicadSettings>, String> {
    let settings = read_manager_settings(dir).map_err(|error| error.to_string())?;
    if settings.is_future_format { return Err("The settings were written by a newer version of Kelvin.".to_owned()); }
    Ok(settings)
}

fn persist(dir: &std::path::Path, settings: &mut JsonSettings<KicadSettings>) -> Result<(), String> {
    match settings.try_save_to_file(Some(dir), false) {
        Ok(true) => Ok(()),
        Ok(false) => Err("Check write access to the settings folder.".to_owned()),
        Err(why) => Err(why.to_string()),
    }
}

pub fn repositories(settings: &KicadSettings) -> Vec<(String, String)> {
    settings.pcm_repositories.as_array().into_iter().flatten().filter_map(|r| {
        Some((r["name"].as_str()?.to_owned(), r["url"].as_str()?.to_owned()))
    }).collect()
}

pub fn remember_directory(dir: &std::path::Path, folder: &std::path::Path) -> Result<(), String> {
    let mut settings = settings(dir)?;
    let path = folder.to_string_lossy();
    if settings.values.pcm_last_download_dir == path { return Ok(()); }
    settings.values.pcm_last_download_dir = path.into_owned();
    persist(dir, &mut settings)
}

pub struct Manage {
    pub rows: Vec<(String, String)>,
    pub selected: Option<usize>,
    pub url: TextEdit,
    pub error: Option<String>,
    pub fetching: Option<Arc<str>>,
}

fn manage(s: &mut State) -> &mut Manage {
    panel(s).manage.as_mut().expect("the repositories dialog is open")
}

pub fn fetched(pcm: &mut Pcm, url: Arc<str>, result: Result<String, String>) {
    let Some(manage) = pcm.manage.as_mut() else { return };
    if manage.fetching.as_ref().is_none_or(|pending| !Arc::ptr_eq(pending, &url)) { return; }
    manage.fetching = None;
    match result {
        Ok(repository_name) => {
            let mut name = repository_name.clone();
            let mut increment = 1;
            while manage.rows.iter().any(|(existing, _)| *existing == name) {
                name = format!("{repository_name} ({increment})");
                increment += 1;
            }
            manage.rows.push((name, url.to_string()));
            manage.selected = Some(manage.rows.len() - 1);
            manage.url.replace_text("");
            manage.error = None;
        }
        Err(message) => manage.error = Some(message),
    }
}

impl State {
    pub fn pcm_manage_open(&mut self) {
        let pcm = panel(self);
        let rows = pcm.repositories.iter().map(|(_, name, url)| (name.clone(), url.clone())).collect::<Vec<_>>();
        pcm.manage = Some(Manage { selected: (!rows.is_empty()).then_some(0), rows, url: TextEdit::new(""), error: None, fetching: None });
    }

    pub fn pcm_manage_cancel(&mut self) {
        panel(self).manage = None;
    }

    pub fn pcm_manage_select(&mut self, index: usize) {
        manage(self).selected = Some(index);
    }

    pub fn pcm_manage_add(&mut self, url: Option<String>) {
        let url = url.unwrap_or_else(|| manage(self).url.text.trim().to_owned());
        if super::work::offline(&url) {
            manage(self).error = Some("Reconnect to add an online repository.".to_owned());
            return;
        }
        if url.is_empty() {
            manage(self).error = Some("Enter a repository URL.".to_owned());
            return;
        }
        if let Some(index) = manage(self).rows.iter().position(|(_, existing)| *existing == url) {
            manage(self).selected = Some(index);
            return;
        }
        let url: Arc<str> = url.into();
        let manage = manage(self);
        if manage.fetching.is_some() { return; }
        manage.fetching = Some(url.clone());
        manage.error = None;
        recovery::background(panel(self), move || {
            let result = kelvin_engine::project::pcm::ContentManager::fetch_repository(&url).map(|r| r.name).map_err(|e| e.to_string());
            recovery::Side::Fetched(url, result)
        });
        self.pcm_drain();
    }

    pub fn pcm_manage_add_default(&mut self) {
        self.pcm_manage_add(Some(DEFAULT_REPOSITORY_URL.to_owned()));
    }

    pub fn pcm_manage_remove(&mut self) {
        let manage = manage(self);
        if let Some(index) = manage.selected.filter(|index| *index < manage.rows.len()) {
            manage.rows.remove(index);
            manage.selected = (!manage.rows.is_empty()).then(|| index.min(manage.rows.len() - 1));
        }
    }

    pub fn pcm_manage_move(&mut self, down: bool) {
        let manage = manage(self);
        let Some(index) = manage.selected else { return };
        let target = if down { index + 1 } else { index.wrapping_sub(1) };
        if target < manage.rows.len() {
            manage.rows.swap(index, target);
            manage.selected = Some(target);
        }
    }

    pub fn pcm_manage_save(&mut self) {
        let pcm = panel(self);
        let Some(manage) = pcm.manage.as_ref().filter(|m| m.fetching.is_none()) else { return };
        if manage.rows == pcm.setup.repositories {
            pcm.manage = None;
            return;
        }
        let last = pcm.setup.repositories.get(pcm.selected_repository);
        let selected = manage.rows.iter().position(|row| Some(row) == last).unwrap_or(0);
        let sources = Sources { repositories: manage.rows.clone(), selected };
        self.pcm_save_sources(sources);
    }

    pub fn pcm_select_repository(&mut self, selected: usize) {
        let pcm = panel(self);
        pcm.repository_menu = false;
        if selected < pcm.repositories.len() && selected != pcm.selected_repository {
            let sources = Sources { repositories: pcm.setup.repositories.clone(), selected };
            self.pcm_save_sources(sources);
        }
    }

    fn pcm_save_sources(&mut self, sources: Sources) {
        let pcm = panel(self);
        if pcm.working.is_some() { return; }
        pcm.working = Some(recovery::Working::Repositories);
        let dir = pcm.setup.settings_dir.clone();
        let before = pcm.setup.repositories.clone();
        recovery::background(pcm, move || recovery::Side::Repositories(sources.save(&dir, &before).map(|()| sources)));
        self.pcm_drain();
    }
}
