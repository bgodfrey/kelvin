// Port of KiCad 10.0.8 eeschema/sch_io/easyedapro/sch_easyedapro_parser.cpp: the helpers and ParseSymbol.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::geom::vector2d::V2D;
use crate::geom::V2;
use crate::import::easyeda::sch_parser::scale_size;
use crate::import::easyeda::IoError;
use crate::import::easyeda::common::unescape_html;
use crate::kiid::Kiid;
use crate::sch::common::{Color, EdaText, HAlign, LineStyle, Stroke, VAlign, KICAD_FONT_NAME};
use crate::sch::field::{Field, FieldId};
use crate::sch::format::mils_to_iu;
use crate::sch::lib_symbol::{LibItem, LibSymbol, Pin, PinOrientation, PinType, PowerKind};
use crate::sch::shape::{Shape, ShapeKind};
use crate::sch::symbol::{SYM_MIRROR_X, SYM_MIRROR_Y, SYM_ORIENT_0, SYM_ORIENT_180, SYM_ORIENT_270, SYM_ORIENT_90};
use crate::sch::text::Text;

use super::json::{at, double, int, string_at};
use super::pcb_parser::FontLog;
use super::sch_records::{symbol_type_of_head, SchAttr, SymPin, SYMBOL_TYPE_NETPORT, SYMBOL_TYPE_POWER_PORT};

pub const ATTRIBUTES_WHITELIST: [&str; 11] = [
    "Value",
    "Datasheet",
    "Manufacturer Part",
    "Manufacturer",
    "BOM_Manufacturer Part",
    "BOM_Manufacturer",
    "Supplier Part",
    "Supplier",
    "BOM_Supplier Part",
    "BOM_Supplier",
    "LCSC Part Name",
];

#[derive(Debug, Clone)]
pub struct PinInfo {
    pub id: String,
    pub number: String,
}

#[derive(Debug, Clone)]
pub struct SymInfo {
    pub symbol_type: i32,
    pub pins: Vec<PinInfo>,
    pub lib_symbol: LibSymbol,
    pub part_units: BTreeMap<String, i32>,
}

pub type Styles = BTreeMap<String, Value>;

#[derive(Default)]
pub struct SchParser {
    pub fonts: FontLog,
}

pub fn scale_pos(x: f64, y: f64) -> V2D {
    V2D::new(scale_size(x), -scale_size(y))
}

pub fn to_v2(value: V2D) -> V2 {
    V2::new(value.x as i32, value.y as i32)
}

pub fn convert_stroke_style(style: i32) -> LineStyle {
    match style {
        0 => LineStyle::Solid,
        1 => LineStyle::Dash,
        2 => LineStyle::Dot,
        3 => LineStyle::DashDot,
        _ => LineStyle::Default,
    }
}

fn color_from_string(text: &str) -> Color {
    let trimmed = text.trim();
    if trimmed.chars().count() < 7 || !trimmed.starts_with('#') {
        return Color::UNSPECIFIED;
    }
    let digits: String = trimmed[1..].chars().take_while(char::is_ascii_hexdigit).collect();
    let Ok(value) = u64::from_str_radix(&digits, 16) else { return Color::UNSPECIFIED };
    let channel = |shift: u32| ((value >> shift) & 0xFF) as f64 / 255.0;
    if trimmed.chars().count() >= 9 {
        Color { r: channel(24), g: channel(16), b: channel(8), a: channel(0) }
    } else {
        Color { r: channel(16), g: channel(8), b: channel(0), a: 1.0 }
    }
}

fn font_name_of(name: &str) -> String {
    if name.is_empty() || name.starts_with(KICAD_FONT_NAME) { KICAD_FONT_NAME.to_string() } else { name.to_string() }
}

pub fn replace_celsius(text: &str) -> String {
    text.replace('\u{2103}', "\u{00B0}C")
}

pub fn resolve_field_variables(input: &str, device_attributes: &BTreeMap<String, String>) -> String {
    let mut input_text = input.to_string();
    loop {
        if !input_text.starts_with("={") {
            return input_text;
        }
        let chars: Vec<char> = input_text.chars().collect();
        let mut resolved = String::new();
        let mut variable_count = 0;
        let mut i = 1;
        while i < chars.len() {
            let c = chars[i];
            i += 1;
            if c == '{' {
                let mut var_name = String::new();
                let mut end_found = false;
                while i < chars.len() {
                    let c = chars[i];
                    i += 1;
                    if c == '}' {
                        end_found = true;
                        break;
                    }
                    var_name.push(c);
                }
                if !end_found {
                    return input_text;
                }
                match device_attributes.get(&var_name) {
                    Some(value) => resolved.push_str(value),
                    None => resolved.push_str(&format!("{{{var_name}!}}")),
                }
                variable_count += 1;
            } else {
                resolved.push(c);
            }
        }
        input_text = resolved;
        if variable_count == 0 {
            return input_text;
        }
    }
}

impl SchParser {
    pub fn apply_font_style(&mut self, font_styles: &Styles, text: &mut EdaText, style_str: &str) -> Result<(), IoError> {
        let Some(style) = font_styles.get(style_str) else { return Ok(()) };
        let Value::Array(items) = style else { return Ok(()) };
        if items.len() < 12 {
            return Ok(());
        }
        if let Value::String(color) = at(style, 3)? {
            text.color = color_from_string(color);
        }
        if let Value::String(font) = at(style, 4)? && font != "Arial" && !font.eq_ignore_ascii_case("default") {
            self.fonts.get_font(font);
            text.font = font_name_of(font);
        }
        if at(style, 5)?.is_number() {
            let size = double(at(style, 5)?)? * 0.62;
            let scaled = scale_size(size) as i32;
            text.set_text_size(V2::new(scaled, scaled), true);
        }
        if at(style, 10)?.is_number() {
            let valign = int(at(style, 10)?)?;
            if !text.text.contains('\n') {
                match valign {
                    0 => text.v_align = VAlign::Top,
                    1 => text.v_align = VAlign::Center,
                    2 => text.v_align = VAlign::Bottom,
                    _ => {}
                }
            } else {
                text.v_align = VAlign::Top;
            }
        } else {
            text.v_align = VAlign::Bottom;
        }
        if at(style, 11)?.is_number() {
            match int(at(style, 11)?)? {
                0 => text.h_align = HAlign::Left,
                1 => text.h_align = HAlign::Center,
                2 => text.h_align = HAlign::Right,
                _ => {}
            }
        } else {
            text.h_align = HAlign::Left;
        }
        Ok(())
    }

    pub fn apply_line_style(line_styles: &Styles, stroke: &mut Stroke, style_str: &str) -> Result<(), IoError> {
        let Some(style) = line_styles.get(style_str) else { return Ok(()) };
        let Value::Array(items) = style else { return Ok(()) };
        if items.len() < 6 {
            return Ok(());
        }
        if let Value::String(color) = at(style, 2)? && color.starts_with('#') {
            stroke.color = color_from_string(color);
        }
        if at(style, 3)?.is_number() {
            stroke.style = convert_stroke_style(int(at(style, 3)?)?);
        }
        if at(style, 5)?.is_number() {
            stroke.width = scale_size(double(at(style, 5)?)?) as i32;
        }
        Ok(())
    }

    pub fn apply_attr_to_field(
        &mut self,
        font_styles: &Styles,
        field: &mut Field,
        attr: &SchAttr,
        device_attributes: &BTreeMap<String, String>,
        parent_orientation: Option<i32>,
    ) -> Result<(), IoError> {
        field.set_text(&resolve_field_variables(&attr.value, device_attributes));
        field.text.visible = attr.key_visible || attr.val_visible;
        field.show_name = attr.key_visible;
        if let Some(position) = attr.position {
            field.text.pos = to_v2(scale_pos(position.x, position.y));
        }
        let text = &mut field.text;
        self.apply_font_style(font_styles, text, &attr.font_style)?;
        let Some(orient) = parent_orientation else { return Ok(()) };
        let flip_both = |text: &mut EdaText| {
            text.v_align = text.v_align.flipped();
            text.h_align = text.h_align.flipped();
        };
        if orient == SYM_ORIENT_180 {
            flip_both(text);
        } else if orient == SYM_MIRROR_X + SYM_ORIENT_0 {
            text.v_align = text.v_align.flipped();
        } else if orient == SYM_MIRROR_Y + SYM_ORIENT_0 {
            text.h_align = text.h_align.flipped();
        } else if orient == SYM_ORIENT_90 {
            text.angle = 90.0;
            flip_both(text);
        }
        if orient == SYM_ORIENT_270 {
            text.angle = 90.0;
        } else if orient == SYM_MIRROR_X + SYM_ORIENT_90 {
            text.angle = 90.0;
            flip_both(text);
        } else if orient == SYM_MIRROR_X + SYM_ORIENT_270 {
            text.angle = 90.0;
            text.v_align = text.v_align.flipped();
        } else if orient == SYM_MIRROR_Y + SYM_ORIENT_90 {
            text.angle = 90.0;
            text.h_align = text.h_align.flipped();
        }
        if attr.rotation == 90.0 {
            text.angle = if text.angle == 0.0 { 90.0 } else { 0.0 };
            if orient == SYM_ORIENT_90 || orient == SYM_ORIENT_270 {
                flip_both(text);
            } else if orient == SYM_MIRROR_X + SYM_ORIENT_90 {
                text.v_align = text.v_align.flipped();
            }
        }
        Ok(())
    }

    pub fn parse_symbol(&mut self, lines: &[Value], device_attributes: &BTreeMap<String, String>) -> Result<SymInfo, IoError> {
        let mut symbol = LibSymbol::new("");
        let mut line_styles = Styles::new();
        let mut font_styles = Styles::new();
        let mut part_units: BTreeMap<String, i32> = BTreeMap::new();
        let mut unit_attributes: BTreeMap<i32, BTreeMap<String, SchAttr>> = BTreeMap::new();
        let mut unit_parented: BTreeMap<i32, BTreeMap<String, Vec<Value>>> = BTreeMap::new();
        let mut total_units = 0;

        for line in lines {
            match string_at(line, 0)?.as_str() {
                "LINESTYLE" => {
                    line_styles.insert(string_at(line, 1)?, line.clone());
                }
                "FONTSTYLE" => {
                    font_styles.insert(string_at(line, 1)?, line.clone());
                }
                "PART" => {
                    total_units += 1;
                    part_units.insert(string_at(line, 1)?, total_units);
                }
                _ => {}
            }
        }
        if total_units == 0 {
            total_units = 1;
        }
        symbol.set_unit_count(total_units, false);

        let mut symbol_type = 2;
        let mut current_unit = 1;
        for line in lines {
            let kind = string_at(line, 0)?;
            match kind.as_str() {
                "PART" => {
                    let id = string_at(line, 1)?;
                    current_unit = *part_units.get(&id).ok_or_else(|| IoError("invalid map<K, T> key".to_string()))?;
                }
                "RECT" => {
                    let start = V2D::new(double(at(line, 2)?)?, double(at(line, 3)?)?);
                    let end = V2D::new(double(at(line, 4)?)?, double(at(line, 5)?)?);
                    let style = string_at(line, 9)?;
                    let mut rect = Shape::new(ShapeKind::Rectangle, Kiid::NIL);
                    rect.start = to_v2(scale_pos(start.x, start.y));
                    rect.end = to_v2(scale_pos(end.x, end.y));
                    rect.unit = current_unit;
                    Self::apply_line_style(&line_styles, &mut rect.stroke, &style)?;
                    symbol.items.push(LibItem::Shape(rect));
                }
                "CIRCLE" => {
                    let center = V2D::new(double(at(line, 2)?)?, double(at(line, 3)?)?);
                    let radius = double(at(line, 4)?)?;
                    let style = string_at(line, 5)?;
                    let mut circle = Shape::new(ShapeKind::Circle, Kiid::NIL);
                    circle.start = to_v2(scale_pos(center.x, center.y));
                    circle.end = circle.start + V2::new(scale_size(radius) as i32, 0);
                    circle.unit = current_unit;
                    Self::apply_line_style(&line_styles, &mut circle.stroke, &style)?;
                    symbol.items.push(LibItem::Shape(circle));
                }
                "ARC" => {
                    let point = |index: usize| -> Result<V2, IoError> {
                        Ok(to_v2(scale_pos(double(at(line, index)?)?, double(at(line, index + 1)?)?)))
                    };
                    let (start, mid, end) = (point(2)?, point(4)?, point(6)?);
                    let style = string_at(line, 8)?;
                    let mut arc = Shape::new(ShapeKind::Arc, Kiid::NIL);
                    arc.set_arc_geometry(start, mid, end);
                    arc.unit = current_unit;
                    Self::apply_line_style(&line_styles, &mut arc.stroke, &style)?;
                    symbol.items.push(LibItem::Shape(arc));
                }
                "BEZIER" => {
                    let points = numbers(at(line, 2)?)?;
                    let style = string_at(line, 3)?;
                    let mut bezier = Shape::new(ShapeKind::Bezier, Kiid::NIL);
                    for i in (1..points.len()).step_by(2) {
                        let point = to_v2(scale_pos(points[i - 1], points[i]));
                        match i {
                            1 => bezier.start = point,
                            3 => bezier.bezier_c1 = point,
                            5 => bezier.bezier_c2 = point,
                            7 => bezier.end = point,
                            _ => {}
                        }
                    }
                    bezier.unit = current_unit;
                    Self::apply_line_style(&line_styles, &mut bezier.stroke, &style)?;
                    symbol.items.push(LibItem::Shape(bezier));
                }
                "POLY" => {
                    let points = numbers(at(line, 2)?)?;
                    let style = string_at(line, 4)?;
                    let mut poly = Shape::new(ShapeKind::Poly, Kiid::NIL);
                    for i in (1..points.len()).step_by(2) {
                        poly.points.push(to_v2(scale_pos(points[i - 1], points[i])));
                    }
                    poly.unit = current_unit;
                    Self::apply_line_style(&line_styles, &mut poly.stroke, &style)?;
                    symbol.items.push(LibItem::Shape(poly));
                }
                "TEXT" => {
                    let position = V2D::new(double(at(line, 2)?)?, double(at(line, 3)?)?);
                    let angle = if at(line, 4)?.is_number() { double(at(line, 4)?)? } else { 0.0 };
                    let text_str = string_at(line, 5)?;
                    let font_style = string_at(line, 6)?;
                    let mut text = Text::new(Kiid::NIL);
                    text.text.pos = to_v2(scale_pos(position.x, position.y));
                    text.text.text = unescape_html(&text_str);
                    text.text.h_align = HAlign::Left;
                    text.text.v_align = VAlign::Top;
                    text.text.angle = angle;
                    text.unit = current_unit;
                    self.apply_font_style(&font_styles, &mut text.text, &font_style)?;
                    symbol.items.push(LibItem::Text(text));
                }
                "OBJ" => super::sch_sheet::symbol_picture(line, &mut symbol)?,
                "HEAD" => symbol_type = symbol_type_of_head(line)?,
                "PIN" => {
                    let pin_id = string_at(line, 1)?;
                    unit_parented.entry(current_unit).or_default().entry(pin_id).or_default().push(line.clone());
                }
                "ATTR" => {
                    let parent_id = string_at(line, 2)?;
                    if parent_id.is_empty() {
                        let attr = SchAttr::from_json(line)?;
                        unit_attributes.entry(current_unit).or_default().entry(attr.key.clone()).or_insert(attr);
                    } else {
                        unit_parented.entry(current_unit).or_default().entry(parent_id).or_default().push(line.clone());
                    }
                }
                _ => {}
            }
        }

        let first_unit_attributes = unit_attributes.entry(1).or_default().clone();
        if symbol_type == SYMBOL_TYPE_POWER_PORT || symbol_type == SYMBOL_TYPE_NETPORT {
            symbol.power = PowerKind::Global;
            let reference = field_of(&mut symbol, FieldId::Reference);
            reference.set_text("#PWR");
            reference.text.visible = false;
            symbol.keywords = "power-flag".to_string();
            symbol.show_pin_names = false;
            symbol.show_pin_numbers = false;
            if let Some(attr) = first_unit_attributes.get("Global Net Name") {
                let mut value = field_of(&mut symbol, FieldId::Value).clone();
                self.apply_attr_to_field(&font_styles, &mut value, attr, &BTreeMap::new(), None)?;
                *field_of(&mut symbol, FieldId::Value) = value;
                if !attr.value.is_empty() {
                    let description = format!("Power symbol creates a global label with name '{}'", attr.value);
                    field_of(&mut symbol, FieldId::Description).set_text(&description);
                }
            }
        } else {
            if let Some(attr) = first_unit_attributes.get("Designator").filter(|attr| !attr.value.is_empty()) {
                let prefix = attr.value.strip_suffix('?').unwrap_or(&attr.value);
                field_of(&mut symbol, FieldId::Reference).set_text(prefix);
            }
            for name in ATTRIBUTES_WHITELIST {
                let Some(value) = device_attributes.get(name) else { continue };
                if value.is_empty() {
                    continue;
                }
                let index = match find_field(&symbol.fields, name) {
                    Some(index) => index,
                    None => {
                        let ordinal = symbol.next_field_ordinal();
                        symbol.fields.push(Field::new(FieldId::User, name, ordinal));
                        symbol.fields.len() - 1
                    }
                };
                let field = &mut symbol.fields[index];
                field.set_text(&replace_celsius(value));
                field.text.visible = false;
            }
        }

        let mut pins = Vec::new();
        for (unit_id, parented) in &unit_parented {
            for lines in parented.values() {
                let mut epin: Option<SymPin> = None;
                let mut pin_attributes: BTreeMap<String, SchAttr> = BTreeMap::new();
                for line in lines {
                    match string_at(line, 0)?.as_str() {
                        "ATTR" => {
                            let attr = SchAttr::from_json(line)?;
                            pin_attributes.entry(attr.key.clone()).or_insert(attr);
                        }
                        "PIN" => epin = Some(SymPin::from_json(line)?),
                        _ => {}
                    }
                }
                let Some(epin) = epin else { continue };
                let mut pin = Pin::new();
                pin.unit = *unit_id;
                pin.length = scale_size(epin.length) as i32;
                pin.position = to_v2(scale_pos(epin.position.x, epin.position.y));
                pin.orientation = match epin.rotation {
                    r if r == 90.0 => PinOrientation::Up,
                    r if r == 180.0 => PinOrientation::Left,
                    r if r == 270.0 => PinOrientation::Down,
                    _ => PinOrientation::Right,
                };
                if symbol_type == SYMBOL_TYPE_POWER_PORT {
                    pin.set_name(&symbol.name);
                } else if let Some(name_attr) = pin_attributes.get("Pin Name").or_else(|| pin_attributes.get("NAME")) {
                    pin.set_name(&name_attr.value);
                    if !name_attr.val_visible {
                        pin.name_text_size = mils_to_iu(1.0);
                    }
                }
                let mut number = String::new();
                if let Some(number_attr) = pin_attributes.get("Pin Number").or_else(|| pin_attributes.get("NUMBER")) {
                    pin.set_number(&number_attr.value);
                    number = number_attr.value.clone();
                    if !number_attr.val_visible {
                        pin.number_text_size = mils_to_iu(1.0);
                    }
                }
                if symbol_type == SYMBOL_TYPE_POWER_PORT {
                    pin.kind = PinType::PowerIn;
                } else if let Some(kind_attr) = pin_attributes.get("Pin Type") {
                    match kind_attr.value.as_str() {
                        "IN" => pin.kind = PinType::Input,
                        "OUT" => pin.kind = PinType::Output,
                        "BI" => pin.kind = PinType::Bidi,
                        _ => {}
                    }
                }
                if pin_attributes.contains_key("NO_CONNECT") {
                    pin.kind = PinType::Nc;
                }
                let number_len = pin.number.encode_utf16().count() as i64;
                if i64::from(pin.number_text_size) * number_len > i64::from(pin.length) {
                    pin.number_text_size = (pin.length as u64 / number_len as u64) as i32;
                }
                pins.push(PinInfo { id: epin.id.clone(), number });
                symbol.items.push(LibItem::Pin(pin));
            }
        }

        symbol.sort_items();
        Ok(SymInfo { symbol_type, pins, lib_symbol: symbol, part_units })
    }
}

fn numbers(json: &Value) -> Result<Vec<f64>, IoError> {
    let Value::Array(items) = json else { return Err(super::json::type_must_be("array", json)) };
    items.iter().map(double).collect()
}

pub fn field_of(symbol: &mut LibSymbol, id: FieldId) -> &mut Field {
    symbol.field_mut(id).expect("a library symbol has its mandatory fields")
}

pub fn find_field(fields: &[Field], name: &str) -> Option<usize> {
    fields.iter().position(|field| field.display_name().to_lowercase() == name.to_lowercase())
}
