use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, MetadataProvider};

use crate::scene::Rgb;

#[derive(Clone, Copy)]
pub(super) enum Face {
    Regular,
    Medium,
    SemiBold,
}

impl Face {
    fn font(self) -> FontRef<'static> {
        let bytes: &[u8] = match self {
            Face::Regular => include_bytes!("../../../app/assets/fonts/Inter-Regular.ttf"),
            Face::Medium => include_bytes!("../../../app/assets/fonts/Inter-Medium.ttf"),
            Face::SemiBold => include_bytes!("../../../app/assets/fonts/Inter-SemiBold.ttf"),
        };
        FontRef::new(bytes).expect("the bundled font parses")
    }
}

#[derive(Default)]
struct Contours {
    done: Vec<Vec<(f32, f32)>>,
    open: Vec<(f32, f32)>,
    origin: (f32, f32),
}

impl Contours {
    fn at(&self, x: f32, y: f32) -> (f32, f32) {
        (self.origin.0 + x, self.origin.1 - y)
    }

    fn curve(&mut self, point: impl Fn(f32) -> (f32, f32)) {
        for step in 1..=8 {
            let next = point(step as f32 / 8.0);
            self.open.push(next);
        }
    }

    fn finish(&mut self) {
        if self.open.len() > 2 {
            self.done.push(std::mem::take(&mut self.open));
        }
        self.open.clear();
    }
}

impl OutlinePen for Contours {
    fn move_to(&mut self, x: f32, y: f32) {
        self.finish();
        let point = self.at(x, y);
        self.open.push(point);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let point = self.at(x, y);
        self.open.push(point);
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let (a, b, c) = (self.open.last().copied().unwrap_or(self.origin), self.at(cx, cy), self.at(x, y));
        self.curve(|t| {
            let u = 1.0 - t;
            (u * u * a.0 + 2.0 * u * t * b.0 + t * t * c.0, u * u * a.1 + 2.0 * u * t * b.1 + t * t * c.1)
        });
    }

    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        let (a, b, c, d) = (self.open.last().copied().unwrap_or(self.origin), self.at(ax, ay), self.at(bx, by), self.at(x, y));
        self.curve(|t| {
            let u = 1.0 - t;
            let k = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            (k[0] * a.0 + k[1] * b.0 + k[2] * c.0 + k[3] * d.0, k[0] * a.1 + k[1] * b.1 + k[2] * c.1 + k[3] * d.1)
        });
    }

    fn close(&mut self) {
        self.finish();
    }
}

pub(super) struct Page {
    pub width: u32,
    pub height: u32,
    rgba: Vec<u8>,
}

impl Page {
    pub fn new(width: u32, height: u32, [ground_x, ground_y, ground_z]: Rgb) -> Page {
        let pixel = [byte(ground_x), byte(ground_y), byte(ground_z), 255];
        Page { width, height, rgba: pixel.iter().copied().cycle().take((width * height * 4) as usize).collect() }
    }

    fn blend(&mut self, x: i64, y: i64, color: Rgb, alpha: f32) {
        if x < 0 || y < 0 || x >= i64::from(self.width) || y >= i64::from(self.height) || alpha <= 0.0 {
            return;
        }
        let at = ((y as u32 * self.width + x as u32) * 4) as usize;
        let alpha = alpha.min(1.0);
        for (channel, over) in self.rgba[at..at + 3].iter_mut().zip(color) {
            let under = f32::from(*channel) / 255.0;
            *channel = byte(under + (over - under) * alpha);
        }
    }

    pub fn rounded(&mut self, x: f32, y: f32, width: f32, height: f32, radius: f32, color: Rgb) {
        let radius = radius.min(width / 2.0).min(height / 2.0);
        for row in y.floor() as i64..(y + height).ceil() as i64 {
            for column in x.floor() as i64..(x + width).ceil() as i64 {
                let (px, py) = (column as f32 + 0.5, row as f32 + 0.5);
                let dx = (x + radius - px).max(px - (x + width - radius)).max(0.0);
                let dy = (y + radius - py).max(py - (y + height - radius)).max(0.0);
                let inside_x = (px - x + 0.5).min(x + width - px + 0.5).clamp(0.0, 1.0);
                let inside_y = (py - y + 0.5).min(y + height - py + 0.5).clamp(0.0, 1.0);
                let corner = if dx > 0.0 && dy > 0.0 { (radius - dx.hypot(dy) + 0.5).clamp(0.0, 1.0) } else { 1.0 };
                self.blend(column, row, color, inside_x * inside_y * corner);
            }
        }
    }

    pub fn disc(&mut self, x: f32, y: f32, radius: f32, color: Rgb) {
        self.rounded(x - radius, y - radius, radius * 2.0, radius * 2.0, radius, color);
    }

    pub fn picture(&mut self, x: u32, y: u32, width: u32, rgba: &[u8]) {
        for (row, line) in rgba.chunks_exact((width * 4) as usize).enumerate() {
            let top = y as usize + row;
            if top >= self.height as usize {
                return;
            }
            let at = (top * self.width as usize + x as usize) * 4;
            let length = line.len().min(((self.width - x) * 4) as usize);
            self.rgba[at..at + length].copy_from_slice(&line[..length]);
        }
    }

    pub fn text(&mut self, x: f32, baseline: f32, size: f32, face: Face, color: Rgb, text: &str) -> f32 {
        let font = face.font();
        let (outlines, charmap) = (font.outline_glyphs(), font.charmap());
        let metrics = font.glyph_metrics(Size::new(size), LocationRef::default());
        let mut pen_x = x;
        for character in text.chars() {
            let glyph = charmap.map(character).unwrap_or_default();
            if let Some(outline) = outlines.get(glyph) {
                let mut contours = Contours { origin: (pen_x, baseline), ..Contours::default() };
                if outline.draw(DrawSettings::unhinted(Size::new(size), LocationRef::default()), &mut contours).is_ok() {
                    contours.finish();
                    self.fill(&contours.done, color);
                }
            }
            pen_x += metrics.advance_width(glyph).unwrap_or(0.0);
        }
        pen_x - x
    }

    fn fill(&mut self, contours: &[Vec<(f32, f32)>], color: Rgb) {
        const ROWS: i32 = 4;
        let points = contours.iter().flatten();
        let Some((left, top, right, bottom)) = points.fold(None, |bounds: Option<(f32, f32, f32, f32)>, &(x, y)| {
            Some(bounds.map_or((x, y, x, y), |(l, t, r, b)| (l.min(x), t.min(y), r.max(x), b.max(y))))
        }) else {
            return;
        };
        let (left, width) = (left.floor() as i64, (right.ceil() - left.floor()) as usize + 1);
        for row in top.floor() as i64..bottom.ceil() as i64 {
            let mut coverage = vec![0.0f32; width];
            for sample in 0..ROWS {
                let y = row as f32 + (sample as f32 + 0.5) / ROWS as f32;
                let mut crossings: Vec<(f32, i32)> = Vec::new();
                for contour in contours {
                    for k in 0..contour.len() {
                        let (a, b) = (contour[k], contour[(k + 1) % contour.len()]);
                        if (a.1 <= y) != (b.1 <= y) {
                            crossings.push((a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0), if b.1 > a.1 { 1 } else { -1 }));
                        }
                    }
                }
                crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
                let mut winding = 0;
                for &[a, b] in crossings.array_windows() {
                    winding += a.1;
                    if winding == 0 {
                        continue;
                    }
                    let (from, to) = (a.0 - left as f32, b.0 - left as f32);
                    for (cell, covered) in coverage.iter_mut().enumerate().take(to.ceil() as usize).skip(from.floor().max(0.0) as usize) {
                        *covered += (to.min(cell as f32 + 1.0) - from.max(cell as f32)).max(0.0) / ROWS as f32;
                    }
                }
            }
            for (column, &amount) in coverage.iter().enumerate() {
                self.blend(left + column as i64, row, color, amount);
            }
        }
    }

    pub fn within(&self, longest: u32) -> Page {
        let side = self.width.max(self.height).max(longest);
        let (width, height) = ((self.width * longest / side).max(1), (self.height * longest / side).max(1));
        let full = image::ImageBuffer::<image::Rgba<u8>, &[u8]>::from_raw(self.width, self.height, &self.rgba).expect("the page holds width times height pixels");
        Page { width, height, rgba: image::imageops::thumbnail(&full, width, height).into_raw() }
    }

    pub fn png(&self) -> Vec<u8> {
        let mut png = Vec::new();
        let mut encoder = png::Encoder::new(&mut png, self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
        let mut writer = encoder.write_header().expect("PNG header into memory");
        writer.write_image_data(&self.rgba).expect("PNG data into memory");
        writer.finish().expect("PNG end into memory");
        png
    }
}

fn byte(channel: f32) -> u8 {
    (channel.clamp(0.0, 1.0) * 255.0).round() as u8
}

pub(super) fn width(size: f32, face: Face, text: &str) -> f32 {
    let font = face.font();
    let charmap = font.charmap();
    let metrics = font.glyph_metrics(Size::new(size), LocationRef::default());
    text.chars().map(|character| metrics.advance_width(charmap.map(character).unwrap_or_default()).unwrap_or(0.0)).sum()
}

pub(super) fn fitted(text: &str, size: f32, face: Face, room: f32) -> String {
    if width(size, face, text) <= room {
        return text.to_owned();
    }
    let mut short: String = text.to_owned();
    while !short.is_empty() && width(size, face, &format!("{short}\u{2026}")) > room {
        short.pop();
    }
    format!("{}\u{2026}", short.trim_end())
}
