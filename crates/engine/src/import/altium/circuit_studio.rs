// Port of KiCad 10.0.8 pcbnew/pcb_io/altium/pcb_io_altium_circuit_studio.cpp.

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
        (AltiumPcbDir::Arcs6, "00C595EB90524FFC8C3BD9670020A2"),
        (AltiumPcbDir::Board6, "88857D7F1DF64F7BBB61848C965636"),
        (AltiumPcbDir::BoardRegions, "8957CF30F167408D9D263D23FE7C89"),
        (AltiumPcbDir::Classes6, "847EFBF87A5149B1AA326A52AD6357"),
        (AltiumPcbDir::Components6, "465416896A15486999A39C643935D2"),
        (AltiumPcbDir::ComponentBodies6, "1849D9B5512D452A93EABF4E40B122"),
        (AltiumPcbDir::Dimensions6, "16C81DBC13C447FF8B42A426677F3C"),
        (AltiumPcbDir::Fills6, "4E83BDC3253747F08E9006D7F57020"),
        (AltiumPcbDir::Models, "C0F7599ECC6A4D648DF5BB557679AF"),
        (AltiumPcbDir::Nets6, "D95A0DA2FE9047779A5194C127F30B"),
        (AltiumPcbDir::Pads6, "47D69BC5107A4B8DB8DAA23E39C238"),
        (AltiumPcbDir::Polygons6, "D7038392280E4E229B9D9B5426B295"),
        (AltiumPcbDir::Regions6, "FFDDC21382BB42FE8A7D0C328D272C"),
        (AltiumPcbDir::Rules6, "48B2FA96DB7546818752B34373D6C6"),
        (AltiumPcbDir::ShapeBasedRegions6, "D5F54B536E124FB89E2D51B1121508"),
        (AltiumPcbDir::Texts6, "349ABBB211DB4F5B8AE41B1B49555A"),
        (AltiumPcbDir::Tracks6, "530C20C225354B858B2578CAB8C08D"),
        (AltiumPcbDir::Vias6, "CA5F5989BCDB404DA70A9D1D3D5758"),
        (AltiumPcbDir::WideStrings6, "87FBF0C5BC194B909FF42199450A76"),
    ])
}

pub fn can_read_board(path: &Path) -> bool {
    can_read_board_with(path, "CSPcbDoc")
}

pub fn load_board_for_job(path: &Path, log: &mut WxLog) -> Result<Board, IoError> {
    load_board_for_job_with(path, log, &mapping(), false, &[], &mut LayerMapping::default())
}

pub fn load_board_in_project(path: &Path, schematics: &[PathBuf], log: &mut WxLog, layer_mapping: &mut LayerMapping) -> Result<Board, IoError> {
    load_board_for_job_with(path, log, &mapping(), false, schematics, layer_mapping)
}
