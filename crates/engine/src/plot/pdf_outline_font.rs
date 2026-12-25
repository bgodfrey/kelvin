// Port of KiCad 10.0.8 common/plotters/pdf_outline_font.cpp.

use std::collections::BTreeMap;
use std::sync::Arc;

use rustybuzz::ttf_parser::GlyphId;

use crate::font::attributes::ITALIC_TILT;
use crate::font::outline::{EmbeddingPermission, OutlineFont};

fn generate_subset_prefix(mut subset_index: usize) -> String {
    let mut prefix = [b'A'; 6];
    for letter in prefix.iter_mut().rev() {
        *letter = b'A' + (subset_index % 26) as u8;
        subset_index /= 26;
    }
    String::from_utf8(prefix.to_vec()).expect("ASCII letters")
}

fn units_to_pdf(value: f64, units_per_em: f64) -> f64 {
    if units_per_em == 0.0 { 0.0 } else { value * 1000.0 / units_per_em }
}

fn sanitize_font_name(name: &str) -> String {
    let sanitized: String = name.bytes().map(|byte| if byte.is_ascii_alphanumeric() { byte as char } else { '-' }).collect();
    if sanitized.is_empty() { "Font".to_string() } else { sanitized }
}

pub struct PdfOutlineFontSubset {
    pub font: Arc<OutlineFont>,
    resource_name: String,
    base_font_name: String,
    widths: Vec<f64>,
    cid_to_gid: Vec<u16>,
    cid_to_unicode: Vec<Vec<char>>,
    glyph_map: BTreeMap<(u32, Vec<char>), u16>,
    units_per_em: f64,
    pub ascent: f64,
    pub descent: f64,
    pub cap_height: f64,
    pub italic_angle: f64,
    pub stem_v: f64,
    pub bbox_min_x: f64,
    pub bbox_min_y: f64,
    pub bbox_max_x: f64,
    pub bbox_max_y: f64,
    pub flags: i32,
    pub font_handle: i32,
}

impl PdfOutlineFontSubset {
    fn new(font: Arc<OutlineFont>, subset_index: usize) -> PdfOutlineFontSubset {
        let face = font.face();
        let units_per_em = if face.units_per_em() > 0 { f64::from(face.units_per_em()) } else { 1000.0 };
        let (ascent, descent) = font.vertical_metrics();
        let bbox = face.global_bounding_box();
        let mut flags = 32;
        if face.is_monospaced() {
            flags |= 1;
        }
        if font.is_italic() {
            flags |= 64;
        }
        PdfOutlineFontSubset {
            resource_name: format!("/KiCadOutline{subset_index}"),
            base_font_name: format!("{}+{}", generate_subset_prefix(subset_index), sanitize_font_name(&font.name)),
            widths: vec![0.0],
            cid_to_gid: vec![0],
            cid_to_unicode: vec![Vec::new()],
            glyph_map: BTreeMap::new(),
            units_per_em,
            ascent: units_to_pdf(f64::from(ascent), units_per_em),
            descent: units_to_pdf(f64::from(descent), units_per_em),
            cap_height: units_to_pdf(f64::from(bbox.y_max), units_per_em),
            italic_angle: if font.face_is_italic() || font.is_italic() { -12.0 } else { 0.0 },
            stem_v: if font.is_bold() { 140.0 } else { 80.0 },
            bbox_min_x: units_to_pdf(f64::from(bbox.x_min), units_per_em),
            bbox_min_y: units_to_pdf(f64::from(bbox.y_min), units_per_em),
            bbox_max_x: units_to_pdf(f64::from(bbox.x_max), units_per_em),
            bbox_max_y: units_to_pdf(f64::from(bbox.y_max), units_per_em),
            flags,
            font_handle: -1,
            font,
        }
    }

    fn force_synthetic_style(&mut self, bold: bool, italic: bool, italic_angle_deg: f64) {
        if bold {
            self.flags |= 1;
        }
        if italic {
            self.flags |= 64;
            self.italic_angle = italic_angle_deg;
        }
        if bold && self.stem_v < 140.0 {
            self.stem_v = 140.0;
        }
    }

    pub fn resource_name(&self) -> &str {
        &self.resource_name
    }

    pub fn base_font_name(&self) -> &str {
        &self.base_font_name
    }

    pub fn has_glyphs(&self) -> bool {
        self.widths.len() > 1
    }

    fn ensure_glyph(&mut self, glyph_index: u32, unicode: Vec<char>) -> u16 {
        if glyph_index == 0 {
            return 0;
        }
        let key = (glyph_index, unicode);
        if let Some(&cid) = self.glyph_map.get(&key) {
            return cid;
        }
        let Some(raw_advance) = self.font.face().glyph_hor_advance(GlyphId(glyph_index as u16)) else {
            return 0;
        };
        let cid = self.widths.len() as u16;
        self.widths.push(units_to_pdf(f64::from(raw_advance) / 64.0, self.units_per_em));
        self.cid_to_gid.push(glyph_index as u16);
        self.cid_to_unicode.push(key.1.clone());
        self.glyph_map.insert(key, cid);
        cid
    }

    pub fn build_widths_array(&self) -> String {
        if !self.has_glyphs() {
            return "[]".to_string();
        }
        let design_scale = 0.0072 * 2.25;
        let mut out = String::from("[ 1 [");
        for advance in &self.widths[1..] {
            out.push_str(&format!(" {}", (advance / design_scale).round_ties_even() as i64));
        }
        out.push_str(" ] ]");
        out
    }

    pub fn build_to_unicode_cmap(&self) -> String {
        if !self.has_glyphs() {
            return String::new();
        }
        let mut out = String::from("/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> def\n");
        out.push_str(&format!("/CMapName /{}_ToUnicode def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n", self.base_font_name));
        out.push_str(&format!("{} beginbfchar\n", self.cid_to_unicode.len() - 1));
        for (cid, unicode) in self.cid_to_unicode.iter().enumerate().skip(1) {
            out.push_str(&format!("<{cid:04X}> <"));
            for unit in unicode.iter().flat_map(|c| c.encode_utf16(&mut [0; 2]).to_vec()) {
                out.push_str(&format!("{unit:04X}"));
            }
            out.push_str(">\n");
        }
        out.push_str("endbfchar\nendcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
        out
    }

    pub fn build_cid_to_gid_stream(&self) -> Vec<u8> {
        self.cid_to_gid.iter().flat_map(|gid| gid.to_be_bytes()).collect()
    }
}

pub struct PdfOutlineFontRun {
    pub subset: SubsetKey,
    pub cids: Vec<u16>,
}

pub type SubsetKey = (usize, bool, bool);

#[derive(Default)]
pub struct PdfOutlineFontManager {
    fonts: Vec<Arc<OutlineFont>>,
    subsets: BTreeMap<SubsetKey, PdfOutlineFontSubset>,
}

impl PdfOutlineFontManager {
    pub fn reset(&mut self) {
        self.fonts.clear();
        self.subsets.clear();
    }

    fn ensure_subset(&mut self, font: &Arc<OutlineFont>, italic: bool, bold: bool) -> SubsetKey {
        let ordinal = match self.fonts.iter().position(|known| Arc::ptr_eq(known, font)) {
            Some(ordinal) => ordinal,
            None => {
                self.fonts.push(font.clone());
                self.fonts.len() - 1
            }
        };
        let key = (ordinal, italic, bold);
        if !self.subsets.contains_key(&key) {
            let mut subset = PdfOutlineFontSubset::new(font.clone(), self.subsets.len());
            let need_synthetic_italic = italic && !font.face_is_italic();
            let need_synthetic_bold = bold && !font.face_is_bold();
            if need_synthetic_italic || need_synthetic_bold {
                subset.force_synthetic_style(need_synthetic_bold, need_synthetic_italic, -ITALIC_TILT.atan() * 180.0 / std::f64::consts::PI);
            }
            self.subsets.insert(key, subset);
        }
        key
    }

    pub fn encode_string(&mut self, text: &str, font: &Arc<OutlineFont>, italic_requested: bool, bold_requested: bool) -> Vec<PdfOutlineFontRun> {
        if !matches!(font.get_embedding_permission(), EmbeddingPermission::Installable | EmbeddingPermission::Editable) {
            return Vec::new();
        }
        let key = self.ensure_subset(font, italic_requested, bold_requested);
        let mut buffer = rustybuzz::UnicodeBuffer::new();
        buffer.push_str(text);
        buffer.guess_segment_properties();
        let shaped = rustybuzz::shape(font.face(), &[], buffer);
        let infos = shaped.glyph_infos();
        let subset = self.subsets.get_mut(&key).expect("subset just ensured");
        let mut cids = Vec::with_capacity(infos.len());
        for (index, info) in infos.iter().enumerate() {
            let mut cluster_start = info.cluster as usize;
            let mut cluster_end = infos.get(index + 1).map_or(text.len(), |next| next.cluster as usize);
            if cluster_end < cluster_start {
                std::mem::swap(&mut cluster_start, &mut cluster_end);
            }
            let mut unicode: Vec<char> = text.get(cluster_start..cluster_end).unwrap_or("").chars().collect();
            if unicode.is_empty() {
                unicode.push('\0');
            }
            cids.push(subset.ensure_glyph(info.glyph_id, unicode));
        }
        if cids.iter().any(|&cid| cid != 0) { vec![PdfOutlineFontRun { subset: key, cids }] } else { Vec::new() }
    }

    pub fn subset(&self, key: SubsetKey) -> &PdfOutlineFontSubset {
        &self.subsets[&key]
    }

    pub fn all_subsets(&self) -> impl Iterator<Item = &PdfOutlineFontSubset> {
        self.subsets.values()
    }

    pub fn all_subsets_mut(&mut self) -> impl Iterator<Item = &mut PdfOutlineFontSubset> {
        self.subsets.values_mut()
    }
}
