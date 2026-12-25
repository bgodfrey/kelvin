// Port of wxWidgets 3.3.1 src/common/imagbmp.cpp (wxBMPHandler::LoadDib and LoadBMPData for a .bmp file).

use super::{RESOLUTION_CM, Resolution, WxImage};

const BI_RGB: i32 = 0;
const BI_RLE8: i32 = 1;
const BI_RLE4: i32 = 2;
const BI_BITFIELDS: i32 = 3;

struct Stream<'a> {
    data: &'a [u8],
    at: usize,
}

impl Stream<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let bytes = self.data.get(self.at..)?.first_chunk::<N>()?;
        self.at += N;
        Some(*bytes)
    }

    fn byte(&mut self) -> Option<u8> {
        self.take::<1>().map(|[byte]| byte)
    }

    fn word(&mut self) -> Option<u16> {
        self.take().map(u16::from_le_bytes)
    }

    fn dword(&mut self) -> Option<u32> {
        self.take().map(u32::from_le_bytes)
    }

    fn long(&mut self) -> Option<i32> {
        self.take().map(i32::from_le_bytes)
    }
}

pub struct Desc {
    pub width: usize,
    pub height: i32,
    bpp: u16,
    comp: i32,
    masks: [u32; 4],
    palette: Vec<[u8; 3]>,
    colours: usize,
    resolution: Option<(i32, i32)>,
    offset: usize,
}

impl Desc {
    pub fn resolution(&self) -> Resolution {
        self.resolution.map_or_else(Resolution::default, |(x, y)| Resolution { x, y, unit: RESOLUTION_CM })
    }
}

pub fn header(data: &[u8]) -> Option<Desc> {
    let mut stream = Stream { data, at: 0 };
    stream.take::<10>()?;
    let offset = usize::try_from(stream.long()?).unwrap_or(0);
    let header_size = stream.long()?;
    let first_version = header_size == 12;
    let (width, height) = if first_version {
        (i32::from(stream.word()? as i16), i32::from(stream.word()? as i16))
    } else {
        (stream.long()?, stream.long()?)
    };
    if !(1..=32767).contains(&width) || height > 32767 || height == 0 || height == i32::MIN {
        return None;
    }
    stream.word()?;
    let bpp = stream.word()?;
    if !matches!(bpp, 1 | 4 | 8 | 16 | 24 | 32) {
        return None;
    }
    let mut desc = Desc { width: width as usize, height, bpp, comp: BI_RGB, masks: [0; 4], palette: Vec::new(), colours: 0, resolution: None, offset };
    let mut header_read = 0;
    if !first_version {
        desc.comp = stream.long()?;
        let fits = match desc.comp {
            BI_RGB => true,
            BI_RLE4 => bpp == 4,
            BI_RLE8 => bpp == 8,
            BI_BITFIELDS => bpp == 16 || bpp == 32,
            _ => false,
        };
        if !fits {
            return None;
        }
        stream.long()?;
        desc.resolution = Some((stream.long()? / 100, stream.long()? / 100));
        desc.colours = usize::try_from(stream.long()?).ok().filter(|&colours| colours <= 256)?;
        stream.long()?;
        header_read = 40;
        if desc.comp == BI_BITFIELDS {
            let count = if header_size >= 56 { 4 } else { 3 };
            for at in 0..count {
                desc.masks[at] = stream.dword()?;
            }
            header_read += 4 * count as i32;
        }
        if header_size > header_read {
            stream.at += (header_size - header_read) as usize;
        }
    }
    let mut read = 14 + header_size.max(header_read).max(0) as usize;
    if desc.colours == 0 && bpp < 16 {
        desc.colours = 1 << bpp;
    }
    for _ in 0..desc.colours {
        let [b, g, r] = stream.take()?;
        if !first_version {
            stream.byte()?;
        }
        desc.palette.push([r, g, b]);
        read += if first_version { 3 } else { 4 };
    }
    desc.offset = stream.at + desc.offset.saturating_sub(read);
    Some(desc)
}

fn upscale_to_8_bits(value: u8, bits: u32) -> u8 {
    if bits >= 8 {
        return value;
    }
    let value = value.checked_shl(8 - bits).unwrap_or(0);
    value | value.checked_shr(bits).unwrap_or(0)
}

#[derive(Clone, Copy, Default)]
struct Channel {
    shift: u32,
    bits: u32,
}

impl Channel {
    fn new(mut mask: u32) -> Channel {
        let mut channel = Channel::default();
        while mask != 0 && (mask & 1 == 0 || mask > 0xff) {
            mask >>= 1;
            channel.shift += 1;
        }
        while mask != 0 {
            mask >>= 1;
            channel.bits += 1;
        }
        channel
    }

    fn of(self, pixel: u32) -> u8 {
        upscale_to_8_bits(pixel.checked_shr(self.shift).unwrap_or(0) as u8, self.bits)
    }
}

struct Canvas {
    width: usize,
    height: usize,
    rgb: Vec<u8>,
    upside_down: bool,
}

impl Canvas {
    fn line(&self, row: usize) -> usize {
        if self.upside_down { self.height - 1 - row } else { row }
    }

    fn put(&mut self, line: usize, column: usize, colour: [u8; 3]) {
        let at = (line * self.width + column) * 3;
        if let Some(pixel) = self.rgb.get_mut(at..at + 3) {
            pixel.copy_from_slice(&colour);
        }
    }
}

fn load_data(desc: &Desc, stream: &mut Stream) -> Option<(Canvas, Option<Vec<u8>>)> {
    let (width, height) = (desc.width, desc.height.unsigned_abs() as usize);
    let mut canvas = Canvas { width, height, rgb: Vec::new(), upside_down: desc.height > 0 };
    canvas.rgb.try_reserve_exact(width * height * 3).ok()?;
    canvas.rgb.resize(width * height * 3, 0);
    let bpp = usize::from(desc.bpp);
    let colour = |index: u8| desc.palette.get(usize::from(index)).copied().unwrap_or_default();
    let mut channels = [Channel::default(); 3];
    let mut alpha = None;
    if bpp == 16 || bpp == 32 {
        let mut alpha_mask = 0;
        let masks = if desc.comp == BI_BITFIELDS {
            let [r, g, b, a] = desc.masks;
            if [r, g, b] == [0x00ff_0000, 0x0000_ff00, 0x0000_00ff] {
                alpha_mask = a;
            }
            [r, g, b]
        } else if bpp == 16 {
            [0x7c00, 0x03e0, 0x001f]
        } else {
            [0x00ff_0000, 0x0000_ff00, 0x0000_00ff]
        };
        if alpha_mask == 0xff00_0000 {
            let mut levels = Vec::new();
            levels.try_reserve_exact(width * height).ok()?;
            levels.resize(width * height, 0u8);
            alpha = Some(levels);
        }
        channels = masks.map(Channel::new);
    }
    let run_length = desc.comp == BI_RLE4 || desc.comp == BI_RLE8;
    if run_length {
        let background = colour(0);
        for pixel in canvas.rgb.chunks_exact_mut(3) {
            pixel.copy_from_slice(&background);
        }
    }
    let line_size = (width * bpp).div_ceil(32) * 4;
    let mut opaque_somewhere = false;
    let mut row = 0;
    while row < height {
        let mut line = canvas.line(row);
        let mut line_position = 0;
        let mut column = 0;
        while column < width {
            if bpp < 16 {
                line_position += 1;
                let byte = stream.byte()?;
                if bpp == 1 {
                    for bit in 0..8 {
                        if column >= width {
                            break;
                        }
                        canvas.put(line, column, colour(u8::from(byte & (0x80 >> bit) != 0)));
                        column += 1;
                    }
                } else if run_length {
                    let first = byte;
                    let byte = stream.byte()?;
                    let nibbles = [byte >> 4, byte & 0x0f];
                    if first != 0 {
                        for at in 0..usize::from(first) {
                            if column >= width {
                                break;
                            }
                            canvas.put(line, column, colour(if bpp == 4 { nibbles[at % 2] } else { byte }));
                            column += 1;
                        }
                    } else if byte == 0 {
                        if column != 0 {
                            column = width;
                        }
                    } else if byte == 1 {
                        column = width;
                        row = height;
                    } else if byte == 2 {
                        column += usize::from(stream.byte()?);
                        row += usize::from(stream.byte()?);
                        if row >= height {
                            return None;
                        }
                        line = canvas.line(row);
                    } else if bpp == 4 {
                        let mut pair = [0u8; 2];
                        let mut read = 0;
                        for at in 0..usize::from(byte) {
                            if at % 2 == 0 {
                                read += 1;
                                let next = stream.byte()?;
                                pair = [next >> 4, next & 0x0f];
                            }
                            canvas.put(line, column, colour(pair[at % 2]));
                            column += 1;
                        }
                        if read % 2 == 1 {
                            stream.byte()?;
                        }
                    } else {
                        for _ in 0..byte {
                            let index = stream.byte()?;
                            canvas.put(line, column, colour(index));
                            column += 1;
                        }
                        if byte % 2 == 1 {
                            stream.byte()?;
                        }
                    }
                } else if bpp == 4 {
                    for index in [byte >> 4, byte & 0x0f] {
                        if column >= width {
                            break;
                        }
                        canvas.put(line, column, colour(index));
                        column += 1;
                    }
                } else {
                    canvas.put(line, column, colour(byte));
                    column += 1;
                }
            } else if bpp == 24 {
                let [b, g, r] = stream.take()?;
                line_position += 3;
                canvas.put(line, column, [r, g, b]);
                column += 1;
            } else {
                let pixel = if bpp == 16 { u32::from(stream.word()?) } else { stream.dword()? };
                line_position += bpp / 8;
                canvas.put(line, column, channels.map(|channel| channel.of(pixel)));
                if let Some(alpha) = alpha.as_mut().filter(|_| bpp == 32) {
                    let level = (pixel >> 24) as u8;
                    alpha[line * width + column] = level;
                    opaque_somewhere |= level != 0;
                }
                column += 1;
            }
        }
        while line_position < line_size && !run_length {
            line_position += 1;
            if stream.byte().is_none() {
                break;
            }
        }
        row += 1;
    }
    Some((canvas, alpha.filter(|_| opaque_somewhere)))
}

pub fn decode(data: &[u8]) -> Option<WxImage> {
    let desc = header(data)?;
    let mut stream = Stream { data, at: desc.offset };
    let (canvas, alpha) = load_data(&desc, &mut stream)?;
    Some(WxImage { width: canvas.width, height: canvas.height, rgb: canvas.rgb, alpha, mask: None, palette: desc.bpp < 16, resolution: desc.resolution() })
}
