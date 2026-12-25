// Port of KiCad 10.0.8 common/eda_text.cpp (pen width, text box, line positions, effective text shape) and common/gr_text.cpp (pen sizes).
use super::attributes::{HAlign, Metrics, TextAttributes, VAlign, ITALIC_TILT};
use super::geometry::{ki_round, rotate_point_i, rotate_point_i_about, Box2I};
use super::glyph::Glyph;
use super::layout::split_lines;
use super::get_font;
use crate::geom::{box2, V2};

pub fn pen_size_for_bold(text_size: i32) -> i32 {
    ki_round(f64::from(text_size) / 5.0)
}

pub fn pen_size_for_normal(text_size: i32) -> i32 {
    ki_round(f64::from(text_size) / 8.0)
}

pub fn clamp_text_pen_size(pen_size: i32, size: V2) -> i32 {
    let size = size.x.abs().min(size.y.abs());
    pen_size.min(ki_round(f64::from(size) * 0.25))
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextItem {
    pub shown_text: String,
    pub draw_pos: V2,
    pub attributes: TextAttributes,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    pub start: V2,
    pub end: V2,
}

impl Glyph {
    pub fn stroke_segments(&self) -> impl Iterator<Item = Segment> + '_ {
        let strokes = match self {
            Glyph::Stroke(glyph) => glyph.strokes.as_slice(),
            Glyph::Outline(_) => &[],
        };
        strokes.iter().flat_map(|stroke| stroke.array_windows().map(|[start, end]| Segment { start: start.to_v2(), end: end.to_v2() }))
    }
}

impl TextItem {
    pub fn compare(&self, other: &TextItem) -> std::cmp::Ordering {
        self.attributes
            .compare(&other.attributes)
            .then(self.draw_pos.x.cmp(&other.draw_pos.x))
            .then(self.draw_pos.y.cmp(&other.draw_pos.y))
            .then(self.attributes.font_name.cmp(&other.attributes.font_name))
            .then(self.shown_text.cmp(&other.shown_text))
    }

    pub fn effective_pen_width(&self, default_pen_width: i32) -> i32 {
        let attributes = &self.attributes;
        let mut pen_width = attributes.stroke_width;
        if pen_width <= 1 {
            pen_width = default_pen_width;
            if attributes.bold {
                pen_width = pen_size_for_bold(attributes.size.x);
            } else if pen_width <= 1 {
                pen_width = pen_size_for_normal(attributes.size.x);
            }
        } else {
            pen_width = crate::backplane::bold_pen_width(pen_width, attributes.bold, super::is_stroke(&attributes.font_name));
        }
        clamp_text_pen_size(pen_width, attributes.size)
    }

    pub fn interline(&self, metrics: &Metrics) -> i32 {
        let font = get_font(&self.attributes.font_name, self.attributes.bold, self.attributes.italic, &[]);
        ki_round(font.interline(f64::from(self.attributes.size.y), metrics))
    }

    pub fn text_box(&self, line: i32, metrics: &Metrics) -> Box2I {
        let attributes = &self.attributes;
        let mut text = self.shown_text.clone();
        let thickness = self.effective_pen_width(0);
        let strings = split_lines(&text);
        if attributes.multiline && !strings.is_empty() {
            text = if line >= 0 && (line as usize) < strings.len() { strings[line as usize].clone() } else { strings[0].clone() };
        }
        let font = get_font(&attributes.font_name, attributes.bold, attributes.italic, &[]);
        let font_size = attributes.size;
        let extents = font.string_boundary_limits(&text, font_size, thickness, attributes.bold, attributes.italic, metrics);
        let mut overbar_offset = 0;
        let mut text_size = extents;
        let mut pos = self.draw_pos;
        let fudge_factor = ki_round(f64::from(extents.y) * 0.17);
        if font.is_stroke() {
            text_size.y += fudge_factor;
        }
        if attributes.multiline && line > 0 && (line as usize) < strings.len() {
            pos.y -= ki_round(f64::from(line) * font.interline(f64::from(font_size.y), metrics));
        }
        if text.contains("~{") {
            overbar_offset = extents.y / 6;
        }
        let mut bbox = box2::Box2I::default();
        bbox.set_origin(pos);
        if attributes.multiline && line < 0 && strings.len() > 1 {
            for string in &strings[1..] {
                let extents = font.string_boundary_limits(string, font_size, thickness, attributes.bold, attributes.italic, metrics);
                text_size.x = text_size.x.max(extents.x);
            }
            text_size.y += ki_round((strings.len() - 1) as f64 * font.interline(f64::from(font_size.y), metrics));
        }
        text_size.y += overbar_offset;
        bbox.set_size(text_size.to_v2l());
        let italic_offset = if attributes.italic { ki_round(f64::from(font_size.y) * ITALIC_TILT) } else { 0 };
        let shift = (bbox.width() - i64::from(italic_offset)) as i32;
        match attributes.halign {
            HAlign::Left => {
                if attributes.mirrored {
                    bbox.set_x(bbox.origin().x.wrapping_sub(shift));
                }
            }
            HAlign::Center => bbox.set_x(bbox.origin().x.wrapping_sub(shift / 2)),
            HAlign::Right => {
                if !attributes.mirrored {
                    bbox.set_x(bbox.origin().x.wrapping_sub(shift));
                }
            }
        }
        match attributes.valign {
            VAlign::Top => bbox.offset(V2::new(0, -fudge_factor)),
            VAlign::Center => bbox.set_y(bbox.origin().y.wrapping_sub((bbox.height() / 2) as i32)),
            VAlign::Bottom => {
                bbox.set_y(bbox.origin().y.wrapping_sub(bbox.height() as i32));
                bbox.offset(V2::new(0, fudge_factor));
            }
        }
        bbox.normalize();
        bbox.into()
    }

    pub fn line_positions(&self, line_count: i32, metrics: &Metrics) -> Vec<V2> {
        let mut pos = self.draw_pos;
        let mut offset = V2::new(0, self.interline(metrics));
        if line_count > 1 {
            match self.attributes.valign {
                VAlign::Top => {}
                VAlign::Center => pos.y -= (line_count - 1) * offset.y / 2,
                VAlign::Bottom => pos.y -= (line_count - 1) * offset.y,
            }
        }
        pos = rotate_point_i_about(pos, self.draw_pos, self.attributes.angle);
        offset = rotate_point_i(offset, self.attributes.angle);
        let mut positions = Vec::with_capacity(line_count.max(0) as usize);
        for _ in 0..line_count {
            positions.push(pos);
            pos += offset;
        }
        positions
    }

    pub fn effective_text_shape(&self, bounding_box: Option<(Box2I, super::geometry::Angle)>, metrics: &Metrics) -> Vec<Glyph> {
        let font = get_font(&self.attributes.font_name, self.attributes.bold, self.attributes.italic, &[]);
        let mut draw_pos = self.draw_pos;
        let mut attributes = self.attributes.clone();
        match bounding_box {
            Some((bbox, angle)) if bbox.width != 0 => {
                draw_pos = V2::new(bbox.pos.x + (bbox.width / 2) as i32, bbox.pos.y + (bbox.height / 2) as i32);
                attributes.halign = HAlign::Center;
                attributes.valign = VAlign::Center;
                attributes.angle = angle;
            }
            _ => attributes.angle = self.attributes.angle,
        }
        if font.is_outline() && bounding_box.is_none_or(|(bbox, _)| bbox.width == 0) {
            return font.get_lines_as_glyphs(&self.shown_text, draw_pos, &attributes, metrics);
        }
        font.draw(&self.shown_text, draw_pos, V2::ZERO, &attributes, metrics)
    }

    pub fn plot_glyphs(&self, default_pen_width: i32, offset: V2, metrics: &Metrics) -> Vec<Glyph> {
        if self.shown_text.is_empty() {
            return Vec::new();
        }
        let font = get_font(&self.attributes.font_name, self.attributes.bold, self.attributes.italic, &[]);
        let mut attributes = self.attributes.clone();
        attributes.stroke_width = self.effective_pen_width(default_pen_width);
        attributes.angle = self.attributes.angle.normalized();
        attributes.multiline = false;
        if font.is_outline() {
            return font.get_lines_as_glyphs(&self.shown_text, self.draw_pos, &attributes, metrics);
        }
        let mut item = self.clone();
        item.attributes = attributes.clone();
        if !self.attributes.multiline {
            return font.draw(&self.shown_text, self.draw_pos + offset, V2::ZERO, &attributes, metrics);
        }
        let lines = split_lines(&self.shown_text);
        let positions = item.line_positions(lines.len() as i32, metrics);
        lines.iter().zip(positions).flat_map(|(line, position)| font.draw(line, position + offset, V2::ZERO, &attributes, metrics)).collect()
    }
}
