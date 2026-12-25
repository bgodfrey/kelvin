// Port of KiCad 10.0.8 common/font/outline_font.cpp and common/font/outline_decomposer.cpp, on rustybuzz and skrifa instead of HarfBuzz and FreeType.
use std::path::PathBuf;
use std::sync::OnceLock;

use rustybuzz::ttf_parser::{GlyphId, Tag};
use skrifa::instance::{Location, Size};
use skrifa::outline::{DrawSettings, HintingInstance, HintingOptions, OutlinePen};
use skrifa::{FontRef, MetadataProvider, OutlineGlyphCollection};

use super::attributes::{Metrics, TextStyle};
use super::bezier;
use super::fontconfig::{find_font, FindResult};
use super::ft_outline::Outline;
use crate::geom::box2::Box2I;
use super::geometry::{ki_round, rotate_point_d_about, Angle, V2D};
use super::glyph::{Glyph, OutlineGlyph, Polygon};
use super::stroke::TextRun;
use crate::geom::V2;

const FACE_SIZE_UNITS: i32 = 16;
const CHAR_SIZE_SCALER: i32 = 64;
const SIZE_COMPENSATION: f64 = 1.4;
const SUPER_SUB_SIZE: f64 = 0.64;
const SUBSCRIPT_VERTICAL_OFFSET: f64 = -0.25;
const SUPERSCRIPT_VERTICAL_OFFSET: f64 = 0.45;
const GLYPH_RESOLUTION: i64 = 1152;
const GLYPH_SIZE_SCALER: f64 = 72.0 / GLYPH_RESOLUTION as f64;
const FONT_ERROR_SIZE: f64 = 2.0;
const TAB_WIDTH: f64 = 4.0 * 0.6;

fn face_size() -> i32 {
    (f64::from(FACE_SIZE_UNITS) * f64::from(CHAR_SIZE_SCALER) * SIZE_COMPENSATION) as i32
}

fn subscript_size() -> i32 {
    ki_round(f64::from(face_size()) * SUPER_SUB_SIZE)
}

pub(super) fn ft_mul_fix(a: i64, b: i64) -> i64 {
    let sign = if (a < 0) != (b < 0) { -1 } else { 1 };
    sign * ((a.abs() * b.abs() + 0x8000) >> 16)
}

fn ft_div_fix(a: i64, b: i64) -> i64 {
    let sign = if (a < 0) != (b < 0) { -1 } else { 1 };
    let (a, b) = (a.abs(), b.abs());
    sign * (((a << 16) + (b >> 1)) / b)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Orientation {
    TrueType,
    PostScript,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Pt {
    pub(super) x: i64,
    pub(super) y: i64,
}

pub(super) enum Segment {
    Line(Pt),
    Quad(Pt, Pt),
    Cubic(Pt, Pt, Pt),
}

pub(super) struct RawContour {
    pub(super) start: Pt,
    pub(super) segments: Vec<Segment>,
}

struct Contour {
    points: Vec<V2D>,
    winding: i32,
    orientation: Option<Orientation>,
}

struct Collector {
    contours: Vec<RawContour>,
}

impl Collector {
    fn point(&self, x: f32, y: f32) -> Pt {
        Pt { x: (x * 64.0).round() as i64, y: (y * 64.0).round() as i64 }
    }

    fn current(&mut self) -> &mut RawContour {
        self.contours.last_mut().expect("a contour is open")
    }
}

impl OutlinePen for Collector {
    fn move_to(&mut self, x: f32, y: f32) {
        let start = self.point(x, y);
        self.contours.push(RawContour { start, segments: Vec::new() });
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let end = self.point(x, y);
        self.current().segments.push(Segment::Line(end));
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (control, end) = (self.point(x1, y1), self.point(x, y));
        self.current().segments.push(Segment::Quad(control, end));
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (c1, c2, end) = (self.point(x1, y1), self.point(x2, y2), self.point(x, y));
        self.current().segments.push(Segment::Cubic(c1, c2, end));
    }

    fn close(&mut self) {}
}

fn to_vector(point: Pt) -> V2D {
    V2D::new(point.x as f64 * GLYPH_SIZE_SCALER, point.y as f64 * GLYPH_SIZE_SCALER)
}

fn winding(points: &[V2D]) -> i32 {
    if points.len() < 2 {
        return 0;
    }
    let mut sum = 0.0;
    for [a, b] in points.array_windows() {
        sum += (b.x - a.x) * (b.y + a.y);
    }
    let (first, last) = (points[0], points[points.len() - 1]);
    sum += (first.x - last.x) * (first.y + last.y);
    if sum > 0.0 {
        1
    } else if sum < 0.0 {
        -1
    } else {
        0
    }
}

fn decompose(contours: &[RawContour], orientation: Option<Orientation>) -> Vec<Contour> {
    let mut result = Vec::with_capacity(contours.len());
    for raw in contours {
        let mut points: Vec<V2D> = Vec::new();
        let mut add = |point: V2D| {
            if points.last() != Some(&point) {
                points.push(point);
            }
        };
        let start = to_vector(raw.start);
        add(start);
        let mut last = start;
        for segment in &raw.segments {
            match segment {
                Segment::Line(p) => {
                    last = to_vector(*p);
                    add(last);
                }
                Segment::Quad(c, p) => {
                    let end = to_vector(*p);
                    for point in bezier::quad_poly([last, to_vector(*c), end], FONT_ERROR_SIZE) {
                        add(point);
                    }
                    last = end;
                }
                Segment::Cubic(c1, c2, p) => {
                    let end = to_vector(*p);
                    for point in bezier::cubic_poly([last, to_vector(*c1), to_vector(*c2), end], FONT_ERROR_SIZE) {
                        add(point);
                    }
                    last = end;
                }
            }
        }
        add(start);
        let winding = winding(&points);
        result.push(Contour { points, winding, orientation });
    }
    result
}

fn contour_is_filled(contour: &Contour) -> bool {
    match contour.orientation {
        Some(Orientation::TrueType) => contour.winding == 1,
        Some(Orientation::PostScript) => contour.winding == -1,
        None => false,
    }
}

fn rescale(numerator: i32, value: i32, denominator: i32) -> i32 {
    let product = i64::from(numerator) * i64::from(value);
    let denominator = i64::from(denominator);
    let rounded = if (product < 0) ^ (denominator < 0) { (product - denominator / 2) / denominator } else { (product + denominator / 2) / denominator };
    rounded as i32
}

pub(crate) fn point_inside(outline: &[V2], point: V2) -> bool {
    if outline.len() < 3 {
        return false;
    }
    let mut inside = false;
    for i in 0..outline.len() {
        let p1 = outline[i];
        let p2 = outline[(i + 1) % outline.len()];
        let diff = p2 - p1;
        if diff.y == 0 {
            continue;
        }
        let d = rescale(diff.x, point.y - p1.y, diff.y);
        if ((p1.y >= point.y) != (p2.y >= point.y)) && (point.x - p1.x < d) {
            inside = !inside;
        }
    }
    inside
}

struct Scales {
    char_size: i32,
    pixels: i64,
    advance: i64,
    ascender: i32,
    descender: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmbeddingPermission {
    Installable,
    Editable,
    PrintPreviewOnly,
    Restricted,
}

pub struct OutlineFont {
    face: rustybuzz::Face<'static>,
    outlines: OutlineGlyphCollection<'static>,
    hinting: [OnceLock<Option<HintingInstance>>; 2],
    location: Location,
    pub name: String,
    pub file: PathBuf,
    fake_bold: bool,
    fake_italic: bool,
    units_per_em: i64,
}

impl OutlineFont {
    pub fn load(name: &str, bold: bool, italic: bool, embedded_files: &[PathBuf]) -> Option<OutlineFont> {
        let found = find_font(name, bold, italic, embedded_files)?;
        let data: &'static [u8] = Box::leak(std::fs::read(&found.file).ok()?.into_boxed_slice());
        let mut face = rustybuzz::Face::from_slice(data, found.face_index)?;
        let font = FontRef::from_index(data, found.face_index).ok()?;
        let outlines = font.outline_glyphs();
        let instance = found.named_instance.and_then(|at| font.named_instances().get(at as usize));
        let location = instance.as_ref().map_or_else(|| Location::new(0), |instance| instance.location());
        if let Some(instance) = instance {
            let variations: Vec<_> = font.axes().iter().zip(instance.user_coords()).map(|(axis, value)| rustybuzz::Variation { tag: Tag::from_bytes(&axis.tag().to_be_bytes()), value }).collect();
            face.set_variations(&variations);
        }
        let units_per_em = i64::from(face.units_per_em());
        Some(OutlineFont {
            face,
            outlines,
            hinting: [OnceLock::new(), OnceLock::new()],
            location,
            name: name.to_string(),
            file: found.file,
            fake_bold: matches!(found.result, FindResult::MissingBold | FindResult::MissingBoldItal),
            fake_italic: matches!(found.result, FindResult::MissingItal | FindResult::MissingBoldItal),
            units_per_em,
        })
    }

    pub fn face(&self) -> &rustybuzz::Face<'static> {
        &self.face
    }

    fn style_flags(&self) -> (bool, bool) {
        let raw = self.face.raw_face();
        match raw.table(Tag::from_bytes(b"OS/2")).filter(|os2| os2.len() >= 64) {
            Some(os2) => {
                let selection = u16::from_be_bytes([os2[62], os2[63]]);
                (selection & 32 != 0, selection & (512 | 1) != 0)
            }
            None => {
                let mac_style = raw.table(Tag::from_bytes(b"head")).filter(|head| head.len() >= 46).map_or(0, |head| u16::from_be_bytes([head[44], head[45]]));
                (mac_style & 1 != 0, mac_style & 2 != 0)
            }
        }
    }

    pub fn face_is_bold(&self) -> bool {
        self.style_flags().0
    }

    pub fn face_is_italic(&self) -> bool {
        self.style_flags().1
    }

    pub fn is_bold(&self) -> bool {
        self.fake_bold || self.face_is_bold()
    }

    pub fn is_italic(&self) -> bool {
        self.fake_italic || self.face_is_italic()
    }

    pub fn is_fake_italic(&self) -> bool {
        self.fake_italic
    }

    pub fn get_embedding_permission(&self) -> EmbeddingPermission {
        let Some(os2) = self.face.raw_face().table(Tag::from_bytes(b"OS/2")).filter(|os2| os2.len() >= 10) else {
            return EmbeddingPermission::Restricted;
        };
        let fs_type = u16::from_be_bytes([os2[8], os2[9]]);
        if fs_type & 0x200 != 0 {
            return EmbeddingPermission::Restricted;
        }
        match fs_type & 0xF {
            0 => EmbeddingPermission::Installable,
            bits if bits & 8 != 0 => EmbeddingPermission::Editable,
            bits if bits & 4 != 0 => EmbeddingPermission::PrintPreviewOnly,
            _ => EmbeddingPermission::Restricted,
        }
    }

    pub fn interline(&self, glyph_height: f64, metrics: &Metrics) -> f64 {
        metrics.interline(glyph_height)
    }

    pub fn super_sub_size_multiplier(&self) -> f64 {
        SUPER_SUB_SIZE
    }

    pub fn super_sub_baseline_offset(&self, style: TextStyle) -> f64 {
        let offset = if style.subscript() {
            SUBSCRIPT_VERTICAL_OFFSET
        } else if style.superscript() {
            SUPERSCRIPT_VERTICAL_OFFSET
        } else {
            0.0
        };
        -offset * SIZE_COMPENSATION
    }

    fn kern_table_adjustments(&self, infos: &[rustybuzz::GlyphInfo], em_mult: &dyn Fn(i64) -> i64) -> (Vec<i64>, Vec<i64>) {
        let mut scaled = vec![0i64; infos.len()];
        let mut font_units = vec![0i64; infos.len()];
        let tables = self.face.tables();
        let (Some(kern), None) = (tables.kern, tables.kerx) else { return (scaled, font_units) };
        if tables.gpos.is_some_and(|gpos| gpos.features.find(Tag::from_bytes(b"kern")).is_some()) {
            return (scaled, font_units);
        }
        for subtable in kern.subtables.into_iter().filter(|subtable| !subtable.variable && subtable.horizontal && !subtable.has_state_machine && !subtable.has_cross_stream) {
            for (index, [left, right]) in infos.array_windows().enumerate() {
                let kerning = subtable.glyphs_kerning(GlyphId(left.glyph_id as u16), GlyphId(right.glyph_id as u16)).map_or(0, i64::from);
                if kerning == 0 {
                    continue;
                }
                let whole = em_mult(kerning);
                scaled[index] += whole >> 1;
                scaled[index + 1] += whole - (whole >> 1);
                font_units[index] += kerning >> 1;
                font_units[index + 1] += kerning - (kerning >> 1);
            }
        }
        (scaled, font_units)
    }

    pub(crate) fn vertical_metrics(&self) -> (i16, i16) {
        // Forced by FreeType: USE_TYPO_METRICS applies even to version 3 OS/2 tables.
        let use_typo = self.face.raw_face().table(Tag::from_bytes(b"OS/2")).and_then(|data| data.get(63)).is_some_and(|flags| flags & 0x80 != 0);
        match self.face.tables().os2 {
            Some(os2) if use_typo => (os2.typographic_ascender(), os2.typographic_descender()),
            _ => (self.face.ascender(), self.face.descender()),
        }
    }

    fn scales(&self, char_size: i32) -> Scales {
        let scaled = (i64::from(char_size) * GLYPH_RESOLUTION + 36) / 72;
        let advance = ft_div_fix(scaled, self.units_per_em);
        let (ascent, descent) = self.vertical_metrics();
        let ascender = (ft_mul_fix(i64::from(ascent), advance) + 63) & !63;
        let descender = ft_mul_fix(i64::from(descent), advance) & !63;
        Scales { char_size, pixels: scaled, advance, ascender: ascender as i32, descender: descender as i32 }
    }

    fn hinting(&self, scales: &Scales) -> Option<&HintingInstance> {
        let slot = &self.hinting[usize::from(scales.char_size != face_size())];
        let size = Size::new(scales.pixels as f32 / 64.0);
        slot.get_or_init(|| HintingInstance::new(&self.outlines, size, &self.location, HintingOptions::default()).ok()).as_ref()
    }

    fn glyph_contours(&self, glyph_id: u16, scales: &Scales) -> Vec<Contour> {
        let mut collector = Collector { contours: Vec::new() };
        let (Some(glyph), Some(hinting)) = (self.outlines.get(skrifa::GlyphId::new(u32::from(glyph_id))), self.hinting(scales)) else {
            return Vec::new();
        };
        let settings = if !hinting.is_enabled() && self.face.raw_face().table(Tag::from_bytes(b"head"))
            .and_then(|head| head.get(17)).is_some_and(|flags| flags & 8 != 0)
        {
            let ppem = (scales.pixels + 32) >> 6;
            DrawSettings::unhinted(Size::new(ppem as f32), &self.location)
        } else {
            DrawSettings::hinted(hinting, false)
        };
        if glyph.draw(settings, &mut collector).is_err() {
            return Vec::new();
        }
        let flagged = if self.fake_italic || self.fake_bold {
            glyph.with_scaled_glyf_outline(Size::unscaled(), &self.location, None, |scaled| {
                let flags: Vec<_> = scaled.flags.iter().map(|flag| flag.is_on_curve()).collect();
                Ok(Outline::from_glyf(&collector.contours, &flags, scaled.contours))
            }).ok().flatten()
        } else {
            None
        };
        let mut outline = flagged.unwrap_or_else(|| Outline::from_path(&collector.contours));
        if self.fake_italic {
            let angle = (-std::f64::consts::PI * f64::from(12.0f32) / 180.0) as f32 as f64;
            outline.shear((angle.cos() * 65536.0) as i64, (-angle.sin() * 65536.0) as i64);
        }
        if self.fake_bold {
            outline.embolden(1 << 6);
        }
        decompose(&outline.to_path(), outline.orientation())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn get_text_as_glyphs(&self, mut glyphs: Option<&mut Vec<Glyph>>, text: &str, size: V2, position: V2, angle: Angle, mirror: bool, origin: V2, style: TextStyle) -> TextRun {
        let mut position = position;
        let mut bounding_box = Box2I::default();
        bounding_box.set_origin(position);
        bounding_box.set_end(position);
        let mut run = String::new();
        for c in text.chars() {
            if c == '\t' {
                if !run.is_empty() {
                    position = self.shape_run(glyphs.as_deref_mut(), &mut bounding_box, &run, size, position, angle, mirror, origin, style);
                    run.clear();
                }
                let tab_width = ki_round(f64::from(size.x) * TAB_WIDTH);
                let current_intrusion = (position.x - origin.x) % tab_width;
                position.x += tab_width - current_intrusion;
            } else {
                run.push(c);
            }
        }
        if !run.is_empty() {
            position = self.shape_run(glyphs, &mut bounding_box, &run, size, position, angle, mirror, origin, style);
        }
        TextRun { next: position, bounding_box: bounding_box.into() }
    }

    #[allow(clippy::too_many_arguments)]
    fn shape_run(&self, glyphs: Option<&mut Vec<Glyph>>, bounding_box: &mut Box2I, text: &str, size: V2, position: V2, angle: Angle, mirror: bool, origin: V2, style: TextStyle) -> V2 {
        let supersub = style.superscript() || style.subscript();
        let scaler = if supersub { subscript_size() } else { face_size() };
        let scales = self.scales(scaler);
        let mut buffer = rustybuzz::UnicodeBuffer::new();
        buffer.push_str(text);
        buffer.guess_segment_properties();
        let shaped = rustybuzz::shape(&self.face, &[], buffer);
        let hb_scale = (scales.advance * self.units_per_em + 32768) >> 16;
        let hb_multiplier = (hb_scale << 16) / self.units_per_em;
        let em_mult = |value: i64| (value * hb_multiplier + 32768) >> 16;
        let (kern_scaled, kern_font) = self.kern_table_adjustments(shaped.glyph_infos(), &em_mult);
        let advance_of = |index: usize, info: &rustybuzz::GlyphInfo, position: &rustybuzz::GlyphPosition| {
            let base = i64::from(self.face.glyph_hor_advance(GlyphId(info.glyph_id as u16)).unwrap_or(0));
            ft_mul_fix(base, scales.advance) + kern_scaled[index] + em_mult(i64::from(position.x_advance) - base - kern_font[index])
        };
        let scale_factor = V2D::new(f64::from(size.x) / f64::from(face_size()) * SIZE_COMPENSATION, -f64::from(size.y) / f64::from(face_size()) * SIZE_COMPENSATION);
        let mut draw_origin = V2D::from(position);
        if supersub {
            draw_origin.y += f64::from(size.y) * SUPER_SUB_SIZE * self.super_sub_baseline_offset(style);
        }
        let mut cursor = V2::ZERO;
        let mut sink = glyphs;
        for (index, (info, glyph_position)) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()).enumerate() {
            if let Some(sink) = sink.as_deref_mut() {
                sink.push(Glyph::Outline(self.build_glyph(info.glyph_id as u16, &scales, cursor, scale_factor, draw_origin, angle, mirror, origin)));
            }
            cursor.x = (f64::from(cursor.x) + advance_of(index, info, glyph_position) as f64 * GLYPH_SIZE_SCALER) as i32;
            cursor.y = (f64::from(cursor.y) + f64::from(glyph_position.y_advance) * GLYPH_SIZE_SCALER) as i32;
        }
        let ascender = (f64::from(scales.ascender) * GLYPH_SIZE_SCALER).abs() as i32;
        let descender = (f64::from(scales.descender) * GLYPH_SIZE_SCALER).abs() as i32;
        bounding_box.merge_point(position - V2::new(0, (f64::from(ascender) * scale_factor.y.abs()) as i32));
        bounding_box.merge_point(position + V2D::new(f64::from(cursor.x) * scale_factor.x, f64::from(descender) * scale_factor.y.abs()).to_v2());
        V2D::new(f64::from(position.x) + f64::from(cursor.x) * scale_factor.x, f64::from(position.y) - f64::from(cursor.y) * scale_factor.y).to_v2()
    }

    #[allow(clippy::too_many_arguments)]
    fn build_glyph(&self, glyph_id: u16, scales: &Scales, cursor: V2, scale_factor: V2D, draw_origin: V2D, angle: Angle, mirror: bool, origin: V2) -> OutlineGlyph {
        let origin_d = V2D::from(origin);
        let mut outlines: Vec<Vec<V2>> = Vec::new();
        let mut holes: Vec<Vec<V2>> = Vec::new();
        for contour in self.glyph_contours(glyph_id, scales) {
            let mut shape: Vec<V2> = Vec::with_capacity(contour.points.len());
            for point in &contour.points {
                let mut pt = V2D::new((point.x + f64::from(cursor.x)) * scale_factor.x + draw_origin.x, (point.y + f64::from(cursor.y)) * scale_factor.y + draw_origin.y);
                if mirror {
                    pt.x = origin_d.x - (pt.x - origin_d.x);
                }
                if !angle.is_zero() {
                    pt = rotate_point_d_about(pt, origin_d, angle);
                }
                let vertex = pt.to_v2();
                if shape.last() != Some(&vertex) {
                    shape.push(vertex);
                }
            }
            if contour_is_filled(&contour) {
                outlines.push(shape);
            } else {
                holes.push(shape);
            }
        }
        let mut polygons: Vec<Polygon> = outlines.into_iter().map(|outline| Polygon { outline, holes: Vec::new() }).collect();
        for hole in holes {
            let Some(first) = hole.first().copied() else { continue };
            match polygons.iter().position(|polygon| point_inside(&polygon.outline, first)) {
                Some(index) => polygons[index].holes.push(hole),
                None => polygons.push(Polygon { outline: hole, holes: Vec::new() }),
            }
        }
        OutlineGlyph { polygons }
    }
}
