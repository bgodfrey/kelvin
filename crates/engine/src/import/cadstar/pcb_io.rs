// Port of KiCad 10.0.8 pcbnew/pcb_io/cadstar/pcb_io_cadstar_archive.cpp.

use std::path::Path;

use crate::io_error::IoError;
use crate::import::common::layer_mapping::LayerMapping;
use crate::import::common::render_cache::fill_render_caches;
use crate::import::common::wx_log::WxLog;
use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;

use super::archive::{wx_log_lines, Result};
use super::pcb_loader::CadstarPcbArchiveLoader;
use super::pcb_parser::CadstarPcbArchive;

pub const FORMAT_NAME: &str = "CADSTAR PCB Archive";

fn check_board_header(bytes: &[u8]) -> bool {
    let text = String::from_utf8_lossy(bytes);
    let mut lines = text.split('\n').map(|line| line.strip_suffix('\r').unwrap_or(line));
    let mut line = lines.next().unwrap_or_default().to_string();
    while line.is_empty() {
        match lines.next() {
            Some(next) => line = next.trim_start().to_string(),
            None => break,
        }
    }
    line.starts_with("(CADSTARPCB")
}

pub fn can_read_board(path: &Path) -> bool {
    let extension_ok = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("cpa"));
    extension_ok && std::fs::read(path).is_ok_and(|bytes| check_board_header(&bytes))
}

pub fn load_board(path: &Path, wx_log: &mut WxLog) -> std::result::Result<Board, IoError> {
    load_board_mapped(path, wx_log, &mut LayerMapping::default())
}

pub fn load_board_mapped(path: &Path, wx_log: &mut WxLog, layer_mapping: &mut LayerMapping) -> std::result::Result<Board, IoError> {
    let bytes = std::fs::read(path).map_err(|e| IoError::new(format!("Failed to open file '{}': {e}", path.display())))?;
    let mut archive = CadstarPcbArchive::parse(&bytes, false)?;
    let mut loader = CadstarPcbArchiveLoader::new(&mut archive, std::mem::take(layer_mapping), true);
    let loaded = loader.load();
    *layer_mapping = std::mem::take(&mut loader.layer_mapping);
    wx_log_lines(&loader.context.log, wx_log);
    loaded?;
    let mut board = std::mem::take(&mut loader.board);
    board.legacy.loaded_net_settings = Some(loader.net_settings.loaded());
    board.legacy.design_settings_loaded = true;
    fill_render_caches(&mut board);
    Ok(board)
}

pub fn load_library(path: &Path, wx_log: &mut WxLog) -> Result<Vec<Footprint>> {
    let bytes = std::fs::read(path).map_err(|e| IoError::new(format!("Failed to open file '{}': {e}", path.display())))?;
    let mut archive = CadstarPcbArchive::parse(&bytes, true)?;
    let mut loader = CadstarPcbArchiveLoader::new(&mut archive, LayerMapping::default(), false);
    let loaded = loader.load_library();
    wx_log_lines(&loader.context.log, wx_log);
    let mut footprints = loaded?;
    footprints.sort_by(|a, b| a.fpid.item.cmp(&b.fpid.item));
    footprints.dedup_by(|a, b| a.fpid.item == b.fpid.item);
    Ok(footprints)
}
