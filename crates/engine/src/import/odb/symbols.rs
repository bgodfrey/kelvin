use std::cell::RefCell;
use std::collections::HashMap;
use std::f64::consts::TAU;

use crate::geom::convert_basic_shapes_to_polygon::RECT_CHAMFER_ALL;
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::box2::Box2I;
use crate::geom::{V2, V2L};
use crate::pcb::layer::F_CU;
use crate::pcb::pad::{Pad, RECT_CHAMFER_BOTTOM_LEFT, RECT_CHAMFER_BOTTOM_RIGHT, RECT_CHAMFER_TOP_LEFT, RECT_CHAMFER_TOP_RIGHT};
use crate::pcb::padstack::{CopperLayerProps, PadShape, Primitive};
use crate::pcb::polyline::file_poly;
use crate::pcb::shape::{EdaShape, FillType, LineStyle, Shape, ShapeType, Stroke};
use crate::pcb::trigo::EdaAngle;
use crate::pcb::units::ki_round;

use super::files::Package;
use super::records::{features, Contour, Edge, Features, Form, Turn};

pub const MAX_ERROR: i32 = 5_000;
const DEEPEST_SYMBOL: usize = 4;
const CORNERS: [i32; 4] = [RECT_CHAMFER_TOP_RIGHT, RECT_CHAMFER_TOP_LEFT, RECT_CHAMFER_BOTTOM_LEFT, RECT_CHAMFER_BOTTOM_RIGHT];

#[derive(Debug, Clone)]
pub enum Outline {
    Round(i32),
    Rect(V2),
    RoundRect(V2, i32),
    Chamfered(V2, i32, i32),
    Oval(V2),
    Poly(ShapePolySet),
}

pub struct Symbols<'a> {
    package: &'a Package,
    known: RefCell<HashMap<(String, u64), Option<Outline>>>,
}

fn sweep(from: V2, to: V2, centre: V2, clockwise: bool) -> (f64, f64) {
    let angle = |point: V2| f64::from(point.y - centre.y).atan2(f64::from(point.x - centre.x));
    let start = angle(from);
    let turned = (angle(to) - start).rem_euclid(TAU);
    let clockwise_sweep = if from == to || turned == 0.0 { TAU } else { turned };
    (start, if clockwise || from == to { clockwise_sweep } else { clockwise_sweep - TAU })
}

fn distance(a: V2, b: V2) -> f64 {
    f64::from(a.x - b.x).hypot(f64::from(a.y - b.y))
}

pub fn arc_point(from: V2, to: V2, centre: V2, clockwise: bool, share: f64) -> V2 {
    let (start, sweep) = sweep(from, to, centre, clockwise);
    let (first, last) = (distance(from, centre), distance(to, centre));
    let (radius, angle) = (first + (last - first) * share, start + sweep * share);
    centre + V2::new(ki_round(radius * angle.cos()), ki_round(radius * angle.sin()))
}

fn arc_points(from: V2, to: V2, centre: V2, clockwise: bool) -> Vec<V2> {
    let radius = distance(from, centre).max(f64::from(MAX_ERROR));
    let step = 2.0 * (1.0 - f64::from(MAX_ERROR) / radius).clamp(-1.0, 1.0).acos();
    let count = (sweep(from, to, centre, clockwise).1.abs() / step).ceil().clamp(1.0, 720.0) as usize;
    (1..count).map(|at| arc_point(from, to, centre, clockwise, at as f64 / count as f64)).chain([to]).collect()
}

pub fn chain(contour: &Contour) -> ShapeLineChain {
    let mut points = vec![contour.start];
    for edge in &contour.edges {
        let from = *points.last().expect("a contour starts with a point");
        match *edge {
            Edge::To(to) => points.push(to),
            Edge::Arc { end, centre, clockwise } => points.extend(arc_points(from, end, centre, clockwise)),
        }
    }
    points.dedup();
    while points.len() > 1 && points.first() == points.last() {
        points.pop();
    }
    ShapeLineChain::from_points(&points, true)
}

pub fn surface(contours: &[Contour]) -> ShapePolySet {
    let mut set = ShapePolySet::new();
    for contour in contours {
        let chain = chain(contour);
        if chain.point_count() < 3 {
            continue;
        }
        if contour.hole && set.outline_count() > 0 {
            set.add_hole(&chain, set.outline_count() - 1);
        } else {
            set.add_outline(&chain);
        }
    }
    set.simplify();
    set
}

pub fn stroke(start: V2, end: V2, arc: Option<(V2, bool)>, width: i32) -> EdaShape {
    let mut shape = match arc {
        None => {
            let mut shape = EdaShape::new(ShapeType::Segment);
            shape.start = start;
            shape.end = end;
            shape
        }
        Some((centre, _)) if start == end => {
            let mut shape = EdaShape::new(ShapeType::Circle);
            shape.start = centre;
            shape.end = start;
            shape
        }
        Some((centre, clockwise)) => {
            let mut shape = EdaShape::new(ShapeType::Arc);
            shape.set_arc_geometry(start, arc_point(start, end, centre, clockwise, 0.5), end);
            shape
        }
    };
    shape.stroke = Stroke::new(width, LineStyle::Solid);
    shape.fill = FillType::NoFill;
    shape
}

pub fn filled_polygon(set: &ShapePolySet) -> EdaShape {
    let mut whole = set.clone();
    whole.fracture(true);
    let mut shape = EdaShape::new(ShapeType::Poly);
    shape.poly = file_poly(&whole);
    shape.stroke = Stroke::new(0, LineStyle::Solid);
    shape.fill = FillType::FilledShape;
    shape
}

fn polygon(points: &[(f64, f64)]) -> Outline {
    let points: Vec<V2> = points.iter().map(|&(x, y)| V2::new(ki_round(x), ki_round(y))).collect();
    Outline::Poly(ShapePolySet::from_outline(&ShapeLineChain::from_points(&points, true)))
}

fn standard(name: &str, unit: f64) -> Option<Outline> {
    let numbers = |text: &str| text.split('x').map(|word| word.parse::<f64>().ok().filter(|value| *value >= 0.0)).collect::<Option<Vec<f64>>>();
    let nm = |value: f64| ki_round(value * unit);
    let size = |width: f64, height: f64| V2::new(nm(width), nm(height));
    let begins = |prefix: &str| name.strip_prefix(prefix);
    if let Some(rest) = begins("rect") {
        let mut words = rest.splitn(3, 'x');
        let extent = size(words.next()?.parse().ok()?, words.next()?.parse().ok()?);
        let Some(corner) = words.next() else { return Some(Outline::Rect(extent)) };
        let (rounded, corner) = (corner.starts_with('r'), corner.strip_prefix(['r', 'c'])?);
        let (length, chosen) = corner.split_once('x').unwrap_or((corner, "1234"));
        let length = nm(length.parse().ok()?);
        let positions = chosen.chars().filter_map(|digit| CORNERS.get((digit.to_digit(10)? as usize).checked_sub(1)?)).fold(0, |all, corner| all | corner);
        return Some(match (rounded, positions == RECT_CHAMFER_ALL) {
            (false, _) => Outline::Chamfered(extent, length, positions),
            (true, true) => Outline::RoundRect(extent, length),
            (true, false) => partly_rounded(extent, length, positions),
        });
    }
    if let Some(rest) = begins("donut_r") {
        let [outer, inner, ..] = *numbers(rest)? else { return None };
        return ring(Outline::Round(nm(outer)), Outline::Round(nm(inner)));
    }
    if let Some(rest) = begins("donut_s") {
        let [outer, inner, ..] = *numbers(rest)? else { return None };
        return ring(Outline::Rect(size(outer, outer)), Outline::Rect(size(inner, inner)));
    }
    if let Some(rest) = begins("oval") {
        let [width, height] = *numbers(rest)? else { return None };
        return Some(Outline::Oval(size(width, height)));
    }
    if let Some(rest) = begins("oct") {
        let [width, height, corner] = *numbers(rest)? else { return None };
        return Some(Outline::Chamfered(size(width, height), nm(corner), RECT_CHAMFER_ALL));
    }
    if let Some(rest) = begins("hole") {
        return Some(Outline::Round(nm(rest.split('x').next()?.parse().ok()?)));
    }
    if let Some((rest, across)) = begins("hex_l").map(|rest| (rest, true)).or_else(|| begins("hex_s").map(|rest| (rest, false))) {
        let [width, height, corner] = *numbers(rest)? else { return None };
        let (x, y, cut) = (width * unit / 2.0, height * unit / 2.0, corner * unit);
        return Some(if across {
            polygon(&[(-x, 0.0), (cut - x, -y), (x - cut, -y), (x, 0.0), (x - cut, y), (cut - x, y)])
        } else {
            polygon(&[(0.0, -y), (x, cut - y), (x, y - cut), (0.0, y), (-x, y - cut), (-x, cut - y)])
        });
    }
    let half = |rest: &str| {
        let [width, height] = *numbers(rest)? else { return None };
        Some((width * unit / 2.0, height * unit / 2.0))
    };
    if let Some((x, y)) = begins("di").and_then(half) {
        return Some(polygon(&[(0.0, -y), (x, 0.0), (0.0, y), (-x, 0.0)]));
    }
    if let Some((x, y)) = begins("tri").and_then(half) {
        return Some(polygon(&[(0.0, -y), (x, y), (-x, y)]));
    }
    if let Some((x, y)) = begins("el").and_then(half) {
        let points: Vec<(f64, f64)> = (0..72).map(|at| f64::from(at) * TAU / 72.0).map(|angle| (x * angle.cos(), y * angle.sin())).collect();
        return Some(polygon(&points));
    }
    let single = |prefix: &str| begins(prefix).and_then(|rest| rest.parse::<f64>().ok()).filter(|value| *value >= 0.0);
    single("r").map(|value| Outline::Round(nm(value))).or_else(|| single("s").map(|value| Outline::Rect(size(value, value))))
}

fn ring(outer: Outline, inner: Outline) -> Option<Outline> {
    let mut set = outer.polygon(V2::ZERO, Turn::default());
    set.boolean_subtract(&inner.polygon(V2::ZERO, Turn::default()));
    Some(Outline::Poly(set))
}

fn partly_rounded(size: V2, radius: i32, positions: i32) -> Outline {
    let mut set = Outline::RoundRect(size, radius).polygon(V2::ZERO, Turn::default());
    let half = V2::new(size.x / 2, size.y / 2);
    let block = V2::new(radius, radius);
    for (corner, x, y) in [(RECT_CHAMFER_TOP_RIGHT, 1, -1), (RECT_CHAMFER_TOP_LEFT, -1, -1), (RECT_CHAMFER_BOTTOM_LEFT, -1, 1), (RECT_CHAMFER_BOTTOM_RIGHT, 1, 1)] {
        if positions & corner == 0 {
            let centre = V2::new(x * (half.x - radius / 2), y * (half.y - radius / 2));
            set.boolean_add(&Outline::Rect(block).polygon(centre, Turn::default()));
        }
    }
    Outline::Poly(set)
}

fn mirrored_corners(positions: i32) -> i32 {
    [(RECT_CHAMFER_TOP_RIGHT, RECT_CHAMFER_TOP_LEFT), (RECT_CHAMFER_BOTTOM_RIGHT, RECT_CHAMFER_BOTTOM_LEFT)]
        .iter()
        .flat_map(|&(right, left)| [(right, left), (left, right)])
        .filter(|(from, _)| positions & from != 0)
        .fold(0, |all, (_, to)| all | to)
}

pub fn turn_point(point: V2, turn: Turn) -> V2 {
    let (sin, cos) = turn.clockwise.to_radians().sin_cos();
    let (x, y) = (f64::from(point.x), f64::from(point.y));
    let across = x * cos - y * sin;
    V2::new(ki_round(if turn.mirrored { -across } else { across }), ki_round(x * sin + y * cos))
}

pub fn placed(set: &ShapePolySet, place: impl Fn(V2) -> V2) -> ShapePolySet {
    let mut out = ShapePolySet::new();
    for polygon in set.cpolygons() {
        for (at, contour) in polygon.iter().enumerate() {
            let chain = ShapeLineChain::from_points(&contour.cpoints().iter().map(|&point| place(point)).collect::<Vec<_>>(), true);
            if at == 0 {
                out.add_outline(&chain);
            } else {
                out.add_hole(&chain, out.outline_count() - 1);
            }
        }
    }
    out
}

pub fn angle_of(turn: Turn) -> f64 {
    (if turn.mirrored { turn.clockwise } else { -turn.clockwise }).rem_euclid(360.0)
}

fn inner_point(set: &ShapePolySet) -> V2 {
    let bbox = set.bbox(0);
    let level = f64::from(bbox.center().y) + 0.5;
    let mut crossings: Vec<f64> = Vec::new();
    for contour in set.cpolygons().iter().flatten() {
        let points = contour.cpoints();
        for (at, &a) in points.iter().enumerate() {
            let b = points[(at + 1) % points.len()];
            let (above, below) = (f64::from(a.y) - level, f64::from(b.y) - level);
            if (above < 0.0) != (below < 0.0) {
                crossings.push(f64::from(a.x) + f64::from(b.x - a.x) * above / (above - below));
            }
        }
    }
    crossings.sort_by(f64::total_cmp);
    let widest = crossings.chunks_exact(2).max_by(|a, b| (a[1] - a[0]).total_cmp(&(b[1] - b[0])));
    widest.map_or(bbox.center(), |pair| V2::new(ki_round((pair[0] + pair[1]) / 2.0), ki_round(level)))
}

fn anchor_size(set: &ShapePolySet, at: V2) -> i32 {
    let bbox = set.bbox(0);
    let mut anchor = ((bbox.width().min(bbox.height()) / 4) as i32).max(1);
    let fits = |radius: i32| (0..16).all(|step| set.contains(at + arc_point(V2::new(radius, 0), V2::new(radius, 0), V2::ZERO, true, f64::from(step) / 16.0), -1, 0, false));
    while anchor > 1000 && !fits(anchor / 2) {
        anchor /= 2;
    }
    anchor
}

pub fn anchor_point(set: &ShapePolySet, wanted: V2) -> V2 {
    let bbox = set.bbox(0);
    let enough = (bbox.width().min(bbox.height()) / 16) as i32;
    let points = [wanted, bbox.center(), inner_point(set)];
    points.into_iter().find(|&point| anchor_size(set, point) >= enough).unwrap_or(points[2])
}

fn custom_props(around_the_pad: &ShapePolySet) -> CopperLayerProps {
    let anchor = anchor_size(around_the_pad, V2::ZERO);
    let mut shape = Shape::new(ShapeType::Poly);
    shape.base = filled_polygon(around_the_pad);
    let mut props = CopperLayerProps::default();
    props.shape.shape = PadShape::Custom;
    props.shape.anchor_shape = PadShape::Circle;
    props.shape.size = V2::new(anchor, anchor);
    props.custom_shapes.push(Primitive { shape, proxy: false });
    props
}

impl Outline {
    pub fn extent(&self) -> V2 {
        match self {
            Outline::Round(diameter) => V2::new(*diameter, *diameter),
            Outline::Rect(size) | Outline::RoundRect(size, _) | Outline::Chamfered(size, ..) | Outline::Oval(size) => *size,
            Outline::Poly(set) => {
                let bbox = set.bbox(0);
                V2::new(bbox.width() as i32, bbox.height() as i32)
            }
        }
    }

    pub fn bounds(&self, at: V2, turn: Turn) -> Box2I {
        let (core, rounded) = match *self {
            Outline::Poly(_) => return self.polygon(at, turn).bbox(0),
            Outline::Round(diameter) => (V2::ZERO, diameter),
            Outline::Rect(size) | Outline::Chamfered(size, ..) => (size, 0),
            Outline::RoundRect(size, radius) => (V2::new(size.x - 2 * radius, size.y - 2 * radius), 2 * radius),
            Outline::Oval(size) => (V2::new(size.x - size.x.min(size.y), size.y - size.x.min(size.y)), size.x.min(size.y)),
        };
        let (sin, cos) = turn.clockwise.to_radians().sin_cos();
        let across = |x: f64, y: f64| i64::from(ki_round((f64::from(core.x) * x).abs() + (f64::from(core.y) * y).abs()) + rounded);
        Box2I::by_center(at, V2L { x: across(cos, sin), y: across(sin, cos) })
    }

    pub fn polygon(&self, at: V2, turn: Turn) -> ShapePolySet {
        let mut whole = ShapePolySet::new();
        let set = if let Outline::Poly(set) = self {
            set
        } else {
            let mut pad = Pad::new(V2::ZERO, 2);
            pad.set_orientation(EdaAngle(0.0));
            *pad.padstack.copper_layer_mut(F_CU) = self.standard_props(false);
            pad.transform_shape_to_polygon(&mut whole, F_CU, 0, MAX_ERROR, ErrorLoc::Inside, MAX_ERROR);
            &whole
        };
        placed(set, |point| at + turn_point(point, turn))
    }

    fn standard_props(&self, mirrored: bool) -> CopperLayerProps {
        let size = self.extent();
        let shorter = f64::from(size.x.min(size.y).max(1));
        let mut all = CopperLayerProps::default();
        let props = &mut all.shape;
        props.size = size;
        props.shape = PadShape::Rectangle;
        match *self {
            Outline::Round(_) => props.shape = PadShape::Circle,
            Outline::Oval(size) => props.shape = if size.x == size.y { PadShape::Circle } else { PadShape::Oval },
            Outline::RoundRect(_, radius) => {
                props.shape = PadShape::RoundRect;
                props.round_rect_radius_ratio = (f64::from(radius) / shorter).min(0.5);
            }
            Outline::Chamfered(_, corner, positions) => {
                props.shape = PadShape::ChamferedRect;
                props.chamfered_rect_ratio = (f64::from(corner) / shorter).min(0.5);
                props.chamfered_rect_positions = if mirrored { mirrored_corners(positions) } else { positions };
            }
            Outline::Rect(_) | Outline::Poly(_) => {}
        }
        all
    }

    pub fn props(&self, turn: Turn, orientation: f64, from_the_pad: V2) -> CopperLayerProps {
        let into_the_pad = Turn { clockwise: orientation, mirrored: false };
        let apart = (angle_of(turn) - orientation).rem_euclid(360.0);
        let aligned = matches!(self, Outline::Round(_)) || apart.min(360.0 - apart) < 1e-6;
        if aligned && !matches!(self, Outline::Poly(_)) {
            let mut props = self.standard_props(turn.mirrored);
            props.shape.offset = turn_point(from_the_pad, into_the_pad);
            return props;
        }
        custom_props(&placed(&self.polygon(from_the_pad, turn), |point| turn_point(point, into_the_pad)))
    }
}

impl<'a> Symbols<'a> {
    pub fn new(package: &'a Package) -> Symbols<'a> {
        Symbols { package, known: RefCell::default() }
    }

    pub fn outline(&self, features: &Features, symbol: usize) -> Option<Outline> {
        self.outline_at(features, symbol, 0)
    }

    pub fn width(&self, features: &Features, symbol: usize) -> i32 {
        self.outline(features, symbol).map_or(0, |outline| outline.extent().x.min(outline.extent().y))
    }

    fn outline_at(&self, features: &Features, symbol: usize, depth: usize) -> Option<Outline> {
        let (name, unit) = features.symbols.get(&symbol)?;
        let key = (name.to_lowercase(), unit.to_bits());
        if let Some(outline) = self.known.borrow().get(&key) {
            return outline.clone();
        }
        let outline = standard(&key.0, *unit).or_else(|| self.drawn(&key.0, depth));
        self.known.borrow_mut().insert(key, outline.clone());
        outline
    }

    fn drawn(&self, name: &str, depth: usize) -> Option<Outline> {
        if depth >= DEEPEST_SYMBOL {
            return None;
        }
        let symbol = features(&self.package.text(&format!("symbols/{name}/features"))?, V2::ZERO);
        let mut set = ShapePolySet::new();
        for item in &symbol.items {
            let Some(part) = self.area_at(&symbol, &item.form, depth + 1) else { continue };
            if item.negative {
                set.boolean_subtract(&part);
            } else {
                set.boolean_add(&part);
            }
        }
        (set.outline_count() > 0).then_some(Outline::Poly(set))
    }

    pub fn area(&self, features: &Features, form: &Form) -> Option<ShapePolySet> {
        self.area_at(features, form, 0)
    }

    fn area_at(&self, features: &Features, form: &Form, depth: usize) -> Option<ShapePolySet> {
        let line = |start, end, arc, symbol| {
            let extent = self.outline_at(features, symbol, depth)?.extent();
            let mut set = ShapePolySet::new();
            stroke(start, end, arc, extent.x.min(extent.y)).transform_shape_to_polygon(&mut set, 0, MAX_ERROR, ErrorLoc::Inside, false);
            Some(set)
        };
        match *form {
            Form::Line { start, end, symbol } => line(start, end, None, symbol),
            Form::Arc { start, end, centre, clockwise, symbol } => line(start, end, Some((centre, clockwise)), symbol),
            Form::Pad { at, symbol, turn } => Some(self.outline_at(features, symbol, depth)?.polygon(at, turn)),
            Form::Surface(ref contours) => Some(surface(contours)),
            Form::Text { .. } | Form::Unread => None,
        }
    }
}
