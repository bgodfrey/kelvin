// Port of KiCad 10.0.8 common/plotters/pdf_stroke_font.cpp.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;

use crate::font::stroke::StrokeFont;

use super::fmt::general;

const MAX_SIMPLE_FONT_CODES: i32 = 256;

pub const PDF_STROKE_FONT_WIDTH_FACTOR: f64 = 0.12;
pub const PDF_STROKE_FONT_X_OFFSET: f64 = 0.1;
pub const PDF_STROKE_FONT_Y_OFFSET: f64 = 0.35;
const PDF_STROKE_FONT_BOLD_MULTIPLIER: f64 = 1.8;
const PDF_STROKE_FONT_KERNING_FACTOR: f64 = 1.0;
const UNITS_PER_EM: f64 = 1000.0;

fn format_unicode_hex(codepoint: u32) -> String {
    if codepoint <= 0xFFFF {
        return format!("{codepoint:04X}");
    }
    if codepoint <= 0x10FFFF {
        let value = codepoint - 0x10000;
        let high = 0xD800 + (value >> 10);
        let low = 0xDC00 + (value & 0x3FF);
        return format!("{high:04X}{low:04X}");
    }
    "003F".to_string()
}

pub struct StrokeFontGlyph {
    pub unicode: u16,
    pub code: i32,
    pub name: String,
    pub stream: String,
    pub char_proc_handle: i32,
}

pub struct PdfStrokeFontSubset {
    font: &'static StrokeFont,
    resource_name: String,
    cmap_name: String,
    unicode_to_code: HashMap<u16, i32>,
    pub glyphs: Vec<StrokeFontGlyph>,
    widths: Vec<f64>,
    next_code: i32,
    last_code: i32,
    pub bbox_min_x: f64,
    pub bbox_min_y: f64,
    pub bbox_max_x: f64,
    pub bbox_max_y: f64,
    pub char_procs_handle: i32,
    pub font_handle: i32,
    pub to_unicode_handle: i32,
    stroke_width_factor: f64,
    aspect_ratio: f64,
}

pub struct PdfStrokeFontRun {
    pub subset: SubsetId,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct SubsetId {
    key: StyleKey,
    index: usize,
}

type StyleKey = (bool, bool, i32, i32, i32);

impl PdfStrokeFontSubset {
    fn new(font: &'static StrokeFont, subset_index: u32, stroke_width_factor: f64, aspect_ratio: f64) -> PdfStrokeFontSubset {
        let notdef = StrokeFontGlyph { unicode: 0, code: 0, name: ".notdef".to_string(), stream: String::new(), char_proc_handle: -1 };
        PdfStrokeFontSubset {
            font,
            resource_name: format!("/KiCadStroke{subset_index}"),
            cmap_name: format!("KiCadStrokeCMap{subset_index}"),
            unicode_to_code: HashMap::new(),
            glyphs: vec![notdef],
            widths: vec![0.0; MAX_SIMPLE_FONT_CODES as usize],
            next_code: 1,
            last_code: 0,
            bbox_min_x: 0.0,
            bbox_min_y: 0.0,
            bbox_max_x: 0.0,
            bbox_max_y: 0.0,
            char_procs_handle: -1,
            font_handle: -1,
            to_unicode_handle: -1,
            stroke_width_factor,
            aspect_ratio,
        }
    }

    fn build_glyph_stream(&self, glyph_index: usize) -> String {
        let Some(glyph) = self.font.glyph(glyph_index) else { return String::new() };
        let x_em = UNITS_PER_EM * self.aspect_ratio;
        let y_em = UNITS_PER_EM;
        let mut buffer = String::new();
        let lw = UNITS_PER_EM * self.stroke_width_factor;
        let _ = write!(buffer, "{lw:.3} w 1 J 1 j ");
        for stroke in &glyph.strokes {
            for (index, point) in stroke.iter().enumerate() {
                let x = (point.x + PDF_STROKE_FONT_X_OFFSET) * x_em;
                let mut y = point.y * y_em;
                y = -y;
                y += PDF_STROKE_FONT_Y_OFFSET * y_em;
                let op = if index == 0 { 'm' } else { 'l' };
                let _ = write!(buffer, "{x:.3} {y:.3} {op} ");
            }
            if !stroke.is_empty() {
                buffer.push_str("S ");
            }
        }
        buffer
    }

    fn contains(&self, code: u16) -> bool {
        self.unicode_to_code.contains_key(&code)
    }

    fn is_full(&self) -> bool {
        self.next_code >= MAX_SIMPLE_FONT_CODES
    }

    fn ensure_glyph(&mut self, unicode: u16) -> i32 {
        if let Some(&code) = self.unicode_to_code.get(&unicode) {
            return code;
        }
        if self.is_full() {
            return -1;
        }
        let glyph_index = self.glyph_index_for_unicode(unicode);
        let code = self.next_code;
        self.next_code += 1;
        self.last_code = self.last_code.max(code);
        let bbox = self.font.glyph(glyph_index).map(|glyph| glyph.bounding_box).unwrap_or_default();
        let (origin, size) = (bbox.pos, bbox.size);
        let x_em = UNITS_PER_EM * self.aspect_ratio;
        let y_em = UNITS_PER_EM;
        let mut min_x = origin.x * x_em;
        let mut min_y = origin.y * y_em;
        let mut max_x = (origin.x + size.x) * x_em;
        let mut max_y = (origin.y + size.y) * y_em;
        let (new_min_y, new_max_y) = (-max_y, -min_y);
        min_y = new_min_y;
        max_y = new_max_y;
        let y_offset = PDF_STROKE_FONT_Y_OFFSET * y_em;
        min_y += y_offset;
        max_y += y_offset;
        let x_offset = PDF_STROKE_FONT_X_OFFSET * x_em;
        min_x += x_offset;
        max_x += x_offset;
        let half_stroke = UNITS_PER_EM * self.stroke_width_factor / 2.0;
        min_x -= half_stroke;
        min_y -= half_stroke;
        max_x += half_stroke;
        max_y += half_stroke;
        let strokes = self.build_glyph_stream(glyph_index);
        let width = size.x * x_em * PDF_STROKE_FONT_KERNING_FACTOR;
        let stream = format!("{width:.3} 0 {min_x:.3} {min_y:.3} {max_x:.3} {max_y:.3} d1 {strokes}");
        self.widths[code as usize] = width;
        self.bbox_min_x = self.bbox_min_x.min(min_x);
        self.bbox_min_y = self.bbox_min_y.min(min_y);
        self.bbox_max_x = self.bbox_max_x.max(max_x);
        self.bbox_max_y = self.bbox_max_y.max(max_y);
        self.glyphs.push(StrokeFontGlyph { unicode, code, name: format!("g{code:02X}"), stream, char_proc_handle: -1 });
        self.unicode_to_code.insert(unicode, code);
        code
    }

    pub fn glyph_count(&self) -> usize {
        self.glyphs.len()
    }

    pub fn resource_name(&self) -> &str {
        &self.resource_name
    }

    pub fn units_per_em(&self) -> f64 {
        UNITS_PER_EM
    }

    pub fn first_char(&self) -> i32 {
        0
    }

    pub fn last_char(&self) -> i32 {
        self.last_code.max(0)
    }

    pub fn build_differences_array(&self) -> String {
        let mut buffer = format!("[ {} ", self.first_char());
        for code in self.first_char()..=self.last_char() {
            match self.glyphs.iter().find(|glyph| glyph.code == code) {
                Some(glyph) => {
                    let _ = write!(buffer, "/{} ", glyph.name);
                }
                None => buffer.push_str("/.notdef "),
            }
        }
        buffer.push(']');
        buffer
    }

    pub fn build_widths_array(&self) -> String {
        let mut buffer = String::from("[");
        for code in self.first_char()..=self.last_char() {
            let _ = write!(buffer, " {}", general(self.widths[code as usize], 6));
        }
        buffer.push_str(" ]");
        buffer
    }

    pub fn build_to_unicode_cmap(&self) -> String {
        let mapping_count = self.glyphs.iter().filter(|glyph| glyph.code != 0).count();
        let mut buffer = String::new();
        buffer.push_str("/CIDInit /ProcSet findresource begin\n");
        buffer.push_str("12 dict begin\n");
        buffer.push_str("begincmap\n");
        buffer.push_str("/CIDSystemInfo << /Registry (KiCad) /Ordering (StrokeFont) /Supplement 0 >> def\n");
        let _ = writeln!(buffer, "/CMapName /{} def", self.cmap_name);
        buffer.push_str("/CMapType 2 def\n");
        buffer.push_str("1 begincodespacerange\n");
        buffer.push_str("<00> <FF>\n");
        buffer.push_str("endcodespacerange\n");
        let _ = writeln!(buffer, "{mapping_count} beginbfchar");
        for glyph in self.glyphs.iter().filter(|glyph| glyph.code != 0) {
            let _ = writeln!(buffer, "<{:02X}> <{}>", glyph.code, format_unicode_hex(u32::from(glyph.unicode)));
        }
        buffer.push_str("endbfchar\n");
        buffer.push_str("endcmap\n");
        buffer.push_str("CMapName currentdict /CMap defineresource pop\n");
        buffer.push_str("end\n");
        buffer.push_str("end\n");
        buffer
    }

    fn glyph_index_for_unicode(&self, code: u16) -> usize {
        let question = ('?' as i32 - ' ' as i32) as usize;
        let value = i32::from(code);
        if value < ' ' as i32 {
            return question;
        }
        let index = value - ' ' as i32;
        if index < 0 || index >= self.font.glyph_count() as i32 {
            return question;
        }
        index as usize
    }
}

#[derive(Default)]
pub struct PdfStrokeFontManager {
    style_groups: BTreeMap<StyleKey, Vec<PdfStrokeFontSubset>>,
    next_subset_index: u32,
}

impl PdfStrokeFontManager {
    pub fn reset(&mut self) {
        self.style_groups.clear();
        self.next_subset_index = 0;
    }

    fn style_key(bold: bool, italic: bool, stroke_width: i32, font_width: i32, font_height: i32) -> StyleKey {
        let stroke_width = stroke_width.abs();
        let font_width = font_width.abs();
        let font_height = if stroke_width > 0 { font_height.abs() } else { 0 };
        (bold, italic, stroke_width, font_width, font_height)
    }

    pub fn encode_string(&mut self, text: &[u16], stroke_width: i32, font_width: i32, font_height: i32, bold: bool, italic: bool) -> Vec<PdfStrokeFontRun> {
        let mut runs = Vec::new();
        let mut current: Option<SubsetId> = None;
        let mut bytes = Vec::new();
        for &ch in text {
            let id = self.ensure_subset_for_glyph(ch, stroke_width, font_width, font_height, bold, italic);
            let code = self.subset_mut(id).ensure_glyph(ch);
            if code < 0 {
                continue;
            }
            if Some(id) != current {
                if let (false, Some(subset)) = (bytes.is_empty(), current) {
                    runs.push(PdfStrokeFontRun { subset, bytes: std::mem::take(&mut bytes) });
                }
                current = Some(id);
                bytes.clear();
            }
            bytes.push(code as u8);
        }
        if let (false, Some(subset)) = (bytes.is_empty(), current) {
            runs.push(PdfStrokeFontRun { subset, bytes });
        }
        runs
    }

    fn ensure_subset_for_glyph(&mut self, code: u16, stroke_width: i32, font_width: i32, font_height: i32, bold: bool, italic: bool) -> SubsetId {
        let (abs_stroke, abs_width, abs_height) = (stroke_width.abs(), font_width.abs(), font_height.abs());
        let width_factor = if abs_stroke > 0 && abs_height > 0 {
            f64::from(abs_stroke) / f64::from(abs_height)
        } else if bold {
            PDF_STROKE_FONT_WIDTH_FACTOR * PDF_STROKE_FONT_BOLD_MULTIPLIER
        } else {
            PDF_STROKE_FONT_WIDTH_FACTOR
        };
        let aspect_ratio = if abs_height > 0 && abs_width > 0 { f64::from(abs_width) / f64::from(abs_height) } else { 1.0 };
        let key = Self::style_key(bold, italic, stroke_width, font_width, font_height);
        let group = self.style_groups.entry(key).or_default();
        if let Some(index) = group.iter().position(|subset| subset.contains(code)) {
            return SubsetId { key, index };
        }
        for (index, subset) in group.iter_mut().enumerate() {
            if subset.is_full() {
                continue;
            }
            if subset.ensure_glyph(code) >= 0 {
                return SubsetId { key, index };
            }
        }
        let subset_index = self.next_subset_index;
        self.next_subset_index += 1;
        let mut subset = PdfStrokeFontSubset::new(StrokeFont::default_font(), subset_index, width_factor, aspect_ratio);
        subset.ensure_glyph(code);
        group.push(subset);
        SubsetId { key, index: group.len() - 1 }
    }

    pub fn subset(&self, id: SubsetId) -> &PdfStrokeFontSubset {
        &self.style_groups[&id.key][id.index]
    }

    fn subset_mut(&mut self, id: SubsetId) -> &mut PdfStrokeFontSubset {
        &mut self.style_groups.get_mut(&id.key).expect("the subset's style group exists")[id.index]
    }

    pub fn all_subsets_mut(&mut self) -> impl Iterator<Item = &mut PdfStrokeFontSubset> {
        self.style_groups.values_mut().flatten()
    }

    pub fn all_subsets(&self) -> impl Iterator<Item = &PdfStrokeFontSubset> {
        self.style_groups.values().flatten()
    }
}
