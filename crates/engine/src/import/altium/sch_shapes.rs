// Port of KiCad 10.0.8 eeschema/sch_io/altium/sch_io_altium.cpp: ParseBezier, ParsePolyline, ParsePolygon,
// ParseRoundRectangle, ParseArc, ParsePieChart, ParseEllipse, ParseCircle, ParseLine, ParseRectangle, ParseSignalHarness.

use crate::geom::eda_angle::{EdaAngle, ANGLE_360};
use crate::geom::util::ki_round;
use crate::geom::{V2, V2D};
use crate::kiid::Kiid;
use crate::font::bezier::{cubic_poly, quad_poly};
use crate::sch::common::{FillType, LineStyle, Stroke};
use crate::sch::items::{Line, LineLayer};
use crate::sch::lib_symbol::{LibItem, LibSymbol};
use crate::sch::screen::SchItem;
use crate::sch::shape::{Shape, ShapeKind};

use super::parser_sch::{
    AschArc, AschBezier, AschEllipse, AschLine, AschPolygon, AschPolyline, AschRectangle, AschRoundRectangle, AschSignalHarness,
    record,
};
use super::props_utils::Props;
use super::sch_helpers::{
    color_of, ellipse_to_beziers, get_color_from_int, get_plot_dash_type, set_lib_shape_fill_and_color, set_lib_shape_line,
    set_sch_shape_fill_and_color, set_sch_shape_line,
};
use super::sch_loader::{LibTarget, SchLoader, Sev};

fn solid(width: i32) -> Stroke {
    Stroke::new(width, LineStyle::Solid)
}

const BEZIER_MAX_ERROR: f64 = 10.0;

fn note_line(start: V2, end: V2, stroke: Stroke) -> SchItem {
    SchItem::Line(Line { endings: Default::default(), layer: LineLayer::Notes, start, end, stroke, uuid: Kiid::random() })
}

fn poly(points: Vec<V2>) -> Shape {
    let mut shape = Shape::new(ShapeKind::Poly, Kiid::random());
    shape.points = points;
    shape
}

fn circle(center: V2, radius: i32) -> Shape {
    let mut shape = Shape::new(ShapeKind::Circle, Kiid::random());
    shape.start = center;
    shape.end = V2::new(center.x + radius, center.y);
    shape
}

fn bezier(points: [V2; 4]) -> Shape {
    let mut shape = Shape::new(ShapeKind::Bezier, Kiid::random());
    shape.start = points[0];
    shape.bezier_c1 = points[1];
    shape.bezier_c2 = points[2];
    shape.end = points[3];
    shape
}

fn rectangle(start: V2, end: V2) -> Shape {
    let mut shape = Shape::new(ShapeKind::Rectangle, Kiid::random());
    shape.start = start;
    shape.end = end;
    shape
}

fn normalize_rectangle(shape: &mut Shape) {
    if shape.start.x > shape.end.x {
        std::mem::swap(&mut shape.start.x, &mut shape.end.x);
    }
    if shape.start.y > shape.end.y {
        std::mem::swap(&mut shape.start.y, &mut shape.end.y);
    }
}

fn arc_offsets(arc: &AschArc) -> (V2, V2) {
    let radius = f64::from(arc.radius);
    let start_angle = EdaAngle::degrees(arc.end_angle);
    let end_angle = EdaAngle::degrees(arc.start_angle);
    (
        V2::new(ki_round(radius * start_angle.cos()), ki_round(-(radius * start_angle.sin()))),
        V2::new(ki_round(radius * end_angle.cos()), ki_round(-(radius * end_angle.sin()))),
    )
}

fn is_full_circle(arc: &AschArc) -> bool {
    arc.start_angle == 0.0 && (arc.end_angle == 0.0 || arc.end_angle == 360.0)
}

impl SchLoader<'_> {
    fn on_sheet(&self, symbols: &[LibSymbol], ownerindex: i32) -> bool {
        symbols.is_empty() && self.should_put_item_on_sheet(ownerindex)
    }

    fn shape_target(&mut self, symbols: &[LibSymbol], owner: &super::parser_sch::AschOwner, what: &str) -> Option<LibTarget> {
        let target = self.resolve_lib_target(symbols, owner, what)?;
        if symbols.is_empty() && !self.is_component_part_visible(owner) {
            return None;
        }
        Some(target)
    }

    fn add_lib_shape(&mut self, symbols: &mut [LibSymbol], target: &LibTarget, ownerpartid: i32, mut shape: Shape) {
        shape.unit = ownerpartid.max(0);
        self.lib_mut(symbols, target).items.push(LibItem::Shape(shape));
    }

    pub fn parse_bezier(&mut self, props: &Props, symbols: &mut [LibSymbol]) {
        let elem = AschBezier::new(props);
        let count = elem.points.len();
        if count < 2 {
            self.message(format!("Bezier has {count} control points. At least 2 are expected."), Sev::Warning);
            return;
        }
        let width = elem.border.line_width;
        if self.on_sheet(symbols, elem.owner.ownerindex) {
            let offset = self.sheet_offset;
            let mut rest = elem.points.as_slice();
            while let &[start, next, ref more @ ..] = rest {
                let polygon = match *more {
                    [] => vec![start, next],
                    [end] => quad_poly([start, next, end].map(V2D::from), BEZIER_MAX_ERROR).into_iter().map(V2D::round).collect(),
                    [control2, end, ..] => cubic_poly([start, next, control2, end].map(V2D::from), BEZIER_MAX_ERROR).into_iter().map(V2D::round).collect(),
                };
                for &[from, to] in polygon.array_windows() {
                    self.append(note_line(from + offset, to + offset, solid(width)));
                }
                rest = more.get(1..).unwrap_or_default();
            }
            return;
        }

        let Some(target) = self.shape_target(symbols, &elem.owner, "Bezier") else { return };
        let mut rest = elem.points.as_slice();
        while let &[start, next, ref more @ ..] = rest {
            let mut shape = if let &[control2, end, ..] = more {
                bezier([start, next, control2, end].map(|point| self.lib_position(&target, point)))
            } else {
                poly([start, next].map(|point| self.lib_position(&target, point)).to_vec())
            };
            shape.stroke = solid(width);
            self.add_lib_shape(symbols, &target, elem.owner.ownerpartid, shape);
            rest = more.get(1..).unwrap_or_default();
        }
    }

    pub fn parse_polyline(&mut self, props: &Props, symbols: &mut [LibSymbol]) {
        let elem = AschPolyline::new(props);
        if elem.points.len() < 2 {
            return;
        }
        if self.on_sheet(symbols, elem.owner.ownerindex) {
            let offset = self.sheet_offset;
            for pair in elem.points.windows(2) {
                let stroke = Stroke {
                    width: elem.border.line_width,
                    style: get_plot_dash_type(elem.line_style),
                    color: color_of(get_color_from_int(elem.border.color)),
                };
                self.append(note_line(pair[0] + offset, pair[1] + offset, stroke));
            }
            return;
        }

        let Some(target) = self.shape_target(symbols, &elem.owner, "Polyline") else { return };
        let mut line = poly(elem.points.iter().map(|&point| self.lib_position(&target, point)).collect());
        set_lib_shape_line(&elem.border, &mut line, record::POLYLINE);
        line.stroke.style = get_plot_dash_type(elem.line_style);
        self.add_lib_shape(symbols, &target, elem.owner.ownerpartid, line);
    }

    pub fn parse_polygon(&mut self, props: &Props, symbols: &mut [LibSymbol]) {
        let elem = AschPolygon::new(props);
        let Some(&first) = elem.points.first() else { return };
        if self.on_sheet(symbols, elem.owner.ownerindex) {
            let offset = self.sheet_offset;
            let mut shape = poly(elem.points.iter().map(|&point| point + offset).collect());
            shape.points.push(first + offset);
            set_sch_shape_line(&elem.border, &mut shape);
            set_sch_shape_fill_and_color(&elem.fill, &mut shape);
            self.append(SchItem::Shape(shape));
            return;
        }

        let Some(target) = self.shape_target(symbols, &elem.owner, "Polygon") else { return };
        let mut points: Vec<V2> = elem.points.iter().map(|&point| self.lib_position(&target, point)).collect();
        points.push(self.lib_position(&target, first));
        let mut line = poly(points);
        set_lib_shape_line(&elem.border, &mut line, record::POLYGON);
        set_lib_shape_fill_and_color(&elem.fill, &mut line, record::POLYGON, elem.border.color);
        if line.fill.color == line.stroke.color && line.fill.kind != FillType::None {
            line.stroke.width = -1;
        }
        self.add_lib_shape(symbols, &target, elem.owner.ownerpartid, line);
    }

    pub fn parse_round_rectangle(&mut self, props: &Props, symbols: &mut [LibSymbol]) {
        let elem = AschRoundRectangle::new(props);
        if self.on_sheet(symbols, elem.owner.ownerindex) {
            let offset = self.sheet_offset;
            let mut rect = rectangle(elem.top_right + offset, elem.bottom_left + offset);
            set_sch_shape_line(&elem.border, &mut rect);
            set_sch_shape_fill_and_color(&elem.fill, &mut rect);
            self.append(SchItem::Shape(rect));
            return;
        }

        let Some(target) = self.shape_target(symbols, &elem.owner, "Rounded rectangle") else { return };
        let width = (elem.top_right.x - elem.bottom_left.x).abs();
        let height = (elem.top_right.y - elem.bottom_left.y).abs();
        let mut shape = if elem.corner_radius.x.abs() >= width / 2 && elem.corner_radius.y.abs() >= height / 2 {
            let sum = elem.top_right + elem.bottom_left;
            let center = self.lib_position(&target, V2::new(sum.x / 2, sum.y / 2));
            circle(center, (width / 2).min(height / 2))
        } else {
            let mut rect = rectangle(self.lib_position(&target, elem.top_right), self.lib_position(&target, elem.bottom_left));
            normalize_rectangle(&mut rect);
            rect
        };
        set_lib_shape_line(&elem.border, &mut shape, record::ROUND_RECTANGLE);
        set_lib_shape_fill_and_color(&elem.fill, &mut shape, record::ROUND_RECTANGLE, elem.border.color);
        self.add_lib_shape(symbols, &target, elem.owner.ownerpartid, shape);
    }

    pub fn parse_arc(&mut self, props: &Props, symbols: &mut [LibSymbol]) {
        let elem = AschArc::new(props);
        let (start_offset, end_offset) = arc_offsets(&elem);
        if self.on_sheet(symbols, elem.owner.ownerindex) {
            let offset = self.sheet_offset;
            let mut shape = if is_full_circle(&elem) {
                circle(elem.center + offset, elem.radius)
            } else {
                let mut arc = Shape::new(ShapeKind::Arc, Kiid::random());
                arc.arc_center = elem.center + offset;
                arc.start = elem.center + start_offset + offset;
                arc.end = elem.center + end_offset + offset;
                arc
            };
            set_sch_shape_line(&elem.border, &mut shape);
            set_sch_shape_fill_and_color(&elem.fill, &mut shape);
            self.append(SchItem::Shape(shape));
            return;
        }

        let Some(target) = self.shape_target(symbols, &elem.owner, "Arc") else { return };
        let mut shape = if is_full_circle(&elem) {
            circle(self.lib_position(&target, elem.center), elem.radius)
        } else {
            let mut center = elem.center;
            let (mut start, mut end) = (start_offset, end_offset);
            if target.owner.is_some() {
                center = self.lib_position(&target, elem.center);
                start = self.lib_position(&target, elem.center + start_offset) - center;
                end = self.lib_position(&target, elem.center + end_offset) - center;
            }
            let mut arc = Shape::new(ShapeKind::Arc, Kiid::random());
            arc.arc_center = center;
            arc.start = center + start;
            arc.end = center + end;
            arc
        };
        set_lib_shape_line(&elem.border, &mut shape, record::ARC);
        set_lib_shape_fill_and_color(&elem.fill, &mut shape, record::ARC, elem.border.color);
        self.add_lib_shape(symbols, &target, elem.owner.ownerpartid, shape);
    }

    pub fn parse_elliptical_arc(&mut self, props: &Props, symbols: &mut [LibSymbol]) {
        let elem = AschArc::new(props);
        if elem.radius == elem.secondary_radius && is_full_circle(&elem) {
            self.parse_circle(props, symbols);
            return;
        }
        let (start, end) = (EdaAngle::degrees(elem.start_angle), EdaAngle::degrees(elem.end_angle));
        if self.on_sheet(symbols, elem.owner.ownerindex) {
            let beziers = ellipse_to_beziers(elem.center + self.sheet_offset, elem.radius, elem.secondary_radius, start, end);
            for control in beziers {
                let mut shape = bezier(control);
                shape.stroke = solid(elem.border.line_width);
                self.append(SchItem::Shape(shape));
            }
            return;
        }

        let Some(target) = self.shape_target(symbols, &elem.owner, "Elliptical Arc") else { return };
        let beziers = ellipse_to_beziers(elem.center, elem.radius, elem.secondary_radius, start, end);
        for control in beziers {
            let mut shape = bezier(control.map(|point| self.lib_position(&target, point)));
            set_lib_shape_line(&elem.border, &mut shape, record::ELLIPTICAL_ARC);
            self.add_lib_shape(symbols, &target, elem.owner.ownerpartid, shape);
        }
    }

    pub fn parse_pie_chart(&mut self, props: &Props, symbols: &mut [LibSymbol]) {
        self.parse_arc(props, symbols);
        let elem = AschArc::new(props);
        let (start_offset, end_offset) = arc_offsets(&elem);
        let center = elem.center;
        if self.on_sheet(symbols, elem.owner.ownerindex) {
            let offset = self.sheet_offset;
            let width = elem.border.line_width;
            self.append(note_line(center + offset, center + start_offset + offset, solid(width)));
            self.append(note_line(center + offset, center + end_offset + offset, solid(width)));
            return;
        }

        let Some(target) = self.shape_target(symbols, &elem.owner, "Piechart") else { return };
        let points = vec![
            self.lib_position(&target, center + start_offset),
            self.lib_position(&target, center),
            self.lib_position(&target, center + end_offset),
        ];
        let mut line = poly(points);
        set_lib_shape_line(&elem.border, &mut line, record::LINE);
        self.add_lib_shape(symbols, &target, elem.owner.ownerpartid, line);
    }

    pub fn parse_ellipse(&mut self, props: &Props, symbols: &mut [LibSymbol]) {
        let elem = AschEllipse::new(props);
        if f64::from(elem.radius) == elem.secondary_radius {
            self.parse_circle(props, symbols);
            return;
        }
        let secondary = ki_round(elem.secondary_radius);
        if self.on_sheet(symbols, elem.owner.ownerindex) {
            let mut fill_color = get_color_from_int(elem.fill.area_color);
            if elem.fill.is_transparent {
                fill_color = fill_color.with_alpha(0.5);
            }
            let fill_kind = if elem.fill.is_solid { FillType::Color } else { FillType::None };
            let beziers = ellipse_to_beziers(elem.center + self.sheet_offset, elem.radius, secondary, EdaAngle::degrees(0.0), ANGLE_360);
            let mut poly_points = Vec::new();
            for control in beziers {
                let mut shape = bezier(control);
                shape.stroke = solid(elem.border.line_width);
                shape.fill.color = color_of(fill_color.clone());
                shape.fill.kind = fill_kind;
                poly_points.push(control[0]);
                self.append(SchItem::Shape(shape));
            }
            if fill_kind != FillType::None {
                let mut points = poly_points.clone();
                points.extend(poly_points.first());
                let mut shape = poly(points);
                shape.fill.color = color_of(fill_color);
                shape.fill.kind = fill_kind;
                shape.stroke.width = -1;
                self.append(SchItem::Shape(shape));
            }
            return;
        }

        let Some(target) = self.resolve_lib_target(symbols, &elem.owner, "Ellipse") else { return };
        let beziers = ellipse_to_beziers(elem.center, elem.radius, secondary, EdaAngle::degrees(0.0), ANGLE_360);
        let mut poly_points = Vec::new();
        for control in beziers {
            let mut shape = bezier(control.map(|point| self.lib_position(&target, point)));
            set_lib_shape_line(&elem.border, &mut shape, record::ELLIPSE);
            set_lib_shape_fill_and_color(&elem.fill, &mut shape, record::ELLIPSE, elem.border.color);
            poly_points.push(shape.start);
            self.add_lib_shape(symbols, &target, elem.owner.ownerpartid, shape);
        }
        if elem.fill.is_solid {
            let mut points = poly_points.clone();
            points.extend(poly_points.first());
            let mut line = poly(points);
            line.stroke.width = -1;
            set_lib_shape_fill_and_color(&elem.fill, &mut line, record::ELLIPSE, elem.border.color);
            self.add_lib_shape(symbols, &target, elem.owner.ownerpartid, line);
        }
    }

    pub fn parse_circle(&mut self, props: &Props, symbols: &mut [LibSymbol]) {
        let elem = AschEllipse::new(props);
        if self.on_sheet(symbols, elem.owner.ownerindex) {
            let mut shape = circle(elem.center + self.sheet_offset, elem.radius);
            shape.stroke = solid(1);
            shape.fill.color = color_of(get_color_from_int(elem.fill.area_color));
            shape.fill.kind = if elem.fill.is_solid { FillType::Color } else { FillType::None };
            self.append(SchItem::Shape(shape));
            return;
        }

        let Some(target) = self.resolve_lib_target(symbols, &elem.owner, "Ellipse") else { return };
        let mut shape = circle(self.lib_position(&target, elem.center), elem.radius);
        set_lib_shape_line(&elem.border, &mut shape, record::ELLIPSE);
        set_lib_shape_fill_and_color(&elem.fill, &mut shape, record::ELLIPSE, elem.border.color);
        self.add_lib_shape(symbols, &target, elem.owner.ownerpartid, shape);
    }

    pub fn parse_line(&mut self, props: &Props, symbols: &mut [LibSymbol]) {
        let elem = AschLine::new(props);
        if self.on_sheet(symbols, elem.owner.ownerindex) {
            let offset = self.sheet_offset;
            let stroke = Stroke {
                width: elem.border.line_width,
                style: get_plot_dash_type(elem.line_style),
                color: color_of(get_color_from_int(elem.border.color)),
            };
            self.append(note_line(elem.point1 + offset, elem.point2 + offset, stroke));
            return;
        }

        let Some(target) = self.shape_target(symbols, &elem.owner, "Line") else { return };
        let points = vec![self.lib_position(&target, elem.point1), self.lib_position(&target, elem.point2)];
        let mut line = poly(points);
        set_lib_shape_line(&elem.border, &mut line, record::LINE);
        line.stroke.style = get_plot_dash_type(elem.line_style);
        self.add_lib_shape(symbols, &target, elem.owner.ownerpartid, line);
    }

    pub fn parse_rectangle(&mut self, props: &Props, symbols: &mut [LibSymbol]) {
        let elem = AschRectangle::new(props);
        let top_right = elem.top_right + self.sheet_offset;
        let bottom_left = elem.bottom_left + self.sheet_offset;
        if self.on_sheet(symbols, elem.owner.ownerindex) {
            let mut rect = rectangle(top_right, bottom_left);
            set_sch_shape_line(&elem.border, &mut rect);
            set_sch_shape_fill_and_color(&elem.fill, &mut rect);
            self.append(SchItem::Shape(rect));
            return;
        }

        let Some(target) = self.shape_target(symbols, &elem.owner, "Rectangle") else { return };
        let (start, end) = match target.owner {
            None => (top_right, bottom_left),
            Some(owner) => (self.relative_position(top_right, owner), self.relative_position(bottom_left, owner)),
        };
        let mut rect = rectangle(start, end);
        set_lib_shape_line(&elem.border, &mut rect, record::RECTANGLE);
        set_lib_shape_fill_and_color(&elem.fill, &mut rect, record::RECTANGLE, elem.border.color);
        self.add_lib_shape(symbols, &target, elem.owner.ownerpartid, rect);
    }

    pub fn parse_signal_harness(&mut self, props: &Props) {
        let elem = AschSignalHarness::new(props);
        if !self.should_put_item_on_sheet(elem.owner.ownerindex) {
            self.message("Signal harness, belonging to the part is not currently supported.", Sev::Debug);
            return;
        }
        let offset = self.sheet_offset;
        for pair in elem.points.windows(2) {
            let stroke = Stroke { width: elem.line_width, style: LineStyle::Solid, color: color_of(get_color_from_int(elem.color)) };
            self.append(SchItem::Line(Line { endings: Default::default(),
                layer: LineLayer::Bus,
                start: pair[0] + offset,
                end: pair[1] + offset,
                stroke,
                uuid: Kiid::random(),
            }));
        }
    }
}
