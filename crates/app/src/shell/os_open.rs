use std::path::{Path, PathBuf};

use rune::Tx;

use super::State;
use crate::shell::feedback::Kind;

pub(crate) fn toast_no_project(s: &mut State, folder: &Path) {
    let name = folder.file_name().map_or_else(|| folder.display().to_string(), |name| name.to_string_lossy().into_owned());
    s.say(Kind::Refusal { near: None }, format!("No project in {name}"), "This folder has no .kicad_pro file. Open a project with Open Project.");
}

pub fn open_from_os(s: &mut State, path: &Path, _tx: &mut Tx) {
    match classify(path) {
        OsOpen::Open(file) => {
            super::bots::leave(s);
            crate::project_manager::open(s, &file, false);
        }
        OsOpen::NoProject(ref folder) => toast_no_project(s, folder),
        OsOpen::CannotOpen => {
            let name = path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned());
            s.say(Kind::Refusal { near: None }, format!("Kelvin cannot open {name}"), "Kelvin opens KiCad and Altium projects, boards and schematics. Open a project with Open Project.");
        }
    }
}

pub fn reopened(s: &mut State, has_visible_windows: bool, _tx: &mut Tx) -> bool {
    if !has_visible_windows {
        crate::project_manager::start(s);
    }
    false
}

pub(crate) fn accepts_drop(path: &Path) -> bool {
    const DROPPED: [&str; 14] = ["pcbdoc", "schdoc", "prjpcb", "zip", "svg", "dxf", "kicad_pcb", "kicad_sch", "png", "jpg", "jpeg", "kicad_mod", "kicad_sym", "kicad_pro"];
    path.is_dir() || path.extension().and_then(|extension| extension.to_str()).is_some_and(|extension| DROPPED.iter().any(|known| known.eq_ignore_ascii_case(extension)))
}

pub(crate) fn is_altium(path: &Path) -> bool {
    path.extension().and_then(|extension| extension.to_str()).is_some_and(|extension| ["pcbdoc", "schdoc", "prjpcb"].iter().any(|known| known.eq_ignore_ascii_case(extension)))
}

#[derive(Debug, PartialEq)]
pub(crate) enum OsOpen {
    Open(PathBuf),
    NoProject(PathBuf),
    CannotOpen,
}

pub(crate) fn classify(path: &Path) -> OsOpen {
    if path.is_dir() {
        return match super::open::project_file(path) {
            Ok(file) => OsOpen::Open(file),
            Err(_) => OsOpen::NoProject(path.to_path_buf()),
        };
    }
    let extension = path.extension().and_then(|extension| extension.to_str()).map(|extension| extension.to_ascii_lowercase());
    match extension.as_deref() {
        Some("kelvin-assembly" | "kicad_pro" | "kicad_pcb" | "kicad_sch") => OsOpen::Open(path.to_path_buf()),
        _ if is_altium(path) => OsOpen::Open(path.to_path_buf()),
        _ => OsOpen::CannotOpen,
    }
}
