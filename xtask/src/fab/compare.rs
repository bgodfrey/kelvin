use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;
use std::time::Instant;
use std::{fs, path::PathBuf};

use kelvin_engine::gerber::{self, Bitmap, FileKind, GerberImage, Hole, HoleShape, Viewport};

const BAND_ROWS: u32 = 256;
const IU_PER_UM: f64 = 100.0;
const SKIPPED_EXTENSIONS: [&str; 8] = ["gbrjob", "json", "rpt", "csv", "txt", "md", "zip", "done"];

struct Options {
    pitch_um: f64,
    max_pixels: u64,
    max_region_um2: f64,
    hole_tolerance_um: f64,
}

pub struct Entry {
    pub name: String,
    pub kind: FileKind,
    pub image: GerberImage,
}

impl Entry {
    fn is_drill(&self) -> bool {
        self.kind == FileKind::Excellon || self.image.file_function.as_ref().is_some_and(kelvin_engine::gerber::FileFunction::is_drill_file)
    }
}

pub fn run(args: &[&str]) -> ExitCode {
    let mut options = Options { pitch_um: 2.0, max_pixels: 0, max_region_um2: 0.0, hole_tolerance_um: 0.5 };
    let mut dirs = Vec::new();
    let mut rest = args.iter();
    while let Some(&argument) = rest.next() {
        let value = |rest: &mut std::slice::Iter<&str>| rest.next().and_then(|text| text.parse::<f64>().ok());
        match argument {
            "--pitch-um" => options.pitch_um = value(&mut rest).unwrap_or(f64::NAN),
            "--max-pixels" => options.max_pixels = value(&mut rest).unwrap_or(f64::NAN) as u64,
            "--max-region-um2" => options.max_region_um2 = value(&mut rest).unwrap_or(f64::NAN),
            "--hole-tolerance-um" => options.hole_tolerance_um = value(&mut rest).unwrap_or(f64::NAN),
            path => dirs.push(PathBuf::from(path)),
        }
    }
    if dirs.len() != 2 || options.pitch_um.is_nan() || options.pitch_um <= 0.0 || options.max_region_um2.is_nan() || options.hole_tolerance_um.is_nan() {
        eprintln!("usage: cargo xtask fab-compare <dir-a> <dir-b> [--pitch-um 2] [--max-pixels 0] [--max-region-um2 0] [--hole-tolerance-um 0.5]");
        return ExitCode::FAILURE;
    }
    let started = Instant::now();
    let (a, b) = match (load(&dirs[0]), load(&dirs[1])) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(error), _) | (_, Err(error)) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let mut keys: Vec<&String> = a.keys().chain(b.keys()).collect();
    keys.sort();
    keys.dedup();
    let (mut paired, mut failing, mut unmatched) = (0, 0, 0);
    for key in keys {
        match (a.get(key), b.get(key)) {
            (Some(left), Some(right)) => {
                paired += 1;
                if !compare_pair(key, left, right, &options) {
                    failing += 1;
                }
            }
            (Some(only), None) | (None, Some(only)) => {
                let side = if a.contains_key(key) { "a" } else { "b" };
                if only.is_drill() && only.image.holes().is_empty() {
                    println!("note {key} only in {side}: {} has no holes", only.name);
                } else {
                    unmatched += 1;
                    println!("UNMATCHED {key} only in {side}: {}", only.name);
                }
            }
            (None, None) => {}
        }
    }
    println!("paired {paired}, failing {failing}, unmatched {unmatched}, {:.2} s", started.elapsed().as_secs_f64());
    if failing == 0 && unmatched == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

pub fn load(dir: &Path) -> Result<BTreeMap<String, Entry>, String> {
    let mut names: Vec<PathBuf> = fs::read_dir(dir).map_err(|error| format!("{}: {error}", dir.display()))?.flatten().map(|entry| entry.path()).filter(|path| path.is_file()).collect();
    names.sort();
    let mut loaded: Vec<(String, Entry)> = Vec::new();
    for path in names {
        let name = path.file_name().expect("a file has a name").to_string_lossy().into_owned();
        let extension = path.extension().and_then(|extension| extension.to_str()).unwrap_or("").to_ascii_lowercase();
        if name.starts_with('.') || SKIPPED_EXTENSIONS.contains(&extension.as_str()) {
            continue;
        }
        let bytes = fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        if !super::is_fab_file(&path, &bytes) {
            println!("skip {name}: neither Gerber nor Excellon");
            continue;
        }
        let (kind, image) = gerber::read_file(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        loaded.push((key_of(&name, &image), Entry { name, kind, image }));
    }
    let mut entries = BTreeMap::new();
    let counts: BTreeMap<String, usize> = loaded.iter().fold(BTreeMap::new(), |mut counts, (key, _)| {
        *counts.entry(key.clone()).or_default() += 1;
        counts
    });
    for (key, entry) in loaded {
        let mut key = if counts[&key] > 1 { format!("{key}|{}", name_tail(&entry.name)) } else { key };
        while entries.contains_key(&key) {
            key.push('#');
        }
        entries.insert(key, entry);
    }
    Ok(entries)
}

fn key_of(name: &str, image: &GerberImage) -> String {
    if let Some(function) = image.drill_comment_function.as_ref().or(image.file_function.as_ref()) {
        let identity = if function.is_drill_file() { function.params[1..5].join(",") } else { function.identity() };
        return format!("function:{identity}");
    }
    let tail = name_tail(name);
    format!("name:{}", tail.to_ascii_lowercase())
}

fn compare_pair(key: &str, left: &Entry, right: &Entry, options: &Options) -> bool {
    let started = Instant::now();
    if left.is_drill() != right.is_drill() {
        println!("FAIL {key} a={} b={}: one file is a drill file and the other is not", left.name, right.name);
        return false;
    }
    let messages = format!("messages a={} b={}", left.image.messages.len(), right.image.messages.len());
    if left.is_drill() {
        let (missing, extra, total) = compare_holes(&left.image.holes(), &right.image.holes(), options.hole_tolerance_um * IU_PER_UM);
        let ok = missing.is_empty() && extra.is_empty();
        println!("{} {key} a={} b={} holes={total} missing_in_b={} extra_in_b={} {messages}", if ok { "ok  " } else { "FAIL" }, left.name, right.name, missing.len(), extra.len());
        for hole in missing.iter().take(5) {
            println!("     only in a: {}", describe(hole));
        }
        for hole in extra.iter().take(5) {
            println!("     only in b: {}", describe(hole));
        }
        return ok;
    }
    let result = raster_diff(&left.image, &right.image, options.pitch_um);
    let area = result.largest_pixels as f64 * options.pitch_um * options.pitch_um;
    let ok = result.diff_pixels <= options.max_pixels && area <= options.max_region_um2;
    println!(
        "{} {key} a={} b={} diff_px={} regions={} largest_um2={area:.1} raster={}x{} {messages} {:.2} s",
        if ok { "ok  " } else { "FAIL" },
        left.name,
        right.name,
        result.diff_pixels,
        result.regions,
        result.width,
        result.height,
        started.elapsed().as_secs_f64()
    );
    ok
}

pub struct RasterDiff {
    pub diff_pixels: u64,
    pub largest_pixels: u64,
    pub regions: usize,
    pub width: u32,
    pub height: u32,
}

pub fn raster_diff(a: &GerberImage, b: &GerberImage, pitch_um: f64) -> RasterDiff {
    let (scene_a, scene_b) = (a.scene(), b.scene());
    let mut bounds = scene_a.bounds();
    bounds.include(&scene_b.bounds());
    if bounds.is_empty() {
        return RasterDiff { diff_pixels: 0, largest_pixels: 0, regions: 0, width: 0, height: 0 };
    }
    let view = Viewport::covering(&bounds, pitch_um * IU_PER_UM);
    let (index_a, index_b) = (scene_a.index(&view, BAND_ROWS), scene_b.index(&view, BAND_ROWS));
    let mut regions = Regions::default();
    for band in 0..index_a.band_count() {
        regions.add_band(&scene_a.render_band(&view, &index_a, band).xor(&scene_b.render_band(&view, &index_b, band)));
    }
    regions.finish(view.width, view.height)
}

#[derive(Clone, Copy)]
struct Run {
    start: u32,
    end: u32,
    id: usize,
}

#[derive(Default)]
pub(super) struct Regions {
    parent: Vec<usize>,
    area: Vec<u64>,
    previous: Vec<Run>,
    total: u64,
}

impl Regions {
    fn find(&mut self, mut index: usize) -> usize {
        while self.parent[index] != index {
            self.parent[index] = self.parent[self.parent[index]];
            index = self.parent[index];
        }
        index
    }

    fn union(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            self.parent[b] = a;
            self.area[a] += self.area[b];
            self.area[b] = 0;
        }
    }

    fn add_band(&mut self, diff: &Bitmap) {
        for row in diff.first_row..diff.first_row + diff.rows {
            self.add_row(diff.row_words(row), diff.width);
        }
    }

    pub(super) fn add_row(&mut self, words: &[u64], width: u32) {
        let mut current: Vec<Run> = Vec::new();
        runs_of_row(words, width, &mut current);
        let mut first_candidate = 0;
        for run in &mut current {
            run.id = self.parent.len();
            self.parent.push(run.id);
            self.area.push(u64::from(run.end - run.start));
            self.total += u64::from(run.end - run.start);
            while first_candidate < self.previous.len() && self.previous[first_candidate].end <= run.start {
                first_candidate += 1;
            }
            let mut candidate = first_candidate;
            while candidate < self.previous.len() && self.previous[candidate].start < run.end {
                let previous_id = self.previous[candidate].id;
                self.union(run.id, previous_id);
                candidate += 1;
            }
        }
        std::mem::swap(&mut self.previous, &mut current);
    }

    pub(super) fn finish(self, width: u32, height: u32) -> RasterDiff {
        RasterDiff { diff_pixels: self.total, largest_pixels: self.area.iter().copied().max().unwrap_or(0), regions: self.area.iter().filter(|&&area| area > 0).count(), width, height }
    }
}

fn runs_of_row(words: &[u64], width: u32, out: &mut Vec<Run>) {
    let mut x = 0u32;
    while x < width {
        let word = words[(x / 64) as usize] >> (x % 64);
        if word == 0 {
            x = (x / 64 + 1) * 64;
            continue;
        }
        let start = x + word.trailing_zeros();
        let mut end = start;
        while end < width {
            let before = end % 64;
            let zeros = (!(words[(end / 64) as usize] >> before)).trailing_zeros();
            end += zeros;
            if before + zeros < 64 {
                break;
            }
        }
        let end = end.min(width);
        out.push(Run { start, end, id: 0 });
        x = end;
    }
}

fn anchor(shape: &HoleShape) -> (i64, i64) {
    match shape {
        HoleShape::Round { center, .. } => (i64::from(center.x), i64::from(center.y)),
        HoleShape::Slot { start, .. } | HoleShape::Arc { start, .. } => (i64::from(start.x), i64::from(start.y)),
    }
}

fn close(a: kelvin_engine::geom::V2, b: kelvin_engine::geom::V2, tolerance: i64) -> bool {
    (i64::from(a.x) - i64::from(b.x)).abs() <= tolerance && (i64::from(a.y) - i64::from(b.y)).abs() <= tolerance
}

fn same_hole(a: &Hole, b: &Hole, tolerance_iu: f64) -> bool {
    let tolerance = tolerance_iu.ceil() as i64;
    let width = |x: i32, y: i32| (i64::from(x) - i64::from(y)).abs() <= tolerance;
    a.plated == b.plated
        && match (a.shape, b.shape) {
            (HoleShape::Round { center: c1, diameter: d1 }, HoleShape::Round { center: c2, diameter: d2 }) => close(c1, c2, tolerance) && width(d1, d2),
            (HoleShape::Slot { start: s1, end: e1, width: w1 }, HoleShape::Slot { start: s2, end: e2, width: w2 }) => close(s1, s2, tolerance) && close(e1, e2, tolerance) && width(w1, w2),
            (HoleShape::Arc { start: s1, end: e1, center: c1, width: w1 }, HoleShape::Arc { start: s2, end: e2, center: c2, width: w2 }) => close(s1, s2, tolerance) && close(e1, e2, tolerance) && close(c1, c2, tolerance) && width(w1, w2),
            _ => false,
        }
}

pub fn compare_holes(a: &[Hole], b: &[Hole], tolerance_iu: f64) -> (Vec<Hole>, Vec<Hole>, usize) {
    let tolerance = tolerance_iu.ceil() as i64;
    let mut order: Vec<usize> = (0..b.len()).collect();
    order.sort_by_key(|&index| anchor(&b[index].shape));
    let mut used = vec![false; b.len()];
    let mut missing = Vec::new();
    for hole in a {
        let low = anchor(&hole.shape).0 - tolerance;
        let first = order.partition_point(|&index| anchor(&b[index].shape).0 < low);
        let found = order[first..].iter().take_while(|&&index| anchor(&b[index].shape).0 <= low + 2 * tolerance).find(|&&index| !used[index] && same_hole(hole, &b[index], tolerance_iu)).copied();
        match found {
            Some(index) => used[index] = true,
            None => missing.push(*hole),
        }
    }
    let extra = b.iter().zip(&used).filter(|(_, used)| !**used).map(|(hole, _)| *hole).collect();
    (missing, extra, a.len())
}

fn describe(hole: &Hole) -> String {
    let mm = |iu: i32| f64::from(iu) / 1e5;
    let plated = match hole.plated {
        Some(true) => "plated",
        Some(false) => "non-plated",
        None => "plating unknown",
    };
    match hole.shape {
        HoleShape::Round { center, diameter } => format!("round x={:.4} y={:.4} d={:.4} mm, {plated}", mm(center.x), mm(center.y), mm(diameter)),
        HoleShape::Slot { start, end, width } => format!("slot ({:.4},{:.4})-({:.4},{:.4}) w={:.4} mm, {plated}", mm(start.x), mm(start.y), mm(end.x), mm(end.y), mm(width)),
        HoleShape::Arc { start, end, center, width } => format!("arc ({:.4},{:.4})-({:.4},{:.4}) c=({:.4},{:.4}) w={:.4} mm, {plated}", mm(start.x), mm(start.y), mm(end.x), mm(end.y), mm(center.x), mm(center.y), mm(width)),
    }
}

fn name_tail(name: &str) -> &str {
    name.rfind('-').map_or(name, |index| &name[index + 1..])
}
