use std::collections::VecDeque;

use rayon::prelude::*;

use crate::gerber::{read_excellon, read_gerber, Bounds, ExcellonDefaults, Geo, GerberImage, Scene, Viewport};

use super::canvas::{Canvas, Rgb};
use super::checks::{Check, Level};

const SAMPLES: u32 = 3;
const BAND_ROWS: u32 = 32;
const WIDTH: u32 = 1600;
const MARGIN: u32 = 32;
const GAP: u32 = 16;
const VIEW_HEIGHT: u32 = 540;
const TILE_HEIGHT: u32 = 250;
const TILES: u32 = 4;
const SIDE_WIDTH: u32 = 1200;
const SIDE_MARGIN: u32 = 64;

const PAPER: Rgb = [244, 242, 238];
const CARD: Rgb = [255, 255, 255];
const INK: Rgb = [30, 30, 32];
const MUTED: Rgb = [112, 110, 104];
const DARK: Rgb = [24, 26, 30];
const SUBSTRATE: Rgb = [22, 82, 54];
const COVERED_COPPER: Rgb = [46, 128, 82];
const BARE: Rgb = [156, 138, 92];
const FINISH: Rgb = [218, 180, 92];
const SILK: Rgb = [244, 244, 236];
const HOLE: Rgb = [26, 24, 22];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Top,
    Inner,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Function {
    Copper(Side),
    Mask(Side),
    Silk(Side),
    Paste(Side),
    Edge,
    Drill,
    Other,
}

pub struct Produced {
    pub name: String,
    pub function: Function,
    image: GerberImage,
}

pub(super) fn file_function(text: &str) -> &str {
    text.split_once("TF.FileFunction,").map_or("", |(_, rest)| rest.split(['*', '\n', '\r']).next().unwrap_or(""))
}

fn classify(attribute: &str) -> Function {
    let side = if attribute.ends_with("Bot") || attribute.contains(",Bot") { Side::Bottom } else { Side::Top };
    match attribute.split(',').next().unwrap_or("") {
        "Copper" => Function::Copper(if attribute.contains(",Inr") { Side::Inner } else { side }),
        "Soldermask" => Function::Mask(side),
        "Legend" => Function::Silk(side),
        "Paste" => Function::Paste(side),
        "Profile" => Function::Edge,
        "Plated" | "NonPlated" | "MixedPlating" => Function::Drill,
        _ => Function::Other,
    }
}

pub fn drill_hits(produced: &[Produced]) -> usize {
    produced.iter().filter(|file| file.function == Function::Drill).map(|file| file.image.holes().len()).sum()
}

pub fn read(files: &[(String, Vec<u8>)]) -> Vec<Produced> {
    files
        .par_iter()
        .filter(|(name, _)| !name.ends_with(".gbrjob"))
        .map(|(name, bytes)| {
            let text = String::from_utf8_lossy(bytes);
            let drill = text.starts_with("M48");
            let function = if drill { Function::Drill } else { classify(file_function(&text)) };
            let image = if drill { read_excellon(bytes, ExcellonDefaults::default()) } else { read_gerber(bytes) }.expect("Kelvin wrote this file");
            Produced { name: name.clone(), function, image }
        })
        .collect()
}

fn view_for(bounds: &Bounds, width: u32, height: u32) -> Viewport {
    let (w, h) = (bounds.max_x - bounds.min_x, bounds.max_y - bounds.min_y);
    let pitch = (w / f64::from((width - 12) * SAMPLES)).max(h / f64::from((height - 12) * SAMPLES)).max(1.0);
    let (columns, rows) = (width * SAMPLES, height * SAMPLES);
    Viewport {
        origin_x: bounds.min_x - (f64::from(columns) * pitch - w) / 2.0,
        origin_y: bounds.min_y - (f64::from(rows) * pitch - h) / 2.0,
        pitch,
        width: columns,
        height: rows,
    }
}

fn coverage(scene: &Scene, view: &Viewport) -> Vec<u8> {
    let index = scene.index(view, BAND_ROWS * SAMPLES);
    let bands: Vec<Vec<u8>> = (0..index.band_count()).into_par_iter().map(|band| scene.render_band(view, &index, band).to_gray(SAMPLES).2).collect();
    bands.concat()
}

fn trace(geo: &Geo, view: &Viewport, mut mark: impl FnMut(i64, i64)) {
    let mut walk = |length: f64, at: &dyn Fn(f64) -> (f64, f64)| {
        let steps = (length / view.pitch * 2.0).ceil().max(1.0) as u32;
        for step in 0..=steps {
            let (x, y) = at(f64::from(step) / f64::from(steps));
            mark(((x - view.origin_x) / view.pitch).floor() as i64, ((y - view.origin_y) / view.pitch).floor() as i64);
        }
    };
    let mut walk_line = |[ax, ay]: [f64; 2], [bx, by]: [f64; 2]| walk((bx - ax).hypot(by - ay), &|t| (ax + (bx - ax) * t, ay + (by - ay) * t));
    match geo {
        Geo::Capsule { a, b, .. } => walk_line(*a, *b),
        Geo::Arc { c: [x, y], r, start, sweep, .. } => walk(r * sweep.to_radians().abs(), &|t| {
            let angle = (start + sweep * t).to_radians();
            (x + r * angle.cos(), y + r * angle.sin())
        }),
        Geo::Polygon(points) => {
            for (index, a) in points.iter().enumerate() {
                walk_line(*a, points[(index + 1) % points.len()]);
            }
        }
        _ => {}
    }
}

fn hairline(image: &GerberImage, view: &Viewport) -> Vec<u8> {
    let (width, height) = (i64::from(view.width / SAMPLES), i64::from(view.height / SAMPLES));
    let coarse = Viewport { pitch: view.pitch * f64::from(SAMPLES), width: width as u32, height: height as u32, ..*view };
    let mut line = vec![0u8; (width * height) as usize];
    for item in &image.items {
        if let Some(geo) = image.prepare(item) {
            trace(&geo, &coarse, |x, y| {
                if x >= 0 && y >= 0 && x < width && y < height {
                    line[(y * width + x) as usize] = 255;
                }
            });
        }
    }
    line
}

fn board_area(edge: &GerberImage, view: &Viewport) -> Option<Vec<u8>> {
    let (width, height) = (view.width as usize, view.height as usize);
    let mut line = vec![false; width * height];
    for item in &edge.items {
        if let Some(geo) = edge.prepare(item) {
            trace(&geo, view, |x, y| {
                if x >= 0 && y >= 0 && (x as usize) < width && (y as usize) < height {
                    line[y as usize * width + x as usize] = true;
                }
            });
        }
    }
    let mut depth = vec![u16::MAX; width * height];
    let mut queue = VecDeque::new();
    depth[0] = 0;
    queue.push_back(0usize);
    while let Some(at) = queue.pop_front() {
        let (x, y) = (at % width, at / width);
        let neighbors = [(x > 0).then(|| at - 1), (x + 1 < width).then(|| at + 1), (y > 0).then(|| at - width), (y + 1 < height).then(|| at + width)];
        for next in neighbors.into_iter().flatten() {
            let enters = line[next] && !line[at];
            let through = depth[at] + u16::from(enters);
            if through < depth[next] {
                depth[next] = through;
                if enters {
                    queue.push_back(next);
                } else {
                    queue.push_front(next);
                }
            }
        }
    }
    let inside: Vec<bool> = (0..width * height).map(|at| line[at] || depth[at] % 2 == 1).collect();
    if !(0..width * height).any(|at| !line[at] && inside[at]) {
        return None;
    }
    let out_width = width / SAMPLES as usize;
    let mut counts = vec![0u32; out_width * (height / SAMPLES as usize)];
    for (at, _) in inside.iter().enumerate().filter(|(_, inside)| **inside) {
        counts[(at / width / SAMPLES as usize) * out_width + (at % width) / SAMPLES as usize] += 1;
    }
    Some(counts.into_iter().map(|count| (count * 255 / (SAMPLES * SAMPLES)) as u8).collect())
}

fn mix(a: Rgb, b: Rgb, amount: f64) -> Rgb {
    std::array::from_fn(|i| (f64::from(a[i]) + (f64::from(b[i]) - f64::from(a[i])) * amount).round() as u8)
}

struct Composite {
    pixels: Vec<(Rgb, f64)>,
    closed: bool,
}

fn composite(files: &[Produced], side: Side, view: &Viewport) -> Composite {
    let size = (view.width / SAMPLES * (view.height / SAMPLES)) as usize;
    let merged = |wanted: &dyn Fn(Function) -> bool| {
        let mut total = vec![0u8; size];
        for file in files.iter().filter(|file| wanted(file.function)) {
            for (sum, value) in total.iter_mut().zip(coverage(&file.image.scene(), view)) {
                *sum = (*sum).max(value);
            }
        }
        total
    };
    let ((copper, mask), (silk, drills)) = rayon::join(
        || rayon::join(|| merged(&|f| f == Function::Copper(side)), || merged(&|f| f == Function::Mask(side))),
        || rayon::join(|| merged(&|f| f == Function::Silk(side)), || merged(&|f| f == Function::Drill)),
    );
    let area = files.iter().find(|file| file.function == Function::Edge).and_then(|file| board_area(&file.image, view));
    let closed = area.is_some();
    let area = area.unwrap_or_else(|| vec![255; size]);
    let part = |values: &[u8], at: usize| f64::from(values[at]) / 255.0;
    let pixels = (0..size)
        .map(|at| {
            let covered = mix(SUBSTRATE, COVERED_COPPER, part(&copper, at));
            let open = mix(BARE, FINISH, part(&copper, at));
            let mut color = mix(covered, open, part(&mask, at));
            color = mix(color, SILK, part(&silk, at) * (1.0 - part(&mask, at)));
            color = mix(color, HOLE, part(&drills, at));
            (color, part(&area, at))
        })
        .collect();
    Composite { pixels, closed }
}

fn draw_composite(canvas: &mut Canvas, composite: &Composite, x: u32, y: u32, width: u32, mirrored: bool) {
    for (at, (color, alpha)) in composite.pixels.iter().enumerate() {
        let (column, row) = (at as u32 % width, at as u32 / width);
        let column = if mirrored { width - 1 - column } else { column };
        canvas.blend(i64::from(x + column), i64::from(y + row), *color, *alpha);
    }
}

fn tile_color(function: Function) -> Rgb {
    match function {
        Function::Copper(Side::Top) => [214, 92, 80],
        Function::Copper(Side::Bottom) => [86, 142, 222],
        Function::Copper(Side::Inner) => [206, 168, 72],
        Function::Mask(_) => [170, 112, 190],
        Function::Silk(_) => [232, 232, 222],
        Function::Paste(_) => [150, 176, 190],
        Function::Edge => [240, 214, 90],
        Function::Drill => [120, 210, 160],
        Function::Other => [180, 180, 180],
    }
}

fn level_color(level: Level) -> Rgb {
    match level {
        Level::Pass => [46, 140, 86],
        Level::Info => [70, 108, 160],
        Level::Warn => [196, 132, 20],
        Level::Fail => [196, 58, 48],
    }
}

fn common_stem(files: &[Produced]) -> &str {
    let Some(first) = files.first() else { return "" };
    let shared = files.iter().fold(first.name.len(), |shared, file| first.name.bytes().zip(file.name.bytes()).take(shared).take_while(|(a, b)| a == b).count());
    first.name[..shared].rfind(['-', '.']).map_or("", |at| &first.name[..=at])
}

pub struct Sheet<'a> {
    pub title: &'a str,
    pub facts: &'a str,
    pub files: &'a [Produced],
    pub checks: &'a [Check],
}

fn framed(files: &[Produced]) -> Result<Bounds, String> {
    let mut bounds = Bounds::empty();
    let edge: Vec<&Produced> = files.iter().filter(|file| file.function == Function::Edge).collect();
    let framing: Vec<&Produced> = if edge.iter().any(|file| !file.image.scene().bounds().is_empty()) { edge } else { files.iter().collect() };
    for file in framing {
        bounds.include(&file.image.scene().bounds());
    }
    if bounds.is_empty() {
        return Err("the exported files draw nothing".to_string());
    }
    Ok(bounds)
}

pub fn side_picture(files: &[Produced], side: Side) -> Result<Vec<u8>, String> {
    let bounds = framed(files)?;
    let aspect = (bounds.max_y - bounds.min_y) / (bounds.max_x - bounds.min_x).max(1.0);
    let height = ((f64::from(SIDE_WIDTH) * aspect).round() as u32).clamp(300, 2400);
    let view = view_for(&bounds, SIDE_WIDTH, height);
    let mut canvas = Canvas::new(SIDE_WIDTH + 2 * SIDE_MARGIN, height + 2 * SIDE_MARGIN, PAPER);
    draw_composite(&mut canvas, &composite(files, side, &view), SIDE_MARGIN, SIDE_MARGIN, SIDE_WIDTH, side == Side::Bottom);
    canvas.png()
}

pub fn render(sheet: &Sheet) -> Result<Vec<u8>, String> {
    let bounds = framed(sheet.files)?;
    let tile_width = (WIDTH - 2 * MARGIN - (TILES - 1) * GAP) / TILES;
    let view_width = (WIDTH - 2 * MARGIN - GAP) / 2;
    let tile_rows = (sheet.files.len() as u32).div_ceil(TILES);
    let check_rows = sheet.checks.len() as u32;
    let views_top = 100;
    let tiles_top = views_top + VIEW_HEIGHT + 56;
    let checks_top = tiles_top + tile_rows * (TILE_HEIGHT + 28 + GAP) + 20;
    let height = checks_top + 36 + check_rows * 26 + MARGIN;
    let mut canvas = Canvas::new(WIDTH, height, PAPER);
    canvas.text(f64::from(MARGIN), 36.0, 26.0, INK, sheet.title);
    canvas.text(f64::from(MARGIN), 72.0, 14.0, MUTED, sheet.facts);

    let view = view_for(&bounds, view_width, VIEW_HEIGHT);
    let (top, bottom) = rayon::join(|| composite(sheet.files, Side::Top, &view), || composite(sheet.files, Side::Bottom, &view));
    for (index, (side, composite)) in [(Side::Top, top), (Side::Bottom, bottom)].into_iter().enumerate() {
        let x = MARGIN + index as u32 * (view_width + GAP);
        canvas.fill(i64::from(x), i64::from(views_top), i64::from(view_width), i64::from(VIEW_HEIGHT), CARD);
        draw_composite(&mut canvas, &composite, x, views_top, view_width, side == Side::Bottom);
        let mut label = if side == Side::Top { "Top, as seen from above".to_string() } else { "Bottom, mirrored as seen from below".to_string() };
        if !composite.closed {
            label.push_str(". The outline is not closed.");
        }
        canvas.text(f64::from(x), f64::from(views_top + VIEW_HEIGHT + 18), 14.0, MUTED, &label);
    }

    let tile_view = view_for(&bounds, tile_width, TILE_HEIGHT);
    let stem = common_stem(sheet.files);
    let outline: Vec<Vec<u8>> = sheet.files.iter().filter(|file| file.function == Function::Edge).map(|file| hairline(&file.image, &tile_view)).collect();
    let inks: Vec<Vec<u8>> = sheet
        .files
        .par_iter()
        .map(|file| if file.function == Function::Edge { hairline(&file.image, &tile_view) } else { coverage(&file.image.scene(), &tile_view) })
        .collect();
    for (index, (file, ink)) in sheet.files.iter().zip(inks).enumerate() {
        let x = MARGIN + (index as u32 % TILES) * (tile_width + GAP);
        let y = tiles_top + (index as u32 / TILES) * (TILE_HEIGHT + 28 + GAP);
        canvas.fill(i64::from(x), i64::from(y), i64::from(tile_width), i64::from(TILE_HEIGHT), DARK);
        for edge in &outline {
            canvas.paint(i64::from(x), i64::from(y), tile_width, edge, MUTED, 0.7);
        }
        let empty = file.image.items.is_empty();
        canvas.paint(i64::from(x), i64::from(y), tile_width, &ink, tile_color(file.function), 1.0);
        if empty {
            canvas.text(f64::from(x + 12), f64::from(y + 20), 13.0, PAPER, "empty layer");
        }
        let label = file.name.get(stem.len()..).filter(|_| !stem.is_empty()).unwrap_or(&file.name);
        canvas.fitted_text(f64::from(x), f64::from(y + TILE_HEIGHT + 14), 13.0, f64::from(tile_width), INK, label);
    }

    canvas.text(f64::from(MARGIN), f64::from(checks_top + 8), 18.0, INK, "Preflight");
    for (index, check) in sheet.checks.iter().enumerate() {
        let y = f64::from(checks_top + 44 + index as u32 * 26);
        canvas.text(f64::from(MARGIN), y, 13.0, level_color(check.level), check.level.word());
        canvas.text(f64::from(MARGIN + 52), y, 13.0, INK, &check.title);
        canvas.fitted_text(f64::from(MARGIN + 320), y, 13.0, f64::from(WIDTH - 2 * MARGIN - 320), MUTED, &check.detail);
    }
    canvas.png()
}
