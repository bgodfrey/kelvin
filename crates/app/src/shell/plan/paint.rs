// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/backplane/plan_view_item.cpp (the drawing helpers: text,
// pill, dashed, outline, prefix, midpoint and the icons).

use kelvin_engine::geom::V2;
use kelvin_engine::geom::corner_strategy::CornerStrategy;
use kelvin_engine::geom::shape_line_chain::ShapeLineChain;
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use rune::{Color, El, LineCap, Shape, TextStyle, canvas, el, text};

use crate::theme::srgb;

const LINE: f32 = 1.3;
const DASH: f32 = 5.0;
const GAP: f32 = 4.0;

pub const BACKDROP: [f32; 3] = [0.075, 0.090, 0.090];
pub const BAND: [f32; 3] = [0.05, 0.06, 0.06];
pub const OUTLINE: [f32; 3] = [0.86, 0.88, 0.88];
pub const PART_FILL: [f32; 3] = [0.20, 0.23, 0.23];
pub const PART_EDGE: [f32; 3] = [0.52, 0.56, 0.56];
pub const PART_TEXT: [f32; 3] = [0.80, 0.83, 0.83];
pub const HEADER_TEXT: [f32; 3] = [0.90, 0.92, 0.92];
pub const HEADER_DIM: [f32; 3] = [0.62, 0.66, 0.66];
pub const WHITE: [f32; 3] = [1.0; 3];
pub const WARN: [f32; 3] = [0.95, 0.35, 0.30];
pub const NOTE_FILL: [f32; 3] = [0.98, 0.84, 0.36];
pub const VERIFIED: [f32; 3] = [0.36, 0.82, 0.45];
pub const PROBLEM: [f32; 3] = [0.95, 0.30, 0.27];
pub const WAITING: [f32; 3] = [0.95, 0.75, 0.30];
pub const APPROVED: [f32; 3] = [0.35, 0.80, 0.45];
pub const REJECTED: [f32; 3] = [0.45, 0.47, 0.47];
pub const INK: [f32; 3] = [0.1; 3];

pub type Point = [f32; 2];

pub fn ink(color: [f32; 3], alpha: f32) -> Color {
    srgb(color).alpha(alpha)
}

pub fn brightened(color: [f32; 3], by: f32) -> [f32; 3] {
    color.map(|part| part * (1.0 - by) + by)
}

#[derive(Default)]
pub struct Paint {
    shape: Shape,
    out: Vec<El>,
}

pub fn width_of(words: &str, size: f32, bold: bool) -> f32 {
    rune::text::measure(words, &[], style(size, bold), None).0
}

fn style(size: f32, bold: bool) -> TextStyle {
    TextStyle::new(size, if bold { 600.0 } else { 400.0 }).lh(size * LINE)
}

fn rect(lo: Point, hi: Point) -> Vec<Point> {
    vec![lo, [hi[0], lo[1]], hi, [lo[0], hi[1]]]
}

impl Paint {
    pub fn fill(&mut self, points: Vec<Point>, color: Color) {
        self.shape = std::mem::take(&mut self.shape).fill(points, color);
    }

    pub fn stroke(&mut self, points: Vec<Point>, closed: bool, width: f32, color: Color) {
        self.shape = std::mem::take(&mut self.shape).stroke_with(points, closed, width, LineCap::Butt, color);
    }

    pub fn line(&mut self, a: Point, b: Point, width: f32, color: Color) {
        self.stroke(vec![a, b], false, width, color);
    }

    pub fn block(&mut self, lo: Point, hi: Point, color: Color) {
        self.fill(rect(lo, hi), color);
    }

    pub fn frame(&mut self, lo: Point, hi: Point, width: f32, color: Color) {
        self.stroke(rect(lo, hi), true, width, color);
    }

    pub fn round(&mut self, a: Point, b: Point, width: f32, color: Color) {
        self.shape = std::mem::take(&mut self.shape).line(a, b, width, LineCap::Round, color);
    }

    pub fn disc(&mut self, at: Point, radius: f32, color: Color) {
        self.round([at[0] - 0.01, at[1]], [at[0] + 0.01, at[1]], 2.0 * radius, color);
    }

    pub fn dashed(&mut self, points: &[Point], closed: bool, width: f32, (dash, gap): (f32, f32), color: Color) {
        let count = points.len();
        for index in 0..count.saturating_sub(usize::from(!closed)) {
            let (a, b) = (points[index], points[(index + 1) % count]);
            let length = (b[0] - a[0]).hypot(b[1] - a[1]);
            let along = |far: f32| [a[0] + (b[0] - a[0]) * far / length, a[1] + (b[1] - a[1]) * far / length];
            let mut far = 0.0;
            while far < length {
                self.line(along(far), along(length.min(far + dash)), width, color);
                far += dash + gap;
            }
        }
    }

    pub fn edge(&mut self, points: Vec<Point>, dashed: bool, width: f32, color: Color) {
        if dashed {
            self.dashed(&points, true, width, (DASH, GAP), color);
        } else {
            self.stroke(points, true, width, color);
        }
    }

    pub fn pill(&mut self, centre: Point, [width, height]: [f32; 2], fill: Color, edge: Color, edge_width: f32) {
        let half = (width / 2.0 - height / 2.0).max(0.01);
        let (a, b) = ([centre[0] - half, centre[1]], [centre[0] + half, centre[1]]);
        self.round(a, b, height + 2.0 * edge_width, edge);
        self.round(a, b, height, fill);
    }

    pub fn text(&mut self, words: &str, at: Point, size: f32, color: Color, bold: bool) {
        let shape = std::mem::take(&mut self.shape);
        if !shape.is_empty() {
            self.out.push(sheet(shape));
        }
        self.out.push(el().pin(Some(at[0]), Some(at[1] - size * LINE / 2.0), None, None).child(text(words.to_owned()).font(style(size, bold)).color(color).no_wrap()));
    }

    pub fn centred(&mut self, words: &str, at: Point, size: f32, color: Color, bold: bool) {
        self.text(words, [at[0] - width_of(words, size, bold) / 2.0, at[1]], size, color, bold);
    }

    pub fn check(&mut self, at: Point, size: f32, color: Color) {
        self.icon(at, size, 0.18, &[[-0.4, 0.0], [-0.1, 0.3], [0.45, -0.35]], color);
    }

    pub fn pencil(&mut self, at: Point, size: f32, color: Color) {
        self.icon(at, size, 0.2, &[[-0.35, 0.35], [0.3, -0.3]], color);
        self.icon(at, size, 0.08, &[[-0.45, 0.45], [-0.3, 0.3]], color);
    }

    pub fn lock(&mut self, at: Point, size: f32, color: Color) {
        let place = |x: f32, y: f32| [at[0] + x * size, at[1] + y * size];
        self.block(place(-0.35, -0.05), place(0.35, 0.45), color);
        let arc = (0..=8).map(|step| std::f32::consts::PI * (1.0 + step as f32 / 8.0)).map(|turn| [0.22 * turn.cos(), -0.12 + 0.22 * turn.sin()]);
        let bow: Vec<Point> = std::iter::once([-0.22, -0.05]).chain(arc).chain([[0.22, -0.05]]).collect();
        self.icon(at, size, 0.13, &bow, color);
    }

    pub fn warning(&mut self, at: Point, size: f32) {
        self.fill([[0.0, -0.45], [0.5, 0.4], [-0.5, 0.4]].map(|[x, y]| [at[0] + x * size, at[1] + y * size]).to_vec(), ink(PROBLEM, 1.0));
        self.icon(at, size, 0.12, &[[0.0, -0.15], [0.0, 0.12]], ink(INK, 1.0));
        self.icon(at, size, 0.12, &[[0.0, 0.24], [0.0, 0.27]], ink(INK, 1.0));
    }

    fn icon(&mut self, at: Point, size: f32, width: f32, points: &[Point], color: Color) {
        let points: Vec<Point> = points.iter().map(|[x, y]| [at[0] + x * size, at[1] + y * size]).collect();
        self.shape = std::mem::take(&mut self.shape).stroke(points, width * size, color);
    }

    pub fn done(mut self) -> Vec<El> {
        if !self.shape.is_empty() {
            self.out.push(sheet(self.shape));
        }
        self.out
    }
}

fn sheet(shape: Shape) -> El {
    canvas(shape).pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
}

pub fn chain(points: &[V2]) -> ShapeLineChain {
    let mut chain = ShapeLineChain::new();
    for point in points {
        chain.append(*point, false);
    }
    chain
}

pub fn band(path: &[V2], width: i32, max_error: i32) -> ShapePolySet {
    let mut out = ShapePolySet::new();
    if path.len() >= 2 && width > 0 {
        out.offset_line_chain(&chain(path), width / 2, CornerStrategy::RoundAllCorners, max_error, true);
    }
    out
}

fn lengths(path: &[V2]) -> impl Iterator<Item = (V2, V2, f64)> + '_ {
    path.windows(2).map(|ends| (ends[0], ends[1], f64::from(ends[1].x - ends[0].x).hypot(f64::from(ends[1].y - ends[0].y))))
}

fn along(a: V2, b: V2, part: f64) -> V2 {
    V2::new(a.x + (f64::from(b.x - a.x) * part).round() as i32, a.y + (f64::from(b.y - a.y) * part).round() as i32)
}

pub fn prefix(path: &[V2], part: f64) -> Vec<V2> {
    let mut left = lengths(path).map(|(_, _, length)| length).sum::<f64>() * part.clamp(0.0, 1.0);
    let mut out: Vec<V2> = path.first().copied().into_iter().collect();
    for (a, b, length) in lengths(path) {
        if left <= 0.0 {
            break;
        }
        out.push(if length <= left { b } else { along(a, b, left / length) });
        left -= length;
    }
    out
}

pub fn midpoint(path: &[V2]) -> V2 {
    prefix(path, 0.5).last().copied().unwrap_or_default()
}
