// Port of KiCad 10.0.8 pcbnew/pcb_io/altium/altium_pcb.cpp: the Pads6 and Vias6 streams.

use crate::io_error::IoError;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::V2;
use crate::pcb::export::Severity;
use crate::pcb::footprint::{Footprint, FP_BOARD_ONLY, FP_EXCLUDE_FROM_BOM, FP_EXCLUDE_FROM_POS_FILES};
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::padstack::{DrillShape, PadShape, Padstack, PadstackMode, INNER_LAYERS};
use crate::pcb::shape::{FillType, LineStyle, PolySet, Shape, ShapeType, Stroke};
use crate::pcb::track::{BoardTrack, Via, ViaType};
use crate::pcb::trigo::{EdaAngle, ANGLE_90};

use super::binary_parser::AltiumBinaryParser;
use super::parser_pcb::*;
use super::parser_pcb_records::{APad6, AVia6};
use super::pcb::*;

const RECT_CHAMFER_ALL: i32 = 15;

fn smd_mask() -> Lset {
    Lset::of(&[F_CU, F_PASTE, F_MASK])
}

fn smd_mask_flipped() -> Lset {
    Lset::of(&[B_CU, B_PASTE, B_MASK])
}

fn unplated_hole_mask() -> Lset {
    Lset::of(&[F_CU, B_CU, F_MASK, B_MASK])
}

fn poly_points(points: &[V2]) -> PolySet {
    let mut chain = ShapeLineChain::new();
    for point in points {
        chain.append(*point, false);
    }
    chain.set_closed(true);
    vec![vec![file_chain(&chain)]]
}

fn is_through_via(elem: &AVia6) -> bool {
    let outside = |layer: u32| layer == layer::TOP_LAYER || layer == layer::BOTTOM_LAYER;
    outside(elem.layer_start) && outside(elem.layer_end)
}

fn is_pad_on_copper(elem: &APad6) -> bool {
    is_altium_layer_copper(elem.layer) || is_altium_layer_a_plane(elem.layer) || elem.layer == layer::MULTI_LAYER
}

fn set_copper_geometry(ps: &mut Padstack, elem: &APad6, layer: PcbLayerId, altium_idx: i32, shape: u8, size: V2) {
    let entry = elem
        .size_and_shape
        .as_deref()
        .filter(|_| (0..ALTIUM_PADSTACK_IDX_COUNT).contains(&altium_idx))
        .map(|sizes| (sizes, altium_idx as usize));
    ps.set_size(size, layer);
    if let Some((sizes, idx)) = entry && elem.holesize != 0 {
        ps.copper_layer_mut(layer).shape.offset = sizes.holeoffset[idx];
    }
    let props = &mut ps.copper_layer_mut(layer).shape;
    match shape {
        pad_shape::RECT => props.shape = PadShape::Rectangle,
        pad_shape::CIRCLE => match entry {
            Some((sizes, idx)) if sizes.alt_shape[idx] == pad_shape_alt::ROUNDRECT => {
                props.shape = PadShape::RoundRect;
                props.round_rect_radius_ratio = f64::from(sizes.cornerradius[idx]) / 200.0;
            }
            _ if size.x == size.y => props.shape = PadShape::Circle,
            _ => props.shape = PadShape::Oval,
        },
        pad_shape::OCTAGONAL => {
            props.shape = PadShape::ChamferedRect;
            props.chamfered_rect_positions = RECT_CHAMFER_ALL;
            props.chamfered_rect_ratio = 0.25;
        }
        _ => {}
    }
}

fn helper_parse_pad6_non_copper(elem: &APad6, layer: PcbLayerId, max_error: i32) -> Shape {
    let mut shape = Shape::new(ShapeType::Segment);
    let pos = elem.position;
    let size = elem.topsize;
    let corners = |dx: i32, dy: i32| [pos + V2::new(dx, dy), pos + V2::new(dx, -dy), pos + V2::new(-dx, -dy), pos + V2::new(-dx, dy)];
    let line_offset = || {
        if size.x < size.y {
            V2::new(0, size.y / 2 - size.x / 2)
        } else {
            V2::new(size.x / 2 - size.y / 2, 0)
        }
    };
    let filled_circle = |shape: &mut Shape| {
        shape.base.shape = ShapeType::Circle;
        shape.base.fill = FillType::FilledShape;
        shape.base.start = pos;
        shape.base.end = pos - V2::new(0, size.x / 4);
        shape.base.stroke = Stroke::new(size.x / 2, LineStyle::Solid);
    };
    match elem.topshape {
        pad_shape::RECT => {
            shape.base.shape = ShapeType::Poly;
            shape.base.fill = FillType::FilledShape;
            shape.set_layer(layer);
            shape.base.stroke = Stroke::new(0, LineStyle::Default);
            shape.base.poly = poly_points(&corners(size.x / 2, size.y / 2));
            if elem.direction != 0.0 {
                shape.base.rotate(pos, EdaAngle(elem.direction), max_error);
            }
        }
        pad_shape::CIRCLE => {
            let roundrect = elem.size_and_shape.as_deref().filter(|sizes| sizes.alt_shape[0] == pad_shape_alt::ROUNDRECT);
            if let Some(sizes) = roundrect {
                let cornerradius = i32::from(sizes.cornerradius[0]);
                let offset = (size.x.min(size.y) * cornerradius) / 200;
                shape.set_layer(layer);
                shape.base.stroke = Stroke::new(offset * 2, LineStyle::Solid);
                if cornerradius < 100 {
                    shape.base.shape = ShapeType::Poly;
                    shape.base.fill = FillType::FilledShape;
                    shape.base.poly = poly_points(&corners(size.x / 2 - offset, size.y / 2 - offset));
                } else if size.x == size.y {
                    filled_circle(&mut shape);
                } else {
                    shape.base.shape = ShapeType::Segment;
                    shape.base.start = pos + line_offset();
                    shape.base.end = pos - line_offset();
                }
                if elem.direction != 0.0 {
                    shape.base.rotate(pos, EdaAngle(elem.direction), max_error);
                }
            } else if size.x == size.y {
                shape.set_layer(layer);
                filled_circle(&mut shape);
            } else {
                shape.base.shape = ShapeType::Segment;
                shape.set_layer(layer);
                shape.base.stroke = Stroke::new(size.x.min(size.y), LineStyle::Solid);
                shape.base.start = pos + line_offset();
                shape.base.end = pos - line_offset();
                if elem.direction != 0.0 {
                    shape.base.rotate(pos, EdaAngle(elem.direction), max_error);
                }
            }
        }
        pad_shape::OCTAGONAL => {
            shape.base.shape = ShapeType::Poly;
            shape.base.fill = FillType::FilledShape;
            shape.set_layer(layer);
            shape.base.stroke = Stroke::new(0, LineStyle::Default);
            let [p11, p12, p22, p21] = corners(size.x / 2, size.y / 2);
            let chamfer = size.x.min(size.y) / 4;
            let chamfer_x = V2::new(chamfer, 0);
            let chamfer_y = V2::new(0, chamfer);
            shape.base.poly = poly_points(&[
                p11 - chamfer_x,
                p11 - chamfer_y,
                p12 + chamfer_y,
                p12 - chamfer_x,
                p22 + chamfer_x,
                p22 + chamfer_y,
                p21 - chamfer_y,
                p21 + chamfer_x,
            ]);
            if elem.direction != 0.0 {
                shape.base.rotate(pos, EdaAngle(elem.direction), max_error);
            }
        }
        _ => {}
    }
    shape
}

impl AltiumPcb<'_> {
    fn pad_message_prefix(&self, footprint: usize, error: bool) -> String {
        if self.footprint_name.is_empty() {
            format!("Footprint {}", self.board.footprints[footprint].reference())
        } else {
            let kind = if error { "Error loading" } else { "Loading" };
            format!("{kind} library '{}':\nFootprint {}", self.library, self.footprint_name)
        }
    }

    fn board_copper_layers(&self) -> Lset {
        if self.has_board { Lset::all_cu().and(self.board.enabled_layers) } else { Lset::all_cu() }
    }

    pub(super) fn parse_pads6_data(&mut self, reader: &mut AltiumBinaryParser) -> Result<(), IoError> {
        while reader.get_remaining_bytes() >= 4 {
            let elem = APad6::read(reader, &mut self.log)?;
            self.drain_log();
            self.apply_pad6(&elem)?;
        }
        reader.expect_fully_parsed("Pads6")
    }

    pub(super) fn apply_pad6(&mut self, elem: &APad6) -> Result<(), IoError> {
        if elem.component == ALTIUM_COMPONENT_NONE {
            self.convert_pads6_to_board_item(elem)
        } else {
            let footprint = self.helper_get_footprint(elem.component)?;
            self.convert_pads6_to_footprint_item(footprint, elem)
        }
    }

    fn convert_pads6_to_board_item(&mut self, elem: &APad6) -> Result<(), IoError> {
        if !is_pad_on_copper(elem) {
            let layer = self.non_copper_pad_layer(elem, None);
            self.board.drawings.push(Drawing::Shape(helper_parse_pad6_non_copper(elem, layer, self.board.design.max_error)));
            return Ok(());
        }
        let mut footprint = Footprint::new();
        footprint.set_position(elem.position);
        footprint.attributes = FP_BOARD_ONLY | FP_EXCLUDE_FROM_BOM | FP_EXCLUDE_FROM_POS_FILES;
        self.board.footprints.push(footprint.into());
        self.convert_pads6_to_footprint_item_on_copper(self.board.footprints.len() - 1, elem)
    }

    pub(super) fn convert_vias6_to_footprint_item(&mut self, footprint: usize, elem: &AVia6) -> Result<usize, IoError> {
        let fp_pos = self.board.footprints[footprint].pos;
        let mut pad = Pad::new(fp_pos, self.copper_layer_count());
        pad.number.clear();
        pad.net = self.get_net_code(elem.net)?;
        pad.pos = elem.position;
        let diameter = elem.diameter;
        pad.padstack.set_size(V2::new(diameter, diameter), F_CU);
        pad.padstack.drill.size = V2::new(elem.holesize, elem.holesize);
        pad.padstack.drill.shape = DrillShape::Circle;
        pad.padstack.copper_layer_mut(F_CU).shape.shape = PadShape::Circle;
        pad.set_attribute(PadAttrib::Pth);
        pad.padstack.layer_set = Lset::all_cu();
        let circle = |ps: &mut Padstack, layer: PcbLayerId, d: i32| {
            ps.set_size(V2::new(d, d), layer);
            ps.copper_layer_mut(layer).shape.shape = PadShape::Circle;
        };
        match elem.viamode {
            pad_mode::SIMPLE => pad.padstack.mode = PadstackMode::Normal,
            pad_mode::TOP_MIDDLE_BOTTOM => {
                pad.padstack.mode = PadstackMode::FrontInnerBack;
                circle(&mut pad.padstack, F_CU, elem.diameter_by_layer[ALTIUM_TOP_PADSTACK_IDX]);
                circle(&mut pad.padstack, INNER_LAYERS, elem.diameter_by_layer[ALTIUM_MID1_PADSTACK_IDX]);
                circle(&mut pad.padstack, B_CU, elem.diameter_by_layer[ALTIUM_BOTTOM_PADSTACK_IDX]);
            }
            _ => {
                pad.padstack.mode = PadstackMode::Custom;
                for layer in self.board_copper_layers().seq() {
                    let idx = self.helper_get_padstack_layer_index(layer);
                    let d = if idx < 0 { diameter } else { elem.diameter_by_layer[idx as usize] };
                    circle(&mut pad.padstack, layer, d);
                }
            }
        }
        let tent_top = altium_via_side_is_tented(
            elem.is_tent_top,
            elem.soldermask_expansion_manual,
            elem.soldermask_expansion_from_hole,
            elem.holesize,
            elem.soldermask_expansion_front,
            pad.size(F_CU).x,
        );
        let tent_bottom = altium_via_side_is_tented(
            elem.is_tent_bottom,
            elem.soldermask_expansion_manual,
            elem.soldermask_expansion_from_hole,
            elem.holesize,
            elem.soldermask_expansion_back,
            pad.size(B_CU).x,
        );
        pad.padstack.front_mask = Some(tent_top);
        if !tent_top {
            pad.padstack.layer_set.set(F_MASK);
        }
        pad.padstack.back_mask = Some(tent_bottom);
        if !tent_bottom {
            pad.padstack.layer_set.set(B_MASK);
        }
        if elem.soldermask_expansion_manual {
            pad.padstack.solder_mask_margin = Some(elem.soldermask_expansion_front);
        }
        let pads = &mut self.board.footprints[footprint].pads;
        pads.push(pad);
        Ok(pads.len() - 1)
    }

    pub(super) fn convert_pads6_to_footprint_item(&mut self, footprint: usize, elem: &APad6) -> Result<(), IoError> {
        if !is_pad_on_copper(elem) {
            let layer = self.non_copper_pad_layer(elem, Some(footprint));
            self.board.footprints[footprint].drawings.push(Drawing::Shape(helper_parse_pad6_non_copper(elem, layer, self.board.design.max_error)));
            return Ok(());
        }
        self.convert_pads6_to_footprint_item_on_copper(footprint, elem)
    }

    fn convert_pads6_to_footprint_item_on_copper(&mut self, footprint: usize, elem: &APad6) -> Result<(), IoError> {
        let fp_pos = self.board.footprints[footprint].pos;
        let mut pad = Pad::new(fp_pos, self.copper_layer_count());
        pad.number = elem.name.clone();
        pad.net = self.get_net_code(elem.net)?;
        pad.pos = elem.position;
        pad.set_orientation(EdaAngle(elem.direction));
        pad.padstack.set_thermal_spoke_angle(ANGLE_90, F_CU);
        if elem.holesize == 0 {
            pad.set_attribute(PadAttrib::Smd);
        } else {
            if elem.layer != layer::MULTI_LAYER {
                let prefix = self.pad_message_prefix(footprint, true);
                self.report(format!("{prefix} pad {} is not marked as multilayer, but is a TH pad.", elem.name), Severity::Error);
            }
            pad.set_attribute(if elem.plated { PadAttrib::Pth } else { PadAttrib::Npth });
            let hole = V2::new(elem.holesize, elem.holesize);
            match elem.size_and_shape.as_deref() {
                Some(sizes) if sizes.holeshape == pad_hole_shape::SLOT => {
                    pad.padstack.drill.shape = DrillShape::Oblong;
                    pad.padstack.drill.size = altium_slot_drill_size(elem.holesize, sizes.slotsize, sizes.slotrotation).0;
                }
                _ => {
                    pad.padstack.drill.shape = DrillShape::Circle;
                    pad.padstack.drill.size = hole;
                }
            }
        }
        let ps = &mut pad.padstack;
        match elem.padmode {
            pad_mode::SIMPLE => {
                ps.mode = PadstackMode::Normal;
                set_copper_geometry(ps, elem, F_CU, ALTIUM_TOP_PADSTACK_IDX as i32, elem.topshape, elem.topsize);
            }
            pad_mode::TOP_MIDDLE_BOTTOM => {
                ps.mode = PadstackMode::FrontInnerBack;
                set_copper_geometry(ps, elem, F_CU, ALTIUM_TOP_PADSTACK_IDX as i32, elem.topshape, elem.topsize);
                set_copper_geometry(ps, elem, INNER_LAYERS, ALTIUM_MID1_PADSTACK_IDX as i32, elem.midshape, elem.midsize);
                set_copper_geometry(ps, elem, B_CU, ALTIUM_BOTTOM_PADSTACK_IDX as i32, elem.botshape, elem.botsize);
            }
            pad_mode::FULL_STACK => {
                ps.mode = PadstackMode::Custom;
                set_copper_geometry(ps, elem, F_CU, self.helper_get_padstack_layer_index(F_CU), elem.topshape, elem.topsize);
                set_copper_geometry(ps, elem, B_CU, self.helper_get_padstack_layer_index(B_CU), elem.botshape, elem.botsize);
                let internal = if self.has_board { self.board.enabled_layers.and(Lset::internal_cu()) } else { Lset::internal_cu() };
                for layer in internal.seq() {
                    let idx = self.helper_get_padstack_layer_index(layer);
                    let inner = idx - ALTIUM_MID2_PADSTACK_IDX as i32;
                    match elem.size_and_shape.as_deref() {
                        Some(sizes) if inner >= 0 && (inner as usize) < sizes.inner_size.len() => {
                            let inner = inner as usize;
                            set_copper_geometry(ps, elem, layer, idx, sizes.inner_shape[inner], sizes.inner_size[inner]);
                        }
                        _ => set_copper_geometry(ps, elem, layer, idx, elem.midshape, elem.midsize),
                    }
                }
            }
            _ => {}
        }
        ps.layer_set = match elem.layer {
            layer::TOP_LAYER => smd_mask(),
            layer::BOTTOM_LAYER => smd_mask_flipped(),
            layer::MULTI_LAYER if elem.plated => Pad::pth_mask(),
            layer::MULTI_LAYER => unplated_hole_mask(),
            other => Lset::of(&[self.get_kicad_layer(other)]),
        };
        if elem.pastemaskexpansionmode == mode::MANUAL {
            ps.solder_paste_margin = Some(elem.pastemaskexpansionmanual);
        }
        if elem.soldermaskexpansionmode == mode::MANUAL {
            ps.solder_mask_margin = Some(elem.soldermaskexpansionmanual);
        }
        if elem.is_tent_top {
            ps.layer_set.reset(F_MASK);
        }
        if elem.is_tent_bottom {
            ps.layer_set.reset(B_MASK);
        }
        pad.pad_to_die_length = elem.pad_to_die_length;
        pad.pad_to_die_delay = elem.pad_to_die_delay;
        self.board.footprints[footprint].pads.push(pad);
        Ok(())
    }

    fn non_copper_pad_layer(&mut self, elem: &APad6, footprint: Option<usize>) -> PcbLayerId {
        let klayer = self.get_kicad_layer(elem.layer);
        if klayer != UNDEFINED_LAYER {
            return klayer;
        }
        let prefix = match footprint {
            Some(footprint) => format!("{} non-copper pad", self.pad_message_prefix(footprint, false)),
            None => "Non-copper pad".to_string(),
        };
        self.report(
            format!(
                "{prefix} {} found on an Altium layer ({}) with no KiCad equivalent. It has been moved to KiCad layer Eco1_User.",
                elem.name, elem.layer
            ),
            Severity::Info,
        );
        ECO1_USER
    }

    pub(super) fn parse_vias6_data(&mut self, reader: &mut AltiumBinaryParser) -> Result<(), IoError> {
        while reader.get_remaining_bytes() >= 4 {
            let elem = AVia6::read(reader)?;
            self.apply_via6(elem)?;
        }
        reader.expect_fully_parsed("Vias6")
    }

    pub(super) fn apply_via6(&mut self, elem: AVia6) -> Result<(), IoError> {
        let component = elem.component as usize;
        if is_through_via(&elem)
            && elem.net != ALTIUM_NET_UNCONNECTED
            && elem.component != ALTIUM_COMPONENT_NONE
            && component < self.components.len()
        {
            self.pending_component_vias.push((self.components[component], elem));
        } else {
            self.convert_vias6_to_board_item(&elem)?;
        }
        Ok(())
    }

    pub(super) fn convert_vias6_to_board_item(&mut self, elem: &AVia6) -> Result<(), IoError> {
        let mut via = Via::new();
        via.pos = elem.position;
        via.padstack.drill.size = V2::new(elem.holesize, elem.holesize);
        via.net = self.get_net_code(elem.net)?;
        via.locked = elem.is_locked;
        let outside = |layer: u32| layer == layer::TOP_LAYER || layer == layer::BOTTOM_LAYER;
        via.via_type = match (outside(elem.layer_start), outside(elem.layer_end)) {
            (true, true) => ViaType::Through,
            (false, false) => ViaType::Buried,
            _ => ViaType::Blind,
        };
        let start_klayer = self.get_kicad_layer(elem.layer_start);
        let end_klayer = self.get_kicad_layer(elem.layer_end);
        if !start_klayer.is_copper() || !end_klayer.is_copper() {
            return Ok(());
        }
        via.padstack.drill.start = start_klayer;
        via.padstack.drill.end = end_klayer;
        via.sanitize_layers(self.copper_layer_count());
        let width = |ps: &mut Padstack, layer: PcbLayerId, d: i32| ps.set_size(V2::new(d, d), layer);
        match elem.viamode {
            pad_mode::TOP_MIDDLE_BOTTOM => {
                via.padstack.mode = PadstackMode::FrontInnerBack;
                width(&mut via.padstack, F_CU, elem.diameter_by_layer[ALTIUM_TOP_PADSTACK_IDX]);
                width(&mut via.padstack, INNER_LAYERS, elem.diameter_by_layer[ALTIUM_MID1_PADSTACK_IDX]);
                width(&mut via.padstack, B_CU, elem.diameter_by_layer[ALTIUM_BOTTOM_PADSTACK_IDX]);
            }
            pad_mode::FULL_STACK => {
                via.padstack.mode = PadstackMode::Custom;
                for layer in Lset::all_cu().and(self.board.enabled_layers).seq() {
                    let idx = self.helper_get_padstack_layer_index(layer);
                    let d = if idx < 0 { elem.diameter } else { elem.diameter_by_layer[idx as usize] };
                    width(&mut via.padstack, layer, d);
                }
            }
            _ => width(&mut via.padstack, F_CU, elem.diameter),
        }
        via.padstack.front_mask = Some(altium_via_side_is_tented(
            elem.is_tent_top,
            elem.soldermask_expansion_manual,
            elem.soldermask_expansion_from_hole,
            elem.holesize,
            elem.soldermask_expansion_front,
            via.padstack.copper_layer(F_CU).shape.size.x,
        ));
        via.padstack.back_mask = Some(altium_via_side_is_tented(
            elem.is_tent_bottom,
            elem.soldermask_expansion_manual,
            elem.soldermask_expansion_from_hole,
            elem.holesize,
            elem.soldermask_expansion_back,
            via.padstack.copper_layer(B_CU).shape.size.x,
        ));
        self.board.tracks.push(BoardTrack::Via(via));
        Ok(())
    }
}
