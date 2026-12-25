// Port of KiCad 10.0.8 pcbnew/pcb_io/allegro/pcb_io_allegro.cpp.

mod block_types;
mod blocks;
mod blocks_wide;
mod builder;
mod db;
mod footprints;
mod header;
mod layers;
mod net_classes;
mod pads;
mod shapes;
mod stream;
mod structs;
mod tracks;
mod walker;
mod zones;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use crate::io_error::IoError;
use crate::import::common::layer_mapping::LayerMapping;
use crate::import::common::wx_log::WxLog;
use crate::pcb::board::Board;
use crate::pcb::net_settings::NetSettings;

use builder::Builder;

fn has_binary_header(data: &[u8], header: &[u8], offset: usize) -> bool {
    data.get(offset..offset + header.len()) == Some(header)
}

pub fn can_read_board(path: &Path) -> bool {
    let extension = path.extension().and_then(|extension| extension.to_str()).unwrap_or_default();
    if !extension.eq_ignore_ascii_case("brd") {
        return false;
    }
    let Ok(data) = fs::read(path) else { return false };
    if has_binary_header(&data, b"all", 0xF8) {
        return true;
    }
    [0x13, 0x14, 0x15, 0x16].iter().any(|major| has_binary_header(&data, &[*major, 0x00], 2))
}

pub fn load_board_with_net_settings(data: &[u8], board: &mut Board, log: &mut WxLog) -> Result<NetSettings, IoError> {
    load_board_with_layer_mapping(data, board, log, &mut LayerMapping::default())
}

pub fn load_board_with_layer_mapping(data: &[u8], board: &mut Board, log: &mut WxLog, layer_mapping: &mut LayerMapping) -> Result<NetSettings, IoError> {
    let raw = db::parse(data)?;
    let mut net_settings = NetSettings::default();
    let mut builder = Builder::new(&raw, board, log)?;
    builder.layers.layer_mapping = std::mem::take(layer_mapping);
    builder.cache_font_defs();
    builder.setup_layers();
    *layer_mapping = std::mem::take(&mut builder.layers.layer_mapping);
    builder.create_nets();
    builder.create_tracks();
    builder.create_board_shapes();
    builder.create_board_text();
    builder.create_zones();
    builder.create_tables();
    builder.apply_zone_fills();
    let mut net_classes = BTreeMap::new();
    builder.apply_constraint_sets(&mut net_settings, &mut net_classes)?;
    builder.apply_net_constraints(&mut net_settings, &mut net_classes)?;
    builder.apply_match_groups(&mut net_settings, &mut net_classes);
    builder.create_footprints()?;
    builder.enable_pad_teardrops();
    board.legacy.design_settings_loaded = true;
    board.legacy.loaded_net_settings = Some(net_settings.loaded());
    Ok(net_settings)
}

pub fn load_board_file(path: &Path, log: &mut WxLog) -> Result<Board, IoError> {
    load_board_file_mapped(path, log, &mut LayerMapping::default())
}

pub fn load_board_file_mapped(path: &Path, log: &mut WxLog, layer_mapping: &mut LayerMapping) -> Result<Board, IoError> {
    let data = fs::read(path)?;
    if data.is_empty() {
        return Err(IoError::new(format!("File is empty: {}", path.to_string_lossy())));
    }
    let mut board = Board::default();
    board.file_name = path.to_string_lossy().into_owned();
    load_board_with_layer_mapping(&data, &mut board, log, layer_mapping)?;
    Ok(board)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_registry;
