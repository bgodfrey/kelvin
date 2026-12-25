// Port of KiCad 10.0.8 thirdparty/nanosvg/nanosvg.cpp (nsvg__isspace, nsvg__isdigit, nsvg__isnum, nsvg__atof,
// nsvg__parseNumber, nsvg__getNextPathItem, nsvg__getNextDashItem, nsvg__parseColor and its helpers, nsvg__parseOpacity,
// nsvg__parseMiterLimit, nsvg__parseUnits, nsvg__parseCoordinateRaw) and the sscanf calls of that file.

use super::colors::NAMED_COLORS;

const MAX_ITEM: usize = 63;

pub(super) fn is_space(c: u8) -> bool {
    crate::ctext::is_c_space(c)
}

pub(super) fn is_num(c: u8) -> bool {
    matches!(c, b'0'..=b'9' | b'+' | b'-' | b'.' | b'e' | b'E')
}

pub(super) fn skip_space(mut s: &[u8]) -> &[u8] {
    while let [first, rest @ ..] = s && is_space(*first) {
        s = rest;
    }
    s
}

fn skip_separators(mut s: &[u8]) -> &[u8] {
    while let [first, rest @ ..] = s && (is_space(*first) || *first == b',') {
        s = rest;
    }
    s
}

fn after_sign(s: &[u8]) -> &[u8] {
    if let [b'+' | b'-', rest @ ..] = s { rest } else { s }
}

fn after_digits(mut s: &[u8]) -> &[u8] {
    while let [b'0'..=b'9', rest @ ..] = s {
        s = rest;
    }
    s
}

fn strtoll(s: &[u8]) -> Option<(i64, usize, &[u8])> {
    let rest = after_digits(s);
    let n = s.len() - rest.len();
    let value = s[..n].iter().fold(0i64, |value, c| value.saturating_mul(10).saturating_add(i64::from(c - b'0')));
    (n > 0).then_some((value, n, rest))
}

fn strtol(s: &[u8]) -> Option<(i64, &[u8])> {
    let (value, _, rest) = strtoll(after_sign(s))?;
    Some((if s.starts_with(b"-") { -value } else { value }, rest))
}

pub(super) fn atof(s: &[u8]) -> f64 {
    let sign = if s.starts_with(b"-") { -1.0 } else { 1.0 };
    let mut s = after_sign(s);
    let mut res = None;
    if let Some((value, _, rest)) = strtoll(s) {
        res = Some(value as f64);
        s = rest;
    }
    if let [b'.', fraction @ ..] = s {
        s = fraction;
        if let Some((value, n, rest)) = strtoll(s) {
            res = Some(res.unwrap_or(0.0) + value as f64 / 10f64.powf(n as f64));
            s = rest;
        }
    }
    let Some(mut res) = res else { return 0.0 };
    if let [b'e' | b'E', exponent @ ..] = s && let Some((exponent, _)) = strtol(exponent) {
        res *= 10f64.powf(exponent as f64);
    }
    res * sign
}

pub(super) fn parse_number(s: &[u8]) -> (&[u8], &[u8]) {
    let mut rest = after_digits(after_sign(s));
    if let [b'.', fraction @ ..] = rest {
        rest = after_digits(fraction);
    }
    if let [b'e' | b'E', exponent @ ..] = rest {
        rest = after_digits(after_sign(exponent));
    }
    (&s[..(s.len() - rest.len()).min(MAX_ITEM)], rest)
}

pub(super) fn starts_number(s: &[u8]) -> bool {
    matches!(s, [b'-' | b'+' | b'.' | b'0'..=b'9', ..])
}

pub(super) fn next_path_item(s: &[u8]) -> (&[u8], &[u8]) {
    let s = skip_separators(s);
    if starts_number(s) { parse_number(s) } else { s.split_at(s.len().min(1)) }
}

pub(super) fn next_dash_item(s: &[u8]) -> (&[u8], &[u8]) {
    let s = skip_separators(s);
    let length = s.iter().position(|&c| is_space(c) || c == b',').unwrap_or(s.len());
    (&s[..length.min(MAX_ITEM)], &s[length..])
}

pub(super) fn scan_float(s: &[u8]) -> Option<(f32, &[u8])> {
    let s = skip_space(s);
    let digits = after_sign(s);
    let mut rest = after_digits(digits);
    let mut some = rest.len() < digits.len();
    if let [b'.', fraction @ ..] = rest {
        let end = after_digits(fraction);
        some |= end.len() < fraction.len();
        if some {
            rest = end;
        }
    }
    if !some {
        return None;
    }
    if let [b'e' | b'E', exponent @ ..] = rest {
        let exponent = after_sign(exponent);
        let end = after_digits(exponent);
        if end.len() < exponent.len() {
            rest = end;
        }
    }
    let text = std::str::from_utf8(&s[..s.len() - rest.len()]).ok()?;
    Some((text.parse::<f32>().ok()?, rest))
}

fn scan_set(s: &[u8]) -> (usize, &[u8]) {
    let n = s.iter().take_while(|c| matches!(**c, b'%' | b',' | b' ' | b'\t')).count();
    (n, &s[n..])
}

pub(super) fn scan_view_box(s: &[u8]) -> Vec<f32> {
    let mut values = Vec::new();
    let mut rest = s;
    for index in 0..4 {
        if index > 0 {
            let (n, after) = scan_set(rest);
            if n == 0 {
                break;
            }
            rest = after;
        }
        let Some((value, after)) = scan_float(rest) else { break };
        values.push(value);
        rest = after;
    }
    values
}

fn scan_int(s: &[u8]) -> Option<(i32, &[u8])> {
    strtol(skip_space(s)).map(|(value, rest)| (value as i32, rest))
}

fn rgb(r: i32, g: i32, b: i32) -> u32 {
    (r | g << 8 | b << 16).cast_unsigned()
}

fn hex(s: &[u8]) -> u32 {
    let s = skip_space(s);
    let s = if let [b'0', b'x' | b'X', rest @ ..] = s { rest } else { s };
    s.iter().map_while(|&c| char::from(c).to_digit(16)).fold(0, |value: u32, digit| value.wrapping_mul(16).wrapping_add(digit))
}

fn parse_color_hex(s: &[u8]) -> u32 {
    let c = match s.iter().take_while(|&&c| !is_space(c)).count() {
        6 => hex(s),
        3 => {
            let c = hex(s);
            let c = (c & 0xf) | ((c & 0xf0) << 4) | ((c & 0xf00) << 8);
            c | c << 4
        }
        _ => 0,
    };
    let [_, r, g, b] = c.to_be_bytes().map(i32::from);
    rgb(r, g, b)
}

fn parse_color_rgb(s: &[u8]) -> u32 {
    let (mut r, mut g, mut b) = (-1, -1, -1);
    let mut percent = false;
    'scan: {
        let Some((value, rest)) = scan_int(s) else { break 'scan };
        r = value;
        let (n, after) = scan_set(rest);
        if n == 0 {
            break 'scan;
        }
        percent = rest[..n].contains(&b'%');
        let Some((value, rest)) = scan_int(after) else { break 'scan };
        g = value;
        let (n, after) = scan_set(rest);
        if n == 0 {
            break 'scan;
        }
        let Some((value, _)) = scan_int(after) else { break 'scan };
        b = value;
    }
    if percent {
        rgb(r.wrapping_mul(255) / 100, g.wrapping_mul(255) / 100, b.wrapping_mul(255) / 100)
    } else {
        rgb(r, g, b)
    }
}

pub(super) fn parse_color(mut s: &[u8]) -> u32 {
    while let [b' ', rest @ ..] = s {
        s = rest;
    }
    if let Some(digits) = s.strip_prefix(b"#") {
        return parse_color_hex(digits);
    }
    if let Some(channels) = s.strip_prefix(b"rgb(") {
        return parse_color_rgb(channels);
    }
    NAMED_COLORS.iter().find(|(name, _)| name.as_bytes() == s).map_or_else(|| rgb(128, 128, 128), |(_, color)| *color)
}

pub(super) fn parse_opacity(s: &[u8]) -> f32 {
    scan_float(s).map_or(0.0, |(value, _)| value).clamp(0.0, 1.0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Units {
    User,
    Px,
    Pt,
    Pc,
    Mm,
    Cm,
    In,
    Percent,
    Em,
    Ex,
}

pub(super) fn parse_units(units: &[u8]) -> Units {
    match units {
        [b'p', b'x', ..] => Units::Px,
        [b'p', b't', ..] => Units::Pt,
        [b'p', b'c', ..] => Units::Pc,
        [b'm', b'm', ..] => Units::Mm,
        [b'c', b'm', ..] => Units::Cm,
        [b'i', b'n', ..] => Units::In,
        [b'%', ..] => Units::Percent,
        [b'e', b'm', ..] => Units::Em,
        [b'e', b'x', ..] => Units::Ex,
        _ => Units::User,
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Coordinate {
    pub value: f32,
    pub units: Units,
}

pub(super) fn parse_coordinate_raw(s: &[u8]) -> Coordinate {
    let Some((value, rest)) = scan_float(s) else { return Coordinate { value: 0.0, units: Units::User } };
    Coordinate { value, units: parse_units(skip_space(rest)) }
}
