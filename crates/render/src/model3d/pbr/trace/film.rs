use bytemuck::{Pod, Zeroable};
use rayon::prelude::*;

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
pub(super) struct Pixel {
    light: [f32; 4],
    color: [f32; 4],
    normal: [f32; 4],
}

fn display(x: f32) -> u8 {
    let v = if x < 0.0031308 { x * 12.92 } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 };
    (v * 255.0 + 0.5) as u8
}

fn luminance(rgb: [f32; 4]) -> f32 {
    0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
}

fn filter(image: &[Pixel], width: usize, step: usize, dst: &mut [[f32; 4]]) {
    let height = image.len() / width;
    dst.par_iter_mut().enumerate().for_each(|(i, output)| {
        let p = image[i];
        let (x, y) = (i % width, i / width);
        let l = luminance(p.light);
        let mut rgb = [0.0; 3];
        let mut total = 0.0;
        let mut variance = 0.0;
        let taps = |coord: usize, limit: usize| {
            let start = coord - (coord / step).min(2) * step;
            (start..=(coord + 2 * step).min(limit - 1)).step_by(step)
        };
        for v in taps(y, height) {
            for u in taps(x, width) {
                let q = image[v * width + u];
                if q.light[3] == 0.0 { continue; }
                let mut d = 0.0;
                for k in 0..3 {
                    d += 120.0 * (p.color[k] - q.color[k]).powi(2);
                    d += 32.0 * (p.normal[k] - q.normal[k]).powi(2);
                }
                let delta = luminance(q.light) - l;
                let noise = p.color[3] + q.color[3];
                d += delta * delta / (4.0 * noise + (0.025 * l + 0.0008).powi(2));
                d += (p.normal[3] - q.normal[3]).abs() * 75.0;
                let kernel = [1.0, 0.6666667, 0.16666667];
                let w = (-d).exp() * kernel[x.abs_diff(u) / step] * kernel[y.abs_diff(v) / step];
                total += w;
                variance += w * w * q.color[3];
                for (k, channel) in rgb.iter_mut().enumerate() {
                    *channel += q.light[k] * w;
                }
            }
        }
        let inv = 1.0 / total.max(1e-8);
        *output = [rgb[0] * inv, rgb[1] * inv, rgb[2] * inv, (variance * inv * inv).max(p.color[3] * 0.16)];
    });
}

pub(super) fn develop(mut image: Vec<Pixel>, width: usize, samples: u32, stage: u8, subject: Option<[f32; 2]>) -> Vec<u8> {
    let hero = subject.is_some();
    image.par_iter_mut().for_each(|p| {
        let alpha = p.light[3] / samples as f32;
        let coverage = p.light[3].max(1.0);
        p.light = p.light.map(|x| x / coverage);
        p.color = p.color.map(|x| x / coverage);
        p.normal = p.normal.map(|x| x / coverage);
        p.light[3] = alpha;
        p.color[3] = (p.color[3] - luminance(p.light).powi(2)).max(0.0) / (coverage - 1.0).max(1.0);
        let reflectance = luminance(p.color) + 0.025;
        p.color[3] /= reflectance * reflectance;
        for k in 0..3 {
            p.light[k] /= reflectance;
            p.color[k] = p.color[k].sqrt();
        }
    });
    let mut scratch = vec![[0.0; 4]; image.len()];
    for step in [1, 2, 4, 8] {
        filter(&image, width, step, &mut scratch);
        image.par_iter_mut().zip(&scratch).for_each(|(p, s)| {
            p.light[..3].copy_from_slice(&s[..3]);
            p.color[3] = s[3];
        });
    }
    image.par_iter_mut().for_each(|p| {
        let reflectance = luminance(p.color.map(|c| c * c)) + 0.025;
        for c in &mut p.light[..3] { *c *= reflectance; }
    });
    drop(scratch);
    let height = image.len() / width;
    let mut lid = Vec::new();
    let mut highlights = Vec::new();
    let mut shadows = Vec::new();
    let mut energy = [0.0_f64; 2];
    let mut count = [0_u32; 2];
    for (i, p) in image.iter().enumerate().step_by((image.len() / 300_000).max(1)) {
        if p.light[3] < 0.5 { continue; }
        let ground = usize::from(p.normal[3] < 0.0);
        let y = luminance(p.light);
        if ground == 0 {
            if let Some([cx, cy]) = subject {
                let x = (i % width).abs_diff(cx as usize);
                let row = (i / width).abs_diff(cy as usize);
                if x < width / 19 && row < width / 25 { lid.push(y); }
            }
            shadows.push(y);
            highlights.push(p.light[0].max(p.light[1]).max(p.light[2]));
        }
        energy[ground] += f64::from(y.max(0.0001).ln());
        count[ground] += 1;
    }
    let quantile = |values: &mut [f32], fraction: f32| {
        let index = ((values.len() as f32 * fraction) as usize).min(values.len().saturating_sub(1));
        if values.is_empty() { 0.0 } else { *values.select_nth_unstable_by(index, f32::total_cmp).1 }
    };
    let low = quantile(&mut shadows, 0.02);
    let black = if hero { 0.0 } else if stage == 3 { (low * 0.98).min(0.095) } else { (low * 0.87).min(0.018) };
    let white = quantile(&mut highlights, 0.996).max(0.12);
    let mean = |i: usize| (energy[i] / f64::from(count[i].max(1))).exp() as f32;
    let floor = if stage == 3 { 1.95 / (white - black).max(0.12) } else { 1.1 / white };
    let gain = (0.145 / mean(0).max(0.001)).clamp(0.42, 3.8).max(floor).min(4.6 / white);
    let gain = if lid.is_empty() { gain } else {
        (0.102 / quantile(&mut lid, 0.50).max(0.012)).clamp(0.32, 5.0)
    };
    let ground_gain = match stage {
        1 => (0.017 / mean(1)).clamp(0.35, 1.3),
        2 => (0.032 / mean(1)).clamp(0.38, 1.4),
        3 => (0.95 / mean(1)).clamp(0.7, 2.8),
        4 => (0.057 / mean(1)).clamp(0.30, 1.7),
        5 => (0.46 / mean(1)).clamp(0.5, 2.4),
        _ => gain,
    };
    let glow_width = width.div_ceil(8);
    let mut glow = vec![[0.0; 3]; glow_width * height.div_ceil(8)];
    for (i, p) in image.iter().enumerate() {
        if p.normal[3] <= 0.0 || p.light[3] < 0.95 { continue; }
        let bright = (luminance(p.light) * gain - 1.0).clamp(0.0, 1.0);
        let tile = &mut glow[i / width / 8 * glow_width + i % width / 8];
        for (k, v) in tile.iter_mut().enumerate() { *v += bright * p.light[k].min(white) * gain / 64.0; }
    }
    let mut out = vec![0; image.len() * 4];
    out.par_chunks_exact_mut(4).enumerate().for_each(|(i, pixel)| {
        let p = image[i];
        if p.light[3] == 0.0 { return; }
        let (x, y) = (i % width, i / width);
        let dx = (x as f32 + 0.5) / width as f32 - 0.5;
        let dy = (y as f32 + 0.5) / height as f32 - 0.5;
        let vignette = 1.0 - 0.42 * (dx * dx + dy * dy);
        let share = if stage == 5 { (0.5 + 0.55 * p.normal[3]).clamp(0.0, 1.0) } else { f32::from(p.normal[3] >= 0.0) };
        let exposure = ground_gain + (gain - ground_gain) * share;
        let mut rgb = [0, 1, 2].map(|k| ((p.light[k] - black).max(0.0) * exposure * vignette).powf(1.08));
        for v in (y / 8).saturating_sub(2)..=(y / 8 + 2).min(height.div_ceil(8) - 1) {
            for u in (x / 8).saturating_sub(2)..=(x / 8 + 2).min(glow_width - 1) {
                let r2 = (x as f32 / 8.0 - u as f32 - 0.5).powi(2) + (y as f32 / 8.0 - v as f32 - 0.5).powi(2);
                let w = (1.0 - 0.16 * r2).max(0.0).powi(3) * if hero { 0.055 } else { 0.004 };
                for k in 0..3 { rgb[k] += w * glow[v * glow_width + u][k]; }
            }
        }
        let peak = rgb[0].max(rgb[1]).max(rgb[2]);
        let shoulder = (peak - 0.45).max(0.0);
        let compressed = peak - shoulder + 0.51 * shoulder / (0.51 + shoulder);
        let noise = ((i as u32).wrapping_mul(0x9e3779b9) ^ (i as u32).wrapping_mul(0x85157af5).rotate_left(11)) as f32 / u32::MAX as f32;
        for k in 0..3 {
            let mut base = compressed * rgb[k] / peak.max(1e-6);
            if hero {
                let shoulder = (rgb[k] - 0.35).max(0.0);
                base = rgb[k] - shoulder + 0.65 * shoulder / (0.65 + shoulder);
            }
            pixel[k] = display(base + (noise - 0.5) * 0.009 * base.sqrt());
        }
        pixel[3] = (p.light[3] * 255.0 + 0.5) as u8;
    });
    out
}
