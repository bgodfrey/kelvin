// Port of KiCad 10.0.8 pcbnew/pcb_io/easyeda/pcb_io_easyeda_parser.cpp: the arc, 3D model, text and pad records.

use std::collections::BTreeMap;
use crate::font::strings::{escape_string, EscapeContext};
use crate::geom::eda_angle::EdaAngle as GeomAngle;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::util::ki_round;
use crate::geom::vector2d::V2D;
use crate::geom::V2;
use crate::pcb::footprint::{Footprint, LibId, Model3d};
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::padstack::{DrillShape, PadShape};
use crate::pcb::text::{FieldId, HAlign, Text, VAlign};
use crate::pcb::trigo::{EdaAngle, ANGLE_0, ANGLE_180};
use crate::pcb::units::format_g;
use super::base::{at, convert, read_number, transform_text_to_baseline, wx_split};
use super::common::unescape_html;
use super::IoError;
use super::pcb_parser::*;

impl PcbParser {
    pub(super) fn parse_svg_arc(&self, data: &str) -> Result<(V2D, V2D, V2D, bool, bool), IoError> {
        let data: Vec<char> = data.chars().collect();
        let char_at = |pos: usize| data.get(pos).copied().unwrap_or('\0');
        let mut arc_start = V2D::new(0.0, 0.0);
        let mut arc_end = V2D::new(0.0, 0.0);
        let mut rad = V2D::new(10.0, 10.0);
        let (mut is_far, mut cw) = (false, false);
        let mut pos = 0usize;
        loop {
            let sym = char_at(pos);
            pos += 1;
            if sym == 'M' {
                let (mut x, mut y) = (String::new(), String::new());
                read_number(&data, &mut pos, &mut x);
                read_number(&data, &mut pos, &mut y);
                arc_start = V2D::new(convert(&x)?, convert(&y)?);
            } else if sym == 'A' {
                let mut fields: [String; 7] = Default::default();
                for field in &mut fields {
                    read_number(&data, &mut pos, field);
                }
                is_far = fields[3] == "1";
                cw = fields[4] == "1";
                rad = V2D::new(convert(&fields[0])?, convert(&fields[1])?);
                arc_end = V2D::new(convert(&fields[5])?, convert(&fields[6])?);
            }
            if pos >= data.len() {
                break;
            }
        }
        Ok((arc_start, arc_end, rad, is_far, cw))
    }

    pub(super) fn parse_3d_model(
        &self,
        footprint: &mut Footprint,
        attributes: &BTreeMap<String, String>,
        kicad_model_prefix: &str,
    ) -> Result<(), IoError> {
        let get = |key: &str| attributes.get(key);
        let (Some(c_etype), Some(title)) = (get("c_etype"), get("title")) else { return Ok(()) };
        if c_etype != "outline3D" {
            return Ok(());
        }
        let mut offset = [0.0f64; 3];
        let mut rotation = [0.0f64; 3];

        if let Some(uuid) = get("uuid") {
            add_hidden_user_field(footprint, DIRECT_MODEL_UUID_KEY, uuid);
        }
        if let (Some(width), Some(height)) = (get("c_width"), get("c_height")) {
            let rounding = 0.001;
            let fit_x = f64::from(ki_round(iu_to_mm(self.base.scale_size(convert(width)?)) / rounding)) * rounding;
            let fit_y = f64::from(ki_round(iu_to_mm(self.base.scale_size(convert(height)?)) / rounding)) * rounding;
            add_hidden_user_field(footprint, MODEL_SIZE_KEY, &format!("{} {}", format_g(fit_x, 6), format_g(fit_y, 6)));
        }
        if let Some(origin) = get("c_origin") {
            let parts = wx_split(origin, ',');
            if parts.len() == 2 {
                let pos = V2D::new(convert(parts[0].trim())?, convert(parts[1].trim())?);
                let rel = self.base.rel_pos(pos);
                offset[0] = -iu_to_mm(rel.x);
                offset[1] = -iu_to_mm(rel.y);
                let (mut x, mut y) = (offset[0], offset[1]);
                rotate_point_d(&mut x, &mut y, -footprint.orient);
                offset[0] = x;
                offset[1] = y;
            }
        }
        if let Some(z) = get("z") {
            offset[2] = iu_to_mm(self.base.scale_size(convert(z.trim())?));
        }
        if let Some(c_rotation) = get("c_rotation") {
            let parts = wx_split(c_rotation, ',');
            if parts.len() == 3 {
                rotation[0] = -convert(parts[0].trim())?;
                rotation[1] = -convert(parts[1].trim())?;
                rotation[2] = -convert(parts[2].trim())? + footprint.orient.degrees();
            }
        }
        if footprint.layer == B_CU {
            rotation[2] = 180.0 - rotation[2];
            let (mut x, mut y) = (offset[0], offset[1]);
            rotate_point_d(&mut x, &mut y, ANGLE_180);
            offset[0] = x;
            offset[1] = y;
        }
        footprint.models.push(Model3d {
            filename: format!("{kicad_model_prefix}{}.step", escape_string(title, EscapeContext::Filename)),
            offset,
            scale: [1.0; 3],
            rotation,
            opacity: 1.0,
            show: true,
        });
        Ok(())
    }

    pub(super) fn parse_text(&mut self, container: &mut Container, arr: &[String]) -> Result<(), IoError> {
        let text_type = at(arr, 1);
        let is_footprint = container.is_footprint();
        enum Slot {
            Field(FieldId),
            Dropped,
            Board,
        }
        let slot = if is_footprint && text_type == "P" {
            Slot::Field(FieldId::Reference)
        } else if is_footprint && text_type == "N" {
            Slot::Field(FieldId::Value)
        } else if at(arr, 12) == "none" {
            Slot::Dropped
        } else {
            Slot::Board
        };
        let mut text = match &slot {
            Slot::Field(id) => {
                let footprint = container.footprint().expect("a footprint container");
                footprint.fields.iter().find(|f| f.id == *id).expect("mandatory fields exist").text.clone()
            }
            Slot::Dropped | Slot::Board => Text::new_on_board(),
        };

        text.base.pos = V2::new(ki_round(self.rel_x(at(arr, 2))?), ki_round(self.rel_y(at(arr, 3))?));
        text.base.stroke_width = self.convert_size(at(arr, 4))? as i32;
        text.base.set_text_angle(EdaAngle(convert(at(arr, 5))?));
        text.base.h_align = HAlign::Left;
        text.base.v_align = VAlign::Top;
        let layer = layer_to_ki(at(arr, 7));
        text.layer = layer;
        if layer.is_back() {
            text.base.mirrored = true;
        }
        let height = (self.convert_size(at(arr, 9))? * 0.8) as i32;
        text.base.set_text_size(V2::new(height, height));
        let text_str = at(arr, 10).replace("\\n", "\n");
        text.base.text = unescape_html(&text_str);
        let font = at(arr, 14);
        if !font.is_empty() {
            text.base.font_name = font.to_string();
            self.get_font(font);
        }
        transform_text_to_baseline(&mut text.base, "");

        match slot {
            Slot::Field(id) => {
                let footprint = container.footprint().expect("a footprint container");
                footprint.fields.iter_mut().find(|f| f.id == id).expect("mandatory fields exist").text = text;
            }
            Slot::Dropped => {}
            Slot::Board => container.add_drawing(Drawing::Text(Box::new(text))),
        }
        Ok(())
    }

    pub(super) fn add_pad(&mut self, container: &mut Container, pad: Pad, center: V2, name: &str) {
        match container {
            Container::Footprint(footprint, _) => footprint.pads.push(pad),
            Container::Board(board) => {
                let mut footprint = Footprint::new();
                footprint.fpid = LibId { library: String::new(), item: name.to_string() };
                footprint.set_position(center);
                footprint.locked = true;
                for id in [FieldId::Reference, FieldId::Value] {
                    let field = footprint.fields.iter_mut().find(|f| f.id == id).expect("mandatory fields exist");
                    field.text.base.text = name.to_string();
                    field.text.base.visible = false;
                    field.text.base.set_text_size(hidden_text_size());
                }
                footprint.pads.push(pad);
                board.footprints.push(footprint.into());
            }
        }
    }

    pub(super) fn parse_pad(&mut self, container: &mut Container, arr: &[String]) -> Result<(), IoError> {
        let center = V2D::new(self.rel_x(at(arr, 2))?, self.rel_y(at(arr, 3))?);
        let size = V2D::new(self.convert_size(at(arr, 4))?, self.convert_size(at(arr, 5))?);
        let center_i = super::base::to_v2(center);
        let size_i = super::base::to_v2(size);
        let pad_uuid = at(arr, 12).to_string();
        let copper_layers = container.copper_layer_count();
        let fp_pos = container.footprint().map_or(center_i, |footprint| footprint.pos);
        let mut pad = Pad::new(fp_pos, copper_layers);
        pad.net = container.net(at(arr, 7));
        pad.number = at(arr, 8).to_string();
        pad.pos = center_i;
        pad.padstack.set_size(size_i, F_CU);
        pad.set_orientation(EdaAngle(convert(at(arr, 11))?));
        pad.padstack.set_thermal_spoke_angle(ANGLE_0, F_CU);

        let elayer = at(arr, 6);
        let klayer = layer_to_ki(elayer);
        let plated = at(arr, 15) == "Y";
        if klayer == F_CU {
            pad.padstack.layer_set = smd_mask();
            pad.set_attribute(PadAttrib::Smd);
        } else if klayer == B_CU {
            pad.padstack.layer_set = Lset::of(&[B_CU, B_PASTE, B_MASK]);
            pad.set_attribute(PadAttrib::Smd);
        } else if elayer == "11" {
            pad.padstack.layer_set = if plated { Pad::pth_mask() } else { unplated_hole_mask() };
            pad.set_attribute(if plated { PadAttrib::Pth } else { PadAttrib::Npth });
        } else {
            pad.padstack.layer_set = Lset::of(&[klayer]);
            pad.set_attribute(PadAttrib::Smd);
        }

        let pad_type = at(arr, 1);
        if pad_type == "ELLIPSE" {
            pad.padstack.copper_layer_mut(F_CU).shape.shape = PadShape::Oval;
        } else if pad_type == "RECT" {
            pad.padstack.copper_layer_mut(F_CU).shape.shape = PadShape::Rectangle;
        } else if pad_type == "OVAL" {
            let size = pad.size(F_CU);
            pad.padstack.copper_layer_mut(F_CU).shape.shape = if size.x == size.y { PadShape::Circle } else { PadShape::Oval };
        } else if pad_type == "POLYGON" {
            {
                let shape = &mut pad.padstack.copper_layer_mut(F_CU).shape;
                shape.shape = PadShape::Custom;
                shape.anchor_shape = PadShape::Circle;
            }
            pad.padstack.set_size(V2::new(1, 1), F_CU);
            let data = wx_split(at(arr, 10), ' ');
            let mut chain = ShapeLineChain::new();
            let mut i = 1;
            while i < data.len() {
                let pt = V2::new(ki_round(self.rel_x(&data[i - 1])?), ki_round(self.rel_y(&data[i])?));
                chain.append(pt, false);
                i += 2;
            }
            chain.set_closed(true);
            chain.move_by(-center_i);
            chain.rotate(GeomAngle::degrees(-pad.padstack.orientation.degrees()), V2::default());
            add_primitive_poly(&mut pad, &chain);
        }

        let hole_dia = at(arr, 9);
        if !hole_dia.is_empty() {
            let hole_d = self.convert_size(hole_dia)? * 2.0;
            let mut hole_l = 0.0;
            let hole_length = at(arr, 13);
            if !hole_length.is_empty() {
                hole_l = self.convert_size(hole_length)?;
            }
            if hole_l > 0.0 {
                pad.padstack.drill.shape = DrillShape::Oblong;
                pad.padstack.drill.size = if size.x < size.y {
                    V2::new(hole_d as i32, hole_l as i32)
                } else {
                    V2::new(hole_l as i32, hole_d as i32)
                };
            } else {
                pad.padstack.drill.shape = DrillShape::Circle;
                pad.padstack.drill.size = V2::new(hole_d as i32, hole_d as i32);
            }
        }
        let paste_exp = at(arr, 17);
        if !paste_exp.is_empty() {
            pad.padstack.solder_paste_margin = Some(self.convert_size(paste_exp)? as i32);
        }
        let mask_exp = at(arr, 18);
        if !mask_exp.is_empty() {
            pad.padstack.solder_mask_margin = Some(self.convert_size(mask_exp)? as i32);
        }
        self.add_pad(container, pad, center_i, &format!("Pad_{pad_uuid}"));
        Ok(())
    }

}
