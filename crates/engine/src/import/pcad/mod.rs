// Port of KiCad 10.0.8 pcbnew/pcb_io/pcad/pcb_io_pcad.cpp: the P-CAD 200x ASCII board importer.

pub(crate) mod common;
mod footprint;
mod items;
mod nets;
mod pad;
mod pcb;
mod xnode;

use std::fs;
use std::path::Path;

use crate::io_error::IoError;
use crate::import::common::wx_log::WxLog;
use crate::pcb::board::Board;

pub fn can_read_board(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pcb")) && fs::read(path).is_ok_and(|bytes| bytes.starts_with(b"ACCEL_ASCII"))
}

pub fn load_board_file(path: &Path, _log: &mut WxLog) -> Result<Board, IoError> {
    let bytes = fs::read(path).map_err(|_| IoError::new(format!("Unable to open file: {}", path.display())))?;
    load_board(&bytes)
}

pub fn load_board(bytes: &[u8]) -> Result<Board, IoError> {
    let doc = xnode::XDoc::load(bytes)?;
    let mut board = Board::default();
    let mut pcb = pcb::PcadPcb::new();
    pcb.parse_board(&doc, &board)?;
    pcb.add_to_board(&mut board);
    Ok(board)
}
