// Port of KiCad 10.0.8 pcbnew/pcb_io/geda/pcb_io_geda.cpp: the board importer of gEDA and Lepton EDA PCB files.

mod board;
mod library;
mod parameters;
#[cfg(test)]
mod tests;

use std::fs;
use std::path::Path;

use crate::io_error::IoError;
use crate::import::common::wx_log::WxLog;
use crate::import::geda::wx::TextFile;
use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;

pub use library::{can_read_library, delete_library, footprint_delete, footprint_enumerate, footprint_load};

const SCANNED_LINES: usize = 20;

pub fn can_read_board(path: &Path) -> bool {
    if !path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("pcb")) {
        return false;
    }
    let Ok(bytes) = fs::read(path) else { return false };
    TextFile::from_bytes(&bytes).lines.iter().take(SCANNED_LINES).any(|line| line.contains("PCB[") || line.contains("PCB("))
}

pub struct LoadedGedaBoard {
    pub board: Board,
    pub cached_footprints: Vec<Footprint>,
}

pub fn load_board_with_cache(path: &Path) -> Result<LoadedGedaBoard, IoError> {
    let bytes = fs::read(path).map_err(|_| IoError::new(format!("Unable to open filename '{}' for reading", path.display())))?;
    let board = board::load_board(&bytes)?;
    let cached_footprints = board.footprints.iter().map(|footprint| Footprint::clone(footprint)).collect();
    Ok(LoadedGedaBoard { board, cached_footprints })
}

pub fn load_board_file(path: &Path, _log: &mut WxLog) -> Result<Board, IoError> {
    load_board_with_cache(path).map(|loaded| loaded.board)
}
