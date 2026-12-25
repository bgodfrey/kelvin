use kelvin_engine::font::geometry::Angle;
use kelvin_engine::font::stroke::StrokeFont;
use kelvin_engine::font::{Glyph, TextStyle};
use kelvin_engine::geom::convert_basic_shapes_to_polygon::transform_oval_to_polygon;
use kelvin_engine::geom::shape::ErrorLoc;
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::geom::V2;

use super::local::{Local, Rect};
use super::mesh::{Builder, Frame, V2f, V3};
use super::palette::Finish;

const FONT_UNIT: f32 = 1_000_000.0;

pub fn shown(value: &str) -> String {
    let mut tokens = value.split(['/', ' ', '_', ',', '(', ';']);
    let first = tokens.find(|token| !matches!(*token, "" | "R" | "C" | "L" | "D" | "LED" | "FB" | "Q" | "U" | "J")).unwrap_or("");
    if first == "~" || first.starts_with('$') {
        return String::new();
    }
    first.chars().filter(|c| c.is_ascii_graphic() || matches!(c, '\u{b5}' | '\u{3bc}' | '\u{3a9}' | '\u{2126}' | '\u{b0}' | '\u{b1}')).take(14).collect()
}

fn outline(text: &str, height: f32) -> ShapePolySet {
    let size = (height * FONT_UNIT) as i32;
    let mut glyphs: Vec<Glyph> = Vec::new();
    StrokeFont::default_font().get_text_as_glyphs(Some(&mut glyphs), text, V2::new(size, size), V2::new(0, 0), Angle::ZERO, false, V2::new(0, 0), TextStyle::default());
    let width = (height * FONT_UNIT * 0.13) as i32;
    let mut polygons = ShapePolySet::new();
    for glyph in &glyphs {
        for segment in glyph.stroke_segments() {
            transform_oval_to_polygon(&mut polygons, segment.start, segment.end, width, 4_000, ErrorLoc::Inside, 8);
        }
    }
    polygons.simplify();
    polygons
}

pub(in crate::model3d) fn triangles(text: &str, height: f32, available: V2f) -> Vec<[V2f; 3]> {
    if text.is_empty() || height <= 0.0 {
        return Vec::new();
    }
    let mut polygons = outline(text, height);
    if polygons.outline_count() == 0 {
        return Vec::new();
    }
    let bounds = polygons.bbox(0);
    let centre = bounds.centre();
    let (width, tall) = (bounds.width() as f32 / FONT_UNIT, bounds.height() as f32 / FONT_UNIT);
    let fit = (available[0] / width.max(1e-3)).min(available[1] / tall.max(1e-3)).min(1.0);
    if fit * height < 0.12 {
        return Vec::new();
    }
    polygons.cache_triangulation(false, false);
    let point = |p: V2| -> V2f { [(i64::from(p.x) - i64::from(centre.x)) as f32 / FONT_UNIT * fit, -((i64::from(p.y) - i64::from(centre.y)) as f32 / FONT_UNIT) * fit] };
    let mut out = Vec::new();
    for index in 0..polygons.triangulated_poly_count() {
        let polygon = polygons.triangulated_polygon(index as i32);
        for triangle in 0..polygon.get_triangle_count() {
            let (a, b, c) = polygon.get_triangle(triangle);
            out.push([point(a), point(b), point(c)]);
        }
    }
    out
}

pub struct Reading {
    pub frame: Frame,
    pub long: f32,
    pub short: f32,
}

const TURNS: [(f32, V2f); 4] = [(0.0, [1.0, 0.0]), (0.5, [0.0, 1.0]), (-0.5, [0.0, -1.0]), (1.0, [-1.0, 0.0])];

pub fn reading(local: &Local, body: Rect, rows: Option<usize>) -> Reading {
    let [w, h] = body.size();
    let along = rows.or_else(|| if h > w * 1.2 { Some(1) } else if w > h * 1.2 { Some(0) } else { None });
    turned(local, body, along, &TURNS)
}

pub fn upright_reading(local: &Local, body: Rect) -> Reading {
    let [w, h] = body.size();
    turned(local, body, Some(usize::from(h > w * 1.2)), &TURNS[..3])
}

fn turned(local: &Local, body: Rect, along: Option<usize>, turns: &[(f32, V2f)]) -> Reading {
    let [w, h] = body.size();
    let [centre_x, centre_y] = body.center();
    let [first_x, first_y] = local.pin_one().map_or([0.0; 2], |pad| [pad.at[0] - centre_x, pad.at[1] - centre_y]);
    let lower_left = |d: V2f| -(first_x * d[0] + first_y * d[1]) - (first_y * d[0] - first_x * d[1]);
    let (turn, d) = turns
        .iter()
        .copied()
        .filter(|(_, d)| along.is_none_or(|axis| d[axis] != 0.0))
        .reduce(|best, next| if lower_left(next.1) > lower_left(best.1) + 0.01 { next } else { best })
        .unwrap_or(turns[0]);
    let (long, short) = if d[0] != 0.0 { (w, h) } else { (h, w) };
    Reading { frame: Frame::rotated([centre_x, centre_y, 0.0], turn * std::f32::consts::PI), long, short }
}

pub fn print(builder: &mut Builder, finish: Finish, frame: &Frame, at: V3, text: &str, height: f32, available: V2f) {
    let placed: Vec<[V2f; 3]> = triangles(text, height, available).into_iter().map(|t| t.map(|p| [p[0] + at[0], p[1] + at[1]])).collect();
    builder.flat(finish, frame, &placed, at[2]);
}
