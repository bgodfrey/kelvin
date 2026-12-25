// Port of KiCad 10.0.8 pcbnew/pcb_io/fabmaster/import_fabmaster.cpp: loadFootprints.

use std::collections::BTreeMap;

use crate::core::pcb_item::BoardItem;
use crate::core::pcb_transform::{flip_item, mirror_item, set_footprint_orientation, FlipContext};
use crate::geom::eda_angle::EdaAngle as GeomAngle;
use crate::geom::shape::{ErrorLoc, FlipDirection};
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::import::altium::pcb_primitives::add_primitive_poly;
use crate::import::common::board::line_thickness;
use crate::import::common::string_utils::replace_illegal_file_name_chars;
use crate::import::easyeda::pcb_parser::{smd_mask, unplated_hole_mask};
use crate::pcb::board::Board;
use crate::pcb::footprint::{Footprint, LibId};
use crate::pcb::item::Drawing;
use crate::pcb::item_polygons::merge_primitives_as_polygon;
use crate::pcb::layer::*;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::padstack::{DrillShape, PadShape, PadstackMode, INNER_LAYERS};
use crate::pcb::shape::{FillType, LineStyle, Shape, ShapeType, Stroke};
use crate::pcb::text::{Field, FieldId, Text};
use crate::pcb::trigo::EdaAngle;

use super::board::{is_pcb_layer, setup_text, NetsByName};
use super::model::{wx, Component, Fabmaster, FmPad, FmPadLayer, GraphicElement, GraphicItem, GraphicShape, Pin};

fn field_mut(fp: &mut Footprint, id: FieldId) -> &mut Field {
    fp.fields.iter_mut().find(|field| field.id == id).expect("a footprint has its mandatory fields")
}

fn mirror_shape(shape: Shape, centre: V2, context: &FlipContext) -> Shape {
    let mut item = BoardItem::Drawing(Drawing::Shape(shape));
    mirror_item(&mut item, centre, FlipDirection::TopBottom, context);
    let BoardItem::Drawing(Drawing::Shape(shape)) = item else { unreachable!("a mirror keeps the item kind") };
    shape
}

fn flip_shape(shape: Shape, centre: V2, context: &FlipContext) -> Shape {
    let mut item = BoardItem::Drawing(Drawing::Shape(shape));
    flip_item(&mut item, centre, FlipDirection::TopBottom, context);
    let BoardItem::Drawing(Drawing::Shape(shape)) = item else { unreachable!("a flip keeps the item kind") };
    shape
}

fn apply_layer_shape(pad: &mut Pad, layer: PcbLayerId, data: &FmPadLayer) {
    pad.padstack.copper_layer_mut(layer).shape.shape = data.shape;
    let size = if data.shape == PadShape::Circle { V2::new(data.width, data.width) } else { V2::new(data.width, data.height) };
    pad.padstack.set_size(size, layer);
    pad.padstack.copper_layer_mut(layer).shape.offset = V2::new(data.x_offset, data.y_offset);
}

impl Fabmaster {
    fn custom_pad_outline(&self, elements: &BTreeMap<i32, GraphicElement>, mirror: bool) -> ShapePolySet {
        let mut poly = ShapePolySet::new();
        let mut hole = -1;
        poly.new_outline();
        let primary_layer = if mirror { B_CU } else { F_CU };
        for element in elements.values() {
            if element.first().is_none_or(|first| self.get_layer(&first.layer) != primary_layer) {
                continue;
            }
            for seg in element.iter() {
                if seg.subseq != 0 {
                    poly.polygon_mut(0).last_mut().expect("a polygon has its outline").set_closed(true);
                    hole = poly.add_hole(&ShapeLineChain::new(), -1);
                }
                match &seg.shape {
                    GraphicShape::Line { end_x, end_y } => {
                        if poly.vertex_count(0, hole) == 0 {
                            poly.append_xy(seg.start_x, seg.start_y, 0, hole, false);
                        }
                        poly.append_xy(*end_x, *end_y, 0, hole, false);
                    }
                    GraphicShape::Arc(arc) => {
                        poly.append_arc(&arc.result, 0, hole, None);
                    }
                    _ => {}
                }
            }
        }
        poly
    }

    fn load_custom_pad(&mut self, pad: &mut Pad, padstack: &FmPad, pin: &Pin, src: &Component, max_error: i32) {
        pad.padstack.copper_layer_mut(F_CU).shape.shape = padstack.shape;
        let pad_size = padstack.width.min(padstack.height);
        pad.padstack.set_size(V2::new(pad_size / 2, pad_size / 2), F_CU);
        let mut custom_name = padstack.custom_name.clone();
        for part in [&pin.refdes, &pin.pin_number] {
            custom_name.push(b'_');
            custom_name.extend_from_slice(part);
        }
        let Some(custom) = self.pad_shapes.get(&custom_name) else {
            self.log.error(&format!("Could not find custom pad '{}'.", wx(&custom_name)));
            return;
        };
        let mut poly = self.custom_pad_outline(&custom.elements, src.mirror);
        let invalid = format!("Invalid custom pad '{}'. Replacing with circular pad.", wx(&custom_name));
        if poly.outline_count() < 1 || poly.coutline(0).point_count() < 3 {
            self.log.error(&invalid);
            pad.padstack.copper_layer_mut(F_CU).shape.shape = PadShape::Circle;
        } else {
            poly.fracture(true);
            poly.move_by(V2::default() - pad.pos);
            if src.mirror {
                poly.mirror(V2::new(0, pin.pin_y - src.y), FlipDirection::TopBottom);
                poly.rotate(GeomAngle::degrees(src.rotate - pin.rotation), V2::default());
            } else {
                poly.rotate(GeomAngle::degrees(-src.rotate + pin.rotation), V2::default());
            }
            add_primitive_poly(pad, F_CU, &poly, 0, true);
        }
        if merge_primitives_as_polygon(pad, F_CU, max_error, ErrorLoc::Inside).outline_count() > 1 {
            self.log.error(&invalid);
            pad.padstack.copper_layer_mut(F_CU).shape.shape = PadShape::Circle;
        }
    }

    fn load_pad(&mut self, board: &Board, fp: &Footprint, src: &Component, pin: &Pin, nets: &NetsByName) -> Option<Pad> {
        let netname = self.pin_nets.get(&(pin.refdes.clone(), pin.pin_number.clone())).cloned().unwrap_or_default();
        let mut pad = Pad::new(fp.pos, board.copper_layer_count);
        pad.net = nets.get(&wx(&netname)).copied().unwrap_or(0);
        pad.pos = V2::new(pin.pin_x, if src.mirror { 2 * src.y - pin.pin_y } else { pin.pin_y });
        pad.number = wx(&pin.pin_number);
        let Some(padstack) = self.pads.get(&pin.padstack).cloned() else {
            let message = format!("Unable to locate padstack {} in file {}\n", wx(&pin.padstack), board.file_name);
            self.log.error(&message);
            return None;
        };
        let (mut front, mut back, mut inner) = (None, None, None);
        for (layer_name, layer_data) in &padstack.layer_shapes {
            let Some(layer) = self.layers.get(layer_name).filter(|layer| layer.conductive) else { continue };
            let layer = PcbLayerId(layer.layerid);
            if layer == F_CU {
                front = Some(layer_data);
            } else if layer == B_CU {
                back = Some(layer_data);
            } else if layer.is_copper() {
                inner = Some(layer_data);
            }
        }
        let copper_defs: Vec<&FmPadLayer> = [front, inner, back].into_iter().flatten().collect();
        let needs_padstack = copper_defs.iter().skip(1).any(|def| *def != copper_defs[0]);
        if needs_padstack {
            pad.padstack.mode = PadstackMode::FrontInnerBack;
            if let Some(front) = front {
                apply_layer_shape(&mut pad, F_CU, front);
            }
            if let Some(back) = back {
                apply_layer_shape(&mut pad, B_CU, back);
            }
            if let Some(inner) = inner.or(front) {
                apply_layer_shape(&mut pad, INNER_LAYERS, inner);
            }
            if padstack.shape == PadShape::Custom {
                let message = format!(
                    "Pad '{}' has custom shape with per-layer geometry; custom primitives not supported in padstack mode.",
                    wx(&padstack.name)
                );
                self.log.warning(&message);
            }
        } else if padstack.shape == PadShape::Custom {
            self.load_custom_pad(&mut pad, &padstack, pin, src, board.design.max_error);
        } else {
            pad.padstack.copper_layer_mut(F_CU).shape.shape = padstack.shape;
            pad.padstack.set_size(V2::new(padstack.width, padstack.height), F_CU);
        }
        if !needs_padstack && (padstack.x_offset != 0 || padstack.y_offset != 0) {
            pad.padstack.copper_layer_mut(F_CU).shape.offset = V2::new(padstack.x_offset, padstack.y_offset);
        }
        if padstack.drill {
            if padstack.plated {
                pad.set_attribute(PadAttrib::Pth);
                pad.padstack.layer_set = Pad::pth_mask();
            } else {
                pad.set_attribute(PadAttrib::Npth);
                pad.padstack.layer_set = unplated_hole_mask();
            }
            pad.padstack.drill.shape = if padstack.drill_size_x == padstack.drill_size_y { DrillShape::Circle } else { DrillShape::Oblong };
            pad.padstack.drill.size = V2::new(padstack.drill_size_x, padstack.drill_size_y);
        } else {
            pad.set_attribute(PadAttrib::Smd);
            if padstack.top {
                pad.padstack.layer_set = smd_mask();
            } else if padstack.bottom {
                pad.padstack.layer_set = Lset::of(&[B_CU, B_PASTE, B_MASK]);
            }
        }
        let rotation = if src.mirror { -src.rotate + pin.rotation } else { src.rotate - pin.rotation };
        pad.set_orientation(EdaAngle(rotation));
        let size = pad.size(F_CU);
        if size.x > 0 || size.y > 0 {
            Some(pad)
        } else {
            self.log.error(&format!("Invalid zero-sized pad ignored in\nfile: {}", board.file_name));
            None
        }
    }

    fn load_footprint_graphic(&self, fp: &mut Footprint, src: &Component, seg: &GraphicItem, context: &FlipContext) {
        let opposites = &context.opposites;
        let seg_layer = self.get_layer(&seg.layer);
        let layer = if is_pcb_layer(seg_layer) { seg_layer } else { DWGS_USER };
        let default_stroke = Stroke::new(line_thickness(layer), LineStyle::Default);
        let solid_or_default = |width: i32| if width == 0 { default_stroke } else { Stroke::new(width, LineStyle::Solid) };
        let mirror_y = |point: V2| if src.mirror { V2::new(point.x, 2 * src.y - point.y) } else { point };
        let side_layer = if src.mirror { opposites.flip(layer) } else { layer };
        match &seg.shape {
            GraphicShape::Line { end_x, end_y } => {
                let mut line = Shape::new(ShapeType::Segment);
                line.set_layer(side_layer);
                line.base.start = mirror_y(V2::new(seg.start_x, seg.start_y));
                line.base.end = mirror_y(V2::new(*end_x, *end_y));
                line.base.stroke = solid_or_default(seg.width);
                fp.drawings.push(Drawing::Shape(line));
            }
            GraphicShape::Circle(src_arc) => {
                let mut circle = Shape::new(ShapeType::Circle);
                circle.set_layer(layer);
                circle.base.start = V2::new(src_arc.center_x, src_arc.center_y);
                circle.base.end = V2::new(src_arc.end_x, src_arc.end_y);
                circle.base.stroke.width = seg.width;
                if layer.is_back() {
                    circle = mirror_shape(circle, fp.pos, context);
                }
                if seg.width == 0 {
                    if seg.layer == b"DISPLAY_TOP" || seg.layer == b"DISPLAY_BOTTOM" {
                        circle.base.fill = FillType::FilledShape;
                    } else {
                        circle.base.stroke.width = line_thickness(circle.layer);
                    }
                }
                if src.mirror {
                    let centre = circle.base.start;
                    circle = flip_shape(circle, centre, context);
                }
                fp.drawings.push(Drawing::Shape(circle));
            }
            GraphicShape::Arc(src_arc) => {
                let mut sarc = src_arc.result.clone();
                if layer.is_back() {
                    sarc.mirror(fp.pos, FlipDirection::TopBottom);
                    let centre = sarc.center();
                    sarc.mirror(centre, FlipDirection::TopBottom);
                }
                let mut arc = Shape::new(ShapeType::Arc);
                arc.set_layer(layer);
                arc.base.set_arc_geometry(sarc.p0(), sarc.arc_mid(), sarc.p1());
                arc.base.stroke = solid_or_default(seg.width);
                if src.mirror {
                    let centre = arc.base.arc_center;
                    arc = flip_shape(arc, centre, context);
                }
                fp.drawings.push(Drawing::Shape(arc));
            }
            GraphicShape::Rectangle { end_x, end_y, .. } => {
                let mut rect = Shape::new(ShapeType::Rectangle);
                rect.set_layer(side_layer);
                rect.base.start = mirror_y(V2::new(seg.start_x, seg.start_y));
                rect.base.end = mirror_y(V2::new(*end_x, *end_y));
                rect.base.stroke = default_stroke;
                fp.drawings.push(Drawing::Shape(rect));
            }
            GraphicShape::Text(gtext) => {
                let mut text = Text::new_in_footprint(fp.pos, fp.layer);
                setup_text(seg, gtext, layer, &mut text, opposites, src.mirror.then_some(V2::new(src.x, src.y)));
                if text.layer != F_SILKS && text.layer != B_SILKS {
                    text.base.visible = false;
                    fp.fields.push(Field { text, id: FieldId::User, ordinal: FieldId::User as i32, name: String::new() });
                } else {
                    fp.drawings.push(Drawing::Text(Box::new(text)));
                }
            }
            GraphicShape::Oblong { .. } | GraphicShape::Cross { .. } | GraphicShape::Polygon { .. } => {}
        }
    }

    fn load_footprint(&mut self, board: &Board, src: &Component, mod_ref: String, nets: &NetsByName, context: &FlipContext) -> Footprint {
        let mut fp = Footprint::new();
        let lib_ref = replace_illegal_file_name_chars(&self.filename, '_');
        let mod_ref = replace_illegal_file_name_chars(&mod_ref, '_');
        let key = if lib_ref.is_empty() { mod_ref } else { format!("{lib_ref}:{mod_ref}") };
        fp.fpid = LibId::parse(&key);
        fp.set_position(V2::new(src.x, src.y));
        fp.set_orientation(EdaAngle(-src.rotate));
        let mut reference = wx(&src.refdes);
        if !src.refdes.first().is_some_and(u8::is_ascii_alphabetic) {
            reference.insert_str(0, "UNK");
        }
        field_mut(&mut fp, FieldId::Reference).text.base.text = reference;
        let value = field_mut(&mut fp, FieldId::Value);
        value.text.base.text = wx(&src.value);
        value.text.layer = F_FAB;
        value.text.base.visible = false;
        field_mut(&mut fp, FieldId::Reference).text.base.visible = false;
        let flip_point = src.mirror.then_some(V2::new(src.x, src.y));
        for ref_trace in self.refdes.values() {
            let Some(first) = ref_trace.segment.first() else { continue };
            let GraphicShape::Text(gtext) = &first.shape else { continue };
            if gtext.text != src.refdes {
                continue;
            }
            let layer = self.get_layer(&ref_trace.layer);
            if !is_pcb_layer(layer) {
                continue;
            }
            if layer == F_SILKS || layer == B_SILKS {
                setup_text(first, gtext, layer, &mut field_mut(&mut fp, FieldId::Reference).text, &context.opposites, flip_point);
            } else {
                let mut text = Text::new_in_footprint(fp.pos, fp.layer);
                setup_text(first, gtext, layer, &mut text, &context.opposites, flip_point);
                fp.drawings.push(Drawing::Text(Box::new(text)));
            }
        }
        fp.layer = F_CU;
        if let Some(graphics) = self.comp_graphics.get(&src.refdes) {
            for graphic in graphics.values() {
                for seg in graphic.elements.iter() {
                    self.load_footprint_graphic(&mut fp, src, seg, context);
                }
            }
        }
        let pins = self.pins.get(&src.refdes).or_else(|| self.pins.get(&src.name)).map(|pins| pins.values().cloned().collect::<Vec<_>>());
        for pin in pins.unwrap_or_default() {
            if let Some(pad) = self.load_pad(board, &fp, src, &pin, nets) {
                fp.pads.push(pad);
            }
        }
        if src.mirror {
            set_footprint_orientation(&mut fp, EdaAngle(180.0 - src.rotate), context.max_error);
            let pos = fp.pos;
            let mut item = BoardItem::Footprint(fp);
            flip_item(&mut item, pos, FlipDirection::LeftRight, context);
            let BoardItem::Footprint(flipped) = item else { unreachable!("a flip keeps the item kind") };
            fp = flipped;
        }
        fp
    }

    pub(super) fn load_footprints(&mut self, board: &mut Board, nets: &NetsByName, context: &FlipContext) {
        let components = std::mem::take(&mut self.components);
        for parts in components.values() {
            let has_multiple = parts.len() > 1;
            for (i, src) in parts.iter().enumerate() {
                let mut mod_ref = wx(&src.name);
                if has_multiple {
                    mod_ref.push_str(&format!("_{i}"));
                }
                let fp = self.load_footprint(board, src, mod_ref, nets, context);
                board.footprints.push(fp.into());
            }
        }
        self.components = components;
    }
}
