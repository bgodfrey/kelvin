use kelvin_engine::geom::V2;
use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::vcs::diff::{joined, Category, Diff, Entry, Status};

use super::page::{fitted, width, Face, Page};
use super::{shade, DiffColors};
use crate::scene::Rgb;
use crate::{Camera, Headless};

const WIDTH: u32 = 1800;
const MARGIN: u32 = 30;
const GAP: u32 = 12;
const PANE_WIDTH: u32 = (WIDTH - 2 * MARGIN - 2 * GAP) / 3;
const PANE_HEIGHT: u32 = 430;
const INNER_WIDTH: u32 = WIDTH - 2 * MARGIN;
const LEFT: f32 = MARGIN as f32;
const ROOM: f32 = INNER_WIDTH as f32;
const LINE: u32 = 34;
const CARD_LINES: usize = 8;
const HEADER_LINES: usize = 6;
const FRAME_PAD: f64 = 9.0;
const FRAME_SMALLEST: f64 = 34.0;
const FRAME_STROKE: f32 = 3.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StripOptions {
    pub dark: bool,
    pub crops: usize,
    pub longest: Option<u32>,
}

impl Default for StripOptions {
    fn default() -> StripOptions {
        StripOptions { dark: false, crops: 8, longest: None }
    }
}

impl StripOptions {
    pub fn colors(&self) -> DiffColors {
        if self.dark { DiffColors::cold() } else { DiffColors::porcelain() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Which {
    Before,
    After,
    Changes,
}

pub(super) trait Document {
    fn views(&self) -> usize;
    fn title(&self, view: usize) -> String;
    fn view_of(&self, entry: &Entry) -> Option<usize>;
    fn extent(&self, view: usize) -> (V2, V2);
    fn smallest_crop(&self) -> i32;
    fn cluster_gap(&self) -> i32;
    fn depth(&self, entry: usize, diff: &Diff) -> Option<i32>;
    fn focus_layer(&mut self, entries: &[usize], diff: &Diff) -> [Option<String>; 2];
    fn render(&mut self, gpu: &mut Headless, view: usize, which: Which, camera: &Camera, size: (u32, u32)) -> Result<Option<Vec<u8>>, String>;
}

struct Cluster {
    view: usize,
    depth: Option<i32>,
    area: Box2I,
    entries: Vec<usize>,
}

fn size_of(area: &Box2I) -> f64 {
    f64::from(area.right().saturating_sub(area.left()).max(1)) * f64::from(area.bottom().saturating_sub(area.top()).max(1))
}

fn clusters(document: &dyn Document, diff: &Diff) -> (Vec<Cluster>, Vec<usize>) {
    let mut clusters: Vec<Cluster> = Vec::new();
    let mut board_wide = Vec::new();
    let mut nets = Vec::new();
    for (at, entry) in diff.entries.iter().enumerate() {
        if entry.category == Category::Rename {
            board_wide.push(at);
            continue;
        }
        if entry.category == Category::Net {
            nets.push(at);
            continue;
        }
        let placed = entry.area.zip(document.view_of(entry));
        let Some((area, view)) = placed else {
            board_wide.push(at);
            continue;
        };
        let (lo, hi) = document.extent(view);
        let whole = size_of(&Box2I::by_corners(lo, hi));
        let large = size_of(&area) > whole / 5.0;
        let near = area.inflated_by(document.cluster_gap());
        let depth = document.depth(at, diff);
        let mut joined = Cluster { view, depth, area, entries: vec![at] };
        if !large {
            let mut k = 0;
            while k < clusters.len() {
                let other = &clusters[k];
                let mut grown = joined.area;
                grown.merge(&other.area);
                if other.view == view && other.depth == depth && other.area.intersects(&near) && size_of(&grown) <= whole / 5.0 {
                    let other = clusters.remove(k);
                    joined.area = grown;
                    joined.entries.extend(other.entries);
                } else {
                    k += 1;
                }
            }
        }
        joined.entries.sort_unstable();
        clusters.push(joined);
    }
    for at in nets {
        let entry = &diff.entries[at];
        let home = entry.area.zip(document.view_of(entry)).and_then(|(area, view)| clusters.iter().position(|cluster| cluster.view == view && cluster.area.intersects(&area)));
        match home {
            Some(home) => {
                clusters[home].entries.push(at);
                clusters[home].entries.sort_unstable();
            }
            None => board_wide.push(at),
        }
    }
    board_wide.sort_unstable();
    clusters.sort_by_key(|cluster| cluster.entries[0]);
    (clusters, board_wide)
}

fn shared_status(cluster: &Cluster, diff: &Diff) -> Option<Status> {
    let first = diff.entries[cluster.entries[0]].status;
    cluster.entries.iter().all(|&at| diff.entries[at].status == first).then_some(first)
}

fn camera(area: &Box2I, smallest: i32, size: (u32, u32), room: f64) -> Camera {
    let aspect = f64::from(size.0) / f64::from(size.1);
    let mut w = (f64::from(area.right()) - f64::from(area.left())) * room;
    let mut h = (f64::from(area.bottom()) - f64::from(area.top())) * room;
    h = h.max(f64::from(smallest));
    w = w.max(f64::from(smallest) * aspect);
    if w / h < aspect {
        w = h * aspect;
    }
    Camera {
        center: [(f64::from(area.left()) + f64::from(area.right())) / 2.0, (f64::from(area.top()) + f64::from(area.bottom())) / 2.0],
        pixels_per_nm: f64::from(size.0) / w,
        rotation_deg: 0.0,
    }
}

struct Look {
    ground: Rgb,
    card: Rgb,
    ink: Rgb,
    muted: Rgb,
    rule: Rgb,
    badge: Rgb,
}

impl Look {
    fn new(dark: bool) -> Look {
        if dark {
            Look { ground: shade(0.2, 0.012, 258.0), card: shade(0.25, 0.013, 258.0), ink: shade(0.95, 0.006, 258.0), muted: shade(0.72, 0.012, 258.0), rule: shade(0.34, 0.014, 258.0), badge: shade(0.18, 0.012, 258.0) }
        } else {
            Look { ground: shade(0.945, 0.005, 85.0), card: shade(0.995, 0.002, 85.0), ink: shade(0.24, 0.008, 85.0), muted: shade(0.49, 0.008, 85.0), rule: shade(0.88, 0.006, 85.0), badge: shade(0.995, 0.002, 85.0) }
        }
    }
}

struct Sheet<'a> {
    page: Page,
    look: Look,
    colors: DiffColors,
    diff: &'a Diff,
}

impl Sheet<'_> {
    fn status(&self, status: Status) -> Rgb {
        self.colors.of(status)
    }

    fn badge(&mut self, x: f32, y: f32, number: usize, status: Option<Status>) {
        let label = number.to_string();
        let color = status.map_or(self.look.ink, |status| self.status(status));
        self.page.disc(x, y, 20.0, self.look.card);
        self.page.disc(x, y, 17.0, color);
        let wide = width(22.0, Face::SemiBold, &label);
        self.page.text(x - wide / 2.0, y + 8.0, 22.0, Face::SemiBold, self.look.badge, &label);
    }

    fn outline(&mut self, x: f32, y: f32, w: f32, h: f32) {
        let color = self.look.muted;
        for (x, y, w, h) in [(x, y, w, 1.5), (x, y + h - 1.5, w, 1.5), (x, y, 1.5, h), (x + w - 1.5, y, 1.5, h)] {
            self.page.rounded(x, y, w, h, 0.0, color);
        }
    }

    fn frames(&mut self, pane: (u32, u32), size: (u32, u32), camera: &Camera, entries: &[usize], before: bool) {
        for &at in entries {
            let entry = &self.diff.entries[at];
            if matches!(entry.category, Category::Net | Category::Rename) {
                continue;
            }
            let side = entry.changes.iter().fold(None, |area, &change| {
                let change = &self.diff.changes[change];
                joined(area, if before { change.before_area } else { change.after_area })
            });
            let Some(area) = side.or(entry.area) else { continue };
            let color = self.status(entry.status);
            let across = |from: i32, to: i32, centre: f64, most: u32| {
                let at = |world: i32| (f64::from(world) - centre) * camera.pixels_per_nm + f64::from(most) / 2.0;
                let (lo, hi) = (at(from), at(to));
                let half = ((hi - lo) / 2.0 + FRAME_PAD).max(FRAME_SMALLEST / 2.0);
                let edge = |v: f64| v.clamp(0.0, f64::from(most)) as f32;
                (edge((lo + hi) / 2.0 - half), edge((lo + hi) / 2.0 + half))
            };
            let (x0, x1) = across(area.left(), area.right(), camera.center[0], size.0);
            let (y0, y1) = across(area.top(), area.bottom(), camera.center[1], size.1);
            let (x, y, w, h) = (pane.0 as f32 + x0, pane.1 as f32 + y0, x1 - x0, y1 - y0);
            if w <= 2.0 * FRAME_STROKE || h <= 2.0 * FRAME_STROKE {
                continue;
            }
            for (x, y, w, h) in [(x, y, w, FRAME_STROKE), (x, y + h - FRAME_STROKE, w, FRAME_STROKE), (x, y, FRAME_STROKE, h), (x + w - FRAME_STROKE, y, FRAME_STROKE, h)] {
                self.page.rounded(x, y, w, h, 1.0, color);
            }
        }
    }

    fn entry_line(&mut self, x: f32, baseline: f32, room: f32, at: usize) {
        let entry = &self.diff.entries[at];
        let color = self.status(entry.status);
        self.page.rounded(x, baseline - 21.0, 26.0, 26.0, 7.0, color);
        let mark = entry.status.mark();
        let wide = width(21.0, Face::SemiBold, mark);
        self.page.text(x + 13.0 - wide / 2.0, baseline - 1.0, 21.0, Face::SemiBold, self.look.badge, mark);
        let name = fitted(&entry.name, 23.0, Face::SemiBold, room * 0.4);
        let used = self.page.text(x + 40.0, baseline, 23.0, Face::SemiBold, self.look.ink, &name);
        let rest = x + 40.0 + used + 16.0;
        let headline = fitted(&entry.headline, 23.0, Face::Regular, x + room - rest);
        self.page.text(rest, baseline, 23.0, Face::Regular, self.look.muted, &headline);
    }

    fn legend(&mut self, baseline: f32) {
        let mut x = LEFT;
        for status in Status::ALL {
            let count = self.diff.count(status);
            let color = self.status(status);
            let label = format!("{count} {}", status.word());
            self.page.rounded(x, baseline - 19.0, 22.0, 22.0, 6.0, if count == 0 { self.look.rule } else { color });
            let mark = status.mark();
            let wide = width(18.0, Face::SemiBold, mark);
            self.page.text(x + 11.0 - wide / 2.0, baseline - 2.0, 18.0, Face::SemiBold, self.look.badge, mark);
            x += 32.0;
            x += self.page.text(x, baseline, 24.0, Face::Medium, if count == 0 { self.look.muted } else { self.look.ink }, &label) + 34.0;
        }
    }
}

fn overview_height(extent: (V2, V2)) -> u32 {
    let (w, h) = (f64::from(extent.1.x - extent.0.x).max(1.0), f64::from(extent.1.y - extent.0.y).max(1.0));
    ((f64::from(INNER_WIDTH) * h / w) as u32).clamp(480, 1300)
}

pub(super) fn compose(document: &mut dyn Document, diff: &Diff, title: &str, options: &StripOptions) -> Result<Vec<u8>, String> {
    let mut gpu = Headless::new()?;
    let (clusters, board_wide) = clusters(document, diff);
    let shown = clusters.len().min(options.crops);
    let mut overviews: Vec<usize> = (0..document.views()).filter(|&view| clusters.iter().any(|cluster| cluster.view == view)).collect();
    if overviews.is_empty() && document.views() > 0 {
        overviews.push(0);
    }
    let listed = board_wide.len().min(HEADER_LINES);
    let header = 138 + listed as u32 * LINE + if board_wide.len() > listed { LINE } else { 0 };
    let overview_sizes: Vec<u32> = overviews.iter().map(|&view| overview_height(document.extent(view))).collect();
    let titled = u32::from(document.views() > 1) * 44;
    let card_height = |cluster: &Cluster| {
        let lines = cluster.entries.len().min(CARD_LINES) + usize::from(cluster.entries.len() > CARD_LINES);
        24 + lines as u32 * LINE + 44 + PANE_HEIGHT + 18
    };
    let height = header
        + overview_sizes.iter().map(|size| size + titled + GAP).sum::<u32>()
        + clusters[..shown].iter().map(|cluster| card_height(cluster) + GAP).sum::<u32>()
        + if clusters.len() > shown { 56 } else { 0 }
        + MARGIN;
    let look = Look::new(options.dark);
    let mut sheet = Sheet { page: Page::new(WIDTH, height, look.ground), look, colors: options.colors(), diff };

    let heading = fitted(title, 34.0, Face::SemiBold, ROOM);
    sheet.page.text(LEFT, 62.0, 34.0, Face::SemiBold, sheet.look.ink, &heading);
    if diff.is_empty() {
        sheet.page.text(LEFT, 110.0, 24.0, Face::Medium, sheet.look.muted, &diff.headline());
    } else {
        sheet.legend(110.0);
    }
    let mut y = 138u32;
    for &at in &board_wide[..listed] {
        sheet.entry_line(LEFT, y as f32 + 22.0, ROOM, at);
        y += LINE;
    }
    if board_wide.len() > listed {
        let more = format!("and {} more board-wide changes", board_wide.len() - listed);
        sheet.page.text(LEFT + 40.0, y as f32 + 22.0, 22.0, Face::Regular, sheet.look.muted, &more);
        y += LINE;
    }

    for (&view, &tall) in overviews.iter().zip(&overview_sizes) {
        if titled > 0 {
            let name = document.title(view);
            sheet.page.text(LEFT, y as f32 + 30.0, 24.0, Face::SemiBold, sheet.look.ink, &name);
            y += titled;
        }
        let size = (INNER_WIDTH, tall);
        let above = y as f32;
        let (lo, hi) = document.extent(view);
        let frame = Camera::fit(lo, hi, size, 36.0);
        if let Some(rgba) = document.render(&mut gpu, view, Which::Changes, &frame, size)? {
            sheet.page.picture(MARGIN, y, size.0, &rgba);
        }
        let mut placed: Vec<(f32, f32)> = Vec::new();
        for (number, cluster) in clusters.iter().enumerate().take(shown).filter(|(_, cluster)| cluster.view == view) {
            let pixel = |wx: i32, wy: i32| {
                (
                    (f64::from(wx) - frame.center[0]) * frame.pixels_per_nm + f64::from(size.0) / 2.0,
                    (f64::from(wy) - frame.center[1]) * frame.pixels_per_nm + f64::from(size.1) / 2.0,
                )
            };
            let (left, top) = pixel(cluster.area.left(), cluster.area.top());
            let (right, bottom) = pixel(cluster.area.right(), cluster.area.bottom());
            let edge = |v: f64, most: u32| (v as f32).clamp(2.0, most as f32 - 2.0);
            let (x0, x1) = (edge(left - 14.0, size.0), edge(right + 14.0, size.0));
            let (y0, y1) = (edge(top - 14.0, tall), edge(bottom + 14.0, tall));
            sheet.outline(LEFT + x0, above + y0, x1 - x0, y1 - y0);
            let mut bx = x1.clamp(24.0, ROOM - 24.0);
            let by = y0.clamp(24.0, size.1 as f32 - 24.0);
            while placed.iter().any(|&(px, py)| (px - bx).abs() < 38.0 && (py - by).abs() < 38.0) && bx > 24.0 {
                bx -= 40.0;
            }
            placed.push((bx, by));
            sheet.badge(LEFT + bx, above + by, number + 1, shared_status(cluster, diff));
        }
        y += tall + GAP;
    }

    for (number, cluster) in clusters.iter().enumerate().take(shown) {
        let tall = card_height(cluster);
        sheet.page.rounded(LEFT - 12.0, y as f32, ROOM + 24.0, tall as f32, 16.0, sheet.look.card);
        let mut line = y + 24;
        sheet.badge(LEFT + 20.0, line as f32 + 12.0, number + 1, shared_status(cluster, diff));
        let room = ROOM - 70.0;
        for &at in cluster.entries.iter().take(CARD_LINES) {
            sheet.entry_line(LEFT + 56.0, line as f32 + 21.0, room, at);
            line += LINE;
        }
        if cluster.entries.len() > CARD_LINES {
            let more = format!("and {} more here", cluster.entries.len() - CARD_LINES);
            sheet.page.text(LEFT + 96.0, line as f32 + 21.0, 22.0, Face::Regular, sheet.look.muted, &more);
            line += LINE;
        }
        let [before, after] = document.focus_layer(&cluster.entries, diff);
        let size = (PANE_WIDTH, PANE_HEIGHT);
        let frame = camera(&cluster.area, document.smallest_crop(), size, 1.7);
        for (column, which) in [Which::Before, Which::After, Which::Changes].into_iter().enumerate() {
            let x = MARGIN + column as u32 * (PANE_WIDTH + GAP);
            let (pane, layer) = match which {
                Which::Before => ("Before", before.as_ref()),
                Which::After => ("After", after.as_ref()),
                Which::Changes => ("Changes", None),
            };
            let name = layer.map_or_else(|| pane.to_owned(), |layer| format!("{pane} \u{b7} {layer} in front"));
            sheet.page.text(x as f32 + 2.0, line as f32 + 32.0, 21.0, Face::Medium, sheet.look.muted, &name);
            match document.render(&mut gpu, cluster.view, which, &frame, size)? {
                Some(rgba) => {
                    sheet.page.picture(x, line + 44, size.0, &rgba);
                    if which != Which::Changes {
                        sheet.frames((x, line + 44), size, &frame, &cluster.entries, which == Which::Before);
                    }
                }
                None => {
                    sheet.page.rounded(x as f32, line as f32 + 44.0, size.0 as f32, size.1 as f32, 0.0, sheet.look.ground);
                    let missing = "not in this version";
                    let wide = width(22.0, Face::Regular, missing);
                    sheet.page.text(x as f32 + (size.0 as f32 - wide) / 2.0, line as f32 + 44.0 + size.1 as f32 / 2.0, 22.0, Face::Regular, sheet.look.muted, missing);
                }
            }
            sheet.page.rounded(x as f32, line as f32 + 43.0, size.0 as f32, 1.0, 0.0, sheet.look.rule);
        }
        document.focus_layer(&[], diff);
        y += tall + GAP;
    }
    if options.crops > 0 && clusters.len() > shown {
        let more = format!("{} more changed areas are not pictured; --crops {} pictures all of them", clusters.len() - shown, clusters.len());
        sheet.page.text(LEFT, y as f32 + 32.0, 23.0, Face::Medium, sheet.look.muted, &more);
    }
    Ok(options.longest.map_or_else(|| sheet.page.png(), |longest| sheet.page.within(longest).png()))
}
