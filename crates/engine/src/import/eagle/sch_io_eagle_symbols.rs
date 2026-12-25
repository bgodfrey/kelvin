// Port of KiCad 10.0.8 eeschema/sch_io/eagle/sch_io_eagle.cpp: loadLibrary, loadSymbol, the symbol items (circle,
// rectangle, wire, polyline, pin, text), loadFrame, loadTextAttributes, loadFieldAttributes, eagleToKicadAlignment, and
// getLastSymbolFieldPosition.

use std::collections::{BTreeMap, HashMap};

use crate::font::strings::{escape_string, EscapeContext};
use crate::font::text::pen_size_for_bold;
use crate::geom::eda_angle::{unwound, EdaAngle};
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::trigo::rotate_point_around;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::common::{EdaText, FillType, HAlign, LineStyle, Stroke, VAlign};
use crate::sch::field::{Field, FieldId};
use crate::sch::format::mils_to_iu;
use crate::sch::lib_symbol::{LibItem, LibSymbol, Pin, PinOrientation, PinShape, PinType};
use crate::sch::shape::{Shape, ShapeKind};
use crate::sch::text::Text;

use super::super::common::string_utils::unescape_html;
use super::parser::{
    convert_arc_center, convert_description, interpret_text, Ecircle, Epolygon, Erect, Etext, Ewire, EagleError, Result,
    BOTTOM_CENTER, BOTTOM_LEFT, BOTTOM_RIGHT, CENTER, CENTER_LEFT, CENTER_RIGHT, TOP_CENTER, TOP_LEFT, TOP_RIGHT,
};
use super::sch_parser::{Edevice, Eframe, Elibrary, Epin, Esymbol};

#[derive(Debug, Clone, Default)]
pub struct EagleLibrary {
    pub name: String,
    pub kicad_symbols: BTreeMap<String, LibSymbol>,
    pub gate_to_unit: HashMap<String, i32>,
    pub package: HashMap<String, String>,
}

pub(super) const ARC_ACCURACY: i32 = 100;

const WIRE_CAP_FLAT: i32 = 0;

const PIN_DIRECTIONS: [(&str, PinType); 9] = [
    ("hiz", PinType::TriState),
    ("in", PinType::Input),
    ("io", PinType::Bidi),
    ("nc", PinType::Nc),
    ("oc", PinType::OpenCollector),
    ("out", PinType::Output),
    ("pas", PinType::Passive),
    ("pwr", PinType::PowerIn),
    ("sup", PinType::PowerIn),
];

pub(super) fn extract_net_name(pin_name: &str) -> &str {
    pin_name.split('@').next().unwrap_or("")
}

pub(super) fn filled_stroke(width: i32) -> Stroke {
    Stroke::new(width, LineStyle::Solid)
}

pub(super) fn set_bold(text: &mut EdaText, bold: bool) {
    if text.bold != bold && bold {
        text.thickness = pen_size_for_bold(text.size.x.min(text.size.y));
    }
    text.bold = bold;
}

pub(super) fn set_attributes(text: &mut EdaText, source: &EdaText, with_position: bool) {
    let (shown, visible, hyperlink, pos) = (std::mem::take(&mut text.text), text.visible, std::mem::take(&mut text.hyperlink), text.pos);
    *text = source.clone();
    text.text = shown;
    text.visible = visible;
    text.hyperlink = hyperlink;
    if !with_position {
        text.pos = pos;
    }
}

pub(super) fn adjusted_text(eagle_text: &str) -> String {
    let lines: Vec<String> = eagle_text
        .split(['\r', '\n'])
        .filter(|line| !line.is_empty())
        .map(|line| interpret_text(line.trim_matches(|c: char| c.is_ascii_whitespace() || c == '\x0b')))
        .collect();
    lines.join("\n")
}

pub(super) fn eagle_to_kicad_alignment(text: &mut EdaText, eagle_alignment: i32, rel_degrees: i32, mirror: bool, abs_degrees: i32) {
    let mut align = eagle_alignment;
    if rel_degrees == 90 {
        text.angle = 90.0;
    } else if rel_degrees == 180 {
        align = -align;
    } else if rel_degrees == 270 {
        text.angle = 90.0;
        align = -align;
    }
    if mirror {
        if abs_degrees == 90 || abs_degrees == 270 {
            align = match align {
                BOTTOM_RIGHT => TOP_RIGHT,
                BOTTOM_LEFT => TOP_LEFT,
                TOP_LEFT => BOTTOM_LEFT,
                TOP_RIGHT => BOTTOM_RIGHT,
                other => other,
            };
        } else if abs_degrees == 0 || abs_degrees == 180 {
            align = match align {
                BOTTOM_RIGHT => BOTTOM_LEFT,
                BOTTOM_LEFT => BOTTOM_RIGHT,
                TOP_LEFT => TOP_RIGHT,
                TOP_RIGHT => TOP_LEFT,
                CENTER_LEFT => CENTER_RIGHT,
                CENTER_RIGHT => CENTER_LEFT,
                other => other,
            };
        }
    }
    let (h, v) = match align {
        CENTER => (HAlign::Center, VAlign::Center),
        CENTER_LEFT => (HAlign::Left, VAlign::Center),
        CENTER_RIGHT => (HAlign::Right, VAlign::Center),
        TOP_CENTER => (HAlign::Center, VAlign::Top),
        TOP_LEFT => (HAlign::Left, VAlign::Top),
        TOP_RIGHT => (HAlign::Right, VAlign::Top),
        BOTTOM_CENTER => (HAlign::Center, VAlign::Bottom),
        BOTTOM_LEFT => (HAlign::Left, VAlign::Bottom),
        _ => (HAlign::Right, VAlign::Bottom),
    };
    text.h_align = h;
    text.v_align = v;
}

pub(super) fn load_text_attributes(text: &mut EdaText, attributes: &Etext) {
    text.set_text_size(attributes.convert_size(), true);
    if attributes.ratio.is_some_and(|ratio| ratio > 12.0) {
        set_bold(text, true);
    }
    let align = attributes.align.unwrap_or(BOTTOM_LEFT);
    let degrees = attributes.rot.map_or(0, |rot| rot.degrees as i32);
    let mirror = attributes.rot.is_some_and(|rot| rot.mirror);
    eagle_to_kicad_alignment(text, align, degrees, mirror, 0);
}

fn load_field_attributes(field: &mut Field, text: &EdaText) {
    field.text.pos = text.pos;
    field.text.set_text_size(text.size, true);
    field.text.angle = text.angle;
    set_bold(&mut field.text, text.bold);
    field.text.italic = false;
    field.text.v_align = text.v_align;
    field.text.h_align = text.h_align;
}

pub(super) fn arc_center(start: V2, end: V2, angle: f64) -> Result<V2> {
    convert_arc_center(start, end, angle).map_err(EagleError::Io)
}

pub(super) fn set_arc_angle_and_end(shape: &mut Shape, degrees: f64) {
    let mut end = shape.start;
    let mut normalized = unwound(degrees);
    while normalized < -360.0 {
        normalized += 360.0;
    }
    while normalized > 360.0 {
        normalized -= 360.0;
    }
    rotate_point_around(&mut end, shape.arc_center, EdaAngle::degrees(-normalized));
    shape.end = end;
    if degrees < 0.0 {
        std::mem::swap(&mut shape.start, &mut shape.end);
    }
}

pub(super) fn polygon_points(polygon: &Epolygon, close: bool) -> Vec<V2> {
    let mut chain = ShapeLineChain::new();
    let mut prev_pt = V2::ZERO;
    let mut prev_curve: Option<f64> = None;
    let mut first_pt = None;
    for vertex in &polygon.vertices {
        let pt = V2::new(vertex.x.to_sch_units(), -vertex.y.to_sch_units());
        first_pt.get_or_insert(pt);
        match prev_curve {
            Some(curve) => {
                let mut arc = ShapeArc::default();
                arc.construct_from_start_end_angle(prev_pt, pt, EdaAngle::degrees(-curve), 0.0);
                chain.append_arc_with_error(&arc, ARC_ACCURACY);
            }
            None => chain.append(pt, true),
        }
        prev_pt = pt;
        prev_curve = vertex.curve;
    }
    if close && let Some(first) = first_pt {
        chain.append(first, true);
    }
    chain.cpoints().to_vec()
}

pub(super) fn load_frame(frame: &Eframe) -> (Vec<Shape>, Vec<Text>) {
    let mut x_min = frame.x1.to_sch_units();
    let mut x_max = frame.x2.to_sch_units();
    let mut y_min = -frame.y1.to_sch_units();
    let mut y_max = -frame.y2.to_sch_units();
    if x_min > x_max {
        std::mem::swap(&mut x_min, &mut x_max);
    }
    if y_min > y_max {
        std::mem::swap(&mut y_min, &mut y_max);
    }
    let poly = |points: &[V2]| {
        let mut shape = Shape::new(ShapeKind::Poly, Kiid::random());
        shape.points = points.to_vec();
        shape
    };
    let legend = |text: char, pos: V2| {
        let mut legend = Text::new(Kiid::random());
        legend.text.pos = pos;
        legend.text.h_align = HAlign::Center;
        legend.text.v_align = VAlign::Center;
        legend.text.text = text.to_string();
        legend.text.set_text_size(V2::new(mils_to_iu(90.0), mils_to_iu(100.0)), true);
        legend
    };
    let m150 = mils_to_iu(150.0);
    let m75 = mils_to_iu(75.0);
    let mut shapes = vec![poly(&[
        V2::new(x_min, y_min),
        V2::new(x_max, y_min),
        V2::new(x_max, y_max),
        V2::new(x_min, y_max),
        V2::new(x_min, y_min),
    ])];
    let mut texts = Vec::new();
    let rows = |shapes: &mut Vec<Shape>, texts: &mut Vec<Text>, x1: i32, x2: i32, legend_x: i32| {
        let row_spacing = f64::from(y_max - y_min) / f64::from(frame.rows);
        let mut legend_y = f64::from(y_min) + row_spacing / 2.0;
        for i in 1..frame.rows {
            let new_y = crate::sch::format::ki_round(f64::from(y_min) + row_spacing * f64::from(i));
            shapes.push(poly(&[V2::new(x1, new_y), V2::new(x2, new_y)]));
        }
        let mut legend_char = b'A';
        for _ in 0..frame.rows {
            texts.push(legend(legend_char as char, V2::new(legend_x, crate::sch::format::ki_round(legend_y))));
            legend_char = legend_char.wrapping_add(1);
            legend_y += row_spacing;
        }
    };
    let columns = |shapes: &mut Vec<Shape>, texts: &mut Vec<Text>, y1: i32, y2: i32, legend_y: i32| {
        let column_spacing = f64::from(x_max - x_min) / f64::from(frame.columns);
        let mut legend_x = f64::from(x_min) + column_spacing / 2.0;
        for i in 1..frame.columns {
            let new_x = crate::sch::format::ki_round(f64::from(x_min) + column_spacing * f64::from(i));
            shapes.push(poly(&[V2::new(new_x, y1), V2::new(new_x, y2)]));
        }
        let mut legend_char = b'1';
        for _ in 0..frame.columns {
            texts.push(legend(legend_char as char, V2::new(crate::sch::format::ki_round(legend_x), legend_y)));
            legend_char = legend_char.wrapping_add(1);
            legend_x += column_spacing;
        }
    };
    if frame.border_left != Some(false) {
        shapes.push(poly(&[V2::new(x_min + m150, y_min + m150), V2::new(x_min + m150, y_max - m150)]));
        rows(&mut shapes, &mut texts, x_min, x_min + m150, x_min + m75);
    }
    if frame.border_right != Some(false) {
        shapes.push(poly(&[V2::new(x_max - m150, y_min + m150), V2::new(x_max - m150, y_max - m150)]));
        rows(&mut shapes, &mut texts, x_max - m150, x_max, x_max - m75);
    }
    if frame.border_top != Some(false) {
        shapes.push(poly(&[V2::new(x_max - m150, y_min + m150), V2::new(x_min + m150, y_min + m150)]));
        columns(&mut shapes, &mut texts, y_min, y_min + m150, y_min + m75);
    }
    if frame.border_bottom != Some(false) {
        shapes.push(poly(&[V2::new(x_max - m150, y_max - m150), V2::new(x_min + m150, y_max - m150)]));
        columns(&mut shapes, &mut texts, y_max - m150, y_max, y_max - m75);
    }
    (shapes, texts)
}

pub(super) fn last_symbol_field_position(part: &LibSymbol) -> V2 {
    let fields = part.ordered_fields();
    let Some(first) = fields.first() else { return V2::ZERO };
    let mut retv = first.text.pos;
    for field in &fields[1..] {
        retv.x = retv.x.max(field.text.pos.x);
        retv.y = retv.y.max(field.text.pos.y);
    }
    retv
}

fn find_field_case_insensitive<'a>(symbol: &'a mut LibSymbol, name: &str) -> Option<&'a mut Field> {
    let lower = name.to_lowercase();
    symbol.fields.iter_mut().find(|field| field.display_name().to_lowercase() == lower)
}

fn load_symbol_circle(circle: &Ecircle, gate: i32) -> Shape {
    let mut shape = Shape::new(ShapeKind::Circle, Kiid::random());
    let center = V2::new(circle.x.to_sch_units(), -circle.y.to_sch_units());
    shape.start = center;
    shape.end = V2::new(center.x + circle.radius.to_sch_units(), center.y);
    if circle.width.to_sch_units() == 0 {
        shape.stroke = filled_stroke(-1);
        shape.fill.kind = FillType::Outline;
    } else {
        shape.stroke = filled_stroke(circle.width.to_sch_units());
    }
    shape.unit = gate;
    shape
}

pub(super) fn rotated_rectangle(rectangle: &Erect) -> Shape {
    let mut shape = Shape::new(ShapeKind::Rectangle, Kiid::random());
    shape.start = V2::new(rectangle.x1.to_sch_units(), -rectangle.y1.to_sch_units());
    shape.end = V2::new(rectangle.x2.to_sch_units(), -rectangle.y2.to_sch_units());
    if let Some(rot) = rectangle.rot {
        let centre = |a: i32, b: i32| a.min(b) + (a.max(b) - a.min(b)) / 2;
        let center = V2::new(centre(shape.start.x, shape.end.x), centre(shape.start.y, shape.end.y));
        rotate_point_around(&mut shape.start, center, EdaAngle::degrees(rot.degrees));
        rotate_point_around(&mut shape.end, center, EdaAngle::degrees(rot.degrees));
    }
    shape.fill.kind = FillType::Outline;
    shape
}

fn load_symbol_rectangle(rectangle: &Erect, gate: i32) -> Shape {
    let mut shape = rotated_rectangle(rectangle);
    shape.unit = gate;
    shape.stroke = filled_stroke(-1);
    shape
}

fn load_symbol_wire(wire: &Ewire, gate: i32) -> Result<Option<Shape>> {
    let mut begin = V2::new(wire.x1.to_sch_units(), -wire.y1.to_sch_units());
    let end = V2::new(wire.x2.to_sch_units(), -wire.y2.to_sch_units());
    if begin == end {
        return Ok(None);
    }
    let width = wire.width.to_sch_units();
    let Some(curve) = wire.curve else {
        let mut poly = Shape::new(ShapeKind::Poly, Kiid::random());
        poly.points = vec![begin, end];
        poly.unit = gate;
        poly.stroke = filled_stroke(width);
        return Ok(Some(poly));
    };
    let mut arc = Shape::new(ShapeKind::Arc, Kiid::random());
    let center = arc_center(begin, end, curve)?;
    let dx = center.x.wrapping_sub(begin.x);
    let dy = center.y.wrapping_sub(begin.y);
    let radius = f64::from(dx.wrapping_mul(dx).wrapping_add(dy.wrapping_mul(dy))).sqrt();
    if wire.cap == Some(WIRE_CAP_FLAT) && f64::from(width) >= 2.0 * radius {
        let factor = f64::from(width) / radius;
        let vector = (f64::from(begin.x - center.x) * factor, f64::from(begin.y - center.y) * factor);
        let to_int = |value: f64| value.clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32;
        begin = V2::new(to_int(f64::from(center.x) + vector.0), to_int(f64::from(center.y) + vector.1));
        arc.stroke = filled_stroke(1);
        arc.fill.kind = FillType::Outline;
    } else {
        arc.stroke = filled_stroke(width);
    }
    arc.arc_center = center;
    arc.start = begin;
    set_arc_angle_and_end(&mut arc, -curve);
    arc.unit = gate;
    Ok(Some(arc))
}

fn load_symbol_polyline(polygon: &Epolygon, gate: i32) -> Shape {
    let mut poly = Shape::new(ShapeKind::Poly, Kiid::random());
    poly.points = polygon_points(polygon, true);
    poly.stroke = filled_stroke(polygon.width.to_sch_units());
    poly.fill.kind = FillType::Outline;
    poly.unit = gate;
    poly
}

fn load_pin(epin: &Epin, gate: i32) -> Pin {
    let mut pin = Pin::new();
    pin.position = V2::new(epin.x.to_sch_units(), -epin.y.to_sch_units());
    pin.set_name(extract_net_name(&epin.name));
    pin.unit = gate;
    pin.orientation = match epin.rot.map_or(0, |rot| rot.degrees as i32) {
        90 => PinOrientation::Up,
        180 => PinOrientation::Left,
        270 => PinOrientation::Down,
        _ => PinOrientation::Right,
    };
    pin.length = mils_to_iu(300.0);
    match epin.length.as_deref() {
        Some("short") => pin.length = mils_to_iu(100.0),
        Some("middle") => pin.length = mils_to_iu(200.0),
        Some("long") => pin.length = mils_to_iu(300.0),
        Some("point") => pin.length = 0,
        _ => {}
    }
    pin.number_text_size = mils_to_iu(60.0);
    pin.name_text_size = mils_to_iu(60.0);
    match epin.visible.as_deref() {
        Some("off") => {
            pin.name_text_size = 0;
            pin.number_text_size = 0;
        }
        Some("pad") => pin.name_text_size = 0,
        Some("pin") => pin.number_text_size = 0,
        _ => {}
    }
    match epin.function.as_deref() {
        Some("dot") => pin.shape = PinShape::Inverted,
        Some("clk") => pin.shape = PinShape::Clock,
        Some("dotclk") => pin.shape = PinShape::InvertedClock,
        _ => {}
    }
    pin
}

fn load_symbol_text(etext: &Etext, gate: i32) -> Text {
    let mut text = Text::new(Kiid::random());
    text.unit = gate;
    text.text.pos = V2::new(etext.x.to_sch_units(), -etext.y.to_sch_units());
    let adjusted = adjusted_text(&etext.text);
    text.text.text = if adjusted.is_empty() { "~".to_string() } else { adjusted };
    load_text_attributes(&mut text.text, etext);
    text
}

fn load_symbol(esymbol: &Esymbol, symbol: &mut LibSymbol, device: &Edevice, gate: i32, gate_name: &str) -> Result<bool> {
    let mut show_ref_des = false;
    let mut show_value = false;
    let mut is_power = false;
    let mut pin_count = 0;
    for circle in &esymbol.circles {
        symbol.items.push(LibItem::Shape(load_symbol_circle(circle, gate)));
    }
    for epin in &esymbol.pins {
        let mut pin = load_pin(epin, gate);
        pin_count += 1;
        pin.kind = PinType::Bidi;
        if let Some(direction) = &epin.direction {
            let direction = direction.to_lowercase();
            if let Some((name, kind)) = PIN_DIRECTIONS.iter().find(|(name, _)| *name == direction) {
                pin.kind = *kind;
                if *name == "sup" {
                    is_power = true;
                }
            }
        }
        if !device.connects.is_empty() {
            if let Some(connect) = device.connects.iter().find(|c| c.gate == gate_name && epin.name == c.pin) {
                let pads: Vec<&str> = connect.pad.split(' ').collect();
                pin.unit = gate;
                pin.set_name(&super::parser::escape_name(&pin.name));
                if pads.len() > 1 {
                    pin.number_text_size = 0;
                }
                for pad in pads {
                    let mut copy = pin.clone();
                    copy.set_number(pad);
                    symbol.items.push(LibItem::Pin(copy));
                }
            }
        } else {
            pin.unit = gate;
            pin.set_number(&pin_count.to_string());
            symbol.items.push(LibItem::Pin(pin));
        }
    }
    for polygon in &esymbol.polygons {
        symbol.items.push(LibItem::Shape(load_symbol_polyline(polygon, gate)));
    }
    for rectangle in &esymbol.rectangles {
        symbol.items.push(LibItem::Shape(load_symbol_rectangle(rectangle, gate)));
    }
    for etext in &esymbol.texts {
        let text = load_symbol_text(etext, gate);
        if text.text.text == "${REFERENCE}" {
            load_field_attributes(symbol.field_mut(FieldId::Reference).expect("a mandatory field"), &text.text);
            show_ref_des = etext.text == ">NAME";
        } else if text.text.text == "${VALUE}" {
            load_field_attributes(symbol.field_mut(FieldId::Value).expect("a mandatory field"), &text.text);
            show_value = etext.text == ">VALUE";
        } else if let Some(field_name) = etext.text.strip_prefix('>') {
            if !field_name.is_empty() {
                let mut field = Field::new(FieldId::User, field_name, symbol.next_field_ordinal());
                load_field_attributes(&mut field, &text.text);
                field.text.visible = false;
                symbol.fields.push(field);
            }
        } else {
            symbol.items.push(LibItem::Text(text));
        }
    }
    for wire in &esymbol.wires {
        if let Some(shape) = load_symbol_wire(wire, gate)? {
            symbol.items.push(LibItem::Shape(shape));
        }
    }
    for frame in &esymbol.frames {
        let (shapes, texts) = load_frame(frame);
        for mut shape in shapes {
            shape.unit = gate;
            symbol.items.push(LibItem::Shape(shape));
        }
        for mut text in texts {
            text.unit = gate;
            symbol.items.push(LibItem::Text(text));
        }
    }
    symbol.field_mut(FieldId::Reference).expect("a mandatory field").text.visible = show_ref_des;
    symbol.field_mut(FieldId::Value).expect("a mandatory field").text.visible = show_value;
    symbol.sort_items();
    Ok(pin_count == 1 && is_power)
}

#[derive(Debug, Clone, Default)]
pub struct SymbolCache {
    pub symbols: BTreeMap<String, LibSymbol>,
}

impl SymbolCache {
    pub fn load_symbol(&self, name: &str) -> Option<&LibSymbol> {
        self.symbols.get(name)
    }

    fn save_symbol(&mut self, symbol: LibSymbol) {
        self.symbols.insert(symbol.name.clone(), symbol);
    }
}

pub(super) struct LibraryContext<'a> {
    pub footprint_lib_name: &'a str,
    pub cache: Option<&'a mut SymbolCache>,
    pub user_value: &'a mut HashMap<String, bool>,
    pub reports: &'a mut Vec<String>,
}

pub(super) fn load_library(library: &Elibrary, eagle_library: &mut EagleLibrary, mut context: LibraryContext) -> Result<()> {
    for edeviceset in library.devicesets.values() {
        let prefix = edeviceset.prefix.clone().unwrap_or_default();
        let device_set_descr = edeviceset.description.as_ref().map(|d| convert_description(&unescape_html(&d.text))).unwrap_or_default();
        for edevice in edeviceset.devices.values() {
            let mut derived_symbols: Vec<LibSymbol> = Vec::new();
            let symbol_name = escape_string(&format!("{}{}", edeviceset.name, edevice.name).replace('*', ""), EscapeContext::LibId);
            if let Some(package) = &edevice.package {
                eagle_library.package.insert(symbol_name.clone(), package.clone());
            }
            let mut lib_symbol = LibSymbol::new(&symbol_name);
            let gate_count = edeviceset.gates.len() as i32;
            if gate_count >= 1 {
                lib_symbol.set_unit_count(gate_count, true);
            }
            lib_symbol.units_locked = true;
            {
                let reference = lib_symbol.field_mut(FieldId::Reference).expect("a mandatory field");
                if prefix.is_empty() {
                    reference.text.visible = false;
                } else {
                    reference.set_text(&if edevice.package.is_some() { prefix.clone() } else { format!("#{prefix}") });
                }
            }
            lib_symbol.field_mut(FieldId::Value).expect("a mandatory field").text.visible = true;
            let mut gate_index = 1;
            let mut is_power = false;
            for egate in edeviceset.gates.values() {
                let Some(esymbol) = library.symbols.get(&egate.symbol) else {
                    context.reports.push(format!("Eagle symbol '{}' not found in library '{}'.", egate.symbol, library.get_name()));
                    continue;
                };
                let gate_map_name = format!("{}_{}_{}", edeviceset.name, edevice.name, egate.name);
                eagle_library.gate_to_unit.insert(gate_map_name, gate_index);
                is_power = load_symbol(esymbol, &mut lib_symbol, edevice, gate_index, &egate.name)?;
                gate_index += 1;
            }
            let fields: Vec<Field> = lib_symbol.ordered_fields().into_iter().cloned().collect();
            for technology in edevice.technologies.values() {
                let mut derived: Option<LibSymbol> = None;
                let mut next_field_position = last_symbol_field_position(&lib_symbol);
                if !technology.name.is_empty() {
                    let mut symbol = LibSymbol::new(&format!("{symbol_name}{}", technology.name));
                    symbol.is_derived = true;
                    symbol.parent_name = lib_symbol.name.clone();
                    for parent_field in &fields {
                        let name = parent_field.display_name();
                        if let Some(child) = symbol.fields.iter_mut().find(|f| f.display_name() == name) {
                            set_attributes(&mut child.text, &parent_field.text, true);
                        }
                    }
                    derived = Some(symbol);
                }
                for attr in &technology.attributes {
                    let Some(value) = &attr.value else { continue };
                    let target = derived.as_mut().unwrap_or(&mut lib_symbol);
                    if let Some(field) = find_field_case_insensitive(target, &attr.name) {
                        field.set_text(value);
                        continue;
                    }
                    let ordinal = target.next_field_ordinal();
                    let mut new_field = Field::new(FieldId::User, &attr.name, ordinal);
                    if derived.is_some() {
                        let lower = attr.name.to_lowercase();
                        if let Some(parent_field) = lib_symbol.fields.iter().find(|f| f.display_name().to_lowercase() == lower) {
                            set_attributes(&mut new_field.text, &parent_field.text, true);
                        }
                    }
                    next_field_position.y += new_field.text.size.y + mils_to_iu(10.0);
                    new_field.set_text(value);
                    new_field.text.visible = false;
                    new_field.text.pos = next_field_position;
                    derived.as_mut().unwrap_or(&mut lib_symbol).fields.push(new_field);
                }
                if let Some(symbol) = derived {
                    derived_symbols.push(symbol);
                }
            }
            if gate_count == 1 && is_power {
                lib_symbol.power = crate::sch::lib_symbol::PowerKind::Global;
            }
            if edevice.package.is_some() {
                let package_string = format!("{}:{}", context.footprint_lib_name, eagle_library.package[&symbol_name]);
                lib_symbol.field_mut(FieldId::Footprint).expect("a mandatory field").set_text(&package_string);
            }
            let mut lib_name = lib_symbol.name.clone();
            lib_symbol.field_mut(FieldId::Description).expect("a mandatory field").set_text(&device_set_descr);
            if let Some(cache) = context.cache.as_deref_mut() {
                if cache.load_symbol(&lib_name).is_some() {
                    lib_name = escape_string(&format!("{}_{lib_name}", eagle_library.name), EscapeContext::LibId);
                    rename(&mut lib_symbol, &lib_name);
                }
                cache.save_symbol(lib_symbol.clone());
                for symbol in &mut derived_symbols {
                    if cache.load_symbol(&symbol.name).is_some() {
                        let name = escape_string(&format!("{}_{}", eagle_library.name, symbol.name), EscapeContext::LibId);
                        rename(symbol, &name);
                    }
                    let mut copy = symbol.clone();
                    copy.parent_name = lib_symbol.name.clone();
                    cache.save_symbol(copy);
                }
            }
            eagle_library.kicad_symbols.insert(lib_name.clone(), lib_symbol);
            context.user_value.entry(lib_name).or_insert(edeviceset.uservalue == Some(true));
            for symbol in derived_symbols {
                context.user_value.entry(symbol.name.clone()).or_insert(edeviceset.uservalue == Some(true));
                eagle_library.kicad_symbols.insert(symbol.name.clone(), symbol);
            }
        }
    }
    Ok(())
}

fn rename(symbol: &mut LibSymbol, name: &str) {
    symbol.name = name.to_string();
    symbol.lib_id.item_name = name.to_string();
}
