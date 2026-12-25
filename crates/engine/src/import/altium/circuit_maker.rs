// Port of KiCad 10.0.8 pcbnew/pcb_io/altium/pcb_io_altium_circuit_maker.cpp.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::io_error::IoError;
use crate::import::common::wx_log::WxLog;
use crate::pcb::board::Board;

use crate::import::common::layer_mapping::LayerMapping;

use super::designer::{can_read_board_with, load_board_for_job_with};
use super::pcb::AltiumPcbDir;

pub fn mapping() -> BTreeMap<AltiumPcbDir, &'static str> {
    BTreeMap::from([
        (AltiumPcbDir::FileHeader, "FileHeader"),
        (AltiumPcbDir::Arcs6, "1CEEB63FB33847F8AFC4485F64735E"),
        (AltiumPcbDir::Board6, "96B09F5C6CEE434FBCE0DEB3E88E70"),
        (AltiumPcbDir::BoardRegions, "E3A544335C30403A991912052C936F"),
        (AltiumPcbDir::Classes6, "4F71DD45B09143988210841EA1C28D"),
        (AltiumPcbDir::Components6, "F9D060ACC7DD4A85BC73CB785BAC81"),
        (AltiumPcbDir::ComponentBodies6, "44D9487C98CE4F0EB46AB6E9CDAF40"),
        (AltiumPcbDir::Dimensions6, "068B9422DBB241258BA2DE9A6BA1A6"),
        (AltiumPcbDir::Fills6, "6FFE038462A940E9B422EFC8F5D85E"),
        (AltiumPcbDir::Models, "0DB009C021D946C88F1B3A32DAE94B"),
        (AltiumPcbDir::Nets6, "35D7CF51BB9B4875B3A138B32D80DC"),
        (AltiumPcbDir::Pads6, "4F501041A9BC4A06BDBDAB67D3820E"),
        (AltiumPcbDir::Polygons6, "A1931C8B0B084A61AA45146575FDD3"),
        (AltiumPcbDir::Regions6, "F513A5885418472886D3EF18A09E46"),
        (AltiumPcbDir::Rules6, "C27718A40C94421388FAE5BD7785D7"),
        (AltiumPcbDir::ShapeBasedRegions6, "BDAA2C70289849078C8EBEEC7F0848"),
        (AltiumPcbDir::Texts6, "A34BC67C2A5F408D8F377378C5C5E2"),
        (AltiumPcbDir::Tracks6, "412A754DBB864645BF01CD6A80C358"),
        (AltiumPcbDir::Vias6, "C87A685A0EFA4A90BEEFD666198B56"),
        (AltiumPcbDir::WideStrings6, "C1C6540EA23C48D3BF8F9A4ABB9D6D"),
    ])
}

pub fn can_read_board(path: &Path) -> bool {
    can_read_board_with(path, "CMPcbDoc")
}

pub fn load_board_for_job(path: &Path, log: &mut WxLog) -> Result<Board, IoError> {
    load_board_for_job_with(path, log, &mapping(), false, &[], &mut LayerMapping::default())
}

pub fn load_board_in_project(path: &Path, schematics: &[PathBuf], log: &mut WxLog, layer_mapping: &mut LayerMapping) -> Result<Board, IoError> {
    load_board_for_job_with(path, log, &mapping(), false, schematics, layer_mapping)
}
