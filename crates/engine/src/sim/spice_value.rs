// Port of KiCad 10.0.8 eeschema/sim/spice_value.cpp.

use crate::geom::eda_angle::EdaAngle;
use crate::geom::util::ki_round;

use super::value::{format_g, pow10};

pub const PFX_FEMTO: i32 = -15;
pub const PFX_PICO: i32 = -12;
pub const PFX_NANO: i32 = -9;
pub const PFX_MICRO: i32 = -6;
pub const PFX_MILI: i32 = -3;
pub const PFX_NONE: i32 = 0;
pub const PFX_KILO: i32 = 3;
pub const PFX_MEGA: i32 = 6;
pub const PFX_GIGA: i32 = 9;
pub const PFX_TERA: i32 = 12;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpiceValueFormat {
    pub precision: i32,
    pub range: String,
}

impl SpiceValueFormat {
    pub fn from_string(text: &str) -> SpiceValueFormat {
        let mut chars = text.chars();
        match chars.next() {
            None => SpiceValueFormat { precision: 3, range: "~V".to_string() },
            Some(first) => SpiceValueFormat { precision: first.to_digit(10).map_or(0, |d| d as i32), range: chars.collect() },
        }
    }

    pub fn to_format_string(&self) -> String {
        format!("{}{}", self.precision.clamp(0, 9), self.range)
    }

    pub fn update_units(&mut self, units: &str) {
        let first = self.range.chars().next().unwrap_or('\0');
        if first == '~' || parse_si_prefix(first) != PFX_NONE {
            self.range = format!("{first}{units}");
        } else {
            self.range = units.to_string();
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SpiceValue {
    base: f64,
    prefix: i32,
    spice_str: bool,
}

impl PartialEq for SpiceValue {
    fn eq(&self, other: &SpiceValue) -> bool {
        self.prefix == other.prefix && self.base == other.base
    }
}

impl PartialOrd for SpiceValue {
    fn partial_cmp(&self, other: &SpiceValue) -> Option<std::cmp::Ordering> {
        if self == other {
            return Some(std::cmp::Ordering::Equal);
        }
        self.to_double().partial_cmp(&other.to_double())
    }
}

fn spice_prefix(prefix: i32) -> &'static str {
    match prefix {
        PFX_FEMTO => "f",
        PFX_PICO => "p",
        PFX_NANO => "n",
        PFX_MICRO => "u",
        PFX_MILI => "m",
        PFX_KILO => "k",
        PFX_MEGA => "Meg",
        PFX_GIGA => "G",
        PFX_TERA => "T",
        _ => "",
    }
}

fn si_prefix(prefix: i32) -> &'static str {
    match prefix {
        PFX_KILO => "K",
        PFX_MEGA => "M",
        _ => spice_prefix(prefix),
    }
}

pub fn parse_si_prefix(c: char) -> i32 {
    match c {
        'f' => PFX_FEMTO,
        'p' => PFX_PICO,
        'n' => PFX_NANO,
        'u' => PFX_MICRO,
        'm' => PFX_MILI,
        'K' => PFX_KILO,
        'M' => PFX_MEGA,
        'G' => PFX_GIGA,
        'T' => PFX_TERA,
        _ => PFX_NONE,
    }
}

pub fn strip_zeros(text: &mut String) {
    if text.contains(',') || text.contains('.') {
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') || text.ends_with(',') {
            text.pop();
        }
    }
}

fn is_c_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r')
}

fn scan_number_and_units(text: &str) -> (Option<f64>, String) {
    let s = text.as_bytes();
    let mut at = 0;
    while at < s.len() && is_c_space(s[at]) {
        at += 1;
    }
    let start = at;
    if at < s.len() && (s[at] == b'+' || s[at] == b'-') {
        at += 1;
    }
    let int_start = at;
    while at < s.len() && s[at].is_ascii_digit() {
        at += 1;
    }
    let mut digits = at - int_start;
    if at < s.len() && s[at] == b'.' {
        at += 1;
        let frac_start = at;
        while at < s.len() && s[at].is_ascii_digit() {
            at += 1;
        }
        digits += at - frac_start;
    }
    if digits == 0 {
        return (None, String::new());
    }
    if at < s.len() && (s[at] == b'e' || s[at] == b'E') {
        let mut exp = at + 1;
        if exp < s.len() && (s[exp] == b'+' || s[exp] == b'-') {
            exp += 1;
        }
        if exp < s.len() && s[exp].is_ascii_digit() {
            while exp < s.len() && s[exp].is_ascii_digit() {
                exp += 1;
            }
            at = exp;
        }
    }
    let value = text[start..at].parse::<f64>().unwrap_or(0.0);
    while at < s.len() && is_c_space(s[at]) {
        at += 1;
    }
    let word_start = at;
    while at < s.len() && !is_c_space(s[at]) && at - word_start < 7 {
        at += 1;
    }
    (Some(value), String::from_utf8_lossy(&s[word_start..at]).into_owned())
}

impl SpiceValue {
    pub fn new(base: f64, prefix: i32) -> SpiceValue {
        let mut value = SpiceValue { base, prefix, spice_str: false };
        value.normalize();
        value
    }

    pub fn parse(text: &str) -> SpiceValue {
        let mut value = SpiceValue::default();
        if text.is_empty() {
            return value;
        }
        let (base, units) = scan_number_and_units(text);
        value.base = base.unwrap_or(0.0);
        if units.is_empty() {
            value.normalize();
            return value;
        }
        value.spice_str = true;
        let units = units.to_lowercase();
        value.prefix = if units == "meg" {
            PFX_MEGA
        } else {
            match units.as_bytes()[0] {
                b'f' => PFX_FEMTO,
                b'p' => PFX_PICO,
                b'n' => PFX_NANO,
                b'u' => PFX_MICRO,
                b'm' => PFX_MILI,
                b'k' => PFX_KILO,
                b'g' => PFX_GIGA,
                b't' => PFX_TERA,
                _ => PFX_NONE,
            }
        };
        value.normalize();
        value
    }

    pub fn normalize(&mut self) {
        while self.base.abs() >= 1000.0 {
            if self.prefix == PFX_TERA {
                break;
            }
            self.base *= 0.001;
            self.prefix += 3;
        }
        while self.base != 0.0 && self.base.abs() < 1.000 {
            if self.prefix == PFX_FEMTO {
                break;
            }
            self.base *= 1000.0;
            self.prefix -= 3;
        }
    }

    pub fn to_normalized_double(&mut self) -> (f64, &'static str) {
        self.normalize();
        (self.base, spice_prefix(self.prefix))
    }

    pub fn to_double(&self) -> f64 {
        let mut res = self.base;
        if self.prefix != PFX_NONE {
            res *= pow10(self.prefix);
        }
        res
    }

    pub fn to_plain_string(&self) -> String {
        let mut res = format!("{:.3}", self.to_double());
        strip_zeros(&mut res);
        res
    }

    pub fn to_formatted_string(&mut self, format: &SpiceValueFormat) -> String {
        let mut range = format.range.clone();
        if range.ends_with('°') {
            let mut angle = EdaAngle::degrees(self.base * pow10(self.prefix));
            angle.normalize180();
            return format!("{:.*}°", format.precision.max(0) as usize, angle.as_degrees());
        }
        if let Some(rest) = range.strip_prefix('~') {
            self.normalize();
            range = format!("{}{rest}", si_prefix(self.prefix));
        } else {
            let range_prefix = parse_si_prefix(range.chars().next().unwrap_or('\0'));
            self.base *= pow10(self.prefix - range_prefix);
            self.prefix = range_prefix;
        }
        let mut mantissa = self.base;
        let mut scale = 0;
        while mantissa.abs() >= 10.0 {
            mantissa *= 0.1;
            scale += 1;
        }
        while mantissa != 0.0 && mantissa.abs() < 1.0 {
            mantissa *= 10.0;
            scale -= 1;
        }
        mantissa = f64::from(ki_round(mantissa * pow10(format.precision - 1)));
        mantissa *= pow10(scale - format.precision + 1);
        let mut res = format!("{:.*}", (format.precision - scale - 1).max(0) as usize, mantissa);
        if res.len() as i64 > i64::from(format.precision) + i64::from(scale) + 1 {
            res = format_g(mantissa);
        }
        res + &range
    }

    pub fn to_spice_string(&self) -> String {
        let mut res = format_g(self.base);
        strip_zeros(&mut res);
        res + spice_prefix(self.prefix)
    }

    pub fn to_orig_string(&self) -> String {
        if self.spice_str { self.to_spice_string() } else { self.to_plain_string() }
    }

    fn sum(&self, other: &SpiceValue, sign: f64) -> SpiceValue {
        let prefix_diff = self.prefix - other.prefix;
        let mut res = SpiceValue { spice_str: self.spice_str || other.spice_str, ..SpiceValue::default() };
        if prefix_diff > 0 {
            res.base = self.base * pow10(prefix_diff) + sign * other.base;
            res.prefix = other.prefix;
        } else if prefix_diff < 0 {
            res.base = self.base + sign * (other.base * pow10(-prefix_diff));
            res.prefix = self.prefix;
        } else {
            res.base = self.base + sign * other.base;
            res.prefix = self.prefix;
        }
        res.normalize();
        res
    }

    fn product(&self, other: &SpiceValue, base: f64, prefix: i32) -> SpiceValue {
        let mut res = SpiceValue::new(base, prefix);
        res.spice_str = self.spice_str || other.spice_str;
        res.normalize();
        res
    }
}

impl std::ops::Add for SpiceValue {
    type Output = SpiceValue;
    fn add(self, other: SpiceValue) -> SpiceValue {
        self.sum(&other, 1.0)
    }
}

impl std::ops::Sub for SpiceValue {
    type Output = SpiceValue;
    fn sub(self, other: SpiceValue) -> SpiceValue {
        self.sum(&other, -1.0)
    }
}

impl std::ops::Mul for SpiceValue {
    type Output = SpiceValue;
    fn mul(self, other: SpiceValue) -> SpiceValue {
        self.product(&other, self.base * other.base, self.prefix + other.prefix)
    }
}

impl std::ops::Div for SpiceValue {
    type Output = SpiceValue;
    fn div(self, other: SpiceValue) -> SpiceValue {
        self.product(&other, self.base / other.base, self.prefix - other.prefix)
    }
}
