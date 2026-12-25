// Port of KiCad 10.0.8 common/settings/settings_manager.cpp (settings paths, colour themes and migration from an older version directory) and PATHS::CalculateUserSettingsPath from common/paths.cpp.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::color_settings::{create_builtin_color_settings, new_color_settings, split_footprint_theme, ColorSettingsFile, COLOR_BUILTIN_CLASSIC, COLOR_BUILTIN_DEFAULT};

pub const KICAD_CONFIG_DIR: &str = "kicad";
pub const KELVIN_CONFIG_DIR: &str = "kelvin";
pub const SETTINGS_VERSION: &str = "10.0";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Windows,
    Mac,
    Unix,
}

impl Platform {
    pub fn current() -> Platform {
        if cfg!(windows) {
            Platform::Windows
        } else if cfg!(target_os = "macos") {
            Platform::Mac
        } else {
            Platform::Unix
        }
    }
}

fn user_config_path(platform: Platform, env: &dyn Fn(&str) -> Option<String>) -> PathBuf {
    let home = || PathBuf::from(env("HOME").or_else(|| env("USERPROFILE")).unwrap_or_default());
    match platform {
        Platform::Windows => env("APPDATA").map(PathBuf::from).unwrap_or_else(|| home().join("AppData").join("Roaming")),
        Platform::Mac => home().join("Library").join("Preferences"),
        Platform::Unix => env("XDG_CONFIG_HOME").filter(|dir| !dir.is_empty()).map(PathBuf::from).unwrap_or_else(|| home().join(".config")),
    }
}

pub fn kicad_user_settings_path(platform: Platform, env: &dyn Fn(&str) -> Option<String>) -> PathBuf {
    user_config_path(platform, env).join(KICAD_CONFIG_DIR)
}

pub fn calculate_user_settings_path(platform: Platform, env: &dyn Fn(&str) -> Option<String>, include_version: bool, use_env: bool) -> PathBuf {
    settings_path(platform, env, include_version, use_env, crate::project::user_settings_protected())
}

fn settings_path(platform: Platform, env: &dyn Fn(&str) -> Option<String>, include_version: bool, use_env: bool, protected: bool) -> PathBuf {
    let mut path = match env("KICAD_CONFIG_HOME").filter(|dir| use_env && !dir.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None if use_env && protected => std::env::temp_dir().join("kelvin-protected-settings"),
        None => user_config_path(platform, env).join(KELVIN_CONFIG_DIR),
    };
    if include_version {
        path.push(SETTINGS_VERSION);
    }
    path
}

pub fn extract_version(version: &str) -> Option<(i32, i32)> {
    let (major, minor) = version.split_once('.')?;
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    if !digits(major) || !digits(minor) {
        return None;
    }
    Some((major.parse().ok()?, minor.parse().ok()?))
}

pub fn compare_versions(first: &str, second: &str) -> i32 {
    let (Some(a), Some(b)) = (extract_version(first), extract_version(second)) else {
        return -1;
    };
    match a.cmp(&b) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    }
}

pub struct SettingsManager {
    pub settings_path: PathBuf,
    pub stock_colors_path: Option<PathBuf>,
    pub third_party_colors_path: Option<PathBuf>,
    pub color_settings: BTreeMap<String, ColorSettingsFile>,
}

impl SettingsManager {
    pub fn new(settings_path: PathBuf) -> SettingsManager {
        let mut manager = SettingsManager { settings_path, stock_colors_path: None, third_party_colors_path: None, color_settings: BTreeMap::new() };
        manager.register_builtin_color_settings();
        manager
    }

    pub fn settings_directory_valid(&self) -> bool {
        self.settings_path.is_dir() && self.settings_path.join("kicad_common.json").exists()
    }

    pub fn color_settings_path(&self) -> PathBuf {
        self.settings_path.join("colors")
    }

    fn register_builtin_color_settings(&mut self) {
        for settings in create_builtin_color_settings() {
            self.color_settings.insert(settings.filename.clone(), settings);
        }
    }

    fn register_color_settings(&mut self, name: &str, absolute_path: bool) -> &mut ColorSettingsFile {
        if !self.color_settings.contains_key(name) {
            let mut settings = new_color_settings(name, absolute_path);
            let directory = self.color_settings_path();
            let _ = settings.load_from_file(if absolute_path { None } else { Some(&directory) });
            self.split_version_zero_theme(&settings);
            self.color_settings.insert(name.to_string(), settings);
        }
        self.color_settings.get_mut(name).expect("the theme was registered")
    }

    fn split_version_zero_theme(&mut self, theme: &ColorSettingsFile) {
        let was_version_zero = theme.doc.original.get("meta").and_then(|meta| meta.get("version")).and_then(|version| version.as_i64()) == Some(0);
        if !was_version_zero {
            return;
        }
        let footprint_name = format!("{}_footprints", theme.filename.rsplit_once('.').map_or(theme.filename.as_str(), |(stem, _)| stem));
        if let Some(mut footprints) = split_footprint_theme(theme, &footprint_name) {
            let directory = self.color_settings_path();
            let _ = fs::create_dir_all(&directory);
            footprints.save_to_file(Some(&directory), false);
            self.color_settings.insert(footprint_name, footprints);
        }
    }

    pub fn add_new_color_settings(&mut self, name: &str) -> &mut ColorSettingsFile {
        match name.strip_suffix(".json") {
            Some(stem) => self.register_color_settings(stem, false),
            None => self.register_color_settings(name, false),
        }
    }

    pub fn load_all_color_settings(&mut self) {
        self.register_builtin_color_settings();

        for (directory, read_only) in [(self.stock_colors_path.clone(), true), (self.third_party_colors_path.clone(), true), (Some(self.color_settings_path()), false)] {
            let Some(directory) = directory else {
                continue;
            };
            let Ok(entries) = fs::read_dir(&directory) else {
                continue;
            };
            let mut files: Vec<PathBuf> = entries.filter_map(Result::ok).map(|entry| entry.path()).filter(|path| path.is_file() && path.extension().is_some_and(|ext| ext == "json")).collect();
            files.sort();
            for file in files {
                if read_only {
                    let full_path = file.to_string_lossy().into_owned();
                    self.register_color_settings(&full_path, true).values.read_only = true;
                } else if let Some(stem) = file.file_stem() {
                    self.register_color_settings(&stem.to_string_lossy(), false);
                }
            }
        }

        let builtin_names: Vec<String> = [COLOR_BUILTIN_DEFAULT, COLOR_BUILTIN_CLASSIC].iter().filter_map(|key| self.color_settings.get(*key)).map(|settings| settings.values.name().to_string()).collect();
        for (key, settings) in self.color_settings.iter_mut() {
            if key != COLOR_BUILTIN_DEFAULT && key != COLOR_BUILTIN_CLASSIC && builtin_names.iter().any(|name| name == settings.values.name()) {
                let base = Path::new(&settings.filename).file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
                let name = format!("{} ({})", settings.values.name(), base);
                settings.values.set_name(&name);
            }
        }
    }

    pub fn reload_color_settings(&mut self) {
        self.color_settings.clear();
        self.load_all_color_settings();
    }

    pub fn get_color_settings_list(&self) -> Vec<&ColorSettingsFile> {
        let mut list: Vec<&ColorSettingsFile> = self.color_settings.values().collect();
        list.sort_by(|a, b| a.values.name().cmp(b.values.name()));
        list
    }

    fn load_color_settings_by_name(&mut self, name: &str) -> bool {
        let directory = self.color_settings_path();
        if !directory.join(format!("{name}.json")).exists() {
            return false;
        }
        let mut settings = new_color_settings(name, false);
        let _ = settings.load_from_file(Some(&directory));
        self.color_settings.insert(name.to_string(), settings);
        true
    }

    pub fn get_color_settings(&mut self, name: &str) -> &mut ColorSettingsFile {
        if self.color_settings.contains_key(name) {
            return self.color_settings.get_mut(name).expect("the key was found");
        }
        let lowered = name.to_lowercase();
        if let Some(key) = self.color_settings.iter().find(|(_, settings)| settings.values.name().to_lowercase() == lowered).map(|(key, _)| key.clone()) {
            return self.color_settings.get_mut(&key).expect("the key was found");
        }
        if name.is_empty() {
            return self.color_settings.get_mut(COLOR_BUILTIN_DEFAULT).expect("the built-in default theme exists");
        }
        if !self.load_color_settings_by_name(name) {
            let defaults = self.color_settings.get(COLOR_BUILTIN_DEFAULT).expect("the built-in default theme exists").values.clone();
            let mut copy = new_color_settings(name, false);
            copy.values = defaults;
            copy.values.read_only = false;
            copy.filename = COLOR_BUILTIN_DEFAULT.to_string();
            self.color_settings.insert(name.to_string(), copy);
        }
        self.color_settings.get_mut(name).expect("the theme was registered")
    }

    pub fn save_color_settings(&mut self, name: &str, namespace: &str) -> io::Result<bool> {
        let directory = self.color_settings_path();
        let Some(settings) = self.color_settings.get_mut(name) else {
            return Ok(false);
        };
        if settings.values.read_only || !settings.store() {
            return Ok(false);
        }
        let backup = settings.doc.get_json(namespace).cloned();
        let _ = settings.load_from_file(Some(&directory));
        if let Some(backup) = backup {
            if let (Some(target), Some(source)) = (super::json_settings::at_mut(&mut settings.doc.internals, namespace).and_then(|value| value.as_object_mut()), backup.as_object()) {
                for (key, value) in source {
                    target.insert(key.clone(), value.clone());
                }
            }
        }
        settings.load();
        fs::create_dir_all(&directory)?;
        Ok(settings.save_to_file(Some(&directory), true))
    }
}

pub const LIBRARY_VARIABLES: [&str; 16] = [
    "KICAD6_SYMBOL_DIR",
    "KICAD6_3DMODEL_DIR",
    "KICAD6_FOOTPRINT_DIR",
    "KICAD6_TEMPLATE_DIR",
    "KICAD7_SYMBOL_DIR",
    "KICAD7_3DMODEL_DIR",
    "KICAD7_FOOTPRINT_DIR",
    "KICAD7_TEMPLATE_DIR",
    "KICAD8_SYMBOL_DIR",
    "KICAD8_3DMODEL_DIR",
    "KICAD8_FOOTPRINT_DIR",
    "KICAD8_TEMPLATE_DIR",
    "KICAD_PTEMPLATES",
    "KISYS3DMOD",
    "KISYSMOD",
    "KICAD_SYMBOL_DIR",
];

#[derive(Debug, Default)]
pub struct Migrated {
    pub files: Vec<PathBuf>,
    pub unreadable: Vec<(PathBuf, io::Error)>,
}

pub fn migrated_files(source: &Path) -> Migrated {
    let mut migrated = Migrated::default();
    traverse_migration(source, Path::new(""), &mut migrated);
    migrated.files.sort();
    migrated
}

fn traverse_migration(source: &Path, relative: &Path, migrated: &mut Migrated) {
    let directory = source.join(relative);
    let entries = match fs::read_dir(&directory) {
        Ok(entries) => entries,
        Err(error) => return migrated.unreadable.push((relative.to_path_buf(), error)),
    };
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                migrated.unreadable.push((relative.to_path_buf(), error));
                continue;
            }
        };
        let name = entry.file_name();
        let path = entry.path();
        if path.is_dir() {
            if name == "colors" || name == "3d" {
                traverse_migration(source, &relative.join(&name), migrated);
            }
        } else if name != "installed_packages.json" && path.extension().is_none_or(|extension| extension != "hotkeys") {
            migrated.files.push(relative.join(name));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_settings_path_follows_the_platform() {
        let env = |name: &str| match name {
            "APPDATA" => Some("C:\\Users\\a\\AppData\\Roaming".to_string()),
            "HOME" => Some("/home/a".to_string()),
            "XDG_CONFIG_HOME" => Some("/xdg".to_string()),
            _ => None,
        };
        assert_eq!(settings_path(Platform::Windows, &env, true, true, false), PathBuf::from("C:\\Users\\a\\AppData\\Roaming").join("kelvin").join("10.0"));
        assert_eq!(settings_path(Platform::Unix, &env, true, true, false), PathBuf::from("/xdg/kelvin/10.0"));
        assert_eq!(settings_path(Platform::Mac, &env, false, true, false), PathBuf::from("/home/a/Library/Preferences/kelvin"));
        assert_eq!(settings_path(Platform::Mac, &env, true, true, true), std::env::temp_dir().join("kelvin-protected-settings/10.0"));
        assert_eq!(kicad_user_settings_path(Platform::Mac, &env), PathBuf::from("/home/a/Library/Preferences/kicad"));
        let override_env = |name: &str| if name == "KICAD_CONFIG_HOME" { Some("/cfg".to_string()) } else { env(name) };
        assert_eq!(calculate_user_settings_path(Platform::Unix, &override_env, true, true), PathBuf::from("/cfg/10.0"));
        assert_eq!(calculate_user_settings_path(Platform::Unix, &override_env, true, false), PathBuf::from("/xdg/kelvin/10.0"));
    }

    #[test]
    fn versions_compare_like_kicad() {
        assert_eq!(extract_version("9.0"), Some((9, 0)));
        assert_eq!(extract_version("9.0.1"), None);
        assert_eq!(compare_versions("9.0", "10.0"), -1);
        assert_eq!(compare_versions("10.0", "10.0"), 0);
        assert_eq!(compare_versions("10.1", "10.0"), 1);
        assert_eq!(compare_versions("x", "10.0"), -1);
    }
}
