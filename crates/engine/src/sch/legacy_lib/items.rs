// Port of KiCad 10.0.8 eeschema/sch_io/kicad_legacy/sch_io_kicad_legacy_lib_cache.cpp (loadDrawEntries and the
// draw item loaders).

use std::f64::consts::PI;

use crate::claimed;
use crate::geom::V2;
use crate::geom::eda_angle::EdaAngle;
use crate::geom::trigo::rotate_point;
use crate::kiid::Kiid;
use crate::pcb::overbar::convert_to_new_overbar_notation;
use crate::sch::common::{Fill, FillType, HAlign, LineStyle, Stroke, VAlign};
use crate::sch::field::{Field, FieldId};
use crate::sch::format::ki_round;
use crate::sch::lib_symbol::{LibItem, LibSymbol, Pin, PinOrientation, PinShape, PinType};
use crate::sch::shape::{Shape, ShapeKind};
use crate::sch::text::Text;

use super::helpers::{LineReader, R, first, is_eol, parse_char, parse_int, parse_quoted_string, parse_unquoted_string, str_compare};
use super::lib_version;

use crate::ctext::mils;

fn parse_point<'a>(reader: &LineReader, line: &'a [u8]) -> R<(V2, &'a [u8])> {
    let (x, line) = parse_int(reader, line)?;
    let (y, line) = parse_int(reader, line)?;
    Ok((V2::new(mils(x), -mils(y)), line))
}

pub fn load_draw_entries(symbol: &mut LibSymbol, reader: &mut LineReader, major: i32, minor: i32) -> R<()> {
    if str_compare("DRAW", reader.line()).is_none() {
        return Ok(());
    }
    while let Some(line) = reader.read_line() {
        if str_compare("ENDDRAW", line).is_some() {
            symbol.sort_items();
            return Ok(());
        }
        let item = match first(line) {
            b'A' => load_arc(reader)?.map(LibItem::Shape),
            b'C' => load_circle(reader)?.map(LibItem::Shape),
            b'T' => match load_text(reader, major, minor)? {
                Some(TextItem::Text(text)) => Some(LibItem::Text(text)),
                Some(TextItem::Field(field)) => {
                    symbol.fields.push(field);
                    None
                }
                None => None,
            },
            b'S' => load_rect(reader)?.map(LibItem::Shape),
            b'X' => load_pin(reader)?.map(LibItem::Pin),
            b'P' => load_poly_line(reader)?.map(LibItem::Shape),
            b'B' => load_bezier(reader)?.map(LibItem::Shape),
            b'#' | b'\n' | b'\r' | 0 => None,
            _ => return reader.error("undefined DRAW entry", line),
        };
        symbol.items.extend(item);
    }
    reader.error("File ended prematurely loading symbol draw element.", &[])
}

fn parse_fill_mode<'a>(reader: &LineReader, line: &'a [u8]) -> R<(Fill, &'a [u8])> {
    let (c, rest) = parse_char(reader, line)?;
    let kind = match c {
        b'F' => FillType::Outline,
        b'f' => FillType::Background,
        b'N' => FillType::None,
        _ => return reader.error("invalid fill type, expected f, F, or N", line),
    };
    Ok((Fill { kind, ..Fill::default() }, rest))
}

fn normalize_angle_pos(angle: &mut i32) {
    while *angle < 0 {
        *angle += 3600;
    }
    while *angle >= 3600 {
        *angle -= 3600;
    }
}

fn map_angles_v6(angle1: &mut i32, angle2: &mut i32) -> bool {
    let decideg2rad = |deg: f64| deg * PI / 1800.0;
    let rad2decideg = |rad: f64| rad * 1800.0 / PI;
    let delta = *angle2 - *angle1;
    if delta >= 1800 {
        *angle1 -= 1;
        *angle2 += 1;
    }
    let x = decideg2rad(f64::from(*angle1)).cos();
    let y = -decideg2rad(f64::from(*angle1)).sin();
    *angle1 = ki_round(rad2decideg(y.atan2(x)));
    let x = decideg2rad(f64::from(*angle2)).cos();
    let y = -decideg2rad(f64::from(*angle2)).sin();
    *angle2 = ki_round(rad2decideg(y.atan2(x)));
    normalize_angle_pos(angle1);
    normalize_angle_pos(angle2);
    if *angle2 < *angle1 {
        *angle2 += 3600;
    }
    let mut swap = false;
    if *angle2 - *angle1 > 1800 {
        std::mem::swap(angle1, angle2);
        normalize_angle_pos(angle1);
        normalize_angle_pos(angle2);
        if *angle2 < *angle1 {
            *angle2 += 3600;
        }
        swap = true;
    }
    if delta >= 1800 {
        *angle1 += 1;
        *angle2 -= 1;
    }
    swap
}

fn parse_unit_style_stroke<'a>(reader: &LineReader, line: &'a [u8], shape: &mut Shape) -> R<&'a [u8]> {
    let (unit, line) = parse_int(reader, line)?;
    let (body_style, line) = parse_int(reader, line)?;
    let (width, line) = parse_int(reader, line)?;
    shape.unit = unit;
    shape.body_style = body_style;
    shape.stroke = Stroke::new(mils(width), LineStyle::Solid);
    Ok(line)
}

fn load_arc(reader: &LineReader) -> R<Option<Shape>> {
    let Some(line) = str_compare("A", reader.line()) else { return Ok(None) };
    let mut arc = Shape::new(ShapeKind::Arc, Kiid::NIL);
    let (center, line) = parse_point(reader, line)?;
    arc.start = center;
    arc.end = center;
    arc.arc_center = center;
    let (radius, line) = parse_int(reader, line)?;
    let radius = mils(radius);
    let (mut angle1, line) = parse_int(reader, line)?;
    let (mut angle2, line) = parse_int(reader, line)?;
    normalize_angle_pos(&mut angle1);
    normalize_angle_pos(&mut angle2);
    let mut line = parse_unit_style_stroke(reader, line, &mut arc)?;
    if !line.is_empty() {
        let (fill, rest) = parse_fill_mode(reader, line)?;
        arc.fill = fill;
        line = rest;
    }
    if !line.is_empty() {
        let (start, line) = parse_point(reader, line)?;
        let (end, _) = parse_point(reader, line)?;
        arc.start = start;
        arc.end = end;
    } else {
        let mut start = V2::new(radius, 0);
        let mut end = V2::new(radius, 0);
        rotate_point(&mut start, EdaAngle::tenths(f64::from(angle1)));
        arc.start = start + arc.arc_center;
        rotate_point(&mut end, EdaAngle::tenths(f64::from(angle2)));
        arc.end = end + arc.arc_center;
    }
    if map_angles_v6(&mut angle1, &mut angle2) {
        std::mem::swap(&mut arc.start, &mut arc.end);
    }
    let mid = arc.arc_mid();
    arc.set_arc_geometry(arc.start, mid, arc.end);
    Ok(Some(arc))
}

fn load_circle(reader: &LineReader) -> R<Option<Shape>> {
    let Some(line) = str_compare("C", reader.line()) else { return Ok(None) };
    let mut circle = Shape::new(ShapeKind::Circle, Kiid::NIL);
    let (center, line) = parse_point(reader, line)?;
    let (radius, line) = parse_int(reader, line)?;
    circle.start = center;
    circle.end = V2::new(center.x + mils(radius), center.y);
    let line = parse_unit_style_stroke(reader, line, &mut circle)?;
    if !line.is_empty() {
        circle.fill = parse_fill_mode(reader, line)?.0;
    }
    Ok(Some(circle))
}

enum TextItem {
    Text(Text),
    Field(Field),
}

fn load_text(reader: &LineReader, major: i32, minor: i32) -> R<Option<TextItem>> {
    let Some(line) = str_compare("T", reader.line()) else { return Ok(None) };
    let (angle_in_tenths, line) = parse_int(reader, line)?;
    let (center, line) = parse_point(reader, line)?;
    let (size, line) = parse_int(reader, line)?;
    let size = mils(size);
    let (hidden, line) = parse_int(reader, line)?;
    let visible = hidden == 0;
    let (unit, line) = parse_int(reader, line)?;
    let (body_style, line) = parse_int(reader, line)?;
    let (mut text, mut line) = if first(line) == b'"' {
        let (text, rest) = parse_quoted_string(reader, line, false)?;
        (convert_to_new_overbar_notation(&text), rest)
    } else {
        let (text, rest) = parse_unquoted_string(reader, line, false)?;
        (text.replace('~', " "), rest)
    };
    if !text.is_empty() {
        text = text.replace("''", "\"");
    }
    let mut item = if visible {
        let mut sch_text = Text::new(Kiid::NIL);
        sch_text.text.text = text;
        sch_text.unit = unit;
        sch_text.body_style = body_style;
        TextItem::Text(sch_text)
    } else {
        TextItem::Field(Field::new(FieldId::User, "", 0))
    };
    let eda_text = match &mut item {
        TextItem::Text(text) => &mut text.text,
        TextItem::Field(field) => &mut field.text,
    };
    eda_text.angle = EdaAngle::tenths(f64::from(angle_in_tenths)).as_degrees();
    eda_text.set_text_size(V2::new(size, size), true);
    eda_text.pos = center;
    eda_text.visible = visible;
    let version = lib_version(major, minor);
    if version > 0 && version > lib_version(2, 0) && !is_eol(first(line)) {
        if let Some(rest) = str_compare("Italic", line) {
            eda_text.italic = true;
            line = rest;
        } else if let Some(rest) = str_compare("Normal", line) {
            line = rest;
        } else {
            return reader.error("invalid eda_text stype, expected 'Normal' or 'Italic'", line);
        }
        let (bold, rest) = parse_int(reader, line)?;
        if bold > 0 {
            eda_text.bold = true;
        }
        line = rest;
        if !is_eol(first(line)) {
            let (h, rest) = parse_char(reader, line)?;
            eda_text.h_align = match h {
                b'L' => HAlign::Left,
                b'C' => HAlign::Center,
                b'R' => HAlign::Right,
                _ => return reader.error("invalid horizontal eda_text justication; expected L, C, or R", line),
            };
            let (v, _) = parse_char(reader, rest)?;
            eda_text.v_align = match v {
                b'T' => VAlign::Top,
                b'C' => VAlign::Center,
                b'B' => VAlign::Bottom,
                _ => return reader.error("invalid vertical eda_text justication; expected T, C, or B", rest),
            };
        }
    }
    Ok(Some(item))
}

fn load_rect(reader: &LineReader) -> R<Option<Shape>> {
    let Some(line) = str_compare("S", reader.line()) else { return Ok(None) };
    let mut rectangle = Shape::new(ShapeKind::Rectangle, Kiid::NIL);
    let (pos, line) = parse_point(reader, line)?;
    let (end, line) = parse_point(reader, line)?;
    rectangle.start = pos;
    rectangle.end = end;
    let line = parse_unit_style_stroke(reader, line, &mut rectangle)?;
    if !line.is_empty() {
        rectangle.fill = parse_fill_mode(reader, line)?.0;
    }
    Ok(Some(rectangle))
}

fn load_pin(reader: &LineReader) -> R<Option<Pin>> {
    let Some(line) = str_compare("X", reader.line()) else { return Ok(None) };
    let utf8_line = String::from_utf8(line.to_vec()).unwrap_or_default();
    let tokens: Vec<&str> = utf8_line.split([' ', '\t', '\r', '\n']).filter(|token| !token.is_empty()).collect();
    if tokens.len() < 11 {
        return reader.error("invalid pin definition", line);
    }
    let mut pos = 2;
    let number_token = |index: usize, message: &str, pos: &mut usize| -> R<i32> {
        let token = tokens[index];
        let value = token.parse::<i32>().map_err(|_| reader.error_at(message, *pos))?;
        *pos += token.len() + 1;
        Ok(value)
    };
    let name = tokens[0];
    let number = tokens[1];
    pos += name.len() + 1 + number.len() + 1;
    let x = number_token(2, "invalid pin X coordinate", &mut pos)?;
    let y = number_token(3, "invalid pin Y coordinate", &mut pos)?;
    let length = number_token(4, "invalid pin length", &mut pos)?;
    let orientation_token = tokens[5];
    if orientation_token.len() > 1 {
        return Err(reader.error_at("invalid pin orientation", pos));
    }
    pos += orientation_token.len() + 1;
    let orientation = match orientation_token.as_bytes()[0] {
        b'U' => PinOrientation::Up,
        b'D' => PinOrientation::Down,
        b'L' => PinOrientation::Left,
        _ => PinOrientation::Right,
    };
    let number_text_size = number_token(6, "invalid pin number text size", &mut pos)?;
    let name_text_size = number_token(7, "invalid pin name text size", &mut pos)?;
    let unit = number_token(8, "invalid pin unit", &mut pos)?;
    let body_style = number_token(9, "invalid pin body style", &mut pos)?;
    let type_token = tokens[10];
    if type_token.len() != 1 {
        return Err(reader.error_at("invalid pin type", pos));
    }
    pos += 2;
    let kind = match type_token.as_bytes()[0] {
        b'I' => PinType::Input,
        b'O' => PinType::Output,
        b'B' => PinType::Bidi,
        b'T' => PinType::TriState,
        b'P' => PinType::Passive,
        b'U' => PinType::Unspecified,
        b'W' => PinType::PowerIn,
        b'w' => PinType::PowerOut,
        b'C' => PinType::OpenCollector,
        b'E' => PinType::OpenEmitter,
        b'N' => PinType::Nc,
        _ => return Err(reader.error_at("unknown pin type", pos)),
    };
    let mut pin = Pin::new();
    pin.set_name(&convert_to_new_overbar_notation(name));
    pin.set_number(&convert_to_new_overbar_notation(number));
    pin.orientation = orientation;
    pin.kind = kind;
    pin.length = mils(length);
    pin.name_text_size = mils(name_text_size);
    pin.number_text_size = mils(number_text_size);
    pin.body_style = body_style;
    pin.position = V2::new(mils(x), -mils(y));
    pin.unit = unit;
    if let Some(attributes) = tokens.get(11) {
        const INVERTED: u32 = 1 << 0;
        const CLOCK: u32 = 1 << 1;
        const LOWLEVEL_IN: u32 = 1 << 2;
        const LOWLEVEL_OUT: u32 = 1 << 3;
        const FALLING_EDGE: u32 = 1 << 4;
        const NONLOGIC: u32 = 1 << 5;
        let mut flags = 0;
        for c in attributes.chars().rev() {
            match c {
                '~' => {}
                'N' => pin.visible = false,
                'I' => flags |= INVERTED,
                'C' => flags |= CLOCK,
                'L' => flags |= LOWLEVEL_IN,
                'V' => flags |= LOWLEVEL_OUT,
                'F' => flags |= FALLING_EDGE,
                'X' => flags |= NONLOGIC,
                _ => return Err(reader.error_at("invalid pin attribut", pos)),
            }
            pos += 1;
        }
        pin.shape = match flags {
            0 => PinShape::Line,
            INVERTED => PinShape::Inverted,
            CLOCK => PinShape::Clock,
            f if f == INVERTED | CLOCK => PinShape::InvertedClock,
            LOWLEVEL_IN => PinShape::InputLow,
            f if f == LOWLEVEL_IN | CLOCK => PinShape::ClockLow,
            LOWLEVEL_OUT => PinShape::OutputLow,
            FALLING_EDGE => PinShape::FallingEdgeClock,
            NONLOGIC => PinShape::NonLogic,
            _ => return reader.error("pin attributes do not define a valid pin shape", line),
        };
    }
    Ok(Some(pin))
}

fn load_poly_line(reader: &LineReader) -> R<Option<Shape>> {
    let Some(line) = str_compare("P", reader.line()) else { return Ok(None) };
    let mut poly_line = Shape::new(ShapeKind::Poly, Kiid::NIL);
    let (points, line) = parse_int(reader, line)?;
    let mut line = parse_unit_style_stroke(reader, line, &mut poly_line)?;
    let Ok(points) = claimed::check_i32("The number of points", points, size_of::<V2>(), line.len()) else {
        return reader.error("the polyline names more points than the file can hold", line);
    };
    for _ in 0..points {
        let (point, rest) = parse_point(reader, line)?;
        poly_line.points.push(point);
        line = rest;
    }
    if !line.is_empty() {
        poly_line.fill = parse_fill_mode(reader, line)?.0;
    }
    Ok(Some(poly_line))
}

fn load_bezier(reader: &LineReader) -> R<Option<Shape>> {
    let Some(line) = str_compare("B", reader.line()) else { return Ok(None) };
    let (points, line) = parse_int(reader, line)?;
    if points != 4 {
        return Ok(None);
    }
    let mut bezier = Shape::new(ShapeKind::Bezier, Kiid::NIL);
    let line = parse_unit_style_stroke(reader, line, &mut bezier)?;
    let (start, line) = parse_point(reader, line)?;
    let (c1, line) = parse_point(reader, line)?;
    let (c2, line) = parse_point(reader, line)?;
    let (end, line) = parse_point(reader, line)?;
    bezier.start = start;
    bezier.bezier_c1 = c1;
    bezier.bezier_c2 = c2;
    bezier.end = end;
    if !line.is_empty() {
        bezier.fill = parse_fill_mode(reader, line)?.0;
    }
    Ok(Some(bezier))
}
