// Port of KiCad 10.0.8 pcbnew/pcb_io/eagle/pcb_io_eagle.cpp: `CanReadBoard`, `checkHeader` and `LoadBoard`.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use crate::io_error::IoError;
use crate::import::common::wx_log::WxLog;
use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;
use crate::geom::V2;
use crate::pcb::layer::{B_SILKS, CMTS_USER, DWGS_USER, ECO1_USER, F_SILKS, PCB_LAYER_ID_COUNT, PcbLayerId};
use crate::pcb::units::mm_to_iu;

use super::parser::EagleError;
use super::xml::parse_document;
use super::pcb_io_eagle::{PcbIoEagle, UNSELECTED_LAYER, set_copper_layer_count};

pub fn can_read_board(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("brd")) && check_header(path)
}

pub fn check_header(path: &Path) -> bool {
    let Ok(bytes) = fs::read(path) else { return false };
    let text = String::from_utf8_lossy(&bytes);
    text.split('\n').take(8).any(|line| line.contains("<eagle"))
}

pub fn load_board(path: &Path, log: &mut WxLog) -> std::result::Result<Board, IoError> {
    load_board_with_templates(path, log, false).map(|(board, _)| board)
}

pub fn load_board_with_templates(path: &Path, log: &mut WxLog, auto_match_layers: bool) -> std::result::Result<(Board, Vec<Footprint>), IoError> {
    load_board_using(path, log, auto_match_layers, false)
}

pub fn load_board_keeping_layers(path: &Path, log: &mut WxLog) -> std::result::Result<(Board, Vec<Footprint>), IoError> {
    load_board_using(path, log, true, true)
}

fn load_board_using(path: &Path, log: &mut WxLog, auto_match_layers: bool, keep_unmapped_layers: bool) -> std::result::Result<(Board, Vec<Footprint>), IoError> {
    let unreadable = || IoError::new(format!("Unable to read file '{}'", path.display()));
    let text = fs::read(path).map_err(|_| unreadable())?;
    let doc = match parse_document(&String::from_utf8_lossy(&text)) {
        Ok(doc) => doc,
        Err(error) => {
            log.error(&error.to_string());
            return Err(unreadable());
        }
    };
    let mut io = PcbIoEagle::new();
    io.file_name = path.display().to_string();
    io.auto_match_layers = auto_match_layers;
    io.kept_layers = keep_unmapped_layers.then(Default::default);
    io.min_trace = i32::MAX;
    io.min_hole = i32::MAX;
    io.min_via = i32::MAX;
    io.min_annulus = i32::MAX;
    let loaded = io.load_all_sections(&doc);
    for (number, layer) in io.kept_layers.take().unwrap_or_default().into_inner() {
        io.log.message(&format!("Eagle layer '{}' ({number}) has no KiCad layer; its items are on {}", io.eagle_layer_name(number), layer.name()));
    }
    log.lines.append(&mut io.log.lines);
    loaded.map_err(|error| match error {
        EagleError::Parser(_) => IoError::new(format!("{error}\n@ {}", io.xpath.contents())),
        EagleError::Io(message) => message,
    })?;
    io.take_design_settings();
    if io.custom_rules.contains("(rule ") {
        log.write_file(&path.with_extension("kicad_dru"), io.custom_rules.as_bytes());
    }
    let copper_layer_count = io.minimum_copper_layer_count();
    set_copper_layer_count(&mut io.board, copper_layer_count);
    let mut enabled = io.board.enabled_layers;
    for layer in io.layer_map.values() {
        if layer.0 >= 0 && layer.0 < PCB_LAYER_ID_COUNT {
            enabled.set(*layer);
        }
    }
    io.board.set_enabled_layers(enabled);
    Ok((io.board, io.templates.into_values().collect()))
}

pub(super) fn text_size(layer: PcbLayerId) -> V2 {
    let size = if layer.is_copper() && layer != F_SILKS && layer != B_SILKS { mm_to_iu(1.5) } else { mm_to_iu(1.0) };
    V2 { x: size, y: size }
}

fn kept_layer(eagle_layer: i32) -> PcbLayerId {
    match eagle_layer {
        super::parser::layer::MEASURES => CMTS_USER,
        super::parser::layer::MILLING => ECO1_USER,
        _ => DWGS_USER,
    }
}

impl PcbIoEagle {
    pub(super) fn noted(&self, eagle_layer: i32, mapped: PcbLayerId) -> PcbLayerId {
        if let Some(kept) = &self.kept_layers
            && self.default_kicad_layer(eagle_layer, false) == UNSELECTED_LAYER
        {
            kept.borrow_mut().insert(eagle_layer, mapped);
        }
        mapped
    }

    pub(super) fn keep_layers(&self, map: &mut BTreeMap<String, PcbLayerId>) {
        if self.kept_layers.is_none() {
            return;
        }
        for (name, layer) in map {
            if *layer == UNSELECTED_LAYER {
                *layer = kept_layer(self.eagle_layers_ids.get(name).copied().unwrap_or(-1));
            }
        }
    }
}
