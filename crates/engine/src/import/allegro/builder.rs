// Port of KiCad 10.0.8 pcbnew/pcb_io/allegro/allegro_builder.cpp: BOARD_BUILDER (constructor, scale, LL_WALKER,
// expectBlockByKey, cacheFontDefs, createNets, setupLayers, BuildBoard).

use std::collections::{HashMap, HashSet};

use crate::io_error::IoError;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::stl_unordered_map::StlUnorderedMap;
use crate::geom::V2;
use crate::import::common::wx_log::WxLog;
use crate::pcb::board::Board;
use crate::pcb::export::Severity;
use crate::pcb::trigo::EdaAngle;

use super::block_types::{Block, FontDef, RawBoard};
use super::layers::{layer_info_display_name, try_layer_from_block, LayerMapper};
use super::structs::{subclass, layer_class, BoardUnits, LayerInfo};
use super::walker::WalkNext;

pub type R<T> = Result<T, IoError>;

#[derive(Clone, Copy)]
pub struct ZoneFillShape<'a> {
    pub block: &'a Block,
    pub net_code: i32,
    pub layer: crate::pcb::layer::PcbLayerId,
}

pub struct Builder<'a> {
    pub db: &'a RawBoard,
    pub board: &'a mut Board,
    pub log: &'a mut WxLog,
    pub scale: f64,
    pub layers: LayerMapper,
    pub net_cache: HashMap<u32, i32>,
    pub font_defs: Vec<FontDef>,
    pub seg_chain_cache: HashMap<u32, ShapeLineChain>,
    pub zone_fill_shapes: StlUnorderedMap<u32, ZoneFillShape<'a>>,
    pub used_zone_fill_shapes: HashSet<u32>,
}

fn clamp_for_scale(value: f64) -> i32 {
    let result = value.round();
    if result > f64::from(i32::MAX) {
        i32::MAX
    } else if result < f64::from(i32::MIN) {
        i32::MIN
    } else {
        result as i32
    }
}

pub fn from_millidegrees(millidegrees: u32) -> EdaAngle {
    EdaAngle(f64::from(millidegrees) / 1000.0)
}

macro_rules! data_as {
    ($block:expr, $variant:ident) => {
        match &$block.data {
            crate::import::allegro::block_types::Data::$variant(inner) => inner,
            _ => unreachable!("the block type was checked before the access"),
        }
    };
}
pub(crate) use data_as;

impl<'a> Builder<'a> {
    pub fn new(db: &'a RawBoard, board: &'a mut Board, log: &'a mut WxLog) -> R<Builder<'a>> {
        if db.header.units_divisor == 0 {
            return Err(IoError::new("Board units divisor is 0"));
        }
        let base_scale = match db.header.board_units {
            Some(BoardUnits::Mils) => 25400.0,
            Some(BoardUnits::Inches) => 25_400_000.0,
            Some(BoardUnits::Millimeters) => 1_000_000.0,
            Some(BoardUnits::Centimeters) => 10_000_000.0,
            Some(BoardUnits::Micrometers) => 1000.0,
            None => return Err(IoError::new("Unknown board units")),
        };
        Ok(Builder {
            db,
            board,
            log,
            scale: base_scale / f64::from(db.header.units_divisor),
            layers: LayerMapper::new(),
            net_cache: HashMap::new(),
            font_defs: Vec::new(),
            seg_chain_cache: HashMap::new(),
            zone_fill_shapes: StlUnorderedMap::new(hash_u32),
            used_zone_fill_shapes: HashSet::new(),
        })
    }

    pub fn scale_point(&self, x: i32, y: i32) -> V2 {
        V2::new(clamp_for_scale(f64::from(x) * self.scale), clamp_for_scale(f64::from(y.wrapping_neg()) * self.scale))
    }

    pub fn scale_int(&self, value: i32) -> i32 {
        clamp_for_scale(f64::from(value) * self.scale)
    }

    pub fn scale_size(&self, x: i32, y: i32) -> V2 {
        V2::new(clamp_for_scale(f64::from(x).abs() * self.scale), clamp_for_scale(f64::from(y).abs() * self.scale))
    }

    pub fn warn(&mut self, text: &str) {
        self.log.report(text, Severity::Warning);
    }

    pub fn error(&mut self, text: &str) {
        self.log.report(text, Severity::Error);
    }

    pub fn expect_block(&mut self, key: u32, block_type: u8) -> Option<&'a Block> {
        if key == 0 {
            return None;
        }
        let db = self.db;
        let Some(block) = db.object_by_key(key) else {
            self.warn(&format!("Could not find expected block with key {key:#010x} and type {block_type:#04x}"));
            return None;
        };
        if block.block_type != block_type {
            self.report_unexpected_block_type(block.block_type, block_type, key, block.offset, "");
            return None;
        }
        Some(block)
    }

    pub fn report_unexpected_block_type(&mut self, got: u8, expected: u8, key: u32, offset: usize, name: &str) {
        let name = if name.is_empty() { "Object" } else { name };
        let with_key = if key == 0 { String::new() } else { format!(", with key {key:#010x} ") };
        let with_offset = if offset == 0 { String::new() } else { format!(", at offset {offset:#x} ") };
        self.warn(&format!("{name} has unexpected type {got:#04x} (expected {expected:#04x}){with_key}{with_offset}"));
    }

    pub fn walk(&self, head: u32, tail: u32) -> Vec<&'a Block> {
        self.walk_with(head, tail, WalkNext::Primary).unwrap_or_default()
    }

    pub fn walk_with(&self, head: u32, tail: u32, next: WalkNext) -> R<Vec<&'a Block>> {
        super::walker::walk(self.db, head, tail, next)
    }

    pub fn get_layer(&mut self, info: LayerInfo) -> crate::pcb::layer::PcbLayerId {
        self.layers.get_layer(self.board, info)
    }

    pub fn cache_font_defs(&mut self) {
        let list = self.db.header.ll_0x36;
        let mut encountered = false;
        for block in self.walk(list.head, list.tail) {
            if block.block_type != 0x36 {
                continue;
            }
            let table = data_as!(block, DefTable);
            if table.code != 0x08 {
                continue;
            }
            if encountered {
                self.warn("Found more than one font definition lists in the 0x36 list.");
                break;
            }
            self.font_defs.extend(table.font_defs.iter().copied());
            encountered = true;
        }
    }

    pub fn create_nets(&mut self) {
        let mut net_code = 1;
        let list = self.db.header.ll_0x1b_nets;
        for block in self.walk(list.head, list.tail) {
            if block.block_type != 0x1B {
                self.report_unexpected_block_type(block.block_type, 0x1B, 0, block.offset, "Net");
                continue;
            }
            let net = data_as!(block, Net);
            let mut name = self.db.string(net.net_name);
            if name.is_empty() {
                name = format!("Net_{net_code}");
            }
            self.board.nets.push(name);
            self.net_cache.insert(block.key, net_code);
            net_code += 1;
        }
    }

    fn scan_for_layers(&self) -> Vec<LayerInfo> {
        let header = &self.db.header;
        let mut found: Vec<LayerInfo> = Vec::new();
        let mut seen: HashSet<LayerInfo> = HashSet::new();
        for list in [header.ll_shapes, header.ll_0x24_0x28, header.ll_0x14] {
            for block in self.walk(list.head, list.tail) {
                if let Some(info) = try_layer_from_block(block) && seen.insert(info) {
                    found.push(info);
                }
            }
        }
        found
    }

    pub fn setup_layers(&mut self) {
        let layer_map = self.db.header.layer_map.clone();
        for (index, &key) in layer_map.iter().enumerate() {
            if key == 0 {
                continue;
            }
            let Some(block) = self.expect_block(key, 0x2A) else { continue };
            let list = data_as!(block, LayerList);
            let db = self.db;
            self.layers.process_layer_list(index as u8, key, list, &|string_key| db.string(string_key));
        }
        let found = self.scan_for_layers();
        let outline = LayerInfo { class: layer_class::BOARD_GEOMETRY, subclass: subclass::BGEOM_OUTLINE };
        let design_outline = LayerInfo { class: layer_class::BOARD_GEOMETRY, subclass: subclass::BGEOM_DESIGN_OUTLINE };
        if found.contains(&outline) && found.contains(&design_outline) {
            self.layers.map_custom_layer(self.board, design_outline, &layer_info_display_name(design_outline));
        }
        self.layers.finalize_layers(self.board);
    }
}

fn hash_u32(key: &u32) -> u64 {
    crate::geom::stl_unordered_map::hash_int(*key as i32)
}
