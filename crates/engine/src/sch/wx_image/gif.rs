// Port of wxWidgets 3.3.1 src/common/gifdecod.cpp (wxGIFDecoder::LoadGIF, dgif, getcode, ConvertToImage for the first frame).

use super::{Resolution, WxImage};
use crate::claimed;

const LZW_PIXELS_PER_BYTE: usize = 4096;

const END_OF_DATA: u8 = b';';
const EXTENSION: u8 = b'!';
const SEPARATOR: u8 = b',';
const GRAPHICS_CONTROL: u8 = 0xf9;
const COMMENT: u8 = 0xfe;
const MASK: [u8; 3] = [255, 0, 255];
const ALPHABET: usize = 4096 + 1;

struct Stream<'a> {
    data: &'a [u8],
    at: usize,
    ended: bool,
}

impl<'a> Stream<'a> {
    fn byte(&mut self) -> Option<u8> {
        let byte = self.data.get(self.at).copied();
        match byte {
            Some(_) => self.at += 1,
            None => self.ended = true,
        }
        byte
    }

    fn read(&mut self, length: usize) -> Option<&'a [u8]> {
        let data: &'a [u8] = self.data;
        let bytes = data.get(self.at..self.at + length);
        match bytes {
            Some(_) => self.at += length,
            None => {
                self.at = data.len();
                self.ended = true;
            }
        }
        bytes
    }

    fn skip(&mut self, length: usize) -> bool {
        let fits = self.at + length <= self.data.len();
        if fits {
            self.at += length;
        }
        fits
    }

    fn skip_sub_blocks(&mut self) -> bool {
        loop {
            match self.byte() {
                Some(0) => return true,
                Some(length) if self.skip(usize::from(length)) => {}
                _ => return false,
            }
        }
    }
}

#[derive(Default)]
struct Codes<'a> {
    block: &'a [u8],
    remaining_bits: u32,
    last_byte: u32,
}

impl<'a> Codes<'a> {
    fn next(&mut self, stream: &mut Stream<'a>, bits: u32, end: usize) -> usize {
        let mut code = (self.last_byte >> (8 - self.remaining_bits)) & ((1 << bits) - 1);
        while bits > self.remaining_bits {
            if self.block.is_empty() {
                let length = match stream.byte() {
                    Some(length) if length != 0 => usize::from(length),
                    _ => {
                        code = end as u32;
                        break;
                    }
                };
                match stream.read(length) {
                    Some(block) => self.block = block,
                    None => return end,
                }
            }
            self.last_byte = u32::from(self.block[0]);
            self.block = &self.block[1..];
            let mask = (1 << (bits - self.remaining_bits)) - 1;
            code += (self.last_byte & mask) << self.remaining_bits;
            self.remaining_bits += 8;
        }
        self.remaining_bits = self.remaining_bits.wrapping_sub(bits) & 7;
        code as usize
    }
}

struct Frame {
    width: usize,
    height: usize,
    transparent: Option<u8>,
    palette: [[u8; 3]; 256],
    colours: usize,
    pixels: Vec<u8>,
}

fn decompress(stream: &mut Stream, frame: &mut Frame, interlaced: bool, root_bits: u32) -> Option<()> {
    let mut prefix = vec![0isize; ALPHABET];
    let mut tail = vec![0isize; ALPHABET];
    let mut stack = vec![0isize; ALPHABET];
    let clear = 1isize << Some(root_bits).filter(|&bits| bits < 12)?;
    let end = clear + 1;
    let (mut code_bits, mut free, mut last_possible) = (root_bits + 1, clear + 2, (clear << 1) - 1);
    let (mut last_code, mut first_character) = (-1, -1);
    let (mut pass, mut depth, mut x, mut y) = (1, 0usize, 0, 0);
    let mut codes = Codes::default();
    loop {
        let read = codes.next(stream, code_bits, end as usize) as isize;
        let mut code = read;
        if code == end {
            break;
        }
        if code == clear {
            (code_bits, free, last_possible) = (root_bits + 1, clear + 2, (clear << 1) - 1);
            (last_code, first_character) = (-1, -1);
            continue;
        }
        if code >= free {
            code = last_code;
            stack[depth] = first_character;
            depth += 1;
        }
        while code > clear {
            stack[depth] = tail[code as usize];
            depth += 1;
            code = prefix[code as usize];
            if depth >= ALPHABET {
                return None;
            }
        }
        stack[depth] = code;
        first_character = code;
        if last_code != -1 && free <= last_possible {
            prefix[free as usize] = last_code;
            tail[free as usize] = code;
            free += 1;
            if free > last_possible && code_bits < 12 {
                code_bits += 1;
                last_possible = (1 << code_bits) - 1;
            }
        }
        let mut finished = false;
        let mut left = depth + 1;
        while left > 0 && !finished {
            left -= 1;
            if let Some(pixel) = frame.pixels.get_mut(x + y * frame.width) {
                *pixel = stack[left] as u8;
            }
            x += 1;
            if x < frame.width {
                continue;
            }
            x = 0;
            if !interlaced {
                y += 1;
                finished = y >= frame.height;
                continue;
            }
            y += match pass {
                1 | 2 => 8,
                3 => 4,
                4 => 2,
                _ => 0,
            };
            while y >= frame.height && !finished {
                pass += 1;
                match pass {
                    2 => y = 4,
                    3 => y = 2,
                    4 => y = 1,
                    _ => {
                        y = 0;
                        finished = true;
                    }
                }
            }
        }
        if finished {
            break;
        }
        depth = 0;
        last_code = read;
    }
    Some(())
}

fn colour_table(stream: &mut Stream, colours: usize, palette: &mut [[u8; 3]; 256]) -> Option<()> {
    for (entry, bytes) in palette.iter_mut().zip(stream.read(3 * colours)?.as_chunks().0) {
        *entry = *bytes;
    }
    Some(())
}

fn word(bytes: &[u8]) -> usize {
    usize::from(bytes[0]) + 256 * usize::from(bytes[1])
}

fn load(data: &[u8]) -> Option<Frame> {
    let mut stream = Stream { data, at: 0, ended: false };
    let signature = stream.read(6)?;
    if !signature.starts_with(b"GIF") {
        return None;
    }
    let animated = &signature[3..] >= b"89a".as_slice();
    let screen = stream.read(7)?;
    let (mut screen_width, mut screen_height) = (word(screen), word(&screen[2..]));
    if animated && (screen_width == 0 || screen_height == 0) {
        return None;
    }
    let mut global = [[0u8; 3]; 256];
    let mut global_colours = 0;
    if screen[4] & 0x80 != 0 {
        global_colours = 2 << (screen[4] & 0x07);
        colour_table(&mut stream, global_colours, &mut global)?;
    }
    let mut transparent = None;
    let mut first: Option<Frame> = None;
    let mut kind = 0;
    let mut done = false;
    while !done {
        let Some(next) = stream.byte() else { break };
        kind = next;
        match kind {
            END_OF_DATA => done = true,
            EXTENSION => match stream.byte() {
                Some(GRAPHICS_CONTROL) => {
                    let control = stream.read(6)?;
                    transparent = (control[1] & 0x01 != 0).then_some(control[4]);
                }
                Some(COMMENT) => loop {
                    match stream.byte() {
                        Some(0) => break,
                        Some(length) if stream.read(usize::from(length)).is_some() => {}
                        _ => {
                            done = true;
                            break;
                        }
                    }
                },
                _ => done = !stream.skip_sub_blocks(),
            },
            SEPARATOR => {
                let descriptor = stream.read(9)?;
                let (width, height) = (word(&descriptor[4..]), word(&descriptor[6..]));
                if animated {
                    if first.is_none() {
                        screen_width = screen_width.max(width);
                        screen_height = screen_height.max(height);
                    } else if width == 0 || width > screen_width || height == 0 || height > screen_height {
                        return None;
                    }
                }
                let mut frame = Frame { width, height, transparent, palette: global, colours: global_colours, pixels: Vec::new() };
                let size = claimed::check("The number of pixels", width.checked_mul(height)? as u64, 1, data.len().saturating_mul(LZW_PIXELS_PER_BYTE)).ok()?;
                frame.pixels.try_reserve_exact(size).ok()?;
                frame.pixels.resize(size, 0);
                if descriptor[8] & 0x80 != 0 {
                    frame.colours = 2 << (descriptor[8] & 0x07);
                    frame.palette = [[0; 3]; 256];
                    colour_table(&mut stream, frame.colours, &mut frame.palette)?;
                }
                let root_bits = stream.byte().filter(|&bits| bits > 0)?;
                decompress(&mut stream, &mut frame, descriptor[8] & 0x40 != 0, u32::from(root_bits))?;
                first.get_or_insert(frame);
                done |= !animated;
            }
            _ => {}
        }
    }
    let first = first?;
    while kind != END_OF_DATA {
        if stream.ended {
            return Some(first);
        }
        kind = stream.byte().unwrap_or(0xff);
        match kind {
            EXTENSION => {
                stream.byte();
                if !stream.skip_sub_blocks() {
                    return None;
                }
            }
            SEPARATOR => {
                let descriptor = stream.read(9)?;
                if descriptor[8] & 0x80 != 0 && !stream.skip(3 * (2 << (descriptor[8] & 0x07))) {
                    return None;
                }
                stream.byte()?;
                if !stream.skip_sub_blocks() {
                    return None;
                }
            }
            END_OF_DATA | 0 => {}
            _ => break,
        }
    }
    Some(first)
}

pub fn decode(data: &[u8]) -> Option<WxImage> {
    let mut frame = load(data)?;
    if frame.width == 0 || frame.height == 0 {
        return None;
    }
    let mut mask = None;
    if let Some(transparent) = frame.transparent {
        for entry in frame.palette.iter_mut().take(frame.colours) {
            if *entry == MASK {
                entry[2] = 254;
            }
        }
        frame.palette[usize::from(transparent)] = MASK;
        mask = Some(MASK);
    }
    let rgb = frame.pixels.iter().flat_map(|&index| frame.palette[usize::from(index)]).collect();
    Some(WxImage { width: frame.width, height: frame.height, rgb, alpha: None, mask, palette: frame.colours > 0, resolution: Resolution::default() })
}

pub fn frame_size(data: &[u8]) -> Option<(u32, u32)> {
    let mut stream = Stream { data, at: 0, ended: false };
    stream.read(6)?;
    let screen = stream.read(7)?;
    if screen[4] & 0x80 != 0 && !stream.skip(3 * (2 << (screen[4] & 0x07))) {
        return None;
    }
    loop {
        match stream.byte()? {
            SEPARATOR => {
                let descriptor = stream.read(9)?;
                return Some((word(&descriptor[4..]) as u32, word(&descriptor[6..]) as u32));
            }
            EXTENSION => {
                stream.byte()?;
                if !stream.skip_sub_blocks() {
                    return None;
                }
            }
            END_OF_DATA => return None,
            _ => {}
        }
    }
}
