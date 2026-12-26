// Port of KiCad 10.0.8 common/pgm_base.cpp.

use std::path::PathBuf;

use super::catalog::MsgCatalog;
use super::kelvin_messages::{ABOUT_KELVIN, about_kelvin};
use super::languages::{DEFAULT_LABEL, LANGUAGES_LIST, catalog_folders, language_by_label};
use crate::project::env_vars::stock_data_dir;

const DICTIONARY_NAME: &str = "kicad";
const ENGLISH_CANONICAL_NAME: &str = "en";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetLanguageError {
    NotInstalled,
}

impl std::fmt::Display for SetLanguageError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SetLanguageError::NotInstalled => write!(formatter, "The KiCad language file for this language is not installed."),
        }
    }
}

impl std::error::Error for SetLanguageError {}

#[derive(Debug, Clone, Default)]
pub struct Translations {
    catalog: Option<MsgCatalog>,
    language_label: String,
}

pub fn locale_data_path() -> Option<PathBuf> {
    let path = stock_data_dir()?.join("internat");
    path.is_dir().then_some(path)
}

#[cfg(windows)]
pub fn system_locale() -> Option<String> {
    let mut buffer = [0u16; 85];
    let length = unsafe { windows_sys::Win32::Globalization::GetUserDefaultLocaleName(buffer.as_mut_ptr(), buffer.len() as i32) };
    if length <= 1 {
        return None;
    }
    Some(String::from_utf16_lossy(&buffer[..length as usize - 1]).replace('-', "_"))
}

#[cfg(not(windows))]
pub fn system_locale() -> Option<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty())
        .map(|value| value.split(['.', '@']).next().unwrap_or_default().to_string())
}

fn load_catalog(roots: &[PathBuf], canonical_name: &str) -> Option<MsgCatalog> {
    let file_name = format!("{DICTIONARY_NAME}.mo");
    roots.iter().find_map(|root| {
        catalog_folders(canonical_name).into_iter().find_map(|folder| {
            [root.join(folder).join(&file_name), root.join(folder).join("LC_MESSAGES").join(&file_name)]
                .iter()
                .find_map(|path| MsgCatalog::from_bytes(&std::fs::read(path).ok()?).ok())
        })
    })
}

fn canonical_name_of_locale(locale: &str) -> Option<String> {
    let language = locale.split('_').next().unwrap_or_default();
    LANGUAGES_LIST
        .iter()
        .map(|description| description.canonical_name)
        .find(|name| !name.is_empty() && *name == locale)
        .or_else(|| LANGUAGES_LIST.iter().map(|description| description.canonical_name).find(|name| !name.is_empty() && name.split('_').next() == Some(language)))
        .map(str::to_string)
}

impl Translations {
    pub fn english() -> Translations {
        Translations { catalog: None, language_label: DEFAULT_LABEL.to_string() }
    }

    pub fn language_label(&self) -> &str {
        &self.language_label
    }

    pub fn set_language(&mut self, label: &str, locale_roots: &[PathBuf], system_locale: Option<&str>) -> Result<(), SetLanguageError> {
        let description = language_by_label(label).filter(|description| !description.canonical_name.is_empty());
        let canonical_name = match description {
            Some(description) => Some(description.canonical_name.to_string()),
            None => system_locale.and_then(canonical_name_of_locale),
        };
        self.language_label = description.map_or(DEFAULT_LABEL, |description| description.label).to_string();
        self.catalog = canonical_name.as_deref().and_then(|name| load_catalog(locale_roots, name));
        if let Some(catalog) = &mut self.catalog
            && let Some(translation) = canonical_name.as_deref().and_then(about_kelvin)
        {
            catalog.insert(ABOUT_KELVIN, translation);
        }
        if self.catalog.is_none() && canonical_name.as_deref().is_some_and(|name| name != ENGLISH_CANONICAL_NAME) {
            return Err(SetLanguageError::NotInstalled);
        }
        Ok(())
    }

    pub fn gettext<'a>(&'a self, message: &'a str) -> &'a str {
        self.catalog.as_ref().and_then(|catalog| catalog.get(message)).unwrap_or(message)
    }
}
