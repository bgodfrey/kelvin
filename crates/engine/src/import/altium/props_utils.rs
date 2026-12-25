// Port of KiCad 10.0.8 common/io/altium/altium_props_utils.cpp.

use std::collections::BTreeMap;

use crate::geom::util::ki_round;

pub type Props = BTreeMap<String, String>;

pub fn convert_to_kicad_unit_checked(value: f64) -> (i32, bool) {
    let int_limit = (i32::MAX - 10) as f64 / 2.54;
    let out_of_range = !(value >= -int_limit && value <= int_limit);
    let iu = ki_round(value.clamp(-int_limit, int_limit) * 2.54);
    (ki_round(iu as f64 / 10.0) * 10, out_of_range)
}

pub fn convert_to_kicad_unit(value: f64) -> i32 {
    convert_to_kicad_unit_checked(value).0
}

pub fn wx_atoi(text: &str) -> i32 {
    let bytes = text.as_bytes();
    let mut i = bytes.iter().position(|b| !matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)).unwrap_or(bytes.len());
    let negative = bytes.get(i) == Some(&b'-');
    if matches!(bytes.get(i), Some(b'-' | b'+')) {
        i += 1;
    }
    let mut value: i64 = 0;
    while let Some(digit) = bytes.get(i).filter(|b| b.is_ascii_digit()) {
        value = (value * 10 + i64::from(digit - b'0')).min(i64::from(i32::MAX) + 1);
        i += 1;
    }
    let value = if negative { -value } else { value };
    value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

fn float_prefix_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut i = start;
    if matches!(bytes.get(i), Some(b'-' | b'+')) {
        i += 1;
    }
    let mantissa = i;
    while bytes.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1;
    }
    let mut digits = i - mantissa;
    if bytes.get(i) == Some(&b'.') {
        i += 1;
        let fraction = i;
        while bytes.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        digits += i - fraction;
    }
    if digits == 0 {
        return None;
    }
    if matches!(bytes.get(i), Some(b'e' | b'E')) {
        let mut j = i + 1;
        if matches!(bytes.get(j), Some(b'-' | b'+')) {
            j += 1;
        }
        let exponent = j;
        while bytes.get(j).is_some_and(u8::is_ascii_digit) {
            j += 1;
        }
        if j > exponent {
            i = j;
        }
    }
    Some(i)
}

pub fn stream_double(text: &str) -> f64 {
    let bytes = text.as_bytes();
    let start = bytes.iter().position(|b| !matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)).unwrap_or(bytes.len());
    match float_prefix_end(bytes, start) {
        Some(end) => text[start..end].parse::<f64>().map(|v| if v.is_infinite() { f64::MAX.copysign(v) } else { v }).unwrap_or(0.0),
        None => 0.0,
    }
}

pub fn to_c_double(text: &str) -> Option<f64> {
    let bytes = text.as_bytes();
    let start = bytes.iter().position(|b| !matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)).unwrap_or(bytes.len());
    let end = float_prefix_end(bytes, start)?;
    if end != bytes.len() {
        return None;
    }
    let value = text[start..end].parse::<f64>().ok()?;
    if value.is_infinite() || (value == 0.0 && text[start..end].bytes().any(|b| (b'1'..=b'9').contains(&b))) {
        return None;
    }
    Some(value)
}

pub fn read_int(props: &Props, key: &str, default: i32) -> i32 {
    props.get(key).map_or(default, |value| wx_atoi(value))
}

pub fn read_double(props: &Props, key: &str, default: f64) -> f64 {
    props.get(key).map_or(default, |value| stream_double(value))
}

pub fn read_bool(props: &Props, key: &str, default: bool) -> bool {
    props.get(key).map_or(default, |value| value == "T" || value == "TRUE")
}

pub fn read_kicad_unit_checked(props: &Props, key: &str, default: &str) -> (i32, bool) {
    let value = read_string(props, key, default);
    let Some(prefix) = value.strip_suffix("mil") else { return (0, false) };
    let prefix = prefix.strip_prefix('+').unwrap_or(prefix);
    match to_c_double(prefix) {
        Some(mils) => convert_to_kicad_unit_checked(mils * 10000.0),
        None => (0, false),
    }
}

pub fn read_kicad_unit(props: &Props, key: &str, default: &str) -> i32 {
    read_kicad_unit_checked(props, key, default).0
}

pub fn read_string(props: &Props, key: &str, default: &str) -> String {
    if let Some(value) = props.get(&format!("%UTF8%{key}")) {
        return value.clone();
    }
    props.get(key).cloned().unwrap_or_else(|| default.to_string())
}

pub fn read_unicode_string(props: &Props, key: &str, default: &str) -> String {
    if props.get("UNICODE").is_some_and(|flag| flag.contains("EXISTS")) && let Some(value) = props.get(&format!("UNICODE__{key}")) {
        let units: Vec<u16> = if value.is_empty() { Vec::new() } else { value.split(',').map(|part| wx_atoi(part) as u16).collect() };
        return String::from_utf16_lossy(&units);
    }
    read_string(props, key, default)
}
