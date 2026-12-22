// Port of KiCad 10.0.8 pcbnew/pcb_io/pads/pcb_io_pads.cpp: LoadBoard, the board setup, nets, texts, the outline, the
// dimensions, the keepouts and the graphic lines. kicad-cli sets no reporter on a plugin, so each `m_reporter` call
// of the plugin is a no-op, and the plugin writes only the messages of the parser to the log.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use crate::geom::shape_arc::ShapeArc as GeomArc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::V2;
use crate::import::common::wx_log::WxLog;
use crate::pcb::board::Board;
use crate::pcb::board_stackup::{build_board_thickness_from_stackup, build_default_stackup_list};
use crate::pcb::dimension::{Dimension, DimensionKind};
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::setup::StackupItemType;
use crate::pcb::shape::{Shape, ShapeType};
use crate::pcb::text::{HAlign, Text, VAlign};
use crate::pcb::trigo::{rotate_point, EdaAngle};
use crate::pcb::units::{format_double2str, ki_round};
use crate::pcb::zone::{HatchStyle, Zone};

use super::common::{convert_inverted_net_name, convert_text};
use super::layer_mapper::{PadsLayerMapper, PadsLayerType};
use super::parser::Parser;
use super::parser_types as pads;
use super::unit_converter::{PadsUnitConverter, PadsUnitType, BASIC_TO_NM, INCHES_TO_NM, MILS_TO_NM, MM_TO_NM};

const PADS_PCB_TEXT_HEIGHT_SCALE: f64 = 0.69;
const PADS_PCB_TEXT_WIDTH_SCALE: f64 = 0.64;
const PADS_TEXT_ANCHOR_OFFSET_NM: i32 = 350000;
const PCB_IMPORT_MIN_OBJECT_SIZE_NM: i32 = 1000;

pub(super) struct PadsLayerInfo {
    pub pads_layer_num: i32,
    pub name: String,
    pub layer_type: PadsLayerType,
}

pub struct PcbIoPads<'a> {
    pub(super) board: Board,
    pub(super) parser: &'a Parser,
    pub(super) unit_converter: PadsUnitConverter,
    pub(super) layer_mapper: PadsLayerMapper,
    pub(super) layer_infos: Vec<PadsLayerInfo>,
    pub(super) layer_map: BTreeMap<String, PcbLayerId>,
    pub(super) scale_factor: f64,
    pub(super) origin_x: f64,
    pub(super) origin_y: f64,
    pub(super) pin_to_net_map: BTreeMap<String, String>,
    pub(super) part_to_block_map: BTreeMap<String, String>,
    pub(super) test_point_index: i32,
    pub(super) min_object_size: i32,
}

pub fn can_read_board(path: &Path) -> bool {
    if !path.extension().is_some_and(|extension| extension.to_string_lossy().eq_ignore_ascii_case("asc")) {
        return false;
    }
    let Ok(bytes) = fs::read(path) else { return false };
    let first_line = bytes.split(|byte| *byte == b'\n').next().unwrap_or(&[]);
    first_line.windows(6).any(|window| window == b"!PADS-")
}

pub fn load_board(path: &Path, log: &mut WxLog) -> Result<Board, String> {
    let mut parser = Parser::new();
    let result = match fs::read(path) {
        Ok(bytes) => parser.parse(&bytes),
        Err(error) => Err(error.to_string()),
    };
    for (message, severity) in &parser.log {
        log.report(message, *severity);
    }
    result.map_err(|error| format!("Error parsing PADS file: {error}"))?;

    let mut io = PcbIoPads {
        board: Board::default(),
        parser: &parser,
        unit_converter: PadsUnitConverter::default(),
        layer_mapper: PadsLayerMapper::new(),
        layer_infos: Vec::new(),
        layer_map: BTreeMap::new(),
        scale_factor: 0.0,
        origin_x: 0.0,
        origin_y: 0.0,
        pin_to_net_map: BTreeMap::new(),
        part_to_block_map: BTreeMap::new(),
        test_point_index: 1,
        min_object_size: PCB_IMPORT_MIN_OBJECT_SIZE_NM,
    };

    io.load_board_setup();
    io.load_nets();
    io.load_footprints();
    io.load_reuse_block_groups();
    io.load_test_points();
    io.load_texts();
    io.load_tracks_and_vias();
    io.load_copper_shapes();
    io.load_cluster_groups();
    io.load_zones();
    io.load_board_outline();
    io.load_dimensions();
    io.load_keepouts();
    io.load_graphic_lines();
    io.generate_drc_rules(path, log);
    Ok(io.board)
}

pub(super) fn from_utf8(text: &str) -> String {
    let bytes: Vec<u8> = text.chars().map(|c| c as u32 as u8).collect();
    String::from_utf8(bytes).unwrap_or_default()
}

pub(super) fn model_chain(chain: &ShapeLineChain) -> crate::pcb::polyline::LineChain {
    let mut out = crate::pcb::polyline::LineChain::default();
    out.set_closed(chain.is_closed());
    for i in 0..chain.point_count() {
        out.append(chain.cpoint(i));
    }
    out
}

pub(super) fn set_border_display_style(zone: &mut Zone) {
    zone.hatch_style = HatchStyle::DiagonalEdge;
    zone.hatch_pitch = crate::pcb::units::mm_to_iu(0.5);
}

pub(super) fn set_zone_layer(zone: &mut Zone, layer: PcbLayerId) {
    if layer.0 >= 0 {
        zone.set_layer_set(Lset::of(&[layer]));
    }
}

impl PcbIoPads<'_> {
    pub(super) fn scale_size(&self, val: f64) -> i32 {
        self.unit_converter.to_nanometers_size(val).clamp(i32::MIN as i64, i32::MAX as i64) as i32
    }

    pub(super) fn decal_unit_scale(&self, units: &str) -> f64 {
        if self.parser.is_basic_units {
            return 0.0;
        }
        match units {
            "I" | "MIL" | "MILS" => MILS_TO_NM,
            "M" | "MM" | "METRIC" => MM_TO_NM,
            "INCH" | "INCHES" => INCHES_TO_NM,
            _ => 0.0,
        }
    }

    pub(super) fn scale_coord(&self, val: f64, is_x: bool) -> i32 {
        let origin = if is_x { self.origin_x } else { self.origin_y };
        let origin_nm = (origin * self.scale_factor).round() as i64;
        let val_nm = (val * self.scale_factor).round() as i64;
        let result = if is_x { val_nm - origin_nm } else { origin_nm - val_nm };
        result.clamp(i32::MIN as i64, i32::MAX as i64) as i32
    }

    pub(super) fn get_mapped_layer(&self, pads_layer: i32) -> PcbLayerId {
        for info in &self.layer_infos {
            if info.pads_layer_num == pads_layer {
                if let Some(layer) = self.layer_map.get(&info.name) {
                    if *layer != UNDEFINED_LAYER {
                        return *layer;
                    }
                }
                return self.layer_mapper.get_auto_map_layer(pads_layer, info.layer_type);
            }
        }
        self.layer_mapper.get_auto_map_layer(pads_layer, PadsLayerType::Unknown)
    }

    pub(super) fn ensure_net(&mut self, net_name: &str) {
        if net_name.is_empty() {
            return;
        }
        let name = convert_inverted_net_name(net_name);
        if self.board.find_net_by_name(&name).is_none() {
            self.board.nets.push(name);
        }
    }

    pub(super) fn find_net(&self, net_name: &str) -> Option<i32> {
        self.board.find_net_by_name(&convert_inverted_net_name(net_name))
    }

    pub(super) fn append_arc_points(&self, chain: &mut ShapeLineChain, pts: &[pads::ArcPoint]) {
        if pts.is_empty() {
            return;
        }

        if pts.len() == 1 && pts[0].is_arc && pts[0].arc.delta_angle.abs() >= 359.0 {
            let center = V2 { x: self.scale_coord(pts[0].arc.cx, true), y: self.scale_coord(pts[0].arc.cy, false) };
            let radius = self.scale_size(pts[0].arc.radius);

            const NUM_SEGS: i32 = 36;

            for i in 0..NUM_SEGS {
                let angle = 2.0 * std::f64::consts::PI * i as f64 / NUM_SEGS as f64;
                chain.append_xy(center.x + ki_round(radius as f64 * angle.cos()), center.y + ki_round(radius as f64 * angle.sin()));
            }

            return;
        }

        chain.append_xy(self.scale_coord(pts[0].x, true), self.scale_coord(pts[0].y, false));

        for i in 1..pts.len() {
            let pt = &pts[i];

            if pt.is_arc {
                let arc = self.make_midpoint_arc(&pts[i - 1], pt, 0);
                let arc_poly = arc.convert_to_polyline(GeomArc::default_accuracy_for_pcb(), None);

                for j in 1..arc_poly.point_count() {
                    chain.append_xy(arc_poly.cpoint(j).x, arc_poly.cpoint(j).y);
                }
            } else {
                chain.append_xy(self.scale_coord(pt.x, true), self.scale_coord(pt.y, false));
            }
        }
    }

    pub(super) fn set_pcb_shape_arc(&self, shape: &mut Shape, prev: &pads::ArcPoint, curr: &pads::ArcPoint) {
        shape.base.shape = ShapeType::Arc;

        let center = V2 { x: self.scale_coord(curr.arc.cx, true), y: self.scale_coord(curr.arc.cy, false) };
        let mut start = V2 { x: self.scale_coord(prev.x, true), y: self.scale_coord(prev.y, false) };
        let mut end = V2 { x: self.scale_coord(curr.x, true), y: self.scale_coord(curr.y, false) };

        if curr.arc.delta_angle > 0.0 {
            std::mem::swap(&mut start, &mut end);
        }

        shape.base.arc_center = center;
        shape.base.start = start;
        shape.base.end = end;
    }

    pub(super) fn make_midpoint_arc(&self, prev: &pads::ArcPoint, curr: &pads::ArcPoint, width: i32) -> GeomArc {
        let start = V2 { x: self.scale_coord(prev.x, true), y: self.scale_coord(prev.y, false) };
        let end = V2 { x: self.scale_coord(curr.x, true), y: self.scale_coord(curr.y, false) };

        let (mid_x, mid_y);

        if curr.arc.radius == 0.0 {
            let dx = curr.x - prev.x;
            let dy = curr.y - prev.y;

            if curr.arc.delta_angle < 0.0 {
                mid_x = (prev.x + curr.x) / 2.0 - dy / 2.0;
                mid_y = (prev.y + curr.y) / 2.0 + dx / 2.0;
            } else {
                mid_x = (prev.x + curr.x) / 2.0 + dy / 2.0;
                mid_y = (prev.y + curr.y) / 2.0 - dx / 2.0;
            }
        } else {
            let start_angle_rad = (prev.y - curr.arc.cy).atan2(prev.x - curr.arc.cx);
            let mid_angle_rad = start_angle_rad + (curr.arc.delta_angle * std::f64::consts::PI / 180.0) / 2.0;

            mid_x = curr.arc.cx + curr.arc.radius * mid_angle_rad.cos();
            mid_y = curr.arc.cy + curr.arc.radius * mid_angle_rad.sin();
        }

        let mid = V2 { x: self.scale_coord(mid_x, true), y: self.scale_coord(mid_y, false) };

        GeomArc::new(start, mid, end, width)
    }

    fn load_board_setup(&mut self) {
        let parser = self.parser;
        self.layer_mapper.set_copper_layer_count(parser.parameters.layer_count);

        let pads_layer_infos = parser.get_layer_infos();

        let convert_layer_type = |function: pads::PadsLayerFunction| match function {
            pads::PadsLayerFunction::Routing | pads::PadsLayerFunction::Plane | pads::PadsLayerFunction::Mixed => PadsLayerType::CopperInner,
            pads::PadsLayerFunction::SolderMask => PadsLayerType::SoldermaskTop,
            pads::PadsLayerFunction::PasteMask => PadsLayerType::PasteTop,
            pads::PadsLayerFunction::SilkScreen => PadsLayerType::SilkscreenTop,
            pads::PadsLayerFunction::Assembly => PadsLayerType::AssemblyTop,
            pads::PadsLayerFunction::Documentation => PadsLayerType::Documentation,
            pads::PadsLayerFunction::Drill => PadsLayerType::DrillDrawing,
            _ => PadsLayerType::Unknown,
        };

        for pads_info in &pads_layer_infos {
            let layer_type;

            if pads_info.layer_type != pads::PadsLayerFunction::Unknown && pads_info.layer_type != pads::PadsLayerFunction::Unassigned {
                let mut converted = convert_layer_type(pads_info.layer_type);

                let lower_name = pads_info.name.to_ascii_lowercase();
                let is_bottom = lower_name.contains("bottom") || lower_name.contains("bot");

                if converted == PadsLayerType::SoldermaskTop && is_bottom {
                    converted = PadsLayerType::SoldermaskBottom;
                } else if converted == PadsLayerType::PasteTop && is_bottom {
                    converted = PadsLayerType::PasteBottom;
                } else if converted == PadsLayerType::SilkscreenTop && is_bottom {
                    converted = PadsLayerType::SilkscreenBottom;
                } else if converted == PadsLayerType::AssemblyTop && is_bottom {
                    converted = PadsLayerType::AssemblyBottom;
                } else if converted == PadsLayerType::CopperInner {
                    if pads_info.number == 1 {
                        converted = PadsLayerType::CopperTop;
                    } else if pads_info.number == parser.parameters.layer_count {
                        converted = PadsLayerType::CopperBottom;
                    }
                }
                layer_type = converted;
            } else {
                layer_type = self.layer_mapper.get_layer_type(pads_info.number);
            }

            self.layer_infos.push(PadsLayerInfo { pads_layer_num: pads_info.number, name: pads_info.name.clone(), layer_type });
        }

        for info in &self.layer_infos {
            let auto_map_layer = self.layer_mapper.get_auto_map_layer(info.pads_layer_num, info.layer_type);
            self.layer_map.insert(info.name.clone(), auto_map_layer);
        }

        let mut copper_layer_count = parser.parameters.layer_count;

        if copper_layer_count < 1 {
            copper_layer_count = 2;
        }

        self.board.set_copper_layer_count(copper_layer_count);

        if parser.is_basic_units {
            self.unit_converter.set_basic_units_mode(true);
        } else {
            match parser.parameters.units {
                pads::UnitType::Mils => self.unit_converter.set_base_units(PadsUnitType::Mils),
                pads::UnitType::Metric => self.unit_converter.set_base_units(PadsUnitType::Metric),
                pads::UnitType::Inches => self.unit_converter.set_base_units(PadsUnitType::Inches),
            }
        }

        self.scale_factor = if parser.is_basic_units {
            BASIC_TO_NM
        } else {
            match parser.parameters.units {
                pads::UnitType::Mils => MILS_TO_NM,
                pads::UnitType::Metric => MM_TO_NM,
                pads::UnitType::Inches => INCHES_TO_NM,
            }
        };

        let design_rules = &parser.design_rules;
        self.board.design.solder_mask_expansion = self.scale_size(design_rules.mask_clearance);

        self.origin_x = parser.parameters.origin.x;
        self.origin_y = parser.parameters.origin.y;

        if !parser.board_outlines.is_empty() {
            let (mut min_x, mut max_x, mut min_y, mut max_y) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);

            for outline in &parser.board_outlines {
                for pt in &outline.points {
                    min_x = min_x.min(pt.x);
                    max_x = max_x.max(pt.x);
                    min_y = min_y.min(pt.y);
                    max_y = max_y.max(pt.y);
                }
            }

            if min_x < max_x && min_y < max_y {
                self.origin_x = (min_x + max_x) / 2.0;
                self.origin_y = (min_y + max_y) / 2.0;
            }
        }

        let copper_layer_infos: Vec<&pads::LayerInfo> = pads_layer_infos.iter().filter(|li| li.is_copper).collect();

        let has_stackup_data = copper_layer_infos.iter().any(|li| li.layer_thickness > 0.0 || li.dielectric_constant > 0.0);

        if has_stackup_data {
            self.board.design.stackup.items.clear();
            let mut stackup = build_default_stackup_list(&self.board);

            let mut copper_info_map: BTreeMap<PcbLayerId, &pads::LayerInfo> = BTreeMap::new();

            for li in &copper_layer_infos {
                let kicad_layer = self.get_mapped_layer(li.number);

                if kicad_layer != UNDEFINED_LAYER {
                    copper_info_map.insert(kicad_layer, li);
                }
            }

            let mut prev_copper_info: Option<&pads::LayerInfo> = None;

            for item in &mut stackup.items {
                match item.item_type {
                    StackupItemType::Copper => {
                        if let Some(info) = copper_info_map.get(&item.layer) {
                            prev_copper_info = Some(info);

                            if info.copper_thickness > 0.0 {
                                item.sublayers[0].thickness = self.scale_size(info.copper_thickness);
                            }
                        }
                    }
                    StackupItemType::Dielectric => {
                        if let Some(info) = prev_copper_info {
                            if info.layer_thickness > 0.0 {
                                item.sublayers[0].thickness = self.scale_size(info.layer_thickness);
                            }

                            if info.dielectric_constant > 0.0 {
                                item.sublayers[0].epsilon_r = info.dielectric_constant;
                            }
                        }
                    }
                    StackupItemType::Silkscreen => item.sublayers[0].color = "White".to_string(),
                    StackupItemType::SolderMask => item.sublayers[0].color = "Green".to_string(),
                    _ => {}
                }
            }

            let thickness = build_board_thickness_from_stackup(&stackup);
            self.board.design.stackup = stackup;
            self.board.design.board_thickness = thickness;
            self.board.design.has_stackup = true;
        }
    }

    fn load_nets(&mut self) {
        let parser = self.parser;

        for pads_net in &parser.nets {
            self.ensure_net(&pads_net.name);
        }

        for pads_net in &parser.nets {
            for pin in &pads_net.pins {
                let key = format!("{}.{}", pin.ref_des, pin.pin_name);
                self.pin_to_net_map.insert(key, pads_net.name.clone());
            }
        }

        for route in &parser.routes {
            for pin in &route.pins {
                let key = format!("{}.{}", pin.ref_des, pin.pin_name);
                self.pin_to_net_map.entry(key).or_insert_with(|| route.net_name.clone());
            }
        }

        for route in &parser.routes {
            self.ensure_net(&route.net_name);
        }

        for pour_def in &parser.pours {
            self.ensure_net(&pour_def.net_name);
        }

        for copper in &parser.copper_shapes {
            if !copper.net_name.is_empty() && self.get_mapped_layer(copper.layer).is_copper() {
                self.ensure_net(&copper.net_name);
            }
        }

        for (block_name, block) in &parser.reuse_blocks {
            for part_name in &block.part_names {
                self.part_to_block_map.insert(part_name.clone(), block_name.clone());
            }
        }
    }

    fn load_texts(&mut self) {
        let parser = self.parser;

        for pads_text in &parser.texts {
            let mut text_layer = self.get_mapped_layer(pads_text.layer);

            if text_layer == UNDEFINED_LAYER {
                text_layer = CMTS_USER;
            }

            let mut text = Text::new_on_board();
            text.base.text = convert_text(&pads_text.content);

            let scaled_size = self.scale_size(pads_text.height);
            let char_height = (scaled_size as f64 * PADS_PCB_TEXT_HEIGHT_SCALE) as i32;
            let char_width = (scaled_size as f64 * PADS_PCB_TEXT_WIDTH_SCALE) as i32;
            text.base.set_text_size(V2 { x: char_width, y: char_height });

            if pads_text.width > 0.0 {
                text.base.stroke_width = self.scale_size(pads_text.width);
            }

            let text_angle = EdaAngle(pads_text.rotation);
            text.base.set_text_angle(text_angle);

            let pos = V2 { x: self.scale_coord(pads_text.location.x, true), y: self.scale_coord(pads_text.location.y, false) };
            let text_shift = rotate_point(V2 { x: -PADS_TEXT_ANCHOR_OFFSET_NM, y: 0 }, text_angle);
            text.base.pos = pos + text_shift;

            text.base.h_align = match pads_text.hjust.as_str() {
                "LEFT" => HAlign::Left,
                "RIGHT" => HAlign::Right,
                _ => HAlign::Center,
            };

            text.base.v_align = match pads_text.vjust.as_str() {
                "UP" => VAlign::Top,
                "DOWN" => VAlign::Bottom,
                _ => VAlign::Center,
            };

            text.base.keep_upright = false;
            text.layer = text_layer;
            text.base.mirrored = pads_text.mirrored;

            self.board.drawings.push(Drawing::Text(Box::new(text)));
        }
    }

    fn load_board_outline(&mut self) {
        let parser = self.parser;

        for polyline in &parser.board_outlines {
            let pts = &polyline.points;

            if pts.len() < 2 {
                continue;
            }

            for i in 0..pts.len() - 1 {
                let (p1, p2) = (&pts[i], &pts[i + 1]);

                if (p1.x - p2.x).abs() < 0.001 && (p1.y - p2.y).abs() < 0.001 {
                    continue;
                }

                let mut shape = Shape::new(ShapeType::Segment);

                if p2.is_arc {
                    self.set_pcb_shape_arc(&mut shape, p1, p2);
                } else {
                    shape.base.start = V2 { x: self.scale_coord(p1.x, true), y: self.scale_coord(p1.y, false) };
                    shape.base.end = V2 { x: self.scale_coord(p2.x, true), y: self.scale_coord(p2.y, false) };
                }

                shape.base.stroke.width = self.scale_size(polyline.width);
                shape.set_layer(EDGE_CUTS);
                self.board.drawings.push(Drawing::Shape(shape));
            }

            if polyline.closed && pts.len() > 2 {
                let (p_last, p_first) = (&pts[pts.len() - 1], &pts[0]);

                let needs_closing = (p_last.x - p_first.x).abs() > 0.001 || (p_last.y - p_first.y).abs() > 0.001;

                if needs_closing {
                    let mut shape = Shape::new(ShapeType::Segment);

                    if p_first.is_arc {
                        self.set_pcb_shape_arc(&mut shape, p_last, p_first);
                    } else {
                        shape.base.start = V2 { x: self.scale_coord(p_last.x, true), y: self.scale_coord(p_last.y, false) };
                        shape.base.end = V2 { x: self.scale_coord(p_first.x, true), y: self.scale_coord(p_first.y, false) };
                    }

                    shape.base.stroke.width = self.scale_size(polyline.width);
                    shape.set_layer(EDGE_CUTS);
                    self.board.drawings.push(Drawing::Shape(shape));
                }
            }
        }
    }

    fn load_dimensions(&mut self) {
        let parser = self.parser;

        for dim in &parser.dimensions {
            if dim.points.len() < 2 {
                continue;
            }

            let mut dimension = Dimension::new(DimensionKind::Aligned { height: 0, extension_height: 0 });

            let start = V2 { x: self.scale_coord(dim.points[0].x, true), y: self.scale_coord(dim.points[0].y, false) };
            let mut end = V2 { x: self.scale_coord(dim.points[1].x, true), y: self.scale_coord(dim.points[1].y, false) };

            if dim.is_horizontal {
                end.y = start.y;
            } else {
                end.x = start.x;
            }

            dimension.start = start;
            dimension.end = end;

            let new_height = if dim.is_horizontal {
                let height_offset = dim.crossbar_pos - dim.points[0].y;
                -self.scale_size(height_offset)
            } else {
                let height_offset = dim.crossbar_pos - dim.points[0].x;
                self.scale_size(height_offset)
            };

            if let DimensionKind::Aligned { height, .. } = &mut dimension.kind {
                *height = new_height;
            }

            let mut dim_layer = self.get_mapped_layer(dim.layer);

            if dim_layer == UNDEFINED_LAYER || dim_layer.is_copper() {
                dim_layer = CMTS_USER;
            }

            dimension.text.layer = dim_layer;

            if dim.text_height > 0.0 {
                let scaled_size = self.scale_size(dim.text_height);
                let char_height = (scaled_size as f64 * PADS_PCB_TEXT_HEIGHT_SCALE) as i32;
                let char_width = (scaled_size as f64 * PADS_PCB_TEXT_WIDTH_SCALE) as i32;
                dimension.text.base.set_text_size(V2 { x: char_width, y: char_height });

                if dim.text_width > 0.0 {
                    dimension.text.base.stroke_width = self.scale_size(dim.text_width);
                }
            }

            if !dim.text.is_empty() {
                dimension.override_text = Some(from_utf8(&dim.text));
            }

            dimension.line_thickness = self.scale_size(5.0);

            if dim.rotation != 0.0 {
                dimension.text.base.set_text_angle(EdaAngle(dim.rotation));
            }

            dimension.update();
            self.board.drawings.push(Drawing::Dimension(Box::new(dimension)));
        }
    }

    fn load_keepouts(&mut self) {
        let parser = self.parser;
        let mut keepout_index = 0;

        for ko in &parser.keepouts {
            if ko.outline.len() < 3 {
                continue;
            }

            let mut zone = Zone::new();
            zone.is_rule_area = true;

            if ko.layers.is_empty() {
                zone.set_layer_set(Lset::all_cu());
            } else if ko.layers.len() == 1 {
                let ko_layer = self.get_mapped_layer(ko.layers[0]);

                if ko_layer == UNDEFINED_LAYER {
                    continue;
                }

                set_zone_layer(&mut zone, ko_layer);
            } else {
                let mut layer_set = Lset::EMPTY;

                for layer in &ko.layers {
                    let mapped_layer = self.get_mapped_layer(*layer);

                    if mapped_layer != UNDEFINED_LAYER {
                        layer_set.set(mapped_layer);
                    }
                }

                if !layer_set.any() {
                    continue;
                }

                zone.set_layer_set(layer_set);
            }

            zone.do_not_allow_tracks = ko.no_traces;
            zone.do_not_allow_vias = ko.no_vias;
            zone.do_not_allow_zone_fills = ko.no_copper;
            zone.do_not_allow_footprints = ko.no_components;
            zone.do_not_allow_pads = false;

            let type_name = match ko.keepout_type {
                pads::KeepoutType::All => "Keepout",
                pads::KeepoutType::Route => "RouteKeepout",
                pads::KeepoutType::Via => "ViaKeepout",
                pads::KeepoutType::Copper => "CopperKeepout",
                pads::KeepoutType::Placement => "PlacementKeepout",
            };

            keepout_index += 1;
            zone.name = format!("{type_name}_{keepout_index}");

            let mut ko_chain = ShapeLineChain::new();
            self.append_arc_points(&mut ko_chain, &ko.outline);

            if ko.outline.len() > 2 {
                let (first, last) = (&ko.outline[0], &ko.outline[ko.outline.len() - 1]);

                if (first.x - last.x).abs() > 0.001 || (first.y - last.y).abs() > 0.001 {
                    ko_chain.append_xy(self.scale_coord(first.x, true), self.scale_coord(first.y, false));
                }
            }

            ko_chain.set_closed(true);
            zone.outline.push(model_chain(&ko_chain));
            set_border_display_style(&mut zone);

            self.board.zones.push(zone.into());
        }
    }

    fn load_graphic_lines(&mut self) {
        let parser = self.parser;

        for graphic in &parser.graphic_lines {
            let pts = &graphic.points;

            let graphic_layer = self.get_mapped_layer(graphic.layer);

            if graphic_layer == UNDEFINED_LAYER {
                continue;
            }

            if pts.len() == 1 && pts[0].is_arc && (pts[0].arc.delta_angle - 360.0).abs() < 0.1 {
                let mut shape = Shape::new(ShapeType::Circle);
                let center = V2 { x: self.scale_coord(pts[0].arc.cx, true), y: self.scale_coord(pts[0].arc.cy, false) };
                let radius = self.scale_size(pts[0].arc.radius).max(self.min_object_size);
                shape.base.start = center;
                shape.base.end = V2 { x: center.x + radius, y: center.y };
                shape.base.stroke.width = self.scale_size(graphic.width);
                shape.set_layer(graphic_layer);
                self.board.drawings.push(Drawing::Shape(shape));
                continue;
            }

            if pts.len() < 2 {
                continue;
            }

            for i in 0..pts.len() - 1 {
                let (p1, p2) = (&pts[i], &pts[i + 1]);

                if (p1.x - p2.x).abs() < 0.001 && (p1.y - p2.y).abs() < 0.001 {
                    continue;
                }

                let mut shape = Shape::new(ShapeType::Segment);

                if p2.is_arc {
                    self.set_pcb_shape_arc(&mut shape, p1, p2);
                } else {
                    shape.base.start = V2 { x: self.scale_coord(p1.x, true), y: self.scale_coord(p1.y, false) };
                    shape.base.end = V2 { x: self.scale_coord(p2.x, true), y: self.scale_coord(p2.y, false) };
                }

                shape.base.stroke.width = self.scale_size(graphic.width);
                shape.set_layer(graphic_layer);
                self.board.drawings.push(Drawing::Shape(shape));
            }

            if graphic.closed && pts.len() > 2 {
                let (p_last, p_first) = (&pts[pts.len() - 1], &pts[0]);

                let needs_closing = (p_last.x - p_first.x).abs() > 0.001 || (p_last.y - p_first.y).abs() > 0.001;

                if needs_closing {
                    let mut shape = Shape::new(ShapeType::Segment);

                    if p_first.is_arc {
                        self.set_pcb_shape_arc(&mut shape, p_last, p_first);
                    } else {
                        shape.base.start = V2 { x: self.scale_coord(p_last.x, true), y: self.scale_coord(p_last.y, false) };
                        shape.base.end = V2 { x: self.scale_coord(p_first.x, true), y: self.scale_coord(p_first.y, false) };
                    }

                    shape.base.stroke.width = self.scale_size(graphic.width);
                    shape.set_layer(graphic_layer);
                    self.board.drawings.push(Drawing::Shape(shape));
                }
            }
        }
    }

    fn generate_drc_rules(&self, path: &Path, log: &mut WxLog) {
        let mut custom_rules = String::from("(version 1)\n");

        for dp in &self.parser.diff_pairs {
            if dp.name.is_empty() || (dp.gap <= 0.0 && dp.width <= 0.0) {
                continue;
            }

            let rule_name = format!("DiffPair_{}", from_utf8(&dp.name));

            if dp.gap > 0.0 && !dp.positive_net.is_empty() && !dp.negative_net.is_empty() {
                let pos_net = convert_inverted_net_name(&dp.positive_net);
                let neg_net = convert_inverted_net_name(&dp.negative_net);
                let gap_mm = dp.gap * self.scale_factor / MM_TO_NM;
                let gap_str = format!("{}mm", format_double2str(gap_mm));

                custom_rules.push_str(&format!(
                    "\n(rule \"{rule_name}_gap\"\n  (condition \"A.NetName == '{pos_net}' && B.NetName == '{neg_net}'\")\n  (constraint clearance (min {gap_str})))\n"
                ));
            }
        }

        if custom_rules.chars().count() > 15 {
            log.write_file(&path.with_extension("kicad_dru"), custom_rules.as_bytes());
        }
    }
}
