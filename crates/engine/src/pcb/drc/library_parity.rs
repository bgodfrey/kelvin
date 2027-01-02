// Port of KiCad 10.0.8 pcbnew/drc/drc_test_provider_library_parity.cpp (Run), with the footprint library adapter
// of common/libraries/library_manager.cpp as `JobExportDrc` leaves it after `AsyncLoad` and `BlockUntilLoaded`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::font::strings::unescape_string;
use crate::project::env_vars::Environment;
use crate::project::user_settings_dir;

use crate::library::footprint::{load_foreign, load_foreign_set, read_footprint, row_plugin};
use crate::library::tables::{add_common_settings, configured_rows};
use crate::library::{LibraryKind, LibraryRow};

use super::super::expr::item::ItemId;
use super::super::footprint::Footprint;
use super::super::layer::UNDEFINED_LAYER;
use super::code::DrcCode;
use super::footprint_needs_update::footprint_needs_update;
use super::provider::DrcRun;

#[derive(Debug, Clone, Default)]
pub struct FootprintLibraries {
    rows: Vec<LibraryRow>,
}

impl FootprintLibraries {
    pub fn load(project_dir: &Path) -> FootprintLibraries {
        FootprintLibraries::with_settings(project_dir, user_settings_dir().as_deref())
    }

    pub fn with_settings(project_dir: &Path, settings_dir: Option<&Path>) -> FootprintLibraries {
        let mut environment = Environment::from_process();
        add_common_settings(&mut environment, settings_dir);
        let display = project_dir.to_string_lossy();
        environment.set("KIPRJMOD", &if cfg!(windows) { display.replace('/', "\\") } else { display.into_owned() });
        FootprintLibraries { rows: configured_rows(LibraryKind::Footprint, settings_dir, Some(project_dir), &environment) }
    }

    pub fn lookup(&self, nickname: &str) -> Lookup {
        match self.rows.iter().find(|row| row.nickname == nickname) {
            None => Lookup::NoRow,
            Some(row) if row.disabled => Lookup::NotEnabled,
            Some(row) if row.library_type == "KiCad" && row.path.is_dir() => Lookup::Loaded(row.path.clone()),
            Some(row) if row.library_type != "KiCad" && row.path.is_file() && row_plugin(row).is_ok() => Lookup::Foreign(row.clone()),
            Some(_) => Lookup::NotEnabled,
        }
    }
}

pub enum Lookup {
    NoRow,
    NotEnabled,
    Loaded(PathBuf),
    Foreign(LibraryRow),
}

impl Lookup {
    pub(super) fn footprint(&self, nickname: &str, name: &str) -> Option<Footprint> {
        match self {
            Lookup::NoRow | Lookup::NotEnabled => None,
            Lookup::Loaded(dir) => read_footprint(nickname, name, &dir.join(format!("{name}.kicad_mod"))).ok(),
            Lookup::Foreign(row) => load_foreign(row, name).ok(),
        }
    }
}

pub fn run(run: &mut DrcRun) -> bool {
    let libraries = &run.state.footprint_libraries;
    let board = run.board.board;
    let mut lookups: HashMap<String, Lookup> = HashMap::new();
    let mut cache: HashMap<(String, String), Option<Footprint>> = HashMap::new();
    for (index, footprint) in board.footprints.iter().enumerate() {
        if run.is_error_limit_exceeded(DrcCode::LibFootprintIssues) && run.is_error_limit_exceeded(DrcCode::LibFootprintMismatch) {
            return true;
        }
        if !run.report_progress_every(index, board.footprints.len(), 250) {
            return false;
        }
        let lib_name = &footprint.fpid.library;
        let fp_name = &footprint.fpid.item;
        if lib_name.is_empty() {
            continue;
        }
        let lookup = lookups.entry(lib_name.clone()).or_insert_with(|| {
            let lookup = libraries.lookup(lib_name);
            if let Lookup::Foreign(row) = &lookup {
                let names = board.footprints.iter().filter(|other| other.fpid.library == *lib_name).map(|other| other.fpid.item.clone()).collect();
                let mut loaded = load_foreign_set(row, &names);
                cache.extend(names.into_iter().map(|name| ((lib_name.clone(), name.clone()), loaded.remove(&name))));
            }
            lookup
        });
        let (code, message) = match lookup {
            Lookup::NoRow => (
                DrcCode::LibFootprintIssues,
                format!("The current configuration does not include the footprint library '{}'", unescape_string(lib_name)),
            ),
            Lookup::NotEnabled => (
                DrcCode::LibFootprintIssues,
                format!("The footprint library '{}' is not enabled in the current configuration", unescape_string(lib_name)),
            ),
            found @ (Lookup::Loaded(_) | Lookup::Foreign(_)) => {
                let library = cache.entry((lib_name.clone(), fp_name.clone())).or_insert_with(|| found.footprint(lib_name, fp_name));
                match library {
                    None => (DrcCode::LibFootprintIssues, format!("Footprint '{fp_name}' not found in library '{lib_name}'")),
                    Some(library) => {
                        if run.is_error_limit_exceeded(DrcCode::LibFootprintMismatch) || footprint_needs_update(board, footprint, library, run.board.design.max_error) != Some(true) {
                            continue;
                        }
                        (DrcCode::LibFootprintMismatch, format!("Footprint '{fp_name}' does not match copy in library '{lib_name}'"))
                    }
                }
            }
        };
        let item = ItemId::Footprint(index as u32);
        let mut violation = run.item(code, &[item], run.board.footprint_center(index), UNDEFINED_LAYER);
        violation.message = message;
        run.report_violation(violation);
    }
    true
}
