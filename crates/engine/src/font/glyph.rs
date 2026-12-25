// Port of KiCad 10.0.8 common/font/glyph.cpp.
use super::geometry::{rotate_point_d_about, Angle, Box2D, V2D};
use crate::geom::V2;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct StrokeGlyph {
    pub strokes: Vec<Vec<V2D>>,
    pub bounding_box: Box2D,
}

impl StrokeGlyph {
    pub fn from_segment(start: V2D, end: V2D) -> StrokeGlyph {
        StrokeGlyph { strokes: vec![vec![start, end]], bounding_box: Box2D::default() }
    }

    pub fn transform(&self, glyph_size: V2D, offset: V2, tilt: f64, angle: Angle, mirror: bool, origin: V2) -> StrokeGlyph {
        let mut glyph = self.clone();
        let mut end = glyph.bounding_box.end();
        end.x *= glyph_size.x;
        end.y *= glyph_size.y;
        if tilt != 0.0 {
            end.x -= end.y * tilt;
        }
        glyph.bounding_box.set_end(end);
        glyph.bounding_box.offset(offset);
        let origin_d = V2D::from(origin);
        for stroke in &mut glyph.strokes {
            for point in stroke {
                point.x *= glyph_size.x;
                point.y *= glyph_size.y;
                if tilt != 0.0 {
                    point.x -= point.y * tilt;
                }
                point.x += f64::from(offset.x);
                point.y += f64::from(offset.y);
                if mirror {
                    point.x = origin_d.x - (point.x - origin_d.x);
                }
                if !angle.is_zero() {
                    *point = rotate_point_d_about(*point, origin_d, angle);
                }
            }
        }
        glyph
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Polygon {
    pub outline: Vec<V2>,
    pub holes: Vec<Vec<V2>>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct OutlineGlyph {
    pub polygons: Vec<Polygon>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Glyph {
    Stroke(StrokeGlyph),
    Outline(OutlineGlyph),
}
