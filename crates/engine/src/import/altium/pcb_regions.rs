// Port of KiCad 10.0.8 pcbnew/pcb_io/altium/altium_pcb.cpp: the Polygons6, ShapeBasedRegions6 and Regions6 streams.

use crate::io_error::IoError;
use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::shape::ARC_HIGH_DEF;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::pcb::export::Severity;
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::padstack::PadShape;
use crate::pcb::shape::{FillType, LineStyle, Shape, ShapeType, Stroke};
use crate::pcb::trigo::{ANGLE_0, ANGLE_45, ANGLE_90};
use crate::pcb::units::mm_to_iu;
use crate::pcb::zone::{HatchStyle, TeardropType, Zone, ZoneConnection, ZoneFill, ZoneFillMode};

use super::binary_parser::AltiumBinaryParser;
use super::parser_pcb::*;
use super::parser_pcb_records::ARegion6;
use super::pcb::{
    file_chain, file_poly_set, is_altium_layer_a_plane, set_poly_shape, shape_line_chain_from_altium_vertices, AltiumPcb, CopperFallback,
};
use super::pcb_primitives::add_primitive_poly;

fn region_kind_number(kind: AltiumRegionKind) -> i32 {
    match kind {
        AltiumRegionKind::Unknown => -1,
        AltiumRegionKind::Copper => 0,
        AltiumRegionKind::PolygonCutout => 1,
        AltiumRegionKind::DashedOutline => 2,
        AltiumRegionKind::Unknown3 => 3,
        AltiumRegionKind::CavityDefinition => 4,
        AltiumRegionKind::BoardCutout => 5,
    }
}

fn poly_shape(set: &ShapePolySet, filled: bool, stroke: Stroke) -> Shape {
    let mut shape = Shape::new(ShapeType::Poly);
    shape.base.poly = set_poly_shape(set.clone());
    shape.base.fill = if filled { FillType::FilledShape } else { FillType::NoFill };
    shape.base.stroke = stroke;
    shape
}

fn region_poly_set(elem: &ARegion6) -> Option<ShapePolySet> {
    let outline = shape_line_chain_from_altium_vertices(&elem.outline);
    if outline.point_count() < 3 {
        return None;
    }
    let mut set = ShapePolySet::new();
    set.add_outline(&outline);
    for hole in &elem.holes {
        let chain = shape_line_chain_from_altium_vertices(hole);
        if chain.point_count() >= 3 {
            set.add_hole(&chain, -1);
        }
    }
    Some(set)
}

fn zone_bbox(zone: &Zone) -> crate::geom::box2::Box2I {
    let mut points = Vec::new();
    for chain in &zone.outline {
        points.extend_from_slice(&chain.points);
    }
    let mut bbox = crate::geom::box2::Box2I::default();
    bbox.compute(&points);
    bbox
}

impl AltiumPcb<'_> {
    pub(super) fn parse_polygons6_data(&mut self, reader: &mut AltiumBinaryParser) -> Result<(), IoError> {
        while reader.get_remaining_bytes() >= 4 {
            let elem = APolygon6::read(reader, &mut self.log)?;
            self.drain_log();
            self.apply_polygon6(&elem)?;
        }
        reader.expect_fully_parsed("Polygons6")
    }

    pub(super) fn apply_polygon6(&mut self, elem: &APolygon6) -> Result<(), IoError> {
            if elem.discarded_vertices > 0 {
                let layer_name = self.board.layer_name(self.get_kicad_layer(elem.layer));
                self.report(
                    format!(
                        "Polygon on layer '{}' has {} vertices outside the coordinate range; they were dropped.",
                        layer_name, elem.discarded_vertices
                    ),
                    Severity::Error,
                );
            }
            let linechain = shape_line_chain_from_altium_vertices(&elem.vertices);
            if linechain.point_count() < 3 {
                self.polygons.push(None);
                return Ok(());
            }
            let mut outline = ShapePolySet::from_outline(&linechain);
            if elem.hatchstyle != AltiumPolygonHatchstyle::Solid {
                outline.inflate(elem.trackwidth / 2, CornerStrategy::ChamferAcuteCorners, ARC_HIGH_DEF, true);
            }
            if outline.outline_count() != 1 {
                self.report(format!("Polygon outline count is {}, expected 1.", outline.outline_count()), Severity::Error);
            }
            if outline.outline_count() == 0 {
                return Ok(());
            }
            let mut zone = Zone::new();
            self.helper_set_zone_layers(&mut zone, elem.layer);
            zone.net = self.get_net_code(elem.net)?;
            zone.locked = elem.locked;
            zone.priority = elem.pourindex.max(0) as u32;
            zone.outline = vec![file_chain(outline.coutline(0))];
            if elem.pourindex > self.highest_pour_index {
                self.highest_pour_index = elem.pourindex;
            }
            let plane_clearance = self.get_rule_for_polygon(AltiumRuleKind::PlaneClearance).map(|rule| rule.planeclearance_clearance);
            let zone_clearance = self.get_rule_for_polygon(AltiumRuleKind::Clearance).map(|rule| rule.clearance_gap);
            let (mut plane_layers, mut signal_layers, mut clearance) = (0, 0, 0);
            for layer in zone.layers.seq() {
                let layer_type = self.board.layer_type(layer);
                if matches!(layer_type, LayerType::Power | LayerType::Mixed) {
                    plane_layers += 1;
                }
                if matches!(layer_type, LayerType::Signal | LayerType::Mixed) {
                    signal_layers += 1;
                }
            }
            if let (true, Some(value)) = (plane_layers > 0, plane_clearance) {
                clearance = clearance.max(value);
            }
            if let (true, Some(value)) = (signal_layers > 0, zone_clearance) {
                clearance = clearance.max(value);
            }
            if clearance > 0 {
                zone.clearance = clearance;
            }
            if let Some(rule) = self.get_rule_for_polygon(AltiumRuleKind::PolygonConnect) {
                zone.pad_connection = match rule.polygonconnect_style {
                    AltiumConnectStyle::Direct => ZoneConnection::Full,
                    AltiumConnectStyle::None => ZoneConnection::None,
                    _ => ZoneConnection::Thermal,
                };
                zone.thermal_spoke_width = rule.polygonconnect_reliefconductorwidth;
                zone.thermal_gap = rule.polygonconnect_airgapwidth;
                if rule.polygonconnect_reliefconductorwidth < zone.min_thickness {
                    zone.min_thickness = rule.polygonconnect_reliefconductorwidth;
                }
            }
            let index = self.board.zones.len();
            if is_altium_layer_a_plane(elem.layer) {
                zone.priority = 1;
                let contains = match self.outer_plane.get(&elem.layer) {
                    None => true,
                    Some(outer) => zone_bbox(&zone).contains_box(&zone_bbox(&self.board.zones[*outer])),
                };
                if contains {
                    self.outer_plane.insert(elem.layer, index);
                }
            }
            if elem.hatchstyle != AltiumPolygonHatchstyle::Solid && elem.hatchstyle != AltiumPolygonHatchstyle::Unknown {
                zone.fill_mode = ZoneFillMode::HatchPattern;
                zone.hatch_thickness = elem.trackwidth;
                if elem.hatchstyle == AltiumPolygonHatchstyle::None {
                    let bbox = zone_bbox(&zone);
                    zone.hatch_gap = bbox.height().max(bbox.width()) as i32;
                } else {
                    zone.hatch_gap = elem.gridsize - elem.trackwidth;
                }
                if elem.hatchstyle == AltiumPolygonHatchstyle::Degree45 {
                    zone.hatch_orientation = ANGLE_45.0;
                }
            }
            self.polygons.push(Some(index));
            self.board.zones.push(zone.into());
            Ok(())
    }

    pub(super) fn parse_shape_based_regions6_data(&mut self, reader: &mut AltiumBinaryParser) -> Result<(), IoError> {
        let mut primitive_index = 0;
        while reader.get_remaining_bytes() >= 4 {
            let elem = ARegion6::read(reader, true, &mut self.log)?;
            self.drain_log();
            self.apply_shape_region6(&elem, primitive_index)?;
            primitive_index += 1;
        }
        reader.expect_fully_parsed("ShapeBasedRegions6")
    }

    pub(super) fn apply_shape_region6(&mut self, elem: &ARegion6, primitive_index: i32) -> Result<(), IoError> {
            if elem.component == ALTIUM_COMPONENT_NONE || elem.kind == AltiumRegionKind::BoardCutout {
                self.convert_shape_based_regions6_to_board_item(&elem, primitive_index)?;
            } else if elem.kind == AltiumRegionKind::Copper
                && elem.polygon == ALTIUM_POLYGON_NONE
                && !elem.is_keepout
                && elem.net != ALTIUM_NET_UNCONNECTED
            {
                let footprint = self.helper_get_footprint(elem.component)?;
                for klayer in self.get_kicad_layers_to_iterate(elem.layer) {
                    if !is_inner_copper_layer(klayer) {
                        self.convert_shape_based_regions6_to_footprint_item_on_layer(footprint, &elem, klayer, primitive_index)?;
                        continue;
                    }
                    let Some(set) = region_poly_set(&elem) else { continue };
                    let region = poly_shape(&set, true, Stroke::new(0, LineStyle::Default));
                    let fallback = CopperFallback::Region(footprint, elem.clone(), klayer, primitive_index);
                    self.helper_defer_component_copper(footprint, klayer, elem.net, region, fallback)?;
                }
            } else {
                let footprint = self.helper_get_footprint(elem.component)?;
                self.convert_shape_based_regions6_to_footprint_item(footprint, &elem, primitive_index)?;
            }
            Ok(())
    }

    fn region_keepout_zone(&mut self, elem: &ARegion6) -> Option<Zone> {
        let linechain = shape_line_chain_from_altium_vertices(&elem.outline);
        if linechain.point_count() < 3 {
            return None;
        }
        let restrictions =
            if elem.is_keepout { self.helper_get_keepout_restrictions(elem.keepoutrestrictions, elem.layer) } else { ALTIUM_KEEPOUT_COPPER };
        if restrictions == 0 {
            return None;
        }
        let mut zone = Zone::new();
        zone.is_rule_area = true;
        Self::helper_set_zone_keepout_restrictions(&mut zone, restrictions);
        zone.outline = vec![file_chain(&linechain)];
        self.helper_set_zone_layers(&mut zone, elem.layer);
        Some(zone)
    }

    fn convert_shape_based_regions6_to_board_item(&mut self, elem: &ARegion6, primitive_index: i32) -> Result<(), IoError> {
        if elem.kind == AltiumRegionKind::BoardCutout {
            self.helper_create_board_outline(&elem.outline);
        } else if elem.kind == AltiumRegionKind::PolygonCutout || elem.is_keepout {
            if let Some(zone) = self.region_keepout_zone(elem) {
                self.board.zones.push(zone.into());
            }
        } else if elem.is_teardrop {
            let linechain = shape_line_chain_from_altium_vertices(&elem.outline);
            if linechain.point_count() < 3 {
                return Ok(());
            }
            let mut zone = Zone::new();
            zone.outline = vec![file_chain(&linechain)];
            self.helper_set_zone_layers(&mut zone, elem.layer);
            zone.net = self.get_net_code(elem.net)?;
            zone.teardrop_type = TeardropType::TrackEnd;
            zone.hatch_style = HatchStyle::NoHatch;
            let mut fill = ShapePolySet::new();
            fill.add_outline(&linechain);
            fill.fracture(true);
            for klayer in self.get_kicad_layers_to_iterate(elem.layer) {
                let outlines = file_poly_set(&fill).into_iter().filter_map(|polygon| polygon.into_iter().next()).collect();
                zone.fills.insert(klayer, ZoneFill { outlines, islands: Default::default() });
            }
            zone.is_filled = true;
            self.board.zones.push(zone.into());
        } else if elem.kind == AltiumRegionKind::DashedOutline {
            let mut klayer = self.get_kicad_layer(elem.layer);
            if klayer == UNDEFINED_LAYER {
                self.report(
                    format!(
                        "Dashed outline found on an Altium layer ({}) with no KiCad equivalent. It has been moved to KiCad layer Eco1_User.",
                        elem.layer
                    ),
                    Severity::Error,
                );
                klayer = ECO1_USER;
            }
            let linechain = shape_line_chain_from_altium_vertices(&elem.outline);
            if linechain.point_count() < 3 {
                return Ok(());
            }
            let mut shape = poly_shape(&ShapePolySet::from_outline(&linechain), false, Stroke::new(mm_to_iu(0.1), LineStyle::Dash));
            shape.set_layer(klayer);
            self.board.drawings.push(Drawing::Shape(shape));
        } else if elem.kind == AltiumRegionKind::Copper {
            if elem.polygon == ALTIUM_POLYGON_NONE {
                for klayer in self.get_kicad_layers_to_iterate(elem.layer) {
                    self.convert_shape_based_regions6_to_board_item_on_layer(elem, klayer, primitive_index)?;
                }
            }
        } else {
            self.report(
                format!("Ignored polygon shape of kind {} (not yet supported).", region_kind_number(elem.kind)),
                Severity::Error,
            );
        }
        Ok(())
    }

    fn footprint_message_prefix(&self, footprint: usize) -> String {
        if self.footprint_name.is_empty() {
            format!("Footprint {}", self.board.footprints[footprint].reference())
        } else {
            format!("Loading library '{}':\nFootprint {}", self.library, self.footprint_name)
        }
    }

    pub(super) fn convert_shape_based_regions6_to_footprint_item(
        &mut self,
        footprint: usize,
        elem: &ARegion6,
        primitive_index: i32,
    ) -> Result<(), IoError> {
        if elem.kind == AltiumRegionKind::PolygonCutout || elem.is_keepout {
            if let Some(zone) = self.region_keepout_zone(elem) {
                self.board.footprints[footprint].zones.push(zone);
            }
        } else if elem.kind == AltiumRegionKind::Copper {
            if elem.polygon == ALTIUM_POLYGON_NONE {
                for klayer in self.get_kicad_layers_to_iterate(elem.layer) {
                    self.convert_shape_based_regions6_to_footprint_item_on_layer(footprint, elem, klayer, primitive_index)?;
                }
            }
        } else if elem.kind == AltiumRegionKind::DashedOutline || elem.kind == AltiumRegionKind::BoardCutout {
            let mut klayer = if elem.kind == AltiumRegionKind::BoardCutout { EDGE_CUTS } else { self.get_kicad_layer(elem.layer) };
            if klayer == UNDEFINED_LAYER {
                let prefix = self.footprint_message_prefix(footprint);
                self.report(
                    format!(
                        "{prefix} contains a dashed outline on Altium layer ({}) with no KiCad equivalent. It has been moved to KiCad layer Eco1_User.",
                        elem.layer
                    ),
                    Severity::Error,
                );
                klayer = ECO1_USER;
            }
            let linechain = shape_line_chain_from_altium_vertices(&elem.outline);
            if linechain.point_count() < 3 {
                return Ok(());
            }
            let style = if elem.kind == AltiumRegionKind::DashedOutline { LineStyle::Dash } else { LineStyle::Solid };
            let mut shape = poly_shape(&ShapePolySet::from_outline(&linechain), false, Stroke::new(mm_to_iu(0.1), style));
            shape.set_layer(klayer);
            self.board.footprints[footprint].drawings.push(Drawing::Shape(shape));
        } else {
            let message = if self.footprint_name.is_empty() {
                format!(
                    "Footprint {} contains polygon shape of kind {} (not yet supported).",
                    self.board.footprints[footprint].reference(),
                    region_kind_number(elem.kind)
                )
            } else {
                format!(
                    "Error loading library '{}':\nFootprint {} contains polygon shape of kind {} (not yet supported).",
                    self.library,
                    self.footprint_name,
                    region_kind_number(elem.kind)
                )
            };
            self.report(message, Severity::Error);
        }
        Ok(())
    }

    fn convert_shape_based_regions6_to_board_item_on_layer(
        &mut self,
        elem: &ARegion6,
        layer: PcbLayerId,
        primitive_index: i32,
    ) -> Result<(), IoError> {
        let Some(poly_set) = region_poly_set(elem) else { return Ok(()) };
        let mut shape = poly_shape(&poly_set, true, Stroke::new(0, LineStyle::Default));
        shape.set_layer(layer);
        if layer.is_copper() && elem.net != ALTIUM_NET_UNCONNECTED {
            shape.net = self.get_net_code(elem.net)?;
        }
        self.board.drawings.push(Drawing::Shape(shape));
        if layer == F_CU || layer == B_CU {
            for (mask_layer, expansion) in self.helper_get_solder_and_paste_mask_expansions(record::REGION, primitive_index, elem.layer) {
                if ((mask_layer == F_MASK || mask_layer == F_PASTE) && layer != F_CU)
                    || ((mask_layer == B_MASK || mask_layer == B_PASTE) && layer != B_CU)
                {
                    continue;
                }
                let mut expanded = poly_set.clone();
                expanded.inflate(expansion, CornerStrategy::RoundAllCorners, ARC_HIGH_DEF, false);
                let mut mask_shape = poly_shape(&expanded, true, Stroke::new(0, LineStyle::Default));
                mask_shape.set_layer(mask_layer);
                self.board.drawings.push(Drawing::Shape(mask_shape));
            }
        }
        Ok(())
    }

    pub(super) fn convert_shape_based_regions6_to_footprint_item_on_layer(
        &mut self,
        footprint: usize,
        elem: &ARegion6,
        layer: PcbLayerId,
        primitive_index: i32,
    ) -> Result<(), IoError> {
        let Some(poly_set) = region_poly_set(elem) else { return Ok(()) };
        if layer != F_CU && layer != B_CU {
            let mut shape = poly_shape(&poly_set, true, Stroke::new(0, LineStyle::Default));
            shape.set_layer(layer);
            self.board.footprints[footprint].drawings.push(Drawing::Shape(shape));
            return Ok(());
        }
        let fp_pos = self.board.footprints[footprint].pos;
        let mut pad = Pad::new(fp_pos, self.copper_layer_count());
        let mut pad_layers = Lset::of(&[layer]);
        pad.set_attribute(PadAttrib::Smd);
        pad.padstack.copper_layer_mut(F_CU).shape.shape = PadShape::Custom;
        pad.padstack.set_thermal_spoke_angle(ANGLE_90, F_CU);
        let anchor_pos = poly_set.coutline(0).cpoint(0);
        pad.padstack.copper_layer_mut(F_CU).shape.anchor_shape = PadShape::Circle;
        pad.padstack.set_size(V2::new(1, 1), F_CU);
        pad.pos = anchor_pos;
        pad.net = self.get_net_code(elem.net)?;
        pad.set_orientation(ANGLE_0);
        let mut shape_polys = poly_set;
        shape_polys.move_by(V2::new(-anchor_pos.x, -anchor_pos.y));
        add_primitive_poly(&mut pad, F_CU, &shape_polys, 0, true);
        if let Some(info) = self
            .extended_primitive_information_maps
            .get(&record::REGION)
            .and_then(|map| map.get(&primitive_index))
            .and_then(|infos| infos.first())
        {
            if info.pastemaskexpansionmode == mode::MANUAL {
                pad.padstack.solder_paste_margin = Some(info.pastemaskexpansionmanual);
            }
            if info.soldermaskexpansionmode == mode::MANUAL {
                pad.padstack.solder_mask_margin = Some(info.soldermaskexpansionmanual);
            }
            if info.pastemaskexpansionmode != mode::NONE {
                pad_layers.set(if layer == F_CU { F_PASTE } else { B_PASTE });
            }
            if info.soldermaskexpansionmode != mode::NONE {
                pad_layers.set(if layer == F_CU { F_MASK } else { B_MASK });
            }
        }
        pad.padstack.layer_set = pad_layers;
        self.board.footprints[footprint].pads.push(pad);
        Ok(())
    }

    pub(super) fn parse_regions6_data(&mut self, reader: &mut AltiumBinaryParser) -> Result<(), IoError> {
        while reader.get_remaining_bytes() >= 4 {
            let elem = ARegion6::read(reader, false, &mut self.log)?;
            self.drain_log();
            self.apply_region6(&elem)?;
        }
        reader.expect_fully_parsed("Regions6")
    }

    pub(super) fn apply_region6(&mut self, elem: &ARegion6) -> Result<(), IoError> {
            if elem.polygon == ALTIUM_POLYGON_NONE {
                return Ok(());
            }
            if self.polygons.len() <= elem.polygon as usize {
                return Err(IoError::new(format!(
                    "Region stream tries to access polygon id {} of {} existing polygons.",
                    elem.polygon,
                    self.polygons.len()
                )));
            }
            let Some(zone) = self.polygons[elem.polygon as usize] else { return Ok(()) };
            let klayer = self.get_kicad_layer(elem.layer);
            if klayer == UNDEFINED_LAYER {
                return Ok(());
            }
            let closed_chain = |vertices: &[AltiumVertice]| {
                let mut chain = ShapeLineChain::new();
                for vertex in vertices {
                    chain.append(vertex.position, false);
                }
                if let Some(first) = vertices.first() {
                    chain.append(first.position, false);
                }
                chain.set_closed(true);
                chain
            };
            let mut fill = ShapePolySet::new();
            fill.add_outline(&closed_chain(&elem.outline));
            for hole in &elem.holes {
                fill.add_hole(&closed_chain(hole), -1);
            }
            if let Some(existing) = self.polygon_fills.get(&(zone, klayer)) {
                fill.boolean_add(existing);
            }
            fill.fracture(true);
            self.polygon_fills.insert((zone, klayer), fill);
            self.board.zones[zone].is_filled = true;
            Ok(())
    }
}

pub fn is_inner_copper_layer(layer: PcbLayerId) -> bool {
    layer.is_copper() && layer != F_CU && layer != B_CU
}

