// Port of KiCad 10.0.8 pcbnew/pcb_io/pcad/pcad_footprint.cpp.

use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::footprint::{Footprint, LibId};
use crate::pcb::footprint_flip::flip_layer;
use crate::pcb::layer::*;
use crate::pcb::text::{Field, FieldId};
use crate::pcb::trigo::rotate_point;

use super::common::*;
use super::items::*;
use super::pad::PcadPad;

#[derive(Debug, Clone)]
pub struct PcadFootprint {
    pub base: Base,
    pub value: TextValue,
    pub items: Vec<Component>,
    pub mirror: bool,
    pub comp_ref: String,
    pub pat_graph_ref_name: String,
}

pub fn find_module_pattern_def_name(ctx: &Ctx, library: usize, name: &str) -> Option<usize> {
    let doc = ctx.doc;
    let (mut prop_value1, mut prop_value2) = (String::new(), String::new());
    let mut at = doc.find(library, "patternDef");
    while let Some(index) = at {
        if doc.name(index) == "patternDef" {
            doc.attribute(index, &mut prop_value1);
            if let Some(original) = doc.find(index, "originalName") {
                doc.attribute(original, &mut prop_value2);
            }
            if validate_name(&prop_value1) == name || validate_name(&prop_value2) == name {
                return Some(index);
            }
        }
        at = doc.next(index);
    }
    let mut at = doc.find(library, "patternDefExtended");
    while let Some(index) = at {
        if doc.name(index) == "patternDefExtended" {
            doc.attribute(index, &mut prop_value1);
            if validate_name(&prop_value1) == name {
                return Some(index);
            }
        }
        at = doc.next(index);
    }
    None
}

fn find_pattern_multilayer_section(ctx: &Ctx, node: usize, pat_graph_ref_name: &mut String) -> Option<usize> {
    let doc = ctx.doc;
    let mut prop_value = String::new();
    let mut pattern = Some(node);
    if doc.name(node) == "compDef" {
        doc.attribute(node, &mut prop_value);
        prop_value = trim_left(&prop_value);
        let mut pat_name = validate_name(&prop_value);
        if let Some(attached) = doc.find(node, "attachedPattern") {
            if let Some(name) = doc.find(attached, "patternName") {
                doc.attribute(name, &mut prop_value);
            }
            prop_value = trim(&prop_value);
            pat_name = validate_name(&prop_value);
        }
        pattern = doc.parent(node).and_then(|parent| find_module_pattern_def_name(ctx, parent, &pat_name));
    }
    if let Some(multi_layer) = pattern.and_then(|p| doc.find(p, "multiLayer")) {
        pat_graph_ref_name.clear();
        return Some(multi_layer);
    }
    if pat_graph_ref_name.is_empty() && let Some(name_ref) = doc.find(node, "patternGraphicsNameRef") {
        doc.attribute(name_ref, pat_graph_ref_name);
    }
    let mut at = doc.find(node, "patternGraphicsDef").or_else(|| pattern.and_then(|p| doc.find(p, "patternGraphicsDef")));
    if pat_graph_ref_name.is_empty() {
        return at.and_then(|graphics| doc.find(graphics, "multiLayer"));
    }
    while let Some(index) = at {
        if doc.name(index) == "patternGraphicsDef" {
            if let Some(name_def) = doc.find(index, "patternGraphicsNameDef") {
                doc.attribute(name_def, &mut prop_value);
            }
            if prop_value == *pat_graph_ref_name {
                return doc.find(index, "multiLayer");
            }
        }
        at = doc.next(index);
    }
    None
}

fn has_line(lines: &[(i32, i32, i32, i32)], line: &PcadLine) -> bool {
    lines.contains(&(line.base.position_x, line.base.position_y, line.to_x, line.to_y))
}

pub fn do_layer_contents_objects(
    ctx: &Ctx,
    node: usize,
    mut name: Option<&mut TextValue>,
    list: &mut Vec<Component>,
    board_outline: &[(f64, f64)],
) -> R<()> {
    let doc = ctx.doc;
    let mut num = 0;
    if let Some(layer) = doc.find(node, "layerNumRef") {
        to_long(&doc.content(layer), &mut num);
    }
    let pcad_layer = num as i32;
    let is_board_layer = pcad_layer == 3;
    let mut lines: Vec<(i32, i32, i32, i32)> = Vec::new();
    let mut add_board_line = |line: PcadLine, list: &mut Vec<Component>| {
        if !has_line(&lines, &line) {
            lines.push((line.base.position_x, line.base.position_y, line.to_x, line.to_y));
            list.push(Component::Line(line));
        }
    };
    let is_plane = ctx.cb.layer_type(pcad_layer)? == PcadLayerType::Plane;
    if is_plane {
        let mut plane_layer = PcadPolygon::new(PolygonKind::Polygon, &ctx.cb, pcad_layer)?;
        plane_layer.assign_net(&ctx.cb, &ctx.cb.layer_net_name_ref(pcad_layer)?);
        plane_layer.set_outline(board_outline);
        list.push(Component::Polygon(plane_layer));
    }
    let mut at = doc.children(node);
    while let Some(child) = at {
        let tag = doc.name(child);
        if tag == "line" {
            let line = PcadLine::parse(ctx, child, pcad_layer)?;
            if is_board_layer {
                add_board_line(line, list);
            } else {
                list.push(Component::Line(line));
            }
        }
        if tag == "text" {
            list.push(Component::Text(PcadText::parse(ctx, child, pcad_layer)?));
        }
        if tag == "attr" {
            let mut prop_value = String::new();
            doc.attribute(child, &mut prop_value);
            if trim(&prop_value) == "RefDes" && let (Some(style), Some(name)) = (doc.find(child, "textStyleRef"), name.as_deref_mut()) {
                set_font_property(doc, style, name, ctx.units, PCB);
            }
        }
        if tag == "arc" || tag == "triplePointArc" {
            list.push(Component::Arc(PcadArc::parse(ctx, child, pcad_layer)?));
        }
        if tag == "pcbPoly" && ctx.cb.layer_type(pcad_layer)? != PcadLayerType::Plane {
            let mut polygon = PcadPolygon::new(PolygonKind::Polygon, &ctx.cb, pcad_layer)?;
            if polygon.parse(ctx, child, PolygonKind::Polygon) {
                list.push(Component::Polygon(polygon));
            }
        }
        for (kind_tag, kind) in [("copperPour95", PolygonKind::CopperPour), ("polyCutOut", PolygonKind::Cutout), ("planeObj", PolygonKind::Plane)] {
            if tag == kind_tag {
                let mut polygon = PcadPolygon::new(kind, &ctx.cb, pcad_layer)?;
                if polygon.parse(ctx, child, kind) {
                    list.push(Component::Polygon(polygon));
                }
            }
        }
        if tag == "boardOutlineObj" && is_board_layer {
            let (mut last_x, mut last_y, mut first_x, mut first_y) = (0, 0, 0, 0);
            let mut is_first_point = true;
            if let Some(width_node) = doc.find(child, "width") {
                let mut width = 0;
                ctx.width(width_node, &mut width);
                if let Some(polygon) = doc.find(child, "enhancedPolygon") {
                    let new_line = |from: (i32, i32), to: (i32, i32)| -> R<PcadLine> {
                        let mut line = PcadLine::new();
                        line.base.position_x = from.0;
                        line.base.position_y = from.1;
                        line.to_x = to.0;
                        line.to_y = to.1;
                        line.width = width;
                        line.base.pcad_layer = pcad_layer;
                        line.base.kicad_layer = ctx.cb.kicad_layer(pcad_layer)?;
                        Ok(line)
                    };
                    let mut point = doc.children(polygon);
                    while let Some(index) = point {
                        if doc.name(index) == "polyPoint" {
                            let (mut x, mut y) = (0, 0);
                            ctx.position(index, &mut x, &mut y);
                            if is_first_point {
                                is_first_point = false;
                                first_x = x;
                                first_y = y;
                            } else {
                                add_board_line(new_line((last_x, last_y), (x, y))?, list);
                            }
                            last_x = x;
                            last_y = y;
                        }
                        point = doc.next(index);
                    }
                    if last_x != first_x || last_y != first_y {
                        add_board_line(new_line((last_x, last_y), (first_x, first_y))?, list);
                    }
                }
            }
        }
        at = doc.next(child);
    }
    Ok(())
}

impl PcadFootprint {
    pub fn new() -> PcadFootprint {
        let mut base = Base::new('M');
        base.kicad_layer = F_SILKS;
        PcadFootprint { base, value: TextValue::default(), items: Vec::new(), mirror: false, comp_ref: String::new(), pat_graph_ref_name: String::new() }
    }

    pub fn set_name(&mut self, pin: &str, name: &str) {
        let mut num = 0;
        to_long(pin, &mut num);
        for item in &mut self.items {
            if let Component::Pad(pad) = item && !pad.is_via() && i64::from(pad.number) == num {
                pad.base.name.text = name.to_string();
            }
        }
    }

    pub fn map_pins(&mut self, ctx: &Ctx, pin_map: usize, prop_value: &mut String) {
        let doc = ctx.doc;
        let mut at = doc.children(pin_map);
        while let Some(index) = at {
            if doc.name(index) == "padNum" {
                let pin = doc.content(index);
                let Some(next) = doc.next(index) else { break };
                doc.attribute(next, prop_value);
                self.set_name(&pin, prop_value);
                at = doc.next(next);
            } else {
                let Some(next) = doc.next(index) else { break };
                at = doc.next(next);
            }
        }
    }

    pub fn parse(&mut self, ctx: &Ctx, node: usize) -> R<()> {
        let doc = ctx.doc;
        let mut prop_value = String::new();
        if let Some(original) = doc.find(node, "originalName") {
            doc.attribute(original, &mut prop_value);
        }
        self.base.name.text = trim_left(&prop_value);
        let mut section = find_pattern_multilayer_section(ctx, node, &mut self.pat_graph_ref_name);
        if let Some(multi_layer) = section {
            let mut at = doc.children(multi_layer);
            while let Some(child) = at {
                if doc.name(child) == "pad" {
                    self.items.push(Component::Pad(PcadPad::parse_pad(ctx, child)?));
                }
                if doc.name(child) == "via" {
                    self.items.push(Component::Pad(PcadPad::parse_via(ctx, child)?));
                }
                at = doc.next(child);
            }
            section = doc.parent(multi_layer);
        }
        let mut at = section.and_then(|parent| doc.find(parent, "layerContents"));
        while let Some(index) = at {
            if doc.name(index) == "layerContents" {
                let mut items = std::mem::take(&mut self.items);
                do_layer_contents_objects(ctx, index, Some(&mut self.base.name), &mut items, &[])?;
                self.items = items;
            }
            at = doc.next(index);
        }
        if let Some(pin_map) = find_pin_map(doc, node) {
            self.map_pins(ctx, pin_map, &mut prop_value);
        }
        Ok(())
    }

    pub fn flip(&mut self, board: &Board) {
        if self.mirror {
            self.base.rotation = -self.base.rotation;
            for item in &mut self.items {
                if matches!(item.base().obj_type, 'L' | 'A' | 'Z' | 'P' | 'V') {
                    item.flip(board);
                }
            }
        }
    }

    pub fn add_to_board(&mut self, board: &mut Board) {
        let rotation = self.base.rotation;
        for value in [&mut self.base.name, &mut self.value] {
            correct_text_position(value);
            let corrected = rotate_point(V2::new(value.corrected_position_x, value.corrected_position_y), -rotation);
            value.corrected_position_x = corrected.x;
            value.corrected_position_y = corrected.y;
        }
        let mut footprint = Footprint::new();
        footprint.set_position(V2::new(self.base.position_x, self.base.position_y));
        footprint.layer = if self.mirror { B_CU } else { F_CU };
        footprint.set_orientation(rotation);
        footprint.fpid = LibId::parse(&self.comp_ref);
        let silk = self.base.kicad_layer;
        let reference_layer = if self.mirror { flip_layer(board, silk) } else { silk };
        let value_layer = if self.value.mirror { flip_layer(board, silk) } else { silk };
        for (id, value, text, layer) in [
            (FieldId::Reference, &self.base.name, validate_reference(&self.base.name.text), reference_layer),
            (FieldId::Value, &self.value, self.value.text.clone(), value_layer),
        ] {
            let pos = rotate_point(V2::new(value.corrected_position_x, value.corrected_position_y), footprint.orient) + footprint.pos;
            let field: &mut Field = footprint.fields.iter_mut().find(|f| f.id == id).expect("mandatory fields exist");
            let base = &mut field.text.base;
            base.text = text;
            base.pos = pos;
            set_text_size(base, value);
            base.set_text_angle(value.text_rotation - rotation);
            base.keep_upright = false;
            base.italic = value.is_italic;
            base.stroke_width = value.textstroke_width;
            base.mirrored = value.mirror;
            base.visible = value.text_is_visible;
            field.text.layer = layer;
        }
        for kind in ['T', 'L', 'A', 'Z'] {
            for item in self.items.iter_mut().filter(|item| item.base().obj_type == kind) {
                item.add_to_board(board, Some(&mut footprint));
            }
        }
        for kind in ['P', 'V'] {
            for item in &self.items {
                if let Component::Pad(pad) = item && pad.base.obj_type == kind {
                    pad.add_to_footprint(board, &mut footprint, rotation, false);
                }
            }
        }
        board.footprints.push(footprint.into());
    }
}
