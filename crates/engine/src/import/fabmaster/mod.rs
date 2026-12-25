// Port of KiCad 10.0.8 pcbnew/pcb_io/fabmaster/pcb_io_fabmaster.cpp.

mod board;
mod footprints;
mod graphics;
mod layers;
mod model;
mod read;
mod sections;

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

use crate::io_error::IoError;
use crate::import::common::wx_log::WxLog;
use crate::pcb::board::Board;

use model::{contains, Fabmaster};

const KEYWORDS: [&str; 11] =
    ["REFDES", "COMPCLASS", "NETNAME", "SUBCLASS", "GRAPHICDATANAME", "SYMNAME", "PINNAME", "VIAX", "PADSHAPENAME", "PADNAME", "LAYERSORT"];

pub fn can_read_board(path: &Path) -> bool {
    let extension = path.extension().and_then(|extension| extension.to_str()).unwrap_or_default();
    if !["txt", "fab"].iter().any(|known| extension.eq_ignore_ascii_case(known)) {
        return false;
    }
    let Ok(file) = File::open(path) else { return false };
    for line in BufReader::new(file).split(b'\n').take(100) {
        let Ok(line) = line else { break };
        if line.iter().filter(|&&byte| byte == b'!').count() < 2 {
            continue;
        }
        let upper = line.to_ascii_uppercase();
        if KEYWORDS.iter().any(|keyword| contains(&upper, keyword.as_bytes())) {
            return true;
        }
    }
    false
}

pub fn load_board(path: &Path, log: &mut WxLog) -> Result<Board, IoError> {
    let mut board = Board::default();
    board.file_name = path.to_string_lossy().into_owned();
    let mut fabmaster = Fabmaster::new();
    if !fabmaster.read(path) {
        return Err(IoError::new(format!("Could not read file {}", path.to_string_lossy())));
    }
    let processed = fabmaster.process();
    if processed.is_ok() {
        fabmaster.load_board(&mut board);
    }
    log.lines.append(&mut fabmaster.log.lines);
    processed.map(|()| board)
}
