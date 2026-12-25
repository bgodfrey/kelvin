// Port of KiCad 10.0.8 eeschema/sch_io/cadstar/cadstar_sch_archive_loader.cpp (loadSymdef and the text settings).

use std::collections::BTreeMap;

use crate::io_error::IoError;
use crate::font::layout::split_lines;
use crate::font::text::pen_size_for_bold;
use crate::font::Metrics;
use crate::geom::eda_angle::EdaAngle;
use crate::geom::trigo::{rotate_point, rotate_point_around};
use crate::geom::util::ki_round;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::bounding_box::{text_bbox, text_item, text_offset, DrawingSettings};
use crate::sch::common::{unescape_string, EdaText, FillType, HAlign, LineStyle, Stroke, VAlign};
use crate::sch::field::{Field, FieldId};
use crate::sch::format::IU_PER_MM;
use crate::sch::label::{rotate_ccw, set_spin_style, SpinStyle};
use crate::sch::lib_symbol::{LibItem, LibSymbol, Pin, PinOrientation, PinShape, PinType};
use crate::sch::shape::{Shape, ShapeKind};
use crate::sch::text::Text;

use super::archive::Result;
use super::archive_items::AttributeLocation;
use super::archive_parser::{
    handle_text_overbar, Alignment, ShapeType, Vertex, VertexType, FONT_BOLD, LINK_ORIGIN_ATTRID, PART_NAME_ATTRID,
    SIGNALNAME_ORIGIN_ATTRID, SYMBOL_NAME_ATTRID, TXT_HEIGHT_RATIO,
};
use super::sch_loader::{add_new_field_to_symbol, CadstarSchArchiveLoader, PART_NAME_FIELD_NAME};

pub(super) const ARC_ACCURACY: i32 = (IU_PER_MM * 0.01) as i32;
const DEFAULT_TEXT_CODE: &str = "TC1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TextKind {
    Field,
    Text,
    Label(bool),
}

impl CadstarSchArchiveLoader {
    pub(super) fn load_symdef(&self, symdef_id: &str) -> Result<(LibSymbol, BTreeMap<String, i64>)> {
        let cs_sym = &self.a.library.symbol_definitions[symdef_id];
        let origin = cs_sym.base.origin.v2();
        let mut ki_sym = LibSymbol::new(&cs_sym.base.build_lib_name());
        let gate_number = 1;

        for fig in cs_sym.base.figures.values() {
            let line_thickness = self.get_line_thickness(&fig.line_code_id);
            let line_style = self.get_line_style(&fig.line_code_id);
            if fig.shape.type_ == ShapeType::OpenShape {
                self.load_library_symbol_shape_vertices(&fig.shape.vertices, origin, &mut ki_sym, gate_number, line_thickness)?;
                continue;
            }
            let mut poly = fig.shape.convert_to_poly_set(&|point| self.get_kicad_library_point(point, origin), ARC_ACCURACY);
            if (0..poly.outline_count()).any(|outline| poly.hole_count(outline) > 0) {
                poly.fracture(true);
            }
            let mut shape = Shape::new(ShapeKind::Poly, Kiid::random());
            shape.points = poly.coutline(0).cpoints().to_vec();
            shape.unit = gate_number;
            shape.stroke = Stroke::new(line_thickness, line_style);
            shape.fill.kind = match fig.shape.type_ {
                ShapeType::Solid => FillType::Outline,
                ShapeType::Hatched => FillType::Background,
                ShapeType::Outline | ShapeType::OpenShape => FillType::None,
            };
            ki_sym.items.push(LibItem::Shape(shape));
            ki_sym.sort_items();
        }

        let mut pin_num_to_terminals = BTreeMap::new();
        for term in cs_sym.terminals.values() {
            let mut pin = Pin::new();
            pin.kind = PinType::Passive;
            pin.position = self.get_kicad_library_point(term.position.v2(), origin);
            pin.length = 0;
            pin.shape = PinShape::Line;
            pin.unit = gate_number;
            pin.set_number(&term.id.to_string());
            pin.set_name("");
            pin.number_text_size = match cs_sym.pin_number_locations.get(&term.id) {
                Some(location) => self.get_text_height_from_text_code(&location.base.text_code_id),
                None => self.get_text_height_from_text_code("TC0"),
            };
            pin.name_text_size = match cs_sym.pin_label_locations.get(&term.id) {
                Some(location) => self.get_text_height_from_text_code(&location.base.text_code_id),
                None => self.get_text_height_from_text_code("TC0"),
            };
            pin_num_to_terminals.entry(pin.number.clone()).or_insert(term.id);
            ki_sym.items.push(LibItem::Pin(pin));
        }
        ki_sym.sort_items();
        fix_up_library_pins(&mut ki_sym, gate_number);

        for cs_text in cs_sym.base.texts.values() {
            let mut libtext = Text::new(Kiid::random());
            libtext.text.text = cs_text.text.clone();
            libtext.text.pos = self.get_kicad_library_point(cs_text.position.v2(), origin);
            libtext.unit = gate_number;
            libtext.text.multiline = true;
            self.apply_text_settings(&mut libtext.text, TextKind::Text, &cs_text.text_code_id, cs_text.alignment, cs_text.orient_angle, cs_text.mirror);
            if !cs_text.text.contains('\n') {
                libtext.text.multiline = false;
                ki_sym.items.push(LibItem::Text(libtext));
                continue;
            }
            let shown = unescape_string(&libtext.text.text);
            for (ii, line) in split_lines(&cs_text.text).into_iter().enumerate() {
                let bbox = text_item(&libtext.text, &shown).text_box(ii as i32, &Metrics::DEFAULT);
                let mut line_pos = V2::new(bbox.pos.x, -bbox.bottom());
                rotate_point_around(&mut line_pos, libtext.text.pos, -EdaAngle::degrees(libtext.text.angle));
                let mut text_line = libtext.clone();
                text_line.uuid = Kiid::random();
                text_line.text.text = line;
                text_line.text.h_align = HAlign::Left;
                text_line.text.v_align = VAlign::Bottom;
                text_line.text.pos = line_pos;
                text_line.text.multiline = false;
                ki_sym.items.push(LibItem::Text(text_line));
            }
        }
        ki_sym.sort_items();

        match cs_sym.base.text_locations.get(SYMBOL_NAME_ATTRID) {
            Some(text_loc) => self.apply_to_library_field_attribute(&text_loc.location, origin, reference_field(&mut ki_sym)),
            None => self.apply_text_code_if_exists(&mut reference_field(&mut ki_sym).text, DEFAULT_TEXT_CODE),
        }
        let part_field = add_new_field_to_symbol(PART_NAME_FIELD_NAME, &mut ki_sym);
        match cs_sym.base.text_locations.get(PART_NAME_ATTRID) {
            Some(text_loc) => self.apply_to_library_field_attribute(&text_loc.location, origin, part_field),
            None => self.apply_text_code_if_exists(&mut part_field.text, DEFAULT_TEXT_CODE),
        }
        part_field.text.visible = self.a.symbol_part_name_color.is_visible;

        let is_special = |attribute_id: &str| {
            [PART_NAME_ATTRID, SYMBOL_NAME_ATTRID, SIGNALNAME_ORIGIN_ATTRID, LINK_ORIGIN_ATTRID].contains(&attribute_id)
        };
        for (attribute_id, text_location) in &cs_sym.base.text_locations {
            if is_special(attribute_id) {
                continue;
            }
            let field = add_new_field_to_symbol(&self.get_attribute_name(attribute_id), &mut ki_sym);
            self.apply_to_library_field_attribute(&text_location.location, origin, field);
        }
        for (attribute_id, attr_value) in &cs_sym.base.attribute_values {
            if is_special(attribute_id) {
                continue;
            }
            let field = add_new_field_to_symbol(&self.get_attribute_name(attribute_id), &mut ki_sym);
            if attr_value.has_location {
                self.apply_to_library_field_attribute(&attr_value.attribute_location, origin, field);
            } else {
                self.apply_text_code_if_exists(&mut field.text, DEFAULT_TEXT_CODE);
            }
        }
        Ok((ki_sym, pin_num_to_terminals))
    }

    fn load_library_symbol_shape_vertices(&self, vertices: &[Vertex], symbol_origin: V2, symbol: &mut LibSymbol, gate_number: i32, line_thickness: i32) -> Result<()> {
        let mut prev = vertices.first().ok_or_else(|| IoError::new("invalid vector subscript"))?;
        for cur in &vertices[1..] {
            let start_point = self.get_kicad_library_point(prev.end.v2(), symbol_origin);
            let end_point = self.get_kicad_library_point(cur.end.v2(), symbol_origin);
            let center_point = if matches!(cur.type_, VertexType::AnticlockwiseSemicircle | VertexType::ClockwiseSemicircle) {
                (start_point + end_point) / 2.0
            } else {
                self.get_kicad_library_point(cur.center.v2(), symbol_origin)
            };
            let mut shape = if cur.type_ == VertexType::Point {
                let mut shape = Shape::new(ShapeKind::Poly, Kiid::random());
                shape.points = vec![start_point, end_point];
                shape
            } else {
                let mut shape = Shape::new(ShapeKind::Arc, Kiid::random());
                shape.arc_center = center_point;
                (shape.start, shape.end) = if matches!(cur.type_, VertexType::ClockwiseSemicircle | VertexType::ClockwiseArc) {
                    (end_point, start_point)
                } else {
                    (start_point, end_point)
                };
                shape
            };
            shape.unit = gate_number;
            shape.stroke = Stroke::new(line_thickness, LineStyle::Solid);
            symbol.items.push(LibItem::Shape(shape));
            prev = cur;
        }
        symbol.sort_items();
        Ok(())
    }

    pub(super) fn apply_to_library_field_attribute(&self, location: &AttributeLocation, symbol_origin: V2, field: &mut Field) {
        field.text.pos = self.get_kicad_library_point(location.position.v2(), symbol_origin);
        self.apply_text_settings(&mut field.text, TextKind::Field, &location.text_code_id, location.alignment, location.orient_angle, location.mirror);
    }

    pub(super) fn apply_text_code_if_exists(&self, text: &mut EdaText, text_code_id: &str) {
        text.text = handle_text_overbar(&text.text);
        let Some(text_code) = self.a.assignments.codedefs.base.text_codes.get(text_code_id) else {
            return;
        };
        let text_height = ki_round(f64::from(self.get_kicad_length(text_code.height)) * TXT_HEIGHT_RATIO);
        let mut text_width = self.get_kicad_length(text_code.width);
        if text_width == 0 {
            text_width = self.get_kicad_length(2 * text_code.height / 3);
        }
        text.set_text_size(V2::new(text_width, text_height), true);
        if text_code.font.modifier1 == FONT_BOLD && !text.bold {
            text.thickness = pen_size_for_bold(text.size.x.min(text.size.y));
            text.bold = true;
        }
        text.italic = text_code.font.italic;
    }

    pub(super) fn apply_text_settings(&self, text: &mut EdaText, kind: TextKind, text_code_id: &str, alignment: Alignment, orient_angle: i64, mirrored: bool) {
        self.apply_text_code_if_exists(text, text_code_id);
        text.angle = self.get_angle(orient_angle).as_degrees();
        let mut text_alignment = if mirrored { mirror_x(alignment) } else { alignment };
        let spin = self.get_spin_style(orient_angle, mirrored);
        match kind {
            TextKind::Field => {
                let quadrant = ki_round(EdaAngle::degrees(text.angle).normalized().as_degrees() / 90.0) % 4;
                text.angle = if quadrant % 2 == 0 { 0.0 } else { 90.0 };
                if quadrant >= 2 {
                    text_alignment = rotate180(text_alignment);
                }
                set_alignment(text, text_alignment);
            }
            TextKind::Text => {
                set_alignment(text, text_alignment);
                let bb = text_bbox(text, &unescape_string(&text.text));
                let off = text_offset(text, &DrawingSettings::default());
                text.pos = match spin {
                    SpinStyle::Bottom => V2::new(bb.right() - off, bb.top()),
                    SpinStyle::Up => V2::new(bb.right() - off, bb.bottom()),
                    SpinStyle::Left => V2::new(bb.right(), bb.bottom() + off),
                    SpinStyle::Right => V2::new(bb.left(), bb.bottom() + off),
                };
                (text.angle, text.h_align) = match spin {
                    SpinStyle::Right => (0.0, HAlign::Left),
                    SpinStyle::Up => (90.0, HAlign::Left),
                    SpinStyle::Left => (0.0, HAlign::Right),
                    SpinStyle::Bottom => (90.0, HAlign::Right),
                };
                text.v_align = VAlign::Bottom;
            }
            TextKind::Label(centers_vertically) => set_spin_style(text, spin, centers_vertically),
        }
    }

    pub(super) fn get_spin_style(&self, cadstar_orientation: i64, mirror: bool) -> SpinStyle {
        let spin_style = spin_style_of(self.get_angle(cadstar_orientation));
        if mirror { rotate_ccw(rotate_ccw(spin_style)) } else { spin_style }
    }
}

fn reference_field(symbol: &mut LibSymbol) -> &mut Field {
    symbol.field_mut(FieldId::Reference).expect("a library symbol has a reference field")
}

fn fix_up_library_pins(symbol: &mut LibSymbol, gate_number: i32) {
    let mut unique_segments: BTreeMap<(i32, i32), [V2; 2]> = BTreeMap::new();
    for item in &symbol.items {
        let LibItem::Shape(shape) = item else { continue };
        if (gate_number > 0 && shape.unit != gate_number) || shape.kind != ShapeKind::Poly || shape.points.len() != 2 {
            continue;
        }
        let (pt0, pt1) = (shape.points[0], shape.points[1]);
        let key = |p: V2| (p.x, p.y);
        if pt0 != pt1 && !unique_segments.contains_key(&key(pt0)) && !unique_segments.contains_key(&key(pt1)) && (pt0.x == pt1.x || pt0.y == pt1.y) {
            unique_segments.insert(key(pt0), [pt0, pt1]);
            unique_segments.insert(key(pt1), [pt0, pt1]);
        }
    }
    for item in &mut symbol.items {
        let LibItem::Pin(pin) = item else { continue };
        if gate_number != 0 && pin.unit != 0 && pin.unit != gate_number {
            continue;
        }
        let Some(poly) = unique_segments.get(&(pin.position.x, pin.position.y)) else { continue };
        let other_pt = if poly[0] == pin.position { poly[1] } else { poly[0] };
        let vec = other_pt - pin.position;
        pin.length = vec.euclidean_norm();
        let angle = EdaAngle::from_vector(vec).normalized180().as_degrees();
        pin.orientation = if (-45.0..=45.0).contains(&angle) {
            PinOrientation::Right
        } else if (45.0..=135.0).contains(&angle) {
            PinOrientation::Up
        } else if angle >= 135.0 || angle <= -135.0 {
            PinOrientation::Left
        } else {
            PinOrientation::Down
        };
    }
}

fn set_alignment(text: &mut EdaText, alignment: Alignment) {
    if alignment == Alignment::NoAlignment {
        fix_text_position_no_alignment(text);
    }
    (text.v_align, text.h_align) = match alignment {
        Alignment::NoAlignment | Alignment::BottomLeft => (VAlign::Bottom, HAlign::Left),
        Alignment::BottomCenter => (VAlign::Bottom, HAlign::Center),
        Alignment::BottomRight => (VAlign::Bottom, HAlign::Right),
        Alignment::CenterLeft => (VAlign::Center, HAlign::Left),
        Alignment::CenterCenter => (VAlign::Center, HAlign::Center),
        Alignment::CenterRight => (VAlign::Center, HAlign::Right),
        Alignment::TopLeft => (VAlign::Top, HAlign::Left),
        Alignment::TopCenter => (VAlign::Top, HAlign::Center),
        Alignment::TopRight => (VAlign::Top, HAlign::Right),
    };
}

fn fix_text_position_no_alignment(text: &mut EdaText) {
    if text.text.is_empty() {
        return;
    }
    let mut position_offset = V2::new(0, text_item(text, "").interline(&Metrics::DEFAULT));
    rotate_point(&mut position_offset, EdaAngle::degrees(text.angle));
    let mut num_extra_lines = text.text.matches('\n').count() as i32;
    if text.text.ends_with('\n') {
        num_extra_lines -= 1;
    }
    text.pos += position_offset * num_extra_lines;
}

pub(super) fn spin_style_of(orientation: EdaAngle) -> SpinStyle {
    let degrees = orientation.normalized180().as_degrees();
    if (-45.0..=45.0).contains(&degrees) {
        SpinStyle::Right
    } else if (45.0..=135.0).contains(&degrees) {
        SpinStyle::Up
    } else if degrees >= 135.0 || degrees <= -135.0 {
        SpinStyle::Left
    } else {
        SpinStyle::Bottom
    }
}

pub(super) fn mirror_x(alignment: Alignment) -> Alignment {
    match alignment {
        Alignment::NoAlignment | Alignment::BottomLeft => Alignment::BottomRight,
        Alignment::CenterLeft => Alignment::CenterRight,
        Alignment::TopLeft => Alignment::TopRight,
        Alignment::BottomRight => Alignment::BottomLeft,
        Alignment::CenterRight => Alignment::CenterLeft,
        Alignment::TopRight => Alignment::TopLeft,
        Alignment::BottomCenter | Alignment::CenterCenter | Alignment::TopCenter => alignment,
    }
}

pub(super) fn rotate180(alignment: Alignment) -> Alignment {
    match alignment {
        Alignment::NoAlignment | Alignment::BottomLeft => Alignment::TopRight,
        Alignment::BottomCenter => Alignment::TopCenter,
        Alignment::BottomRight => Alignment::TopLeft,
        Alignment::TopLeft => Alignment::BottomRight,
        Alignment::TopCenter => Alignment::BottomCenter,
        Alignment::TopRight => Alignment::BottomLeft,
        Alignment::CenterLeft => Alignment::CenterRight,
        Alignment::CenterCenter => Alignment::CenterCenter,
        Alignment::CenterRight => Alignment::CenterLeft,
    }
}
