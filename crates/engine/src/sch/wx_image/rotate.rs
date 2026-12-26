// Port of wxWidgets 3.3.1 src/common/image.cpp (wxImage::Rotate90, Rotate180, Rotate and wxRotatePoint) and the order of KiCad 11.0.0-rc1 REFERENCE_IMAGE::PlotImage.

use crate::plot::plotter::PlotImage;

const ROTATE_EPSILON: f64 = 1e-10;

pub fn turned(image: &PlotImage, degrees: f64) -> PlotImage {
    let degrees = degrees.rem_euclid(360.0);
    let mut out = image.clone();
    if degrees == 0.0 {
        return out;
    }
    if degrees % 90.0 != 0.0 && !out.has_alpha {
        for pixel in out.rgba.chunks_exact_mut(4) {
            pixel[3] = if out.mask.is_some_and(|mask| pixel[..3] == mask) { 0 } else { 255 };
        }
        out.has_alpha = true;
        out.mask = None;
    }
    let (width, height, rgba) = turned_rgba(out.width as usize, out.height as usize, &out.rgba, degrees);
    out.width = width as i32;
    out.height = height as i32;
    out.rgba = rgba;
    out.palette = false;
    out.resolution = None;
    out
}

pub fn turned_rgba(width: usize, height: usize, rgba: &[u8], degrees: f64) -> (usize, usize, Vec<u8>) {
    let degrees = degrees.rem_euclid(360.0);
    if degrees == 0.0 {
        return (width, height, rgba.to_vec());
    }
    if degrees == 90.0 {
        return mapped(height, width, rgba, |x, y| (width - 1 - y) + x * width);
    }
    if degrees == 180.0 {
        return mapped(width, height, rgba, |x, y| (width - 1 - x) + (height - 1 - y) * width);
    }
    if degrees == 270.0 {
        return mapped(height, width, rgba, |x, y| y + (height - 1 - x) * width);
    }
    rotated(width, height, rgba, degrees * std::f64::consts::PI / 180.0)
}

fn mapped(width: usize, height: usize, rgba: &[u8], from: impl Fn(usize, usize) -> usize) -> (usize, usize, Vec<u8>) {
    let mut out = Vec::with_capacity(rgba.len());
    for y in 0..height {
        for x in 0..width {
            let at = from(x, y) * 4;
            out.extend_from_slice(&rgba[at..at + 4]);
        }
    }
    (width, height, out)
}

fn rotated(width: usize, height: usize, rgba: &[u8], angle: f64) -> (usize, usize, Vec<u8>) {
    let angle = -angle;
    let (sin, cos) = angle.sin_cos();
    let (w, h) = (width as f64, height as f64);
    let centre = ((width / 2) as f64, (height / 2) as f64);
    let rotate = |x: f64, y: f64, sin: f64| (centre.0 + (x - centre.0) * cos - (y - centre.1) * sin, centre.1 + (y - centre.1) * cos + (x - centre.0) * sin);
    let corners = [rotate(0.0, 0.0, sin), rotate(0.0, h, sin), rotate(w, 0.0, sin), rotate(w, h, sin)];
    let x1 = corners.iter().map(|p| p.0).fold(f64::INFINITY, f64::min).floor() as i64;
    let y1 = corners.iter().map(|p| p.1).fold(f64::INFINITY, f64::min).floor() as i64;
    let x2 = corners.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max).ceil() as i64;
    let y2 = corners.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max).ceil() as i64;
    let (out_width, out_height) = ((x2 - x1 + 1) as usize, (y2 - y1 + 1) as usize);
    let mut out = Vec::with_capacity(out_width * out_height * 4);
    for y in 0..out_height as i64 {
        for x in 0..out_width as i64 {
            let (sx, sy) = rotate((x + x1) as f64, (y + y1) as f64, -sin);
            if !(-0.25 < sx && sx < w - 0.75 && -0.25 < sy && sy < h - 0.75) {
                out.extend_from_slice(&[0; 4]);
                continue;
            }
            let span = |s: f64, size: f64| if 0.0 < s && s < size - 1.0 { (s.floor(), s.ceil()) } else { (s.round(), s.round()) };
            let ((ax, bx), (ay, by)) = (span(sx, w), span(sy, h));
            let points = [(ax, ay), (bx, ay), (bx, by), (ax, by)];
            let distances = points.map(|(px, py)| (sx - px) * (sx - px) + (sy - py) * (sy - py));
            let pixel = |(px, py): (f64, f64)| &rgba[(py as usize * width + px as usize) * 4..][..4];
            match distances.iter().position(|&d| d < ROTATE_EPSILON) {
                Some(exact) => out.extend_from_slice(pixel(points[exact])),
                None => {
                    let weights = distances.map(|d| 1.0 / d);
                    let total = weights[0] + weights[1] + weights[2] + weights[3];
                    let sources = points.map(pixel);
                    out.extend((0..4).map(|channel| {
                        let sum = weights[0] * f64::from(sources[0][channel])
                            + weights[1] * f64::from(sources[1][channel])
                            + weights[2] * f64::from(sources[2][channel])
                            + weights[3] * f64::from(sources[3][channel]);
                        (sum / total) as u8
                    }));
                }
            }
        }
    }
    (out_width, out_height, out)
}
