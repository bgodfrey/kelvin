// Port of KiCad 10.0.8 common/io/eagle/eagle_parser.cpp: attribute conversion, text helpers, and the board elements.

use std::collections::BTreeMap;
use std::fmt;

use regex::Regex;

use crate::geom::V2;
use crate::pcb::overbar::convert_to_new_overbar_notation;

use super::super::common::string_utils::{remove_html_tags, replace_illegal_file_name_chars};
use super::xml::XmlNode;

#[derive(Debug, Clone, PartialEq)]
pub enum EagleError {
    Parser(String),
    Io(String),
}

impl fmt::Display for EagleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EagleError::Parser(message) => write!(f, "XML parser failed - {message}"),
            EagleError::Io(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for EagleError {}

pub type Result<T> = std::result::Result<T, EagleError>;

pub fn escape_name(net_name: &str) -> String {
    convert_to_new_overbar_notation(&net_name.replace('!', "~"))
}

pub fn interpret_text(text: &str) -> String {
    if let Some(token) = substitute_variable(text) {
        return token;
    }
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut section_open = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' {
            if i + 1 != chars.len() {
                out.push(chars[i + 1]);
            }
            i += 2;
            continue;
        }
        if c == '~' && ((i + 1 < chars.len() && chars[i + 1] == '{') || text == "~") {
            out.push_str("~~");
            i += 1;
            continue;
        }
        if c == '!' {
            if section_open {
                out.push('~');
                section_open = false;
                i += 1;
                continue;
            }
            if i + 1 != chars.len() && !" )]}'\"".contains(chars[i + 1]) {
                section_open = true;
                out.push('~');
            } else {
                out.push(c);
            }
            i += 1;
            continue;
        }
        if c == ',' && section_open {
            out.push('~');
            section_open = false;
        }
        out.push(c);
        i += 1;
    }
    out
}

pub fn substitute_variable(text: &str) -> Option<String> {
    let after_space = text.split_once(' ').map_or("", |(_, rest)| rest);
    if !text.starts_with('>') || !after_space.is_empty() {
        return None;
    }
    let token = text.to_uppercase();
    Some(
        match token.as_str() {
            ">NAME" | ">PART" => "${REFERENCE}",
            ">VALUE" => "${VALUE}",
            ">GATE" => "${UNIT}",
            ">MODULE" => "${FOOTPRINT_NAME}",
            ">SHEETNR" | ">SHEETNR_TOTAL" => "${#}",
            ">SHEETS" | ">SHEETS_TOTAL" => "${##}",
            ">SHEET" | ">SHEET_TOTAL" => "${#}/${##}",
            ">SHEET_HEADLINE" => "${SHEETNAME}",
            ">ASSEMBLY_VARIANT" => "${ASSEMBLY_VARIANT}",
            ">DRAWING_NAME" => "${PROJECTNAME}",
            ">LAST_DATE_TIME" | ">PLOT_DATE_TIME" => "${CURRENT_DATE}",
            _ => return Some(format!("${{{}}}", text[1..].trim_end_matches([' ', '\t', '\r', '\n']))),
        }
        .to_string(),
    )
}

pub fn convert_description(descr: &str) -> String {
    let mut d = descr.replace('\n', " ").replace('\r', "");
    d = Regex::new("<a\\s+(?:[^>]*?\\s+)?href=\"([^\"]*)\"[^>]*>").expect("valid").replace_all(&d, "$1 ").into_owned();
    d = d.replace("<p>", "\n\n").replace("</p>", "\n\n");
    d = d.replace("<br>", "\n").replace("<ul>", "\n").replace("</ul>", "\n\n").replace("<li></li>", "\n");
    d = d.replace("<li>", "\n \u{2022} ");
    d = remove_html_tags(&d);
    for (pattern, with) in [("\n +", "\n"), (" +\n", "\n"), ("\n{3,}", "\n\n"), ("^\n+", ""), ("\n+$", "")] {
        d = Regex::new(pattern).expect("valid").replace_all(&d, with).into_owned();
    }
    d
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EagleUnit {
    Nm,
    Mm,
    Inch,
    Mil,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Ecoord {
    pub value: i64,
}

pub fn convert_to_nm(value: i32, unit: EagleUnit) -> i64 {
    match unit {
        EagleUnit::Nm => value as i64,
        EagleUnit::Mm => value as i64 * 1_000_000,
        EagleUnit::Inch => value as i64 * 25_400_000,
        EagleUnit::Mil => value as i64 * 25_400,
    }
}

fn scan_int(text: &str) -> Option<(i64, usize)> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() && (bytes[i] as char).is_ascii_whitespace() {
        i += 1;
    }
    let sign_at = i;
    if i < bytes.len() && (bytes[i] == b'-' || bytes[i] == b'+') {
        i += 1;
    }
    let digits_at = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == digits_at {
        return None;
    }
    let digits: i64 = text[digits_at..i].bytes().fold(0i64, |v, b| v.wrapping_mul(10).wrapping_add((b - b'0') as i64));
    Some((if bytes[sign_at] == b'-' { -digits } else { digits }, i))
}

impl Ecoord {
    pub fn new(value: i64) -> Ecoord {
        Ecoord { value }
    }

    pub fn parse(text: &str, unit: EagleUnit) -> Result<Ecoord> {
        const DIVIDERS: [i64; 9] = [1, 10, 100, 1000, 10000, 100000, 1000000, 10000000, 100000000];
        let negative = text.starts_with('-');
        let Some((integer, used)) = scan_int(text) else { return Err(EagleError::Parser("Invalid coordinate".into())) };
        let mut value = convert_to_nm(integer as i32, unit);
        let rest = &text[used..];
        if let Some(after_dot) = rest.strip_prefix('.') && let Some((fraction, fraction_len)) = scan_int(after_dot).filter(|(f, _)| *f >= 0) {
            let mut digits = fraction_len;
            let mut fraction = fraction as u64;
            if digits >= DIVIDERS.len() {
                let denom = 10f64.powi((digits - DIVIDERS.len() + 1) as i32) as u64;
                digits = DIVIDERS.len() - 1;
                fraction /= denom;
            }
            let frac_value = (convert_to_nm(fraction as i32, unit) / DIVIDERS[digits]) as i32 as i64;
            value = if negative { value - frac_value } else { value + frac_value };
        }
        Ok(Ecoord { value })
    }

    pub fn to_pcb_units(self) -> i32 {
        self.value as i32
    }

    pub fn to_sch_units(self) -> i32 {
        (self.value / 100) as i32
    }

    pub fn to_mils(self) -> i32 {
        (self.value / 25400) as i32
    }

    pub fn to_mm(self) -> f32 {
        (self.value as f64 / 1_000_000.0) as f32
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Erot {
    pub mirror: bool,
    pub spin: bool,
    pub degrees: f64,
}

pub fn to_c_double(text: &str) -> Option<f64> {
    let trimmed = text.trim_start_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
    if trimmed.is_empty() || trimmed.starts_with(['+']) && trimmed[1..].starts_with(['+', '-']) {
        return None;
    }
    let body = trimmed.strip_prefix('+').unwrap_or(trimmed);
    let lower = body.to_ascii_lowercase();
    if lower.contains("inf") || lower.contains("nan") || lower.starts_with("0x") || lower.starts_with("-0x") {
        return None;
    }
    body.parse::<f64>().ok()
}

pub fn atoi(text: &str) -> i32 {
    scan_int(text).map_or(0, |(v, _)| v as i32)
}

fn convert_rot(rot: &str) -> Erot {
    let mut value = Erot { spin: rot.contains('S'), mirror: rot.contains('M'), degrees: 0.0 };
    if !rot.contains('R') {
        return value;
    }
    let offset = rot.char_indices().find(|(_, c)| c.is_ascii_digit()).map_or(rot.len(), |(i, _)| i);
    value.degrees = to_c_double(&rot[offset..]).unwrap_or(0.0);
    value
}

fn convert_int(value: &str) -> Result<i32> {
    if value.is_empty() {
        return Err(EagleError::Parser("Conversion to int failed. Original value is empty.".into()));
    }
    Ok(atoi(value))
}

fn convert_double(value: &str) -> Result<f64> {
    to_c_double(value).ok_or_else(|| EagleError::Parser(format!("Conversion to double failed. Original value: '{value}'.")))
}

fn convert_bool(value: &str) -> Result<bool> {
    match value {
        "yes" => Ok(true),
        "no" => Ok(false),
        _ => Err(EagleError::Parser(format!("Conversion to bool failed. Original value, '{value}', is neither 'yes' nor 'no'."))),
    }
}

fn required<'a>(node: &'a XmlNode, name: &str) -> Result<&'a str> {
    node.attribute(name)
        .ok_or_else(|| EagleError::Parser(format!("The required attribute {name} is missing at line {}.", node.line)))
}

fn optional<'a>(node: &'a XmlNode, name: &str) -> Option<&'a str> {
    node.attribute(name).filter(|v| !v.is_empty())
}

pub fn req_string(node: &XmlNode, name: &str) -> Result<String> {
    required(node, name).map(str::to_string)
}

pub fn req_coord(node: &XmlNode, name: &str) -> Result<Ecoord> {
    Ecoord::parse(required(node, name)?, EagleUnit::Mm)
}

pub fn req_int(node: &XmlNode, name: &str) -> Result<i32> {
    convert_int(required(node, name)?)
}

pub fn req_double(node: &XmlNode, name: &str) -> Result<f64> {
    convert_double(required(node, name)?)
}

pub fn opt_string(node: &XmlNode, name: &str) -> Option<String> {
    optional(node, name).map(str::to_string)
}

pub fn opt_coord(node: &XmlNode, name: &str) -> Result<Option<Ecoord>> {
    optional(node, name).map(|v| Ecoord::parse(v, EagleUnit::Mm)).transpose()
}

pub fn opt_int(node: &XmlNode, name: &str) -> Result<Option<i32>> {
    optional(node, name).map(convert_int).transpose()
}

pub fn opt_double(node: &XmlNode, name: &str) -> Result<Option<f64>> {
    optional(node, name).map(convert_double).transpose()
}

pub fn opt_bool(node: &XmlNode, name: &str) -> Result<Option<bool>> {
    optional(node, name).map(convert_bool).transpose()
}

pub fn opt_rot(node: &XmlNode, name: &str) -> Option<Erot> {
    optional(node, name).map(convert_rot)
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Eurn {
    pub host: String,
    pub path: String,
    pub asset_type: String,
    pub asset_id: String,
    pub asset_version: String,
}

impl Eurn {
    pub fn parse(urn: &str) -> Eurn {
        let mut tokens = urn.split(':').filter(|t| !t.is_empty());
        let mut next = || tokens.next().unwrap_or("").to_string();
        let host = next();
        let path = next();
        let asset_type = next();
        let tmp = next();
        let asset_id = tmp.split('/').next().unwrap_or("").to_string();
        let asset_version = tmp.rsplit('/').next().unwrap_or("").to_string();
        Eurn { host, path, asset_type, asset_id, asset_version }
    }

    pub fn is_valid(&self) -> bool {
        self.host == "urn"
            && !self.path.is_empty()
            && ["component", "footprint", "library", "package", "symbol", "fs.file"].contains(&self.asset_type.as_str())
            && !self.asset_id.is_empty()
    }
}

pub fn opt_urn(node: &XmlNode, name: &str) -> Option<Eurn> {
    optional(node, name).map(Eurn::parse)
}

pub fn convert_arc_center(start: V2, end: V2, angle: f64) -> std::result::Result<V2, String> {
    let dx = (end.x - start.x) as f64;
    let dy = (end.y - start.y) as f64;
    let mid = V2 { x: (start.x + end.x) / 2, y: (start.y + end.y) / 2 };
    let dlen = (dx * dx + dy * dy).sqrt();
    if !dlen.is_normal() || !angle.is_normal() {
        return Err(format!("Invalid Arc with radius {dlen:.2} and angle {angle:.2}"));
    }
    let dist = dlen / (2.0 * (angle.to_radians() / 2.0).tan());
    Ok(V2 { x: (mid.x as f64 + dist * (dy / dlen)) as i32, y: (mid.y as f64 - dist * (dx / dlen)) as i32 })
}

pub const CENTER: i32 = 0;
pub const CENTER_LEFT: i32 = 1;
pub const TOP_CENTER: i32 = 2;
pub const TOP_LEFT: i32 = 3;
pub const TOP_RIGHT: i32 = 4;
pub const CENTER_RIGHT: i32 = -CENTER_LEFT;
pub const BOTTOM_CENTER: i32 = -TOP_CENTER;
pub const BOTTOM_LEFT: i32 = -TOP_RIGHT;
pub const BOTTOM_RIGHT: i32 = -TOP_LEFT;
const DEFAULT_ALIGNMENT: i32 = BOTTOM_LEFT;

fn parse_alignment(alignment: &str) -> i32 {
    match alignment {
        "center" => CENTER,
        "center-right" => CENTER_RIGHT,
        "top-left" => TOP_LEFT,
        "top-center" => TOP_CENTER,
        "top-right" => TOP_RIGHT,
        "bottom-left" => BOTTOM_LEFT,
        "bottom-center" => BOTTOM_CENTER,
        "bottom-right" => BOTTOM_RIGHT,
        "center-left" => CENTER_LEFT,
        _ => DEFAULT_ALIGNMENT,
    }
}

pub const WIRE_CONTINUOUS: i32 = 0;
pub const WIRE_LONGDASH: i32 = 1;
pub const WIRE_SHORTDASH: i32 = 2;
pub const WIRE_DASHDOT: i32 = 3;

#[derive(Debug, Clone, PartialEq)]
pub struct Ewire {
    pub x1: Ecoord,
    pub y1: Ecoord,
    pub x2: Ecoord,
    pub y2: Ecoord,
    pub width: Ecoord,
    pub layer: i32,
    pub style: Option<i32>,
    pub curve: Option<f64>,
    pub cap: Option<i32>,
}

impl Ewire {
    pub fn parse(node: &XmlNode) -> Result<Ewire> {
        let style = match optional(node, "style") {
            Some("continuous") => Some(WIRE_CONTINUOUS),
            Some("longdash") => Some(WIRE_LONGDASH),
            Some("shortdash") => Some(WIRE_SHORTDASH),
            Some("dashdot") => Some(WIRE_DASHDOT),
            _ => None,
        };
        let cap = match optional(node, "cap") {
            Some("round") => Some(1),
            Some("flat") => Some(0),
            _ => None,
        };
        Ok(Ewire {
            x1: req_coord(node, "x1")?,
            y1: req_coord(node, "y1")?,
            x2: req_coord(node, "x2")?,
            y2: req_coord(node, "y2")?,
            width: req_coord(node, "width")?,
            layer: req_int(node, "layer")?,
            curve: opt_double(node, "curve")?,
            style,
            cap,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Evia {
    pub x: Ecoord,
    pub y: Ecoord,
    pub layer_front_most: i32,
    pub layer_back_most: i32,
    pub drill: Ecoord,
    pub diam: Option<Ecoord>,
    pub shape: Option<String>,
}

impl Evia {
    pub fn parse(node: &XmlNode) -> Result<Evia> {
        let x = req_coord(node, "x")?;
        let y = req_coord(node, "y")?;
        let extent = req_string(node, "extent")?;
        let (mut front, mut back) = (0, 0);
        if let Some((f, used)) = scan_int(&extent) {
            front = f as i32;
            if let Some(rest) = extent[used..].strip_prefix('-') && let Some((b, _)) = scan_int(rest) {
                back = b as i32;
            }
        }
        Ok(Evia {
            x,
            y,
            layer_front_most: front,
            layer_back_most: back,
            drill: req_coord(node, "drill")?,
            diam: opt_coord(node, "diameter")?,
            shape: opt_string(node, "shape"),
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Ecircle {
    pub x: Ecoord,
    pub y: Ecoord,
    pub radius: Ecoord,
    pub width: Ecoord,
    pub layer: i32,
}

impl Ecircle {
    pub fn parse(node: &XmlNode) -> Result<Ecircle> {
        Ok(Ecircle {
            x: req_coord(node, "x")?,
            y: req_coord(node, "y")?,
            radius: req_coord(node, "radius")?,
            width: req_coord(node, "width")?,
            layer: req_int(node, "layer")?,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Erect {
    pub x1: Ecoord,
    pub y1: Ecoord,
    pub x2: Ecoord,
    pub y2: Ecoord,
    pub layer: i32,
    pub rot: Option<Erot>,
}

impl Erect {
    pub fn parse(node: &XmlNode) -> Result<Erect> {
        Ok(Erect {
            x1: req_coord(node, "x1")?,
            y1: req_coord(node, "y1")?,
            x2: req_coord(node, "x2")?,
            y2: req_coord(node, "y2")?,
            layer: req_int(node, "layer")?,
            rot: opt_rot(node, "rot"),
        })
    }
}

pub const DISPLAY_OFF: i32 = 0;
pub const DISPLAY_VALUE: i32 = 1;
pub const DISPLAY_NAME: i32 = 2;
pub const DISPLAY_BOTH: i32 = 3;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Eattr {
    pub name: String,
    pub value: Option<String>,
    pub x: Option<Ecoord>,
    pub y: Option<Ecoord>,
    pub size: Option<Ecoord>,
    pub layer: Option<i32>,
    pub font: Option<String>,
    pub ratio: Option<f64>,
    pub rot: Option<Erot>,
    pub constant: Option<bool>,
    pub display: Option<i32>,
    pub align: Option<i32>,
}

impl Eattr {
    pub fn parse(node: &XmlNode) -> Result<Eattr> {
        let display = match optional(node, "display") {
            Some("off") => DISPLAY_OFF,
            Some("name") => DISPLAY_NAME,
            Some("both") => DISPLAY_BOTH,
            _ => DISPLAY_VALUE,
        };
        Ok(Eattr {
            name: req_string(node, "name")?,
            value: opt_string(node, "value"),
            x: opt_coord(node, "x")?,
            y: opt_coord(node, "y")?,
            size: opt_coord(node, "size")?,
            layer: opt_int(node, "layer")?,
            font: None,
            ratio: opt_double(node, "ratio")?,
            rot: opt_rot(node, "rot"),
            constant: None,
            display: Some(display),
            align: Some(optional(node, "align").map_or(DEFAULT_ALIGNMENT, parse_alignment)),
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Edimension {
    pub x1: Ecoord,
    pub y1: Ecoord,
    pub x2: Ecoord,
    pub y2: Ecoord,
    pub x3: Ecoord,
    pub y3: Ecoord,
    pub textsize: Option<Ecoord>,
    pub layer: i32,
    pub dimension_type: Option<String>,
}

impl Edimension {
    pub fn parse(node: &XmlNode) -> Result<Edimension> {
        Ok(Edimension {
            x1: req_coord(node, "x1")?,
            y1: req_coord(node, "y1")?,
            x2: req_coord(node, "x2")?,
            y2: req_coord(node, "y2")?,
            x3: req_coord(node, "x3")?,
            y3: req_coord(node, "y3")?,
            textsize: opt_coord(node, "textsize")?,
            layer: req_int(node, "layer")?,
            dimension_type: opt_string(node, "dtype"),
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Etext {
    pub text: String,
    pub x: Ecoord,
    pub y: Ecoord,
    pub size: Ecoord,
    pub layer: i32,
    pub font: Option<String>,
    pub ratio: Option<f64>,
    pub rot: Option<Erot>,
    pub align: Option<i32>,
}

impl Etext {
    pub fn parse(node: &XmlNode) -> Result<Etext> {
        Ok(Etext {
            text: node.node_content(),
            x: req_coord(node, "x")?,
            y: req_coord(node, "y")?,
            size: req_coord(node, "size")?,
            layer: req_int(node, "layer")?,
            font: opt_string(node, "font"),
            ratio: opt_double(node, "ratio")?,
            rot: opt_rot(node, "rot"),
            align: Some(optional(node, "align").map_or(DEFAULT_ALIGNMENT, parse_alignment)),
        })
    }

    pub fn convert_size(&self) -> V2 {
        convert_eagle_text_size(self.font.as_deref(), self.size)
    }
}

pub fn convert_eagle_text_size(font: Option<&str>, size: Ecoord) -> V2 {
    let s = size.to_sch_units();
    match font {
        Some("fixed") => V2 { x: s, y: (s as f64 * 0.80) as i32 },
        Some(_) => V2 { x: s, y: s },
        None => V2 { x: (s as f64 * 0.85) as i32, y: s },
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct EpadCommon {
    pub name: String,
    pub x: Ecoord,
    pub y: Ecoord,
    pub rot: Option<Erot>,
    pub stop: Option<bool>,
    pub thermals: Option<bool>,
}

impl EpadCommon {
    fn parse(node: &XmlNode) -> Result<EpadCommon> {
        Ok(EpadCommon {
            name: req_string(node, "name")?,
            x: req_coord(node, "x")?,
            y: req_coord(node, "y")?,
            rot: opt_rot(node, "rot"),
            stop: opt_bool(node, "stop")?,
            thermals: opt_bool(node, "thermals")?,
        })
    }
}

pub const PAD_UNDEF: i32 = -1;
pub const PAD_SQUARE: i32 = 0;
pub const PAD_ROUND: i32 = 1;
pub const PAD_OCTAGON: i32 = 2;
pub const PAD_LONG: i32 = 3;
pub const PAD_OFFSET: i32 = 4;

#[derive(Debug, Clone, PartialEq)]
pub struct Epad {
    pub common: EpadCommon,
    pub drill: Option<Ecoord>,
    pub diameter: Option<Ecoord>,
    pub shape: Option<i32>,
    pub first: Option<bool>,
}

impl Epad {
    pub fn parse(node: &XmlNode) -> Result<Epad> {
        let common = EpadCommon::parse(node)?;
        let drill = opt_coord(node, "drill")?;
        let diameter = opt_coord(node, "diameter")?;
        let shape = match optional(node, "shape") {
            Some("square") => Some(PAD_SQUARE),
            Some("round") => Some(PAD_ROUND),
            Some("octagon") => Some(PAD_OCTAGON),
            Some("long") => Some(PAD_LONG),
            Some("offset") => Some(PAD_OFFSET),
            _ => None,
        };
        Ok(Epad { common, drill, diameter, shape, first: opt_bool(node, "first")? })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Esmd {
    pub common: EpadCommon,
    pub dx: Ecoord,
    pub dy: Ecoord,
    pub layer: i32,
    pub roundness: Option<i32>,
    pub cream: Option<bool>,
}

impl Esmd {
    pub fn parse(node: &XmlNode) -> Result<Esmd> {
        let common = EpadCommon::parse(node)?;
        Ok(Esmd {
            common,
            dx: req_coord(node, "dx")?,
            dy: req_coord(node, "dy")?,
            layer: req_int(node, "layer")?,
            roundness: opt_int(node, "roundness")?,
            cream: opt_bool(node, "cream")?,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Evertex {
    pub x: Ecoord,
    pub y: Ecoord,
    pub curve: Option<f64>,
}

impl Evertex {
    pub fn parse(node: &XmlNode) -> Result<Evertex> {
        Ok(Evertex { x: req_coord(node, "x")?, y: req_coord(node, "y")?, curve: opt_double(node, "curve")? })
    }
}

pub const POUR_SOLID: i32 = 0;
pub const POUR_HATCH: i32 = 1;
pub const POUR_CUTOUT: i32 = 2;
pub const POLYGON_MAX_PRIORITY: i32 = 6;

#[derive(Debug, Clone, PartialEq)]
pub struct Epolygon {
    pub width: Ecoord,
    pub layer: i32,
    pub spacing: Option<Ecoord>,
    pub pour: i32,
    pub isolate: Option<Ecoord>,
    pub orphans: Option<bool>,
    pub thermals: Option<bool>,
    pub rank: Option<i32>,
    pub vertices: Vec<Evertex>,
}

impl Epolygon {
    pub fn parse(node: &XmlNode) -> Result<Epolygon> {
        let width = req_coord(node, "width")?;
        let layer = req_int(node, "layer")?;
        let spacing = opt_coord(node, "spacing")?;
        let isolate = opt_coord(node, "isolate")?;
        let pour = match optional(node, "pour") {
            Some("hatch") => POUR_HATCH,
            Some("cutout") => POUR_CUTOUT,
            _ => POUR_SOLID,
        };
        let orphans = opt_bool(node, "orphans")?;
        let thermals = opt_bool(node, "thermals")?;
        let rank = opt_int(node, "rank")?;
        let vertices = node.children.iter().filter(|c| c.name == "vertex").map(Evertex::parse).collect::<Result<Vec<_>>>()?;
        Ok(Epolygon { width, layer, spacing, pour, isolate, orphans, thermals, rank, vertices })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Ehole {
    pub x: Ecoord,
    pub y: Ecoord,
    pub drill: Ecoord,
}

impl Ehole {
    pub fn parse(node: &XmlNode) -> Result<Ehole> {
        Ok(Ehole { x: req_coord(node, "x")?, y: req_coord(node, "y")?, drill: req_coord(node, "drill")? })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Eelement {
    pub attributes: BTreeMap<String, Eattr>,
    pub name: String,
    pub library: String,
    pub library_urn: Option<Eurn>,
    pub package: String,
    pub value: String,
    pub x: Ecoord,
    pub y: Ecoord,
    pub locked: Option<bool>,
    pub smashed: Option<bool>,
    pub rot: Option<Erot>,
}

impl Eelement {
    pub fn parse(node: &XmlNode) -> Result<Eelement> {
        let name = req_string(node, "name")?;
        let library = req_string(node, "library")?;
        let value = req_string(node, "value")?;
        let package = replace_illegal_file_name_chars(required(node, "package")?, '_');
        let x = req_coord(node, "x")?;
        let y = req_coord(node, "y")?;
        let library_urn = opt_urn(node, "library_urn");
        let locked = opt_bool(node, "locked")?;
        let smashed = opt_bool(node, "smashed")?;
        let rot = opt_rot(node, "rot");
        let mut attributes = BTreeMap::new();
        for child in &node.children {
            if child.name == "attribute" {
                let attr = Eattr::parse(child)?;
                attributes.insert(attr.name.clone(), attr);
            } else if child.name == "variant" {
                req_string(child, "name")?;
                opt_bool(child, "populate")?;
            }
        }
        Ok(Eelement { attributes, name, library, library_urn, package, value, x, y, locked, smashed, rot })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Elayer {
    pub number: i32,
    pub name: String,
    pub color: i32,
    pub fill: i32,
    pub visible: Option<bool>,
    pub active: Option<bool>,
}

impl Elayer {
    pub fn parse(node: &XmlNode) -> Result<Elayer> {
        Ok(Elayer {
            number: req_int(node, "number")?,
            name: req_string(node, "name")?,
            color: req_int(node, "color")?,
            fill: req_int(node, "fill")?,
            visible: opt_bool(node, "visible")?,
            active: opt_bool(node, "active")?,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Eclass {
    pub number: String,
    pub name: String,
    pub width: Option<Ecoord>,
    pub drill: Option<Ecoord>,
    pub clearance_map: BTreeMap<String, Ecoord>,
}

impl Eclass {
    pub fn parse(node: &XmlNode) -> Result<Eclass> {
        let number = req_string(node, "number")?;
        let name = req_string(node, "name")?;
        let width = opt_coord(node, "width")?;
        let drill = opt_coord(node, "drill")?;
        let mut clearance_map = BTreeMap::new();
        for child in node.children.iter().filter(|c| c.name == "clearance") {
            let to = req_string(child, "class")?;
            let value = req_coord(child, "value")?;
            clearance_map.insert(to, value);
        }
        Ok(Eclass { number, name, width, drill, clearance_map })
    }
}

pub mod layer {
    pub const TOP: i32 = 1;
    pub const BOTTOM: i32 = 16;
    pub const UNROUTED: i32 = 19;
    pub const DIMENSION: i32 = 20;
    pub const TPLACE: i32 = 21;
    pub const BPLACE: i32 = 22;
    pub const TNAMES: i32 = 25;
    pub const BNAMES: i32 = 26;
    pub const TVALUES: i32 = 27;
    pub const BVALUES: i32 = 28;
    pub const TSTOP: i32 = 29;
    pub const BSTOP: i32 = 30;
    pub const TCREAM: i32 = 31;
    pub const BCREAM: i32 = 32;
    pub const TFINISH: i32 = 33;
    pub const BFINISH: i32 = 34;
    pub const TGLUE: i32 = 35;
    pub const BGLUE: i32 = 36;
    pub const TTEST: i32 = 37;
    pub const BTEST: i32 = 38;
    pub const TKEEPOUT: i32 = 39;
    pub const BKEEPOUT: i32 = 40;
    pub const TRESTRICT: i32 = 41;
    pub const BRESTRICT: i32 = 42;
    pub const VRESTRICT: i32 = 43;
    pub const DRILLS: i32 = 44;
    pub const HOLES: i32 = 45;
    pub const MILLING: i32 = 46;
    pub const MEASURES: i32 = 47;
    pub const DOCUMENT: i32 = 48;
    pub const REFERENCELC: i32 = 49;
    pub const REFERENCELS: i32 = 50;
    pub const TDOCU: i32 = 51;
    pub const BDOCU: i32 = 52;
    pub const NETS: i32 = 91;
    pub const BUSSES: i32 = 92;
    pub const PINS: i32 = 93;
    pub const SYMBOLS: i32 = 94;
    pub const NAMES: i32 = 95;
    pub const VALUES: i32 = 96;
    pub const INFO: i32 = 97;
    pub const GUIDE: i32 = 98;
    pub const USERLAYER1: i32 = 160;
    pub const USERLAYER2: i32 = 161;
    pub const USERDRAWINGS: i32 = 162;
    pub const USERMARGIN: i32 = 163;
    pub const USER1: i32 = 170;
    pub const USER2: i32 = 171;
    pub const USER3: i32 = 172;
    pub const USER4: i32 = 173;
    pub const USER5: i32 = 174;
    pub const USER6: i32 = 175;
    pub const USER7: i32 = 176;
    pub const USER8: i32 = 177;
    pub const USER9: i32 = 178;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coordinates_round_like_sscanf() {
        assert_eq!(Ecoord::parse("1.27", EagleUnit::Mm).unwrap().value, 1_270_000);
        assert_eq!(Ecoord::parse("-0.5", EagleUnit::Mm).unwrap().value, -500_000);
        assert_eq!(Ecoord::parse("0.0000001234", EagleUnit::Mm).unwrap().value, 0);
        assert_eq!(Ecoord::parse("10", EagleUnit::Mil).unwrap().value, 254_000);
        assert_eq!(Ecoord::parse("2.54001", EagleUnit::Mm).unwrap().value, 2_540_010);
    }

    #[test]
    fn interpret_text_turns_bangs_into_overbars() {
        assert_eq!(interpret_text("!RESET!"), "~RESET~");
        assert_eq!(interpret_text(">NAME"), "${REFERENCE}");
        assert_eq!(interpret_text(">FOO "), "${FOO}");
        assert_eq!(interpret_text("a\\!b"), "a!b");
    }
}
