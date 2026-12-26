// Port of KiCad 10.0.8 common/pgm_base.cpp.

mod catalog;
mod kelvin_messages;
mod languages;
mod translations;

#[cfg(test)]
mod tests;

pub use catalog::{CatalogError, MsgCatalog};
pub use kelvin_messages::ABOUT_KELVIN;
pub use languages::{DEFAULT_LABEL, LANGUAGES_LIST, LanguageDescription, language_by_label};
pub use translations::{SetLanguageError, Translations, locale_data_path, system_locale};
