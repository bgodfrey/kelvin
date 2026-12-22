// Port of KiCad 10.0.8 pcbnew/pcb_io/altium/altium_pcb.cpp: the Arcs6, Tracks6 and Fills6 streams, keep-out regions
// and mask expansions.

use crate::geom::shape::{ErrorLoc, ARC_HIGH_DEF};
use crate::geom::shape_arc::ShapeArc as GeomArc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::export::Severity;
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::padstack::PadShape;
use crate::pcb::shape::{FillType, LineStyle, Shape, ShapeType, Stroke};
use crate::pcb::track::{BoardTrack, Track};
use crate::pcb::trigo::{EdaAngle, ANGLE_90};
use crate::pcb::units::ki_round;
use crate::pcb::zone::Zone;

use super::binary_parser::AltiumBinaryParser;
use super::parser_pcb::*;
use super::parser_pcb_records::{AArc6, AFill6, ATrack6};
use super::pcb::{file_poly_set, is_altium_layer_a_plane, is_altium_layer_copper, AltiumPcb, CopperFallback, PendingComponentCopper};
use super::AltiumError;

pub fn arc_shape(elem: &AArc6) -> Shape {
    let mut shape = Shape::new(ShapeType::Arc);
    if elem.startangle == 0.0 && elem.endangle == 360.0 {
        shape.base.shape = ShapeType::Circle;
        shape.base.start = elem.center;
        shape.base.end = elem.center - V2::new(0, elem.radius as i32);
    } else {
        let mut included = EdaAngle(elem.endangle - elem.startangle);
        let start_angle = EdaAngle(elem.endangle);
        let radius = elem.radius as f64;
        let start_offset = V2::new(ki_round(start_angle.cos() * radius), -ki_round(start_angle.sin() * radius));
        shape.base.arc_center = elem.center;
        shape.base.start = elem.center + start_offset;
        let included = included.normalize();
        shape.base.set_arc_angle_and_end(included, true);
    }
    shape
}

fn stroked(mut shape: Shape, width: i32) -> Shape {
    shape.base.stroke = Stroke::new(width, LineStyle::Solid);
    shape
}

fn track_shape(elem: &ATrack6, width: i32) -> Shape {
    let mut shape = Shape::new(ShapeType::Segment);
    shape.base.start = elem.start;
    shape.base.end = elem.end;
    stroked(shape, width)
}

fn fill_center(elem: &AFill6) -> V2 {
    V2::new(elem.pos1.x / 2 + elem.pos2.x / 2, elem.pos1.y / 2 + elem.pos2.y / 2)
}

pub fn fill_shape(elem: &AFill6, max_error: i32) -> Shape {
    let mut shape = Shape::new(ShapeType::Rectangle);
    shape.base.fill = FillType::FilledShape;
    shape.base.stroke = Stroke::new(0, LineStyle::Default);
    shape.base.start = elem.pos1;
    shape.base.end = elem.pos2;
    if elem.rotation != 0.0 {
        shape.base.rotate(fill_center(elem), EdaAngle(elem.rotation), max_error);
    }
    shape
}

fn with_layer(mut shape: Shape, layer: PcbLayerId) -> Shape {
    shape.set_layer(layer);
    shape
}

pub fn polygon_zero(set: &ShapePolySet) -> Vec<crate::pcb::polyline::LineChain> {
    file_poly_set(set).into_iter().next().unwrap_or_default()
}

impl AltiumPcb<'_> {
    pub(super) fn helper_set_zone_layers(&self, zone: &mut Zone, altium_layer: u32) {
        zone.set_layer_set(Lset::of(&self.get_kicad_layers_to_iterate(altium_layer)));
    }

    pub(super) fn helper_set_zone_keepout_restrictions(zone: &mut Zone, restrictions: u8) {
        zone.do_not_allow_vias = restrictions & ALTIUM_KEEPOUT_VIA != 0;
        zone.do_not_allow_tracks = restrictions & ALTIUM_KEEPOUT_TRACK != 0;
        zone.do_not_allow_zone_fills = restrictions & ALTIUM_KEEPOUT_COPPER != 0;
        zone.do_not_allow_pads = restrictions & ALTIUM_KEEPOUT_SMD_PAD != 0 && restrictions & ALTIUM_KEEPOUT_TH_PAD != 0;
        zone.do_not_allow_footprints = false;
    }

    pub(super) fn helper_get_keepout_restrictions(&mut self, restrictions: u8, altium_layer: u32) -> u8 {
        if is_altium_layer_a_plane(altium_layer) {
            return restrictions | ALTIUM_KEEPOUT_COPPER;
        }
        if restrictions != 0 {
            return restrictions;
        }
        if altium_layer == layer::KEEP_OUT_LAYER {
            return ALTIUM_KEEPOUT_ALL;
        }
        self.report("Ignored a keep-out area with no restrictions.", Severity::Info);
        0
    }

    fn keepout_zone(&mut self, shape: &Shape, altium_layer: u32, restrictions: u8) -> Option<Zone> {
        let restrictions = self.helper_get_keepout_restrictions(restrictions, altium_layer);
        if restrictions == 0 {
            return None;
        }
        let mut zone = Zone::new();
        zone.is_rule_area = true;
        self.helper_set_zone_layers(&mut zone, altium_layer);
        Self::helper_set_zone_keepout_restrictions(&mut zone, restrictions);
        let mut outline = ShapePolySet::new();
        shape.base.transform_shape_to_polygon(&mut outline, 0, ARC_HIGH_DEF, ErrorLoc::Inside, false);
        zone.outline = polygon_zero(&outline);
        Some(zone)
    }

    pub(super) fn helper_pcp_shape_as_board_keepout_region(&mut self, shape: &Shape, altium_layer: u32, restrictions: u8) {
        if let Some(zone) = self.keepout_zone(shape, altium_layer, restrictions) {
            self.board.zones.push(zone.into());
        }
    }

    pub(super) fn helper_pcp_shape_as_footprint_keepout_region(
        &mut self,
        footprint: usize,
        shape: &Shape,
        altium_layer: u32,
        restrictions: u8,
    ) {
        if let Some(zone) = self.keepout_zone(shape, altium_layer, restrictions) {
            self.board.footprints[footprint].zones.push(zone);
        }
    }

    pub(super) fn helper_get_solder_and_paste_mask_expansions(
        &self,
        record_type: i32,
        primitive_index: i32,
        altium_layer: u32,
    ) -> Vec<(PcbLayerId, i32)> {
        let Some(elems) = self.extended_primitive_information_maps.get(&record_type).and_then(|map| map.get(&primitive_index))
        else {
            return Vec::new();
        };
        let mut pairs = Vec::new();
        let top = altium_layer == layer::TOP_LAYER || altium_layer == layer::MULTI_LAYER;
        let bottom = altium_layer == layer::BOTTOM_LAYER || altium_layer == layer::MULTI_LAYER;
        for info in elems {
            if info.info_type != ExtendedPrimitiveInformationType::Mask {
                continue;
            }
            if info.soldermaskexpansionmode == mode::MANUAL || info.soldermaskexpansionmode == mode::RULE {
                if top {
                    pairs.push((F_MASK, info.soldermaskexpansionmanual));
                }
                if bottom {
                    pairs.push((B_MASK, info.soldermaskexpansionmanual));
                }
            }
            if info.pastemaskexpansionmode == mode::MANUAL || info.pastemaskexpansionmode == mode::RULE {
                if top {
                    pairs.push((F_PASTE, info.pastemaskexpansionmanual));
                }
                if bottom {
                    pairs.push((B_PASTE, info.pastemaskexpansionmanual));
                }
            }
        }
        pairs
    }

    pub(super) fn helper_defer_component_copper(
        &mut self,
        footprint: usize,
        layer: PcbLayerId,
        net: u16,
        mut shape: Shape,
        fallback: CopperFallback,
    ) -> Result<(), AltiumError> {
        shape.set_layer(layer);
        let netcode = self.get_net_code(net)?;
        self.pending_component_copper.push(PendingComponentCopper { footprint, layer, netcode, shape: Some(shape), fallback });
        Ok(())
    }

    pub(super) fn run_copper_fallback(&mut self, fallback: CopperFallback) -> Result<(), AltiumError> {
        match fallback {
            CopperFallback::Arc(elem, layer) => self.convert_arcs6_to_board_item_on_layer(&elem, layer),
            CopperFallback::Track(elem, layer) => self.convert_tracks6_to_board_item_on_layer(&elem, layer),
            CopperFallback::Fill(elem, layer) => self.convert_fills6_to_board_item_on_layer(&elem, layer),
            CopperFallback::Region(footprint, elem, layer, primitive_index) => {
                self.convert_shape_based_regions6_to_footprint_item_on_layer(footprint, &elem, layer, primitive_index)
            }
        }
    }

    fn polygon_zone_fill_target(&self, polygon: u16, altium_layer: u32, stream: &str) -> Result<Option<()>, AltiumError> {
        if self.polygons.len() <= polygon as usize {
            if stream == "Arcs" {
                return Err(AltiumError(format!(
                    "Tracks stream tries to access polygon id {} of {} existing polygons.",
                    polygon,
                    self.polygons.len()
                )));
            }
            return Ok(None);
        }
        let Some(zone) = self.polygons[polygon as usize] else { return Ok(None) };
        let klayer = self.get_kicad_layer(altium_layer);
        if klayer == UNDEFINED_LAYER || !self.polygon_fills.contains_key(&(zone, klayer)) {
            return Ok(None);
        }
        Ok(Some(()))
    }

    fn add_to_polygon_fill(&mut self, polygon: u16, altium_layer: u32, shape: &Shape) {
        let Some(zone) = self.polygons[polygon as usize] else { return };
        let klayer = self.get_kicad_layer(altium_layer);
        if let Some(fill) = self.polygon_fills.get_mut(&(zone, klayer)) {
            shape.base.transform_shape_to_polygon(fill, 0, ARC_HIGH_DEF, ErrorLoc::Inside, false);
            self.board.zones[zone].is_filled = true;
        }
    }

    pub(super) fn parse_arcs6_data(&mut self, reader: &mut AltiumBinaryParser) -> Result<(), AltiumError> {
        let mut primitive_index = 0;
        while reader.get_remaining_bytes() >= 4 {
            let elem = AArc6::read(reader)?;
            if elem.component == ALTIUM_COMPONENT_NONE {
                self.convert_arcs6_to_board_item(&elem, primitive_index)?;
            } else {
                let footprint = self.helper_get_footprint(elem.component)?;
                self.convert_arcs6_to_footprint_item(footprint, &elem, primitive_index, true)?;
            }
            primitive_index += 1;
        }
        if reader.get_remaining_bytes() != 0 {
            return Err(AltiumError("Arcs6 stream is not fully parsed".into()));
        }
        Ok(())
    }

    fn convert_arcs6_to_board_item(&mut self, elem: &AArc6, primitive_index: i32) -> Result<(), AltiumError> {
        if elem.polygon != ALTIUM_POLYGON_NONE && elem.polygon != ALTIUM_POLYGON_BOARD {
            if self.polygon_zone_fill_target(elem.polygon, elem.layer, "Arcs")?.is_some() {
                let shape = stroked(arc_shape(elem), elem.width as i32);
                self.add_to_polygon_fill(elem.polygon, elem.layer, &shape);
            }
            return Ok(());
        }
        if elem.is_keepout || elem.layer == layer::KEEP_OUT_LAYER || is_altium_layer_a_plane(elem.layer) {
            let shape = stroked(arc_shape(elem), elem.width as i32);
            self.helper_pcp_shape_as_board_keepout_region(&shape, elem.layer, elem.keepoutrestrictions);
        } else {
            for klayer in self.get_kicad_layers_to_iterate(elem.layer) {
                self.convert_arcs6_to_board_item_on_layer(elem, klayer)?;
            }
        }
        for (layer, expansion) in self.helper_get_solder_and_paste_mask_expansions(record::ARC, primitive_index, elem.layer) {
            let width = elem.width as i32 + expansion * 2;
            if width > 1 {
                self.board.drawings.push(Drawing::Shape(with_layer(stroked(arc_shape(elem), width), layer)));
            }
        }
        Ok(())
    }

    pub(super) fn convert_arcs6_to_footprint_item(
        &mut self,
        footprint: usize,
        elem: &AArc6,
        primitive_index: i32,
        is_board_import: bool,
    ) -> Result<(), AltiumError> {
        if elem.polygon != ALTIUM_POLYGON_NONE {
            return Ok(());
        }
        if elem.is_keepout || elem.layer == layer::KEEP_OUT_LAYER || is_altium_layer_a_plane(elem.layer) {
            let shape = stroked(arc_shape(elem), elem.width as i32);
            self.helper_pcp_shape_as_footprint_keepout_region(footprint, &shape, elem.layer, elem.keepoutrestrictions);
        } else {
            for klayer in self.get_kicad_layers_to_iterate(elem.layer) {
                if is_board_import && klayer.is_copper() && elem.net != ALTIUM_NET_UNCONNECTED {
                    let shape = stroked(arc_shape(elem), elem.width as i32);
                    self.helper_defer_component_copper(footprint, klayer, elem.net, shape, CopperFallback::Arc(elem.clone(), klayer))?;
                } else {
                    let shape = with_layer(stroked(arc_shape(elem), elem.width as i32), klayer);
                    self.board.footprints[footprint].drawings.push(Drawing::Shape(shape));
                }
            }
        }
        for (layer, expansion) in self.helper_get_solder_and_paste_mask_expansions(record::ARC, primitive_index, elem.layer) {
            let width = elem.width as i32 + expansion * 2;
            if width > 1 {
                let shape = with_layer(stroked(arc_shape(elem), width), layer);
                self.board.footprints[footprint].drawings.push(Drawing::Shape(shape));
            }
        }
        Ok(())
    }

    pub(super) fn convert_arcs6_to_board_item_on_layer(&mut self, elem: &AArc6, layer: PcbLayerId) -> Result<(), AltiumError> {
        if !(layer.is_copper() && elem.net != ALTIUM_NET_UNCONNECTED) {
            let shape = with_layer(stroked(arc_shape(elem), elem.width as i32), layer);
            self.board.drawings.push(Drawing::Shape(shape));
            return Ok(());
        }
        let sweep_degrees = elem.endangle - elem.startangle;
        let mut included = crate::geom::eda_angle::EdaAngle::degrees(sweep_degrees);
        let start_angle = EdaAngle(elem.endangle);
        let radius = elem.radius as f64;
        let start_offset = V2::new(ki_round(start_angle.cos() * radius), -ki_round(start_angle.sin() * radius));
        let netcode = self.get_net_code(elem.net)?;
        let add_arc = |pcb: &mut AltiumPcb, start: V2, angle: crate::geom::eda_angle::EdaAngle| {
            let arc = GeomArc::from_center(elem.center, start, angle, elem.width as i32);
            let track = Track {
                start: arc.p0(),
                mid: Some(arc.arc_mid()),
                end: arc.p1(),
                width: elem.width as i32,
                layer,
                has_solder_mask: false,
                local_solder_mask_margin: None,
                net: netcode,
                locked: false,
                uuid: Kiid::random(),
            };
            if elem.unionindex != 0 {
                pcb.union_to_board_items.entry(elem.unionindex as i32).or_default().push(pcb.board.tracks.len());
            }
            pcb.board.tracks.push(BoardTrack::Track(track));
        };
        if sweep_degrees.abs() >= 359.999 {
            let half = crate::geom::eda_angle::EdaAngle::degrees(if sweep_degrees < 0.0 { -180.0 } else { 180.0 });
            add_arc(self, elem.center + start_offset, half);
            add_arc(self, elem.center - start_offset, half);
            return Ok(());
        }
        included.normalize();
        if included.as_degrees() >= 0.1 {
            add_arc(self, elem.center + start_offset, included);
        }
        Ok(())
    }

    pub(super) fn parse_tracks6_data(&mut self, reader: &mut AltiumBinaryParser) -> Result<(), AltiumError> {
        let mut primitive_index = 0;
        while reader.get_remaining_bytes() >= 4 {
            let elem = ATrack6::read(reader)?;
            if elem.component == ALTIUM_COMPONENT_NONE {
                self.convert_tracks6_to_board_item(&elem, primitive_index)?;
            } else {
                let footprint = self.helper_get_footprint(elem.component)?;
                self.convert_tracks6_to_footprint_item(footprint, &elem, primitive_index, true)?;
            }
            primitive_index += 1;
        }
        if reader.get_remaining_bytes() != 0 {
            return Err(AltiumError("Tracks6 stream is not fully parsed".into()));
        }
        Ok(())
    }

    fn convert_tracks6_to_board_item(&mut self, elem: &ATrack6, primitive_index: i32) -> Result<(), AltiumError> {
        if elem.polygon != ALTIUM_POLYGON_NONE && elem.polygon != ALTIUM_POLYGON_BOARD {
            if self.polygon_zone_fill_target(elem.polygon, elem.layer, "Tracks")?.is_some() {
                let shape = track_shape(elem, elem.width as i32);
                self.add_to_polygon_fill(elem.polygon, elem.layer, &shape);
            }
            return Ok(());
        }
        if elem.is_keepout || elem.layer == layer::KEEP_OUT_LAYER || is_altium_layer_a_plane(elem.layer) {
            let shape = track_shape(elem, elem.width as i32);
            self.helper_pcp_shape_as_board_keepout_region(&shape, elem.layer, elem.keepoutrestrictions);
        } else {
            for klayer in self.get_kicad_layers_to_iterate(elem.layer) {
                self.convert_tracks6_to_board_item_on_layer(elem, klayer)?;
            }
        }
        for (layer, expansion) in self.helper_get_solder_and_paste_mask_expansions(record::TRACK, primitive_index, elem.layer) {
            let width = elem.width as i32 + expansion * 2;
            if width > 1 {
                self.board.drawings.push(Drawing::Shape(with_layer(track_shape(elem, width), layer)));
            }
        }
        Ok(())
    }

    pub(super) fn convert_tracks6_to_footprint_item(
        &mut self,
        footprint: usize,
        elem: &ATrack6,
        primitive_index: i32,
        is_board_import: bool,
    ) -> Result<(), AltiumError> {
        if elem.polygon != ALTIUM_POLYGON_NONE {
            return Ok(());
        }
        if elem.is_keepout || elem.layer == layer::KEEP_OUT_LAYER || is_altium_layer_a_plane(elem.layer) {
            let shape = track_shape(elem, elem.width as i32);
            self.helper_pcp_shape_as_footprint_keepout_region(footprint, &shape, elem.layer, elem.keepoutrestrictions);
        } else {
            for klayer in self.get_kicad_layers_to_iterate(elem.layer) {
                if is_board_import && klayer.is_copper() && elem.net != ALTIUM_NET_UNCONNECTED {
                    let shape = track_shape(elem, elem.width as i32);
                    self.helper_defer_component_copper(footprint, klayer, elem.net, shape, CopperFallback::Track(elem.clone(), klayer))?;
                } else {
                    let shape = with_layer(track_shape(elem, elem.width as i32), klayer);
                    self.board.footprints[footprint].drawings.push(Drawing::Shape(shape));
                }
            }
        }
        for (layer, expansion) in self.helper_get_solder_and_paste_mask_expansions(record::TRACK, primitive_index, elem.layer) {
            let width = elem.width as i32 + expansion * 2;
            if width > 1 {
                let shape = with_layer(track_shape(elem, width), layer);
                self.board.footprints[footprint].drawings.push(Drawing::Shape(shape));
            }
        }
        Ok(())
    }

    pub(super) fn convert_tracks6_to_board_item_on_layer(&mut self, elem: &ATrack6, layer: PcbLayerId) -> Result<(), AltiumError> {
        if layer.is_copper() && elem.net != ALTIUM_NET_UNCONNECTED {
            let track = Track {
                start: elem.start,
                mid: None,
                end: elem.end,
                width: elem.width as i32,
                layer,
                has_solder_mask: false,
                local_solder_mask_margin: None,
                net: self.get_net_code(elem.net)?,
                locked: false,
                uuid: Kiid::random(),
            };
            if elem.unionindex != 0 {
                self.union_to_board_items.entry(elem.unionindex as i32).or_default().push(self.board.tracks.len());
            }
            self.board.tracks.push(BoardTrack::Track(track));
        } else {
            self.board.drawings.push(Drawing::Shape(with_layer(track_shape(elem, elem.width as i32), layer)));
        }
        Ok(())
    }

    pub(super) fn parse_fills6_data(&mut self, reader: &mut AltiumBinaryParser) -> Result<(), AltiumError> {
        while reader.get_remaining_bytes() >= 4 {
            let elem = AFill6::read(reader)?;
            if elem.component == ALTIUM_COMPONENT_NONE {
                self.convert_fills6_to_board_item(&elem)?;
            } else {
                let footprint = self.helper_get_footprint(elem.component)?;
                self.convert_fills6_to_footprint_item(footprint, &elem, true)?;
            }
        }
        if reader.get_remaining_bytes() != 0 {
            return Err(AltiumError("Fills6 stream is not fully parsed".into()));
        }
        Ok(())
    }

    fn keepout_fill_shape(elem: &AFill6, max_error: i32) -> Shape {
        let mut shape = Shape::new(ShapeType::Rectangle);
        shape.base.start = elem.pos1;
        shape.base.end = elem.pos2;
        shape.base.fill = FillType::FilledShape;
        shape.base.stroke = Stroke::new(0, LineStyle::Solid);
        if elem.rotation != 0.0 {
            shape.base.rotate(fill_center(elem), EdaAngle(elem.rotation), max_error);
        }
        shape
    }

    fn convert_fills6_to_board_item(&mut self, elem: &AFill6) -> Result<(), AltiumError> {
        if elem.is_keepout || elem.layer == layer::KEEP_OUT_LAYER {
            let shape = Self::keepout_fill_shape(elem, self.board.design.max_error);
            self.helper_pcp_shape_as_board_keepout_region(&shape, elem.layer, elem.keepoutrestrictions);
        } else {
            for klayer in self.get_kicad_layers_to_iterate(elem.layer) {
                self.convert_fills6_to_board_item_on_layer(elem, klayer)?;
            }
        }
        Ok(())
    }

    pub(super) fn convert_fills6_to_footprint_item(&mut self, footprint: usize, elem: &AFill6, is_board_import: bool) -> Result<(), AltiumError> {
        if elem.is_keepout || elem.layer == layer::KEEP_OUT_LAYER {
            let shape = Self::keepout_fill_shape(elem, self.board.design.max_error);
            self.helper_pcp_shape_as_footprint_keepout_region(footprint, &shape, elem.layer, elem.keepoutrestrictions);
        } else if is_board_import && is_altium_layer_copper(elem.layer) && elem.net != ALTIUM_NET_UNCONNECTED {
            for klayer in self.get_kicad_layers_to_iterate(elem.layer) {
                self.helper_defer_component_copper(footprint, klayer, elem.net, fill_shape(elem, self.board.design.max_error), CopperFallback::Fill(elem.clone(), klayer))?;
            }
        } else {
            for klayer in self.get_kicad_layers_to_iterate(elem.layer) {
                self.convert_fills6_to_footprint_item_on_layer(footprint, elem, klayer);
            }
        }
        Ok(())
    }

    pub(super) fn convert_fills6_to_board_item_on_layer(&mut self, elem: &AFill6, layer: PcbLayerId) -> Result<(), AltiumError> {
        let mut shape = with_layer(fill_shape(elem, self.board.design.max_error), layer);
        if layer.is_copper() && elem.net != ALTIUM_NET_UNCONNECTED {
            shape.net = self.get_net_code(elem.net)?;
        }
        self.board.drawings.push(Drawing::Shape(shape));
        Ok(())
    }

    fn convert_fills6_to_footprint_item_on_layer(&mut self, footprint: usize, elem: &AFill6, layer: PcbLayerId) {
        let max_error = self.board.design.max_error;
        if layer != F_CU && layer != B_CU {
            let mut shape = Shape::new(ShapeType::Rectangle);
            shape.base.fill = FillType::FilledShape;
            shape.set_layer(layer);
            shape.base.stroke = Stroke::new(0, LineStyle::Default);
            shape.base.start = elem.pos1;
            shape.base.end = elem.pos2;
            if elem.rotation != 0.0 {
                shape.base.rotate(fill_center(elem), EdaAngle(elem.rotation), max_error);
            }
            self.board.footprints[footprint].drawings.push(Drawing::Shape(shape));
            return;
        }
        let fp_pos = self.board.footprints[footprint].pos;
        let mut pad = Pad::new(fp_pos, self.copper_layer_count());
        pad.set_attribute(PadAttrib::Smd);
        let rotation = EdaAngle(elem.rotation);
        if rotation.is_cardinal() {
            pad.padstack.copper_layer_mut(F_CU).shape.shape = PadShape::Rectangle;
            let mut width = (elem.pos2.x - elem.pos1.x).abs();
            let mut height = (elem.pos2.y - elem.pos1.y).abs();
            if is_cardinal90(rotation) {
                std::mem::swap(&mut width, &mut height);
            }
            pad.padstack.set_size(V2::new(width, height), F_CU);
            pad.pos = V2::new(elem.pos1.x / 2 + elem.pos2.x / 2, elem.pos1.y / 2 + elem.pos2.y / 2);
        } else {
            pad.padstack.copper_layer_mut(F_CU).shape.shape = PadShape::Custom;
            let anchor_size = (elem.pos2.x - elem.pos1.x).abs().min((elem.pos2.y - elem.pos1.y).abs());
            let anchor_pos = elem.pos1;
            pad.padstack.copper_layer_mut(F_CU).shape.anchor_shape = PadShape::Circle;
            pad.padstack.set_size(V2::new(anchor_size, anchor_size), F_CU);
            pad.pos = anchor_pos;
            let mut chain = ShapeLineChain::new();
            chain.append(V2::new(elem.pos1.x - anchor_pos.x, elem.pos1.y - anchor_pos.y), false);
            chain.append(V2::new(elem.pos2.x - anchor_pos.x, elem.pos1.y - anchor_pos.y), false);
            chain.append(V2::new(elem.pos2.x - anchor_pos.x, elem.pos2.y - anchor_pos.y), false);
            chain.append(V2::new(elem.pos1.x - anchor_pos.x, elem.pos2.y - anchor_pos.y), false);
            chain.set_closed(true);
            let mut polys = ShapePolySet::new();
            polys.add_outline(&chain);
            let center = V2::new(
                elem.pos1.x / 2 + elem.pos2.x / 2 - anchor_pos.x,
                elem.pos1.y / 2 + elem.pos2.y / 2 - anchor_pos.y,
            );
            polys.rotate(crate::geom::eda_angle::EdaAngle::degrees(elem.rotation), center);
            add_primitive_poly(&mut pad, F_CU, &polys, 0, true);
        }
        pad.padstack.set_thermal_spoke_angle(ANGLE_90, F_CU);
        pad.padstack.layer_set = Lset::of(&[layer]);
        self.board.footprints[footprint].pads.push(pad);
    }
}

pub fn is_cardinal90(angle: EdaAngle) -> bool {
    let degrees = angle.normalized().0;
    degrees == 90.0 || degrees == 270.0
}

pub fn add_primitive_poly(pad: &mut Pad, layer: PcbLayerId, poly: &ShapePolySet, thickness: i32, filled: bool) {
    let mut no_hole = ShapePolySet::new();
    no_hole.append_set(poly);
    if no_hole.has_holes() {
        no_hole.fracture(true);
    }
    for index in 0..no_hole.outline_count() {
        let outline = ShapePolySet::from_outline(no_hole.coutline(index));
        let mut item = Shape::new(ShapeType::Poly);
        item.base.fill = if filled { FillType::FilledShape } else { FillType::NoFill };
        item.base.poly = file_poly_set(&outline);
        item.base.stroke = Stroke::new(thickness, LineStyle::Solid);
        pad.padstack.copper_layer_mut(layer).custom_shapes.push(crate::pcb::padstack::Primitive { shape: item, proxy: false });
    }
}
