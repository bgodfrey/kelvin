// Port of KiCad 10.0.8 common/font/text_attributes.cpp, include/font/text_attributes.h, include/font/font_metrics.h and the text style flags of include/font/font.h.
use super::geometry::Angle;
use crate::geom::V2;

pub const ITALIC_TILT: f64 = 1.0 / 8.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TextStyle(pub u32);

impl TextStyle {
    pub const BOLD: u32 = 1;
    pub const ITALIC: u32 = 1 << 1;
    pub const SUBSCRIPT: u32 = 1 << 2;
    pub const SUPERSCRIPT: u32 = 1 << 3;
    pub const OVERBAR: u32 = 1 << 4;
    pub const UNDERLINE: u32 = 1 << 5;

    pub fn bold(self) -> bool {
        self.0 & Self::BOLD != 0
    }

    pub fn italic(self) -> bool {
        self.0 & Self::ITALIC != 0
    }

    pub fn subscript(self) -> bool {
        self.0 & Self::SUBSCRIPT != 0
    }

    pub fn superscript(self) -> bool {
        self.0 & Self::SUPERSCRIPT != 0
    }

    pub fn underline(self) -> bool {
        self.0 & Self::UNDERLINE != 0
    }

    pub fn with(self, flag: u32) -> TextStyle {
        TextStyle(self.0 | flag)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum HAlign {
    #[default]
    Left = -1,
    Center = 0,
    Right = 1,
}

impl HAlign {
    pub fn from_value(value: i32) -> HAlign {
        match value {
            -1 => HAlign::Left,
            1 => HAlign::Right,
            _ => HAlign::Center,
        }
    }

    pub fn flipped(self) -> HAlign {
        match self {
            HAlign::Left => HAlign::Right,
            HAlign::Center => HAlign::Center,
            HAlign::Right => HAlign::Left,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum VAlign {
    Top = -1,
    #[default]
    Center = 0,
    Bottom = 1,
}

impl VAlign {
    pub fn from_value(value: i32) -> VAlign {
        match value {
            -1 => VAlign::Top,
            1 => VAlign::Bottom,
            _ => VAlign::Center,
        }
    }

    pub fn flipped(self) -> VAlign {
        match self {
            VAlign::Top => VAlign::Bottom,
            VAlign::Center => VAlign::Center,
            VAlign::Bottom => VAlign::Top,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    pub interline_pitch: f64,
    pub overbar_height: f64,
    pub underline_offset: f64,
}

impl Metrics {
    pub const DEFAULT: Metrics = Metrics { interline_pitch: 1.68, overbar_height: 1.23, underline_offset: -0.16 };

    pub fn overbar_vertical_position(&self, glyph_height: f64) -> f64 {
        glyph_height * self.overbar_height
    }

    pub fn underline_vertical_position(&self, glyph_height: f64) -> f64 {
        glyph_height * self.underline_offset
    }

    pub fn interline(&self, font_height: f64) -> f64 {
        font_height * self.interline_pitch
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextAttributes {
    pub font_name: String,
    pub halign: HAlign,
    pub valign: VAlign,
    pub angle: Angle,
    pub line_spacing: f64,
    pub stroke_width: i32,
    pub italic: bool,
    pub bold: bool,
    pub underlined: bool,
    pub mirrored: bool,
    pub multiline: bool,
    pub size: V2,
    pub keep_upright: bool,
}

impl Default for TextAttributes {
    fn default() -> TextAttributes {
        TextAttributes {
            font_name: String::new(),
            halign: HAlign::Center,
            valign: VAlign::Center,
            angle: Angle::ZERO,
            line_spacing: 1.0,
            stroke_width: 0,
            italic: false,
            bold: false,
            underlined: false,
            mirrored: false,
            multiline: true,
            size: V2::ZERO,
            keep_upright: false,
        }
    }
}

impl TextAttributes {
    pub fn compare(&self, other: &TextAttributes) -> std::cmp::Ordering {
        self.font_name
            .cmp(&other.font_name)
            .then(self.size.x.cmp(&other.size.x))
            .then(self.size.y.cmp(&other.size.y))
            .then(self.stroke_width.cmp(&other.stroke_width))
            .then(self.angle.degrees.total_cmp(&other.angle.degrees))
            .then(self.line_spacing.total_cmp(&other.line_spacing))
            .then(self.halign.cmp(&other.halign))
            .then(self.valign.cmp(&other.valign))
            .then(self.italic.cmp(&other.italic))
            .then(self.bold.cmp(&other.bold))
            .then(self.underlined.cmp(&other.underlined))
            .then(self.mirrored.cmp(&other.mirrored))
            .then(self.multiline.cmp(&other.multiline))
            .then(self.keep_upright.cmp(&other.keep_upright))
    }
}

