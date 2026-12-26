// Port of wxWidgets 3.3 wxImage (src/common/image.cpp: Rotate90, ConvertToGreyscale; src/common/imagpng.cpp, imagbmp.cpp, imaggif.cpp, imagjpeg.cpp: the loaders) and KiCad 10.0.8 common/bitmap_base.cpp (mirrorImageInPlace): the pixels, the options and the palette flag of the image that KiCad keeps for a bitmap, and the PNG bytes that it writes after the pixels changed.

mod rotate;
mod bmp;
mod decode;
mod gif;
mod png_write;
#[cfg(test)]
mod tests;

pub use decode::{Header, decode, decodes, header};
pub use png_write::chunk;
pub use png_write::encode as encode_png;
pub(crate) use png_write::deflate;

pub use rotate::{turned, turned_rgba};
use crate::plot::plotter::{BitmapType, ImageResolution, PlotImage};

pub fn plot_png(image: &PlotImage, color_mode: bool) -> Vec<u8> {
    let resolution = image.resolution.map_or_else(Resolution::default, |stated| Resolution { x: stated.x as i32, y: stated.y as i32, unit: if stated.per_cm { RESOLUTION_CM } else { 0 } });
    let loaded = WxImage {
        width: image.width as usize,
        height: image.height as usize,
        rgb: image.rgba.chunks_exact(4).flat_map(|pixel| [pixel[0], pixel[1], pixel[2]]).collect(),
        alpha: image.has_alpha.then(|| image.rgba.chunks_exact(4).map(|pixel| pixel[3]).collect()),
        mask: image.mask,
        palette: image.palette,
        resolution,
    };
    encode_png(&if color_mode { loaded } else { loaded.convert_to_greyscale() })
}

pub fn load_for_plot(data: &[u8]) -> Option<PlotImage> {
    let kind = match data {
        [0xff, 0xd8, ..] => BitmapType::Jpeg,
        [b'B', b'M', ..] => BitmapType::Bmp,
        [b'G', b'I', b'F', ..] => BitmapType::Gif,
        _ => return crate::plot::png::decode(data).ok(),
    };
    let image = decode(data)?;
    let Resolution { x, y, unit } = image.resolution;
    let opacity = |at: usize| image.alpha.as_ref().map_or(255, |alpha| alpha[at]);
    Some(PlotImage {
        kind,
        width: image.width as i32,
        height: image.height as i32,
        rgba: image.rgb.chunks_exact(3).enumerate().flat_map(|(at, pixel)| [pixel[0], pixel[1], pixel[2], opacity(at)]).collect(),
        has_alpha: image.alpha.is_some(),
        mask: image.mask,
        palette: image.palette,
        opacity: 1.0,
        resolution: (x > 0 && y > 0).then_some(ImageResolution { x: x as u32, y: y as u32, per_cm: unit == RESOLUTION_CM }),
    })
}

pub const RESOLUTION_CM: i32 = 2;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Resolution {
    pub x: i32,
    pub y: i32,
    pub unit: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WxImage {
    pub width: usize,
    pub height: usize,
    pub rgb: Vec<u8>,
    pub alpha: Option<Vec<u8>>,
    pub mask: Option<[u8; 3]>,
    pub palette: bool,
    pub resolution: Resolution,
}

impl WxImage {
    pub fn rotate90(&self, clockwise: bool) -> WxImage {
        let (width, height) = (self.height, self.width);
        let mut rgb = vec![0u8; self.rgb.len()];
        let mut alpha = self.alpha.as_ref().map(|alpha| vec![0u8; alpha.len()]);
        for y in 0..self.height {
            for x in 0..self.width {
                let (new_x, new_y) = if clockwise { (self.height - 1 - y, x) } else { (y, self.width - 1 - x) };
                let (from, to) = (y * self.width + x, new_y * width + new_x);
                rgb[to * 3..to * 3 + 3].copy_from_slice(&self.rgb[from * 3..from * 3 + 3]);
                if let (Some(new), Some(old)) = (alpha.as_mut(), self.alpha.as_ref()) {
                    new[to] = old[from];
                }
            }
        }
        WxImage { width, height, rgb, alpha, mask: self.mask, palette: false, resolution: self.resolution }
    }

    pub fn mirror_left_right(&mut self) {
        for y in 0..self.height {
            for x in 0..self.width / 2 {
                let (low, high) = (y * self.width + x, y * self.width + self.width - 1 - x);
                for channel in 0..3 {
                    self.rgb.swap(low * 3 + channel, high * 3 + channel);
                }
                if let Some(alpha) = self.alpha.as_mut() {
                    alpha.swap(low, high);
                }
            }
        }
    }

    pub fn mirror_top_bottom(&mut self) {
        for y in 0..self.height / 2 {
            let (low, high) = (y, self.height - 1 - y);
            for x in 0..self.width {
                let (a, b) = (low * self.width + x, high * self.width + x);
                for channel in 0..3 {
                    self.rgb.swap(a * 3 + channel, b * 3 + channel);
                }
                if let Some(alpha) = self.alpha.as_mut() {
                    alpha.swap(a, b);
                }
            }
        }
    }

    pub fn convert_to_greyscale(&self) -> WxImage {
        let grey = |pixel: &[u8]| (0.299 * f64::from(pixel[0]) + 0.587 * f64::from(pixel[1]) + 0.114 * f64::from(pixel[2]) + 0.5) as u8;
        let mut image = self.clone();
        for pixel in image.rgb.chunks_exact_mut(3) {
            if self.mask != Some([pixel[0], pixel[1], pixel[2]]) {
                pixel.fill(grey(pixel));
            }
        }
        image
    }
}
