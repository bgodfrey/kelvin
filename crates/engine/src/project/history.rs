// Port of the recent-project list of KiCad 10.0.8 common/file_history.cpp (wxFileHistory::AddFileToHistory) and
// EDA_BASE_FRAME::SaveSettings, and the recent templates of KICAD_MANAGER_CONTROL::NewProject, as the project manager
// keeps them in `kicad.json`.

use std::path::{Path, PathBuf};

use crate::settings::common_settings::new_common_settings;
use crate::settings::json_settings::JsonSettings;
use crate::settings::kicad_settings::{KicadSettings, new_kicad_settings};

use super::open::user_settings_dir;

const MAX_FILE_HISTORY_SIZE: usize = 99;
const RECENT_TEMPLATES: usize = 5;

pub struct ManagerSettings {
    pub dir: Option<PathBuf>,
    pub settings: JsonSettings<KicadSettings>,
    pub history_size: usize,
}

fn normalize(path: &str) -> String {
    if cfg!(windows) { path.replace('/', "\\").to_lowercase() } else { path.to_string() }
}

pub fn add_file_to_history(history: &mut Vec<String>, file: &str, max_files: usize) {
    let key = normalize(file);
    if let Some(i) = history.iter().position(|f| normalize(f) == key) {
        history.remove(i);
    }
    if history.len() >= max_files {
        history.truncate(max_files.saturating_sub(1));
    }
    history.insert(0, file.to_string());
}

impl ManagerSettings {
    pub fn load() -> ManagerSettings {
        let dir = user_settings_dir();
        let mut settings = new_kicad_settings();
        let _ = settings.load_from_file(dir.as_deref());
        let mut common = new_common_settings();
        let _ = common.load_from_file(dir.as_deref());
        let size = common.values.system_file_history_size.max(1) as usize;
        ManagerSettings { dir, settings, history_size: size.min(MAX_FILE_HISTORY_SIZE) }
    }

    pub fn file_history(&self) -> &[String] {
        &self.settings.values.base.params.system_file_history
    }

    pub fn save(&mut self) -> bool {
        let Some(dir) = self.dir.clone() else { return false };
        self.settings.save_to_file(Some(&dir), false)
    }

    pub fn push_project(&mut self, project_file: &Path) -> bool {
        let size = self.history_size;
        add_file_to_history(&mut self.settings.values.base.params.system_file_history, &project_file.to_string_lossy(), size);
        self.save()
    }

    pub fn remove_project(&mut self, project_file: &str) -> bool {
        let key = normalize(project_file);
        self.settings.values.base.params.system_file_history.retain(|f| normalize(f) != key);
        self.save()
    }

    pub fn push_template(&mut self, template_dir: &Path) -> bool {
        let path = template_dir.to_string_lossy().into_owned();
        let values = &mut self.settings.values;
        values.template_last_used = path.clone();
        values.template_recent_templates.retain(|t| *t != path);
        values.template_recent_templates.insert(0, path);
        values.template_recent_templates.truncate(RECENT_TEMPLATES);
        self.save()
    }
}
