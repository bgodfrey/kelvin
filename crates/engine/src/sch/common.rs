// Port of KiCad 10.0.8 include/stroke_params.h, common/eda_text.cpp (persisted state), common/lib_id.cpp and common/kiid.cpp (KIID_PATH).

use crate::geom::V2;
use crate::kiid::Kiid;

use super::format::mils_to_iu;

pub const DEFAULT_SIZE_TEXT_MILS: f64 = 50.0;
pub const DEFAULT_LINE_WIDTH_MILS: f64 = 6.0;
pub const DEFAULT_PIN_NAME_OFFSET_MILS: f64 = 20.0;
pub const TEXT_MIN_SIZE_MM: f64 = 0.001;
pub const TEXT_MAX_SIZE_MM: f64 = 250.0;

pub fn default_text_size() -> i32 {
    mils_to_iu(DEFAULT_SIZE_TEXT_MILS)
}

pub fn default_line_width() -> i32 {
    mils_to_iu(DEFAULT_LINE_WIDTH_MILS)
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Color {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

impl Color {
    pub const UNSPECIFIED: Color = Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };
    pub const BLACK: Color = Color { r: 0.0, g: 0.0, b: 0.0, a: 1.0 };
}

pub use crate::pcb::shape::LineStyle;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stroke {
    pub width: i32,
    pub style: LineStyle,
    pub color: Color,
}

impl Stroke {
    pub fn new(width: i32, style: LineStyle) -> Stroke {
        Stroke { width, style, color: Color::UNSPECIFIED }
    }

    pub fn default_line() -> Stroke {
        Stroke::new(default_line_width(), LineStyle::Default)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FillType {
    None,
    Outline,
    Background,
    Color,
    Hatch,
    ReverseHatch,
    CrossHatch,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fill {
    pub kind: FillType,
    pub color: Color,
}

impl Default for Fill {
    fn default() -> Fill {
        Fill { kind: FillType::None, color: Color::UNSPECIFIED }
    }
}

pub use crate::font::{HAlign, VAlign};

#[derive(Debug, Clone, PartialEq)]
pub struct EdaText {
    pub text: String,
    pub pos: V2,
    pub size: V2,
    pub thickness: i32,
    pub bold: bool,
    pub italic: bool,
    pub color: Color,
    pub line_spacing: f64,
    pub h_align: HAlign,
    pub v_align: VAlign,
    pub mirrored: bool,
    pub multiline: bool,
    pub angle: f64,
    pub visible: bool,
    pub font: String,
    pub hyperlink: String,
}

impl EdaText {
    pub fn new(text: &str) -> EdaText {
        let size = default_text_size();
        EdaText {
            text: text.to_string(),
            pos: V2::ZERO,
            size: V2::new(size, size),
            thickness: 0,
            bold: false,
            italic: false,
            color: Color::UNSPECIFIED,
            line_spacing: 1.0,
            h_align: HAlign::Center,
            v_align: VAlign::Center,
            mirrored: false,
            multiline: true,
            angle: 0.0,
            visible: true,
            font: String::new(),
            hyperlink: String::new(),
        }
    }

    pub fn set_text_size(&mut self, size: V2, enforce_min: bool) {
        self.size = if enforce_min {
            let min = super::format::ki_round(TEXT_MIN_SIZE_MM * super::format::IU_PER_MM);
            let max = super::format::ki_round(TEXT_MAX_SIZE_MM * super::format::IU_PER_MM);
            V2::new(size.x.clamp(min, max), size.y.clamp(min, max))
        } else {
            size
        };
    }

    pub fn is_default_formatting(&self) -> bool {
        !self.mirrored
            && self.h_align == HAlign::Center
            && self.v_align == VAlign::Center
            && self.thickness == 0
            && !self.italic
            && !self.bold
            && !self.multiline
            && self.font.is_empty()
    }

    pub fn resolve_font(&mut self, unresolved: &str) {
        if unresolved.is_empty() {
            return;
        }
        self.font = if unresolved.starts_with(KICAD_FONT_NAME) { KICAD_FONT_NAME.to_string() } else { unresolved.to_string() };
    }
}

pub const KICAD_FONT_NAME: &str = "KiCad Font";

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct LibId {
    pub lib_nickname: String,
    pub item_name: String,
}

impl LibId {
    pub fn parse(text: &str) -> Result<LibId, usize> {
        let (nickname, item) = match text.find(':') {
            Some(at) => (&text[..at], &text[at + 1..]),
            None => ("", text),
        };
        if let Some(at) = item.bytes().position(|b| !is_legal_char(b)) {
            return Err(at);
        }
        Ok(LibId { lib_nickname: nickname.to_string(), item_name: item.to_string() })
    }

    pub fn format(&self) -> String {
        if self.lib_nickname.is_empty() { self.item_name.clone() } else { format!("{}:{}", self.lib_nickname, self.item_name) }
    }

    pub fn is_valid(&self) -> bool {
        !self.item_name.is_empty()
    }

    pub fn fix_illegal_chars(name: &str) -> String {
        name.chars().map(|c| if c.is_ascii() && !is_legal_char(c as u8) { '_' } else { c }).collect()
    }
}

fn is_legal_char(byte: u8) -> bool {
    !matches!(byte, b':' | b'\t' | b'\n' | b'\r' | b'\\' | b'<' | b'>' | b'"')
}

pub fn escape_no_space(text: &str) -> String {
    text.replace(' ', "{space}")
}

pub use crate::font::strings::unescape_string;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct KiidPath(pub Vec<Kiid>);

impl Ord for KiidPath {
    fn cmp(&self, other: &KiidPath) -> std::cmp::Ordering {
        self.0.len().cmp(&other.0.len()).then_with(|| self.0.cmp(&other.0))
    }
}

impl PartialOrd for KiidPath {
    fn partial_cmp(&self, other: &KiidPath) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl KiidPath {
    pub fn parse(text: &str) -> KiidPath {
        KiidPath(text.split('/').filter(|step| !step.is_empty()).map(kiid_from_string).collect())
    }

    pub fn as_string(&self) -> String {
        use std::fmt::Write;
        let mut out = String::with_capacity(self.0.len() * 37);
        for step in &self.0 {
            out.push('/');
            let _ = write!(out, "{step}");
        }
        out
    }

    pub fn make_relative_to(&self, base: &KiidPath) -> KiidPath {
        if base.0.len() > self.0.len() {
            return KiidPath::default();
        }
        match self.0.strip_prefix(base.0.as_slice()) {
            Some(rest) => KiidPath(rest.to_vec()),
            None => self.clone(),
        }
    }
}

pub fn kiid_from_string(text: &str) -> Kiid {
    Kiid::parse(text).unwrap_or_else(Kiid::random)
}

