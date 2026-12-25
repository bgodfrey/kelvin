// Port of KiCad 10.0.8 eeschema/sim/sim_value.cpp.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notation {
    Si,
    Spice,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueType {
    Bool,
    Int,
    Float,
    Complex,
    String,
    BoolVector,
    IntVector,
    FloatVector,
    ComplexVector,
}

#[derive(Debug, Default)]
struct ParseResult {
    is_ok: bool,
    is_empty: bool,
    significand: String,
    int_part: Option<i64>,
    frac_part: Option<i64>,
    exponent: Option<i32>,
    unit_prefix_exponent: Option<i32>,
}

#[derive(Debug, Default, Clone)]
pub struct NumberMatch {
    pub end: usize,
    pub significand: Option<(usize, usize)>,
    pub int_part: Option<(usize, usize)>,
    pub frac_part: Option<(usize, usize)>,
    pub exponent: Option<(usize, usize)>,
    pub unit_prefix: Option<(usize, usize)>,
}

fn digits(s: &[u8], at: usize) -> usize {
    let mut end = at;
    while end < s.len() && s[end].is_ascii_digit() {
        end += 1;
    }
    end
}

fn int_part(s: &[u8], at: usize) -> Option<usize> {
    let mut p = at;
    if p < s.len() && (s[p] == b'+' || s[p] == b'-') {
        p += 1;
    }
    let end = digits(s, p);
    (end > p).then_some(end)
}

fn istarts(s: &[u8], at: usize, word: &str) -> bool {
    let w = word.as_bytes();
    s.len() >= at + w.len() && s[at..at + w.len()].eq_ignore_ascii_case(w)
}

fn unit_prefix(s: &[u8], at: usize, value_type: ValueType, notation: Notation) -> Option<usize> {
    let one = |set: &[u8]| (at < s.len() && set.contains(&s[at])).then_some(at + 1);
    let words = |list: &[&str]| list.iter().find(|w| istarts(s, at, w)).map(|w| at + w.len());
    match (value_type, notation) {
        (ValueType::Int, Notation::Si) => one(b"kKMGTPE"),
        (ValueType::Int, Notation::Spice) => words(&["k", "Meg", "G", "T"]),
        (_, Notation::Si) => one(b"afpnumkKMGTPE"),
        (_, Notation::Spice) => words(&["f", "p", "n", "u", "Meg", "m", "k", "G", "T"]),
    }
}

pub fn match_number(s: &[u8], at: usize, value_type: ValueType, notation: Notation) -> NumberMatch {
    let mut m = NumberMatch::default();
    let mut p = at;
    if value_type == ValueType::Int {
        if let Some(end) = int_part(s, p) {
            m.significand = Some((p, end));
            p = end;
        }
    } else {
        let dot = |q: usize| q < s.len() && s[q] == b'.';
        if let Some(int_end) = int_part(s, p) {
            m.int_part = Some((p, int_end));
            if dot(int_end) {
                let frac_end = digits(s, int_end + 1);
                if frac_end > int_end + 1 {
                    m.frac_part = Some((int_end + 1, frac_end));
                    m.significand = Some((p, frac_end));
                } else {
                    m.significand = Some((p, int_end + 1));
                }
            } else {
                m.significand = Some((p, int_end));
            }
        } else if dot(p) {
            let frac_end = digits(s, p + 1);
            if frac_end > p + 1 {
                m.frac_part = Some((p + 1, frac_end));
                m.significand = Some((p, frac_end));
            } else {
                m.significand = Some((p, p + 1));
            }
        } else if p < s.len() && s[p] == b'-' {
            m.significand = Some((p, p + 1));
        }
        if let Some((_, end)) = m.significand {
            p = end;
        }
    }
    if p < s.len() && (s[p] == b'e' || s[p] == b'E') {
        let start = p + 1;
        let mut q = start;
        if q < s.len() && (s[q] == b'+' || s[q] == b'-') {
            q += 1;
        }
        q = digits(s, q);
        m.exponent = Some((start, q));
        p = q;
    }
    if let Some(end) = unit_prefix(s, p, value_type, notation) {
        m.unit_prefix = Some((p, end));
        p = end;
    }
    if notation == Notation::Spice {
        while p < s.len() && s[p].is_ascii_alphabetic() {
            p += 1;
        }
    }
    m.end = p;
    m
}

pub fn is_valid(text: &str, value_type: ValueType, notation: Notation) -> bool {
    let value_type = if value_type == ValueType::Int { ValueType::Int } else { ValueType::Float };
    match_number(text.as_bytes(), 0, value_type, notation).end == text.len()
}

fn sto<T: std::str::FromStr>(text: &str) -> Option<T> {
    text.parse::<T>().ok()
}

fn parse(text: &str, notation: Notation) -> ParseResult {
    let s = text.as_bytes();
    let m = match_number(s, 0, ValueType::Float, notation);
    let mut result = ParseResult { is_ok: true, is_empty: true, ..ParseResult::default() };
    if m.end != s.len() {
        result.is_ok = false;
        return result;
    }
    let part = |(a, b): (usize, usize)| &text[a..b];
    if let Some(range) = m.significand {
        result.significand = part(range).to_string();
        result.is_empty = false;
        if let Some(range) = m.int_part {
            match sto::<i64>(part(range)) {
                Some(v) => result.int_part = Some(v),
                None => result.is_ok = false,
            }
        }
        if let Some(range) = m.frac_part {
            match sto::<i64>(part(range)) {
                Some(v) => result.frac_part = Some(v),
                None => result.is_ok = false,
            }
        }
    }
    if let Some(range) = m.exponent {
        match sto::<i32>(part(range)) {
            Some(v) => {
                result.exponent = Some(v);
                result.is_empty = false;
            }
            None => {
                result.is_ok = false;
                return result;
            }
        }
    }
    if let Some(range) = m.unit_prefix {
        result.unit_prefix_exponent = Some(unit_prefix_to_exponent(part(range), notation));
        result.is_empty = false;
    }
    result
}

pub fn unit_prefix_to_exponent(prefix: &str, notation: Notation) -> i32 {
    match notation {
        Notation::Si => match prefix.as_bytes().first() {
            None => 0,
            Some(b'a') => -18,
            Some(b'f') => -15,
            Some(b'p') => -12,
            Some(b'n') => -9,
            Some(b'u') => -6,
            Some(b'm') => -3,
            Some(b'k' | b'K') => 3,
            Some(b'M') => 6,
            Some(b'G') => 9,
            Some(b'T') => 12,
            Some(b'P') => 15,
            Some(b'E') => 18,
            Some(_) => 0,
        },
        Notation::Spice => match prefix.to_ascii_lowercase().as_str() {
            "f" => -15,
            "p" => -12,
            "n" => -9,
            "u" => -6,
            "m" => -3,
            "" => 0,
            "k" => 3,
            "meg" => 6,
            "g" => 9,
            "t" => 12,
            _ => 0,
        },
    }
}

pub fn exponent_to_unit_prefix(exponent: f64, notation: Notation) -> (&'static str, i32) {
    let si = notation == Notation::Si;
    if si && (-18.0..=-15.0).contains(&exponent) {
        ("a", -18)
    } else if (-15.0..-12.0).contains(&exponent) {
        ("f", -15)
    } else if (-12.0..-9.0).contains(&exponent) {
        ("p", -12)
    } else if (-9.0..-6.0).contains(&exponent) {
        ("n", -9)
    } else if (-6.0..-3.0).contains(&exponent) {
        ("u", -6)
    } else if (-3.0..0.0).contains(&exponent) {
        ("m", -3)
    } else if (0.0..3.0).contains(&exponent) {
        ("", 0)
    } else if (3.0..6.0).contains(&exponent) {
        ("k", 3)
    } else if (6.0..9.0).contains(&exponent) {
        (if si { "M" } else { "Meg" }, 6)
    } else if (9.0..12.0).contains(&exponent) {
        ("G", 9)
    } else if (12.0..15.0).contains(&exponent) {
        ("T", 12)
    } else if si && (15.0..18.0).contains(&exponent) {
        ("P", 15)
    } else if si && (18.0..=21.0).contains(&exponent) {
        ("E", 18)
    } else {
        ("", 0)
    }
}

fn significand_value(text: &str) -> f64 {
    text.trim_start().parse::<f64>().unwrap_or(0.0)
}

pub fn pow10(exponent: i32) -> f64 {
    10f64.powf(f64::from(exponent))
}

pub fn convert_notation(text: &str, from: Notation, to: Notation) -> String {
    let buf = text.replace(',', ".");
    let result = parse(&buf, from);
    if result.is_ok && !result.is_empty && !result.significand.is_empty() {
        let mut exponent = result.exponent.unwrap_or(0) + result.unit_prefix_exponent.unwrap_or(0);
        let (prefix, reduction) = exponent_to_unit_prefix(f64::from(exponent), to);
        let significand = significand_value(&result.significand);
        exponent -= reduction;
        return format!("{}{prefix}", format_g(significand * pow10(exponent)));
    }
    text.to_string()
}

pub fn normalize(value: f64) -> String {
    let exponent = value.abs().log10();
    let (prefix, reduction) = exponent_to_unit_prefix(exponent, Notation::Si);
    format!("{}{prefix}", format_g(value / pow10(reduction)))
}

fn plain_number(text: &str) -> bool {
    text.bytes().all(|c| c == b'.' || c.is_ascii_digit())
}

pub fn to_spice(text: &str) -> String {
    if plain_number(text) { text.to_string() } else { convert_notation(text, Notation::Si, Notation::Spice) }
}

pub fn to_double(text: &str, default: f64) -> f64 {
    let result = parse(text, Notation::Si);
    if result.is_ok && !result.is_empty && !result.significand.is_empty() {
        let exponent = result.exponent.unwrap_or(0) + result.unit_prefix_exponent.unwrap_or(0);
        return significand_value(&result.significand) * pow10(exponent);
    }
    default
}

pub fn to_int(text: &str, default: i32) -> i32 {
    let result = parse(text, Notation::Si);
    if result.is_ok && !result.is_empty && result.int_part.is_some() && result.frac_part.is_none_or(|f| f == 0) {
        let exponent = result.exponent.unwrap_or(0) + result.unit_prefix_exponent.unwrap_or(0);
        if exponent >= 0 {
            let int_part = result.int_part.unwrap_or(0) as i32;
            return int_part.wrapping_mul(pow10(exponent) as i32);
        }
    }
    default
}

pub fn equal(lhs: f64, rhs: &str) -> bool {
    (lhs - to_double(rhs, f64::NAN)).abs() <= f64::EPSILON
}

pub fn format_g(value: f64) -> String {
    format_g_precision(value, 6)
}

pub fn format_g_precision(value: f64, precision: usize) -> String {
    if value.is_nan() && value.is_sign_negative() {
        return "-nan".to_string();
    }
    crate::plot::fmt::general(value, precision)
}
