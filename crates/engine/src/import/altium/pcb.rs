// Port of KiCad 10.0.8 pcbnew/pcb_io/altium/altium_pcb.cpp: the importer state, the parse order, the layer mapping
// and the fix-ups after the last stream.

use std::collections::BTreeMap;

use crate::io_error::IoError;
use crate::import::common::layer_mapping::LayerMapping;
use crate::geom::shape_arc::ShapeArc as GeomArc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::board_bbox::board_edges_bbox;
use crate::pcb::export::{Reporter, Severity};
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::net_settings::NetSettings;
use crate::pcb::shape::{PolySet, ShapeType};
use crate::pcb::track::BoardTrack;
use crate::core::pcb_item::{move_drawing, move_footprint, move_zone};
use crate::pcb::dimension::DimensionKind;
use crate::pcb::trigo::calc_arc_center;
use crate::pcb::zone::ZoneFill;
use crate::pcb::units::{ki_round, mm_to_iu, IU_PER_MILS};

use super::binary_parser::{format_path, AltiumBinaryParser};
use super::parser_pcb::*;
use super::parser_pcb_records::{AFill6, AArc6, ARegion6, ATrack6, AVia6};
use super::pcb_compound_file::AltiumPcbCompoundFile;
use super::Log;

pub const BOLD_FACTOR: f64 = 1.75;
pub const ALTIUM_TOP_PADSTACK_IDX: usize = 0;
pub const ALTIUM_MID1_PADSTACK_IDX: usize = 1;
pub const ALTIUM_MID2_PADSTACK_IDX: usize = 2;
pub const ALTIUM_BOTTOM_PADSTACK_IDX: usize = 31;
pub const ALTIUM_PADSTACK_IDX_COUNT: i32 = 32;
pub const MAX_USER_DEFINED_LAYERS: i32 = 45;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AltiumPcbDir {
    FileHeader,
    Arcs6,
    Board6,
    BoardRegions,
    Classes6,
    ComponentBodies6,
    Components6,
    Dimensions6,
    ExtendPrimitiveInformation,
    Fills6,
    Models,
    Nets6,
    Pads6,
    Polygons6,
    Regions6,
    Rules6,
    ShapeBasedRegions6,
    SmartUnions,
    Texts6,
    Tracks6,
    UnionNames,
    Vias6,
    WideStrings6,
}

impl AltiumPcbDir {
    pub fn enum_name(self) -> &'static str {
        match self {
            AltiumPcbDir::FileHeader => "FILE_HEADER",
            AltiumPcbDir::Arcs6 => "ARCS6",
            AltiumPcbDir::Board6 => "BOARD6",
            AltiumPcbDir::BoardRegions => "BOARDREGIONS",
            AltiumPcbDir::Classes6 => "CLASSES6",
            AltiumPcbDir::ComponentBodies6 => "COMPONENTBODIES6",
            AltiumPcbDir::Components6 => "COMPONENTS6",
            AltiumPcbDir::Dimensions6 => "DIMENSIONS6",
            AltiumPcbDir::ExtendPrimitiveInformation => "EXTENDPRIMITIVEINFORMATION",
            AltiumPcbDir::Fills6 => "FILLS6",
            AltiumPcbDir::Models => "MODELS",
            AltiumPcbDir::Nets6 => "NETS6",
            AltiumPcbDir::Pads6 => "PADS6",
            AltiumPcbDir::Polygons6 => "POLYGONS6",
            AltiumPcbDir::Regions6 => "REGIONS6",
            AltiumPcbDir::Rules6 => "RULES6",
            AltiumPcbDir::ShapeBasedRegions6 => "SHAPEBASEDREGIONS6",
            AltiumPcbDir::SmartUnions => "SMARTUNIONS",
            AltiumPcbDir::Texts6 => "TEXTS6",
            AltiumPcbDir::Tracks6 => "TRACKS6",
            AltiumPcbDir::UnionNames => "UNIONNAMES",
            AltiumPcbDir::Vias6 => "VIAS6",
            AltiumPcbDir::WideStrings6 => "WIDESTRINGS6",
        }
    }
}

#[derive(Debug, Clone)]
pub struct EmbeddedModelData {
    pub modelname: String,
    pub rotation: [f64; 3],
    pub z_offset: f64,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone)]
pub enum CopperFallback {
    Arc(AArc6, PcbLayerId),
    Track(ATrack6, PcbLayerId),
    Fill(AFill6, PcbLayerId),
    Region(usize, ARegion6, PcbLayerId, i32),
}

pub struct PendingComponentCopper {
    pub footprint: usize,
    pub layer: PcbLayerId,
    pub netcode: i32,
    pub shape: Option<crate::pcb::shape::Shape>,
    pub fallback: CopperFallback,
}

pub fn is_altium_layer_copper(layer: u32) -> bool {
    (layer::TOP_LAYER..=layer::BOTTOM_LAYER).contains(&layer) || layer == layer::MULTI_LAYER
}

pub fn is_altium_layer_a_plane(layer: u32) -> bool {
    (layer::INTERNAL_PLANE_1..=layer::INTERNAL_PLANE_16).contains(&layer)
}

pub fn altium_unnamed_net_name(board: &Board, counter: &mut i32) -> String {
    loop {
        *counter += 1;
        let name = format!("__ALTIUM_UNNAMED_NET_{counter}");
        if !board.nets.iter().any(|net| *net == name) {
            return name;
        }
    }
}

pub fn is_altium_scope_all(expr: &str) -> bool {
    expr.to_lowercase() == "all"
}

pub fn get_altium_netclass_scope_name(rule: &ARule6) -> Option<String> {
    const PREFIX: &str = "InNetClass('";
    let expr = &rule.scope1expr;
    if !is_altium_scope_all(&rule.scope2expr) || !expr.starts_with(PREFIX) || !expr.ends_with("')") {
        return None;
    }
    let chars: Vec<char> = expr.chars().collect();
    let prefix_len = PREFIX.chars().count();
    let len = chars.len().saturating_sub(prefix_len + 2);
    let name: String = chars.iter().skip(prefix_len).take(len).collect();
    (!name.is_empty()).then_some(name)
}

pub fn apply_altium_netclass_rules<'r>(
    rules_by_kind: &'r BTreeMap<AltiumRuleKind, Vec<ARule6>>,
    net_settings: &mut NetSettings,
    unresolved: &mut Vec<&'r ARule6>,
) {
    use crate::pcb::netclass::Param;
    for (kind, rules) in rules_by_kind {
        if !matches!(kind, AltiumRuleKind::Clearance | AltiumRuleKind::Width | AltiumRuleKind::RoutingVias) {
            continue;
        }
        let mut applied = std::collections::BTreeSet::new();
        for rule in rules {
            if !rule.enabled {
                continue;
            }
            let Some(netclass_name) = get_altium_netclass_scope_name(rule) else { continue };
            let Some(netclass) = net_settings.net_classes.get_mut(&netclass_name) else {
                unresolved.push(rule);
                continue;
            };
            if !applied.insert(netclass_name) {
                continue;
            }
            let parent = netclass.name();
            let param = |value: i32| Param { value: Some(value), parent: parent.clone() };
            match kind {
                AltiumRuleKind::Clearance => netclass.clearance = param(rule.clearance_gap),
                AltiumRuleKind::Width => netclass.track_width = param(rule.preferred_width),
                AltiumRuleKind::RoutingVias => {
                    netclass.via_diameter = param(rule.width);
                    netclass.via_drill = param(rule.hole_width);
                }
                _ => {}
            }
        }
    }
}

pub fn shape_line_chain_from_altium_vertices(vertices: &[AltiumVertice]) -> ShapeLineChain {
    let mut line = ShapeLineChain::new();
    for vertex in vertices {
        if vertex.is_round {
            let mut angle = crate::geom::eda_angle::EdaAngle::degrees(vertex.endangle - vertex.startangle);
            angle.normalize();
            let start_radiant = vertex.startangle.to_radians();
            let end_radiant = vertex.endangle.to_radians();
            let radius = f64::from(vertex.radius);
            let arc_start_offset = V2 { x: ki_round(start_radiant.cos() * radius), y: ki_round(-start_radiant.sin() * radius) };
            let arc_end_offset = V2 { x: ki_round(end_radiant.cos() * radius), y: ki_round(-end_radiant.sin() * radius) };
            let arc_start = vertex.center + arc_start_offset;
            let arc_end = vertex.center + arc_end_offset;
            let is_short = arc_start.distance(arc_end) < f64::from(mm_to_iu(0.001)) || angle.as_degrees() < 0.2;
            if arc_start.distance(vertex.position) < arc_end.distance(vertex.position) {
                if !is_short {
                    line.append_arc(&GeomArc::from_center(vertex.center, arc_start, -angle, 0));
                } else {
                    line.append(arc_start, false);
                    line.append(arc_end, false);
                }
            } else if !is_short {
                line.append_arc(&GeomArc::from_center(vertex.center, arc_end, angle, 0));
            } else {
                line.append(arc_end, false);
                line.append(arc_start, false);
            }
        } else {
            line.append(vertex.position, false);
        }
    }
    line.set_closed(true);
    line
}

pub use crate::import::common::chain::line_chain as file_chain;

pub fn file_poly_set(set: &ShapePolySet) -> PolySet {
    set.cpolygons().iter().map(|polygon| polygon.iter().map(file_chain).collect()).collect()
}

pub fn set_poly_shape(mut poly: ShapePolySet) -> PolySet {
    if (0..poly.outline_count()).any(|index| poly.hole_count(index) > 0) {
        poly.fracture(true);
    }
    file_poly_set(&poly)
}

pub struct AltiumPcb<'a> {
    pub board: &'a mut Board,
    pub has_board: bool,
    pub net_settings: NetSettings,
    pub net_classes_loaded: bool,
    pub has_reporter: bool,
    pub layer_mapping: LayerMapping,
    pub reporter: Reporter,
    pub(super) log: Log,
    pub(super) components: Vec<usize>,
    pub(super) polygons: Vec<Option<usize>>,
    pub(super) radial_dimensions: Vec<usize>,
    pub(super) unicode_strings: BTreeMap<u32, String>,
    pub(super) altium_to_kicad_netcodes: Vec<i32>,
    pub(super) schematic_net_names: BTreeMap<String, String>,
    pub(super) layermap: BTreeMap<u32, PcbLayerId>,
    pub(super) layer_names: BTreeMap<u32, String>,
    pub(super) padstack_layer_index: BTreeMap<PcbLayerId, i32>,
    pub(super) embedded_models: BTreeMap<String, EmbeddedModelData>,
    pub(super) rules: BTreeMap<AltiumRuleKind, Vec<ARule6>>,
    pub(super) extended_primitive_information_maps: BTreeMap<i32, BTreeMap<i32, Vec<AExtendedPrimitiveInformation>>>,
    pub(super) tuning_unions: Vec<ASmartUnion6>,
    pub(super) union_names: BTreeMap<u32, String>,
    pub(super) union_to_board_items: BTreeMap<i32, Vec<usize>>,
    pub(super) pending_component_copper: Vec<PendingComponentCopper>,
    pub(super) pending_component_vias: Vec<(usize, AVia6)>,
    pub(super) outer_plane: BTreeMap<u32, usize>,
    pub(super) library: String,
    pub(super) footprint_name: String,
    pub(super) highest_pour_index: i32,
    pub(super) polygon_fills: BTreeMap<(usize, PcbLayerId), ShapePolySet>,
}

const PARSER_ORDER: [(bool, AltiumPcbDir); 23] = [
    (true, AltiumPcbDir::FileHeader),
    (true, AltiumPcbDir::Board6),
    (false, AltiumPcbDir::ExtendPrimitiveInformation),
    (true, AltiumPcbDir::Components6),
    (false, AltiumPcbDir::Models),
    (true, AltiumPcbDir::ComponentBodies6),
    (true, AltiumPcbDir::Nets6),
    (true, AltiumPcbDir::Classes6),
    (true, AltiumPcbDir::Rules6),
    (true, AltiumPcbDir::Dimensions6),
    (true, AltiumPcbDir::Polygons6),
    (true, AltiumPcbDir::Arcs6),
    (true, AltiumPcbDir::Pads6),
    (true, AltiumPcbDir::Vias6),
    (true, AltiumPcbDir::Tracks6),
    (false, AltiumPcbDir::SmartUnions),
    (false, AltiumPcbDir::UnionNames),
    (false, AltiumPcbDir::WideStrings6),
    (true, AltiumPcbDir::Texts6),
    (true, AltiumPcbDir::Fills6),
    (false, AltiumPcbDir::BoardRegions),
    (true, AltiumPcbDir::ShapeBasedRegions6),
    (true, AltiumPcbDir::Regions6),
];

impl<'a> AltiumPcb<'a> {
    pub fn new(board: &'a mut Board, has_board: bool, library: &str, footprint_name: &str) -> AltiumPcb<'a> {
        AltiumPcb {
            board,
            has_board,
            net_settings: NetSettings::default(),
            net_classes_loaded: false,
            has_reporter: true,
            layer_mapping: LayerMapping::default(),
            reporter: Reporter::default(),
            log: Log::new(),
            components: Vec::new(),
            polygons: Vec::new(),
            radial_dimensions: Vec::new(),
            unicode_strings: BTreeMap::new(),
            altium_to_kicad_netcodes: Vec::new(),
            schematic_net_names: BTreeMap::new(),
            layermap: BTreeMap::new(),
            layer_names: BTreeMap::new(),
            padstack_layer_index: BTreeMap::new(),
            embedded_models: BTreeMap::new(),
            rules: BTreeMap::new(),
            extended_primitive_information_maps: BTreeMap::new(),
            tuning_unions: Vec::new(),
            union_names: BTreeMap::new(),
            union_to_board_items: BTreeMap::new(),
            pending_component_copper: Vec::new(),
            pending_component_vias: Vec::new(),
            outer_plane: BTreeMap::new(),
            library: library.to_string(),
            footprint_name: footprint_name.to_string(),
            highest_pour_index: 0,
            polygon_fills: BTreeMap::new(),
        }
    }

    pub(super) fn report(&mut self, message: impl Into<String>, severity: Severity) {
        if self.has_reporter {
            self.reporter.report(message.into(), severity);
        }
    }

    pub(super) fn drain_log(&mut self) {
        for message in std::mem::take(&mut self.log) {
            self.reporter.report(message, Severity::Error);
        }
    }

    pub fn get_kicad_layer(&self, altium_layer: u32) -> PcbLayerId {
        if let Some(layer) = self.layermap.get(&altium_layer) {
            return *layer;
        }
        if (layer::V7_MECHANICAL_17..=layer::V7_MECHANICAL_LAST).contains(&altium_layer) {
            let altium_ord = altium_layer as i32 - layer::V7_MECHANICAL_1 as i32;
            if altium_ord + 1 > MAX_USER_DEFINED_LAYERS {
                return UNDEFINED_LAYER;
            }
            return PcbLayerId(USER_1.0 + altium_ord * 2);
        }
        match altium_layer {
            layer::TOP_LAYER => F_CU,
            l if (layer::MID_LAYER_1..=layer::MID_LAYER_30).contains(&l) => PcbLayerId(IN1_CU.0 + 2 * (l - layer::MID_LAYER_1) as i32),
            layer::BOTTOM_LAYER => B_CU,
            layer::TOP_OVERLAY => F_SILKS,
            layer::BOTTOM_OVERLAY => B_SILKS,
            layer::TOP_PASTE => F_PASTE,
            layer::BOTTOM_PASTE => B_PASTE,
            layer::TOP_SOLDER => F_MASK,
            layer::BOTTOM_SOLDER => B_MASK,
            layer::DRILL_GUIDE => DWGS_USER,
            layer::KEEP_OUT_LAYER => MARGIN,
            l if (layer::MECHANICAL_1..=layer::MECHANICAL_16).contains(&l) => PcbLayerId(USER_1.0 + 2 * (l - layer::MECHANICAL_1) as i32),
            layer::DRILL_DRAWING => DWGS_USER,
            _ => UNDEFINED_LAYER,
        }
    }

    pub fn copper_layer_count(&self) -> i32 {
        if self.has_board { self.board.copper_layer_count } else { 32 }
    }

    pub fn get_kicad_layers_to_iterate(&self, altium_layer: u32) -> Vec<PcbLayerId> {
        if altium_layer == layer::MULTI_LAYER || altium_layer == layer::KEEP_OUT_LAYER {
            return copper_stack(self.copper_layer_count())
                .into_iter()
                .filter(|layer| !self.has_board || self.board.is_layer_enabled(*layer))
                .collect();
        }
        let klayer = self.get_kicad_layer(altium_layer);
        if klayer == UNDEFINED_LAYER { Vec::new() } else { vec![klayer] }
    }

    pub(super) fn helper_get_footprint(&self, component: u16) -> Result<usize, IoError> {
        if component == ALTIUM_COMPONENT_NONE || self.components.len() <= component as usize {
            return Err(IoError::new(format!(
                "Component creator tries to access component id {} of {} existing components",
                component,
                self.components.len()
            )));
        }
        Ok(self.components[component as usize])
    }

    pub(super) fn get_net_code(&self, id: u16) -> Result<i32, IoError> {
        if id == ALTIUM_NET_UNCONNECTED {
            Ok(0)
        } else if id as usize >= self.altium_to_kicad_netcodes.len() {
            Err(IoError::new(format!(
                "Netcode with id {} does not exist. Only {} nets are known",
                id,
                self.altium_to_kicad_netcodes.len()
            )))
        } else {
            Ok(self.altium_to_kicad_netcodes[id as usize])
        }
    }

    pub(super) fn get_rule_default(&self, kind: AltiumRuleKind) -> Option<&ARule6> {
        self.rules
            .get(&kind)?
            .iter()
            .find(|rule| rule.enabled && is_altium_scope_all(&rule.scope1expr) && is_altium_scope_all(&rule.scope2expr))
    }

    pub(super) fn get_rule_for_polygon(&self, kind: AltiumRuleKind) -> Option<&ARule6> {
        let rules = self.rules.get(&kind)?;
        select_altium_polygon_rule(rules).or_else(|| self.get_rule_default(kind))
    }

    pub fn parse(&mut self, file: &mut AltiumPcbCompoundFile, mapping: &BTreeMap<AltiumPcbDir, &str>) -> Result<(), IoError> {
        if let Some(board_dir) = mapping.get(&AltiumPcbDir::Board6) && file.file.find_stream(&[board_dir, "Data"])?.is_none() {
            return Err(IoError::new(
                "This file does not appear to be in a valid PCB Binary Version 6.0 format. In Altium Designer, make sure to save as \"PCB Binary Files (*.PcbDoc)\".",
            ));
        }
        for (is_required, directory) in PARSER_ORDER {
            let Some(mapped_directory) = mapping.get(&directory) else { continue };
            let mut mapped_file = vec![*mapped_directory];
            if directory != AltiumPcbDir::FileHeader {
                mapped_file.push("Data");
            }
            match file.file.find_stream(&mapped_file)? {
                Some(entry) => {
                    let mut reader = AltiumBinaryParser::from_stream(&file.file, &entry)?;
                    match directory {
                        AltiumPcbDir::FileHeader => self.parse_file_header(&mut reader),
                        AltiumPcbDir::Board6 => self.parse_board6_data(&mut reader)?,
                        AltiumPcbDir::ExtendPrimitiveInformation => self.parse_extended_primitive_information_data(&mut reader)?,
                        AltiumPcbDir::Components6 => self.parse_components6_data(&mut reader)?,
                        AltiumPcbDir::Models => self.parse_models_data(file, &mut reader, &[mapped_directory])?,
                        AltiumPcbDir::ComponentBodies6 => self.parse_components_bodies6_data(&mut reader)?,
                        AltiumPcbDir::Nets6 => self.parse_nets6_data(&mut reader)?,
                        AltiumPcbDir::Classes6 => self.parse_classes6_data(&mut reader)?,
                        AltiumPcbDir::Rules6 => self.parse_rules6_data(&mut reader)?,
                        AltiumPcbDir::Dimensions6 => self.parse_dimensions6_data(&mut reader)?,
                        AltiumPcbDir::Polygons6 => self.parse_polygons6_data(&mut reader)?,
                        AltiumPcbDir::Arcs6 => self.parse_arcs6_data(&mut reader)?,
                        AltiumPcbDir::Pads6 => self.parse_pads6_data(&mut reader)?,
                        AltiumPcbDir::Vias6 => self.parse_vias6_data(&mut reader)?,
                        AltiumPcbDir::Tracks6 => self.parse_tracks6_data(&mut reader)?,
                        AltiumPcbDir::SmartUnions => self.parse_smart_unions6_data(&mut reader)?,
                        AltiumPcbDir::UnionNames => self.parse_union_names_data(&mut reader)?,
                        AltiumPcbDir::WideStrings6 => self.parse_wide_strings6_data(&mut reader)?,
                        AltiumPcbDir::Texts6 => self.parse_texts6_data(&mut reader)?,
                        AltiumPcbDir::Fills6 => self.parse_fills6_data(&mut reader)?,
                        AltiumPcbDir::BoardRegions => self.parse_board_regions_data(&mut reader)?,
                        AltiumPcbDir::ShapeBasedRegions6 => self.parse_shape_based_regions6_data(&mut reader)?,
                        AltiumPcbDir::Regions6 => self.parse_regions6_data(&mut reader)?,
                    }
                }
                None if is_required => {
                    let message = format!(
                        "File not found: '{}' for directory '{}'.",
                        format_path(&mapped_file),
                        directory.enum_name()
                    );
                    self.report(message, Severity::Error);
                }
                None => {}
            }
        }
        self.finish_parse()
    }

    pub(super) fn finish_parse(&mut self) -> Result<(), IoError> {
        self.helper_set_footprint_mounting_styles();
        self.helper_fold_component_copper_into_pads()?;
        self.helper_create_tuning_patterns();
        self.helper_set_footprint_stackups();
        self.fix_zone_priorities();
        self.fracture_zone_fills();
        self.fix_radial_dimensions();
        self.center_board();
        Ok(())
    }

    fn fix_zone_priorities(&mut self) {
        for index in self.polygons.iter().flatten() {
            let zone = &mut self.board.zones[*index];
            if zone.priority == 1000 {
                if self.highest_pour_index >= 1000 {
                    zone.priority = (self.highest_pour_index + 1) as u32;
                }
                continue;
            }
            let priority = self.highest_pour_index - zone.priority as i32;
            zone.priority = priority.max(0) as u32;
        }
        for index in self.outer_plane.values() {
            self.board.zones[*index].priority = 0;
        }
    }

    fn fracture_zone_fills(&mut self) {
        for ((zone, layer), mut fill) in std::mem::take(&mut self.polygon_fills) {
            fill.fracture(true);
            let outlines = fill.cpolygons().iter().filter_map(|polygon| polygon.first()).map(file_chain).collect();
            self.board.zones[zone].fills.insert(layer, ZoneFill { outlines, islands: Default::default() });
        }
    }

    fn fix_radial_dimensions(&mut self) {
        for index in self.radial_dimensions.clone() {
            let Drawing::Dimension(dim) = &self.board.drawings[index] else { continue };
            let position = dim.start;
            let mut radius = 0;
            for item in &self.board.drawings {
                let Drawing::Shape(shape) = item else { continue };
                if shape.base.shape != ShapeType::Arc && shape.base.shape != ShapeType::Circle {
                    continue;
                }
                if shape_position(&shape.base) == position {
                    radius = shape.base.radius();
                    break;
                }
            }
            if radius == 0 {
                for track in &self.board.tracks {
                    let BoardTrack::Track(arc) = track else { continue };
                    let Some(mid) = arc.mid else { continue };
                    let center = calc_arc_center(arc.start, mid, arc.end);
                    if center == position {
                        radius = ki_round(f64::from((arc.start - center).euclidean_norm()));
                        break;
                    }
                }
            }
            let Drawing::Dimension(dim) = &mut self.board.drawings[index] else { continue };
            let radial_line = dim.end - dim.start;
            let total_length = radial_line.euclidean_norm();
            dim.end = dim.start + radial_line.resize(radius.max(2));
            if let DimensionKind::Radial { leader_length } = &mut dim.kind {
                *leader_length = total_length - radius;
            }
            dim.update();
        }
    }

    fn center_board(&mut self) {
        let bbox = board_edges_bbox(self.board);
        let w = i64::from((IU_PER_MILS * self.board.page.width_mils) as i32);
        let h = i64::from((IU_PER_MILS * self.board.page.height_mils) as i32);
        let desired_x = ((w - bbox.width()) / 2) as i32;
        let desired_y = ((h - bbox.height()) / 2) as i32;
        let delta = V2 { x: desired_x - bbox.x(), y: desired_y - bbox.y() };
        let board = &mut *self.board;
        for footprint in &mut board.footprints {
            move_footprint(footprint, delta);
        }
        for drawing in &mut board.drawings {
            move_drawing(drawing, delta);
        }
        for track in &mut board.tracks {
            match track {
                BoardTrack::Track(track) => {
                    track.start += delta;
                    if let Some(mid) = &mut track.mid {
                        *mid += delta;
                    }
                    track.end += delta;
                }
                BoardTrack::Via(via) => via.pos += delta,
            }
        }
        for zone in &mut board.zones {
            move_zone(zone, delta);
        }
        for point in &mut board.points {
            point.pos += delta;
        }
        for generator in &mut board.generators {
            let pattern = &mut generator.pattern;
            pattern.origin += delta;
            pattern.end += delta;
            for chain in [&mut pattern.base_line, &mut pattern.base_line_coupled].into_iter().flatten() {
                chain.translate(delta);
            }
        }
        board.design.aux_origin += delta;
        board.design.grid_origin += delta;
    }
}

fn shape_position(shape: &crate::pcb::shape::EdaShape) -> V2 {
    match shape.shape {
        ShapeType::Arc => shape.arc_center,
        _ => shape.start,
    }
}
