// Port of KiCad 11.0.0-rc1 eeschema/sch_shape.cpp and sch_line.cpp (line endings) and the parser and writer parts of sch_io_kicad_sexpr*.cpp.
use crate::geom::V2;
use crate::geom::eda_angle::EdaAngle;
use crate::geom::box2::Box2I;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::trigo::rotate_point;
use crate::pcb::line_ending::{Body, EndingStyle, LineEnding, PlacedEnding};
use crate::pcb::shape::{ArcMidData, EdaShape, ShapeType};
use crate::pcb::polyline::LineChain;
use crate::sexpr::{List, Writer};

use super::common::{LineStyle, Stroke};
use super::items::Line;
use super::read::{R, iu_arg, parse_err, parse_stroke};
use super::plot::shape::SCH_MAX_ERROR;
use super::shape::{ArcMidCache, Shape, ShapeKind, calc_arc_center_3};
use super::write::iu;

pub type LineEndings = [LineEnding; 2];

pub const NO_ENDINGS: LineEndings = [LineEnding::NONE; 2];

pub fn has_endings(endings: &LineEndings) -> bool {
    endings.iter().any(|ending| ending.style != EndingStyle::None)
}

pub fn parse_line_ending(list: &List<'_>, endings: &mut LineEndings) -> R<bool> {
    let slot = match list.name() {
        "start_shape" => 0,
        "end_shape" => 1,
        _ => return Ok(false),
    };
    let bad = || parse_err(list.span.start, "Expecting arrow, circle, square, arrow_open, or none");
    let mut ending = LineEnding::NONE;
    ending.style = list.atom(0).and_then(|atom| EndingStyle::from_token(atom.raw)).ok_or_else(bad)?;
    for child in list.children() {
        match child.name() {
            "length" => ending.length = iu_arg(child, 0)?,
            "width" => ending.width = iu_arg(child, 0)?,
            "stroke" => {
                let mut stroke = Stroke::new(0, LineStyle::Default);
                parse_stroke(child, &mut stroke)?;
                (ending.stroke_width, ending.stroke_style) = (stroke.width, stroke.style);
            }
            _ => return Err(parse_err(child.span.start, "Expecting length, width, or stroke")),
        }
    }
    endings[slot] = ending;
    Ok(true)
}

pub fn write_line_endings(w: &mut Writer, endings: &LineEndings) {
    for (name, ending) in ["start_shape", "end_shape"].into_iter().zip(endings) {
        if ending.style == EndingStyle::None {
            continue;
        }
        w.open(name);
        w.sym(ending.style.token());
        for (name, value) in [("length", ending.length), ("width", ending.width)] {
            if value > 0 {
                w.open(name);
                iu(w, value);
                w.close();
            }
        }
        if ending.stroke_width > 0 {
            w.open("stroke");
            w.open("width");
            iu(w, ending.stroke_width);
            w.close();
            w.open("type").sym(ending.stroke_style.token()).close();
            w.close();
        }
        w.close();
    }
}

impl Shape {
    pub fn ellipse_points(&self) -> Vec<V2> {
        self.to_eda().ellipse_points(SCH_MAX_ERROR)
    }

    pub fn to_eda(&self) -> EdaShape {
        let mut eda = EdaShape::new(match self.kind {
            ShapeKind::Rectangle => ShapeType::Rectangle,
            ShapeKind::Arc => ShapeType::Arc,
            ShapeKind::Circle => ShapeType::Circle,
            ShapeKind::Poly => ShapeType::Poly,
            ShapeKind::Bezier => ShapeType::Bezier,
            ShapeKind::Ellipse => ShapeType::Ellipse,
            ShapeKind::EllipseArc => ShapeType::EllipseArc,
        });
        eda.start = self.start;
        eda.end = self.end;
        eda.arc_center = self.arc_center;
        eda.bezier_c1 = self.bezier_c1;
        eda.bezier_c2 = self.bezier_c2;
        eda.corner_radius = self.corner_radius;
        eda.ellipse = self.ellipse;
        eda.endings = self.endings;
        if self.kind == ShapeKind::Poly {
            let mut outline = LineChain::default();
            self.points.iter().for_each(|&point| outline.append(point));
            eda.poly = vec![vec![outline]];
        }
        if let Some(cache) = self.arc_mid {
            eda.arc_mid_data = ArcMidData { start: cache.start, end: cache.end, center: cache.center, mid: cache.mid };
        }
        eda
    }

    pub fn with_points(&self, point: impl Fn(V2) -> V2) -> Shape {
        let mut shape = self.clone();
        shape.start = point(self.start);
        shape.end = point(self.end);
        shape.bezier_c1 = point(self.bezier_c1);
        shape.bezier_c2 = point(self.bezier_c2);
        shape.points = self.points.iter().map(|&p| point(p)).collect();
        if self.kind == ShapeKind::Arc {
            let mid = point(self.arc_mid());
            shape.arc_center = calc_arc_center_3(shape.start, mid, shape.end);
            shape.arc_mid = Some(ArcMidCache { start: shape.start, end: shape.end, center: shape.arc_center, mid });
        }
        shape
    }

    pub fn ending_body(&self, width: i32) -> Option<Shape> {
        if !has_endings(&self.endings) {
            return Some(self.clone());
        }
        let eda = self.to_eda();
        let mut body = self.clone();
        let polyline = |body: &mut Shape, shortened: Body| match shortened {
            Body::Polyline(points) => {
                (body.kind, body.points) = (ShapeKind::Poly, points);
                true
            }
            _ => false,
        };
        let drawn = match self.kind {
            ShapeKind::Poly => polyline(&mut body, eda.shorten_polyline(self.points.clone(), width)),
            ShapeKind::EllipseArc => {
                let points = if self.points.is_empty() { self.ellipse_points() } else { self.points.clone() };
                polyline(&mut body, eda.shorten_polyline(points, width))
            }
            ShapeKind::Bezier => match eda.open_body(width, SCH_MAX_ERROR) {
                Some(Body::Curve([start, c1, c2, end])) => {
                    let round = |p: crate::geom::V2D| V2::new(p.x.round() as i32, p.y.round() as i32);
                    (body.start, body.bezier_c1, body.bezier_c2, body.end) = (round(start), round(c1), round(c2), round(end));
                    true
                }
                _ => false,
            },
            ShapeKind::Arc => {
                let arc = ShapeArc::new(self.start, self.arc_mid(), self.end, 0);
                let (center, radius) = (arc.center(), eda.radius());
                let [first, last] = self.endings.map(|ending| f64::from(ending.shorten_depth(width).max(0)));
                let angle = arc.central_angle().as_degrees();
                if radius <= 0 || (first, last) == (0.0, 0.0) {
                    true
                } else if first + last >= (f64::from(radius) * angle.to_radians()).abs() {
                    false
                } else {
                    let degrees = |length: f64| (length / f64::from(radius)).to_degrees() * angle.signum();
                    let angle = EdaAngle::degrees(angle - degrees(first + last));
                    let around = |mut point: V2, turn| {
                        point = point - center;
                        rotate_point(&mut point, turn);
                        point + center
                    };
                    let start = around(self.start, -EdaAngle::degrees(degrees(first)));
                    let (mid, end) = (around(start, -EdaAngle::degrees(angle.as_degrees() / 2.0)), around(start, -angle));
                    (body.start, body.end, body.arc_center) = (start, end, center);
                    body.arc_mid = Some(ArcMidCache { start, end, center, mid });
                    true
                }
            }
            _ => true,
        };
        drawn.then_some(body)
    }

    pub fn placed_endings(&self, width: i32) -> Vec<PlacedEnding> {
        let mut eda = self.to_eda();
        if self.kind == ShapeKind::Arc {
            eda.set_arc_geometry(self.start, self.arc_mid(), self.end);
        }
        let mut placed = eda.placed_endings(width, SCH_MAX_ERROR);
        if eda.start != self.start {
            for ending in &mut placed {
                ending.point = if ending.point == eda.start { eda.end } else { eda.start };
            }
        }
        placed
    }

    pub fn endings_bounding_box(&self, width: i32) -> Option<Box2I> {
        has_endings(&self.endings).then(|| self.to_eda().endings_bounding_box(width, SCH_MAX_ERROR)).flatten()
    }
}

impl Line {
    pub fn to_eda(&self) -> EdaShape {
        let mut eda = EdaShape::new(ShapeType::Segment);
        (eda.start, eda.end, eda.endings) = (self.start, self.end, self.endings);
        eda
    }

    pub fn ending_body(&self, width: i32) -> Option<(V2, V2)> {
        if !has_endings(&self.endings) {
            return Some((self.start, self.end));
        }
        match self.to_eda().open_body(width, SCH_MAX_ERROR) {
            Some(Body::Segment(start, end)) => Some((start, end)),
            _ => None,
        }
    }

    pub fn placed_endings(&self, width: i32) -> Vec<PlacedEnding> {
        self.to_eda().placed_endings(width, SCH_MAX_ERROR)
    }

    pub fn endings_bounding_box(&self, width: i32) -> Option<Box2I> {
        has_endings(&self.endings).then(|| self.to_eda().endings_bounding_box(width, SCH_MAX_ERROR)).flatten()
    }
}
