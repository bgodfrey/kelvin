// Port of KiCad 10.0.8 pcbnew/pcb_io/kicad_legacy/pcb_io_kicad_legacy.cpp (LoadBoard and the board sections).

use std::fs;
use std::path::Path;

use crate::claimed;
use crate::io_error::IoError;
use crate::drawing_sheet::{PageInfo, PageSizeType, TitleBlock};
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::net_settings::NetSettings;
use crate::pcb::netclass::{NetClass, DEFAULT};
use crate::pcb::overbar::convert_to_new_overbar_notation;
use crate::pcb::parser::Parser;
use crate::pcb::shape::{FillType, LineStyle, Shape, ShapeType, Stroke};
use crate::pcb::text::{HAlign, Text, VAlign};
use crate::pcb::track::{BoardTrack, Track, Via, ViaType};
use crate::pcb::trigo::EdaAngle;
use crate::pcb::units::{ki_round, mm_to_iu, IU_PER_MILS, IU_PER_MM};

use super::super::common::wx_log::WxLog;
use super::cline::{from_utf8, replace_illegal_file_name_chars, str_purge, CLine, LineReader};

pub const LEGACY_BOARD_FILE_VERSION: i32 = 2;

pub(super) const LAYER_N_BACK: i32 = 0;
pub(super) const LAYER_N_FRONT: i32 = 15;
pub(super) const FIRST_NON_COPPER_LAYER: i32 = 16;
pub(super) const LAST_NON_COPPER_LAYER: i32 = 28;
pub(super) const ALL_CU_LAYERS: u32 = 0x0000_FFFF;
pub(super) const DEFAULT_VIA_DRILL: i32 = 300_000;
pub(super) const DEFAULT_UVIA_DRILL: i32 = 100_000;
pub(super) const ZONE_BORDER_HATCH_DIST: i32 = 500_000;
pub(super) const ZONE_BORDER_HATCH_MIN: i32 = 100_000;
pub(super) const ZONE_BORDER_HATCH_MAX: i32 = 2_000_000;

pub fn can_read_board(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("brd"))
        && fs::read(path).is_ok_and(|bytes| get_version(&mut LineReader::new(&bytes), "").is_ok())
}

pub fn load_board_file(path: &Path, log: &mut WxLog) -> Result<Board, IoError> {
    let source = path.display().to_string();
    let bytes = fs::read(path).map_err(|_| IoError::new(format!("Unable to open file '{source}'")))?;
    load_board(&source, &bytes, log)
}

pub fn load_board(source: &str, bytes: &[u8], log: &mut WxLog) -> Result<Board, IoError> {
    let mut reader = LineReader::new(bytes);
    let version = get_version(&mut reader, source)?;
    let mut board = Board::default();
    board.file_format_version_at_load = version;
    let mut legacy = LegacyBoard {
        reader,
        source: source.to_string(),
        board,
        cu_count: 16,
        version,
        disk_to_biu: IU_PER_MILS / 10.0,
        net_codes: Vec::new(),
        via_drill: DEFAULT_VIA_DRILL,
        uvia_drill: DEFAULT_UVIA_DRILL,
        zone_clearance: mm_to_iu(0.5),
        net_settings: NetSettings::default(),
        net_settings_loaded: false,
        warnings: Vec::new(),
        show_legacy_segment_zone_warning: true,
    };
    let loaded = legacy.load_all_sections();
    for warning in &legacy.warnings {
        log.warning(warning);
    }
    loaded?;
    if legacy.net_settings_loaded {
        legacy.board.legacy.loaded_net_settings = Some(legacy.net_settings.loaded());
    }
    let (via_drill, uvia_drill) = (legacy.via_drill, legacy.uvia_drill);
    for track in &mut legacy.board.tracks {
        if let BoardTrack::Via(via) = track && via.padstack.drill.size.x <= 0 {
            let drill = if via.via_type == ViaType::Micro { uvia_drill } else { via_drill };
            via.padstack.drill.size = V2 { x: drill, y: drill };
        }
    }
    Ok(legacy.board)
}

pub fn get_version(reader: &mut LineReader, source: &str) -> Result<i32, IoError> {
    let line = reader.read_line().unwrap_or_else(|| CLine::new(b""));
    if !line.testline("PCBNEW-BOARD") {
        return Err(IoError::new("Unknown file type"));
    }
    let rest = line.c_str(0);
    let mut version = 1;
    if let Some(after) = rest.strip_prefix(b"PCBNEW-BOARD Version ".as_slice()) {
        let line = CLine::new(after);
        let (value, end) = line.int_parse(0);
        if end > 0 {
            version = value;
        }
    }
    if version == 7 {
        version = 2;
    }
    if version > LEGACY_BOARD_FILE_VERSION {
        return Err(IoError::new(format!("File '{source}' has an unrecognized version: {version}.")));
    }
    Ok(version)
}

pub(super) fn board_layer_from_legacy_id(legacy: i32) -> PcbLayerId {
    match legacy {
        0 => F_CU,
        31 => B_CU,
        id if id < 0 => if id == -2 { PcbLayerId(-2) } else { UNDEFINED_LAYER },
        id if id < 31 => PcbLayerId(IN1_CU.0 + (id - 1) * 2),
        32 => B_ADHES,
        33 => F_ADHES,
        34 => B_PASTE,
        35 => F_PASTE,
        36 => B_SILKS,
        37 => F_SILKS,
        38 => B_MASK,
        39 => F_MASK,
        40 => DWGS_USER,
        41 => CMTS_USER,
        42 => ECO1_USER,
        43 => ECO2_USER,
        44 => EDGE_CUTS,
        _ => UNDEFINED_LAYER,
    }
}

pub fn leg_layer2new(cu_count: i32, layer_num: i32) -> PcbLayerId {
    let old = layer_num as u32;
    if old <= LAYER_N_FRONT as u32 {
        if old == LAYER_N_FRONT as u32 {
            F_CU
        } else if old == LAYER_N_BACK as u32 {
            B_CU
        } else {
            let id = board_layer_from_legacy_id(cu_count - 1 - old as i32);
            if id.0 < 0 { PcbLayerId(0) } else { id }
        }
    } else {
        match old {
            16 => B_ADHES,
            17 => F_ADHES,
            18 => B_PASTE,
            19 => F_PASTE,
            20 => B_SILKS,
            21 => F_SILKS,
            22 => B_MASK,
            23 => F_MASK,
            24 => DWGS_USER,
            25 => CMTS_USER,
            26 => ECO1_USER,
            27 => ECO2_USER,
            28 => EDGE_CUTS,
            _ => CMTS_USER,
        }
    }
}

pub fn leg_mask2new(cu_count: i32, mask: u32) -> Lset {
    let mut ret = Lset::EMPTY;
    let mut mask = mask;
    if mask & ALL_CU_LAYERS == ALL_CU_LAYERS {
        ret = Lset::all_cu();
        mask &= !ALL_CU_LAYERS;
    }
    let mut i = 0;
    while mask != 0 {
        if mask & 1 != 0 {
            ret.set(leg_layer2new(cu_count, i));
        }
        i += 1;
        mask >>= 1;
    }
    ret
}

pub fn is_leg_copperlayer_valid(cu_count: i32, legacy_layer_num: i32) -> bool {
    legacy_layer_num == LAYER_N_FRONT || legacy_layer_num < cu_count
}

pub(super) fn horiz_justify(text: &[u8]) -> HAlign {
    match text {
        b"L" => HAlign::Left,
        b"R" => HAlign::Right,
        _ => HAlign::Center,
    }
}

pub(super) fn vert_justify(text: &[u8]) -> VAlign {
    match text {
        b"T" => VAlign::Top,
        b"B" => VAlign::Bottom,
        _ => VAlign::Center,
    }
}

pub(super) fn shape_type_from_legacy(shape: i32) -> ShapeType {
    match shape {
        1 => ShapeType::Rectangle,
        2 => ShapeType::Arc,
        3 => ShapeType::Circle,
        4 => ShapeType::Poly,
        5 => ShapeType::Bezier,
        _ => ShapeType::Segment,
    }
}

pub struct LegacyBoard {
    pub reader: LineReader,
    pub source: String,
    pub board: Board,
    pub cu_count: i32,
    pub version: i32,
    pub disk_to_biu: f64,
    pub net_codes: Vec<i32>,
    pub(super) via_drill: i32,
    pub(super) uvia_drill: i32,
    pub(super) zone_clearance: i32,
    pub(super) net_settings: NetSettings,
    pub(super) net_settings_loaded: bool,
    pub(super) warnings: Vec<String>,
    pub(super) show_legacy_segment_zone_warning: bool,
}

impl LegacyBoard {
    pub fn for_library(source: &str, reader: LineReader, disk_to_biu: f64) -> LegacyBoard {
        LegacyBoard {
            reader,
            source: source.to_string(),
            board: Board::default(),
            cu_count: 16,
            version: 0,
            disk_to_biu,
            net_codes: Vec::new(),
            via_drill: DEFAULT_VIA_DRILL,
            uvia_drill: DEFAULT_UVIA_DRILL,
            zone_clearance: mm_to_iu(0.5),
            net_settings: NetSettings::default(),
            net_settings_loaded: false,
            warnings: Vec::new(),
            show_legacy_segment_zone_warning: true,
        }
    }

    pub fn read_line(&mut self) -> Option<CLine> {
        self.reader.read_line()
    }

    pub(super) fn float_error(&self, kind: &str, pos: usize) -> IoError {
        IoError::new(format!(
            "{kind} floating point number in file: '{}'\nline: {}, offset: {}",
            self.source,
            self.reader.line_number(),
            pos + 1
        ))
    }

    pub fn biu_parse(&self, line: &CLine, pos: usize) -> Result<(i32, usize), IoError> {
        let (value, end) = line.float_parse(pos).ok_or_else(|| self.float_error("Invalid", pos))?;
        if end == pos {
            return Err(self.float_error("Missing", pos));
        }
        Ok((ki_round(value * self.disk_to_biu), end))
    }

    pub fn deg_parse(&self, line: &CLine, pos: usize) -> Result<(EdaAngle, usize), IoError> {
        let (value, end) = line.float_parse(pos).ok_or_else(|| self.float_error("Invalid", pos))?;
        Ok((EdaAngle(value / 10.0), end))
    }

    pub fn get_net_code(&self, code: i32) -> i32 {
        if (code as u32 as usize) < self.net_codes.len() {
            self.net_codes[code as usize]
        } else {
            code
        }
    }

    pub fn connected_net(&self, code: i32, on_copper: bool) -> i32 {
        let code = if on_copper { code } else { 0 };
        if code >= 0 && (code as usize) < self.board.nets.len() { code } else { -1 }
    }

    pub(super) fn load_all_sections(&mut self) -> Result<(), IoError> {
        while let Some(line) = self.read_line() {
            if line.testline("$MODULE") {
                let name = replace_illegal_file_name_chars(str_purge(line.c_str(7)));
                let footprint = self.load_footprint(&from_utf8(&name))?;
                self.board.footprints.push(footprint.into());
            } else if line.testline("$DRAWSEGMENT") {
                self.load_pcb_line()?;
            } else if line.testline("$EQUIPOT") {
                self.load_netinfo_item()?;
            } else if line.testline("$TEXTPCB") {
                self.load_pcb_text()?;
            } else if line.testline("$TRACK") {
                self.load_track_list(true)?;
            } else if line.testline("$NCLASS") {
                self.load_netclass()?;
            } else if line.testline("$CZONE_OUTLINE") {
                self.load_zone_container()?;
            } else if line.testline("$COTATION") {
                self.load_dimension()?;
            } else if line.testline("$PCB_TARGET") || line.testline("$MIREPCB") {
                self.load_pcb_target()?;
            } else if line.testline("$ZONE") {
                self.load_track_list(false)?;
            } else if line.testline("$GENERAL") {
                self.load_general()?;
            } else if line.testline("$SHEETDESCR") {
                self.load_sheet()?;
            } else if line.testline("$SETUP") {
                self.load_setup()?;
            } else if line.testline("$EndBOARD") {
                return Ok(());
            }
        }
        Err(IoError::new("Missing '$EndBOARD'"))
    }


    pub(super) fn load_general(&mut self) -> Result<(), IoError> {
        let mut saw_layer_count = false;
        while let Some(mut line) = self.read_line() {
            if line.testline("Units") {
                let mut save = 0;
                if let Some(token) = line.strtok(Some(5), &mut save) && line.c_str(token) == b"mm" {
                    self.disk_to_biu = IU_PER_MM;
                }
            } else if line.testline("LayerCount") {
                let count = line.int_parse(10).0;
                self.board.set_copper_layer_count(count);
                self.cu_count = count;
                saw_layer_count = true;
            } else if line.testline("EnabledLayers") {
                if !saw_layer_count {
                    return Err(IoError::new("Missing '$GENERAL's LayerCount"));
                }
                let enabled = line.hex_parse(13).0;
                let mask = leg_mask2new(self.cu_count, enabled);
                self.board.set_enabled_layers(mask);
                let count = self.cu_count;
                self.board.set_copper_layer_count(count);
            } else if line.testline("VisibleLayers") {
            } else if line.testline("Ly") {
                if !saw_layer_count {
                    let mask = line.hex_parse(2).0;
                    self.cu_count = (mask & ALL_CU_LAYERS).count_ones() as i32;
                    let count = self.cu_count;
                    self.board.set_copper_layer_count(count);
                    saw_layer_count = true;
                }
            } else if line.testline("BoardThickness") {
                self.board.design.board_thickness = self.biu_parse(&line, 14)?.0;
            } else if line.testline("NoConn") {
            } else if line.testline("Di") {
                let (_, end) = self.biu_parse(&line, 2)?;
                let (_, end) = self.biu_parse(&line, end)?;
                let (_, end) = self.biu_parse(&line, end)?;
                self.biu_parse(&line, end)?;
            } else if line.testline("Nnets") {
                let count = claimed::check_i32("The number of nets", line.int_parse(5).0, size_of::<i32>(), 0)?;
                self.net_codes.resize(count, 0);
            } else if line.testline("Nn") {
                let count = claimed::check_i32("The number of nets", line.int_parse(2).0, size_of::<i32>(), 0)?;
                self.net_codes.resize(count, 0);
            } else if line.testline("$EndGENERAL") {
                return Ok(());
            }
        }
        Err(IoError::new("Missing '$EndGENERAL'"))
    }

    pub(super) fn load_sheet(&mut self) -> Result<(), IoError> {
        let mut tb = TitleBlock::default();
        while let Some(mut line) = self.read_line() {
            let text = |line: &CLine| from_utf8(&line.read_delimited_text_limited(0, 260).0);
            if line.testline("Sheet") {
                let mut save = 0;
                let Some(name_at) = line.strtok(Some(5), &mut save) else { continue };
                let name = from_utf8(line.c_str(name_at));
                let Some(mut page) = PageInfo::from_name(&name) else {
                    return Err(IoError::new(format!("Unknown sheet type '{name}' on line: {}.", self.reader.line_number())));
                };
                let width = line.strtok(None, &mut save);
                let height = line.strtok(None, &mut save);
                let orient = line.strtok(None, &mut save);
                if page.page_type == PageSizeType::User && let (Some(w), Some(h)) = (width, height) {
                    page.set_width_mils(f64::from(line.int_parse(w).0));
                    page.set_height_mils(f64::from(line.int_parse(h).0));
                }
                if orient.is_some_and(|o| line.c_str(o) == b"portrait") {
                    page.set_portrait(true);
                }
                self.board.page = page;
            } else if line.testline("Title") {
                tb.title = text(&line);
            } else if line.testline("Date") {
                tb.date = text(&line);
            } else if line.testline("Rev") {
                tb.revision = text(&line);
            } else if line.testline("Comp") {
                tb.company = text(&line);
            } else if let Some(index) = (1..=9).find(|i| line.testline(&format!("Comment{i}"))) {
                tb.comments[index - 1] = text(&line);
            } else if line.testline("$EndSHEETDESCR") {
                self.board.title_block = tb;
                return Ok(());
            }
        }
        Err(IoError::new("Missing '$EndSHEETDESCR'"))
    }

    pub(super) fn load_setup(&mut self) -> Result<(), IoError> {
        let mut zone_clearance = self.zone_clearance;
        self.board.legacy.design_settings_loaded = true;
        self.net_settings_loaded = true;
        while let Some(mut line) = self.read_line() {
            if line.testline("PcbPlotParams") {
                let rest = from_utf8(line.c_str(13));
                let mut parser = Parser::new(&rest);
                let params = parser.parse_plot_params().map_err(|e| IoError::new(e.message))?;
                if let Some(tent) = params.legacy_plot_via_on_mask_layer {
                    self.board.design.tent_vias_front = tent;
                    self.board.design.tent_vias_back = tent;
                }
                self.board.plot_params = params;
            } else if line.testline("AuxiliaryAxisOrg") {
                let (x, end) = self.biu_parse(&line, 16)?;
                let (y, _) = self.biu_parse(&line, end)?;
                self.board.design.aux_origin = V2 { x, y };
            } else if line.starts_with_ci("Layer[") {
                let (layer_num, end) = line.int_parse(6);
                let layer = leg_layer2new(self.cu_count, layer_num);
                let mut save = 0;
                if let Some(name_at) = line.strtok(Some(end + 1), &mut save) {
                    let name = from_utf8(line.c_str(name_at));
                    self.set_layer_name(layer, &name);
                    if let Some(type_at) = line.strtok(None, &mut save) {
                        let layer_type = crate::pcb::layer::LayerType::parse(&from_utf8(line.c_str(type_at)));
                        if self.board.is_layer_enabled(layer) {
                            self.board.layers[layer.0 as usize].layer_type = layer_type;
                        }
                    }
                }
            } else if line.testline("ZoneClearence") {
                zone_clearance = self.biu_parse(&line, 13)?.0;
            } else if line.testline("Zone_45_Only") || line.testline("MicroViasAllowed") {
            } else if line.testline("ViaSizeList") {
                let (_, mut end) = self.biu_parse(&line, 11)?;
                let mut save = end;
                if let Some(drill) = line.strtok(Some(end), &mut save) {
                    end = drill;
                    self.biu_parse(&line, end)?;
                }
            } else if line.testline("ViaDrill") {
                self.via_drill = self.biu_parse(&line, 8)?.0;
                self.net_settings.default_net_class.via_drill.set(self.via_drill, DEFAULT);
            } else if line.testline("MicroViaDrill") {
                self.uvia_drill = self.biu_parse(&line, 13)?.0;
                self.net_settings.default_net_class.uvia_drill.set(self.uvia_drill, DEFAULT);
            } else if line.testline("Pad2MaskClearance") {
                self.board.design.solder_mask_expansion = self.biu_parse(&line, 17)?.0;
            } else if line.testline("SolderMaskMinWidth") {
                self.board.design.solder_mask_min_width = self.biu_parse(&line, 18)?.0;
            } else if line.testline("Pad2PasteClearance") {
                self.board.design.solder_paste_margin = self.biu_parse(&line, 18)?.0;
            } else if line.testline("Pad2PasteClearanceRatio") {
                self.board.design.solder_paste_margin_ratio = atof(&line, 23);
            } else if line.testline("GridOrigin") {
                let (x, end) = self.biu_parse(&line, 10)?;
                let (y, _) = self.biu_parse(&line, end)?;
                self.board.design.grid_origin = V2 { x, y };
            } else if let Some(key) = ["TextPcbSize", "TextModSize", "PadSize"].into_iter().find(|key| line.testline(key)) {
                let (_, end) = self.biu_parse(&line, key.len())?;
                self.biu_parse(&line, end)?;
            } else if let Some(key) = [
                "TrackWidth",
                "TrackWidthList",
                "TrackClearence",
                "TrackMinWidth",
                "DrawSegmWidth",
                "EdgeSegmWidth",
                "ViaMinSize",
                "MicroViaMinSize",
                "ViaSize",
                "ViaMinDrill",
                "MicroViaSize",
                "MicroViaMinDrill",
                "TextPcbWidth",
                "EdgeModWidth",
                "TextModWidth",
                "PadDrill",
            ]
            .into_iter()
            .find(|key| line.testline(key))
            {
                let value = self.biu_parse(&line, key.len())?.0;
                let default_net_class = &mut self.net_settings.default_net_class;
                let legacy = &mut self.board.legacy;
                match key {
                    "TrackWidth" => default_net_class.track_width.set(value, DEFAULT),
                    "TrackClearence" => default_net_class.clearance.set(value, DEFAULT),
                    "ViaSize" => default_net_class.via_diameter.set(value, DEFAULT),
                    "MicroViaSize" => default_net_class.uvia_diameter.set(value, DEFAULT),
                    "TrackMinWidth" => legacy.track_min_width = Some(value),
                    "ViaMinSize" => legacy.vias_min_size = Some(value),
                    "MicroViaMinSize" => legacy.micro_vias_min_size = Some(value),
                    "ViaMinDrill" => legacy.min_through_drill = Some(value),
                    "MicroViaMinDrill" => legacy.micro_vias_min_drill = Some(value),
                    _ => {}
                }
            } else if line.testline("$EndSETUP") {
                self.zone_clearance = zone_clearance;
                return Ok(());
            }
        }
        Err(IoError::new("Missing '$EndSETUP'"))
    }

    pub(super) fn set_layer_name(&mut self, layer: PcbLayerId, name: &str) {
        if name.is_empty() {
            self.board.layers[layer.0 as usize].user_name.clear();
        } else if !name.contains('"') && self.board.is_layer_enabled(layer) {
            self.board.layers[layer.0 as usize].user_name = name.to_string();
        }
    }

    pub(super) fn load_pcb_line(&mut self) -> Result<(), IoError> {
        let mut dseg = Shape::new(ShapeType::Segment);
        while let Some(mut line) = self.read_line() {
            if line.testline("Po") {
                let (shape, end) = line.int_parse(2);
                let (start_x, end) = self.biu_parse(&line, end)?;
                let (start_y, end) = self.biu_parse(&line, end)?;
                let (end_x, end) = self.biu_parse(&line, end)?;
                let (end_y, end) = self.biu_parse(&line, end)?;
                let (width, _) = self.biu_parse(&line, end)?;
                dseg.base.shape = shape_type_from_legacy(shape);
                dseg.base.fill = FillType::NoFill;
                dseg.base.stroke = Stroke::new(width.max(0), LineStyle::Solid);
                if dseg.base.shape == ShapeType::Arc {
                    dseg.base.arc_center = V2 { x: start_x, y: start_y };
                    dseg.base.start = V2 { x: end_x, y: end_y };
                } else if dseg.base.shape == ShapeType::Circle {
                    dseg.base.start = V2 { x: start_x, y: start_y };
                    dseg.base.end = V2 { x: end_x, y: end_y };
                } else {
                    dseg.base.start = V2 { x: start_x, y: start_y };
                    dseg.base.end = V2 { x: end_x, y: end_y };
                }
            } else if line.testline("De") {
                let mut save = 0;
                let mut x = 0;
                let mut token = line.strtok(Some(2), &mut save);
                let mut i = 0;
                while let Some(at) = token {
                    match i {
                        0 => {
                            let layer = line.int_parse(at).0.clamp(FIRST_NON_COPPER_LAYER, LAST_NON_COPPER_LAYER);
                            dseg.set_layer(leg_layer2new(self.cu_count, layer));
                        }
                        2 => {
                            let (angle, _) = self.deg_parse(&line, at)?;
                            if dseg.base.shape == ShapeType::Arc {
                                dseg.base.set_arc_angle_and_end(angle, false);
                            }
                        }
                        3 => dseg.uuid = Kiid::parse(&from_utf8(line.c_str(at))).unwrap_or_else(Kiid::random),
                        5 | 7 => x = self.biu_parse(&line, at)?.0,
                        6 => dseg.base.bezier_c1 = V2 { x, y: self.biu_parse(&line, at)?.0 },
                        8 => dseg.base.bezier_c2 = V2 { x, y: self.biu_parse(&line, at)?.0 },
                        _ => {}
                    }
                    i += 1;
                    token = line.strtok(None, &mut save);
                }
            } else if line.testline("$EndDRAWSEGMENT") {
                self.board.drawings.push(Drawing::Shape(dseg));
                return Ok(());
            }
        }
        Err(IoError::new("Missing '$EndDRAWSEGMENT'"))
    }

    pub(super) fn load_netinfo_item(&mut self) -> Result<(), IoError> {
        let mut net: Option<(String, i32)> = None;
        let mut net_code = 0;
        while let Some(line) = self.read_line() {
            if line.testline("Na") {
                let (code, end) = line.int_parse(2);
                net_code = code;
                let name = from_utf8(&line.read_delimited_text_limited(end, 1024).0);
                if net.is_some() {
                    return Err(IoError::new("Two net definitions in  '$EQUIPOT' block"));
                }
                net = Some((convert_to_new_overbar_notation(&name), code));
            } else if line.testline("$EndEQUIPOT") {
                if let Some((name, code)) = net && code > 0 {
                    let new_code = match self.board.nets.iter().position(|n| *n == name) {
                        Some(existing) => existing as i32,
                        None => {
                            self.board.nets.push(name);
                            self.board.nets.len() as i32 - 1
                        }
                    };
                    if self.net_codes.len() as i64 <= i64::from(net_code) {
                        claimed::check_i32("A net number", net_code, size_of::<i32>(), 0)?;
                        self.net_codes.resize(net_code as usize + 1, 0);
                    }
                    self.net_codes[net_code as usize] = new_code;
                }
                return Ok(());
            }
        }
        Err(IoError::new("Missing '$EndEQUIPOT'"))
    }

    pub(super) fn load_pcb_text(&mut self) -> Result<(), IoError> {
        let mut text = Text::new_on_board();
        let mut result = Err(IoError::new("Missing '$EndTEXTPCB'"));
        while let Some(mut line) = self.read_line() {
            if line.testline("Te") {
                let content = from_utf8(&line.read_delimited_text_limited(2, 1024).0);
                text.base.text = convert_to_new_overbar_notation(&content);
            } else if line.testline("nl") {
                let content = from_utf8(&line.read_delimited_text_limited(2, 1024).0);
                text.base.text = format!("{}\n{content}", text.base.text);
            } else if line.testline("Po") {
                let (pos_x, end) = self.biu_parse(&line, 2)?;
                let (pos_y, end) = self.biu_parse(&line, end)?;
                let (size_x, end) = self.biu_parse(&line, end)?;
                let (size_y, end) = self.biu_parse(&line, end)?;
                let (thickness, end) = self.biu_parse(&line, end)?;
                let (angle, _) = self.deg_parse(&line, end)?;
                text.base.set_text_size(V2 { x: size_x, y: size_y });
                text.base.stroke_width = thickness;
                text.base.set_text_angle(angle);
                text.base.pos = V2 { x: pos_x, y: pos_y };
            } else if line.testline("De") {
                let (layer_num, end) = line.int_parse(2);
                let (not_mirrored, end) = line.int_parse(end);
                let mut save = end;
                let uuid = line.strtok(Some(end), &mut save);
                let style = line.strtok(None, &mut save);
                let h_justify = line.strtok(None, &mut save);
                let v_justify = line.strtok(None, &mut save);
                text.base.mirrored = not_mirrored == 0;
                text.uuid = uuid.and_then(|at| Kiid::parse(&from_utf8(line.c_str(at)))).unwrap_or_else(Kiid::random);
                text.base.italic = style.is_some_and(|at| line.c_str(at) == b"Italic");
                if let Some(at) = h_justify {
                    text.base.h_align = horiz_justify(line.c_str(at));
                }
                if let Some(at) = v_justify {
                    text.base.v_align = vert_justify(line.c_str(at));
                }
                let layer_num = layer_num.clamp(0, LAST_NON_COPPER_LAYER);
                text.layer = if layer_num >= FIRST_NON_COPPER_LAYER || is_leg_copperlayer_valid(self.cu_count, layer_num) {
                    leg_layer2new(self.cu_count, layer_num)
                } else {
                    F_CU
                };
            } else if line.testline("$EndTEXTPCB") {
                result = Ok(());
                break;
            }
        }
        self.board.drawings.push(Drawing::Text(Box::new(text)));
        result
    }

    pub(super) fn load_track_list(&mut self, keep: bool) -> Result<(), IoError> {
        while let Some(mut line) = self.read_line() {
            if line.at(0) == b'$' {
                return Ok(());
            }
            let (legacy_via_type, end) = line.int_parse(2);
            let (start_x, end) = self.biu_parse(&line, end)?;
            let (start_y, end) = self.biu_parse(&line, end)?;
            let (end_x, end) = self.biu_parse(&line, end)?;
            let (end_y, end) = self.biu_parse(&line, end)?;
            let (width, end) = self.biu_parse(&line, end)?;
            let mut save = end;
            let drill = match line.strtok(Some(end), &mut save) {
                Some(at) => self.biu_parse(&line, at)?.0,
                None => -1,
            };
            let mut line = self.read_line().unwrap_or_else(|| CLine::new(b""));
            let (layer_num, end) = line.int_parse(2);
            let (item_type, end) = line.int_parse(end);
            let (net_code, end) = line.int_parse(end);
            let mut save = end;
            let uuid = line.strtok(Some(end), &mut save);
            let uuid = uuid.map(|at| from_utf8(line.c_str(at)));
            if !keep {
                continue;
            }
            let uuid = uuid.and_then(|u| Kiid::parse(&u)).unwrap_or_else(Kiid::random);
            let net = self.connected_net(self.get_net_code(net_code), true);
            if item_type == 1 {
                let mut via = Via::new();
                via.via_type = match legacy_via_type {
                    1 => ViaType::Micro,
                    2 => ViaType::Blind,
                    _ => ViaType::Through,
                };
                via.padstack.copper_layer_mut(F_CU).shape.size = V2 { x: width, y: width };
                via.uuid = uuid;
                via.pos = V2 { x: start_x, y: start_y };
                via.padstack.drill.size = if drill < 0 { V2 { x: -1, y: -1 } } else { V2 { x: drill, y: drill } };
                if via.via_type == ViaType::Through {
                    self.set_via_layer_pair(&mut via, F_CU, B_CU);
                } else {
                    let back = leg_layer2new(self.cu_count, (layer_num >> 4) & 0xf);
                    let front = leg_layer2new(self.cu_count, layer_num & 0xf);
                    if !(is_leg_copperlayer_valid(self.cu_count, back.0) && is_leg_copperlayer_valid(self.cu_count, front.0)) {
                        continue;
                    }
                    self.set_via_layer_pair(&mut via, front, back);
                }
                via.net = net;
                self.board.tracks.push(BoardTrack::Via(via));
            } else {
                if !is_leg_copperlayer_valid(self.cu_count, layer_num) {
                    continue;
                }
                let track = Track {
                    start: V2 { x: start_x, y: start_y },
                    mid: None,
                    end: V2 { x: end_x, y: end_y },
                    width,
                    layer: leg_layer2new(self.cu_count, layer_num),
                    has_solder_mask: false,
                    local_solder_mask_margin: None,
                    net,
                    locked: false,
                    uuid,
                };
                self.board.tracks.push(BoardTrack::Track(track));
            }
        }
        Err(IoError::new("Missing '$EndTRACK'"))
    }

    pub(super) fn set_via_layer_pair(&self, via: &mut Via, top: PcbLayerId, bottom: PcbLayerId) {
        via.padstack.drill.start = top;
        via.padstack.drill.end = bottom;
        via.sanitize_layers(self.board.copper_layer_count);
    }

    pub(super) fn load_netclass(&mut self) -> Result<(), IoError> {
        const KEYS: [&str; 6] = ["Clearance", "TrackWidth", "ViaDia", "ViaDrill", "uViaDia", "uViaDrill"];
        let mut name = String::new();
        let mut values: [Option<i32>; 6] = [None; 6];
        while let Some(line) = self.read_line() {
            if line.testline("AddNet") {
                let net = convert_to_new_overbar_notation(&from_utf8(&line.read_delimited_text_limited(6, 1024).0));
                self.net_settings.set_netclass_pattern_assignment(&net, &name);
            } else if line.testline("Desc") {
            } else if let Some(index) = KEYS.iter().position(|key| line.testline(key)) {
                values[index] = Some(self.biu_parse(&line, KEYS[index].len())?.0);
            } else if line.testline("Name") {
                name = from_utf8(&line.read_delimited_text_limited(4, 1024).0);
            } else if line.testline("$EndNCLASS") {
                if self.net_settings.net_classes.contains_key(&name) {
                    return Err(IoError::new(format!("Duplicate NETCLASS name '{name}'.")));
                }
                let mut netclass = NetClass::new(&name, true);
                let [clearance, track_width, via_diameter, via_drill, uvia_diameter, uvia_drill] = values;
                for (param, value) in [
                    (&mut netclass.clearance, clearance),
                    (&mut netclass.track_width, track_width),
                    (&mut netclass.via_diameter, via_diameter),
                    (&mut netclass.via_drill, via_drill),
                    (&mut netclass.uvia_diameter, uvia_diameter),
                    (&mut netclass.uvia_drill, uvia_drill),
                ] {
                    if let Some(value) = value {
                        param.set(value, &name);
                    }
                }
                self.net_settings.net_classes.insert(name, netclass);
                return Ok(());
            }
        }
        Err(IoError::new("Missing '$EndNCLASS'"))
    }
}

pub fn atof(line: &CLine, pos: usize) -> f64 {
    let mut start = pos;
    while matches!(line.at(start), b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c) {
        start += 1;
    }
    let plus = line.at(start) == b'+';
    line.float_parse(if plus { start + 1 } else { start }).map_or(0.0, |(value, _)| value)
}
