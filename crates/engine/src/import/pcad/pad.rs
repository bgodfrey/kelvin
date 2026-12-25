// Port of KiCad 10.0.8 pcbnew/pcb_io/pcad/pcad_pad.cpp, pcad_pad_shape.cpp, pcad_via.cpp and pcad_via_shape.cpp.

use crate::io_error::IoError;
use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;
use crate::pcb::footprint_flip::flip_layer;
use crate::pcb::layer::*;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::padstack::{DrillShape, PadShape};
use crate::pcb::track::{BoardTrack, Via, ViaType};
use crate::pcb::trigo::{rotate_point, EdaAngle, ANGLE_0};
use crate::pcb::units::mm_to_iu;

use super::common::*;
use super::items::{connected_net, Base, Ctx, R};

#[derive(Debug, Clone)]
pub struct PcadPadShape {
    pub shape: String,
    pub width: i32,
    pub height: i32,
    pub pcad_layer: i32,
    pub kicad_layer: PcbLayerId,
}

impl PcadPadShape {
    fn parse(ctx: &Ctx, node: usize, via: bool) -> R<PcadPadShape> {
        let doc = ctx.doc;
        let mut shape = PcadPadShape { shape: String::new(), width: 0, height: 0, pcad_layer: 0, kicad_layer: F_CU };
        if let Some(kind) = doc.find(node, if via { "viaShapeType" } else { "padShapeType" }) {
            shape.shape = trim_left(&doc.content(kind));
        }
        if let Some(layer) = doc.find(node, "layerNumRef") {
            let mut num = 0;
            to_long(&doc.content(layer), &mut num);
            shape.pcad_layer = num as i32;
        }
        shape.kicad_layer = ctx.cb.kicad_layer(shape.pcad_layer)?;
        if via || matches!(shape.shape.as_str(), "Oval" | "Rect" | "Ellipse" | "MtHole" | "RndRect") {
            if let Some(width) = doc.find(node, "shapeWidth") {
                ctx.width(width, &mut shape.width);
            }
            if let Some(height) = doc.find(node, "shapeHeight") {
                ctx.width(height, &mut shape.height);
            }
        } else if shape.shape == "Polygon" {
            let mut at = doc.find(node, "shapeOutline").and_then(|outline| doc.find(outline, "pt"));
            let (mut min_x, mut max_x, mut min_y, mut max_y) = (0, 0, 0, 0);
            let (mut x, mut y) = (0, 0);
            while let Some(index) = at {
                ctx.position(index, &mut x, &mut y);
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
                at = doc.next(index);
            }
            shape.width = max_x - min_x;
            shape.height = max_y - min_y;
        }
        Ok(shape)
    }
}

#[derive(Debug, Clone)]
pub struct PcadPad {
    pub base: Base,
    pub number: i32,
    pub hole: i32,
    pub is_hole_plated: bool,
    pub shapes: Vec<PcadPadShape>,
    default_pin_des: String,
}

impl PcadPad {
    fn new(obj_type: char) -> PcadPad {
        PcadPad { base: Base::new(obj_type), number: 0, hole: 0, is_hole_plated: true, shapes: Vec::new(), default_pin_des: String::new() }
    }

    pub fn is_via(&self) -> bool {
        self.base.obj_type == 'V'
    }

    fn find_style(ctx: &Ctx, node: usize, tag: &str, name: &str, prop_value: &mut String) -> Option<usize> {
        let doc = ctx.doc;
        let library = doc.top(node).and_then(|top| doc.find(top, "library"))?;
        let mut at = doc.find(library, tag);
        while let Some(index) = at {
            doc.attribute(index, prop_value);
            if prop_value.to_lowercase() == name.to_lowercase() {
                return Some(index);
            }
            at = doc.next(index);
        }
        None
    }

    pub fn parse_pad(ctx: &Ctx, node: usize) -> R<PcadPad> {
        let doc = ctx.doc;
        let mut pad = PcadPad::new('P');
        let mut prop_value = String::new();
        if let Some(number) = doc.find(node, "padNum") {
            let mut num = 0;
            to_long(&doc.content(number), &mut num);
            pad.number = num as i32;
        }
        if let Some(style) = doc.find(node, "padStyleRef") {
            doc.attribute(style, &mut prop_value);
            prop_value = trim_left(&prop_value);
            pad.base.name.text = prop_value.clone();
        }
        if let Some(pt) = doc.find(node, "pt") {
            ctx.position(pt, &mut pad.base.position_x, &mut pad.base.position_y);
        }
        if let Some(rotation) = doc.find(node, "rotation") {
            pad.base.rotation = tenths_angle(&trim_left(&doc.content(rotation)));
        }
        if let Some(net) = doc.find(node, "netNameRef") {
            doc.attribute(net, &mut prop_value);
            prop_value = trim(&prop_value);
            pad.base.net = prop_value.clone();
            pad.base.net_code = ctx.cb.net_code(&pad.base.net);
        }
        if let Some(pin) = doc.find(node, "defaultPinDes") {
            doc.attribute(pin, &mut prop_value);
            pad.default_pin_des = prop_value.clone();
        }
        if doc.top(node).and_then(|top| doc.find(top, "library")).is_none() {
            return Err(IoError::new("Unable to find library section"));
        }
        let name = pad.base.name.text.clone();
        let style = PcadPad::find_style(ctx, node, "padStyleDef", &name, &mut prop_value)
            .ok_or_else(|| IoError::new(format!("Unable to find padStyleDef {name}")))?;
        if let Some(hole) = doc.find(style, "holeDiam") {
            ctx.width(hole, &mut pad.hole);
        }
        if find_node_get_content(doc, style, "isHolePlated").eq_ignore_ascii_case("False") {
            pad.is_hole_plated = false;
        }
        let mut at = doc.find(style, "padShape");
        while let Some(index) = at {
            if doc.name(index).eq_ignore_ascii_case("padShape") && doc.find(index, "layerNumRef").is_some() {
                pad.shapes.push(PcadPadShape::parse(ctx, index, false)?);
            }
            at = doc.next(index);
        }
        Ok(pad)
    }

    pub fn parse_via(ctx: &Ctx, node: usize) -> R<PcadPad> {
        let doc = ctx.doc;
        let mut via = PcadPad::new('V');
        let mut prop_value = String::new();
        if let Some(style) = doc.find(node, "viaStyleRef") {
            doc.attribute(style, &mut prop_value);
            prop_value = trim(&prop_value);
            via.base.name.text = prop_value.clone();
        }
        if let Some(pt) = doc.find(node, "pt") {
            ctx.position(pt, &mut via.base.position_x, &mut via.base.position_y);
        }
        if let Some(net) = doc.find(node, "netNameRef") {
            doc.attribute(net, &mut prop_value);
            prop_value = trim(&prop_value);
            via.base.net = prop_value.clone();
            via.base.net_code = ctx.cb.net_code(&via.base.net);
        }
        if doc.top(node).and_then(|top| doc.find(top, "library")).is_none() {
            return Err(IoError::new("Unable to find library section."));
        }
        let name = via.base.name.text.clone();
        let style = PcadPad::find_style(ctx, node, "viaStyleDef", &name, &mut prop_value)
            .ok_or_else(|| IoError::new(format!("Unable to find viaStyleDef {name}.")))?;
        if let Some(hole) = doc.find(style, "holeDiam") {
            ctx.width(hole, &mut via.hole);
        }
        let mut at = doc.find(style, "viaShape");
        while let Some(index) = at {
            if doc.name(index) == "viaShape" && doc.find(index, "layerNumRef").is_some() {
                via.shapes.push(PcadPadShape::parse(ctx, index, true)?);
            }
            at = doc.next(index);
        }
        Ok(via)
    }

    pub fn flip(&mut self, board: &Board) {
        self.base.flip();
        if self.base.obj_type == 'P' {
            self.base.rotation = -self.base.rotation;
        }
        for shape in &mut self.shapes {
            shape.kicad_layer = flip_layer(board, shape.kicad_layer);
        }
    }

    fn outer_copper_shape(&self) -> Option<&PcadPadShape> {
        self.shapes.iter().find(|s| s.width > 0 && s.height > 0 && (s.kicad_layer == F_CU || s.kicad_layer == B_CU))
    }

    pub fn add_to_footprint(&self, board: &mut Board, footprint: &mut Footprint, rotation: EdaAngle, encapsulated_pad: bool) {
        let mut pad = Pad::new(footprint.pos, board.copper_layer_count);
        if !self.is_hole_plated && self.hole != 0 {
            let props = &mut pad.padstack.copper_layer_mut(F_CU).shape;
            props.shape = PadShape::Circle;
            props.size = V2::new(self.hole, self.hole);
            pad.set_attribute(PadAttrib::Npth);
            pad.padstack.drill.shape = DrillShape::Circle;
            pad.padstack.drill.size = V2::new(self.hole, self.hole);
            if self.shapes.first().is_some_and(|s| s.shape.eq_ignore_ascii_case("MtHole")) {
                let sm_margin = (self.shapes[0].width - self.hole) / 2;
                pad.padstack.solder_mask_margin = Some(sm_margin);
                pad.padstack.copper_layer_mut(F_CU).clearance = Some(sm_margin + mm_to_iu(0.254));
            }
            pad.padstack.layer_set = Lset::all_cu().or(Lset::of(&[B_MASK, F_MASK]));
        } else {
            let pad_type = if self.hole != 0 { PadAttrib::Pth } else { PadAttrib::Smd };
            let Some(shape) = self.outer_copper_shape() else { return };
            let (shape_name, width, height) = (shape.shape.clone(), shape.width, shape.height);
            pad.padstack.layer_set = if shape.kicad_layer == F_CU {
                Lset::of(&[F_CU, F_PASTE, F_MASK])
            } else {
                Lset::of(&[B_CU, B_PASTE, B_MASK])
            };
            if pad_type == PadAttrib::Pth {
                pad.padstack.layer_set = Lset::all_cu().or(Lset::of(&[B_MASK, F_MASK]));
            }
            pad.number = self.base.name.text.clone();
            let props = &mut pad.padstack.copper_layer_mut(F_CU).shape;
            let is = |name: &str| shape_name.eq_ignore_ascii_case(name);
            if is("Oval") || is("Ellipse") || is("MtHole") {
                props.shape = if width != height { PadShape::Oval } else { PadShape::Circle };
            } else if is("Rect") || is("Polygon") {
                props.shape = PadShape::Rectangle;
            } else if is("RndRect") {
                props.shape = PadShape::RoundRect;
            }
            props.size = V2::new(width, height);
            props.trapezoid_delta_size = V2::default();
            props.offset = V2::default();
            pad.set_orientation(self.base.rotation + rotation);
            pad.padstack.drill.shape = DrillShape::Circle;
            pad.padstack.drill.size = V2::new(self.hole, self.hole);
            pad.set_attribute(pad_type);
            let code = match board.nets.iter().position(|name| *name == self.base.net) {
                Some(code) => code as i32,
                None => {
                    board.nets.push(self.base.net.clone());
                    board.nets.len() as i32 - 1
                }
            };
            pad.net = connected_net(board, code, pad.padstack.layer_set.and(Lset::all_cu()).any());
        }
        if !encapsulated_pad {
            let pos = rotate_point(V2::new(self.base.position_x, self.base.position_y), footprint.orient);
            pad.pos = pos + footprint.pos;
        }
        footprint.pads.push(pad);
    }

    pub fn add_to_board(&mut self, board: &mut Board, footprint: Option<&mut Footprint>) {
        if self.is_via() {
            let Some(shape) = self.outer_copper_shape() else { return };
            let height = shape.height;
            if self.base.kicad_layer.is_copper() {
                let mut via = Via::new();
                via.pos = V2::new(self.base.position_x, self.base.position_y);
                via.padstack.copper_layer_mut(F_CU).shape.size = V2::new(height, height);
                via.via_type = ViaType::Through;
                via.padstack.drill.size = V2::new(self.hole, self.hole);
                via.padstack.drill.start = F_CU;
                via.padstack.drill.end = B_CU;
                via.sanitize_layers(board.copper_layer_count);
                via.net = connected_net(board, self.base.net_code, true);
                board.tracks.insert(0, BoardTrack::Via(via));
            }
            return;
        }
        self.base.name.text = self.default_pin_des.clone();
        match footprint {
            Some(footprint) => self.add_to_footprint(board, footprint, ANGLE_0, true),
            None => {
                let mut footprint = Footprint::new();
                footprint.set_position(V2::new(self.base.position_x, self.base.position_y));
                self.add_to_footprint(board, &mut footprint, ANGLE_0, true);
                board.footprints.push(footprint.into());
            }
        }
    }
}
