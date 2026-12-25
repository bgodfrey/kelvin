// Port of KiCad 10.0.8 common/font/font.cpp.
use super::attributes::{HAlign, Metrics, TextAttributes, TextStyle, VAlign};
use crate::geom::box2::Box2I;
use super::geometry::{ki_round, Angle, V2D};
use super::glyph::{Glyph, StrokeGlyph};
use super::markup::{self, Node, NodeKind};
use super::outline::OutlineFont;
use super::stroke::{StrokeFont, TextRun};
use crate::geom::V2;
use std::sync::Arc;

#[derive(Clone)]
pub enum Font {
    Stroke(&'static StrokeFont),
    Outline(Arc<OutlineFont>),
}

#[derive(Debug, Clone, Copy)]
pub struct Placement {
    pub size: V2,
    pub angle: Angle,
    pub mirror: bool,
    pub origin: V2,
}

pub fn split_lines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for c in text.chars() {
        if c == '\n' {
            lines.push(std::mem::take(&mut current));
        } else {
            current.push(c);
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

fn bar_glyph(start: V2D, end: V2D, placement: &Placement) -> Glyph {
    let bar = StrokeGlyph::from_segment(start, end);
    Glyph::Stroke(bar.transform(V2D::new(1.0, 1.0), V2::ZERO, 0.0, placement.angle, placement.mirror, placement.origin))
}

impl Font {
    pub fn is_stroke(&self) -> bool {
        matches!(self, Font::Stroke(_))
    }

    pub fn is_outline(&self) -> bool {
        matches!(self, Font::Outline(_))
    }

    pub fn interline(&self, glyph_height: f64, metrics: &Metrics) -> f64 {
        match self {
            Font::Stroke(font) => font.interline(glyph_height, metrics),
            Font::Outline(font) => font.interline(glyph_height, metrics),
        }
    }

    pub fn super_sub_size_multiplier(&self) -> f64 {
        match self {
            Font::Stroke(font) => font.super_sub_size_multiplier(),
            Font::Outline(font) => font.super_sub_size_multiplier(),
        }
    }

    pub fn super_sub_baseline_offset(&self, style: TextStyle) -> f64 {
        match self {
            Font::Stroke(font) => font.super_sub_baseline_offset(style),
            Font::Outline(font) => font.super_sub_baseline_offset(style),
        }
    }

    pub fn get_text_as_glyphs(&self, glyphs: Option<&mut Vec<Glyph>>, text: &str, placement: &Placement, position: V2, style: TextStyle) -> TextRun {
        match self {
            Font::Stroke(font) => font.get_text_as_glyphs(glyphs, text, placement.size, position, placement.angle, placement.mirror, placement.origin, style),
            Font::Outline(font) => font.get_text_as_glyphs(glyphs, text, placement.size, position, placement.angle, placement.mirror, placement.origin, style),
        }
    }

    fn draw_markup_node(&self, mut bounding_box: Option<&mut Box2I>, mut glyphs: Option<&mut Vec<Glyph>>, node: &Node, position: V2, placement: &Placement, style: TextStyle, metrics: &Metrics) -> V2 {
        let mut next_position = position;
        let mut draw_underline = false;
        let mut draw_overbar = false;
        let mut text_style = style;
        if !node.is_root() {
            match node.kind {
                NodeKind::Subscript => text_style = text_style.with(TextStyle::SUBSCRIPT),
                NodeKind::Superscript => text_style = text_style.with(TextStyle::SUPERSCRIPT),
                _ => {}
            }
            if node.kind == NodeKind::Overbar {
                draw_overbar = true;
            }
            if style.underline() {
                draw_underline = true;
            }
            if node.has_content() {
                let run = self.get_text_as_glyphs(glyphs.as_deref_mut(), node.text(), placement, next_position, text_style);
                next_position = run.next;
                if let Some(bounding_box) = bounding_box.as_deref_mut() {
                    bounding_box.merge(&run.bounding_box.geom());
                }
            }
        }
        for child in &node.children {
            next_position = self.draw_markup_node(bounding_box.as_deref_mut(), glyphs.as_deref_mut(), child, next_position, placement, text_style, metrics);
        }
        let bar_trim = f64::from(placement.size.x) * 0.1;
        if draw_underline {
            let offset = metrics.underline_vertical_position(f64::from(placement.size.y));
            if let Some(glyphs) = glyphs.as_deref_mut() {
                let start = V2D::new(f64::from(position.x) + bar_trim, f64::from(position.y) - offset);
                let end = V2D::new(f64::from(next_position.x) - bar_trim, f64::from(next_position.y) - offset);
                glyphs.push(bar_glyph(start, end, placement));
            }
        }
        if draw_overbar {
            let offset = metrics.overbar_vertical_position(f64::from(placement.size.y));
            if let Some(glyphs) = glyphs {
                let start = V2D::new(f64::from(position.x) + bar_trim, f64::from(position.y) - offset);
                let end = V2D::new(f64::from(next_position.x) - bar_trim, f64::from(next_position.y) - offset);
                glyphs.push(bar_glyph(start, end, placement));
            }
        }
        next_position
    }

    pub fn draw_markup(&self, bounding_box: Option<&mut Box2I>, glyphs: Option<&mut Vec<Glyph>>, text: &str, position: V2, placement: &Placement, style: TextStyle, metrics: &Metrics) -> V2 {
        let root = markup::parse(text);
        self.draw_markup_node(bounding_box, glyphs, &root, position, placement, style, metrics)
    }

    fn bounding_box_single_line(&self, text: &str, position: V2, size: V2, italic: bool, metrics: &Metrics) -> V2 {
        let style = TextStyle(if italic { TextStyle::ITALIC } else { 0 });
        let placement = Placement { size, angle: Angle::ZERO, mirror: false, origin: V2::ZERO };
        self.draw_markup(None, None, text, position, &placement, style, metrics)
    }

    pub fn get_line_positions(&self, text: &str, position: V2, attrs: &TextAttributes, metrics: &Metrics) -> (Vec<String>, Vec<V2>, Vec<V2>) {
        let lines = split_lines(text);
        let interline = (self.interline(f64::from(attrs.size.y), metrics) * attrs.line_spacing) as i32;
        let mut extents = Vec::with_capacity(lines.len());
        let mut height: i32 = 0;
        for (i, line) in lines.iter().enumerate() {
            let pos = V2::new(position.x, position.y + i as i32 * interline);
            let end = self.bounding_box_single_line(line, pos, attrs.size, attrs.italic, metrics);
            extents.push(end - pos);
            if i == 0 {
                height = (f64::from(height) + f64::from(attrs.size.y) * 1.17) as i32;
            } else {
                height += interline;
            }
        }
        let mut offset = V2::new(0, attrs.size.y);
        if self.is_stroke() {
            offset.x = (f64::from(offset.x) + f64::from(attrs.stroke_width) / 1.52) as i32;
            offset.y = (f64::from(offset.y) - f64::from(attrs.stroke_width) * 0.052) as i32;
        }
        match attrs.valign {
            VAlign::Top => {}
            VAlign::Center => offset.y -= height / 2,
            VAlign::Bottom => offset.y -= height,
        }
        let mut positions = Vec::with_capacity(lines.len());
        for (i, line_size) in extents.iter().enumerate() {
            let mut line_offset = offset;
            line_offset.y += i as i32 * interline;
            match attrs.halign {
                HAlign::Left => {}
                HAlign::Center => line_offset.x = -line_size.x / 2,
                HAlign::Right => line_offset.x = -(line_size.x + offset.x),
            }
            positions.push(position + line_offset);
        }
        (lines, positions, extents)
    }

    pub fn draw(&self, text: &str, position: V2, cursor: V2, attrs: &TextAttributes, metrics: &Metrics) -> Vec<Glyph> {
        let mut glyphs = Vec::new();
        if text.is_empty() {
            return glyphs;
        }
        let (lines, positions, _) = self.get_line_positions(text, position - cursor, attrs, metrics);
        let mut style = TextStyle(0);
        if attrs.italic {
            style = style.with(TextStyle::ITALIC);
        }
        if attrs.underlined {
            style = style.with(TextStyle::UNDERLINE);
        }
        let placement = Placement { size: attrs.size, angle: attrs.angle, mirror: attrs.mirrored, origin: position };
        for (line, line_position) in lines.iter().zip(&positions) {
            self.draw_markup(None, Some(&mut glyphs), line, *line_position, &placement, style, metrics);
        }
        glyphs
    }

    pub fn get_lines_as_glyphs(&self, text: &str, position: V2, attrs: &TextAttributes, metrics: &Metrics) -> Vec<Glyph> {
        let mut glyphs = Vec::new();
        let (lines, positions, _) = self.get_line_positions(text, position, attrs, metrics);
        let style = TextStyle(if attrs.italic { TextStyle::ITALIC } else { 0 });
        let placement = Placement { size: attrs.size, angle: attrs.angle, mirror: attrs.mirrored, origin: position };
        for (line, line_position) in lines.iter().zip(&positions) {
            self.draw_markup(None, Some(&mut glyphs), line, *line_position, &placement, style, metrics);
        }
        glyphs
    }

    pub fn string_boundary_limits(&self, text: &str, size: V2, thickness: i32, bold: bool, italic: bool, metrics: &Metrics) -> V2 {
        let mut bounding_box = Box2I::default();
        let mut style = TextStyle(0);
        if bold {
            style = style.with(TextStyle::BOLD);
        }
        if italic {
            style = style.with(TextStyle::ITALIC);
        }
        let placement = Placement { size, angle: Angle::ZERO, mirror: false, origin: V2::ZERO };
        self.draw_markup(Some(&mut bounding_box), None, text, V2::ZERO, &placement, style, metrics);
        if self.is_stroke() {
            bounding_box.inflate_by(ki_round(f64::from(thickness) * 1.5));
        }
        V2::new(bounding_box.width() as i32, bounding_box.height() as i32)
    }

    pub fn get_aligned_draw_position(&self, text: &str, anchor: V2, attrs: &TextAttributes, metrics: &Metrics) -> V2 {
        let (_, positions, _) = self.get_line_positions(text, anchor, attrs, metrics);
        positions.first().copied().unwrap_or(anchor)
    }

    fn word_width(&self, text: &str, size: V2, style: TextStyle) -> i32 {
        let placement = Placement { size, angle: Angle::ZERO, mirror: false, origin: V2::ZERO };
        self.get_text_as_glyphs(None, text, &placement, V2::ZERO, style).next.x
    }

    fn wordbreak_markup_node(&self, words: &mut Vec<(String, i32)>, node: &Node, size: V2, style: TextStyle, inside_markup: bool) {
        let mut text_style = style;
        if !node.is_root() {
            let mut escape_char = None;
            match node.kind {
                NodeKind::Subscript => {
                    escape_char = Some('_');
                    text_style = TextStyle(TextStyle::SUBSCRIPT);
                }
                NodeKind::Superscript => {
                    escape_char = Some('^');
                    text_style = TextStyle(TextStyle::SUPERSCRIPT);
                }
                _ => {}
            }
            if node.kind == NodeKind::Overbar {
                escape_char = Some('~');
                text_style = text_style.with(TextStyle::OVERBAR);
            }
            if let Some(escape_char) = escape_char {
                let mut word = format!("{escape_char}{{");
                let mut width = 0;
                if node.has_content() {
                    width += self.word_width(node.text(), size, text_style);
                    word.push_str(node.text());
                }
                let mut child_words = Vec::new();
                for child in &node.children {
                    self.wordbreak_markup_node(&mut child_words, child, size, text_style, true);
                }
                for (child_word, child_width) in child_words {
                    word.push_str(&child_word);
                    width += child_width;
                }
                word.push('}');
                words.push((word, width));
                return;
            } else if inside_markup {
                let content = node.text().to_string();
                let width = self.word_width(&content, size, text_style);
                words.push((content, width));
            } else {
                for word in node.text().split_inclusive(' ') {
                    let chars = word.trim_end_matches([' ', '\t', '\n', '\r']);
                    let width = self.word_width(if chars.is_empty() { word } else { chars }, size, text_style);
                    words.push((word.to_string(), width));
                }
            }
        }
        for child in &node.children {
            self.wordbreak_markup_node(words, child, size, text_style, inside_markup);
        }
    }

    pub fn linebreak_text(&self, text: &str, column_width: i32, size: V2, thickness: i32, bold: bool, italic: bool) -> String {
        let mut style = TextStyle(0);
        if bold {
            style = style.with(TextStyle::BOLD);
        }
        if italic {
            style = style.with(TextStyle::ITALIC);
        }
        let space_width = self.word_width(" ", size, style);
        let text_lines = split_lines(text);
        let mut result = String::new();
        for (ii, line) in text_lines.iter().enumerate() {
            let mut markup_words = Vec::new();
            self.wordbreak_markup_node(&mut markup_words, &markup::parse(line), size, style, false);
            let mut words: Vec<(String, i32)> = Vec::new();
            for (run, run_width) in markup_words {
                match words.last_mut() {
                    Some(last) if !last.0.ends_with(' ') => {
                        last.0.push_str(&run);
                        last.1 += run_width;
                    }
                    _ => words.push((run, run_width)),
                }
            }
            let mut bury_mode = false;
            let mut line_width = 0;
            let mut pending_spaces = String::new();
            for (word, word_width) in &words {
                let mut pending_space_width = pending_spaces.chars().count() as i32 * space_width;
                let overflow = line_width + pending_space_width + word_width > column_width - thickness;
                if overflow && !pending_spaces.is_empty() {
                    result.push('\n');
                    line_width = 0;
                    pending_spaces.clear();
                    pending_space_width = 0;
                    bury_mode = true;
                }
                if word == " " {
                    pending_spaces.push_str(word);
                } else {
                    if bury_mode {
                        bury_mode = false;
                    } else {
                        result.push_str(&pending_spaces);
                        line_width += pending_space_width;
                    }
                    if let Some(stripped) = word.strip_suffix(' ') {
                        result.push_str(stripped);
                        pending_spaces = " ".to_string();
                    } else {
                        result.push_str(word);
                        pending_spaces.clear();
                    }
                    line_width += word_width;
                }
            }
            if ii != text_lines.len() - 1 {
                result.push('\n');
            }
        }
        result
    }
}
