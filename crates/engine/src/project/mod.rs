pub mod advanced_config;
pub mod advanced_entries;
pub mod archiver;
pub mod backup;
pub mod carry_over;
pub mod create;
pub mod drawing_sheet;
pub mod embedded_sheet;
pub mod env_paths;
pub mod env_vars;
pub mod first_save;
pub mod history;
pub mod json;
pub mod layer_pairs;
pub mod viewports_3d;
pub mod library_table;
pub mod local_settings;
pub mod lockfile;
mod open;
pub mod paths;
pub mod pcm;
pub mod pcm_data;
pub mod pcm_libraries;
pub mod platform;
pub mod project_file;
pub mod start_wizard;
pub mod template;
pub mod tree;
pub mod wx_file_config;
pub mod zip;
#[cfg(test)]
mod carry_over_tests;
#[cfg(test)]
mod lock_race_tests;
#[cfg(test)]
mod manager_tests;
#[cfg(test)]
mod pcm_tests;
#[cfg(test)]
mod pcm_libraries_tests;
#[cfg(test)]
mod start_wizard_tests;

pub use open::{EMBED_PREFIX, LibraryScope, LoadedTable, Project, ProjectError, ResolvedLibrary, protect_user_settings, read_drawing_sheet, user_settings_dir, user_settings_protected};
#[cfg(test)]
mod open_tests;
