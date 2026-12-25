// Port of KiCad 10.0.8 eeschema/tools/simulator_control.cpp (ExportPlotAsPNG, ExportPlotToClipboard, ExportPlotToSchematic: the screenshot of the plot window), drawn on a CPU raster from the strokes and labels of `plot::drawing`.

use kelvin_engine::font::attributes::TextStyle;
use kelvin_engine::font::geometry::Angle;
use kelvin_engine::font::glyph::Glyph;
use kelvin_engine::font::stroke::StrokeFont;
use kelvin_engine::geom::V2;
use rune::{Color, LineCap, color};

use super::plot::{self, Align, Look};
use super::Run;
use crate::theme::Colors;

pub const WIDTH: f32 = 960.0;
pub const HEIGHT: f32 = 540.0;
const SCALE: f32 = 2.0;
const UNITS: f64 = 1000.0;
const GLYPH: f64 = 8.0;
const LABEL_H: f32 = 16.0;
const EDGE: f32 = 6.0;
const BASE64_LINE: usize = 76;

struct Raster {
    w: usize,
    h: usize,
    pixels: Vec<[f32; 3]>,
}

fn encoded(color: Color) -> [f32; 3] {
    [color.r, color.g, color.b].map(color::srgb_encode)
}

impl Raster {
    fn new(w: usize, h: usize, background: Color) -> Raster {
        Raster { w, h, pixels: vec![encoded(background); w * h] }
    }

    fn blend(&mut self, x: usize, y: usize, ink: [f32; 3], coverage: f32) {
        let pixel = &mut self.pixels[y * self.w + x];
        for lane in 0..3 {
            pixel[lane] += (ink[lane] - pixel[lane]) * coverage.clamp(0.0, 1.0);
        }
    }

    fn segment(&mut self, from: [f32; 2], to: [f32; 2], width: f32, round: bool, color: Color) {
        let (from, to) = (from.map(|v| v * SCALE), to.map(|v| v * SCALE));
        let (half, ink) = (width * SCALE / 2.0, encoded(color));
        let reach = half + 1.0;
        let [lo_x, lo_y] = [from[0].min(to[0]) - reach, from[1].min(to[1]) - reach].map(|v| v.floor().max(0.0) as usize);
        let hi = [(from[0].max(to[0]) + reach).ceil().max(0.0) as usize, (from[1].max(to[1]) + reach).ceil().max(0.0) as usize];
        let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
        let length_squared = dx * dx + dy * dy;
        for y in lo_y..hi[1].min(self.h) {
            for x in lo_x..hi[0].min(self.w) {
                let (px, py) = (x as f32 + 0.5 - from[0], y as f32 + 0.5 - from[1]);
                let along = if length_squared > 0.0 { (px * dx + py * dy) / length_squared } else { 0.0 };
                if !round && !(0.0..=1.0).contains(&along) && length_squared > 0.0 {
                    continue;
                }
                let t = along.clamp(0.0, 1.0);
                let distance = ((px - dx * t).powi(2) + (py - dy * t).powi(2)).sqrt();
                self.blend(x, y, ink, (half + 0.5 - distance) * color.a);
            }
        }
    }

    fn polyline(&mut self, points: &[[f32; 2]], closed: bool, width: f32, round: bool, color: Color) {
        for &[a, b] in points.array_windows() {
            self.segment(a, b, width, round, color);
        }
        if let (true, Some(first), Some(last)) = (closed, points.first(), points.last()) {
            self.segment(*last, *first, width, round, color);
        }
    }

    fn rectangle(&mut self, [x0, y0, x1, y1]: [f32; 4], color: Color) {
        let ink = encoded(color);
        let (lo, hi) = ([x0, y0].map(|v| (v * SCALE).round().max(0.0) as usize), [x1, y1].map(|v| (v * SCALE).round().max(0.0) as usize));
        for y in lo[1]..hi[1].min(self.h) {
            for x in lo[0]..hi[0].min(self.w) {
                self.blend(x, y, ink, color.a);
            }
        }
    }

    fn outline(&mut self, [x0, y0, x1, y1]: [f32; 4], color: Color) {
        self.polyline(&[[x0, y0], [x1, y0], [x1, y1], [x0, y1]], true, 1.0, false, color);
    }

    fn text(&mut self, text: &str, x: f32, y: f32, color: Color) {
        let font = StrokeFont::default_font();
        let size = V2::new((GLYPH * UNITS) as i32, (GLYPH * UNITS) as i32);
        let at = V2::new((f64::from(x) * UNITS) as i32, (f64::from(y) * UNITS) as i32);
        let mut glyphs = Vec::new();
        font.get_text_as_glyphs(Some(&mut glyphs), text, size, at, Angle::ZERO, false, at, TextStyle::default());
        for glyph in glyphs {
            if let Glyph::Stroke(stroke) = glyph {
                for line in stroke.strokes {
                    let points: Vec<[f32; 2]> = line.iter().map(|p| [(p.x / UNITS) as f32, (p.y / UNITS) as f32]).collect();
                    self.polyline(&points, false, 1.0, true, color);
                }
            }
        }
    }
}

fn text_width(text: &str) -> f32 {
    let font = StrokeFont::default_font();
    let size = V2::new((GLYPH * UNITS) as i32, (GLYPH * UNITS) as i32);
    let run = font.get_text_as_glyphs(None, text, size, V2::new(0, 0), Angle::ZERO, false, V2::new(0, 0), TextStyle::default());
    (run.bounding_box.width.abs() as f64 / UNITS) as f32
}

fn legend(raster: &mut Raster, c: &Colors, run: &Run, w: f32, margins: plot::Margins) {
    let width = run.traces.iter().map(|t| t.name().chars().count()).max().unwrap_or(0) as f32 * 7.0 + 44.0;
    let (x, y) = (w - margins.right - 8.0 - width, margins.top + 8.0);
    let height = run.traces.len() as f32 * 18.0 + 8.0;
    raster.rectangle([x, y, x + width, y + height], c.raised);
    raster.outline([x, y, x + width, y + height], c.edge);
    for (index, trace) in run.traces.iter().enumerate() {
        let top = y + 4.0 + index as f32 * 18.0;
        raster.rectangle([x + 8.0, top + 7.5, x + 24.0, top + 10.5], plot::trace_color(index));
        raster.text(&trace.name(), x + 32.0, top + 4.0, c.ink);
    }
}

pub fn png(c: &Colors, run: &Run, look: Look, cursors: &[Option<f64>]) -> Vec<u8> {
    let drawing = plot::drawing(c, run, look, cursors, WIDTH, HEIGHT);
    let mut raster = Raster::new((WIDTH * SCALE) as usize, (HEIGHT * SCALE) as usize, c.raised);
    for well in &drawing.wells {
        raster.rectangle(*well, crate::theme::plot::well());
    }
    for stroke in &drawing.strokes {
        raster.polyline(&stroke.points, stroke.closed, stroke.width, matches!(stroke.cap, LineCap::Round), stroke.color);
    }
    for label in &drawing.labels {
        let width = text_width(&label.text);
        let x = match label.align {
            Align::Left => label.x,
            Align::Right => label.x + label.w - width,
            Align::Center => label.x + (label.w - width) / 2.0,
        };
        let x = x.min(WIDTH - EDGE - width).max(EDGE);
        raster.text(&label.text, x, label.y + LABEL_H / 2.0 + GLYPH as f32 / 2.0, c.ink_muted);
    }
    if look.legend {
        legend(&mut raster, c, run, WIDTH, look.margins);
    }
    let bytes: Vec<u8> = raster.pixels.iter().flat_map(|pixel| pixel.map(|lane| (lane.clamp(0.0, 1.0) * 255.0).round() as u8)).collect();
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, raster.w as u32, raster.h as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
    let mut writer = encoder.write_header().expect("PNG header into memory");
    writer.write_image_data(&bytes).expect("PNG data into memory");
    writer.finish().expect("PNG end into memory");
    out
}

pub fn image_item(png: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut encoded = String::with_capacity(png.len().div_ceil(3) * 4);
    for chunk in png.chunks(3) {
        let group = chunk.iter().enumerate().fold(0u32, |sum, (at, byte)| sum | u32::from(*byte) << (16 - 8 * at));
        for at in 0..4 {
            encoded.push(if at <= chunk.len() { ALPHABET[(group >> (18 - 6 * at) & 63) as usize] as char } else { '=' });
        }
    }
    let mut out = String::from("(image (at 0 0)\n  (data\n");
    for line in encoded.as_bytes().chunks(BASE64_LINE) {
        out.push_str(&format!("    \"{}\"\n", String::from_utf8_lossy(line)));
    }
    out.push_str("  )\n)\n");
    out
}
