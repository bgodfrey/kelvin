use std::path::Path;

use serde_json::{Value, json};

use super::{Preferences, panel};
use crate::dialogs::session_only;
use crate::shell::State;

const NAME: &str = "WGPU_ADAPTER_NAME";
const POWER: &str = "WGPU_POWER_PREF";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Adapter {
    Automatic,
    HighPerformance,
    Named(String),
}

impl Adapter {
    fn from_setting(text: &str) -> Self {
        match text {
            "" | "automatic" => Self::Automatic,
            "high" => Self::HighPerformance,
            name => Self::Named(name.to_owned()),
        }
    }

    fn setting(&self) -> &str {
        match self {
            Self::Automatic => "automatic",
            Self::HighPerformance => "high",
            Self::Named(name) => name,
        }
    }

    fn environment(&self) -> Option<(&'static str, String)> {
        match self {
            Self::Automatic => None,
            Self::HighPerformance => Some((POWER, "high".to_owned())),
            Self::Named(name) => Some((NAME, name.clone())),
        }
    }
}

pub fn load(dir: &Path) -> Adapter {
    Adapter::from_setting(crate::kelvin_json::read(dir).pointer("/rendering/adapter").and_then(Value::as_str).unwrap_or_default())
}

pub fn save(dir: &Path, adapter: &Adapter) -> std::io::Result<()> {
    let setting = adapter.setting().to_owned();
    crate::kelvin_json::update(dir, |settings| settings["rendering"] = json!({ "adapter": setting })).map_err(std::io::Error::other)
}

pub fn start_up_environment(dir: &Path, is_set: impl Fn(&str) -> bool) -> Option<(&'static str, String)> {
    if is_set(NAME) || is_set(POWER) {
        return None;
    }
    load(dir).environment()
}

pub fn apply_at_start() {
    let Some(dir) = kelvin_engine::project::user_settings_dir() else { return };
    if let Some((variable, value)) = start_up_environment(&dir, |name| std::env::var_os(name).is_some()) {
        unsafe { std::env::set_var(variable, value) };
    }
}

pub(super) fn open_state() -> (Adapter, Vec<String>) {
    if session_only() {
        return (Adapter::Automatic, Vec::new());
    }
    let adapter = kelvin_engine::project::user_settings_dir().map_or(Adapter::Automatic, |dir| load(&dir));
    (adapter, kelvin_render::adapter_names())
}

impl Preferences {
    pub fn adapter_choices(&self) -> Vec<(String, Adapter)> {
        let named = self.adapters.iter().cloned().map(|name| (name.clone(), Adapter::Named(name)));
        let current = match &self.adapter {
            Adapter::Named(name) if !self.adapters.iter().any(|known| known.to_lowercase().contains(&name.to_lowercase())) => Some((format!("{name} (not found)"), self.adapter.clone())),
            _ => None,
        };
        [("Automatic".to_owned(), Adapter::Automatic), ("High performance".to_owned(), Adapter::HighPerformance)].into_iter().chain(named).chain(current).collect()
    }

    pub(super) fn save_adapter(&self, dir: &Path) -> std::io::Result<()> {
        if self.adapter != self.adapter_before {
            save(dir, &self.adapter)
        } else {
            Ok(())
        }
    }
}

impl State {
    pub fn preferences_adapter(&mut self, adapter: Adapter) {
        panel(self).adapter = adapter;
    }
}
