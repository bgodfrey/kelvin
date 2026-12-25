// Port of KiCad 10.0.8 pcbnew/import_gfx/graphics_importer_pcbnew.cpp (MapCoordinate, MapLineWidth, MapStrokeParams,
// AddPolygon, AddSpline) and common/import_gfx/graphics_importer.cpp (the importer state, setupSplineOrLine).

use crate::geom::eda_angle::EdaAngle;
use crate::geom::seg::Seg;
use crate::geom::trigo::rotate_point_d_around;
use crate::geom::shape::ARC_HIGH_DEF;
use crate::geom::util::ki_round;
use crate::geom::vector2d::{V2, V2D};
use crate::pcb::item::Drawing;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::polyline::LineChain;
use crate::pcb::text::{HAlign, Text, VAlign};
use crate::pcb::shape::{FillType, Shape, ShapeType, Stroke, StrokeColor};
use crate::pcb::units::mm_to_iu;
use crate::sch::common::Color;

use super::buffer::ImportedStroke;
use super::importer::GraphicsImporter;

pub struct PcbImporter {
    pub layer: PcbLayerId,
    pub scale: V2D,
    pub import_offset_mm: V2D,
    pub millimeter_to_iu: f64,
    pub line_width_mm: f64,
    pub items: Vec<Drawing>,
    pub messages: Vec<String>,
}

impl PcbImporter {
    pub fn new(layer: PcbLayerId) -> PcbImporter {
        PcbImporter {
            layer,
            scale: V2D::new(1.0, 1.0),
            import_offset_mm: V2D::new(0.0, 0.0),
            millimeter_to_iu: f64::from(mm_to_iu(1.0)),
            line_width_mm: 1.0,
            items: Vec::new(),
            messages: Vec::new(),
        }
    }

    pub fn shapes(&self) -> Vec<&Shape> {
        self.items.iter().filter_map(|item| if let Drawing::Shape(shape) = item { Some(shape) } else { None }).collect()
    }

    fn import_scaling_factor(&self) -> V2D {
        self.scale * self.millimeter_to_iu
    }

    fn map_coordinate(&self, coordinate: V2D) -> V2 {
        let mut coord = V2D::new(coordinate.x * self.scale.x, coordinate.y * self.scale.y);
        coord += self.import_offset_mm;
        coord = coord * self.millimeter_to_iu;
        V2::new(ki_round(coord.x), ki_round(coord.y))
    }

    fn map_line_width(&self, line_width: f64) -> i32 {
        let factor = self.import_scaling_factor();
        let scale = (factor.x + factor.y) * 0.5;
        if line_width <= 0.0 {
            return (self.line_width_mm * scale) as i32;
        }
        (line_width * scale) as i32
    }

    fn map_stroke_params(&self, stroke: ImportedStroke) -> Stroke {
        let width = if stroke.width == -1.0 { 0 } else { self.map_line_width(stroke.width) };
        Stroke { width, style: stroke.style, color: stroke_color(stroke.color) }
    }
}

impl GraphicsImporter for PcbImporter {
    fn scale(&self) -> V2D {
        self.scale
    }

    fn set_scale(&mut self, scale: V2D) {
        self.scale = scale;
    }

    fn import_offset_mm(&self) -> V2D {
        self.import_offset_mm
    }

    fn set_import_offset_mm(&mut self, offset: V2D) {
        self.import_offset_mm = offset;
    }

    fn millimeter_to_iu(&self) -> f64 {
        self.millimeter_to_iu
    }

    fn line_width_mm(&self) -> f64 {
        self.line_width_mm
    }

    fn report_msg(&mut self, message: String) {
        self.messages.push(message);
    }

    fn add_line(&mut self, start: V2D, end: V2D, stroke: ImportedStroke) {
        let mut line = Shape::new(ShapeType::Segment);
        line.set_layer(self.layer);
        line.base.stroke = self.map_stroke_params(stroke);
        line.base.start = self.map_coordinate(start);
        line.base.end = self.map_coordinate(end);
        if line.base.start == line.base.end {
            return;
        }
        self.items.push(Drawing::Shape(line));
    }

    fn add_circle(&mut self, center: V2D, radius: f64, stroke: ImportedStroke, filled: bool, _fill_color: Color) {
        let mut circle = Shape::new(ShapeType::Circle);
        if filled {
            circle.base.fill = FillType::FilledShape;
        }
        circle.set_layer(self.layer);
        circle.base.stroke = self.map_stroke_params(stroke);
        circle.base.start = self.map_coordinate(center);
        circle.base.end = self.map_coordinate(V2D::new(center.x + radius, center.y));
        self.items.push(Drawing::Shape(circle));
    }

    fn add_arc(&mut self, center: V2D, start: V2D, angle: EdaAngle, stroke: ImportedStroke) {
        let mut end = start;
        let mut mid = start;
        rotate_point_d_around(&mut end, center, -angle);
        rotate_point_d_around(&mut mid, center, -angle / 2.0);
        let mapped_center = self.map_coordinate(center);
        let delta = mapped_center - self.map_coordinate(start);
        let radius = V2D::new(f64::from(delta.x), f64::from(delta.y)).euclidean_norm();
        let max_value = f64::from(i32::MAX) / 2.0;
        if radius >= max_value {
            self.add_line(start, end, stroke);
            return;
        }
        let mut arc = Shape::new(ShapeType::Arc);
        arc.set_layer(self.layer);
        arc.base.set_arc_geometry(self.map_coordinate(start), self.map_coordinate(mid), self.map_coordinate(end));
        arc.base.stroke = self.map_stroke_params(stroke);
        self.items.push(Drawing::Shape(arc));
    }

    #[allow(clippy::too_many_arguments)]
    fn add_text(&mut self, origin: V2D, text: &str, height: f64, width: f64, thickness: f64, orientation: f64, h_justify: HAlign, v_justify: VAlign) {
        let mut item = Text::new_on_board();
        item.layer = self.layer;
        item.base.stroke_width = self.map_line_width(thickness);
        item.base.pos = self.map_coordinate(origin);
        item.base.set_text_angle(crate::pcb::trigo::EdaAngle(orientation));
        let factor = self.import_scaling_factor();
        item.base.size.x = (width * factor.x) as i32;
        item.base.size.y = (height * factor.y) as i32;
        item.base.v_align = v_justify;
        item.base.h_align = h_justify;
        item.base.text = text.to_string();
        self.items.push(Drawing::Text(Box::new(item)));
    }

    fn add_polygon(&mut self, vertices: &[V2D], stroke: ImportedStroke, filled: bool, _fill_color: Color) {
        let mut chain = crate::geom::shape_line_chain::ShapeLineChain::new();
        for &vertex in vertices {
            chain.append(self.map_coordinate(vertex), false);
        }
        let points = chain.cpoints().to_vec();
        let mut outline = LineChain { shapes: crate::geom::point_shapes::PointShapes::plain(points.len()), points, ..LineChain::default() };
        outline.set_closed(true);
        let mut polygon = Shape::new(ShapeType::Poly);
        if filled {
            polygon.base.fill = FillType::FilledShape;
        }
        polygon.set_layer(self.layer);
        polygon.base.poly = vec![vec![outline]];
        polygon.base.stroke = self.map_stroke_params(stroke);
        if polygon.base.is_poly_shape_valid() {
            self.items.push(Drawing::Shape(polygon));
        }
    }

    fn add_spline(&mut self, start: V2D, control1: V2D, control2: V2D, end: V2D, stroke: ImportedStroke) {
        let mut spline = Shape::new(ShapeType::Segment);
        spline.set_layer(self.layer);
        spline.base.stroke = self.map_stroke_params(stroke);
        spline.base.start = self.map_coordinate(start);
        spline.base.bezier_c1 = self.map_coordinate(control1);
        spline.base.bezier_c2 = self.map_coordinate(control2);
        spline.base.end = self.map_coordinate(end);
        if setup_spline_or_line(&mut spline, ARC_HIGH_DEF) {
            self.items.push(Drawing::Shape(spline));
        }
    }
}

fn stroke_color(color: Color) -> StrokeColor {
    StrokeColor { r: ki_round(color.r * 255.0), g: ki_round(color.g * 255.0), b: ki_round(color.b * 255.0), a: color.a }
}

fn setup_spline_or_line(spline: &mut Shape, accuracy: i32) -> bool {
    let shape = &mut spline.base;
    shape.shape = ShapeType::Bezier;
    let mut degenerate = false;
    let s_e = Seg::new(shape.start, shape.end);
    let s_c1 = Seg::new(shape.start, shape.bezier_c1);
    let e_c2 = Seg::new(shape.end, shape.bezier_c2);
    if s_e.approx_collinear(&s_c1, 1) && s_e.approx_collinear(&e_c2, 1) {
        degenerate = true;
    }
    if !degenerate && shape.bezier_points(accuracy).len() <= 2 {
        degenerate = true;
    }
    if degenerate {
        shape.shape = ShapeType::Segment;
        const MIN_SEG_LEN_ACCEPTABLE_NM: i32 = 20;
        if s_e.length() < MIN_SEG_LEN_ACCEPTABLE_NM {
            return false;
        }
    }
    true
}
