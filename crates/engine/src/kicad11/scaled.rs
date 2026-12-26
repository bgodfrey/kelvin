// Port of KiCad 11.0.0-rc1 the footprint scale of pcbnew/pad.cpp, pcb_shape.cpp, pcb_text.cpp, pcb_textbox.cpp and libs/kimath/src/geometry/transform_trs.cpp.

use std::ops::Range;

use crate::geom::V2;
use crate::pcb::trigo::calc_arc_center;
use crate::pcb::units::{format_double2str, format_internal_units};
use crate::sexpr::{List, Node};

use super::ViewError;

pub(super) type Edits = Vec<(Range<usize>, String)>;

#[derive(Clone, Copy)]
pub(super) struct Scale {
    x: f64,
    y: f64,
    inverse: bool,
}

#[derive(Clone, Copy)]
struct Factors {
    x: f64,
    y: f64,
    linear: f64,
}

fn same(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * a.abs().max(b.abs())
}

impl Scale {
    pub(super) fn of(footprint: &List) -> Option<Scale> {
        let scale = footprint.child("transform")?.child("scale")?;
        let axis = |index: usize| scale.atom(index).and_then(|atom| atom.f64()).filter(|value| value.is_finite() && *value > 0.0).unwrap_or(1.0);
        let (x, y) = (axis(0), axis(1));
        (!same(x, 1.0) || !same(y, 1.0)).then_some(Scale { x, y, inverse: false })
    }

    pub(super) fn inverted(self) -> Scale {
        Scale { inverse: !self.inverse, ..self }
    }

    fn directed(self, x: f64, y: f64) -> Factors {
        let linear = if same(x, y) { x } else { (x + y) / 2.0 };
        match self.inverse {
            false => Factors { x, y, linear },
            true => Factors { x: 1.0 / x, y: 1.0 / y, linear: 1.0 / linear },
        }
    }

    fn axes(self) -> Factors {
        self.directed(self.x, self.y)
    }

    fn in_pad_frame(self, degrees: f64) -> Factors {
        let (s, c) = degrees.to_radians().sin_cos();
        self.directed(self.x * c * c + self.y * s * s, self.x * s * s + self.y * c * c)
    }

    pub(super) fn point(self, point: V2) -> V2 {
        let by = self.axes();
        V2::new(round(point.x as f64 * by.x), round(point.y as f64 * by.y))
    }
}

fn round(value: f64) -> i32 {
    value.round() as i32
}

fn nanometres(list: &List, index: usize) -> Option<i32> {
    list.atom(index)?.f64().map(|mm| round(mm * 1e6))
}

fn scale_length(list: &List, index: usize, factor: f64, edits: &mut Edits) {
    if let (Some(value), Some(atom)) = (nanometres(list, index), list.atom(index)) {
        edits.push((atom.span(), format_internal_units(round(value as f64 * factor))));
    }
}

fn scale_pair(list: &List, by: Factors, edits: &mut Edits) {
    scale_length(list, 0, by.x, edits);
    scale_length(list, 1, by.y, edits);
}

fn scale_points(list: &List, by: Factors, edits: &mut Edits) {
    for child in list.children() {
        match child.name() {
            "at" | "start" | "mid" | "end" | "center" | "xy" => scale_pair(child, by, edits),
            "pts" | "arc" => scale_points(child, by, edits),
            _ => {}
        }
    }
}

fn scale_width(item: &List, by: Factors, edits: &mut Edits) {
    if let Some(width) = item.child("stroke").and_then(|stroke| stroke.child("width")).or_else(|| item.child("width")) {
        scale_length(width, 0, by.linear, edits);
    }
}

fn scale_font(item: &List, by: Factors, edits: &mut Edits) {
    let Some(font) = item.child("effects").and_then(|effects| effects.child("font")) else { return };
    if let Some(size) = font.child("size") {
        scale_length(size, 0, by.y, edits);
        scale_length(size, 1, by.x, edits);
    }
    if let Some(thickness) = font.child("thickness") {
        scale_length(thickness, 0, by.linear, edits);
    }
}

fn unsupported(what: &'static str) -> ViewError {
    ViewError::ScaledFootprint(what)
}

fn has_arcs(item: &List) -> bool {
    item.child("pts").is_some_and(|pts| pts.child("arc").is_some())
}

fn scale_shape(item: &List, kind: &str, by: Factors, edits: &mut Edits) -> Result<(), ViewError> {
    let uniform = same(by.x, by.y);
    scale_width(item, by, edits);
    if !uniform && has_arcs(item) {
        return Err(unsupported("an arc inside a polygon"));
    }
    match kind {
        "circle" | "arc" | "ellipse" | "ellipse_arc" if !uniform => to_ellipse(item, kind, by, edits)?,
        "rect" => {
            scale_points(item, by, edits);
            if let Some(radius) = item.child("radius") {
                if !uniform && radius.atom(0).and_then(|atom| atom.f64()).is_some_and(|value| value != 0.0) {
                    return Err(unsupported("a rounded rectangle"));
                }
                scale_length(radius, 0, by.linear, edits);
            }
        }
        "ellipse" | "ellipse_arc" => {
            scale_points(item, by, edits);
            for name in ["major_radius", "minor_radius"] {
                if let Some(radius) = item.child(name) {
                    scale_length(radius, 0, by.x.abs(), edits);
                }
            }
        }
        _ => scale_points(item, by, edits),
    }
    Ok(())
}

struct Axes {
    major: f64,
    minor: f64,
    degrees: f64,
    shift: f64,
}

fn decompose(m00: f64, m01: f64, m10: f64, m11: f64) -> Axes {
    let a = m00 * m00 + m10 * m10;
    let b = m00 * m01 + m10 * m11;
    let c = m01 * m01 + m11 * m11;
    let radius = (a - c).hypot(2.0 * b);
    let first = (a + c + radius) * 0.5;
    let major = first.max(0.0).sqrt();
    let minor = ((a + c - radius) * 0.5).max(0.0).sqrt();
    let (x, y) = if b.abs() > 1e-12 {
        (first - c, b)
    } else if a >= c {
        (1.0, 0.0)
    } else {
        (0.0, 1.0)
    };
    let length = f64::hypot(x, y);
    let (x, y) = (x / length, y / length);
    let (u, v) = if major > 1e-12 { ((m00 * x + m01 * y) / major, (m10 * x + m11 * y) / major) } else { (1.0, 0.0) };
    Axes { major, minor, degrees: v.atan2(u).to_degrees(), shift: -y.atan2(x).to_degrees() }
}

fn point_of(item: &List, name: &str) -> Result<V2, ViewError> {
    let list = item.child(name);
    let value = |index: usize| list.and_then(|list| nanometres(list, index));
    Ok(V2::new(value(0).ok_or_else(|| unsupported("a shape without its points"))?, value(1).ok_or_else(|| unsupported("a shape without its points"))?))
}

fn number(item: &List, name: &str) -> f64 {
    item.child(name).and_then(|list| list.atom(0)).and_then(|atom| atom.f64()).unwrap_or(0.0)
}

fn polar(from: V2, to: V2) -> f64 {
    ((to.y - from.y) as f64).atan2((to.x - from.x) as f64).to_degrees()
}

fn to_ellipse(item: &List, kind: &str, by: Factors, edits: &mut Edits) -> Result<(), ViewError> {
    let (center, axes, angles) = match kind {
        "circle" | "arc" => {
            let (center, on, sweep) = if kind == "circle" {
                let center = point_of(item, "center")?;
                (center, point_of(item, "end")?, None)
            } else {
                let (start, mid, end) = (point_of(item, "start")?, point_of(item, "mid")?, point_of(item, "end")?);
                let center = calc_arc_center(start, mid, end);
                (center, start, Some((polar(center, start), polar(center, mid), polar(center, end))))
            };
            let radius = ((on.x - center.x) as f64).hypot((on.y - center.y) as f64).round();
            let (mut major, mut minor) = ((radius * by.x).round().abs(), (radius * by.y).round().abs());
            let mut degrees = 0.0;
            let mut angles = sweep.map(|(mut start, mid, mut end)| {
                let wrap = |mut angle: f64, base: f64| {
                    while angle < base {
                        angle += 360.0;
                    }
                    angle
                };
                if wrap(mid, start) > wrap(end, start) {
                    std::mem::swap(&mut start, &mut end);
                }
                (start, wrap(end, start))
            });
            if minor > major {
                std::mem::swap(&mut major, &mut minor);
                degrees = 90.0;
                angles = angles.map(|(start, end)| (start - 90.0, end - 90.0));
            }
            (center, Axes { major, minor, degrees, shift: 0.0 }, angles)
        }
        _ => {
            let (sin, cos) = number(item, "rotation_angle").to_radians().sin_cos();
            let (a, b) = (number(item, "major_radius") * 1e6, number(item, "minor_radius") * 1e6);
            let axes = decompose(a * by.x * cos, -b * by.x * sin, a * by.y * sin, b * by.y * cos);
            let angles = (kind == "ellipse_arc").then(|| (number(item, "start_angle") + axes.shift, number(item, "end_angle") + axes.shift));
            (point_of(item, "center")?, axes, angles)
        }
    };
    let moved = V2::new(round(center.x as f64 * by.x), round(center.y as f64 * by.y));
    let mut text = format!(
        "(center {} {}) (major_radius {}) (minor_radius {}) (rotation_angle {})",
        format_internal_units(moved.x),
        format_internal_units(moved.y),
        format_internal_units(round(axes.major)),
        format_internal_units(round(axes.minor)),
        format_double2str(axes.degrees)
    );
    if let Some((start, end)) = angles {
        text.push_str(&format!(" (start_angle {}) (end_angle {})", format_double2str(start), format_double2str(end)));
    }
    if let Some(Node::Atom(head)) = item.items.first() {
        edits.push((head.span(), (if angles.is_some() { "fp_ellipse_arc" } else { "fp_ellipse" }).to_owned()));
    }
    let mut geometry = item.children().filter(|child| matches!(child.name(), "center" | "start" | "mid" | "end" | "major_radius" | "minor_radius" | "rotation_angle" | "start_angle" | "end_angle"));
    if let Some(first) = geometry.next() {
        edits.push((first.span.clone(), text));
    }
    edits.extend(geometry.map(|rest| (rest.span.clone(), String::new())));
    Ok(())
}

fn scale_pad_layer(list: &List, shape: &str, scale: Scale, by: Factors, edits: &mut Edits) {
    if let Some(size) = list.child("size") {
        let round_pad = shape == "circle";
        let uniform = scale.axes().linear;
        scale_pair(size, if round_pad { Factors { x: uniform, y: uniform, linear: uniform } } else { by }, edits);
    }
    if let Some(offset) = list.child("offset") {
        scale_pair(offset, by, edits);
    }
}

fn scale_pad(pad: &List, scale: Scale, footprint_degrees: f64, edits: &mut Edits) -> Result<(), ViewError> {
    let angle = pad.child("at").and_then(|at| at.atom(2)).and_then(|atom| atom.f64()).unwrap_or(0.0);
    let by = scale.in_pad_frame(angle - footprint_degrees);
    let layers = pad.child("padstack").into_iter().flat_map(|stack| stack.children());
    if std::iter::once(pad).chain(layers).any(|list| list.child("primitives").is_some()) {
        return Err(unsupported("a custom-shaped pad"));
    }
    if let Some(at) = pad.child("at") {
        scale_pair(at, scale.axes(), edits);
    }
    let shape = |list: &List| list.atom(0).map_or("", |atom| atom.raw).to_owned();
    scale_pad_layer(pad, pad.atom(2).map_or("", |atom| atom.raw), scale, by, edits);
    if let Some(drill) = pad.child("drill") {
        let numbers: Vec<usize> = (0..3).filter(|&index| drill.atom(index).is_some_and(|atom| atom.f64().is_some())).collect();
        let uniform = scale.axes().linear;
        match numbers.as_slice() {
            [only] => scale_length(drill, *only, uniform, edits),
            [width, height] => {
                scale_length(drill, *width, by.x, edits);
                scale_length(drill, *height, by.y, edits);
            }
            _ => {}
        }
        if let Some(offset) = drill.child("offset") {
            scale_pair(offset, by, edits);
        }
    }
    if let Some(stack) = pad.child("padstack") {
        for layer in stack.children().filter(|child| child.name() == "layer") {
            let named = layer.child("shape").map_or_else(String::new, shape);
            scale_pad_layer(layer, &named, scale, by, edits);
        }
    }
    Ok(())
}

pub(super) fn scale_child(item: &List, scale: Scale, footprint_degrees: f64, edits: &mut Edits) -> Result<(), ViewError> {
    let by = scale.axes();
    match item.name() {
        "property" | "fp_text" => {
            if let Some(at) = item.child("at") {
                scale_pair(at, by, edits);
            }
            scale_font(item, by, edits);
        }
        "fp_text_box" => {
            scale_points(item, by, edits);
            scale_width(item, by, edits);
            scale_font(item, by, edits);
        }
        "pad" => scale_pad(item, scale, footprint_degrees, edits)?,
        "dimension" => return Err(unsupported("a dimension")),
        "table" => return Err(unsupported("a table")),
        "barcode" => return Err(unsupported("a barcode")),
        name => {
            if let Some(kind) = name.strip_prefix("fp_") {
                scale_shape(item, kind, by, edits)?;
            }
        }
    }
    Ok(())
}
