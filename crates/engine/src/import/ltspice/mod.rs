// Port of KiCad 10.0.8 eeschema/sch_io/ltspice/sch_io_ltspice.cpp: LoadSchematicFile, which finds the LTspice library
// folder and builds the sheet hierarchy of an LTspice schematic.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use crate::import::common::imported_schematic::imported_schematic;
use crate::sch::hierarchy::Schematic;
use crate::sch::screen::Screen;

mod asc_parser;
mod model;
mod sch_parser;
mod schematic;
mod sym_fields;
mod text_util;
#[cfg(test)]
mod tests;

use schematic::LtspiceSchematic;

pub struct LoadedLtspice {
    pub schematic: Schematic,
    pub reports: Vec<String>,
}

pub fn can_read_schematic_file(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("asc"))
}

fn local_data_path() -> Option<PathBuf> {
    if let Some(dir) = env::var_os("LOCALAPPDATA") {
        return Some(PathBuf::from(dir));
    }
    if let Some(dir) = env::var_os("XDG_DATA_HOME") {
        return Some(PathBuf::from(dir));
    }
    env::var_os("HOME").map(|home| PathBuf::from(home).join(".local").join("share"))
}

fn documents_path() -> Option<PathBuf> {
    env::var_os("USERPROFILE").or_else(|| env::var_os("HOME")).map(|home| PathBuf::from(home).join("Documents"))
}

fn user_data_parent_path() -> Option<PathBuf> {
    if cfg!(windows) {
        return env::var_os("APPDATA").map(PathBuf::from);
    }
    if cfg!(target_os = "macos") {
        return env::var_os("HOME").map(|home| PathBuf::from(home).join("Library").join("Application Support"));
    }
    local_data_path()
}

pub fn find_data_dir(schematic: &Path) -> (PathBuf, Option<String>) {
    let mac_app = cfg!(target_os = "macos").then(|| PathBuf::from("/Applications/LTspice.app/Contents/SharedSupport/ltspice/support/ltspice/drive_c/users/crossover/AppData/Local/LTspice/lib"));
    find_data_dir_in(schematic, local_data_path(), user_data_parent_path(), mac_app, documents_path())
}

fn find_data_dir_in(schematic: &Path, local_data: Option<PathBuf>, user_data_parent: Option<PathBuf>, mac_app: Option<PathBuf>, documents: Option<PathBuf>) -> (PathBuf, Option<String>) {
    let mut data_dir = local_data.unwrap_or_default().join("LTspice").join("lib");
    if !data_dir.is_dir() {
        data_dir = user_data_parent.unwrap_or_default().join("LTspice").join("lib");
    }
    if let Some(mac_app) = mac_app.filter(|_| !data_dir.is_dir()) {
        data_dir = mac_app;
    }
    if !data_dir.is_dir() && let Some(documents) = documents {
        let mut candidates: Vec<PathBuf> = fs::read_dir(documents)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.path().is_dir() && entry.file_name().to_string_lossy().to_lowercase().starts_with("ltspice"))
            .map(|entry| entry.path())
            .collect();
        candidates.sort();
        for candidate in candidates {
            data_dir = candidate.join("lib");
            if data_dir.is_dir() {
                break;
            }
        }
    }
    if data_dir.is_dir() {
        return (data_dir, None);
    }
    let local_lib = schematic.parent().unwrap_or(Path::new("")).join("lib");
    if local_lib.is_dir() {
        return (local_lib, None);
    }
    let warning = format!("Unable to find LTspice symbols.
Install LTspice or put its library files into {}", local_lib.display());
    (data_dir, Some(warning))
}

pub fn load_schematic_file(path: &Path, project_dir: &Path, project_name: &str) -> LoadedLtspice {
    let (data_dir, warning) = find_data_dir(path);
    let mut loaded = load_with_data_dir(path, project_dir, project_name, data_dir);
    if let Some(warning) = warning {
        loaded.reports.insert(0, warning);
    }
    loaded
}

pub fn load_with_data_dir(path: &Path, project_dir: &Path, project_name: &str, data_dir: PathBuf) -> LoadedLtspice {
    let mut root = Screen::new();
    root.root_page = Some("1".to_string());
    let root_uuid = root.uuid;
    let root_file = project_dir.join(format!("{project_name}.kicad_sch"));
    let mut lt = LtspiceSchematic::new(data_dir);
    let mut reports = Vec::new();
    let (mut screens, sheet_screens) = match lt.load(root.clone(), path, project_dir, project_name) {
        Ok(loaded) => (loaded.screens, loaded.sheet_screens),
        Err(error) => {
            reports.push(error.into());
            (vec![crate::sch::hierarchy::LoadedScreen { file: root_file.clone(), screen: root.into() }], vec![Vec::new()])
        }
    };
    reports.splice(0..0, lt.reports);
    screens[0].file = root_file;
    let mut schematic = imported_schematic(screens, sheet_screens, root_uuid, project_name);
    schematic.refresh_hierarchy();
    LoadedLtspice { schematic, reports }
}
