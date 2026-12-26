// Port of wxWidgets 3.3 src/common/imagpng.cpp (DoLoadPNGFile) and imagjpeg.cpp: the pixels, the resolution options, the alpha channel, the mask and the palette flag that wxImage::LoadFile gives.

use std::io::Cursor;

use super::{RESOLUTION_CM, Resolution, WxImage, bmp, gif};
use crate::claimed;
use crate::plot::png::{samples as png_samples, DEFLATE_RATIO};

const JPEG_RATIO: usize = 1536;

const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
const JPEG_SIGNATURE: [u8; 2] = [0xff, 0xd8];

pub fn decode(bytes: &[u8]) -> Option<WxImage> {
    if bytes.starts_with(&PNG_SIGNATURE) {
        return decode_png(bytes);
    }
    if bytes.starts_with(&JPEG_SIGNATURE) {
        return decode_jpeg(bytes);
    }
    if bytes.starts_with(b"GIF") {
        return gif::decode(bytes);
    }
    if bytes.starts_with(b"BM") {
        return bmp::decode(bytes);
    }
    None
}

pub fn decodes(bytes: &[u8]) -> bool {
    if bytes.starts_with(&PNG_SIGNATURE) {
        return png_decodes(bytes);
    }
    if bytes.starts_with(&JPEG_SIGNATURE) {
        return jpeg_decodes(bytes);
    }
    decode(bytes).is_some()
}

fn libjpeg_start(bytes: &[u8]) -> Option<(mozjpeg::decompress::DecompressStarted<&[u8]>, bool)> {
    use mozjpeg::ColorSpace::{JCS_CMYK, JCS_RGB, JCS_YCCK};
    let header = mozjpeg::Decompress::new_mem(bytes).ok()?;
    let cmyk = matches!(header.color_space(), JCS_CMYK | JCS_YCCK);
    let started = header.to_colorspace(if cmyk { JCS_CMYK } else { JCS_RGB }).ok()?;
    Some((started, cmyk))
}

fn jpeg_decodes(bytes: &[u8]) -> bool {
    let rows = || {
        let (mut started, cmyk) = libjpeg_start(bytes)?;
        let mut row = vec![0u8; started.width() * if cmyk { 4 } else { 3 }];
        for _ in 0..started.height() {
            started.read_scanlines_into(&mut row[..]).ok()?;
        }
        started.finish().ok()
    };
    // Forced by libjpeg: a fatal decoding error leaves mozjpeg as an unwind.
    std::panic::catch_unwind(rows).is_ok_and(|read| read.is_some())
}

fn libjpeg_samples(bytes: &[u8]) -> Option<(usize, usize, Vec<u8>, bool)> {
    let (mut started, cmyk) = libjpeg_start(bytes)?;
    let size = started.width() as u64 * started.height() as u64 * if cmyk { 4 } else { 3 };
    claimed::check("The image size", size, 1, bytes.len().saturating_mul(JPEG_RATIO).max(1 << 30)).ok()?;
    let samples = started.read_scanlines::<u8>().ok()?;
    let (width, height) = (started.width(), started.height());
    started.finish().ok()?;
    Some((width, height, samples, cmyk))
}

fn cmyk_to_rgb(&[c, m, y, k]: &[u8; 4]) -> [u8; 3] {
    let k = i32::from(k);
    [c, m, y].map(|level| {
        let level = 255 - k + k * (255 - i32::from(level)) / 255;
        if level > 255 { 0 } else { (255 - level) as u8 }
    })
}

fn decode_jpeg(bytes: &[u8]) -> Option<WxImage> {
    // Forced by libjpeg: a fatal decoding error leaves mozjpeg as an unwind.
    let (width, height, samples, cmyk) = std::panic::catch_unwind(|| libjpeg_samples(bytes)).ok()??;
    let rgb = if cmyk { samples.as_chunks().0.iter().flat_map(cmyk_to_rgb).collect() } else { samples };
    Some(WxImage { width, height, rgb, alpha: None, mask: None, palette: false, resolution: jfif_density(bytes) })
}

fn shown_level(value: u16, depth: png::BitDepth) -> u8 {
    match depth {
        png::BitDepth::Sixteen => (value >> 8) as u8,
        png::BitDepth::Eight => value as u8,
        png::BitDepth::Four => value as u8 * 17,
        png::BitDepth::Two => value as u8 * 85,
        png::BitDepth::One => value as u8 * 255,
    }
}

fn png_reader(bytes: &[u8]) -> Option<png::Reader<Cursor<&[u8]>>> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::IDENTITY);
    decoder.ignore_checksums(false);
    decoder.read_info().ok()
}

fn png_decodes(bytes: &[u8]) -> bool {
    let Some(mut reader) = png_reader(bytes) else { return false };
    let info = reader.info();
    let (width, height) = info.size();
    if width == 0 || height == 0 || reader.output_buffer_size().is_none() {
        return false;
    }
    let every_index_has_a_colour = info.color_type != png::ColorType::Indexed
        || info.palette.as_deref().is_some_and(|palette| palette.len() / 3 >= 1 << info.bit_depth as u8);
    if !every_index_has_a_colour {
        return decode_png(bytes).is_some();
    }
    loop {
        match reader.next_row() {
            Ok(Some(_)) => {}
            Ok(None) => return true,
            Err(_) => return false,
        }
    }
}

fn decode_png(bytes: &[u8]) -> Option<WxImage> {
    let mut reader = png_reader(bytes)?;
    let size = claimed::check("The image size", reader.output_buffer_size()? as u64, 1, bytes.len().saturating_mul(DEFLATE_RATIO)).ok()?;
    let mut buffer = vec![0u8; size];
    let frame = reader.next_frame(&mut buffer).ok()?;
    let info = reader.info();
    let (width, height) = (frame.width as usize, frame.height as usize);
    if width == 0 || height == 0 {
        return None;
    }
    let depth = frame.bit_depth;
    let line = frame.line_size;
    let palette = info.palette.as_deref();
    let transparency = info.trns.as_deref();
    let mut rgb = Vec::with_capacity(width * height * 3);
    let mut alpha = Vec::new();
    let key: Option<Vec<u16>> = match (frame.color_type, transparency) {
        (png::ColorType::Grayscale, Some(&[low])) => Some(vec![u16::from(low)]),
        (png::ColorType::Grayscale, Some(trns @ [_, _, ..])) => Some(png_samples(&trns[..2], 16)),
        (png::ColorType::Rgb, Some(trns @ [_, _, _])) => Some(png_samples(trns, 8)),
        (png::ColorType::Rgb, Some(trns @ [_, _, _, _, _, _, ..])) => Some(png_samples(&trns[..6], 16)),
        _ => None,
    };
    let level = |value: u16| shown_level(value, depth);
    for row in buffer.chunks_exact(line).take(height) {
        for pixel in png_samples(row, depth as u8).chunks_exact(frame.color_type.samples()).take(width) {
            let opaque = || if key.as_deref() == Some(pixel) { 0 } else { 255 };
            match (frame.color_type, pixel) {
                (png::ColorType::Indexed, &[index]) => {
                    let index = usize::from(if depth == png::BitDepth::Sixteen { index >> 8 } else { index });
                    rgb.extend_from_slice(palette?.as_chunks::<3>().0.get(index)?);
                    if let Some(trns) = transparency {
                        alpha.push(trns.get(index).copied().unwrap_or(255));
                    }
                }
                (_, &[grey, ref rest @ ..]) if rest.len() < 2 => {
                    rgb.extend([level(grey); 3]);
                    match *rest {
                        [stored, ..] => alpha.push(level(stored)),
                        [] if transparency.is_some() => alpha.push(opaque()),
                        [] => {}
                    }
                }
                (_, &[r, g, b, ref rest @ ..]) => {
                    rgb.extend([r, g, b].map(level));
                    match *rest {
                        [stored, ..] => alpha.push(level(stored)),
                        [] if transparency.is_some() => alpha.push(opaque()),
                        [] => {}
                    }
                }
                _ => unreachable!("a pixel has one to four samples"),
            }
        }
    }
    let resolution = match info.pixel_dims {
        Some(dimensions) if dimensions.unit == png::Unit::Meter => Resolution { x: (dimensions.xppu / 100) as i32, y: (dimensions.yppu / 100) as i32, unit: RESOLUTION_CM },
        Some(dimensions) => Resolution { x: dimensions.xppu as i32, y: dimensions.yppu as i32, unit: 0 },
        None => Resolution::default(),
    };
    Some(WxImage {
        width,
        height,
        rgb,
        alpha: alpha.iter().any(|&level| level != 255).then_some(alpha),
        mask: None,
        palette: frame.color_type == png::ColorType::Indexed,
        resolution,
    })
}

fn jpeg_segments(data: &[u8]) -> impl Iterator<Item = (u8, usize, &[u8])> {
    let mut rest = data.get(JPEG_SIGNATURE.len()..).unwrap_or_default();
    std::iter::from_fn(move || {
        let &[0xff, marker, high, low, ref body @ ..] = rest else { return None };
        let length = usize::from(u16::from_be_bytes([high, low]));
        rest = rest.get(2 + length..).unwrap_or_default();
        Some((marker, length, body))
    })
}

fn jfif_resolution((marker, length, body): (u8, usize, &[u8])) -> Option<Resolution> {
    match *body {
        [b'J', b'F', b'I', b'F', 0, _, _, unit, x0, x1, y0, y1, ..] if marker == 0xe0 && length >= 16 && body.len() + 2 >= length => {
            let [x, y] = [[x0, x1], [y0, y1]].map(|pair| i32::from(u16::from_be_bytes(pair)));
            Some(Resolution { x, y, unit: i32::from(unit) })
        }
        _ => None,
    }
}

fn jfif_density(bytes: &[u8]) -> Resolution {
    jpeg_segments(bytes).take_while(|&(marker, ..)| marker != 0xda).find_map(jfif_resolution).unwrap_or_default()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub width: u32,
    pub height: u32,
    pub resolution: Resolution,
    pub per_metre: Option<u32>,
}

fn png_header(data: &[u8]) -> Option<Header> {
    let (mut size, mut resolution, mut per_metre) = (None, Resolution::default(), None);
    let mut rest = data.get(PNG_SIGNATURE.len()..)?;
    while let Some((&[l0, l1, l2, l3, ref kind @ ..], after)) = rest.split_first_chunk::<8>()
        && after.len() >= 4
    {
        let (body, after) = after.split_at_checked(u32::from_be_bytes([l0, l1, l2, l3]) as usize)?;
        let pair = body.first_chunk().map(|&[x0, x1, x2, x3, y0, y1, y2, y3]| (u32::from_be_bytes([x0, x1, x2, x3]), u32::from_be_bytes([y0, y1, y2, y3])));
        match (kind, pair) {
            (b"IHDR", Some(_)) => size = pair,
            (b"pHYs", Some((x, y))) if body.len() == 9 => {
                let per_cm = body.ends_with(&[1]);
                per_metre = per_cm.then_some(x);
                resolution = if per_cm { Resolution { x: (x / 100) as i32, y: (y / 100) as i32, unit: RESOLUTION_CM } } else { Resolution { x: x as i32, y: y as i32, unit: 0 } };
            }
            (b"IDAT", _) => break,
            _ => {}
        }
        rest = after.get(4..)?;
    }
    size.map(|(width, height)| Header { width, height, resolution, per_metre })
}

fn jpeg_header(data: &[u8]) -> Option<Header> {
    let mut resolution = Resolution::default();
    for segment in jpeg_segments(data) {
        if jfif_resolution(segment).is_some() {
            resolution = jfif_density(data);
        }
        if let (0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf, _, &[_, h0, h1, w0, w1, ..]) = segment {
            let [width, height] = [[w0, w1], [h0, h1]].map(|pair| u32::from(u16::from_be_bytes(pair)));
            return Some(Header { width, height, resolution, per_metre: None });
        }
    }
    None
}

fn bmp_header(data: &[u8]) -> Option<Header> {
    let desc = bmp::header(data)?;
    Some(Header { width: desc.width as u32, height: desc.height.unsigned_abs(), resolution: desc.resolution(), per_metre: None })
}

pub fn header(data: &[u8]) -> Option<Header> {
    if data.starts_with(&PNG_SIGNATURE) {
        png_header(data)
    } else if data.starts_with(&JPEG_SIGNATURE) {
        jpeg_header(data)
    } else if data.starts_with(b"GIF") {
        gif::frame_size(data).map(|(width, height)| Header { width, height, resolution: Resolution::default(), per_metre: None })
    } else if data.starts_with(b"BM") {
        bmp_header(data)
    } else {
        None
    }
}
