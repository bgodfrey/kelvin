use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

pub struct Image {
    pub width: usize,
    pub height: usize,
    pixels: Vec<[u8; 3]>,
}

const TRANSPARENT: [u8; 3] = [255, 0, 255];

pub fn load(path: &Path) -> Option<Image> {
    let mut decoder = png::Decoder::new(std::io::BufReader::new(fs::File::open(path).ok()?));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buffer = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buffer).ok()?;
    let channels = info.color_type.samples();
    let pixels = buffer[..info.buffer_size()]
        .chunks(channels)
        .map(|p| match channels {
            1 => [p[0]; 3],
            2 if p[1] < 128 => TRANSPARENT,
            2 => [p[0]; 3],
            4 if p[3] < 128 => TRANSPARENT,
            _ => [p[0], p[1], p[2]],
        })
        .collect();
    Some(Image { width: info.width as usize, height: info.height as usize, pixels })
}

pub struct Look {
    pub background: f64,
    pub aspect: f64,
    pub fill: f64,
    pub colours: BTreeMap<[u8; 3], f64>,
}

fn apart(a: [u8; 3], b: [u8; 3]) -> u32 {
    a.iter().zip(b).map(|(x, y)| u32::from(x.abs_diff(y))).sum()
}

const LAYOUT_CELLS: (usize, usize) = (24, 16);

impl Image {
    fn at(&self, x: usize, y: usize) -> [u8; 3] {
        self.pixels[y * self.width + x]
    }

    fn step(&self) -> usize {
        (self.width / 400).max(1)
    }

    fn foreground(&self) -> (usize, Vec<(usize, usize, [u8; 3])>) {
        let step = self.step();
        let mut samples = 0usize;
        let mut foreground = Vec::new();
        for y in (0..self.height).step_by(step) {
            let (left, right) = (self.at(0, y), self.at(self.width - 1, y));
            for x in (0..self.width).step_by(step) {
                let colour = self.at(x, y);
                samples += 1;
                if apart(colour, left).min(apart(colour, right)) > 30 {
                    foreground.push((x, y, colour));
                }
            }
        }
        (samples, foreground)
    }

    pub fn look(&self) -> Look {
        let step = self.step();
        let (samples, foreground) = self.foreground();
        let background = 1.0 - foreground.len() as f64 / samples.max(1) as f64;
        if foreground.is_empty() {
            return Look { background, aspect: 0.0, fill: 0.0, colours: BTreeMap::new() };
        }
        let (x0, x1) = foreground.iter().fold((usize::MAX, 0), |(lo, hi), p| (lo.min(p.0), hi.max(p.0)));
        let (y0, y1) = foreground.iter().fold((usize::MAX, 0), |(lo, hi), p| (lo.min(p.1), hi.max(p.1)));
        let (w, h) = ((x1 - x0 + 1) as f64, (y1 - y0 + 1) as f64);
        let cells = (w / step as f64).ceil() * (h / step as f64).ceil();
        let mut colours = BTreeMap::new();
        for (_, _, c) in &foreground {
            *colours.entry([c[0] >> 5, c[1] >> 5, c[2] >> 5]).or_insert(0.0) += 1.0 / foreground.len() as f64;
        }
        Look { background, aspect: w / h, fill: foreground.len() as f64 / cells, colours }
    }

    fn layout(&self) -> Vec<[f64; 3]> {
        let (_, foreground) = self.foreground();
        if foreground.is_empty() {
            return vec![[0.0; 3]; LAYOUT_CELLS.0 * LAYOUT_CELLS.1];
        }
        let (x0, x1) = foreground.iter().fold((usize::MAX, 0), |(lo, hi), p| (lo.min(p.0), hi.max(p.0)));
        let (y0, y1) = foreground.iter().fold((usize::MAX, 0), |(lo, hi), p| (lo.min(p.1), hi.max(p.1)));
        let (columns, rows) = LAYOUT_CELLS;
        let mut sums = vec![([0.0; 3], 0usize); columns * rows];
        for &(x, y, colour) in &foreground {
            let column = ((x - x0) * columns / (x1 - x0 + 1)).min(columns - 1);
            let row = ((y - y0) * rows / (y1 - y0 + 1)).min(rows - 1);
            let (sum, count) = &mut sums[row * columns + column];
            for (total, channel) in sum.iter_mut().zip(colour) {
                *total += f64::from(channel);
            }
            *count += 1;
        }
        sums.into_iter().map(|(sum, count)| sum.map(|total| total / count.max(1) as f64)).collect()
    }
}

fn layout_distance(a: &[[f64; 3]], b: &[[f64; 3]]) -> f64 {
    a.iter().zip(b).map(|(p, q)| p.iter().zip(q).map(|(x, y)| (x - y).abs()).sum::<f64>()).sum::<f64>() / a.len().max(1) as f64
}

pub fn overlap(a: &Look, b: &Look) -> f64 {
    a.colours.iter().map(|(key, share)| share.min(b.colours.get(key).copied().unwrap_or(0.0))).sum()
}

pub fn board_layer(path: &Path, board_aspect: f64) -> Result<String, String> {
    let image = load(path).ok_or("not a PNG")?;
    let look = image.look();
    let ratio = look.aspect / board_aspect;
    let detail = format!("{}x{}, background {:.0}%, aspect {:.2} (board {board_aspect:.2})", image.width, image.height, look.background * 100.0, look.aspect);
    if image.width >= 200 && look.background >= 0.1 && (0.8..=1.25).contains(&ratio) { Ok(detail) } else { Err(detail) }
}

pub fn board_render(path: &Path, top: &Path, bottom: &Path, board_aspect: f64) -> Result<String, String> {
    let image = load(path).ok_or("render.png is missing or not a PNG")?;
    let (top, bottom) = (load(top).ok_or("KiCad's top render is not a PNG")?, load(bottom).ok_or("KiCad's bottom render is not a PNG")?);
    let look = image.look();
    let ratio = look.aspect / board_aspect;
    let shared = overlap(&look, &top.look());
    let layout = image.layout();
    let (to_top, to_bottom) = (layout_distance(&layout, &top.layout()), layout_distance(&layout, &bottom.layout()));
    let detail = format!(
        "{}x{}, background {:.0}%, aspect {:.2} (board {board_aspect:.2}), fill {:.2}, colours shared with KiCad's top render {:.2}, layout distance to KiCad's top {to_top:.1} and bottom {to_bottom:.1}",
        image.width,
        image.height,
        look.background * 100.0,
        look.aspect,
        look.fill,
        shared
    );
    let ok = image.width >= 1200 && look.background >= 0.1 && (0.6..=1.6).contains(&ratio) && look.fill >= 0.5 && shared >= 0.4 && to_top < to_bottom;
    if ok { Ok(detail) } else { Err(detail) }
}
