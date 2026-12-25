// Port of KiCad 10.0.8 bitmap2component/bitmap2cmp_frame.cpp (IMAGE_SIZE) and bitmap2component/bitmap2cmp_panel.cpp (OpenProjectFiles, binarize, negateGreyscaleImage, ExportToBuffer).
// Forced by wxWidgets 3.2: the density of a JPEG file is the JFIF density of the file, and of a BMP file the pixels per metre of the DIB header divided by 100 (a count per centimetre); GIF files have none (wxJPEGHandler::LoadFile, LoadDib of wxBMPHandler).

use super::potrace::Bitmap;
use super::{OutputFormat, convert_bitmap};
use crate::geom::util::ki_round;
use crate::plot::png;

pub const DEFAULT_DPI: i32 = 300;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SizeUnit {
    Mm,
    Inch,
    Unscaled,
}

#[derive(Clone, Copy, Debug)]
pub struct ImageSize {
    unit: SizeUnit,
    output_size: f64,
    original_dpi: i32,
    original_size_pixels: i32,
}

impl ImageSize {
    pub fn new() -> ImageSize {
        ImageSize { unit: SizeUnit::Mm, output_size: 0.0, original_dpi: DEFAULT_DPI, original_size_pixels: 0 }
    }

    pub fn set_original_dpi(&mut self, dpi: i32) {
        self.original_dpi = dpi;
    }

    pub fn set_original_size_pixels(&mut self, pixels: i32) {
        self.original_size_pixels = pixels;
    }

    pub fn original_size_pixels(&self) -> i32 {
        self.original_size_pixels
    }

    pub fn output_size(&self) -> f64 {
        self.output_size
    }

    pub fn unit(&self) -> SizeUnit {
        self.unit
    }

    pub fn set_output_size(&mut self, size: f64, unit: SizeUnit) {
        self.output_size = size;
        self.unit = unit;
    }

    pub fn set_output_size_from_initial_image_size(&mut self) {
        self.original_dpi = self.original_dpi.max(1);
        self.output_size = match self.unit {
            SizeUnit::Mm => f64::from(self.original_size_pixels) / f64::from(self.original_dpi) * 25.4,
            SizeUnit::Inch => f64::from(self.original_size_pixels) / f64::from(self.original_dpi),
            SizeUnit::Unscaled => f64::from(self.original_dpi),
        };
    }

    pub fn output_dpi(&self) -> i32 {
        let dpi = match self.unit {
            SizeUnit::Mm => (f64::from(self.original_size_pixels) / (self.output_size / 25.4)) as i32,
            SizeUnit::Inch => (f64::from(self.original_size_pixels) / self.output_size) as i32,
            SizeUnit::Unscaled => ki_round(self.output_size),
        };
        dpi.max(1)
    }

    pub fn set_unit(&mut self, unit: SizeUnit) {
        if unit == self.unit {
            return;
        }
        let size_mm = match self.unit {
            SizeUnit::Mm => self.output_size,
            SizeUnit::Inch => self.output_size * 25.4,
            SizeUnit::Unscaled => {
                if self.output_size != 0.0 {
                    f64::from(self.original_size_pixels) / self.output_size * 25.4
                } else {
                    0.0
                }
            }
        };
        self.output_size = match unit {
            SizeUnit::Mm => size_mm,
            SizeUnit::Inch => size_mm / 25.4,
            SizeUnit::Unscaled => {
                if size_mm != 0.0 {
                    f64::from(self.original_size_pixels) / size_mm * 25.4
                } else {
                    0.0
                }
            }
        };
        self.unit = unit;
    }
}

impl Default for ImageSize {
    fn default() -> ImageSize {
        ImageSize::new()
    }
}

pub fn format_output_size(size: f64, unit: SizeUnit) -> String {
    match unit {
        SizeUnit::Mm => format!("{size:.1}"),
        SizeUnit::Inch => format!("{size:.2}"),
        SizeUnit::Unscaled => ki_round(size).to_string(),
    }
}

#[derive(Clone, Debug)]
pub struct SourceImage {
    pub width: i32,
    pub height: i32,
    pub dpi_x: i32,
    pub dpi_y: i32,
    rgba: Vec<u8>,
    has_alpha: bool,
}

fn jpeg_density(data: &[u8]) -> Option<(i32, i32, i32)> {
    if data.get(..2)? != [0xff, 0xd8] {
        return None;
    }
    let mut at = 2;
    while at + 4 <= data.len() {
        if data[at] != 0xff {
            return None;
        }
        let marker = data[at + 1];
        if marker == 0xff {
            at += 1;
            continue;
        }
        if marker == 0xda || marker == 0xd9 {
            return None;
        }
        let length = u16::from_be_bytes([data[at + 2], data[at + 3]]) as usize;
        let body = data.get(at + 4..at + 2 + length)?;
        if marker == 0xe0 && body.len() >= 12 && &body[..5] == b"JFIF\0" {
            let density = |offset: usize| i32::from(u16::from_be_bytes([body[offset], body[offset + 1]]));
            return Some((i32::from(body[7]), density(8), density(10)));
        }
        at += 2 + length;
    }
    None
}

fn bmp_density(data: &[u8]) -> Option<(i32, i32)> {
    if data.get(..2)? != b"BM" {
        return None;
    }
    let word = |at: usize| data.get(at..at + 4).map(|bytes| i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]));
    if word(14)? == 12 {
        return None;
    }
    Some((word(38)? / 100, word(42)? / 100))
}

pub fn stated_density(data: &[u8]) -> (i32, i32) {
    let (mut x, mut y, mut per_cm) = (0, 0, false);
    if let Some((unit, density_x, density_y)) = jpeg_density(data) {
        (x, y, per_cm) = (density_x, density_y, unit == 2);
    } else if let Some((density_x, density_y)) = bmp_density(data) {
        (x, y, per_cm) = (density_x, density_y, true);
    }
    if x > 1 && y > 1 {
        if per_cm { (ki_round(f64::from(x) * 2.54), ki_round(f64::from(y) * 2.54)) } else { (x, y) }
    } else {
        (DEFAULT_DPI, DEFAULT_DPI)
    }
}

impl SourceImage {
    pub fn from_png(data: &[u8]) -> Result<SourceImage, String> {
        let image = png::decode(data).map_err(|error| format!("{error:?}"))?;
        let (mut dpi_x, mut dpi_y) = (DEFAULT_DPI, DEFAULT_DPI);
        if let Some(resolution) = image.resolution && resolution.x > 1 && resolution.y > 1 {
            if resolution.per_cm {
                dpi_x = ki_round(f64::from(resolution.x) * 2.54);
                dpi_y = ki_round(f64::from(resolution.y) * 2.54);
            } else {
                dpi_x = resolution.x as i32;
                dpi_y = resolution.y as i32;
            }
        }
        Ok(SourceImage { width: image.width, height: image.height, dpi_x, dpi_y, rgba: image.rgba, has_alpha: image.has_alpha })
    }

    pub fn from_rgba(width: i32, height: i32, dpi_x: i32, dpi_y: i32, rgba: Vec<u8>, has_alpha: bool) -> SourceImage {
        SourceImage { width, height, dpi_x, dpi_y, rgba, has_alpha }
    }

    pub fn has_alpha(&self) -> bool {
        self.has_alpha
    }

    pub fn pixel_rgba(&self, x: i32, y: i32) -> [u8; 4] {
        let at = (y as usize * self.width as usize + x as usize) * 4;
        [self.rgba[at], self.rgba[at + 1], self.rgba[at + 2], self.rgba[at + 3]]
    }

    pub fn greyscale_at(&self, x: i32, y: i32, negative: bool) -> u8 {
        let [r, g, b, _] = self.pixel_rgba(x, y);
        let grey = (0.299 * f64::from(r) + 0.587 * f64::from(g) + 0.114 * f64::from(b) + 0.5) as u8;
        if negative { !grey } else { grey }
    }

    pub fn black_and_white(&self, threshold_percent: i32, negative: bool) -> Bitmap {
        let threshold = (f64::from(threshold_percent) / 100.0 * 255.0) as u8;
        let alpha_thresh = (0.7 * f64::from(threshold)) as u8;
        let mut bitmap = Bitmap::new(self.width, self.height);
        for y in 0..self.height {
            for x in 0..self.width {
                let pixel = self.greyscale_at(x, y, negative);
                let alpha = if self.has_alpha { self.pixel_rgba(x, y)[3] } else { 255 };
                bitmap.set(x, y, pixel < threshold && alpha > alpha_thresh);
            }
        }
        bitmap
    }
}

pub fn export_to_buffer(bitmap: &Bitmap, format: OutputFormat, size_x: &ImageSize, size_y: &ImageSize, layer: &str) -> super::Conversion {
    convert_bitmap(bitmap, format, size_x.output_dpi(), size_y.output_dpi(), layer)
}

pub const FOOTPRINT_LAYERS: [(&str, &str); 8] = [
    ("F.Cu", "F.Cu"),
    ("F.Silkscreen", "F.SilkS"),
    ("F.Mask", "F.Mask"),
    ("User.Drawings", "Dwgs.User"),
    ("User.Comments", "Cmts.User"),
    ("User.Eco1", "Eco1.User"),
    ("User.Eco2", "Eco2.User"),
    ("F.Fab", "F.Fab"),
];
