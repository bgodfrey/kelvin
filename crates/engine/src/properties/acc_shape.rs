// Port of KiCad 10.0.8 common/eda_shape.cpp, eeschema/sch_shape.cpp: the getters and setters of EDA_SHAPE for board shapes, text boxes, schematic shapes, schematic text boxes and rule areas.

use crate::geom::ellipse_shape::EllipseShape;
use crate::geom::V2;
use crate::pcb::line_ending::EndingStyle;
use crate::pcb::shape::{FillType as PcbFill, LineStyle, ShapeType, Stroke as PcbStroke, StrokeColor};
use crate::pcb::trigo::{EdaAngle, rotate_point_about};
use crate::sch::common::{Color, Fill as SchFill, FillType as SchFillType, Stroke as SchStroke};
use crate::sch::shape::{ShapeKind, rotate_point};

use super::access::*;
use super::core::Accessor;
use super::item::{Cx, ItemMut, ItemRef};
use super::value::{PropError, Value};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Segment,
    Rectangle,
    Arc,
    Circle,
    Poly,
    Bezier,
    Ellipse,
    EllipseArc,
}

impl Kind {
    fn pcb(shape: ShapeType) -> Kind {
        match shape {
            ShapeType::Segment => Kind::Segment,
            ShapeType::Rectangle => Kind::Rectangle,
            ShapeType::Arc => Kind::Arc,
            ShapeType::Circle => Kind::Circle,
            ShapeType::Poly => Kind::Poly,
            ShapeType::Bezier => Kind::Bezier,
            ShapeType::Ellipse => Kind::Ellipse,
            ShapeType::EllipseArc => Kind::EllipseArc,
        }
    }

    fn sch(kind: ShapeKind) -> Kind {
        match kind {
            ShapeKind::Rectangle => Kind::Rectangle,
            ShapeKind::Arc => Kind::Arc,
            ShapeKind::Circle => Kind::Circle,
            ShapeKind::Poly => Kind::Poly,
            ShapeKind::Bezier => Kind::Bezier,
            ShapeKind::Ellipse => Kind::Ellipse,
            ShapeKind::EllipseArc => Kind::EllipseArc,
        }
    }

    fn value(self) -> i32 {
        match self {
            Kind::Segment => 0,
            Kind::Rectangle => 1,
            Kind::Arc => 2,
            Kind::Circle => 3,
            Kind::Poly => 4,
            Kind::Bezier => 5,
            Kind::Ellipse => 6,
            Kind::EllipseArc => 7,
        }
    }
}

fn pcb_color(color: StrokeColor) -> Color {
    Color { r: f64::from(color.r) / 255.0, g: f64::from(color.g) / 255.0, b: f64::from(color.b) / 255.0, a: color.a }
}

fn to_pcb_color(color: Color) -> StrokeColor {
    StrokeColor { r: (color.r * 255.0).round() as i32, g: (color.g * 255.0).round() as i32, b: (color.b * 255.0).round() as i32, a: color.a }
}

fn pcb_fill_value(fill: PcbFill) -> i32 {
    match fill {
        PcbFill::NoFill => 0,
        PcbFill::Hatch => 2,
        PcbFill::ReverseHatch => 3,
        PcbFill::CrossHatch => 4,
        _ => 1,
    }
}

fn sch_fill_value(fill: SchFillType) -> i32 {
    match fill {
        SchFillType::None => 0,
        SchFillType::Hatch => 2,
        SchFillType::ReverseHatch => 3,
        SchFillType::CrossHatch => 4,
        _ => 1,
    }
}

#[derive(Clone, Copy)]
struct Geo {
    kind: Kind,
    start: V2,
    end: V2,
    arc_center: V2,
    corner_radius: i32,
    width: i32,
    style: i32,
    color: Color,
    fill: i32,
    fill_color: Color,
    ellipse: EllipseShape,
}

fn sch_geo(kind: Kind, start: V2, end: V2, arc_center: V2, corner_radius: i32, stroke: &SchStroke, fill: &SchFill) -> Geo {
    Geo {
        ellipse: EllipseShape::default(),
        kind,
        start,
        end,
        arc_center,
        corner_radius,
        width: stroke.width,
        style: stroke.style.or_solid() as i32,
        color: stroke.color,
        fill: sch_fill_value(fill.kind),
        fill_color: fill.color,
    }
}

fn geo(item: &ItemRef) -> Geo {
    let pcb = |s: &crate::pcb::shape::EdaShape| Geo {
        kind: Kind::pcb(s.shape),
        start: s.start,
        end: s.end,
        arc_center: s.arc_center,
        corner_radius: s.corner_radius,
        width: s.stroke.width,
        style: s.stroke.style.or_solid() as i32,
        color: pcb_color(s.stroke.color),
        fill: pcb_fill_value(s.fill),
        fill_color: pcb_color(s.fill_color),
        ellipse: s.ellipse,
    };
    match item {
        ItemRef::PcbShape(s) => pcb(&s.base),
        ItemRef::PcbTextBox(t) => pcb(&t.shape),
        ItemRef::PcbTableCell(c) => pcb(&c.textbox.shape),
        ItemRef::SchShape(s) => Geo { ellipse: s.ellipse, ..sch_geo(Kind::sch(s.kind), s.start, s.end, s.arc_center, s.corner_radius, &s.stroke, &s.fill) },
        ItemRef::SchRuleArea(r) => {
            let s = &r.polyline;
            sch_geo(Kind::sch(s.kind), s.start, s.end, s.arc_center, s.corner_radius, &s.stroke, &s.fill)
        }
        ItemRef::SchTextBox(t) => sch_geo(Kind::Rectangle, t.start, t.end, V2::ZERO, 0, &t.stroke, &t.fill),
        _ => wrong_item(),
    }
}

enum StrokeMut<'a> {
    Pcb(&'a mut PcbStroke),
    Sch(&'a mut SchStroke),
}

enum FillMut<'a> {
    Pcb { fill: &'a mut PcbFill, color: &'a mut StrokeColor },
    Sch(&'a mut SchFill),
}

struct GeoMut<'a> {
    kind: Kind,
    start: &'a mut V2,
    end: &'a mut V2,
    arc_center: Option<&'a mut V2>,
    corner_radius: Option<&'a mut i32>,
    stroke: StrokeMut<'a>,
    fill: FillMut<'a>,
    ellipse: Option<&'a mut EllipseShape>,
}

fn geo_mut<'a>(item: &'a mut ItemMut) -> GeoMut<'a> {
    fn pcb(s: &mut crate::pcb::shape::EdaShape) -> GeoMut<'_> {
        let crate::pcb::shape::EdaShape { shape, start, end, corner_radius, stroke, fill, extra, .. } = s;
        let extra = extra.make_mut();
        GeoMut {
            kind: Kind::pcb(*shape),
            start,
            end,
            arc_center: Some(&mut extra.arc_center),
            corner_radius: Some(corner_radius),
            stroke: StrokeMut::Pcb(stroke),
            fill: FillMut::Pcb { fill, color: &mut extra.fill_color },
            ellipse: Some(&mut extra.ellipse),
        }
    }
    fn sch(s: &mut crate::sch::shape::Shape) -> GeoMut<'_> {
        GeoMut {
            kind: Kind::sch(s.kind),
            start: &mut s.start,
            end: &mut s.end,
            arc_center: Some(&mut s.arc_center),
            corner_radius: Some(&mut s.corner_radius),
            stroke: StrokeMut::Sch(&mut s.stroke),
            fill: FillMut::Sch(&mut s.fill),
            ellipse: Some(&mut s.ellipse),
        }
    }
    match item {
        ItemMut::PcbShape(s) => pcb(&mut s.base),
        ItemMut::PcbTextBox(t) => pcb(&mut t.shape),
        ItemMut::PcbTableCell(c) => pcb(&mut c.textbox.shape),
        ItemMut::SchShape(s) => sch(s),
        ItemMut::SchRuleArea(r) => sch(&mut r.polyline),
        ItemMut::SchTextBox(t) => GeoMut {
            kind: Kind::Rectangle,
            start: &mut t.start,
            end: &mut t.end,
            arc_center: None,
            corner_radius: None,
            stroke: StrokeMut::Sch(&mut t.stroke),
            fill: FillMut::Sch(&mut t.fill),
            ellipse: None,
        },
        _ => wrong_item(),
    }
}

impl GeoMut<'_> {
    fn set_corner_radius(&mut self, radius: i32) {
        let width = (self.end.x - self.start.x).abs();
        let height = (self.end.y - self.start.y).abs();
        let max_radius = width.min(height) / 2;
        let kind = self.kind;
        if let Some(target) = self.corner_radius.as_deref_mut() {
            *target = if kind == Kind::Rectangle { radius.clamp(0, max_radius.max(0)) } else { radius };
        }
    }

    fn set_ellipse(&mut self, change: impl FnOnce(&mut EllipseShape)) {
        let Some(ellipse) = self.ellipse.as_deref_mut() else { return };
        change(ellipse);
        let ellipse = *ellipse;
        if self.kind == Kind::EllipseArc {
            (*self.start, *self.end) = (ellipse.point_at(ellipse.start), ellipse.point_at(ellipse.end));
            if let Some(center) = self.arc_center.as_deref_mut() {
                *center = ellipse.center;
            }
        } else {
            (*self.start, *self.end) = (ellipse.center, ellipse.major_end());
        }
    }

    fn set_arc_angle(&mut self, degrees: f64) {
        let Some(center) = self.arc_center.as_deref().copied() else { return };
        let mut angle = EdaAngle(degrees);
        let normalized = angle.normalize720().0;
        *self.end = match self.stroke {
            StrokeMut::Pcb(_) => rotate_point_about(*self.start, center, EdaAngle(-normalized)),
            StrokeMut::Sch(_) => rotate_point(*self.start, center, -normalized),
        };
        if degrees < 0.0 {
            std::mem::swap(self.start, self.end);
        }
    }

    fn set_width(&mut self, width: i32) {
        match &mut self.stroke {
            StrokeMut::Pcb(s) => s.width = width,
            StrokeMut::Sch(s) => s.width = width,
        }
    }

    fn set_style(&mut self, value: i32) {
        match &mut self.stroke {
            StrokeMut::Pcb(s) => s.style = LineStyle::from_value(value.into()).or_solid(),
            StrokeMut::Sch(s) => s.style = LineStyle::from_value(value.into()).or_solid(),
        }
    }

    fn set_color(&mut self, color: Color) {
        match &mut self.stroke {
            StrokeMut::Pcb(s) => s.color = to_pcb_color(color),
            StrokeMut::Sch(s) => s.color = color,
        }
    }

    fn set_fill(&mut self, value: i32, in_symbol: bool) {
        match &mut self.fill {
            FillMut::Pcb { fill, .. } => {
                **fill = match value {
                    0 => PcbFill::NoFill,
                    2 => PcbFill::Hatch,
                    3 => PcbFill::ReverseHatch,
                    4 => PcbFill::CrossHatch,
                    _ => PcbFill::FilledShape,
                }
            }
            FillMut::Sch(fill) => {
                fill.kind = match value {
                    0 => SchFillType::None,
                    2 => SchFillType::Hatch,
                    3 => SchFillType::ReverseHatch,
                    4 => SchFillType::CrossHatch,
                    _ if in_symbol => SchFillType::Outline,
                    _ => SchFillType::Color,
                }
            }
        }
    }

    fn set_fill_color(&mut self, color: Color) {
        match &mut self.fill {
            FillMut::Pcb { color: target, .. } => **target = to_pcb_color(color),
            FillMut::Sch(fill) => fill.color = color,
        }
    }
}

fn radius(geo: &Geo) -> i32 {
    let (dx, dy) = match geo.kind {
        Kind::Arc => (f64::from(geo.start.x) - f64::from(geo.arc_center.x), f64::from(geo.start.y) - f64::from(geo.arc_center.y)),
        Kind::Circle => (f64::from(geo.end.x) - f64::from(geo.start.x), f64::from(geo.end.y) - f64::from(geo.start.y)),
        _ => (0.0, 0.0),
    };
    let radius = dx.hypot(dy).min(f64::from(i32::MAX) / 2.0);
    crate::pcb::units::ki_round(radius).max(1)
}

fn arc_angle(item: &ItemRef) -> f64 {
    match item {
        ItemRef::PcbShape(s) => s.base.arc_angle().degrees(),
        ItemRef::PcbTextBox(t) => t.shape.arc_angle().degrees(),
        ItemRef::PcbTableCell(c) => c.textbox.shape.arc_angle().degrees(),
        ItemRef::SchShape(s) => s.arc_angle(),
        ItemRef::SchRuleArea(r) => r.polyline.arc_angle(),
        _ => 0.0,
    }
}

pub fn corner_radius_validator(_: &Cx, item: &ItemRef, value: &Value) -> Result<(), PropError> {
    let Value::Int(radius) = value else { return Ok(()) };
    let geo = geo(item);
    let max_radius = (geo.end.x - geo.start.x).min(geo.end.y - geo.start.y) / 2;
    if *radius > max_radius {
        Err(PropError::TooLarge { actual: radius.to_string(), maximum: max_radius.to_string() })
    } else if *radius < 0 {
        Err(PropError::TooSmall { actual: radius.to_string(), minimum: "0".into() })
    } else {
        Ok(())
    }
}

const ENDINGS: [EndingStyle; 5] = [EndingStyle::None, EndingStyle::Arrow, EndingStyle::Circle, EndingStyle::Square, EndingStyle::ArrowOpen];

fn ending_style(item: &ItemRef, at: usize) -> Value {
    let style = match item {
        ItemRef::PcbShape(shape) => shape.base.endings[at].style,
        _ => EndingStyle::None,
    };
    Value::Enum(ENDINGS.iter().position(|&known| known == style).unwrap_or(0) as i32)
}

fn set_ending_style(item: &mut ItemMut, at: usize, value: i32) {
    let ItemMut::PcbShape(shape) = item else { wrong_item() };
    shape.base.endings[at].style = ENDINGS.get(value as usize).copied().unwrap_or(EndingStyle::None);
}

fn moved_endpoint(end: i32, from: i32, to: i32) -> Result<i32, PropError> {
    to.checked_sub(from).and_then(|by| end.checked_add(by)).ok_or_else(|| PropError::Invalid("Moving the circle would exceed the coordinate range.".into()))
}

pub fn accessor(name: &str) -> Option<Accessor> {
    macro_rules! get {
        ($g:ident => $e:expr) => {
            |_, i| {
                let $g = geo(i);
                Ok($e)
            }
        };
    }
    match name {
        "Shape" => read_only(get!(g => Value::Enum(g.kind.value()))),
        "Start X" => read_write(get!(g => Value::Int(g.start.x)), |_, i, v| {
            geo_mut(i).start.x = int(v);
            Ok(())
        }),
        "Start Y" => read_write(get!(g => Value::Int(g.start.y)), |_, i, v| {
            geo_mut(i).start.y = int(v);
            Ok(())
        }),
        "Center X" => read_write(get!(g => Value::Int(g.start.x)), |_, i, v| {
            let g = geo_mut(i);
            let x = int(v);
            g.end.x = moved_endpoint(g.end.x, g.start.x, x)?;
            g.start.x = x;
            Ok(())
        }),
        "Center Y" => read_write(get!(g => Value::Int(g.start.y)), |_, i, v| {
            let g = geo_mut(i);
            let y = int(v);
            g.end.y = moved_endpoint(g.end.y, g.start.y, y)?;
            g.start.y = y;
            Ok(())
        }),
        "Radius" => read_write(get!(g => Value::Int(radius(&g))), |_, i, v| {
            let g = geo_mut(i);
            *g.end = V2 { x: g.start.x + int(v), y: g.start.y };
            Ok(())
        }),
        "End X" => read_write(get!(g => Value::Int(g.end.x)), |_, i, v| {
            geo_mut(i).end.x = int(v);
            Ok(())
        }),
        "End Y" => read_write(get!(g => Value::Int(g.end.y)), |_, i, v| {
            geo_mut(i).end.y = int(v);
            Ok(())
        }),
        "Width" => read_write(get!(g => Value::Int(g.end.x - g.start.x)), |_, i, v| {
            let g = geo_mut(i);
            g.end.x = g.start.x + int(v);
            Ok(())
        }),
        "Height" => read_write(get!(g => Value::Int(g.end.y - g.start.y)), |_, i, v| {
            let g = geo_mut(i);
            g.end.y = g.start.y + int(v);
            Ok(())
        }),
        "Corner Radius" => read_write(get!(g => Value::Int(g.corner_radius)), |_, i, v| {
            geo_mut(i).set_corner_radius(int(v));
            Ok(())
        }),
        "Major Radius" => read_write(get!(g => Value::Int(g.ellipse.major)), |_, i, v| {
            let value = int(v);
            geo_mut(i).set_ellipse(|ellipse| ellipse.major = value);
            Ok(())
        }),
        "Minor Radius" => read_write(get!(g => Value::Int(g.ellipse.minor)), |_, i, v| {
            let value = int(v);
            geo_mut(i).set_ellipse(|ellipse| ellipse.minor = value);
            Ok(())
        }),
        "Ellipse Rotation" => read_write(get!(g => Value::Angle(g.ellipse.rotation)), |_, i, v| {
            let value = double(v);
            geo_mut(i).set_ellipse(|ellipse| ellipse.rotation = value);
            Ok(())
        }),
        "Arc Start Angle" => read_write(get!(g => Value::Angle(g.ellipse.start)), |_, i, v| {
            let value = double(v);
            geo_mut(i).set_ellipse(|ellipse| ellipse.start = value);
            Ok(())
        }),
        "Arc End Angle" => read_write(get!(g => Value::Angle(g.ellipse.end)), |_, i, v| {
            let value = double(v);
            geo_mut(i).set_ellipse(|ellipse| ellipse.end = value);
            Ok(())
        }),
        "Line Width" => read_write(get!(g => Value::Int(g.width)), |_, i, v| {
            geo_mut(i).set_width(int(v));
            Ok(())
        }),
        "Line Style" => read_write(get!(g => Value::Enum(g.style)), |_, i, v| {
            geo_mut(i).set_style(int(v));
            Ok(())
        }),
        "Line Color" => read_write(get!(g => Value::Color(g.color)), |_, i, v| {
            let Value::Color(color) = v else { wrong_item() };
            geo_mut(i).set_color(color);
            Ok(())
        }),
        "Start Shape" => read_write(|_, i| Ok(ending_style(i, 0)), |_, i, v| {
            set_ending_style(i, 0, int(v));
            Ok(())
        }),
        "End Shape" => read_write(|_, i| Ok(ending_style(i, 1)), |_, i, v| {
            set_ending_style(i, 1, int(v));
            Ok(())
        }),
        "Angle" => read_write(|_, i| Ok(Value::Angle(arc_angle(i))), |_, i, v| {
            geo_mut(i).set_arc_angle(double(v));
            Ok(())
        }),
        "Fill" => read_write(get!(g => Value::Enum(g.fill)), |cx, i, v| {
            geo_mut(i).set_fill(int(v), cx.in_symbol);
            Ok(())
        }),
        "Fill Color" => read_write(get!(g => Value::Color(g.fill_color)), |_, i, v| {
            let Value::Color(color) = v else { wrong_item() };
            geo_mut(i).set_fill_color(color);
            Ok(())
        }),
        _ => None,
    }
}
