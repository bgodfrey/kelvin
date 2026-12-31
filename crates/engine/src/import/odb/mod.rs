mod board;
mod files;
mod layers;
mod pads;
mod records;
mod symbols;

use std::path::{Path, PathBuf};

use crate::import::common::wx_log::WxLog;
use crate::io_error::IoError;
use crate::pcb::board::Board;

use files::{MOST_BYTES, Package};

pub fn can_read_board(path: &Path) -> bool {
    Package::open(path, MOST_BYTES).is_some()
}

pub fn matrix_file(folder: &Path) -> Option<PathBuf> {
    ["matrix", "matrix.Z"].map(|name| folder.join("matrix").join(name)).into_iter().find(|file| folder.is_dir() && file.is_file())
}

pub fn load_board(path: &Path, log: &mut WxLog) -> Result<Board, IoError> {
    let package = Package::open(path, MOST_BYTES).ok_or_else(|| IoError::new(format!("'{}' is not an ODB++ package that Kelvin can read.", path.display())))?;
    let board = board::load_board(&package, log);
    if package.too_large() {
        return Err(IoError::new(format!("'{}' holds more than {} GB of data, which is past what an ODB++ package may hold.", path.display(), MOST_BYTES >> 30)));
    }
    board
}
