// Port of KiCad 10.0.8 thirdparty/nanosvg/nanosvg.cpp (NSVGparser, nsvg__addPoint, nsvg__moveTo, nsvg__lineTo,
// nsvg__cubicBezTo, the attribute stack, nsvg__convertToPixels, nsvg__addShape, nsvg__addPath, nsvg__parseTransform,
// nsvg__parseAttr, nsvg__parseStyle, nsvg__parseStrokeDashArray, nsvg__parseGradient, nsvg__parseGradientStop,
// nsvg__content). A gradient keeps what the shape needs to tell its paint type: its kind, its reference and its stops.

use super::scalar::*;
use super::xform::{Bounds, Point, Xform, curve_bounds};
use super::{FillRule, Paint, Path, Shape};
use crate::ctext::trim_c_space;

const MAX_ATTR: usize = 128;
const MAX_DASHES: usize = 8;
const MAX_ID: usize = 63;
const MAX_VALUE: usize = 511;
const PI: f32 = 3.14159265358979323846264338327;

#[derive(Clone)]
enum PaintSource {
    None,
    Color(u32),
    Gradient(Vec<u8>),
}

impl PaintSource {
    fn parse(value: &[u8]) -> PaintSource {
        if value == b"none" {
            PaintSource::None
        } else if let Some(url) = value.strip_prefix(b"url(") {
            let id = url.strip_prefix(b"#").unwrap_or(url);
            PaintSource::Gradient(id.iter().take(MAX_ID).take_while(|&&c| c != b')').copied().collect())
        } else {
            PaintSource::Color(parse_color(value))
        }
    }
}

#[derive(Clone)]
pub(super) struct Attrib {
    pub xform: Xform,
    fill: PaintSource,
    stroke: PaintSource,
    pub fill_opacity: f32,
    pub stroke_opacity: f32,
    pub stroke_width: f32,
    pub stroke_dash_array: Vec<f32>,
    pub fill_rule: FillRule,
    pub font_size: f32,
    pub visible: bool,
}

impl Attrib {
    fn initial() -> Attrib {
        Attrib {
            xform: Xform::IDENTITY,
            fill: PaintSource::Color(0),
            stroke: PaintSource::None,
            fill_opacity: 1.0,
            stroke_opacity: 1.0,
            stroke_width: 0.0,
            stroke_dash_array: Vec::new(),
            fill_rule: FillRule::NonZero,
            font_size: 0.0,
            visible: true,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum GradientKind {
    Linear,
    Radial,
}

struct Gradient {
    id: Vec<u8>,
    reference: Vec<u8>,
    kind: GradientKind,
    stops: usize,
}

struct Style {
    name: Vec<u8>,
    description: Option<Vec<u8>>,
}

pub(super) struct Parser {
    attrs: Vec<Attrib>,
    pub pts: Vec<Point>,
    pub plist: Vec<Path>,
    pub shapes: Vec<Shape>,
    styles: Vec<Style>,
    gradients: Vec<Gradient>,
    pub view_minx: f32,
    pub view_miny: f32,
    pub view_width: f32,
    pub view_height: f32,
    pub align_x: u8,
    pub align_y: u8,
    pub align_type: u8,
    pub dpi: f32,
    pub path_flag: bool,
    pub defs_flag: bool,
    pub style_flag: bool,
    pub width: f32,
    pub height: f32,
}

impl Parser {
    pub fn new(dpi: f32) -> Parser {
        Parser {
            attrs: vec![Attrib::initial()],
            pts: Vec::new(),
            plist: Vec::new(),
            shapes: Vec::new(),
            styles: Vec::new(),
            gradients: Vec::new(),
            view_minx: 0.0,
            view_miny: 0.0,
            view_width: 0.0,
            view_height: 0.0,
            align_x: 0,
            align_y: 0,
            align_type: 0,
            dpi,
            path_flag: false,
            defs_flag: false,
            style_flag: false,
            width: 0.0,
            height: 0.0,
        }
    }

    pub fn attr(&mut self) -> &mut Attrib {
        self.attrs.last_mut().expect("the attribute stack keeps its first entry")
    }

    pub fn push_attr(&mut self) {
        if self.attrs.len() < MAX_ATTR {
            let top = self.attr().clone();
            self.attrs.push(top);
        }
    }

    pub fn pop_attr(&mut self) {
        if self.attrs.len() > 1 {
            self.attrs.pop();
        }
    }

    pub fn reset_path(&mut self) {
        self.pts.clear();
    }

    pub fn move_to(&mut self, to: Point) {
        match self.pts.last_mut() {
            Some(last) => *last = to,
            None => self.pts.push(to),
        }
    }

    pub fn line_to(&mut self, to: Point) {
        if let Some(&from) = self.pts.last() {
            let (dx, dy) = (to.x - from.x, to.y - from.y);
            self.cubic_bez_to(Point::new(from.x + dx / 3.0, from.y + dy / 3.0), Point::new(to.x - dx / 3.0, to.y - dy / 3.0), to);
        }
    }

    pub fn cubic_bez_to(&mut self, cp1: Point, cp2: Point, to: Point) {
        self.pts.extend([cp1, cp2, to]);
    }

    pub fn actual_width(&self) -> f32 {
        self.view_width
    }

    pub fn actual_height(&self) -> f32 {
        self.view_height
    }

    pub fn actual_length(&self) -> f32 {
        let (w, h) = (self.view_width, self.view_height);
        (w * w + h * h).sqrt() / 2.0f32.sqrt()
    }

    pub fn convert_to_pixels(&mut self, c: Coordinate, orig: f32, length: f32) -> f32 {
        let font_size = self.attr().font_size;
        match c.units {
            Units::User | Units::Px => c.value,
            Units::Pt => c.value / 72.0 * self.dpi,
            Units::Pc => c.value / 6.0 * self.dpi,
            Units::Mm => c.value / 25.4 * self.dpi,
            Units::Cm => c.value / 2.54 * self.dpi,
            Units::In => c.value * self.dpi,
            Units::Em => c.value * font_size,
            Units::Ex => c.value * font_size * 0.52,
            Units::Percent => orig + c.value / 100.0 * length,
        }
    }

    pub fn parse_coordinate(&mut self, s: &[u8], orig: f32, length: f32) -> f32 {
        let coordinate = parse_coordinate_raw(s);
        self.convert_to_pixels(coordinate, orig, length)
    }

    fn find_gradient(&self, id: &[u8]) -> Option<&Gradient> {
        self.gradients.iter().rev().find(|gradient| gradient.id == id)
    }

    fn gradient_kind(&self, id: &[u8]) -> Option<GradientKind> {
        let data = self.find_gradient(id)?;
        let mut reference = Some(data);
        for _ in 0..=self.gradients.len() {
            let current = reference?;
            if current.stops > 0 {
                return Some(data.kind);
            }
            reference = self.find_gradient(&current.reference);
        }
        None
    }

    fn paint(&self, source: &PaintSource, opacity: f32) -> Paint {
        match source {
            PaintSource::None => Paint::None,
            PaintSource::Color(color) => Paint::Color(color | ((opacity * 255.0) as u32) << 24),
            PaintSource::Gradient(id) => match self.gradient_kind(id) {
                Some(GradientKind::Linear) => Paint::LinearGradient,
                Some(GradientKind::Radial) => Paint::RadialGradient,
                None => Paint::None,
            },
        }
    }

    pub fn add_shape(&mut self) {
        let paths = std::mem::take(&mut self.plist);
        let Some(bounds) = paths.iter().map(|path| path.bounds).reduce(Bounds::union) else { return };
        let attr = self.attr().clone();
        let t = &attr.xform;
        let sx = (t.a * t.a + t.c * t.c).sqrt();
        let sy = (t.b * t.b + t.d * t.d).sqrt();
        let scale = (sx + sy) * 0.5;
        self.shapes.push(Shape {
            fill: self.paint(&attr.fill, attr.fill_opacity),
            stroke: self.paint(&attr.stroke, attr.stroke_opacity),
            stroke_width: attr.stroke_width * scale,
            stroke_dash_array: attr.stroke_dash_array.iter().map(|dash| dash * scale).collect(),
            fill_rule: attr.fill_rule,
            visible: attr.visible,
            bounds,
            paths,
        });
    }

    pub fn add_path(&mut self, closed: bool) {
        let &[start, _, _, _, ..] = self.pts.as_slice() else { return };
        if closed {
            self.line_to(start);
        }
        let xform = self.attr().xform;
        let mut path = Path { pts: self.pts.iter().map(|pt| xform.point(pt.x, pt.y)).collect(), closed, bounds: Bounds::default() };
        path.bounds = path.curves().map(curve_bounds).reduce(Bounds::union).unwrap_or_default();
        self.plist.insert(0, path);
    }

    fn parse_transform_args<const N: usize>(s: &[u8]) -> (usize, usize, [f32; N]) {
        let mut args = [0.0; N];
        let at = |bracket: u8| s.iter().position(|&c| c == bracket);
        let (Some(open), Some(close)) = (at(b'('), at(b')')) else { return (1, 0, args) };
        let mut rest = s.get(open..close).unwrap_or_default();
        let mut na = 0;
        while !rest.is_empty() {
            if !starts_number(rest) {
                rest = &rest[1..];
                continue;
            }
            let Some(arg) = args.get_mut(na) else { break };
            let (item, after) = parse_number(rest);
            *arg = atof(item) as f32;
            na += 1;
            rest = after;
        }
        (close, na, args)
    }

    pub fn parse_transform(mut s: &[u8]) -> Xform {
        let mut xform = Xform::IDENTITY;
        let mut t = Xform::IDENTITY;
        while !s.is_empty() {
            let len = if s.starts_with(b"matrix") {
                let (len, na, [a, b, c, d, e, f]) = Self::parse_transform_args(s);
                if na == 6 {
                    t = Xform { a, b, c, d, e, f };
                }
                len
            } else if s.starts_with(b"translate") {
                let (len, _, [tx, ty]) = Self::parse_transform_args(s);
                t = Xform::translation(tx, ty);
                len
            } else if s.starts_with(b"scale") {
                let (len, na, [sx, sy]) = Self::parse_transform_args(s);
                t = Xform::scale(sx, if na == 1 { sx } else { sy });
                len
            } else if s.starts_with(b"rotate") {
                let (len, na, [angle, cx, cy]) = Self::parse_transform_args(s);
                let rotation = Xform::rotation(angle / 180.0 * PI);
                t = if na > 1 {
                    Xform::IDENTITY.then(&Xform::translation(-cx, -cy)).then(&rotation).then(&Xform::translation(cx, cy))
                } else {
                    Xform::IDENTITY.then(&rotation)
                };
                len
            } else if s.starts_with(b"skewX") {
                let (len, _, [angle]) = Self::parse_transform_args(s);
                t = Xform::skew_x(angle / 180.0 * PI);
                len
            } else if s.starts_with(b"skewY") {
                let (len, _, [angle]) = Self::parse_transform_args(s);
                t = Xform::skew_y(angle / 180.0 * PI);
                len
            } else {
                s = &s[1..];
                continue;
            };
            s = &s[len.clamp(1, s.len())..];
            xform = t.then(&xform);
        }
        xform
    }

    fn parse_stroke_dash_array(&mut self, mut s: &[u8]) -> Vec<f32> {
        let mut dashes = Vec::new();
        if s.starts_with(b"n") {
            return dashes;
        }
        let length = self.actual_length();
        while dashes.len() < MAX_DASHES {
            let (item, rest) = next_dash_item(s);
            if item.is_empty() {
                break;
            }
            dashes.push(self.parse_coordinate(item, 0.0, length).abs());
            s = rest;
        }
        if dashes.iter().sum::<f32>() <= 1e-6 {
            dashes.clear();
        }
        dashes
    }

    pub fn parse_attr(&mut self, name: &[u8], value: &[u8]) -> bool {
        match name {
            b"style" => self.parse_style(value),
            b"display" => {
                if value == b"none" {
                    self.attr().visible = false;
                }
            }
            b"fill" => self.attr().fill = PaintSource::parse(value),
            b"opacity" => {}
            b"fill-opacity" => self.attr().fill_opacity = parse_opacity(value),
            b"stroke" => self.attr().stroke = PaintSource::parse(value),
            b"stroke-width" => {
                let length = self.actual_length();
                self.attr().stroke_width = self.parse_coordinate(value, 0.0, length);
            }
            b"stroke-dasharray" => self.attr().stroke_dash_array = self.parse_stroke_dash_array(value),
            b"stroke-opacity" => self.attr().stroke_opacity = parse_opacity(value),
            b"stroke-dashoffset" | b"stroke-linecap" | b"stroke-linejoin" | b"stroke-miterlimit" | b"stop-color" | b"stop-opacity" | b"offset" => {}
            b"fill-rule" => {
                self.attr().fill_rule = if value == b"evenodd" { FillRule::EvenOdd } else { FillRule::NonZero };
            }
            b"font-size" => {
                let length = self.actual_length();
                self.attr().font_size = self.parse_coordinate(value, 0.0, length);
            }
            b"transform" => {
                let attr = self.attr();
                attr.xform = Self::parse_transform(value).then(&attr.xform);
            }
            b"id" => {}
            b"class" => {
                let descriptions: Vec<Vec<u8>> = self
                    .styles
                    .iter()
                    .rev()
                    .filter(|style| style.name.get(1..) == Some(value))
                    .filter_map(|style| style.description.clone())
                    .collect();
                for description in descriptions {
                    self.parse_style(&description);
                }
            }
            _ => return false,
        }
        true
    }

    fn parse_name_value(&mut self, declaration: &[u8]) {
        let colon = declaration.iter().position(|&c| c == b':').unwrap_or(declaration.len());
        let (name, mut value) = declaration.split_at(colon);
        while let [first, rest @ ..] = value && (*first == b':' || is_space(*first)) {
            value = rest;
        }
        self.parse_attr(trim_c_space(name), &value[..value.len().min(MAX_VALUE)]);
    }

    pub fn parse_style(&mut self, s: &[u8]) {
        for declaration in s.split(|&c| c == b';') {
            self.parse_name_value(trim_c_space(declaration));
        }
    }

    pub fn parse_attribs(&mut self, attrs: &[(&[u8], &[u8])]) {
        for (name, value) in attrs {
            if *name == b"style" {
                self.parse_style(value);
            } else {
                self.parse_attr(name, value);
            }
        }
    }

    pub fn parse_gradient(&mut self, attrs: &[(&[u8], &[u8])], kind: GradientKind) {
        let mut gradient = Gradient { id: Vec::new(), reference: Vec::new(), kind, stops: 0 };
        for (name, value) in attrs {
            if *name == b"id" {
                gradient.id = value.iter().take(MAX_ID).copied().collect();
            } else if !self.parse_attr(name, value) && *name == b"xlink:href" {
                gradient.reference = value.get(1..).unwrap_or_default().iter().take(MAX_ID - 1).copied().collect();
            }
        }
        self.gradients.push(gradient);
    }

    pub fn parse_gradient_stop(&mut self, attrs: &[(&[u8], &[u8])]) {
        for (name, value) in attrs {
            self.parse_attr(name, value);
        }
        if let Some(gradient) = self.gradients.last_mut() {
            gradient.stops += 1;
        }
    }

    pub fn content(&mut self, s: &[u8]) {
        if !self.style_flag {
            return;
        }
        let mut state = 0;
        let mut class_count = 0;
        let mut start = 0;
        for (i, &c) in s.iter().enumerate() {
            if state == 2 {
                if c == b'{' {
                    start = i + 1;
                } else if c == b'}' {
                    let count = self.styles.len();
                    for style in self.styles[count - class_count..].iter_mut().rev() {
                        style.description = Some(s[start..i].to_vec());
                    }
                    class_count = 0;
                    state = 0;
                }
            } else if is_space(c) || c == b'{' || c == b',' {
                if state == 1 {
                    if s[start] == b'.' {
                        self.styles.push(Style { name: s[start..i].to_vec(), description: None });
                        class_count += 1;
                    }
                    start = i + 1;
                    state = if c == b',' { 0 } else { 2 };
                }
            } else if state == 0 {
                start = i;
                state = 1;
            }
        }
    }
}
