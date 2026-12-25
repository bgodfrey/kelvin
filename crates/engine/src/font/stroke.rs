// Port of KiCad 10.0.8 common/font/stroke_font.cpp.
use std::sync::OnceLock;

use super::attributes::{TextStyle, ITALIC_TILT};
use crate::geom::box2::Box2I;
use super::geometry::{ki_round, Angle, Box2D, V2D};
use super::glyph::{Glyph, StrokeGlyph};
use crate::geom::V2;

const STROKE_FONT_SCALE: f64 = 1.0 / 21.0;
const FONT_OFFSET: i32 = -8;
const LEGACY_FACTOR: f64 = 0.9583;
const SUPER_SUB_SIZE: f64 = 0.8;
const SUBSCRIPT_BASELINE_OFFSET: f64 = 0.15;
const SUPERSCRIPT_BASELINE_OFFSET: f64 = -0.35;

const NEWSTROKE_FONT: &str = include_str!("newstroke_font.txt");

pub struct StrokeFont {
    entries: Vec<&'static str>,
    glyphs: Vec<OnceLock<StrokeGlyph>>,
}

pub struct TextRun {
    pub next: V2,
    pub bounding_box: super::geometry::Box2I,
}

fn load_glyph(entry: &[u8]) -> StrokeGlyph {
    let mut glyph = StrokeGlyph::default();
    let mut pen_is_down = false;
    let mut start_x = 0.0;
    let mut width = 0.0;
    let (mut min_y, mut max_y) = (0.0_f64, 0.0_f64);
    for (index, pair) in entry.as_chunks().0.iter().enumerate() {
        let [first, second] = pair.map(i32::from);
        let r = i32::from(b'R');
        if index == 0 {
            start_x = f64::from(first - r) * STROKE_FONT_SCALE;
            let end_x = f64::from(second - r) * STROKE_FONT_SCALE;
            width = end_x - start_x;
        } else if pair == b" R" {
            pen_is_down = false;
        } else {
            let point = V2D::new(f64::from(first - r) * STROKE_FONT_SCALE - start_x, f64::from(second - r + FONT_OFFSET) * STROKE_FONT_SCALE);
            if !pen_is_down {
                glyph.strokes.push(Vec::new());
                pen_is_down = true;
            }
            glyph.strokes.last_mut().expect("a stroke is open").push(point);
            min_y = min_y.min(point.y);
            max_y = max_y.max(point.y);
        }
    }
    glyph.bounding_box = Box2D { pos: V2D::new(0.0, min_y), size: V2D::new(width - 0.0, max_y - min_y) };
    glyph
}

impl StrokeFont {
    pub fn default_font() -> &'static StrokeFont {
        static FONT: OnceLock<StrokeFont> = OnceLock::new();
        FONT.get_or_init(|| {
            let entries: Vec<&'static str> = NEWSTROKE_FONT.lines().collect();
            let glyphs = entries.iter().map(|_| OnceLock::new()).collect();
            StrokeFont { entries, glyphs }
        })
    }

    pub fn glyph_count(&self) -> usize {
        self.entries.len()
    }

    pub fn glyph(&self, index: usize) -> Option<&StrokeGlyph> {
        (index < self.entries.len()).then(|| self.loaded(index))
    }

    fn loaded(&self, index: usize) -> &StrokeGlyph {
        self.glyphs[index].get_or_init(|| load_glyph(self.entries[index].as_bytes()))
    }

    pub fn interline(&self, glyph_height: f64, metrics: &super::attributes::Metrics) -> f64 {
        metrics.interline(glyph_height) * LEGACY_FACTOR
    }

    pub fn super_sub_size_multiplier(&self) -> f64 {
        SUPER_SUB_SIZE
    }

    pub fn super_sub_baseline_offset(&self, style: TextStyle) -> f64 {
        if style.subscript() {
            SUBSCRIPT_BASELINE_OFFSET
        } else if style.superscript() {
            SUPERSCRIPT_BASELINE_OFFSET
        } else {
            0.0
        }
    }

    pub fn get_text_as_glyphs(&self, glyphs: Option<&mut Vec<Glyph>>, text: &str, size: V2, position: V2, angle: Angle, mirror: bool, origin: V2, style: TextStyle) -> TextRun {
        const TAB_WIDTH: i32 = 4;
        const INTER_CHAR: f64 = 0.2;
        let mut sink = glyphs;
        let mut cursor = position;
        let mut glyph_size = V2D::from(size);
        let tilt = if style.italic() { ITALIC_TILT } else { 0.0 };
        let space_width = self.loaded(0).bounding_box.width();
        let mut char_count: i32 = 0;
        if style.subscript() || style.superscript() {
            glyph_size = V2D::new(glyph_size.x * SUPER_SUB_SIZE, glyph_size.y * SUPER_SUB_SIZE);
            cursor.y = (f64::from(cursor.y) + glyph_size.y * self.super_sub_baseline_offset(style)) as i32;
        }
        for c in text.chars() {
            if c == '\t' {
                char_count = (char_count / TAB_WIDTH + 1) * TAB_WIDTH - 1;
                let mut new_cursor = (f64::from(position.x) + f64::from(size.x.wrapping_mul(char_count)) + f64::from(size.x) * space_width) as i32;
                while new_cursor <= cursor.x {
                    char_count = char_count.wrapping_add(TAB_WIDTH);
                    new_cursor = new_cursor.wrapping_add(size.x.wrapping_mul(TAB_WIDTH));
                }
                cursor.x = new_cursor;
            } else if c == ' ' {
                cursor.x = cursor.x.wrapping_add(ki_round(glyph_size.x * space_width));
            } else {
                let mut dd = c as i64 - ' ' as i64;
                if dd < 0 || dd >= self.entries.len() as i64 {
                    dd = '?' as i64 - ' ' as i64;
                }
                let source = self.loaded(dd as usize);
                if let Some(sink) = sink.as_deref_mut() {
                    sink.push(Glyph::Stroke(source.transform(glyph_size, cursor, tilt, angle, mirror, origin)));
                }
                let extents = source.bounding_box.end();
                cursor.x = cursor.x.wrapping_add(ki_round(extents.x * glyph_size.x));
            }
            char_count += 1;
        }
        let mut bounding_box = Box2I::default();
        bounding_box.set_origin(position);
        bounding_box.set_end(V2::new(cursor.x.wrapping_sub(ki_round(glyph_size.x * INTER_CHAR)), (f64::from(cursor.y) - glyph_size.y) as i32));
        bounding_box.normalize();
        TextRun { next: V2::new(cursor.x, position.y), bounding_box: bounding_box.into() }
    }
}
