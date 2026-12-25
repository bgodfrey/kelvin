use std::fs;
use std::path::Path;
use std::process::ExitCode;

use kelvin_engine::gerber::{self, Viewport};
use kelvin_engine::sch::wx_image::chunk;

fn png_gray(width: u32, height: u32, pixels: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity((width as usize + 1) * height as usize);
    for row in pixels.chunks(width as usize) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut zlib = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (index, block) in blocks.iter().enumerate() {
        zlib.push(u8::from(index + 1 == blocks.len()));
        zlib.extend_from_slice(&(block.len() as u16).to_le_bytes());
        zlib.extend_from_slice(&(!(block.len() as u16)).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in &raw {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    zlib.extend_from_slice(&(b << 16 | a).to_be_bytes());
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut header = Vec::new();
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 0, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &header);
    chunk(&mut out, b"IDAT", &zlib);
    chunk(&mut out, b"IEND", &[]);
    out
}

pub fn run(args: &[&str]) -> ExitCode {
    let [input, output, max_pixels] = args else {
        eprintln!("usage: cargo xtask fab-render <gerber> <out.png> <longest-side-pixels>");
        return ExitCode::FAILURE;
    };
    let Ok(max_pixels) = max_pixels.parse::<f64>() else {
        eprintln!("the pixel size must be a number");
        return ExitCode::FAILURE;
    };
    let image = match gerber::read_file(Path::new(input)) {
        Ok((_, image)) => image,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let scene = image.scene();
    let bounds = scene.bounds();
    if bounds.is_empty() {
        eprintln!("the file has no drawable items");
        return ExitCode::FAILURE;
    }
    let pitch = (bounds.max_x - bounds.min_x).max(bounds.max_y - bounds.min_y) / max_pixels;
    let view = Viewport::covering(&bounds, pitch);
    let (width, height, gray) = scene.render(&view).to_gray(1);
    let inverted: Vec<u8> = gray.iter().map(|value| 255 - value).collect();
    fs::write(output, png_gray(width, height, &inverted)).expect("write PNG");
    println!("{output}: {width}x{height} px at {:.2} um/px", pitch / 100.0);
    ExitCode::SUCCESS
}
