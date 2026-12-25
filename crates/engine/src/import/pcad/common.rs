// Port of KiCad 10.0.8 pcbnew/pcb_io/pcad/pcad2kicad_common.cpp, with the parts of wxString (Trim, ToLong, ToCDouble)
// that it uses.

use crate::geom::V2;
use crate::pcb::text::{EdaText, HAlign, VAlign};
use crate::pcb::trigo::{rotate_point, EdaAngle, ANGLE_0};
use crate::pcb::units::{ki_round, IU_PER_MILS, IU_PER_MM};

use super::xnode::{XDoc, ROOT_NAME};

const TEXT_WIDTH_TO_SIZE_AVERAGE: f64 = 0.5;
const STROKE_HEIGHT_TO_SIZE: f64 = 0.656;
const STROKE_WIDTH_TO_SIZE: f64 = 0.69;
const TRUETYPE_HEIGHT_TO_SIZE: f64 = 0.585;
const TRUETYPE_WIDTH_TO_SIZE: f64 = 0.585;
const TRUETYPE_THICK_PER_HEIGHT: f64 = 0.073;
const TRUETYPE_BOLD_THICK_MUL: f64 = 1.6;
const TRUETYPE_BOLD_MIN_WEIGHT: i64 = 700;

pub const PCB: &str = "PCB";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextJustify {
    LowerLeft,
    LowerCenter,
    LowerRight,
    UpperLeft,
    UpperCenter,
    UpperRight,
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone)]
pub struct TextValue {
    pub text: String,
    pub text_position_x: i32,
    pub text_position_y: i32,
    pub text_height: i32,
    pub textstroke_width: i32,
    pub text_rotation: EdaAngle,
    pub text_is_visible: bool,
    pub mirror: bool,
    pub corrected_position_x: i32,
    pub corrected_position_y: i32,
    pub justify: TextJustify,
    pub is_bold: bool,
    pub is_italic: bool,
    pub is_true_type: bool,
}

impl Default for TextValue {
    fn default() -> TextValue {
        TextValue {
            text: String::new(),
            text_position_x: 0,
            text_position_y: 0,
            text_height: 0,
            textstroke_width: 0,
            text_rotation: ANGLE_0,
            text_is_visible: false,
            mirror: false,
            corrected_position_x: 0,
            corrected_position_y: 0,
            justify: TextJustify::LowerLeft,
            is_bold: false,
            is_italic: false,
            is_true_type: false,
        }
    }
}

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0b' | '\x0c')
}

pub fn trim_left(text: &str) -> String {
    text.trim_start_matches(is_space).to_string()
}

pub fn trim(text: &str) -> String {
    text.trim_matches(is_space).to_string()
}

pub fn to_long(text: &str, value: &mut i64) -> bool {
    let rest = text.trim_start_matches(is_space);
    let (negative, digits) = match rest.as_bytes().first() {
        Some(b'-') => (true, &rest[1..]),
        Some(b'+') => (false, &rest[1..]),
        _ => (false, rest),
    };
    let count = digits.bytes().take_while(u8::is_ascii_digit).count();
    if count == 0 {
        return false;
    }
    let Ok(parsed) = digits[..count].parse::<i64>() else { return false };
    *value = if negative { -parsed } else { parsed };
    count == digits.len()
}

fn strtod(text: &str) -> Option<(f64, usize)> {
    let bytes = text.as_bytes();
    let mut at = text.len() - text.trim_start_matches(is_space).len();
    let start = at;
    if matches!(bytes.get(at), Some(b'-' | b'+')) {
        at += 1;
    }
    let negative = bytes.get(start) == Some(&b'-');
    let digits = |from: usize, hex: bool| bytes[from..].iter().take_while(|b| if hex { b.is_ascii_hexdigit() } else { b.is_ascii_digit() }).count();
    if bytes.get(at) == Some(&b'0') && matches!(bytes.get(at + 1), Some(b'x' | b'X')) {
        let int_end = at + 2 + digits(at + 2, true);
        let (mut end, mut frac_digits) = (int_end, 0);
        if bytes.get(end) == Some(&b'.') {
            frac_digits = digits(end + 1, true);
            end += 1 + frac_digits;
        }
        if end == at + 2 || (int_end == at + 2 && frac_digits == 0) {
            return Some((0.0, at + 1));
        }
        let mut value = 0.0;
        for b in bytes[at + 2..end].iter().filter(|b| **b != b'.') {
            value = value * 16.0 + f64::from((*b as char).to_digit(16).expect("hex digit"));
        }
        value /= 16f64.powi(frac_digits as i32);
        if matches!(bytes.get(end), Some(b'p' | b'P')) {
            let mut exp_at = end + 1;
            let exp_negative = bytes.get(exp_at) == Some(&b'-');
            if matches!(bytes.get(exp_at), Some(b'-' | b'+')) {
                exp_at += 1;
            }
            let exp_digits = digits(exp_at, false);
            if exp_digits > 0 {
                let exp: i32 = text[exp_at..exp_at + exp_digits].parse().unwrap_or(i32::MAX);
                value *= 2f64.powi(if exp_negative { -exp } else { exp });
                end = exp_at + exp_digits;
            }
        }
        return Some((if negative { -value } else { value }, end));
    }
    let int_digits = digits(at, false);
    let mut end = at + int_digits;
    let mut frac_digits = 0;
    if bytes.get(end) == Some(&b'.') {
        frac_digits = digits(end + 1, false);
        end += 1 + frac_digits;
    }
    if int_digits == 0 && frac_digits == 0 {
        return None;
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let mut exp_at = end + 1;
        if matches!(bytes.get(exp_at), Some(b'-' | b'+')) {
            exp_at += 1;
        }
        let exp_digits = digits(exp_at, false);
        if exp_digits > 0 {
            end = exp_at + exp_digits;
        }
    }
    let value = text[start..end].parse::<f64>().expect("a decimal number");
    Some((value, end))
}

pub fn to_c_double(text: &str, value: &mut f64) -> bool {
    match strtod(text) {
        Some((parsed, end)) => {
            *value = parsed;
            end == text.len()
        }
        None => false,
    }
}

pub fn find_pin_map(doc: &XDoc, node: usize) -> Option<usize> {
    doc.find(node, "attachedPattern").and_then(|pattern| doc.find(pattern, "padPinMap"))
}

fn str_to_double_precision_units(text: &str, axe: char, actual_conversion: &str) -> f64 {
    let mut ls: Vec<char> = trim(text).chars().collect();
    let mut i = 0.0;
    if let Some(&unit) = ls.last() {
        let numeric_end = |c: char| c == '.' || c == ',' || c.is_ascii_digit();
        while ls.last().is_some_and(|&c| !numeric_end(c)) {
            ls.pop();
        }
        let start = ls.iter().take_while(|&&c| !(c == '-' || c == '+' || numeric_end(c))).count();
        let number: String = ls[start..].iter().collect();
        to_c_double(&number, &mut i);
        if unit == 'm' {
            let iu = i * IU_PER_MM;
            i = f64::from((if iu < 0.0 { iu - 0.5 } else { iu + 0.5 }) as i32);
        } else {
            i *= IU_PER_MILS;
        }
    }
    if (actual_conversion == "PCB" || actual_conversion == "SCH") && axe == 'Y' { -i } else { i }
}

pub fn str_to_int_units(text: &str, axe: char, actual_conversion: &str) -> i32 {
    ki_round(str_to_double_precision_units(text, axe, actual_conversion))
}

pub fn get_and_cut_word_with_measure_units(text: &mut String, default_measurement_unit: &str) -> String {
    let mut rest: &str = text.trim_start_matches(is_space);
    let value_end = rest.find(' ').unwrap_or(rest.len());
    let mut result = rest[..value_end].to_string();
    rest = rest[value_end..].trim_start_matches(is_space);
    let unit_end = rest.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(rest.len());
    result.push_str(&rest[..unit_end]);
    *text = rest[unit_end..].to_string();
    if result.chars().last().is_some_and(|c| c == '.' || c == ',' || c.is_ascii_digit()) {
        result.push_str(default_measurement_unit);
    }
    result
}

pub fn str_to_int1_units(text: &str) -> i32 {
    let mut num = 0.0;
    to_c_double(text, &mut num);
    ki_round(num * 10.0)
}

pub fn tenths_angle(text: &str) -> EdaAngle {
    EdaAngle(f64::from(str_to_int1_units(text)) / 10.0)
}

pub fn validate_name(name: &str) -> String {
    name.replace(' ', "_")
}

pub fn validate_reference(reference: &str) -> String {
    if !reference.is_empty() && reference.chars().all(|c| c.is_ascii_digit()) { format!(".{reference}") } else { reference.to_string() }
}

pub fn set_width(text: &str, default_measurement_unit: &str, width: &mut i32, actual_conversion: &str) {
    let mut tmp = text.to_string();
    *width = str_to_int_units(&get_and_cut_word_with_measure_units(&mut tmp, default_measurement_unit), ' ', actual_conversion);
}

pub fn set_position(text: &str, default_measurement_unit: &str, x: &mut i32, y: &mut i32, actual_conversion: &str) {
    let mut tmp = text.to_string();
    *x = str_to_int_units(&get_and_cut_word_with_measure_units(&mut tmp, default_measurement_unit), 'X', actual_conversion);
    *y = str_to_int_units(&get_and_cut_word_with_measure_units(&mut tmp, default_measurement_unit), 'Y', actual_conversion);
}

pub fn set_double_precision_position(text: &str, default_measurement_unit: &str, actual_conversion: &str) -> (f64, f64) {
    let mut tmp = text.to_string();
    let x = str_to_double_precision_units(&get_and_cut_word_with_measure_units(&mut tmp, default_measurement_unit), 'X', actual_conversion);
    let y = str_to_double_precision_units(&get_and_cut_word_with_measure_units(&mut tmp, default_measurement_unit), 'Y', actual_conversion);
    (x, y)
}

pub fn get_justify_identificator(justify: &str) -> TextJustify {
    const NAMES: [(&str, TextJustify); 8] = [
        ("LowerCenter", TextJustify::LowerCenter),
        ("LowerRight", TextJustify::LowerRight),
        ("UpperLeft", TextJustify::UpperLeft),
        ("UpperCenter", TextJustify::UpperCenter),
        ("UpperRight", TextJustify::UpperRight),
        ("Left", TextJustify::Left),
        ("Center", TextJustify::Center),
        ("Right", TextJustify::Right),
    ];
    NAMES.iter().find(|(name, _)| justify.eq_ignore_ascii_case(name)).map_or(TextJustify::LowerLeft, |(_, id)| *id)
}

fn is_true(text: &str) -> bool {
    text.eq_ignore_ascii_case("True")
}

pub fn set_text_parameters(doc: &XDoc, node: usize, value: &mut TextValue, default_measurement_unit: &str, actual_conversion: &str) {
    if let Some(pt) = doc.find(node, "pt") {
        set_position(&doc.content(pt), default_measurement_unit, &mut value.text_position_x, &mut value.text_position_y, actual_conversion);
    }
    value.text_rotation = match doc.find(node, "rotation") {
        Some(rotation) => tenths_angle(&trim_left(&doc.content(rotation))),
        None => ANGLE_0,
    };
    value.text_is_visible = is_true(&find_node_get_content(doc, node, "isVisible"));
    value.justify = get_justify_identificator(&find_node_get_content(doc, node, "justify"));
    value.mirror = is_true(&find_node_get_content(doc, node, "isFlipped"));
    if let Some(style) = doc.find(node, "textStyleRef") {
        set_font_property(doc, style, value, default_measurement_unit, actual_conversion);
    }
}

pub fn set_font_property(doc: &XDoc, node: usize, value: &mut TextValue, default_measurement_unit: &str, actual_conversion: &str) {
    let mut name = String::new();
    doc.attribute(node, &mut name);
    let mut at = Some(node);
    while let Some(index) = at.filter(|&index| doc.name(index) != ROOT_NAME) {
        at = doc.parent(index);
    }
    let Some(root) = at else { panic!("a P-CAD node lies under the root") };
    let mut style = doc.find(root, "library").and_then(|library| doc.find(library, "textStyleDef"));
    let mut prop_value = String::new();
    while let Some(index) = style {
        doc.attribute(index, &mut prop_value);
        if trim(&prop_value) == name {
            break;
        }
        style = doc.next(index);
    }
    let Some(style) = style else { return };
    value.is_true_type = is_true(&find_node_get_content(doc, style, "textStyleDisplayTType"));
    let mut font = doc.find(style, "font");
    let font_type = font.map(|font| find_node_get_content(doc, font, "fontType")).unwrap_or_default();
    if (value.is_true_type && !font_type.eq_ignore_ascii_case("TrueType")) || (!value.is_true_type && !font_type.eq_ignore_ascii_case("Stroke")) {
        font = font.and_then(|font| doc.next(font));
    }
    let Some(font) = font else { return };
    if value.is_true_type {
        value.is_italic = is_true(&find_node_get_content(doc, font, "fontItalic"));
        let weight = find_node_get_content(doc, font, "fontWeight");
        if !weight.is_empty() {
            let mut font_weight = 0;
            to_long(&weight, &mut font_weight);
            value.is_bold = font_weight >= TRUETYPE_BOLD_MIN_WEIGHT;
        }
    }
    if let Some(height) = doc.find(font, "fontHeight") {
        set_width(&doc.content(height), default_measurement_unit, &mut value.text_height, actual_conversion);
    }
    if value.is_true_type {
        value.textstroke_width = (TRUETYPE_THICK_PER_HEIGHT * f64::from(value.text_height)) as i32;
        if value.is_bold {
            value.textstroke_width = (f64::from(value.textstroke_width) * TRUETYPE_BOLD_THICK_MUL) as i32;
        }
    } else if let Some(stroke) = doc.find(font, "strokeWidth") {
        set_width(&doc.content(stroke), default_measurement_unit, &mut value.textstroke_width, actual_conversion);
    }
}

pub fn set_text_justify(text: &mut EdaText, justify: TextJustify) {
    use TextJustify::*;
    text.v_align = match justify {
        LowerLeft | LowerCenter | LowerRight => VAlign::Bottom,
        UpperLeft | UpperCenter | UpperRight => VAlign::Top,
        Left | Center | Right => VAlign::Center,
    };
    text.h_align = match justify {
        LowerLeft | UpperLeft | Left => HAlign::Left,
        LowerCenter | UpperCenter | Center => HAlign::Center,
        LowerRight | UpperRight | Right => HAlign::Right,
    };
}

fn calculate_text_length_size(value: &TextValue) -> i32 {
    ki_round(value.text.encode_utf16().count() as f64 * f64::from(value.text_height) * TEXT_WIDTH_TO_SIZE_AVERAGE)
}

pub fn correct_text_position(value: &mut TextValue) {
    use TextJustify::*;
    let cm = if value.mirror { -1 } else { 1 };
    let cl = ki_round(f64::from(calculate_text_length_size(value)) / 2.0);
    let ch = ki_round(f64::from(value.text_height) / 2.0);
    let mut pos = V2::default();
    match value.justify {
        LowerLeft | Left | UpperLeft => pos.x += cl * cm,
        LowerRight | Right | UpperRight => pos.x -= cl * cm,
        _ => {}
    }
    match value.justify {
        LowerLeft | LowerCenter | LowerRight => pos.y -= ch,
        UpperLeft | UpperCenter | UpperRight => pos.y += ch,
        _ => {}
    }
    let pos = rotate_point(pos, value.text_rotation);
    value.corrected_position_x = value.text_position_x + pos.x;
    value.corrected_position_y = value.text_position_y + pos.y;
}

pub fn set_text_size_from_stroke_font_height(text: &mut EdaText, height: i32) {
    let height = f64::from(height);
    text.set_text_size(V2 { x: ki_round(height * STROKE_WIDTH_TO_SIZE), y: ki_round(height * STROKE_HEIGHT_TO_SIZE) });
}

pub fn set_text_size_from_true_type_font_height(text: &mut EdaText, height: i32) {
    let height = f64::from(height);
    text.set_text_size(V2 { x: ki_round(height * TRUETYPE_WIDTH_TO_SIZE), y: ki_round(height * TRUETYPE_HEIGHT_TO_SIZE) });
}

pub fn set_text_size(text: &mut EdaText, value: &TextValue) {
    if value.is_true_type {
        set_text_size_from_true_type_font_height(text, value.text_height);
    } else {
        set_text_size_from_stroke_font_height(text, value.text_height);
    }
}

pub fn find_node_get_content(doc: &XDoc, node: usize, tag: &str) -> String {
    doc.find(node, tag).map(|found| trim(&doc.content(found))).unwrap_or_default()
}
