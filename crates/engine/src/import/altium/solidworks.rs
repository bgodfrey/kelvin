// Port of KiCad 10.0.8 pcbnew/pcb_io/altium/pcb_io_solidworks.cpp.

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
        (AltiumPcbDir::Arcs6, "D2864697BB2D411B857EBD69D74447"),
        (AltiumPcbDir::Board6, "21CE7E3D9BFF41679BACA1184CAF54"),
        (AltiumPcbDir::BoardRegions, "67075A4119214CE4AB174F9B1A9A41"),
        (AltiumPcbDir::Classes6, "1122D4F14A924F9CA5C2060AF370E0"),
        (AltiumPcbDir::Components6, "208CAE8E44BD43D5B3CCA426D9331B"),
        (AltiumPcbDir::ComponentBodies6, "6DDF94E6CB364893BED31C189F9AF3"),
        (AltiumPcbDir::Dimensions6, "6148AE8C77B042798B46830E96BB24"),
        (AltiumPcbDir::Fills6, "5944DE0E258C41E2B0B382AC964048"),
        (AltiumPcbDir::Models, "874F98A7E25A48EDAD394EB891E503"),
        (AltiumPcbDir::Nets6, "0201837ACD434D55B34BBC68B75BAB"),
        (AltiumPcbDir::Pads6, "E4D0C33E25824886ABC7FEEAE7B521"),
        (AltiumPcbDir::Polygons6, "7ABD4252549749DD8DB16804819AC3"),
        (AltiumPcbDir::Regions6, "6B3892541AB94CD999291D590B5C86"),
        (AltiumPcbDir::Rules6, "7009830ADF65423FA6CCB73A77E710"),
        (AltiumPcbDir::ShapeBasedRegions6, "91241C66300E4490965070BA56F6F7"),
        (AltiumPcbDir::Texts6, "4AF3D139533041489C2A57BBF9890D"),
        (AltiumPcbDir::Tracks6, "5D0C6E18E16A4BBFAA256C24B79EAE"),
        (AltiumPcbDir::Vias6, "2AF5387F097242D3A1095B6FAC3397"),
        (AltiumPcbDir::WideStrings6, "9B378679AF85466C8673A41EE46393"),
    ])
}

pub fn can_read_board(path: &Path) -> bool {
    can_read_board_with(path, "SWPcbDoc")
}

pub fn load_board_for_job(path: &Path, log: &mut WxLog) -> Result<Board, IoError> {
    load_board_for_job_with(path, log, &mapping(), true, &[], &mut LayerMapping::default())
}

pub fn load_board_in_project(path: &Path, schematics: &[PathBuf], log: &mut WxLog, layer_mapping: &mut LayerMapping) -> Result<Board, IoError> {
    load_board_for_job_with(path, log, &mapping(), true, schematics, layer_mapping)
}
