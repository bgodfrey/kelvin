// Port of KiCad 10.0.8 common/eda_text.cpp (GetEffectiveTextPenWidth, GetDrawFont, GetTextBox, GetAttributes) for
// schematic text.

use crate::font::{self, Angle, Font, TextAttributes, TextItem};
use crate::geom::box2::Box2I;
use crate::geom::eda_angle::EdaAngle;
use crate::geom::{V2, V2L};
use crate::sch::common::{EdaText, HAlign, VAlign};

pub fn halign(align: HAlign) -> font::HAlign {
    match align {
        HAlign::Left => font::HAlign::Left,
        HAlign::Center => font::HAlign::Center,
        HAlign::Right => font::HAlign::Right,
    }
}

pub fn valign(align: VAlign) -> font::VAlign {
    match align {
        VAlign::Top => font::VAlign::Top,
        VAlign::Center => font::VAlign::Center,
        VAlign::Bottom => font::VAlign::Bottom,
    }
}

pub fn text_angle(text: &EdaText) -> EdaAngle {
    EdaAngle::degrees(text.angle)
}

pub fn effective_text_pen_width(text: &EdaText, default_pen_width: i32) -> i32 {
    let mut pen_width = text.thickness;
    if pen_width <= 1 {
        pen_width = default_pen_width;
        if text.bold {
            pen_width = font::text::pen_size_for_bold(text.size.x);
        } else if pen_width <= 1 {
            pen_width = font::text::pen_size_for_normal(text.size.x);
        }
    } else {
        pen_width = crate::backplane::bold_pen_width(pen_width, text.bold, font::is_stroke(&text.font));
    }
    font::text::clamp_text_pen_size(pen_width, text.size)
}

pub fn font_name<'a>(text: &'a EdaText, default_font: &'a str) -> &'a str {
    if text.font.is_empty() { default_font } else { &text.font }
}

pub fn draw_font(text: &EdaText, default_font: &str) -> Font {
    font::get_font(font_name(text, default_font), text.bold, text.italic, &[])
}

pub fn attributes(text: &EdaText, default_font: &str) -> TextAttributes {
    TextAttributes {
        font_name: font_name(text, default_font).to_string(),
        halign: halign(text.h_align),
        valign: valign(text.v_align),
        angle: Angle::from_degrees(text.angle),
        line_spacing: text.line_spacing,
        stroke_width: text.thickness,
        italic: text.italic,
        bold: text.bold,
        underlined: false,
        mirrored: text.mirrored,
        multiline: text.multiline,
        size: text.size,
        keep_upright: false,
    }
}

pub fn text_item(text: &EdaText, shown: &str, default_font: &str) -> TextItem {
    TextItem { shown_text: shown.to_string(), draw_pos: text.pos, attributes: attributes(text, default_font) }
}

pub fn to_box(b: font::Box2I) -> Box2I {
    Box2I::new(b.pos, V2L::new(b.width, b.height))
}

pub fn text_box(text: &EdaText, shown: &str, default_font: &str, line: i32, metrics: &font::Metrics) -> Box2I {
    let mut item = text_item(text, shown, default_font);
    item.attributes.stroke_width = text.thickness;
    to_box(item.text_box(line, metrics))
}

pub fn rotate_point(point: V2, centre: V2, angle: EdaAngle) -> V2 {
    crate::geom::trigo::get_rotated_around(point, centre, angle)
}
