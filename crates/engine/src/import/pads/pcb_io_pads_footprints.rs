// Port of KiCad 10.0.8 pcbnew/pcb_io/pads/pcb_io_pads.cpp: loadFootprints, loadReuseBlockGroups and loadTestPoints.

use std::collections::BTreeMap;

use crate::core::pcb_item::{move_footprint, BoardItem};
use crate::core::pcb_transform::{flip_item, set_footprint_orientation, FlipContext};
use crate::geom::shape::FlipDirection;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::footprint::{Footprint, LibId, FP_BOARD_ONLY};
use crate::pcb::group::Group;
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::padstack::{DrillShape, PadShape, PadstackMode};
use crate::pcb::shape::{LineStyle, Shape, ShapeType, Stroke};
use crate::pcb::text::{Field, FieldId, HAlign, Text, VAlign};
use crate::pcb::trigo::{rotate_point, EdaAngle};
use crate::pcb::units::ki_round;
use crate::pcb::zone::ZoneConnection;

use super::common::{convert_inverted_net_name, generate_deterministic_uuid};
use super::layer_mapper::{LAYER_PAD_STACK_BOTTOM, LAYER_PAD_STACK_TOP, LAYER_SOLDERMASK_BOTTOM, LAYER_SOLDERMASK_TOP};
use super::parser_types as pads;
use super::pcb_io_pads::{from_utf8, PcbIoPads};
use super::unit_converter::{INCHES_TO_NM, MILS_TO_NM, MM_TO_NM};

const PADS_PCB_TEXT_HEIGHT_SCALE: f64 = 0.69;
const PADS_PCB_TEXT_WIDTH_SCALE: f64 = 0.64;
const PADS_TEXT_ANCHOR_OFFSET_NM: i32 = 350000;
const RECT_CHAMFER_ALL: i32 = 15;

fn add_user_field(footprint: &mut Footprint, name: &str, value: &str) -> usize {
    let mut text = Text::new_in_footprint(footprint.pos, footprint.layer);
    text.layer = CMTS_USER;
    text.base.visible = false;
    text.base.text = value.to_string();
    let ordinal = footprint.next_field_ordinal();
    footprint.fields.push(Field { text, id: FieldId::User, ordinal, name: name.to_string() });
    footprint.fields.len() - 1
}

fn field_index(footprint: &Footprint, id: FieldId) -> usize {
    footprint.fields.iter().position(|f| f.id == id).expect("mandatory fields exist")
}

fn set_field_text(footprint: &mut Footprint, id: FieldId, text: String) {
    let index = field_index(footprint, id);
    footprint.fields[index].text.base.text = text;
}

fn set_footprint_position(footprint: &mut Footprint, pos: V2) {
    let delta = pos - footprint.pos;
    move_footprint(footprint, delta);
}

fn split_alternates(text: &str) -> Vec<String> {
    let mut segments = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        match rest.find(':') {
            Some(index) => {
                segments.push(rest[..index].to_string());
                rest = &rest[index + 1..];
            }
            None => {
                segments.push(rest.to_string());
                break;
            }
        }
    }
    segments
}

impl PcbIoPads<'_> {
    fn decal_scaler(&self, decal_scale: f64, val: f64) -> i32 {
        if decal_scale > 0.0 { ki_round(val * decal_scale) } else { self.scale_size(val) }
    }

    fn apply_corner_radius(&self, decal_scale: f64, layer_def: &pads::PadStackLayer, pad: &mut Pad, kicad_layer: PcbLayerId, size: V2, default_round: bool) {
        let props = &mut pad.padstack.copper_layer_mut(kicad_layer).shape;
        if layer_def.corner_radius > 0.0 {
            let min_dim = size.x.min(size.y);
            let radius = self.decal_scaler(decal_scale, layer_def.corner_radius) as f64;
            let ratio = if min_dim > 0 { (radius / min_dim as f64).min(0.5) } else { 0.25 };

            if layer_def.chamfered {
                props.shape = PadShape::ChamferedRect;
                props.round_rect_radius_ratio = 0.0;
                props.chamfered_rect_ratio = ratio.clamp(0.0, 0.5);
                props.chamfered_rect_positions = RECT_CHAMFER_ALL;
            } else {
                props.shape = PadShape::RoundRect;
                props.round_rect_radius_ratio = ratio.clamp(0.0, 0.5);
            }
        } else if default_round {
            props.shape = PadShape::RoundRect;
            props.round_rect_radius_ratio = 0.25;
        } else {
            props.shape = PadShape::Rectangle;
        }
    }

    fn convert_pad_shape(&self, decal_scale: f64, layer_def: &pads::PadStackLayer, pad: &mut Pad, kicad_layer: PcbLayerId) {
        let shape = layer_def.shape.as_str();
        let size = V2 {
            x: self.decal_scaler(decal_scale, layer_def.size_b).max(self.min_object_size),
            y: self.decal_scaler(decal_scale, layer_def.size_a).max(self.min_object_size),
        };

        match shape {
            "R" | "C" | "A" | "RT" => {
                pad.padstack.copper_layer_mut(kicad_layer).shape.shape = PadShape::Circle;
                pad.padstack.set_size(V2 { x: size.x, y: size.x }, kicad_layer);
            }
            "S" | "ST" => {
                let side = if layer_def.size_b > 0.0 { size.x } else { size.y };
                let sq_size = V2 { x: side, y: side };
                self.apply_corner_radius(decal_scale, layer_def, pad, kicad_layer, sq_size, false);
                pad.padstack.set_size(sq_size, kicad_layer);
            }
            "O" | "OT" => {
                pad.padstack.copper_layer_mut(kicad_layer).shape.shape = PadShape::Oval;
                pad.padstack.set_size(size, kicad_layer);
            }
            "RF" => {
                self.apply_corner_radius(decal_scale, layer_def, pad, kicad_layer, size, false);
                pad.padstack.set_size(size, kicad_layer);
            }
            "OF" => {
                pad.padstack.copper_layer_mut(kicad_layer).shape.shape = PadShape::Oval;
                pad.padstack.set_size(size, kicad_layer);
            }
            "RC" | "OC" => {
                self.apply_corner_radius(decal_scale, layer_def, pad, kicad_layer, size, true);
                pad.padstack.set_size(size, kicad_layer);
            }
            _ => {
                pad.padstack.copper_layer_mut(kicad_layer).shape.shape = PadShape::Circle;
                pad.padstack.set_size(V2 { x: size.x, y: size.x }, kicad_layer);
            }
        }

        if layer_def.finger_offset != 0.0 {
            pad.padstack.copper_layer_mut(kicad_layer).shape.offset = V2 { x: self.decal_scaler(decal_scale, layer_def.finger_offset), y: 0 };
        }
    }

    fn map_pads_layer(&self, pads_layer: i32) -> PcbLayerId {
        let layer_count = self.parser.parameters.layer_count;
        if pads_layer == -2 || pads_layer == 1 {
            return F_CU;
        } else if pads_layer == -1 || pads_layer == layer_count {
            return B_CU;
        } else if pads_layer > 1 && pads_layer < layer_count {
            let inner_idx = pads_layer - 2;

            if (0..30).contains(&inner_idx) {
                return PcbLayerId(IN1_CU.0 + inner_idx * 2);
            }
        }

        UNDEFINED_LAYER
    }

    fn build_pad(&self, part: &pads::Part, decal: &pads::PartDecal, decal_scale: f64, term_idx: usize, fp_pos: V2, part_orient: EdaAngle) -> Pad {
        let term = &decal.terminals[term_idx];
        let mut pad = Pad::new(fp_pos, self.board.copper_layer_count);

        pad.number = term.name.clone();

        let pad_pos = rotate_point(V2 { x: self.decal_scaler(decal_scale, term.x), y: -self.decal_scaler(decal_scale, term.y) }, part_orient);
        pad.pos = fp_pos + pad_pos;

        let pin_num = (term_idx + 1) as i32;

        let stack = decal.pad_stacks.get(&pin_num).or_else(|| decal.pad_stacks.get(&0));

        if let Some(stack) = stack.filter(|stack| !stack.is_empty()) {
            let mut drill = 0.0;
            let mut plated = true;
            let mut slot_length = 0.0;
            let mut slot_orientation = 0.0;
            let mut pad_rotation = 0.0;

            for layer_def in stack {
                if layer_def.drill > 0.0 {
                    drill = layer_def.drill;
                    plated = layer_def.plated;
                    slot_length = layer_def.slot_length;
                    slot_orientation = layer_def.slot_orientation;
                    pad_rotation = layer_def.rotation;
                    break;
                }
            }

            let mut layer_set = Lset::EMPTY;
            let layer_count = self.parser.parameters.layer_count;

            let has_explicit_layers =
                stack.iter().any(|layer_def| layer_def.layer == -2 || layer_def.layer == -1 || layer_def.layer == 1 || layer_def.layer == layer_count);

            let mut shape_rotation = 0.0;
            let mut shape_rotation_set = false;

            let mut explicitly_seen_tech = Lset::EMPTY;

            for layer_def in stack {
                if layer_def.layer > 0 {
                    let check = self.get_mapped_layer(layer_def.layer);

                    if check == F_MASK || check == B_MASK || check == F_PASTE || check == B_PASTE {
                        explicitly_seen_tech.set(check);
                    }
                }
            }

            if has_explicit_layers {
                let shape_key = |layer_def: &pads::PadStackLayer| format!("{}|{:.6}|{}", layer_def.shape, layer_def.corner_radius, layer_def.chamfered as i32);

                let mut front_shape = String::new();
                let mut back_shape = String::new();

                for layer_def in stack {
                    if layer_def.size_a <= 0.0 {
                        continue;
                    }

                    if matches!(layer_def.shape.as_str(), "RT" | "ST" | "RA" | "SA") {
                        continue;
                    }

                    let mapped = self.map_pads_layer(layer_def.layer);

                    if mapped == F_CU && front_shape.is_empty() {
                        front_shape = shape_key(layer_def);
                    } else if mapped == B_CU && back_shape.is_empty() {
                        back_shape = shape_key(layer_def);
                    }
                }

                if !front_shape.is_empty() && !back_shape.is_empty() && front_shape != back_shape {
                    pad.padstack.mode = PadstackMode::FrontInnerBack;
                }
            }

            let mut normal_copper_set = false;

            for layer_def in stack {
                if layer_def.layer == 0 {
                    if !has_explicit_layers {
                        layer_set = if drill > 0.0 { Lset::all_cu() } else { Lset::of(&[F_CU, B_CU]) };
                        self.convert_geometry(decal_scale, layer_def, &mut pad, F_CU, &mut shape_rotation, &mut shape_rotation_set);

                        if drill == 0.0 {
                            let front_shape = pad.shape(F_CU);
                            let front_size = pad.size(F_CU);
                            pad.padstack.copper_layer_mut(B_CU).shape.shape = front_shape;
                            pad.padstack.set_size(front_size, B_CU);
                        }
                    }

                    continue;
                }

                if layer_def.size_a <= 0.0 {
                    continue;
                }

                if layer_def.shape == "RT" || layer_def.shape == "ST" {
                    pad.padstack.copper_layer_mut(F_CU).zone_connection = Some(ZoneConnection::Thermal as i32);

                    if layer_def.thermal_spoke_width > 0.0 {
                        pad.padstack.copper_layer_mut(F_CU).thermal_spoke_width = Some(self.decal_scaler(decal_scale, layer_def.thermal_spoke_width));
                    }

                    if layer_def.thermal_outer_diameter > layer_def.size_a {
                        let gap = (layer_def.thermal_outer_diameter - layer_def.size_a) / 2.0;
                        let scaled_gap = self.decal_scaler(decal_scale, gap);

                        if scaled_gap > 0 {
                            pad.padstack.copper_layer_mut(F_CU).thermal_gap = Some(scaled_gap);
                        }
                    }

                    if layer_def.thermal_spoke_orientation != 0.0 {
                        pad.padstack.set_thermal_spoke_angle(EdaAngle(layer_def.thermal_spoke_orientation), F_CU);
                    }

                    continue;
                }

                if layer_def.shape == "RA" || layer_def.shape == "SA" {
                    continue;
                }

                let kicad_layer = self.map_pads_layer(layer_def.layer);

                if kicad_layer == UNDEFINED_LAYER && layer_def.layer > 0 {
                    let tech_layer = self.get_mapped_layer(layer_def.layer);

                    if tech_layer == F_MASK || tech_layer == B_MASK || tech_layer == F_PASTE || tech_layer == B_PASTE {
                        layer_set.set(tech_layer);
                    }
                } else if kicad_layer != UNDEFINED_LAYER {
                    layer_set.set(kicad_layer);

                    let is_copper = kicad_layer.is_copper();

                    if is_copper && normal_copper_set && pad.padstack.mode == PadstackMode::Normal {
                        continue;
                    }

                    self.convert_geometry(decal_scale, layer_def, &mut pad, kicad_layer, &mut shape_rotation, &mut shape_rotation_set);

                    if is_copper {
                        normal_copper_set = true;
                    }
                }
            }

            if !layer_set.any() {
                layer_set.set(F_CU);
                self.convert_geometry(decal_scale, &stack[0], &mut pad, F_CU, &mut shape_rotation, &mut shape_rotation_set);
            }

            pad.set_orientation(part_orient + EdaAngle(shape_rotation));

            if drill == 0.0 {
                if layer_set.contains(F_CU) && !layer_set.contains(F_MASK) && !explicitly_seen_tech.contains(F_MASK) {
                    layer_set.set(F_MASK);
                }

                if layer_set.contains(F_CU) && !layer_set.contains(F_PASTE) && !explicitly_seen_tech.contains(F_PASTE) {
                    layer_set.set(F_PASTE);
                }

                if layer_set.contains(B_CU) && !layer_set.contains(B_MASK) && !explicitly_seen_tech.contains(B_MASK) {
                    layer_set.set(B_MASK);
                }

                if layer_set.contains(B_CU) && !layer_set.contains(B_PASTE) && !explicitly_seen_tech.contains(B_PASTE) {
                    layer_set.set(B_PASTE);
                }
            }

            if slot_length > 0.0 && slot_length != drill {
                pad.padstack.drill.shape = DrillShape::Oblong;

                let drill_minor = self.decal_scaler(decal_scale, drill);
                let drill_major = self.decal_scaler(decal_scale, slot_length);

                let mut rel_angle = slot_orientation - pad_rotation;

                rel_angle %= 360.0;

                if rel_angle < 0.0 {
                    rel_angle += 360.0;
                }

                let vertical = (rel_angle > 45.0 && rel_angle < 135.0) || (rel_angle > 225.0 && rel_angle < 315.0);

                if vertical {
                    pad.padstack.drill.size = V2 { x: drill_minor, y: drill_major };
                } else {
                    pad.padstack.drill.size = V2 { x: drill_major, y: drill_minor };
                }
            } else {
                let size = self.decal_scaler(decal_scale, drill);
                pad.padstack.drill.size = V2 { x: size, y: size };
            }

            if drill == 0.0 {
                pad.set_attribute(PadAttrib::Smd);
            } else {
                if plated {
                    pad.set_attribute(PadAttrib::Pth);
                } else {
                    pad.set_attribute(PadAttrib::Npth);
                }

                let mask_paste_bits = layer_set.and(Lset::of(&[F_MASK, B_MASK, F_PASTE, B_PASTE]));
                layer_set = Lset::all_cu().or(mask_paste_bits);
            }

            pad.padstack.layer_set = layer_set;
        } else {
            let fallback_size = self.decal_scaler(decal_scale, 1.5).max(self.min_object_size);
            pad.padstack.set_size(V2 { x: fallback_size, y: fallback_size }, F_CU);
            pad.padstack.copper_layer_mut(F_CU).shape.shape = PadShape::Circle;
            pad.set_attribute(PadAttrib::Pth);
            pad.padstack.layer_set = Lset::all_cu();
        }

        let pin_key = format!("{}.{}", part.name, term.name);

        if let Some(net_name) = self.pin_to_net_map.get(&pin_key) && let Some(net) = self.find_net(net_name) {
            pad.net = net;
        }

        pad
    }

    fn convert_geometry(&self, decal_scale: f64, layer_def: &pads::PadStackLayer, pad: &mut Pad, kicad_layer: PcbLayerId, shape_rotation: &mut f64, shape_rotation_set: &mut bool) {
        self.convert_pad_shape(decal_scale, layer_def, pad, kicad_layer);

        if !*shape_rotation_set {
            *shape_rotation = layer_def.rotation;
            *shape_rotation_set = true;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_attributes(
        &self,
        footprint: &mut Footprint,
        part: &pads::Part,
        attrs: &[pads::Attribute],
        instance_attrs: Option<&BTreeMap<String, String>>,
        part_type: Option<&pads::PartType>,
        scaler: &dyn Fn(f64) -> i32,
    ) {
        for attr in attrs {
            let index;

            if attr.name == "Ref.Des." {
                index = field_index(footprint, FieldId::Reference);
            } else if attr.name == "Part Type" || attr.name == "VALUE" {
                index = field_index(footprint, FieldId::Value);
            } else {
                let mut attr_value = String::new();

                if let Some(instance_attrs) = instance_attrs && let Some(value) = instance_attrs.get(&attr.name) {
                    attr_value = value.clone();
                }

                if attr_value.is_empty() && let Some(part_type) = part_type && let Some(value) = part_type.attributes.get(&attr.name) {
                    attr_value = value.clone();
                }

                if attr_value.is_empty() {
                    continue;
                }

                let mut field_layer = self.get_mapped_layer(attr.level);

                if field_layer == UNDEFINED_LAYER {
                    field_layer = CMTS_USER;
                } else if field_layer.is_copper() {
                    field_layer = if field_layer.is_back() { B_SILKS } else { F_SILKS };
                }

                let new_index = add_user_field(footprint, &from_utf8(&attr.name), &from_utf8(&attr_value));
                footprint.fields[new_index].text.layer = field_layer;
                footprint.fields[new_index].text.base.visible = true;
                index = new_index;
            }

            let scaled_size = scaler(attr.height);
            let char_height = (scaled_size as f64 * PADS_PCB_TEXT_HEIGHT_SCALE) as i32;
            let char_width = (scaled_size as f64 * PADS_PCB_TEXT_WIDTH_SCALE) as i32;
            let fp_pos = footprint.pos;
            let text = &mut footprint.fields[index].text;
            text.base.set_text_size(V2 { x: char_width, y: char_height });

            if attr.width > 0.0 {
                text.base.stroke_width = scaler(attr.width);
            }

            let part_orient = EdaAngle(part.rotation);
            let mut offset = rotate_point(V2 { x: scaler(attr.x), y: -scaler(attr.y) }, part_orient);

            let text_angle = EdaAngle(attr.orientation) + part_orient;
            let text_shift = rotate_point(V2 { x: -PADS_TEXT_ANCHOR_OFFSET_NM, y: 0 }, text_angle);
            offset = offset + text_shift;

            text.base.pos = fp_pos + offset;
            text.base.set_text_angle(text_angle);
            text.base.keep_upright = false;
            text.base.visible = attr.visible;

            text.base.h_align = match attr.hjust.as_str() {
                "LEFT" => HAlign::Left,
                "RIGHT" => HAlign::Right,
                _ => HAlign::Center,
            };

            text.base.v_align = match attr.vjust.as_str() {
                "UP" => VAlign::Bottom,
                "DOWN" => VAlign::Top,
                _ => VAlign::Center,
            };
        }
    }

    pub(super) fn load_footprints(&mut self) {
        let parser = self.parser;

        for pads_part in &parser.parts {
            let mut footprint = Footprint::new();
            set_field_text(&mut footprint, FieldId::Reference, pads_part.name.clone());

            let symbol_uuid = generate_deterministic_uuid(&pads_part.name);
            footprint.path = format!("/{symbol_uuid}");

            let mut decal_name = pads_part.decal.clone();

            if !pads_part.explicit_decal && let Some(part_type) = parser.part_types.get(&decal_name) {
                decal_name = part_type.decal_name.clone();
            }

            let decal_list = split_alternates(&decal_name);

            let mut actual_decal_name = String::new();
            let mut found_valid_decal = false;

            if pads_part.alt_decal_index >= 0 && (pads_part.alt_decal_index as usize) < decal_list.len() {
                let alt_decal = &decal_list[pads_part.alt_decal_index as usize];

                if parser.decals.contains_key(alt_decal) {
                    actual_decal_name = alt_decal.clone();
                    found_valid_decal = true;
                }
            }

            if !found_valid_decal {
                for decal in &decal_list {
                    if parser.decals.contains_key(decal) {
                        actual_decal_name = decal.clone();
                        found_valid_decal = true;
                        break;
                    }
                }
            }

            if found_valid_decal {
                decal_name = actual_decal_name;
            }

            footprint.fpid = LibId { library: String::new(), item: from_utf8(&decal_name) };

            set_field_text(&mut footprint, FieldId::Value, pads_part.decal.clone());

            if !pads_part.alternate_decals.is_empty() {
                let alternates: Vec<String> = pads_part.alternate_decals.iter().map(|decal| from_utf8(decal)).collect();
                add_user_field(&mut footprint, "PADS_Alternate_Decals", &alternates.join(", "));
            }

            let part_coord_scaler = |val: f64, is_x: bool| -> i32 {
                let origin = if is_x { self.origin_x } else { self.origin_y };

                let mut part_factor = self.scale_factor;

                if !parser.is_basic_units {
                    match pads_part.units.as_str() {
                        "M" => part_factor = MILS_TO_NM,
                        "MM" => part_factor = MM_TO_NM,
                        "I" => part_factor = INCHES_TO_NM,
                        "D" => part_factor = MILS_TO_NM,
                        _ => {}
                    }
                }

                let origin_nm = (origin * self.scale_factor).round() as i64;
                let val_nm = (val * part_factor).round() as i64;

                let mut res_nm = val_nm - origin_nm;

                if !is_x {
                    res_nm = -res_nm;
                }

                res_nm.clamp(i32::MIN as i64, i32::MAX as i64) as i32
            };

            let new_pos = V2 { x: part_coord_scaler(pads_part.location.x, true), y: part_coord_scaler(pads_part.location.y, false) };
            set_footprint_position(&mut footprint, new_pos);

            set_footprint_orientation(&mut footprint, EdaAngle(pads_part.rotation), self.board.design.max_error);

            footprint.layer = F_CU;

            let part_type = parser.part_types.get(&pads_part.decal);
            let instance_attrs = parser.part_instance_attrs.get(&pads_part.name);

            let decal = parser.decals.get(&decal_name);

            let decal_scale = decal.map_or(0.0, |decal| self.decal_unit_scale(&decal.units));

            if let Some(decal) = decal {
                let decal_scaler = |val: f64| self.decal_scaler(decal_scale, val);
                self.apply_attributes(&mut footprint, pads_part, &decal.attributes, instance_attrs, part_type, &decal_scaler);
            }

            let part_scaler = |val: f64| -> i32 {
                if !parser.is_basic_units && pads_part.units == "M" {
                    return ki_round(val * MILS_TO_NM);
                }

                if pads_part.units == "M" {
                    return ki_round(val);
                }

                self.scale_size(val)
            };

            self.apply_attributes(&mut footprint, pads_part, &pads_part.attributes, instance_attrs, part_type, &part_scaler);

            let value_index = field_index(&footprint, FieldId::Value);
            footprint.fields[value_index].text.base.visible = false;

            if let Some(block_name) = self.part_to_block_map.get(&pads_part.name) {
                add_user_field(&mut footprint, "PADS_Reuse_Block", &from_utf8(block_name));
            }

            let Some(decal) = decal else {
                self.board.footprints.push(footprint.into());
                continue;
            };

            let part_orient = EdaAngle(pads_part.rotation);

            for term_idx in 0..decal.terminals.len() {
                let pad = self.build_pad(pads_part, decal, decal_scale, term_idx, footprint.pos, part_orient);
                footprint.pads.push(pad);
            }

            for item in &decal.items {
                if item.points.is_empty() {
                    continue;
                }

                let shape_layer;

                if item.layer == 0 {
                    shape_layer = F_SILKS;
                } else {
                    let mapped_layer = self.get_mapped_layer(item.layer);

                    if mapped_layer.is_copper() {
                        shape_layer = if mapped_layer == B_CU { B_SILKS } else { F_SILKS };
                    } else {
                        shape_layer = mapped_layer;
                    }
                }

                if shape_layer == UNDEFINED_LAYER {
                    continue;
                }

                let is_circle = item.item_type == "CIRCLE";
                let is_closed = item.item_type == "CLOSED" || is_circle;

                let fp_pos = footprint.pos;
                let scaler = |val: f64| self.decal_scaler(decal_scale, val);
                let to_point = |x: f64, y: f64| V2 { x: scaler(x), y: -scaler(y) };

                if is_circle && item.points.len() >= 2 {
                    let mut shape = Shape::new(ShapeType::Circle);
                    shape.set_layer(shape_layer);

                    let (x1, y1) = (item.points[0].x, item.points[0].y);
                    let (x2, y2) = (item.points[1].x, item.points[1].y);

                    let cx = (x1 + x2) / 2.0;
                    let cy = (y1 + y2) / 2.0;

                    let radius = ((x2 - x1) * (x2 - x1) + (y2 - y1) * (y2 - y1)).sqrt() / 2.0;

                    let scaled_radius = scaler(radius).max(self.min_object_size);
                    let mut center = to_point(cx, cy);
                    let mut pt_on_circle = V2 { x: center.x + scaled_radius, y: center.y };

                    center = rotate_point(center, part_orient);
                    pt_on_circle = rotate_point(pt_on_circle, part_orient);

                    shape.base.start = fp_pos + center;
                    shape.base.end = fp_pos + pt_on_circle;
                    shape.base.stroke = Stroke::new(scaler(item.width), LineStyle::Solid);

                    footprint.drawings.push(Drawing::Shape(shape));

                    continue;
                }

                if item.points.len() < 2 {
                    continue;
                }

                let push_segment = |footprint: &mut Footprint, p_from: &pads::ArcPoint, p_to: &pads::ArcPoint| {
                    let mut shape = Shape::new(ShapeType::Segment);
                    shape.set_layer(shape_layer);
                    shape.base.stroke = Stroke::new(scaler(item.width), LineStyle::Solid);

                    if p_to.is_arc {
                        shape.base.shape = ShapeType::Arc;
                        let mut center = to_point(p_to.arc.cx, p_to.arc.cy);
                        let mut start = to_point(p_from.x, p_from.y);
                        let mut end = to_point(p_to.x, p_to.y);

                        if p_to.arc.delta_angle > 0.0 {
                            std::mem::swap(&mut start, &mut end);
                        }

                        center = rotate_point(center, part_orient);
                        start = rotate_point(start, part_orient);
                        end = rotate_point(end, part_orient);

                        shape.base.arc_center = fp_pos + center;
                        shape.base.start = fp_pos + start;
                        shape.base.end = fp_pos + end;
                    } else {
                        let start = rotate_point(to_point(p_from.x, p_from.y), part_orient);
                        let end = rotate_point(to_point(p_to.x, p_to.y), part_orient);

                        shape.base.start = fp_pos + start;
                        shape.base.end = fp_pos + end;
                    }

                    footprint.drawings.push(Drawing::Shape(shape));
                };

                for i in 0..item.points.len() - 1 {
                    push_segment(&mut footprint, &item.points[i], &item.points[i + 1]);
                }

                if is_closed && item.points.len() > 2 {
                    let p_last = item.points[item.points.len() - 1];
                    let p_first = item.points[0];
                    push_segment(&mut footprint, &p_last, &p_first);
                }
            }

            if pads_part.bottom_layer {
                let context = FlipContext::new(&self.board);
                let centre = footprint.pos;
                let mut item = BoardItem::Footprint(footprint);
                flip_item(&mut item, centre, FlipDirection::LeftRight, &context);
                let BoardItem::Footprint(flipped) = item else { unreachable!("a flip keeps the item kind") };
                footprint = flipped;
            }

            self.board.footprints.push(footprint.into());
        }
    }

    pub(super) fn load_reuse_block_groups(&mut self) {
        let parser = self.parser;

        if parser.reuse_blocks.is_empty() {
            return;
        }

        let mut block_groups: BTreeMap<String, usize> = BTreeMap::new();

        for (block_name, block) in &parser.reuse_blocks {
            if !block.instances.is_empty() || !block.part_names.is_empty() {
                let group = Group { name: from_utf8(block_name), uuid: Kiid::random(), locked: false, lib_id: None, members: Vec::new() };
                self.board.groups.push(group);
                block_groups.insert(block_name.clone(), self.board.groups.len() - 1);
            }
        }

        for footprint in &self.board.footprints {
            for field in &footprint.fields {
                if field.name == "PADS_Reuse_Block" {
                    if let Some(group_index) = block_groups.get(&field.text.base.text) {
                        self.board.groups[*group_index].members.push(footprint.uuid);
                    }

                    break;
                }
            }
        }
    }

    pub(super) fn load_test_points(&mut self) {
        let parser = self.parser;

        for tp in &parser.test_points {
            let mut footprint = Footprint::new();

            let ref_des = format!("TP{}", self.test_point_index);
            self.test_point_index += 1;
            set_field_text(&mut footprint, FieldId::Reference, ref_des);
            set_field_text(&mut footprint, FieldId::Value, from_utf8(&tp.symbol_name));

            let pos = V2 { x: self.scale_coord(tp.x, true), y: self.scale_coord(tp.y, false) };
            set_footprint_position(&mut footprint, pos);

            let mut layer = if tp.side == 2 { B_CU } else { F_CU };
            let mut tp_size = self.scale_size(50.0).max(self.min_object_size);

            if let Some(def) = parser.via_defs.get(&tp.symbol_name) {
                let mut stack_size = def.size;
                let (mut has_top_pad, mut has_bottom_pad, mut has_mask_top, mut has_mask_bot) = (false, false, false, false);

                for stack_layer in &def.stack {
                    if def.size <= 0.0 && stack_layer.size_a > stack_size {
                        stack_size = stack_layer.size_a;
                    }

                    if stack_layer.layer == LAYER_PAD_STACK_TOP && stack_layer.size_a > 0.0 {
                        has_top_pad = true;
                    } else if stack_layer.layer == LAYER_PAD_STACK_BOTTOM && stack_layer.size_a > 0.0 {
                        has_bottom_pad = true;
                    } else if stack_layer.layer == LAYER_SOLDERMASK_TOP {
                        has_mask_top = true;
                    } else if stack_layer.layer == LAYER_SOLDERMASK_BOTTOM {
                        has_mask_bot = true;
                    }
                }

                if stack_size > 0.0 {
                    tp_size = self.scale_size(stack_size).max(self.min_object_size);
                }

                if has_top_pad && !has_bottom_pad {
                    layer = F_CU;
                } else if has_bottom_pad && !has_top_pad {
                    layer = B_CU;
                } else if has_mask_bot && !has_mask_top {
                    layer = B_CU;
                } else if has_mask_top && !has_mask_bot {
                    layer = F_CU;
                }
            }

            footprint.layer = layer;

            let mut pad = Pad::new(footprint.pos, self.board.copper_layer_count);
            pad.number = "1".to_string();
            pad.pos = pos;
            pad.padstack.copper_layer_mut(F_CU).shape.shape = PadShape::Circle;
            pad.padstack.set_size(V2 { x: tp_size, y: tp_size }, F_CU);
            pad.set_attribute(PadAttrib::Smd);
            pad.padstack.layer_set = if layer == B_CU { Lset::of(&[B_CU]) } else { Lset::of(&[F_CU]) };

            if !tp.net_name.is_empty() && let Some(net) = self.board.find_net_by_name(&convert_inverted_net_name(&tp.net_name)) {
                pad.net = net;
            }

            footprint.pads.push(pad);

            footprint.attributes |= FP_BOARD_ONLY;

            add_user_field(&mut footprint, "Test_Point", &from_utf8(&tp.point_type));

            self.board.footprints.push(footprint.into());
        }
    }
}
