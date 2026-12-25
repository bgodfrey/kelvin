// Port of KiCad 10.0.8 common/eda_units.cpp, include/units_provider.h (GetTypeFromUnits), and common/string_utils.cpp (WildCompareString, UIDouble2Str).

use std::f64::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EdaUnits {
    Inch,
    Mm,
    #[default]
    Unscaled,
    Degrees,
    Percent,
    Mils,
    Um,
    Cm,
    Fs,
    Ps,
    PsPerInch,
    PsPerCm,
    PsPerMm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdaDataType {
    Distance,
    Area,
    Volume,
    Unitless,
    Time,
    LengthDelay,
}

#[derive(Debug, Clone, Copy)]
pub struct IuScale {
    pub iu_per_mm: f64,
    pub iu_per_mils: f64,
    pub iu_per_ps: f64,
    pub iu_per_ps_per_mm: f64,
}

impl IuScale {
    pub const fn new(iu_per_mm: f64) -> IuScale {
        IuScale { iu_per_mm, iu_per_mils: iu_per_mm * 0.0254, iu_per_ps: 1e6, iu_per_ps_per_mm: 1e6 }
    }

    pub fn mm_to_iu(&self, mm: f64) -> i32 {
        (if mm < 0.0 { mm * self.iu_per_mm - 0.5 } else { mm * self.iu_per_mm + 0.5 }) as i32
    }

    pub fn mils_to_iu(&self, mils: i32) -> i32 {
        let x = f64::from(mils) * self.iu_per_mils;
        (if x < 0.0 { x - 0.5 } else { x + 0.5 }) as i32
    }
}

pub const PCB_IU_SCALE: IuScale = IuScale::new(1e6);
pub const SCH_IU_SCALE: IuScale = IuScale::new(1e4);

pub fn get_type_from_units(units: EdaUnits) -> EdaDataType {
    match units {
        EdaUnits::Inch | EdaUnits::Mm | EdaUnits::Um | EdaUnits::Cm | EdaUnits::Mils => EdaDataType::Distance,
        EdaUnits::Degrees | EdaUnits::Percent | EdaUnits::Unscaled => EdaDataType::Unitless,
        EdaUnits::Fs | EdaUnits::Ps => EdaDataType::Time,
        EdaUnits::PsPerInch | EdaUnits::PsPerCm | EdaUnits::PsPerMm => EdaDataType::LengthDelay,
    }
}

pub fn ki_round(value: f64) -> i32 {
    (if value < 0.0 { value - 0.5 } else { value + 0.5 }) as i32
}

pub fn from_user_unit(scale: &IuScale, units: EdaUnits, value: f64) -> f64 {
    match units {
        EdaUnits::Um => value / 1000.0 * scale.iu_per_mm,
        EdaUnits::Mm => value * scale.iu_per_mm,
        EdaUnits::Cm => value * 10.0 * scale.iu_per_mm,
        EdaUnits::Mils => value * scale.iu_per_mils,
        EdaUnits::Inch => value * scale.iu_per_mils * 1000.0,
        EdaUnits::Fs => value / 1000.0 * scale.iu_per_ps,
        EdaUnits::Ps => value * scale.iu_per_ps,
        EdaUnits::PsPerInch => value / 25.4 * scale.iu_per_ps_per_mm,
        EdaUnits::PsPerCm => value / 10.0 * scale.iu_per_ps_per_mm,
        EdaUnits::PsPerMm => value * scale.iu_per_ps_per_mm,
        EdaUnits::Degrees | EdaUnits::Unscaled | EdaUnits::Percent => value,
    }
}

fn wx_strip(text: &str) -> &str {
    text.trim_matches(|c: char| c == ' ' || c == '\t' || c == '\n' || c == '\r')
}

fn wx_to_double(text: &str) -> f64 {
    text.parse::<f64>().unwrap_or(0.0)
}

fn numeric_prefix_len(buf: &[char], allow_comma_as_separator: bool) -> usize {
    buf.iter()
        .take_while(|&&c| c.is_ascii_digit() || c == '.' || (allow_comma_as_separator && c == ',') || c == '-' || c == '+')
        .count()
}

fn normalized_buffer(text: &str) -> Vec<char> {
    wx_strip(text).chars().map(|c| if c == ',' { '.' } else { c }).collect()
}

pub fn double_value_from_string(text: &str) -> f64 {
    let buf = normalized_buffer(text);
    let brk = numeric_prefix_len(&buf, false);
    wx_to_double(&buf[..brk].iter().collect::<String>())
}

pub fn try_double_value_from_string(scale: &IuScale, text: &str) -> Option<f64> {
    let buf = normalized_buffer(text);
    let brk = numeric_prefix_len(&buf, false);
    if brk == 0 {
        return None;
    }
    let mut dtmp = wx_to_double(&buf[..brk].iter().collect::<String>());
    let unit = wx_strip(&buf[brk..].iter().collect::<String>()).to_lowercase();
    let units = match unit.as_str() {
        "um" | "\u{b5}m" | "\u{3bc}m" => EdaUnits::Um,
        "mm" => EdaUnits::Mm,
        "cm" => EdaUnits::Cm,
        "mil" | "mils" | "thou" => EdaUnits::Mils,
        "in" | "\"" => EdaUnits::Inch,
        "oz" => {
            dtmp *= 1.37;
            EdaUnits::Mils
        }
        "ra" => {
            dtmp *= 180.0 / PI;
            EdaUnits::Mm
        }
        "fs" => EdaUnits::Fs,
        "ps" => EdaUnits::Ps,
        "ps/in" => EdaUnits::PsPerInch,
        "ps/cm" => EdaUnits::PsPerCm,
        "ps/mm" => EdaUnits::PsPerMm,
        _ => return None,
    };
    Some(from_user_unit(scale, units, dtmp))
}

fn left_lower(rest: &[char], count: usize) -> String {
    let trimmed: String = rest.iter().collect::<String>().trim_start_matches([' ', '\t', '\n', '\r']).to_string();
    trimmed.chars().take(count).collect::<String>().to_lowercase()
}

pub fn double_value_from_string_units(scale: &IuScale, units: EdaUnits, text: &str, data_type: EdaDataType) -> f64 {
    let buf = normalized_buffer(text);
    let brk = numeric_prefix_len(&buf, false);
    let mut dtmp = wx_to_double(&buf[..brk].iter().collect::<String>());
    let mut units = units;
    let unit = left_lower(&buf[brk..], 2);

    if matches!(units, EdaUnits::Um | EdaUnits::Mm | EdaUnits::Cm | EdaUnits::Mils | EdaUnits::Inch) {
        match unit.as_str() {
            "um" | "\u{b5}m" | "\u{3bc}m" => units = EdaUnits::Um,
            "mm" => units = EdaUnits::Mm,
            "cm" => units = EdaUnits::Cm,
            "mi" | "th" => units = EdaUnits::Mils,
            "in" | "\"" => units = EdaUnits::Inch,
            "oz" => {
                units = EdaUnits::Mils;
                dtmp *= 1.37;
            }
            _ => {}
        }
    } else if units == EdaUnits::Degrees {
        if unit == "ra" {
            dtmp *= 180.0 / PI;
        }
    } else if matches!(units, EdaUnits::Fs | EdaUnits::Ps | EdaUnits::PsPerInch | EdaUnits::PsPerCm | EdaUnits::PsPerMm) {
        let time_unit = left_lower(&buf[brk..], 5);
        if time_unit == "fs" {
            units = EdaUnits::Fs;
        }
        if time_unit == "ps" {
            units = EdaUnits::Ps;
        } else if time_unit == "ps/in" {
            units = EdaUnits::PsPerInch;
        } else if time_unit == "ps/cm" {
            units = EdaUnits::PsPerCm;
        } else if time_unit == "ps/mm" {
            units = EdaUnits::PsPerMm;
        }
    }

    let passes = match data_type {
        EdaDataType::Volume => 3,
        EdaDataType::Area => 2,
        EdaDataType::Distance | EdaDataType::Time | EdaDataType::LengthDelay => 1,
        EdaDataType::Unitless => 0,
    };

    for _ in 0..passes {
        dtmp = from_user_unit(scale, units, dtmp);
    }

    dtmp
}

pub fn atof(text: &str) -> f64 {
    let bytes = text.as_bytes();
    let mut end = 0;
    let mut seen_dot = false;
    let mut seen_digit = false;
    if end < bytes.len() && (bytes[end] == b'-' || bytes[end] == b'+') {
        end += 1;
    }
    while end < bytes.len() {
        match bytes[end] {
            b'0'..=b'9' => seen_digit = true,
            b'.' if !seen_dot => seen_dot = true,
            _ => break,
        }
        end += 1;
    }
    if !seen_digit {
        return 0.0;
    }
    text[..end].parse::<f64>().unwrap_or(0.0)
}

pub fn is_same_as_nocase(a: &str, b: &str) -> bool {
    let fold = |c: char| c.to_uppercase().next().unwrap_or(c);
    a.chars().map(fold).eq(b.chars().map(fold))
}

pub fn wild_compare_string(pattern: &str, string_to_test: &str, case_sensitive: bool) -> bool {
    if pattern.is_ascii() && string_to_test.is_ascii() {
        let fold = |byte: u8| if case_sensitive { byte } else { byte.to_ascii_uppercase() };
        return wild_match(pattern.as_bytes(), string_to_test.as_bytes(), b'*', b'?', fold);
    }
    let chars = |text: &str| -> Vec<char> {
        if case_sensitive { text.chars().collect() } else { text.to_uppercase().chars().collect() }
    };
    wild_match(&chars(pattern), &chars(string_to_test), '*', '?', |c| c)
}

fn wild_match<T: Copy + PartialEq>(wild: &[T], text: &[T], many: T, one: T, fold: impl Fn(T) -> T) -> bool {
    let (mut w, mut s) = (0usize, 0usize);
    let (mut mp, mut cp) = (0usize, 0usize);
    let wild_at = |i: usize| wild.get(i).map(|&c| fold(c));
    let text_at = |i: usize| text.get(i).map(|&c| fold(c));

    while s < text.len() && wild_at(w) != Some(many) {
        if wild_at(w) != text_at(s) && wild_at(w) != Some(one) {
            return false;
        }
        w += 1;
        s += 1;
    }

    while s < text.len() {
        if wild_at(w) == Some(many) {
            w += 1;
            if w >= wild.len() {
                return true;
            }
            mp = w;
            cp = s + 1;
        } else if wild_at(w) == text_at(s) || wild_at(w) == Some(one) {
            w += 1;
            s += 1;
        } else {
            w = mp;
            s = cp;
            cp += 1;
        }
    }

    while wild_at(w) == Some(many) {
        w += 1;
    }

    w >= wild.len()
}

pub fn format_g(value: f64, precision: usize) -> String {
    crate::plot::fmt::general(value, precision)
}

pub fn ui_double_2_str(value: f64) -> String {
    if value != 0.0 && value.abs() <= 0.0001 {
        let text = format!("{value:.16}");
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        format_g(value, 10)
    }
}

pub trait UnitResolver {
    fn supported_units(&self) -> &[&'static str] {
        &[]
    }

    fn supported_units_types(&self) -> &[EdaUnits] {
        &[]
    }

    fn supported_units_message(&self) -> String {
        String::new()
    }

    fn convert(&self, _text: &str, _unit_id: i32) -> f64 {
        0.0
    }
}

pub struct NoUnits;

impl UnitResolver for NoUnits {}

pub struct PcbUnitResolver;

impl UnitResolver for PcbUnitResolver {
    fn supported_units(&self) -> &[&'static str] {
        &["mil", "mm", "in", "deg", "fs", "ps"]
    }

    fn supported_units_types(&self) -> &[EdaUnits] {
        &[EdaUnits::Mils, EdaUnits::Mm, EdaUnits::Inch, EdaUnits::Degrees, EdaUnits::Fs, EdaUnits::Ps]
    }

    fn supported_units_message(&self) -> String {
        "must be mm, in, mil, deg, fs, or ps".into()
    }

    fn convert(&self, text: &str, unit_id: i32) -> f64 {
        let convert = |units| double_value_from_string_units(&PCB_IU_SCALE, units, text, EdaDataType::Distance);
        match unit_id {
            0 => convert(EdaUnits::Mils),
            1 => convert(EdaUnits::Mm),
            2 => convert(EdaUnits::Inch),
            4 => convert(EdaUnits::Fs),
            5 => convert(EdaUnits::Ps),
            _ => atof(text),
        }
    }
}

pub struct PcbUnitlessResolver;

impl UnitResolver for PcbUnitlessResolver {
    fn convert(&self, text: &str, _unit_id: i32) -> f64 {
        atof(text)
    }
}
