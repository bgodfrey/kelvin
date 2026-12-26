// Port of KiCad 11.0.0-rc1 common/line_ending.cpp and the line ending parts of common/eda_shape.cpp.
use crate::font::bezier;
use crate::geom::V2;
use crate::geom::V2D;
use crate::geom::box2::Box2I;
use crate::geom::convert_basic_shapes_to_polygon::transform_oval_to_polygon;
use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::eda_angle::EdaAngle;
use crate::geom::shape::{ErrorLoc, Shape as GeomShape};
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::shape_segment::ShapeSegment;
use crate::geom::shape_simple::ShapeSimple;
use crate::geom::trigo::rotate_point;
use crate::geom::util::ki_round;

use super::lexer::Result;
use super::out::{Out, iu};
use super::parser::Parser;
use super::shape::{EdaShape, LineStyle, ShapeType, Stroke};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EndingStyle {
    #[default]
    None,
    Arrow,
    Circle,
    Square,
    ArrowOpen,
}

impl EndingStyle {
    pub const ALL: [EndingStyle; 5] = [EndingStyle::None, EndingStyle::Arrow, EndingStyle::ArrowOpen, EndingStyle::Circle, EndingStyle::Square];

    pub fn token(self) -> &'static str {
        match self {
            EndingStyle::None => "none",
            EndingStyle::Arrow => "arrow",
            EndingStyle::Circle => "circle",
            EndingStyle::Square => "square",
            EndingStyle::ArrowOpen => "arrow_open",
        }
    }

    pub fn from_token(token: &str) -> Option<EndingStyle> {
        EndingStyle::ALL.into_iter().find(|style| style.token() == token)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineEnding {
    pub style: EndingStyle,
    pub length: i32,
    pub width: i32,
    pub stroke_width: i32,
    pub stroke_style: LineStyle,
}

impl LineEnding {
    pub const NONE: LineEnding = LineEnding { style: EndingStyle::None, length: 0, width: 0, stroke_width: 0, stroke_style: LineStyle::Default };

    fn effective_size(&self, line_width: i32) -> (i32, i32) {
        let auto = ki_round(f64::from(line_width) * 5.0);
        let pick = |own: i32, other: i32| if own > 0 { own } else if other > 0 { other } else { auto };
        (pick(self.length, self.width), pick(self.width, self.length))
    }

    pub fn shorten_depth(&self, line_width: i32) -> i32 {
        let length = self.effective_size(line_width).0;
        let raw = match self.style {
            EndingStyle::None | EndingStyle::ArrowOpen => return 0,
            EndingStyle::Arrow => length,
            EndingStyle::Circle | EndingStyle::Square => length / 2,
        };
        if self.stroke_width > 0 { (raw - self.stroke_width / 2).max(0) } else { raw }
    }

    fn orientation_depth(&self, line_width: i32) -> i32 {
        if self.style == EndingStyle::ArrowOpen { self.effective_size(line_width).0 } else { self.shorten_depth(line_width) }
    }

    pub fn polygon(&self, point: V2, tangent: EdaAngle, line_width: i32) -> Vec<V2> {
        let (size_x, size_y) = self.effective_size(line_width);
        let (half_x, half_y) = (size_x / 2, size_y / 2);
        let mut polygon = match self.style {
            EndingStyle::None => Vec::new(),
            EndingStyle::Arrow => vec![V2::new(0, 0), V2::new(-size_x, half_y), V2::new(-size_x, -half_y), V2::new(0, 0)],
            EndingStyle::ArrowOpen => vec![V2::new(-size_x, -half_y), V2::new(0, 0), V2::new(-size_x, half_y)],
            EndingStyle::Circle => (0..=32)
                .map(|i| {
                    let angle = 2.0 * std::f64::consts::PI * f64::from(i) / 32.0;
                    V2::new(ki_round(f64::from(half_x) * angle.cos()), ki_round(f64::from(half_y) * angle.sin()))
                })
                .collect(),
            EndingStyle::Square => vec![V2::new(half_x, half_y), V2::new(half_x, -half_y), V2::new(-half_x, -half_y), V2::new(-half_x, half_y), V2::new(half_x, half_y)],
        };
        for corner in &mut polygon {
            rotate_point(corner, -tangent);
            *corner = *corner + point;
        }
        polygon
    }
}

impl Default for LineEnding {
    fn default() -> Self {
        LineEnding::NONE
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlacedEnding {
    pub ending: LineEnding,
    pub point: V2,
    pub tangent: EdaAngle,
}

pub enum Body {
    Segment(V2, V2),
    Arc { center: V2, start_angle: EdaAngle, angle: EdaAngle, radius: i32 },
    Curve([V2D; 4]),
    Polyline(Vec<V2>),
    Nothing,
}

fn open_outline(polygon: &[V2]) -> ShapeLineChain {
    let closed = match polygon {
        [first, .., last] if first == last => &polygon[..polygon.len() - 1],
        _ => polygon,
    };
    ShapeLineChain::from_points(closed, true)
}

fn lerp(a: V2D, b: V2D, t: f64) -> V2D {
    V2D::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
}

fn split(curve: [V2D; 4], t: f64) -> ([V2D; 4], [V2D; 4]) {
    let [p0, p1, p2, p3] = curve;
    let (a, b, c) = (lerp(p0, p1, t), lerp(p1, p2, t), lerp(p2, p3, t));
    let (d, e) = (lerp(a, b, t), lerp(b, c, t));
    let mid = lerp(d, e, t);
    ([p0, a, d, mid], [mid, e, c, p3])
}

fn speed(curve: &[V2D; 4], t: f64) -> f64 {
    let [p0, p1, p2, p3] = *curve;
    let inv = 1.0 - t;
    let axis = |a: f64, b: f64, c: f64, d: f64| 3.0 * inv * inv * (b - a) + 6.0 * inv * t * (c - b) + 3.0 * t * t * (d - c);
    axis(p0.x, p1.x, p2.x, p3.x).hypot(axis(p0.y, p1.y, p2.y, p3.y))
}

fn length_to(curve: &[V2D; 4], t: f64) -> f64 {
    const NODES: [f64; 8] = [0.0950125098376374, 0.2816035507792590, 0.4580167776572274, 0.6178762444026438, 0.7554044083550030, 0.8656312023878318, 0.9445750230732326, 0.9894009349916499];
    const WEIGHTS: [f64; 8] = [0.1894506104550685, 0.1826034150449236, 0.1691565193950025, 0.1495959888165767, 0.1246289712555339, 0.0951585116824928, 0.0622535239386479, 0.0271524594117541];
    if t <= 0.0 {
        return 0.0;
    }
    let half = t / 2.0;
    half * NODES.iter().zip(WEIGHTS).map(|(node, weight)| weight * (speed(curve, half - half * node) + speed(curve, half + half * node))).sum::<f64>()
}

fn parameter_at(curve: &[V2D; 4], length: f64, total: f64) -> f64 {
    if length <= 0.0 {
        return 0.0;
    }
    if length >= total {
        return 1.0;
    }
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..24 {
        let mid = (low + high) / 2.0;
        if length_to(curve, mid) < length { low = mid } else { high = mid }
    }
    (low + high) / 2.0
}

fn angle_of(x: f64, y: f64) -> EdaAngle {
    EdaAngle::from_vector_d(V2D::new(x, y))
}

impl EdaShape {
    pub fn has_line_endings(&self) -> bool {
        self.endings.iter().any(|ending| ending.style != EndingStyle::None)
    }

    fn ending_points(&self, max_error: i32) -> Option<(V2, V2)> {
        match self.shape {
            ShapeType::Segment | ShapeType::Arc => Some((self.start, self.end)),
            ShapeType::EllipseArc => Some((self.start, self.end)),
            ShapeType::Bezier => {
                let points = self.bezier_points(max_error);
                (points.len() >= 2).then(|| (points[0], points[points.len() - 1]))
            }
            ShapeType::Poly => {
                let points = &self.poly.first()?.first()?.points;
                (points.len() >= 2).then(|| (points[0], points[points.len() - 1]))
            }
            ShapeType::Rectangle | ShapeType::Circle | ShapeType::Ellipse => None,
        }
    }

    fn curve(&self) -> [V2D; 4] {
        [self.start, self.bezier_c1, self.bezier_c2, self.end].map(V2D::from)
    }

    fn is_closed_curve(&self, max_error: i32) -> bool {
        let points = self.bezier_points(max_error);
        points.len() >= 3 && points.first() == points.last()
    }

    fn shortened_curve(&self, line_width: i32, max_error: i32) -> Option<[V2D; 4]> {
        let curve = self.curve();
        let [start_depth, end_depth] = self.endings.map(|ending| ending.shorten_depth(line_width));
        if self.is_closed_curve(max_error) || start_depth <= 0 && end_depth <= 0 {
            return Some(curve);
        }
        let total = length_to(&curve, 1.0);
        if total <= 0.0 || f64::from(start_depth) + f64::from(end_depth) >= total {
            return None;
        }
        let t0 = parameter_at(&curve, f64::from(start_depth), total);
        let t1 = parameter_at(&curve, total - f64::from(end_depth), total);
        (t1 > t0).then(|| {
            let (_, rest) = split(curve, t0);
            split(rest, (t1 - t0) / (1.0 - t0)).0
        })
    }

    pub fn curve_polyline(curve: [V2D; 4], max_error: i32) -> Vec<V2> {
        bezier::cubic_poly(curve, f64::from(max_error.max(1))).into_iter().map(|point| V2::new(point.x as i32, point.y as i32)).collect()
    }

    pub fn placed_endings(&self, line_width: i32, max_error: i32) -> Vec<PlacedEnding> {
        if !self.has_line_endings() {
            return Vec::new();
        }
        let Some((start, end)) = self.ending_points(max_error) else { return Vec::new() };
        let (start_tangent, end_tangent) = self.ending_tangents(line_width, max_error);
        [(self.endings[0], start, start_tangent), (self.endings[1], end, end_tangent)]
            .into_iter()
            .filter(|(ending, ..)| ending.style != EndingStyle::None)
            .map(|(ending, point, tangent)| PlacedEnding { ending, point, tangent })
            .collect()
    }

    fn ending_tangents(&self, line_width: i32, max_error: i32) -> (EdaAngle, EdaAngle) {
        let zero = EdaAngle::degrees(0.0);
        let between = |from: V2, to: V2| angle_of(f64::from(to.x) - f64::from(from.x), f64::from(to.y) - f64::from(from.y));
        match self.shape {
            ShapeType::Segment => {
                let line = between(self.start, self.end);
                (line + EdaAngle::degrees(180.0), line)
            }
            ShapeType::Arc => {
                let arc = ShapeArc::new(self.start, self.arc_mid(), self.end, 0);
                let quarter = EdaAngle::degrees(90.0);
                if arc.central_angle().as_degrees() < 0.0 {
                    (arc.start_angle() + quarter, arc.end_angle() - quarter)
                } else {
                    (arc.start_angle() - quarter, arc.end_angle() + quarter)
                }
            }
            ShapeType::Bezier => self.curve_tangents(line_width, max_error),
            ShapeType::Poly => match self.poly.first().and_then(|polygon| polygon.first()).map(|chain| chain.points.as_slice()) {
                Some(points @ [first, second, ..]) => {
                    (between(*second, *first), between(points[points.len() - 2], points[points.len() - 1]))
                }
                _ => (zero, zero),
            },
            ShapeType::EllipseArc => {
                let e = self.ellipse;
                let (sin_rot, cos_rot) = e.rotation.to_radians().sin_cos();
                let outward = |theta: f64, sign: f64| {
                    let dx = -f64::from(e.major) * theta.to_radians().sin() * sign;
                    let dy = f64::from(e.minor) * theta.to_radians().cos() * sign;
                    angle_of(dx * cos_rot - dy * sin_rot, dx * sin_rot + dy * cos_rot)
                };
                (outward(e.start, -1.0), outward(e.end, 1.0))
            }
            ShapeType::Rectangle | ShapeType::Circle | ShapeType::Ellipse => (zero, zero),
        }
    }

    pub fn shorten_polyline(&self, mut points: Vec<V2>, line_width: i32) -> Body {
        let [start_depth, end_depth] = self.endings.map(|ending| ending.shorten_depth(line_width));
        let total_depth = start_depth.max(0) + end_depth.max(0);
        let count = points.len();
        if count < 2 {
            return Body::Nothing;
        }
        if total_depth <= 0 {
            return Body::Polyline(points);
        }
        let (mut first, mut last) = (points[0].to_v2d(), points[count - 1].to_v2d());
        let (second, penultimate) = (points[1].to_v2d(), points[count - 2].to_v2d());
        let start_length = (second - first).euclidean_norm();
        let end_length = (last - penultimate).euclidean_norm();
        if count == 2 && start_length <= f64::from(total_depth) {
            return Body::Nothing;
        }
        let along = |from: V2D, to: V2D, fraction: f64| V2D { x: from.x + (to.x - from.x) * fraction, y: from.y + (to.y - from.y) * fraction };
        if start_depth > 0 {
            first = if start_length > f64::from(start_depth) { along(first, second, f64::from(start_depth) / start_length) } else { second };
        }
        if end_depth > 0 {
            last = if end_length > f64::from(end_depth) { along(last, penultimate, f64::from(end_depth) / end_length) } else { penultimate };
        }
        points[0] = V2::new(first.x as i32, first.y as i32);
        points[count - 1] = V2::new(last.x as i32, last.y as i32);
        Body::Polyline(points)
    }

    fn curve_tangents(&self, line_width: i32, max_error: i32) -> (EdaAngle, EdaAngle) {
        let points = self.bezier_points(max_error);
        let curve = self.curve();
        let [start, .., end] = curve;
        let fallback = |point: V2, control: V2, near: Option<V2>| {
            let other = if point != control { Some(control) } else { near };
            other.map_or(EdaAngle::degrees(0.0), |other| angle_of(f64::from(point.x - other.x), f64::from(point.y - other.y)))
        };
        let count = points.len();
        let start_fallback = fallback(self.start, self.bezier_c1, points.get(1).copied());
        let end_fallback = fallback(self.end, self.bezier_c2, count.checked_sub(2).and_then(|i| points.get(i)).copied());
        let toward = |from: V2D, to: V2D| (from != to).then(|| angle_of(to.x - from.x, to.y - from.y));
        let shortened = self.shortened_curve(line_width, max_error);
        let mut tangents = match shortened {
            Some([first, .., last]) => (toward(first, start).unwrap_or(start_fallback), toward(last, end).unwrap_or(end_fallback)),
            None => (start_fallback, end_fallback),
        };
        let flex = |ending: &LineEnding, at_start: bool| {
            let depth = ending.orientation_depth(line_width);
            let total = length_to(&curve, 1.0);
            if ending.style != EndingStyle::ArrowOpen || depth <= 0 || total <= 0.0 {
                return None;
            }
            let mut distance = f64::from(depth).min(total);
            if !at_start {
                distance = total - distance;
            }
            let sample = split(curve, parameter_at(&curve, distance, total)).0[3];
            toward(sample, if at_start { start } else { end })
        };
        tangents.0 = flex(&self.endings[0], true).unwrap_or(tangents.0);
        tangents.1 = flex(&self.endings[1], false).unwrap_or(tangents.1);
        tangents
    }

    pub fn open_body(&self, line_width: i32, max_error: i32) -> Option<Body> {
        let [start_depth, end_depth] = self.endings.map(|ending| ending.shorten_depth(line_width));
        if self.shape == ShapeType::Arc && self.arc_angle().degrees().abs() == 360.0 {
            return None;
        }
        let total_depth = start_depth.max(0) + end_depth.max(0);
        match self.shape {
            ShapeType::Segment => {
                let (dx, dy) = (f64::from(self.end.x - self.start.x), f64::from(self.end.y - self.start.y));
                let length = dx.hypot(dy);
                if length == 0.0 {
                    return Some(Body::Segment(self.start, self.end));
                }
                if f64::from(total_depth) >= length {
                    return Some(Body::Nothing);
                }
                let step = |depth: i32| V2::new(ki_round(dx / length * f64::from(depth)), ki_round(dy / length * f64::from(depth)));
                Some(Body::Segment(self.start + step(start_depth.max(0)), self.end - step(end_depth.max(0))))
            }
            ShapeType::Arc => {
                let (start, end) = self.calc_arc_angles();
                let (mut start_angle, mut angle) = (start.degrees(), (end - start).degrees());
                let radius = self.radius();
                if radius > 0 {
                    let radius_d = f64::from(radius);
                    if f64::from(total_depth) >= (radius_d * angle.to_radians()).abs() {
                        return Some(Body::Nothing);
                    }
                    let start_offset = (f64::from(start_depth.max(0)) / radius_d).to_degrees();
                    let total_offset = (f64::from(total_depth) / radius_d).to_degrees();
                    let sign = if angle > 0.0 { 1.0 } else { -1.0 };
                    start_angle += sign * start_offset;
                    angle -= sign * total_offset;
                }
                Some(Body::Arc { center: self.arc_center, start_angle: EdaAngle::degrees(start_angle), angle: EdaAngle::degrees(angle), radius })
            }
            ShapeType::Bezier => Some(self.shortened_curve(line_width, max_error).map_or(Body::Nothing, Body::Curve)),
            ShapeType::EllipseArc => Some(self.shorten_polyline(self.ellipse_points(max_error), line_width)),
            ShapeType::Poly | ShapeType::Rectangle | ShapeType::Circle | ShapeType::Ellipse => None,
        }
    }

    fn arc_from(&self, center: V2, start_angle: EdaAngle, angle: EdaAngle, width: i32) -> ShapeArc {
        let original = self.calc_arc_angles().0.degrees();
        let mut start = self.start - center;
        rotate_point(&mut start, -EdaAngle::degrees(start_angle.as_degrees() - original));
        ShapeArc::from_center(center, start + center, angle, width)
    }

    pub fn body_shapes(&self, body: &Body, width: i32, max_error: i32) -> Vec<GeomShape> {
        match *body {
            Body::Segment(start, end) => vec![GeomShape::Segment(ShapeSegment::new(start, end, width))],
            Body::Arc { center, start_angle, angle, .. } => vec![GeomShape::Arc(Box::new(self.arc_from(center, start_angle, angle, width)))],
            Body::Curve(curve) => Self::curve_polyline(curve, max_error).windows(2).map(|pair| GeomShape::Segment(ShapeSegment::new(pair[0], pair[1], width))).collect(),
            Body::Polyline(ref points) => points.windows(2).map(|pair| GeomShape::Segment(ShapeSegment::new(pair[0], pair[1], width))).collect(),
            Body::Nothing => Vec::new(),
        }
    }

    pub fn ending_shapes(&self, line_width: i32, max_error: i32) -> Vec<GeomShape> {
        let mut shapes = Vec::new();
        for placed in self.placed_endings(line_width, max_error) {
            let polygon = placed.ending.polygon(placed.point, placed.tangent, line_width);
            let stroke = placed.ending.stroke_width;
            if placed.ending.style == EndingStyle::ArrowOpen {
                let width = if stroke > 0 { stroke } else { line_width }.max(0);
                shapes.extend(polygon.windows(2).map(|pair| GeomShape::Segment(ShapeSegment::new(pair[0], pair[1], width))));
                continue;
            }
            let outline = open_outline(&polygon);
            if outline.point_count() >= 3 {
                shapes.push(GeomShape::Simple(Box::new(ShapeSimple::from_line_chain(&outline))));
            }
            if stroke > 0 {
                shapes.extend((0..outline.segment_count()).map(|i| GeomShape::Segment(ShapeSegment::from_seg(outline.csegment(i), stroke))));
            }
        }
        shapes
    }

    pub fn endings_to_polygon(&self, buffer: &mut ShapePolySet, clearance: i32, error: i32, error_loc: ErrorLoc, line_width: i32) {
        for placed in self.placed_endings(line_width, error) {
            let polygon = placed.ending.polygon(placed.point, placed.tangent, line_width);
            let stroke = placed.ending.stroke_width;
            let oval = |buffer: &mut ShapePolySet, a: V2, b: V2, own: i32| {
                let width = own.max(0) + 2 * clearance;
                if width > 0 {
                    transform_oval_to_polygon(buffer, a, b, width, error, error_loc, 0);
                }
            };
            if placed.ending.style == EndingStyle::ArrowOpen {
                for pair in polygon.windows(2) {
                    oval(buffer, pair[0], pair[1], if stroke > 0 { stroke } else { line_width });
                }
                continue;
            }
            let outline = open_outline(&polygon);
            if outline.point_count() >= 3 {
                let mut fill = ShapePolySet::new();
                fill.new_outline();
                for i in 0..outline.point_count() {
                    fill.append(outline.cpoint(i), -1, -1);
                }
                if clearance > 0 {
                    let inflate = if error_loc == ErrorLoc::Outside { clearance + error } else { clearance };
                    fill.inflate(inflate, CornerStrategy::RoundAllCorners, error, false);
                }
                buffer.append_set(&fill);
            }
            if stroke > 0 {
                for i in 0..outline.segment_count() {
                    let seg = outline.csegment(i);
                    oval(buffer, seg.a, seg.b, stroke);
                }
            }
        }
    }

    pub fn endings_bounding_box(&self, line_width: i32, max_error: i32) -> Option<Box2I> {
        let mut found: Option<Box2I> = None;
        for placed in self.placed_endings(line_width, max_error) {
            let polygon = placed.ending.polygon(placed.point, placed.tangent, line_width);
            let Some(first) = polygon.first() else { continue };
            let mut bbox = Box2I::default();
            bbox.set_origin(*first);
            for point in &polygon {
                bbox.merge_point(*point);
            }
            let mut stroke = placed.ending.stroke_width;
            if placed.ending.style == EndingStyle::ArrowOpen && stroke <= 0 {
                stroke = line_width;
            }
            bbox.inflate_by(stroke.max(0) / 2);
            match &mut found {
                Some(all) => {
                    all.merge_point(bbox.origin());
                    all.merge_point(bbox.end());
                }
                None => found = Some(bbox),
            }
        }
        found
    }
}

impl Parser<'_> {
    pub(super) fn parse_line_ending(&mut self) -> Result<LineEnding> {
        self.next()?;
        let mut ending = LineEnding::NONE;
        ending.style = EndingStyle::from_token(self.lx.text()).ok_or_else(|| self.lx.expecting("arrow, circle, square, arrow_open, or none"))?;
        while self.next_list()? {
            if self.is("length") {
                ending.length = self.parse_board_units("length")?;
                self.need_right()?;
            } else if self.is("width") {
                ending.width = self.parse_board_units("width")?;
                self.need_right()?;
            } else if self.is("stroke") {
                let mut stroke = Stroke::new(0, LineStyle::Default);
                self.parse_stroke(&mut stroke)?;
                ending.stroke_width = stroke.width;
                ending.stroke_style = stroke.style;
            } else {
                return Err(self.lx.expecting("length, width, or stroke"));
            }
        }
        Ok(ending)
    }
}

impl Out<'_> {
    pub(super) fn format_line_endings(&mut self, shape: &EdaShape) {
        for (name, ending) in ["start_shape", "end_shape"].into_iter().zip(shape.endings) {
            if ending.style == EndingStyle::None {
                continue;
            }
            let mut text = format!("({name} {}", ending.style.token());
            if ending.length > 0 {
                text += &format!(" (length {})", iu(ending.length));
            }
            if ending.width > 0 {
                text += &format!(" (width {})", iu(ending.width));
            }
            if ending.stroke_width > 0 {
                text += &format!(" (stroke (width {}) (type {}))", iu(ending.stroke_width), ending.stroke_style.token());
            }
            self.print(&(text + ")"));
        }
    }
}
