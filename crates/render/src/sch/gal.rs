// Port of KiCad 10.0.8 common/gal/opengl/opengl_gal.cpp: the drawing calls that the schematic painter makes, as scene shapes.

use std::sync::Arc;

use kelvin_engine::font::{self, Glyph};
use kelvin_engine::geom::eda_angle::EdaAngle;
use kelvin_engine::geom::geometry_utils::get_arc_to_segment_count;
use kelvin_engine::geom::{V2, V2D};
use kelvin_engine::settings::color4d::Color4d;

use crate::scene::{Image, Shape};

pub const NO_PART: u32 = u32::MAX;
pub const FIELD_PART_BASE: u32 = 1 << 24;

#[derive(Clone, Debug, PartialEq)]
pub struct Prim {
    pub layer: i32,
    pub item: usize,
    pub part: u32,
    pub behind: bool,
    pub color: [f32; 4],
    pub shape: Shape,
}

pub fn tag_part(out: &mut [Prim], from: usize, part: usize) {
    for prim in &mut out[from..] {
        prim.part = part as u32;
    }
}

pub struct Gal<'a> {
    pub out: &'a mut Vec<Prim>,
    pub layer: i32,
    pub item: usize,
    pub behind: bool,
    pub stroke_color: Color4d,
    pub fill_color: Color4d,
    pub is_stroke: bool,
    pub is_fill: bool,
    pub line_width: f64,
}

fn rgba(color: &Color4d) -> [f32; 4] {
    [color.r as f32, color.g as f32, color.b as f32, color.a as f32]
}

pub fn round(p: V2D) -> V2 {
    p.round()
}

fn width(w: f64) -> i32 {
    (w.round() as i32).max(1)
}

impl<'a> Gal<'a> {
    pub fn new(out: &'a mut Vec<Prim>, layer: i32, item: usize) -> Gal<'a> {
        Gal {
            out,
            layer,
            item,
            behind: false,
            stroke_color: Color4d::BLACK,
            fill_color: Color4d::BLACK,
            is_stroke: true,
            is_fill: false,
            line_width: 1.0,
        }
    }

    fn push(&mut self, color: Color4d, shape: Shape) {
        if color.a <= 0.0 {
            return;
        }
        self.out.push(Prim { layer: self.layer, item: self.item, part: NO_PART, behind: self.behind, color: rgba(&color), shape });
    }

    fn stroke(&mut self, shape: Shape) {
        let color = self.stroke_color.clone();
        self.push(color, shape);
    }

    fn fill(&mut self, shape: Shape) {
        let color = self.fill_color.clone();
        self.push(color, shape);
    }

    pub fn draw_bitmap(&mut self, min: V2D, max: V2D, image: Image) {
        self.out.push(Prim { layer: self.layer, item: self.item, part: NO_PART, behind: self.behind, color: [1.0; 4], shape: Shape::Image { min: round(min), max: round(max), image: Arc::new(image) } });
    }

    pub fn draw_line(&mut self, a: V2D, b: V2D) {
        let shape = Shape::Segment { a: round(a), b: round(b), width: width(self.line_width) };
        self.stroke(shape);
    }

    pub fn draw_segment(&mut self, a: V2D, b: V2D, seg_width: f64) {
        if self.is_fill || seg_width == 1.0 {
            let shape = Shape::Segment { a: round(a), b: round(b), width: width(seg_width) };
            self.fill(shape);
        } else {
            let saved = self.line_width;
            self.line_width = 1.0;
            let d = b - a;
            let length = d.euclidean_norm();
            if length > 0.0 {
                let n = V2D::new(-d.y, d.x) * (seg_width / 2.0 / length);
                self.draw_line(a + n, b + n);
                self.draw_line(a - n, b - n);
            }
            self.line_width = saved;
        }
    }

    pub fn draw_circle(&mut self, center: V2D, radius: f64) {
        if self.is_fill {
            self.fill(Shape::Circle { center: round(center), radius: (radius.round() as i32).max(1) });
        }
        if self.is_stroke {
            let shape = Shape::Ring { center: round(center), radius: radius.round() as i32, width: width(self.line_width) };
            self.stroke(shape);
        }
    }

    pub fn draw_arc(&mut self, center: V2D, radius: f64, start_angle: EdaAngle, angle: EdaAngle) {
        if radius <= 0.0 {
            return;
        }
        let mut start = start_angle.as_radians();
        let mut end = start + angle.as_radians();
        if start > end {
            std::mem::swap(&mut start, &mut end);
        }
        let point = |a: f64| V2D::new(center.x + radius * a.cos(), center.y + radius * a.sin());
        if self.is_fill {
            let sweep = EdaAngle::radians(end - start);
            let count = get_arc_to_segment_count(radius.round() as i32, (radius / 500.0).max(1.0) as i32, sweep).max(2);
            let mut outline = vec![round(center)];
            for i in 0..=count {
                outline.push(round(point(start + (end - start) * f64::from(i) / f64::from(count))));
            }
            self.fill(Shape::Polygon { outline, holes: Vec::new() });
        }
        if self.is_stroke {
            let full = end - start >= std::f64::consts::TAU;
            let (a, b) = (round(point(start)), if full { round(point(start)) } else { round(point(end)) });
            let shape = Shape::Arc { center: round(center), radius: radius.round() as i32, start: a, end: b, width: width(self.line_width) };
            self.stroke(shape);
        }
    }

    pub fn draw_rectangle(&mut self, a: V2D, b: V2D) {
        let corner_a = V2D::new(b.x, a.y);
        let corner_b = V2D::new(a.x, b.y);
        if self.is_fill {
            let outline = vec![round(a), round(corner_a), round(b), round(corner_b)];
            self.fill(Shape::Polygon { outline, holes: Vec::new() });
        }
        if self.is_stroke {
            if a == b {
                self.draw_line(a + V2D::new(1.0, 0.0), b);
            } else {
                self.draw_polyline(&[a, corner_a, b, corner_b, a]);
            }
        }
    }

    pub fn draw_polyline(&mut self, points: &[V2D]) {
        if points.is_empty() {
            return;
        }
        if points.len() == 1 {
            self.draw_line(points[0], points[0]);
            return;
        }
        let shape = Shape::Polyline { points: points.iter().map(|&p| round(p)).collect(), width: width(self.line_width) };
        self.stroke(shape);
    }

    pub fn draw_polygon(&mut self, points: &[V2D]) {
        if points.is_empty() {
            return;
        }
        if self.is_fill {
            let outline: Vec<V2> = points.iter().map(|&p| round(p)).collect();
            if outline.len() >= 3 {
                self.fill(Shape::Polygon { outline, holes: Vec::new() });
            }
        }
        if self.is_stroke {
            self.draw_polyline(points);
        }
    }

    pub fn draw_polygon_with_holes(&mut self, outline: Vec<V2>, holes: Vec<Vec<V2>>) {
        if self.is_fill && outline.len() >= 3 {
            self.fill(Shape::Polygon { outline: outline.clone(), holes: holes.clone() });
        }
        if self.is_stroke {
            for ring in std::iter::once(&outline).chain(holes.iter()) {
                let mut closed: Vec<V2D> = ring.iter().map(|&p| V2D::from(p)).collect();
                if let Some(&first) = closed.first() {
                    closed.push(first);
                }
                self.draw_polyline(&closed);
            }
        }
    }

    pub fn draw_curve(&mut self, start: V2D, c1: V2D, c2: V2D, end: V2D, filter: f64) {
        let control = [start, c1, c2, end].map(|p| font::V2D::new(p.x, p.y)).to_vec();
        let mut output: Vec<V2D> = font::bezier::flatten(control, filter).into_iter().map(|p| V2D::new(p.x, p.y)).collect();
        if output.len() == 1 {
            output.push(output[0]);
        }
        self.draw_polygon(&output);
    }

    pub fn draw_glyphs(&mut self, glyphs: &[Glyph]) {
        for glyph in glyphs {
            match glyph {
                Glyph::Stroke(stroke) => {
                    for line in &stroke.strokes {
                        let points: Vec<V2D> = line.iter().map(|p| V2D::new(p.x, p.y)).collect();
                        self.draw_polyline(&points);
                    }
                }
                Glyph::Outline(outline) => {
                    for polygon in &outline.polygons {
                        if polygon.outline.len() >= 3 {
                            self.fill(Shape::Polygon { outline: polygon.outline.clone(), holes: polygon.holes.clone() });
                        }
                    }
                }
            }
        }
    }
}
