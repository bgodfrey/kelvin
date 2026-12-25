use crate::font::{get_font, Font, HAlign, Metrics, TextAttributes, VAlign};
use crate::geom::{V2, V2D};

pub type Rgb = [u8; 3];

const FINE: f64 = 100.0;

pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pixels: Vec<u8>,
    font: Font,
}

impl Canvas {
    pub fn new(width: u32, height: u32, background: Rgb) -> Canvas {
        let pixels = background.repeat((width * height) as usize);
        Canvas { width, height, pixels, font: get_font("", false, false, &[]) }
    }

    pub fn blend(&mut self, x: i64, y: i64, color: Rgb, alpha: f64) {
        if x < 0 || y < 0 || x >= i64::from(self.width) || y >= i64::from(self.height) || alpha <= 0.0 {
            return;
        }
        let at = (y as usize * self.width as usize + x as usize) * 3;
        let alpha = alpha.min(1.0);
        for (channel, value) in color.iter().enumerate() {
            let old = f64::from(self.pixels[at + channel]);
            self.pixels[at + channel] = (old + (f64::from(*value) - old) * alpha).round() as u8;
        }
    }

    pub fn fill(&mut self, x: i64, y: i64, width: i64, height: i64, color: Rgb) {
        for row in y..y + height {
            for column in x..x + width {
                self.blend(column, row, color, 1.0);
            }
        }
    }

    pub fn paint(&mut self, x: i64, y: i64, width: u32, coverage: &[u8], color: Rgb, opacity: f64) {
        for (index, &value) in coverage.iter().enumerate() {
            if value > 0 {
                let (column, row) = (index as u32 % width, index as u32 / width);
                self.blend(x + i64::from(column), y + i64::from(row), color, opacity * f64::from(value) / 255.0);
            }
        }
    }

    pub fn rgba(&mut self, x: i64, y: i64, width: u32, pixels: &[u8]) {
        for (index, &[r, g, b, alpha]) in pixels.as_chunks().0.iter().enumerate() {
            let (column, row) = (index as u32 % width, index as u32 / width);
            self.blend(x + i64::from(column), y + i64::from(row), [r, g, b], f64::from(alpha) / 255.0);
        }
    }

    pub fn line(&mut self, a: (f64, f64), b: (f64, f64), width: f64, color: Rgb) {
        let radius = width / 2.0;
        let (left, right) = ((a.0.min(b.0) - radius - 1.0).floor() as i64, (a.0.max(b.0) + radius + 1.0).ceil() as i64);
        let (top, bottom) = ((a.1.min(b.1) - radius - 1.0).floor() as i64, (a.1.max(b.1) + radius + 1.0).ceil() as i64);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let length = dx * dx + dy * dy;
        for row in top..=bottom {
            for column in left..=right {
                let (px, py) = (column as f64 + 0.5 - a.0, row as f64 + 0.5 - a.1);
                let along = if length > 0.0 { ((px * dx + py * dy) / length).clamp(0.0, 1.0) } else { 0.0 };
                let distance = (px - along * dx).hypot(py - along * dy);
                self.blend(column, row, color, radius + 0.5 - distance);
            }
        }
    }

    pub fn polygon(&mut self, points: &[(f64, f64)], color: Rgb, alpha: f64) {
        if points.len() < 3 {
            return;
        }
        let top = points.iter().map(|point| point.1).fold(f64::MAX, f64::min).floor().max(0.0) as i64;
        let bottom = (points.iter().map(|point| point.1).fold(f64::MIN, f64::max).ceil() as i64).min(i64::from(self.height));
        for row in top..=bottom {
            let mut covered = std::collections::BTreeMap::<i64, f64>::new();
            for sample in 0..4 {
                let y = row as f64 + (f64::from(sample) + 0.5) / 4.0;
                let mut crossings: Vec<f64> = (0..points.len())
                    .filter_map(|index| {
                        let (a, b) = (points[index], points[(index + 1) % points.len()]);
                        ((a.1 <= y) != (b.1 <= y)).then(|| a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0))
                    })
                    .collect();
                crossings.sort_by(f64::total_cmp);
                for &[enter, leave] in crossings.as_chunks().0 {
                    let (from, to) = (enter.max(0.0), leave.min(f64::from(self.width)));
                    for column in from.floor() as i64..=to.floor() as i64 {
                        let part = (to.min(column as f64 + 1.0) - from.max(column as f64)).max(0.0);
                        *covered.entry(column).or_default() += part / 4.0;
                    }
                }
            }
            for (column, part) in covered {
                self.blend(column, row, color, part * alpha);
            }
        }
    }

    pub fn circle(&mut self, centre: (f64, f64), radius: f64, width: f64, color: Rgb) {
        let steps = (radius.max(2.0) * 2.0).ceil().min(180.0) as u32;
        let at = |step: u32| {
            let (sin, cos) = (f64::from(step) / f64::from(steps) * std::f64::consts::TAU).sin_cos();
            (centre.0 + radius * cos, centre.1 + radius * sin)
        };
        for step in 0..steps {
            self.line(at(step), at(step + 1), width, color);
        }
    }

    pub fn disc(&mut self, centre: (f64, f64), radius: f64, color: Rgb, alpha: f64) {
        let points: Vec<(f64, f64)> = (0..48).map(|step| (f64::from(step) / 48.0 * std::f64::consts::TAU).sin_cos()).map(|(sin, cos)| (centre.0 + radius * cos, centre.1 + radius * sin)).collect();
        self.polygon(&points, color, alpha);
    }

    fn attributes(size: f64) -> TextAttributes {
        let size = (size * FINE).round() as i32;
        TextAttributes { halign: HAlign::Left, valign: VAlign::Center, size: V2::new(size, size), ..TextAttributes::default() }
    }

    pub fn text_width(&self, text: &str, size: f64) -> f64 {
        let attributes = Canvas::attributes(size);
        let limits = self.font.string_boundary_limits(text, attributes.size, 0, false, false, &Metrics::DEFAULT);
        f64::from(limits.x) / FINE
    }

    pub fn text(&mut self, x: f64, y: f64, size: f64, color: Rgb, text: &str) {
        let position = V2D::new((x * FINE).round(), (y * FINE).round()).to_v2();
        let glyphs = self.font.draw(text, position, V2::new(0, 0), &Canvas::attributes(size), &Metrics::DEFAULT);
        let weight = (size * 0.13).max(1.0);
        for glyph in &glyphs {
            for segment in glyph.stroke_segments() {
                let point = |p: V2| (f64::from(p.x) / FINE, f64::from(p.y) / FINE);
                self.line(point(segment.start), point(segment.end), weight, color);
            }
        }
    }

    pub fn fitted_text(&mut self, x: f64, y: f64, size: f64, width: f64, color: Rgb, text: &str) {
        if self.text_width(text, size) <= width {
            return self.text(x, y, size, color, text);
        }
        let mut short: String = text.to_string();
        while !short.is_empty() && self.text_width(&format!("{short}..."), size) > width {
            short.pop();
        }
        self.text(x, y, size, color, &format!("{short}..."));
    }

    pub fn png(&self) -> Result<Vec<u8>, String> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, self.width, self.height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|error| error.to_string())?;
        writer.write_image_data(&self.pixels).map_err(|error| error.to_string())?;
        writer.finish().map_err(|error| error.to_string())?;
        Ok(bytes)
    }
}
