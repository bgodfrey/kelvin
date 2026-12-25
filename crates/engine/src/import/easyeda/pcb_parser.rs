// Port of KiCad 10.0.8 pcbnew/pcb_io/easyeda/pcb_io_easyeda_parser.cpp.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::io_error::IoError;
use crate::font::fontconfig::find_font_report;
use crate::font::strings::{escape_string, EscapeContext};
use crate::font::KICAD_FONT_NAME;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::util::ki_round;
use crate::geom::vector2d::V2D;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::fix_board_shape::connect_board_shapes;
use crate::pcb::footprint::{Footprint, LibId};
use crate::pcb::group::Group;
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::padstack::{DrillShape, PadShape, Primitive};
use crate::pcb::shape::{FillType, LineStyle, Shape, ShapeType, Stroke};
use crate::pcb::text::{Field, FieldId, Text};
use crate::pcb::track::{BoardTrack, Track, Via};
use crate::pcb::trigo::{EdaAngle, ANGLE_0, ANGLE_180};
use crate::pcb::units::mm_to_iu;
use crate::pcb::zone::{IslandRemovalMode, Zone, ZoneConnection};

use super::base::{arc_center, at, convert, wx_atoi, wx_split, ParserBase};
use super::common::{footprint_is_on_layer, footprint_layer_bbox, line_chain, set_poly_shape};
use super::structs::{json_string, json_string_map};

pub(super) const DIRECT_MODEL_UUID_KEY: &str = "JLC_3DModel";
pub(super) const MODEL_SIZE_KEY: &str = "JLC_3D_Size";
const DEFAULT_COURTYARD_WIDTH_MM: f64 = 0.05;

pub(super) fn shape_join_distance() -> i32 {
    mm_to_iu(1.5)
}

pub(super) fn hidden_text_size() -> V2 {
    V2::new(mm_to_iu(0.5), mm_to_iu(0.5))
}

pub fn scale_size(value: f64) -> f64 {
    f64::from(ki_round((value * 254000.0) / 100.0)) * 100.0
}

pub fn layer_to_ki(layer: &str) -> PcbLayerId {
    match wx_atoi(layer) {
        1 => F_CU,
        2 => B_CU,
        3 => F_SILKS,
        4 => B_SILKS,
        5 => F_PASTE,
        6 => B_PASTE,
        7 => F_MASK,
        8 => B_MASK,
        10 => EDGE_CUTS,
        11 => ECO1_USER,
        12 => DWGS_USER,
        13 => F_FAB,
        14 => B_FAB,
        15 => ECO2_USER,
        19 => F_FAB,
        id @ 21..=50 => PcbLayerId(IN1_CU.0 + 2 * (id - 21)),
        99 => user_layer(3),
        100 => user_layer(4),
        101 => user_layer(5),
        _ => USER_1,
    }
}

use crate::ctext::user_layer;

pub(super) fn rotate_point_d(x: &mut f64, y: &mut f64, angle: EdaAngle) {
    let angle = angle.normalized();
    let (px, py) = (*x, *y);
    let (nx, ny) = if angle == ANGLE_0 {
        (px, py)
    } else if angle == EdaAngle(90.0) {
        (py, -px)
    } else if angle == ANGLE_180 {
        (-px, -py)
    } else if angle == EdaAngle(270.0) {
        (-py, px)
    } else {
        let (sinus, cosinus) = (angle.sin(), angle.cos());
        (py * sinus + px * cosinus, py * cosinus - px * sinus)
    };
    *x = nx;
    *y = ny;
}

pub(super) fn iu_to_mm(value: f64) -> f64 {
    value / 1_000_000.0
}

pub(super) fn easyeda_to_kicad_lib_id(lib_name: &str, lib_reference: &str) -> LibId {
    let lib_reference = escape_string(lib_reference, EscapeContext::LibId);
    let key = if lib_name.is_empty() { lib_reference } else { format!("{lib_name}:{lib_reference}") };
    LibId::parse(&key)
}

pub enum Container<'a> {
    Board(&'a mut Board),
    Footprint(&'a mut Footprint, Option<&'a mut Board>),
}

impl Container<'_> {
    pub(super) fn board(&mut self) -> Option<&mut Board> {
        match self {
            Container::Board(board) => Some(board),
            Container::Footprint(_, board) => board.as_deref_mut(),
        }
    }

    pub(super) fn footprint(&mut self) -> Option<&mut Footprint> {
        match self {
            Container::Footprint(footprint, _) => Some(footprint),
            Container::Board(_) => None,
        }
    }

    pub(super) fn is_footprint(&self) -> bool {
        matches!(self, Container::Footprint(..))
    }

    pub(super) fn copper_layer_count(&mut self) -> i32 {
        self.board().map_or(32, |board| board.copper_layer_count)
    }

    pub(super) fn net(&mut self, name: &str) -> i32 {
        let Some(board) = self.board() else { return 0 };
        if name.is_empty() {
            return 0;
        }
        if let Some(code) = board.nets.iter().position(|net| net == name) {
            return code as i32;
        }
        board.nets.push(name.to_string());
        board.nets.len() as i32 - 1
    }

    pub(super) fn add_drawing(&mut self, drawing: Drawing) {
        match self {
            Container::Board(board) => board.drawings.push(drawing),
            Container::Footprint(footprint, _) => footprint.drawings.push(drawing),
        }
    }

    pub(super) fn add_zone(&mut self, zone: Zone) {
        match self {
            Container::Board(board) => board.zones.push(zone.into()),
            Container::Footprint(footprint, _) => footprint.zones.push(zone),
        }
    }

    pub(super) fn add_group(&mut self, group: Group) {
        match self {
            Container::Board(board) => board.groups.push(group),
            Container::Footprint(footprint, _) => footprint.groups.push(group),
        }
    }
}

pub(super) fn new_shape(kind: ShapeType) -> Shape {
    Shape::new(kind)
}

pub(super) fn set_filled(shape: &mut Shape, filled: bool) {
    shape.base.fill = if filled { FillType::FilledShape } else { FillType::NoFill };
}

pub(super) fn json_iter(value: &Value) -> Vec<&Value> {
    match value {
        Value::Array(items) => items.iter().collect(),
        Value::Object(map) => map.values().collect(),
        Value::Null => Vec::new(),
        other => vec![other],
    }
}

pub(super) fn new_group() -> Group {
    Group { name: String::new(), uuid: Kiid::random(), locked: false, lib_id: None, members: Vec::new() }
}

pub(super) fn new_zone() -> Zone {
    let mut zone = Zone::new();
    zone.net = 0;
    zone
}

pub(super) fn set_zone_layer(zone: &mut Zone, layer: PcbLayerId) {
    zone.set_layer_set(Lset::of(&[layer]));
}

pub(super) fn add_zone_polygon(zone: &mut Zone, polygon: &[ShapeLineChain]) {
    if zone.outline.is_empty() {
        zone.outline = polygon.iter().map(line_chain).collect();
    }
}

pub(super) fn set_filled_polys(zone: &mut Zone, layer: PcbLayerId, fill: &ShapePolySet) {
    let entry = zone.fills.entry(layer).or_default();
    entry.outlines = (0..fill.outline_count()).map(|index| line_chain(fill.coutline(index))).collect();
    entry.islands.clear();
}

pub struct PcbParser {
    pub base: ParserBase,
    pub loaded_fonts: Vec<String>,
    pub load_info: Vec<String>,
}

impl Default for PcbParser {
    fn default() -> PcbParser {
        PcbParser::new()
    }
}

impl PcbParser {
    pub fn new() -> PcbParser {
        PcbParser {
            base: ParserBase { rel_origin: V2D::new(0.0, 0.0), scale: scale_size },
            loaded_fonts: Vec::new(),
            load_info: Vec::new(),
        }
    }

    pub(super) fn get_font(&mut self, name: &str) {
        if name.starts_with(KICAD_FONT_NAME) || self.loaded_fonts.iter().any(|loaded| loaded == name) {
            return;
        }
        self.loaded_fonts.push(name.to_string());
        self.load_info.extend(find_font_report(name, false, false));
    }

    pub(super) fn convert_size(&self, value: &str) -> Result<f64, IoError> {
        self.base.convert_size(value)
    }

    pub(super) fn rel_x(&self, value: &str) -> Result<f64, IoError> {
        self.base.rel_pos_x_str(value)
    }

    pub(super) fn rel_y(&self, value: &str) -> Result<f64, IoError> {
        self.base.rel_pos_y_str(value)
    }

    pub(super) fn rel_xy(&self, x: &str, y: &str) -> Result<V2, IoError> {
        Ok(V2::new(ki_round(self.rel_x(x)?), ki_round(self.rel_y(y)?)))
    }

    pub(super) fn parse_polygon(&self, data: &str, max_error: i32) -> Result<Vec<ShapeLineChain>, IoError> {
        self.base.parse_line_chains(data, max_error, true)
    }

    pub fn parse_to_container(
        &mut self,
        container: &mut Container,
        param_map: &BTreeMap<String, String>,
        footprint_map: &mut BTreeMap<String, Footprint>,
        shapes: &[String],
    ) -> Result<(), IoError> {
        let easyeda_model_dir = "EASYEDA_MODELS";
        let kicad_model_prefix = format!("${{KIPRJMOD}}/{easyeda_model_dir}/");
        let default_accuracy = ShapeArc::default_accuracy_for_pcb();

        if let Some(footprint) = container.footprint() {
            let package = param_map.get("package").map_or("", String::as_str);
            footprint.fpid = easyeda_to_kicad_lib_id("", package);
        }

        for shape in shapes {
            let arr = wx_split(shape, '~');
            let el_type = at(&arr, 0);

            if el_type == "LIB" {
                let replaced = shape.replace("#@$", "\n");
                let mut parts = wx_split(&replaced, '\n');
                if parts.is_empty() {
                    continue;
                }
                let params_root = wx_split(&parts[0], '~');
                if params_root.len() < 4 {
                    continue;
                }
                let fp_origin = V2D::new(convert(&params_root[1])?, convert(&params_root[2])?);
                let param_parts = wx_split(&params_root[3], '`');
                let orientation =
                    if at(&params_root, 4).is_empty() { ANGLE_0 } else { EdaAngle(convert(at(&params_root, 4))?) };
                let layer = if at(&params_root, 7).is_empty() { 1 } else { convert(at(&params_root, 7))? as i32 };
                let mut inner_param_map = BTreeMap::new();
                let mut i = 1;
                while i < param_parts.len() {
                    inner_param_map.insert(param_parts[i - 1].clone(), param_parts[i].clone());
                    i += 2;
                }
                parts.remove(0);

                let pcb_origin = self.base.rel_origin;
                let Container::Board(board) = container else { continue };
                let mut fp =
                    self.parse_footprint(fp_origin, orientation, layer, Some(&mut **board), inner_param_map, footprint_map, &parts)?;
                self.base.rel_origin = pcb_origin;
                let delta = self.base.rel_pos_i(fp_origin);
                crate::core::pcb_item::move_footprint(&mut fp, delta);
                board.footprints.push(fp.into());
            } else if el_type == "TRACK" {
                let width = self.convert_size(at(&arr, 1))?;
                let layer = layer_to_ki(at(&arr, 2));
                let netname = at(&arr, 3).to_string();
                let data = wx_split(at(&arr, 4), ' ');
                let mut i = 3;
                while i < data.len() {
                    let start = V2D::new(self.rel_x(&data[i - 3])?, self.rel_y(&data[i - 2])?);
                    let end = V2D::new(self.rel_x(&data[i - 1])?, self.rel_y(&data[i])?);
                    if !container.is_footprint() && layer.is_copper() {
                        let net = container.net(&netname);
                        let track = Track {
                            start: super::base::to_v2(start),
                            mid: None,
                            end: super::base::to_v2(end),
                            width: width as i32,
                            layer,
                            has_solder_mask: false,
                            local_solder_mask_margin: None,
                            net,
                            locked: false,
                            uuid: Kiid::random(),
                        };
                        if let Container::Board(board) = container {
                            board.tracks.push(BoardTrack::Track(track));
                        }
                    } else {
                        let mut seg = new_shape(ShapeType::Segment);
                        seg.set_layer(layer);
                        seg.base.stroke.width = width as i32;
                        seg.base.start = super::base::to_v2(start);
                        seg.base.end = super::base::to_v2(end);
                        container.add_drawing(Drawing::Shape(seg));
                    }
                    i += 2;
                }
            } else if el_type == "CIRCLE" {
                let mut circle = new_shape(ShapeType::Circle);
                circle.base.stroke.width = self.convert_size(at(&arr, 4))? as i32;
                let layer = layer_to_ki(at(&arr, 5));
                circle.set_layer(layer);
                let center = V2D::new(self.rel_x(at(&arr, 1))?, self.rel_y(at(&arr, 2))?);
                let radius = self.convert_size(at(&arr, 3))?;
                let center = super::base::to_v2(center);
                circle.base.start = center;
                circle.base.end = center + V2::new(radius as i32, 0);
                if layer.is_copper() {
                    circle.net = container.net(at(&arr, 8));
                }
                container.add_drawing(Drawing::Shape(circle));
            } else if el_type == "RECT" {
                let mut rect = new_shape(ShapeType::Rectangle);
                rect.base.stroke.width = self.convert_size(at(&arr, 8))? as i32;
                let layer = layer_to_ki(at(&arr, 5));
                rect.set_layer(layer);
                set_filled(&mut rect, at(&arr, 9) != "none");
                let start = V2D::new(self.rel_x(at(&arr, 1))?, self.rel_y(at(&arr, 2))?);
                let size = V2D::new(self.convert_size(at(&arr, 3))?, self.convert_size(at(&arr, 4))?);
                rect.base.start = super::base::to_v2(start);
                rect.base.end = super::base::to_v2(V2D::new(start.x + size.x, start.y + size.y));
                if layer.is_copper() {
                    rect.net = container.net(at(&arr, 11));
                }
                container.add_drawing(Drawing::Shape(rect));
            } else if el_type == "ARC" {
                let mut arc = new_shape(ShapeType::Arc);
                arc.base.stroke.width = self.convert_size(at(&arr, 1))? as i32;
                let layer = layer_to_ki(at(&arr, 2));
                arc.set_layer(layer);
                if layer.is_copper() {
                    arc.net = container.net(at(&arr, 3));
                }
                let (mut arc_start, mut arc_end, rad, is_far, cw) = self.parse_svg_arc(at(&arr, 4))?;
                let center = arc_center(arc_start, arc_end, rad, is_far, cw);
                if !cw {
                    std::mem::swap(&mut arc_start, &mut arc_end);
                }
                arc.base.start = self.base.rel_pos_i(arc_start);
                arc.base.end = self.base.rel_pos_i(arc_end);
                arc.base.arc_center = self.base.rel_pos_i(center);
                container.add_drawing(Drawing::Shape(arc));
            } else if el_type == "DIMENSION" {
                let layer = layer_to_ki(at(&arr, 1));
                let line_width = self.convert_size(at(&arr, 7))? as i32;
                let shape_data = at(&arr, 2).trim_end();
                let chains = self.base.parse_line_chains(shape_data, default_accuracy, false)?;
                let mut group = new_group();
                group.name = "Dimension".to_string();
                for chain in &chains {
                    for seg_id in 0..chain.segment_count() {
                        let seg = chain.csegment(seg_id);
                        let mut dim_seg = new_shape(ShapeType::Segment);
                        dim_seg.set_layer(layer);
                        dim_seg.base.stroke.width = line_width;
                        dim_seg.base.start = seg.a;
                        dim_seg.base.end = seg.b;
                        group.members.push(dim_seg.uuid);
                        container.add_drawing(Drawing::Shape(dim_seg));
                    }
                }
                container.add_group(group);
            } else if el_type == "SOLIDREGION" {
                let layer = at(&arr, 1);
                let polygon = self.parse_polygon(at(&arr, 3).trim_end(), default_accuracy)?;
                if layer == "11" {
                    if !polygon.is_empty() {
                        let mut cutout = new_shape(ShapeType::Poly);
                        cutout.set_layer(EDGE_CUTS);
                        set_filled(&mut cutout, false);
                        cutout.base.stroke.width = mm_to_iu(0.1);
                        set_poly_shape(&mut cutout.base, &ShapePolySet::from_polygon(&polygon));
                        container.add_drawing(Drawing::Shape(cutout));
                    }
                } else {
                    let mut zone = new_zone();
                    let klayer = layer_to_ki(layer);
                    set_zone_layer(&mut zone, klayer);
                    if klayer.is_copper() {
                        zone.net = container.net(at(&arr, 2));
                    }
                    if !polygon.is_empty() {
                        add_zone_polygon(&mut zone, &polygon);
                    }
                    if at(&arr, 4).to_lowercase() == "cutout" {
                        zone.is_rule_area = true;
                        zone.do_not_allow_zone_fills = true;
                        zone.do_not_allow_tracks = false;
                        zone.do_not_allow_vias = false;
                        zone.do_not_allow_pads = false;
                        zone.do_not_allow_footprints = false;
                    } else {
                        let mut fill = ShapePolySet::new();
                        if !polygon.is_empty() {
                            fill.add_polygon(&polygon);
                        }
                        set_filled_polys(&mut zone, klayer, &fill);
                        zone.pad_connection = ZoneConnection::Full;
                        zone.is_filled = true;
                    }
                    zone.min_thickness = 0;
                    zone.clearance = 0;
                    zone.priority = 100;
                    container.add_zone(zone);
                }
            } else if el_type == "COPPERAREA" {
                let mut zone = new_zone();
                let layer = layer_to_ki(at(&arr, 2));
                set_zone_layer(&mut zone, layer);
                let netname = at(&arr, 3);
                if layer.is_copper() {
                    zone.net = container.net(netname);
                }
                zone.clearance = self.convert_size(at(&arr, 5))? as i32;
                zone.thermal_gap = zone.clearance;
                let polygon = self.parse_polygon(at(&arr, 4).trim_end(), default_accuracy)?;
                if !polygon.is_empty() {
                    add_zone_polygon(&mut zone, &polygon);
                }
                if at(&arr, 8) == "direct" {
                    zone.pad_connection = ZoneConnection::Full;
                }
                if at(&arr, 9) == "yes" {
                    zone.island_removal_mode = IslandRemovalMode::Never;
                }
                if let Ok(polys) = serde_json::from_str::<Value>(at(&arr, 10)) {
                    let mut fill = ShapePolySet::new();
                    let mut parsed = true;
                    'polys: for poly_data in json_iter(&polys) {
                        for contour in json_iter(poly_data) {
                            let Value::String(contour) = contour else {
                                parsed = false;
                                break 'polys;
                            };
                            let chains = self.parse_polygon(contour, default_accuracy)?;
                            if let Some(first) = chains.first() {
                                fill.append_set(&ShapePolySet::from_outline(first));
                            }
                        }
                    }
                    if parsed {
                        fill.fracture(true);
                        set_filled_polys(&mut zone, layer, &fill);
                        zone.is_filled = true;
                    }
                }
                zone.priority = (100 - wx_atoi(at(&arr, 13))) as u32;
                if at(&arr, 17) == "none" {
                    zone.min_thickness = 0;
                } else {
                    zone.min_thickness = mm_to_iu(0.03).max(self.convert_size(at(&arr, 1))? as i32);
                }
                if arr.len() > 18 {
                    zone.thermal_spoke_width = (self.convert_size(at(&arr, 18))? as i32).max(zone.min_thickness);
                } else {
                    zone.thermal_spoke_width = zone.min_thickness;
                }
                container.add_zone(zone);
            } else if el_type == "SVGNODE" {
                let node: Value =
                    serde_json::from_str(at(&arr, 1)).map_err(|error| IoError::new(format!("[json.exception.parse_error] {error}")))?;
                let missing = |key: &str| IoError::new(format!("[json.exception.out_of_range.403] key '{key}' not found"));
                let node_type = node.get("nodeType").ok_or_else(|| missing("nodeType"))?;
                let node_type = node_type.as_f64().ok_or_else(|| IoError::new("[json.exception.type_error.302] type must be number"))? as i32;
                let layer = json_string(node.get("layerid").ok_or_else(|| missing("layerid"))?)?;
                let klayer = layer_to_ki(&layer);
                if node_type != 1 {
                    return Err(IoError::new(format!("Unknown SVGNODE nodeType {node_type}")));
                }
                let attributes = json_string_map(node.get("attrs").ok_or_else(|| missing("attrs"))?)?;
                if layer == "19" {
                    let Some(footprint) = container.footprint() else { continue };
                    self.parse_3d_model(footprint, &attributes, &kicad_model_prefix)?;
                } else if let Some(data) = attributes.get("d") {
                    let mut max_error = default_accuracy;
                    if data.chars().count() >= 8000 {
                        max_error *= 10;
                    }
                    let chains = self.parse_polygon(data.trim_end(), max_error)?;
                    let mut poly_set = ShapePolySet::new();
                    if !chains.is_empty() {
                        poly_set.add_polygon(&chains);
                    }
                    poly_set.rebuild_holes_from_contours();
                    let mut group = if poly_set.outline_count() > 1 { Some(new_group()) } else { None };
                    for polygon in poly_set.cpolygons() {
                        let mut svg_shape = new_shape(ShapeType::Poly);
                        set_filled(&mut svg_shape, true);
                        set_poly_shape(&mut svg_shape.base, &ShapePolySet::from_polygon(polygon));
                        svg_shape.set_layer(klayer);
                        svg_shape.base.stroke.width = 0;
                        if let Some(group) = &mut group {
                            group.members.push(svg_shape.uuid);
                        }
                        container.add_drawing(Drawing::Shape(svg_shape));
                    }
                    if let Some(group) = group {
                        container.add_group(group);
                    }
                }
            } else if el_type == "TEXT" {
                self.parse_text(container, &arr)?;
            } else if el_type == "VIA" {
                let center = self.rel_xy(at(&arr, 1), at(&arr, 2))?;
                let kdia = self.convert_size(at(&arr, 3))? as i32;
                let kdrill = (self.convert_size(at(&arr, 5))? * 2.0) as i32;
                let copper_layers = container.copper_layer_count();
                if let Some(footprint) = container.footprint() {
                    let mut pad = Pad::new(footprint.pos, copper_layers);
                    pad.net = 0;
                    pad.pos = center;
                    pad.padstack.layer_set = Pad::pth_mask();
                    pad.set_attribute(PadAttrib::Pth);
                    pad.padstack.copper_layer_mut(F_CU).shape.shape = PadShape::Circle;
                    pad.padstack.set_size(V2::new(kdia, kdia), F_CU);
                    pad.padstack.drill.shape = DrillShape::Circle;
                    pad.padstack.drill.size = V2::new(kdrill, kdrill);
                    footprint.pads.push(pad);
                } else {
                    let mut via = Via::new();
                    via.pos = center;
                    via.padstack.set_size(V2::new(kdia, kdia), F_CU);
                    via.net = container.net(at(&arr, 4));
                    via.padstack.drill.size = V2::new(kdrill, kdrill);
                    if let Container::Board(board) = container {
                        board.tracks.push(BoardTrack::Via(via));
                    }
                }
            } else if el_type == "HOLE" {
                let center = self.rel_xy(at(&arr, 1), at(&arr, 2))?;
                let kdia = (self.convert_size(at(&arr, 3))? * 2.0) as i32;
                let hole_uuid = at(&arr, 4).to_string();
                let copper_layers = container.copper_layer_count();
                let mut pad = Pad::new(V2::default(), copper_layers);
                pad.net = 0;
                pad.pos = center;
                pad.padstack.layer_set = unplated_hole_mask();
                pad.set_attribute(PadAttrib::Npth);
                pad.padstack.copper_layer_mut(F_CU).shape.shape = PadShape::Circle;
                pad.padstack.set_size(V2::new(kdia, kdia), F_CU);
                pad.padstack.drill.shape = DrillShape::Circle;
                pad.padstack.drill.size = V2::new(kdia, kdia);
                self.add_pad(container, pad, center, &format!("Hole_{hole_uuid}"));
            } else if el_type == "PAD" {
                self.parse_pad(container, &arr)?;
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn parse_footprint(
        &mut self,
        origin: V2D,
        orientation: EdaAngle,
        layer: i32,
        parent: Option<&mut Board>,
        params: BTreeMap<String, String>,
        footprint_map: &mut BTreeMap<String, Footprint>,
        shapes: &[String],
    ) -> Result<Footprint, IoError> {
        let mut footprint = Footprint::new();
        if layer == 2 {
            footprint.layer = B_CU;
            footprint.set_orientation(orientation - ANGLE_180);
        } else {
            footprint.layer = F_CU;
            footprint.set_orientation(orientation);
        }
        let package = params.get("package").cloned().unwrap_or_default();
        value_field(&mut footprint).text.base.text = package;
        self.base.rel_origin = origin;

        let board_copy;
        let max_error;
        {
            let mut container = Container::Footprint(&mut footprint, parent);
            self.parse_to_container(&mut container, &params, footprint_map, shapes)?;
            let Container::Footprint(_, parent) = container else { unreachable!() };
            max_error = parent.as_ref().map_or(5000, |board| board.design.max_error);
            board_copy = parent.as_ref().map(|board| Board { nets: board.nets.clone(), ..Board::default() });
        }

        add_courtyard_and_reference(&mut footprint, &board_copy.unwrap_or_default(), max_error);
        Ok(footprint)
    }

    pub fn parse_board(
        &mut self,
        board: &mut Board,
        origin: V2D,
        footprint_map: &mut BTreeMap<String, Footprint>,
        shapes: &[String],
    ) -> Result<(), IoError> {
        self.base.rel_origin = origin;
        self.parse_to_container(&mut Container::Board(board), &BTreeMap::new(), footprint_map, shapes)?;
        let edge_indices: Vec<usize> = board
            .drawings
            .iter()
            .enumerate()
            .filter(|(_, drawing)| matches!(drawing, Drawing::Shape(shape) if shape.layer_set().contains(EDGE_CUTS)))
            .map(|(index, _)| index)
            .collect();
        connect_drawing_shapes(&mut board.drawings, &edge_indices);
        Ok(())
    }
}

pub fn add_courtyard_and_reference(footprint: &mut Footprint, board: &Board, max_error: i32) {
    let edge_indices: Vec<usize> = footprint
        .drawings
        .iter()
        .enumerate()
        .filter(|(_, drawing)| matches!(drawing, Drawing::Shape(shape) if shape.layer_set().contains(EDGE_CUTS)))
        .map(|(index, _)| index)
        .collect();
    connect_drawing_shapes(&mut footprint.drawings, &edge_indices);

    if !footprint_is_on_layer(footprint, F_CRTYD) {
        let mut bbox = footprint_layer_bbox(board, footprint, Lset::of(&[F_CU, F_FAB, F_PASTE, F_MASK, EDGE_CUTS]), max_error);
        bbox.inflate_by(mm_to_iu(0.25));
        let mut shape = new_shape(ShapeType::Rectangle);
        shape.base.stroke.width = mm_to_iu(DEFAULT_COURTYARD_WIDTH_MM);
        shape.set_layer(F_CRTYD);
        shape.base.start = bbox.origin();
        shape.base.end = bbox.end();
        footprint.drawings.push(Drawing::Shape(shape));
    }

    let has_fab_ref = footprint.drawings.iter().any(|drawing| match drawing {
        Drawing::Text(text) => text.layer == F_FAB && text.base.text == "${REFERENCE}",
        _ => false,
    });
    if !has_fab_ref {
        let mut ref_text = Text::new_in_footprint(footprint.pos, footprint.layer);
        ref_text.layer = F_FAB;
        ref_text.base.set_text_size(V2::new(mm_to_iu(0.5), mm_to_iu(0.5)));
        ref_text.base.stroke_width = mm_to_iu(0.1);
        ref_text.base.text = "${REFERENCE}".to_string();
        footprint.drawings.push(Drawing::Text(Box::new(ref_text)));
    }
}

pub fn connect_drawing_shapes(drawings: &mut [Drawing], indices: &[usize]) {
    let mut shapes: Vec<_> = indices
        .iter()
        .map(|&index| match &drawings[index] {
            Drawing::Shape(shape) => shape.base.clone(),
            _ => unreachable!("only shapes are chained"),
        })
        .collect();
    connect_board_shapes(&mut shapes, shape_join_distance());
    for (&index, shape) in indices.iter().zip(shapes) {
        if let Drawing::Shape(target) = &mut drawings[index] {
            target.base = shape;
        }
    }
}

pub(super) fn value_field(footprint: &mut Footprint) -> &mut Field {
    footprint.fields.iter_mut().find(|f| f.id == FieldId::Value).expect("mandatory fields exist")
}

pub(crate) fn add_hidden_user_field(footprint: &mut Footprint, name: &str, value: &str) {
    let mut text = Text::new_in_footprint(footprint.pos, footprint.layer);
    text.layer = CMTS_USER;
    text.base.visible = false;
    text.base.text = value.to_string();
    let ordinal = footprint.next_field_ordinal();
    footprint.fields.push(Field { text, id: FieldId::User, ordinal, name: name.to_string() });
}

pub fn smd_mask() -> Lset {
    Lset::of(&[F_CU, F_PASTE, F_MASK])
}

pub fn unplated_hole_mask() -> Lset {
    Lset::of(&[F_CU, B_CU, F_MASK, B_MASK])
}

pub fn add_primitive_poly(pad: &mut Pad, chain: &ShapeLineChain) {
    let mut poly_no_hole = ShapePolySet::new();
    poly_no_hole.append_set(&ShapePolySet::from_outline(chain));
    if poly_no_hole.has_holes() {
        poly_no_hole.fracture(true);
    }
    for index in 0..poly_no_hole.outline_count() {
        let mut item = Shape::new(ShapeType::Poly);
        item.base.fill = FillType::FilledShape;
        item.base.poly = vec![vec![line_chain(poly_no_hole.coutline(index))]];
        item.base.stroke = Stroke::new(0, LineStyle::Solid);
        pad.padstack.copper_layer_mut(F_CU).custom_shapes.push(Primitive { shape: item, proxy: false });
    }
}
