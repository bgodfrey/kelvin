// Port of KiCad 10.0.8 eeschema/sch_io/kicad_sexpr/sch_io_kicad_sexpr_parser.cpp (shared helpers),
// common/stroke_params.cpp (STROKE_PARAMS_PARSER) and common/string_utils.cpp (ConvertToNewOverbarNotation).

use std::collections::HashSet;

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sexpr::{List, Node};

use super::SchError;
use super::common::{Color, EdaText, Fill, FillType, HAlign, LineStyle, Stroke, VAlign, kiid_from_string};
use super::format::{IU_PER_MM, ki_round};

pub type R<T> = Result<T, SchError>;

pub fn parse_err(offset: usize, message: impl Into<String>) -> SchError {
    SchError::Parse { offset, message: message.into() }
}

pub fn expect_list<'b, 'a>(node: &'b Node<'a>) -> R<&'b List<'a>> {
    node.as_list().ok_or_else(|| parse_err(node.span().start, "Expecting ("))
}

pub fn token<'a>(node: &Node<'a>) -> Option<&'a str> {
    match node {
        Node::Atom(atom) if !atom.quoted => Some(atom.raw),
        _ => None,
    }
}

fn arg<'b, 'a>(list: &'b List<'a>, index: usize) -> R<&'b Node<'a>> {
    list.args().get(index).ok_or_else(|| parse_err(list.span.end.saturating_sub(1), format!("Expecting argument {} of {}", index + 1, list.name())))
}

pub fn string_arg(list: &List<'_>, index: usize) -> R<String> {
    let node = arg(list, index)?;
    node.as_atom().map(|atom| atom.text().into_owned()).ok_or_else(|| parse_err(node.span().start, "Expecting symbol"))
}

pub fn raw_arg<'a>(list: &List<'a>, index: usize) -> R<&'a str> {
    let node = arg(list, index)?;
    node.as_atom().map(|atom| atom.raw).ok_or_else(|| parse_err(node.span().start, "Expecting symbol"))
}

pub fn f64_arg(list: &List<'_>, index: usize) -> R<f64> {
    let node = arg(list, index)?;
    node.as_atom()
        .filter(|atom| !atom.quoted)
        .and_then(|atom| atom.raw.parse::<f64>().ok())
        .ok_or_else(|| parse_err(node.span().start, "Expecting number"))
}

pub fn int_arg(list: &List<'_>, index: usize) -> R<i32> {
    let node = arg(list, index)?;
    let raw = node.as_atom().filter(|atom| !atom.quoted).map(|atom| atom.raw).unwrap_or("");
    if raw.parse::<f64>().is_err() {
        return Err(parse_err(node.span().start, "Expecting number"));
    }
    Ok(strtol(raw))
}

pub fn strtol(text: &str) -> i32 {
    let bytes = text.trim_start().as_bytes();
    let (negative, digits) = match bytes.first() {
        Some(b'-') => (true, &bytes[1..]),
        Some(b'+') => (false, &bytes[1..]),
        _ => (false, bytes),
    };
    let mut value: i64 = 0;
    for &b in digits.iter().take_while(|b| b.is_ascii_digit()) {
        value = (value * 10 + (b - b'0') as i64).min(i64::from(i32::MAX) + 1);
    }
    let value = if negative { -value } else { value };
    value.clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

#[allow(clippy::approx_constant)]
pub fn iu_arg(list: &List<'_>, index: usize) -> R<i32> {
    let limit = i32::MAX as f64 * 0.7071;
    Ok(ki_round((f64_arg(list, index)? * IU_PER_MM).clamp(-limit, limit)))
}

pub fn xy_arg(list: &List<'_>, index: usize) -> R<V2> {
    Ok(V2::new(iu_arg(list, index)?, iu_arg(list, index + 1)?))
}

pub fn bool_arg(list: &List<'_>, index: usize) -> R<bool> {
    let node = arg(list, index)?;
    match token(node) {
        Some("yes") => Ok(true),
        Some("no") => Ok(false),
        _ => Err(parse_err(node.span().start, "Expecting yes or no")),
    }
}

pub fn maybe_absent_bool(node: &Node<'_>, default: bool) -> R<bool> {
    match node {
        Node::Atom(_) => Ok(default),
        Node::List(list) if list.args().is_empty() => Ok(default),
        Node::List(list) => bool_arg(list, 0),
    }
}

pub fn color_args(list: &List<'_>, index: usize) -> R<Color> {
    Ok(Color {
        r: int_arg(list, index)? as f64 / 255.0,
        g: int_arg(list, index + 1)? as f64 / 255.0,
        b: int_arg(list, index + 2)? as f64 / 255.0,
        a: f64_arg(list, index + 3)?.clamp(0.0, 1.0),
    })
}

pub fn child_lists<'b, 'a>(list: &'b List<'a>) -> impl Iterator<Item = R<&'b List<'a>>> {
    list.args().iter().map(expect_list)
}

pub fn parse_stroke(list: &List<'_>, stroke: &mut Stroke) -> R<()> {
    for child in child_lists(list) {
        let child = child?;
        match child.name() {
            "width" => stroke.width = ki_round(f64_arg(child, 0)? * IU_PER_MM),
            "type" => {
                stroke.style = match child.args().first().and_then(token) {
                    Some("dash") => LineStyle::Dash,
                    Some("dot") => LineStyle::Dot,
                    Some("dash_dot") => LineStyle::DashDot,
                    Some("dash_dot_dot") => LineStyle::DashDotDot,
                    Some("solid") => LineStyle::Solid,
                    Some("default") => LineStyle::Default,
                    _ => return Err(parse_err(child.span.start, "Expecting solid, dash, dash_dot, dash_dot_dot, dot or default")),
                }
            }
            "color" => stroke.color = stroke_color_args(child)?,
            _ => return Err(parse_err(child.span.start, "Expecting width, type, or color")),
        }
    }
    Ok(())
}

fn stroke_color_args(list: &List<'_>) -> R<Color> {
    let atoi = |index: usize| -> R<f64> {
        f64_arg(list, index)?;
        Ok(strtol(raw_arg(list, index)?) as f64 / 255.0)
    };
    Ok(Color { r: atoi(0)?, g: atoi(1)?, b: atoi(2)?, a: f64_arg(list, 3)?.clamp(0.0, 1.0) })
}

pub fn parse_fill(list: &List<'_>) -> R<Fill> {
    let mut fill = Fill::default();
    for child in child_lists(list) {
        let child = child?;
        match child.name() {
            "type" => {
                fill.kind = match child.args().first().and_then(token) {
                    Some("none") => FillType::None,
                    Some("outline") => FillType::Outline,
                    Some("background") => FillType::Background,
                    Some("color") => FillType::Color,
                    Some("hatch") => FillType::Hatch,
                    Some("reverse_hatch") => FillType::ReverseHatch,
                    Some("cross_hatch") => FillType::CrossHatch,
                    _ => {
                        return Err(parse_err(
                            child.span.start,
                            "Expecting none, outline, hatch, reverse_hatch, cross_hatch, color or background",
                        ));
                    }
                }
            }
            "color" => fill.color = color_args(child, 0)?,
            _ => return Err(parse_err(child.span.start, "Expecting type or color")),
        }
    }
    Ok(fill)
}

pub fn parse_header<'b, 'a>(root: &'b List<'a>, default_version: i32) -> R<(i32, &'b [Node<'a>])> {
    let args = root.args();
    let first = args.first().ok_or_else(|| parse_err(root.span.start, "Expecting ("))?;
    let first = expect_list(first)?;
    if first.name() == "version" {
        Ok((strtol(&string_arg(first, 0)?), &args[1..]))
    } else {
        Ok((default_version, args))
    }
}

pub struct Reader {
    pub version: i32,
    pub generator_version: String,
    uuids: HashSet<Kiid>,
}

impl Reader {
    pub fn new(version: i32) -> Reader {
        Reader { version, generator_version: String::new(), uuids: HashSet::new() }
    }

    pub fn kiid(&mut self, list: &List<'_>, index: usize) -> R<Kiid> {
        let mut id = kiid_from_string(&string_arg(list, index)?);
        while self.uuids.contains(&id) {
            id.increment();
        }
        self.uuids.insert(id);
        Ok(id)
    }

    pub fn plain_kiid(&self, list: &List<'_>, index: usize) -> R<Kiid> {
        Ok(kiid_from_string(&string_arg(list, index)?))
    }

    pub fn legacy_empty(&self, list: &List<'_>, index: usize) -> R<String> {
        if self.version < 20250318 && raw_arg(list, index)? == "~" { Ok(String::new()) } else { string_arg(list, index) }
    }

    pub fn parse_eda_text(&self, list: &List<'_>, text: &mut EdaText, convert_overbar: bool, enforce_min_size: bool) -> R<()> {
        if convert_overbar && self.version < 20210606 {
            text.text = convert_to_new_overbar_notation(&text.text);
        }
        text.h_align = HAlign::Center;
        text.v_align = VAlign::Center;
        for node in list.args() {
            let (name, child) = match node {
                Node::List(child) => (child.name(), Some(child)),
                Node::Atom(_) => (token(node).unwrap_or(""), None),
            };
            match name {
                "font" => {
                    let Some(font) = child else { return Err(parse_err(node.span().start, "Expecting (")) };
                    self.parse_font(font, text, enforce_min_size)?;
                }
                "justify" => {
                    let Some(justify) = child else { return Err(parse_err(node.span().start, "Expecting (")) };
                    for item in justify.args() {
                        match token(item) {
                            Some("left") => text.h_align = HAlign::Left,
                            Some("right") => text.h_align = HAlign::Right,
                            Some("top") => text.v_align = VAlign::Top,
                            Some("bottom") => text.v_align = VAlign::Bottom,
                            Some("mirror") => {}
                            _ => return Err(parse_err(item.span().start, "Expecting left, right, top, bottom, or mirror")),
                        }
                    }
                }
                "href" => {
                    let Some(href) = child else { return Err(parse_err(node.span().start, "Expecting (")) };
                    let link = string_arg(href, 0)?;
                    if !validate_hyperlink(&link) {
                        return Err(parse_err(href.span.start, format!("Invalid hyperlink url '{link}'")));
                    }
                    text.hyperlink = link;
                }
                "hide" => text.visible = !maybe_absent_bool(node, true)?,
                _ => return Err(parse_err(node.span().start, "Expecting font, justify, hide or href")),
            }
        }
        Ok(())
    }

    fn parse_font(&self, font: &List<'_>, text: &mut EdaText, enforce_min_size: bool) -> R<()> {
        for node in font.args() {
            let (name, child) = match node {
                Node::List(child) => (child.name(), Some(child)),
                Node::Atom(_) => (token(node).unwrap_or(""), None),
            };
            let need = || child.ok_or_else(|| parse_err(node.span().start, "Expecting ("));
            match name {
                "face" => text.resolve_font(&string_arg(need()?, 0)?),
                "size" => {
                    let size = need()?;
                    let height = iu_arg(size, 0)?;
                    let width = iu_arg(size, 1)?;
                    text.set_text_size(V2::new(width, height), enforce_min_size);
                }
                "thickness" => text.thickness = iu_arg(need()?, 0)?,
                "bold" => text.bold = maybe_absent_bool(node, true)?,
                "italic" => text.italic = maybe_absent_bool(node, true)?,
                "color" => text.color = color_args(need()?, 0)?,
                "line_spacing" => text.line_spacing = f64_arg(need()?, 0)?,
                _ => return Err(parse_err(node.span().start, "Expecting face, size, thickness, line_spacing, bold, or italic")),
            }
        }
        text.thickness = crate::backplane::migrated_text_thickness(self.version, text.thickness, text.bold, crate::font::is_stroke(&text.font));
        Ok(())
    }
}

fn validate_hyperlink(url: &str) -> bool {
    if url.is_empty() || url.starts_with('#') {
        return true;
    }
    match url.find(':') {
        Some(at) if at > 0 => {
            let scheme = &url[..at];
            scheme.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
                && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        }
        _ => false,
    }
}

pub fn convert_to_new_overbar_notation(old: &str) -> String {
    if old == "~" {
        return old.to_string();
    }
    let chars: Vec<char> = old.chars().collect();
    let mut out = String::with_capacity(old.len());
    let mut in_overbar = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '~' {
            let next = chars.get(i + 1).copied();
            if next == Some('~') {
                if chars.get(i + 2) == Some(&'{') {
                    out.push_str("~~{}");
                    i += 1;
                    continue;
                }
                out.push('~');
                i += 2;
                continue;
            } else if next == Some('{') {
                return old.to_string();
            } else {
                out.push_str(if in_overbar { "}" } else { "~{" });
                in_overbar = !in_overbar;
                i += 1;
                continue;
            }
        } else if matches!(c, ' ' | '}' | ')') && in_overbar {
            out.push('}');
            in_overbar = false;
        }
        out.push(c);
        i += 1;
    }
    if in_overbar {
        out.push('}');
    }
    out
}
