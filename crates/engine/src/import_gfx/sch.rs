// Port of KiCad 10.0.8 eeschema/import_gfx/graphics_importer_sch.cpp and eeschema/import_gfx/graphics_importer_lib_symbol.cpp
// (MapCoordinate, MapLineWidth, MapStrokeParams and the Add functions of both importers).

use crate::geom::eda_angle::EdaAngle;
use crate::geom::seg::Seg;
use crate::geom::trigo::{calc_arc_center_angle, rotate_point_d_around};
use crate::geom::util::ki_round;
use crate::geom::vector2d::{V2, V2D};
use crate::kiid::Kiid;
use crate::sch::bounding_box::bezier_points;
use crate::sch::common::{Color, Fill, FillType, HAlign, Stroke, VAlign};
use crate::sch::format::IU_PER_MM;
use crate::sch::items::Line;
use crate::sch::shape::{Shape, ShapeKind};
use crate::sch::text::Text;

use super::buffer::ImportedStroke;
use super::importer::GraphicsImporter;

const ARC_LOW_DEF_MM: f64 = 0.02;

pub enum SchGraphic {
    Line(Line),
    Shape(Shape),
    Text(Text),
}

pub struct SchImporter {
    pub lib_symbol_unit: Option<i32>,
    pub scale: V2D,
    pub import_offset_mm: V2D,
    pub millimeter_to_iu: f64,
    pub line_width_mm: f64,
    pub items: Vec<SchGraphic>,
    pub messages: Vec<String>,
}

impl SchImporter {
    pub fn new(lib_symbol_unit: Option<i32>) -> SchImporter {
        SchImporter {
            lib_symbol_unit,
            scale: V2D::new(1.0, 1.0),
            import_offset_mm: V2D::new(0.0, 0.0),
            millimeter_to_iu: IU_PER_MM,
            line_width_mm: 1.0,
            items: Vec::new(),
            messages: Vec::new(),
        }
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
        let scale = (factor.x.abs() + factor.y.abs()) * 0.5;
        if line_width <= 0.0 {
            return (self.line_width_mm * scale) as i32;
        }
        (line_width * scale) as i32
    }

    fn map_stroke_params(&self, stroke: ImportedStroke) -> Stroke {
        let width = if stroke.width == -1.0 { -1 } else { self.map_line_width(stroke.width) };
        Stroke { width, style: stroke.style, color: stroke.color }
    }

    fn new_shape(&self, kind: ShapeKind) -> Shape {
        let mut shape = Shape::new(kind, Kiid::random());
        shape.unit = self.lib_symbol_unit.unwrap_or(0);
        shape
    }

    fn fill_shape(shape: &mut Shape, filled: bool, fill_color: Color) {
        shape.fill = Fill { kind: if filled { FillType::Outline } else { FillType::None }, color: fill_color };
    }
}

impl GraphicsImporter for SchImporter {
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
        let (pt0, pt1) = (self.map_coordinate(start), self.map_coordinate(end));
        if pt0 == pt1 {
            return;
        }
        let stroke = self.map_stroke_params(stroke);
        if self.lib_symbol_unit.is_some() {
            let mut line = self.new_shape(ShapeKind::Poly);
            line.stroke = stroke;
            line.points = vec![pt0, pt1];
            self.items.push(SchGraphic::Shape(line));
        } else {
            self.items.push(SchGraphic::Line(Line { endings: Default::default(), layer: crate::sch::items::LineLayer::Notes, start: pt0, end: pt1, stroke, uuid: Kiid::random() }));
        }
    }

    fn add_circle(&mut self, center: V2D, radius: f64, stroke: ImportedStroke, filled: bool, fill_color: Color) {
        let mut circle = self.new_shape(ShapeKind::Circle);
        Self::fill_shape(&mut circle, filled, fill_color);
        circle.stroke = self.map_stroke_params(stroke);
        circle.start = self.map_coordinate(center);
        circle.end = self.map_coordinate(V2D::new(center.x + radius, center.y));
        self.items.push(SchGraphic::Shape(circle));
    }

    fn add_arc(&mut self, center: V2D, start: V2D, angle: EdaAngle, stroke: ImportedStroke) {
        let mut arc = self.new_shape(ShapeKind::Arc);
        let mut end = start;
        let mut mid = start;
        rotate_point_d_around(&mut end, center, -angle);
        rotate_point_d_around(&mut mid, center, -angle / 2.0);
        arc.set_arc_geometry(self.map_coordinate(start), self.map_coordinate(mid), self.map_coordinate(end));
        let arc_center = calc_arc_center_angle(V2D::new(f64::from(arc.start.x), f64::from(arc.start.y)), V2D::new(f64::from(arc.end.x), f64::from(arc.end.y)), angle);
        let radius = (arc_center - V2D::new(f64::from(arc.start.x), f64::from(arc.start.y))).euclidean_norm();
        if radius >= f64::from(i32::MAX) / 2.0 {
            self.add_line(start, end, stroke);
            return;
        }
        arc.stroke = self.map_stroke_params(stroke);
        self.items.push(SchGraphic::Shape(arc));
    }

    fn add_text(&mut self, origin: V2D, text: &str, height: f64, width: f64, thickness: f64, orientation: f64, h_justify: HAlign, v_justify: VAlign) {
        let mut item = Text::new(Kiid::random());
        item.unit = self.lib_symbol_unit.unwrap_or(0);
        item.text.thickness = self.map_line_width(thickness);
        item.text.pos = self.map_coordinate(origin);
        item.text.angle = orientation;
        let factor = self.import_scaling_factor();
        item.text.size = V2D::new(width * factor.x, height * factor.y).to_v2();
        item.text.v_align = v_justify;
        item.text.h_align = h_justify;
        item.text.text = text.to_string();
        self.items.push(SchGraphic::Text(item));
    }

    fn add_polygon(&mut self, vertices: &[V2D], stroke: ImportedStroke, filled: bool, fill_color: Color) {
        let mut points: Vec<V2> = vertices.iter().map(|&vertex| self.map_coordinate(vertex)).collect();
        points.dedup();
        let Some(&first) = points.first() else { return };
        let mut polygon = self.new_shape(ShapeKind::Poly);
        let specified = fill_color != Color::UNSPECIFIED;
        polygon.fill = Fill { kind: if !filled { FillType::None } else if specified { FillType::Color } else { FillType::Outline }, color: fill_color };
        points.push(first);
        polygon.points = points;
        polygon.stroke = self.map_stroke_params(stroke);
        if self.lib_symbol_unit.is_some() && polygon.points.len() <= 2 {
            return;
        }
        self.items.push(SchGraphic::Shape(polygon));
    }

    fn add_spline(&mut self, start: V2D, control1: V2D, control2: V2D, end: V2D, stroke: ImportedStroke) {
        let mut spline = self.new_shape(ShapeKind::Bezier);
        spline.stroke = self.map_stroke_params(stroke);
        spline.start = self.map_coordinate(start);
        spline.bezier_c1 = self.map_coordinate(control1);
        spline.bezier_c2 = self.map_coordinate(control2);
        spline.end = self.map_coordinate(end);
        let accuracy = if self.lib_symbol_unit.is_some() { ki_round(ARC_LOW_DEF_MM * IU_PER_MM) } else { (stroke.width / 2.0) as i32 };
        if self.lib_symbol_unit.is_some() {
            if bezier_points(&spline, accuracy).len() <= 2 {
                self.add_line(start, end, stroke);
                return;
            }
            self.items.push(SchGraphic::Shape(spline));
            return;
        }
        let s_e = Seg::new(spline.start, spline.end);
        let s_c1 = Seg::new(spline.start, spline.bezier_c1);
        let e_c2 = Seg::new(spline.end, spline.bezier_c2);
        let degenerate = (s_e.approx_collinear(&s_c1, 1) && s_e.approx_collinear(&e_c2, 1)) || bezier_points(&spline, accuracy).len() <= 2;
        if degenerate {
            const MIN_SEG_LEN_ACCEPTABLE_NM: i32 = 20;
            if s_e.length() >= MIN_SEG_LEN_ACCEPTABLE_NM {
                self.add_line(start, end, stroke);
            }
            return;
        }
        self.items.push(SchGraphic::Shape(spline));
    }
}
