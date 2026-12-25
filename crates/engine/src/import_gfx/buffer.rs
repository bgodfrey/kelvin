// Port of KiCad 10.0.8 common/import_gfx/graphics_importer_buffer.cpp and graphics_importer_buffer.h (the shapes of the
// plugin, PostprocessNestedPolygons, convertPolygon, ImportTo) and common/import_gfx/graphics_importer.h (IMPORTED_STROKE,
// POLY_FILL_RULE).

use crate::geom::box2::Box2D;
use crate::geom::eda_angle::EdaAngle;
use crate::geom::matrix3x3::Matrix3x3D;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::util::ki_round;
use crate::geom::vector2d::{V2, V2D};
use crate::pcb::shape::LineStyle;
use crate::pcb::text::{HAlign, VAlign};
use crate::sch::common::Color;

use super::importer::GraphicsImporter;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImportedStroke {
    pub width: f64,
    pub style: LineStyle,
    pub color: Color,
}

impl ImportedStroke {
    pub fn width(width: f64) -> ImportedStroke {
        ImportedStroke { width, style: LineStyle::Default, color: Color::UNSPECIFIED }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolyFillRule {
    NonZero,
    EvenOdd,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImportedPolygon {
    pub vertices: Vec<V2D>,
    pub stroke: ImportedStroke,
    pub filled: bool,
    pub fill_color: Color,
    pub parent_shape_index: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ImportedShape {
    Line { start: V2D, end: V2D, stroke: ImportedStroke },
    Circle { center: V2D, radius: f64, stroke: ImportedStroke, filled: bool, fill_color: Color },
    Arc { center: V2D, start: V2D, angle: EdaAngle, stroke: ImportedStroke },
    Polygon(ImportedPolygon),
    Text { origin: V2D, text: String, height: f64, width: f64, thickness: f64, orientation: f64, h_justify: HAlign, v_justify: VAlign },
    Spline { start: V2D, control1: V2D, control2: V2D, end: V2D, stroke: ImportedStroke },
}

impl ImportedShape {
    pub fn transform(&mut self, transform: &Matrix3x3D, translation: V2D) {
        let apply = |point: V2D| transform.mul_point(point) + translation;
        match self {
            ImportedShape::Line { start, end, .. } => {
                *start = apply(*start);
                *end = apply(*end);
            }
            ImportedShape::Circle { center, radius, .. } => {
                let new_center = apply(*center);
                let new_radius = transform.mul_point(V2D::new(*radius, 0.0));
                *center = new_center;
                *radius = new_radius.euclidean_norm();
            }
            ImportedShape::Arc { center, start, .. } => {
                *start = apply(*start);
                *center = apply(*center);
            }
            ImportedShape::Polygon(polygon) => {
                for vertex in &mut polygon.vertices {
                    *vertex = apply(*vertex);
                }
            }
            ImportedShape::Text { origin, width, height, .. } => {
                *origin = apply(*origin);
                let size = transform.mul_point(V2D::new(*width, *height));
                *width = size.x;
                *height = size.y;
            }
            ImportedShape::Spline { start, control1, control2, end, .. } => {
                *start = apply(*start);
                *control1 = apply(*control1);
                *control2 = apply(*control2);
                *end = apply(*end);
            }
        }
    }

    fn bounding_box(&self) -> Box2D {
        let mut bounds = Box2D::default();
        match self {
            ImportedShape::Line { start, end, .. } => {
                bounds.merge_point(*start);
                bounds.merge_point(*end);
            }
            ImportedShape::Circle { center, radius, .. } => {
                bounds.merge_point(*center - V2D::new(*radius, *radius));
                bounds.merge_point(*center + V2D::new(*radius, *radius));
            }
            ImportedShape::Arc { center, start, angle, stroke } => {
                let width = stroke.width;
                bounds.merge_point(*start + V2D::new(width, width));
                bounds.merge_point(*start - V2D::new(width, width));
                let mut degrees = 0.0;
                while degrees < angle.as_degrees() {
                    let ang = EdaAngle::degrees(degrees);
                    let origin = *center + *start;
                    bounds.merge_point(V2D::new(origin.x * ang.cos() + origin.y * ang.sin(), origin.x * ang.sin() - origin.y * ang.cos()));
                    degrees += 5.0;
                }
            }
            ImportedShape::Polygon(polygon) => {
                for &vertex in &polygon.vertices {
                    bounds.merge_point(vertex);
                }
            }
            ImportedShape::Text { origin, text, height, width, .. } => {
                bounds.merge_point(*origin);
                bounds.merge_point(*origin + V2D::new(*width * text.chars().count() as f64, *height));
            }
            ImportedShape::Spline { start, end, .. } => {
                bounds.merge_point(*start);
                bounds.merge_point(*end);
            }
        }
        bounds
    }
}

#[derive(Default)]
pub struct Buffer {
    pub shapes: Vec<ImportedShape>,
    shape_fill_rules: Vec<PolyFillRule>,
}

impl Buffer {
    pub fn new_shape(&mut self, rule: PolyFillRule) {
        self.shape_fill_rules.push(rule);
    }

    pub fn add_line(&mut self, start: V2D, end: V2D, stroke: ImportedStroke) {
        self.shapes.push(ImportedShape::Line { start, end, stroke });
    }

    pub fn add_circle(&mut self, center: V2D, radius: f64, stroke: ImportedStroke, filled: bool, fill_color: Color) {
        self.shapes.push(ImportedShape::Circle { center, radius, stroke, filled, fill_color });
    }

    pub fn add_arc(&mut self, center: V2D, start: V2D, angle: EdaAngle, stroke: ImportedStroke) {
        self.shapes.push(ImportedShape::Arc { center, start, angle, stroke });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_text(&mut self, origin: V2D, text: &str, height: f64, width: f64, thickness: f64, orientation: f64, h_justify: HAlign, v_justify: VAlign) {
        self.shapes.push(ImportedShape::Text { origin, text: text.to_string(), height, width, thickness, orientation, h_justify, v_justify });
    }

    pub fn add_shape(&mut self, shape: ImportedShape) {
        self.shapes.push(shape);
    }

    pub fn add_polygon(&mut self, vertices: &[V2D], stroke: ImportedStroke, filled: bool, fill_color: Color) {
        let parent_shape_index = self.shape_fill_rules.len() as i32 - 1;
        self.shapes.push(ImportedShape::Polygon(ImportedPolygon { vertices: vertices.to_vec(), stroke, filled, fill_color, parent_shape_index }));
    }

    pub fn add_spline(&mut self, start: V2D, control1: V2D, control2: V2D, end: V2D, stroke: ImportedStroke) {
        self.shapes.push(ImportedShape::Spline { start, control1, control2, end, stroke });
    }

    pub fn import_to(&self, importer: &mut impl GraphicsImporter) {
        let mut bounding_box = Box2D::default();
        for shape in &self.shapes {
            let bounds = shape.bounding_box();
            if bounds.is_valid() {
                bounding_box.merge(&bounds);
            }
        }
        let scale = importer.scale();
        bounding_box.set_origin(V2D::new(bounding_box.position().x * scale.x, bounding_box.position().y * scale.y));
        bounding_box.set_size(V2D::new(bounding_box.size().x * scale.x, bounding_box.size().y * scale.y));
        let iu_factor = importer.millimeter_to_iu();
        let int_max = f64::from(i32::MAX);
        let int_min = f64::from(i32::MIN);
        if bounding_box.size().x * iu_factor > int_max || bounding_box.size().y * iu_factor > int_max {
            let scale_factor = int_max / (iu_factor + 100.0);
            let max_scale = (scale_factor / bounding_box.size().x).max(scale_factor / bounding_box.size().y);
            importer.report_msg(format!("Imported graphic is too large. Maximum scale is {max_scale:.6}"));
            return;
        } else if importer.import_offset_mm() == V2D::new(0.0, 0.0) {
            if bounding_box.right() * iu_factor > int_max
                || bounding_box.bottom() * iu_factor > int_max
                || bounding_box.left() * iu_factor < int_min
                || bounding_box.top() * iu_factor < int_min
            {
                let offset = bounding_box.position();
                importer.set_import_offset_mm(V2D::new(-offset.x, -offset.y));
            }
        } else {
            let total_scale_x = scale.x * iu_factor;
            let total_scale_y = scale.y * iu_factor;
            let offset = importer.import_offset_mm();
            let max_offset_x = (offset.x + bounding_box.right()) * total_scale_x;
            let max_offset_y = (offset.y + bounding_box.bottom()) * total_scale_y;
            let min_offset_x = (offset.x + bounding_box.left()) * total_scale_x;
            let min_offset_y = (offset.y + bounding_box.top()) * total_scale_y;
            let mut new_offset = offset;
            let mut needs_adjustment = false;
            if max_offset_x >= int_max {
                new_offset.x -= (max_offset_x - int_max + 100.0) / total_scale_x;
                needs_adjustment = true;
            } else if min_offset_x <= int_min {
                new_offset.x -= (min_offset_x - int_min - 100.0) / total_scale_x;
                needs_adjustment = true;
            }
            if max_offset_y >= int_max {
                new_offset.y -= (max_offset_y - int_max + 100.0) / total_scale_y;
                needs_adjustment = true;
            } else if min_offset_y <= int_min {
                new_offset.y -= (min_offset_y - int_min - 100.0) / total_scale_y;
                needs_adjustment = true;
            }
            if needs_adjustment {
                importer.report_msg(format!("Import offset adjusted to ({:.6}, {:.6}) to fit within numeric limits", new_offset.x, new_offset.y));
                importer.set_import_offset_mm(new_offset);
            }
        }
        for shape in &self.shapes {
            match shape {
                ImportedShape::Line { start, end, stroke } => importer.add_line(*start, *end, *stroke),
                ImportedShape::Circle { center, radius, stroke, filled, fill_color } => importer.add_circle(*center, *radius, *stroke, *filled, *fill_color),
                ImportedShape::Arc { center, start, angle, stroke } => importer.add_arc(*center, *start, *angle, *stroke),
                ImportedShape::Text { origin, text, height, width, thickness, orientation, h_justify, v_justify } => {
                    importer.add_text(*origin, text, *height, *width, *thickness, *orientation, *h_justify, *v_justify);
                }
                ImportedShape::Polygon(polygon) => importer.add_polygon(&polygon.vertices, polygon.stroke, polygon.filled, polygon.fill_color),
                ImportedShape::Spline { start, control1, control2, end, stroke } => importer.add_spline(*start, *control1, *control2, *end, *stroke),
            }
        }
    }

    pub fn postprocess_nested_polygons(&mut self) {
        let mut cur_shape_idx = -1;
        let mut last_stroke = ImportedStroke { width: 0.0, style: LineStyle::Default, color: Color::UNSPECIFIED };
        let mut last_filled = false;
        let mut last_fill_color = Color::UNSPECIFIED;
        let mut new_shapes = Vec::new();
        let mut polypaths: Vec<&ImportedPolygon> = Vec::new();
        for shape in &self.shapes {
            let ImportedShape::Polygon(poly) = shape else {
                new_shapes.push(shape.clone());
                continue;
            };
            if poly.parent_shape_index < 0 {
                new_shapes.push(shape.clone());
                continue;
            }
            let index = poly.parent_shape_index;
            if index != cur_shape_idx && cur_shape_idx >= 0 {
                convert_polygon(&mut new_shapes, &polypaths, self.shape_fill_rules[cur_shape_idx as usize], last_stroke, last_filled, last_fill_color);
                polypaths.clear();
            }
            cur_shape_idx = index;
            last_stroke = poly.stroke;
            last_filled = poly.filled;
            last_fill_color = poly.fill_color;
            polypaths.push(poly);
        }
        if cur_shape_idx >= 0 {
            convert_polygon(&mut new_shapes, &polypaths, self.shape_fill_rules[cur_shape_idx as usize], last_stroke, last_filled, last_fill_color);
        }
        self.shapes = new_shapes;
    }
}

fn convert_polygon(shapes: &mut Vec<ImportedShape>, paths: &[&ImportedPolygon], fill_rule: PolyFillRule, stroke: ImportedStroke, filled: bool, fill_color: Color) {
    let mut min_x = f64::MAX;
    let mut min_y = min_x;
    let mut max_x = f64::MIN_POSITIVE;
    let mut max_y = max_x;
    let convert_scale = 1_000_000_000.0;
    for path in paths {
        for v in &path.vertices {
            min_x = min_x.min(v.x);
            min_y = min_y.min(v.y);
            max_x = max_x.max(v.x);
            max_y = max_y.max(v.y);
        }
    }
    let orig_w = max_x - min_x;
    let orig_h = max_y - min_y;
    if orig_h == 0.0 || orig_w == 0.0 {
        return;
    }
    let (upscaled_w, upscaled_h) = if orig_w > orig_h { (convert_scale, orig_h * convert_scale / orig_w) } else { (orig_w * convert_scale / orig_h, convert_scale) };
    let mut open_paths = Vec::new();
    let mut upscaled_paths = Vec::new();
    for path in paths {
        if path.vertices.len() < 3 {
            open_paths.push(*path);
            continue;
        }
        let mut chain = ShapeLineChain::new();
        for v in &path.vertices {
            let xp = ki_round((v.x - min_x) * (upscaled_w / orig_w));
            let yp = ki_round((v.y - min_y) * (upscaled_h / orig_h));
            chain.append(V2::new(xp, yp), false);
        }
        chain.set_closed(true);
        upscaled_paths.push(chain);
    }
    let mut result = ShapePolySet::new();
    result.build_polyset_from_oriented_paths(&upscaled_paths, fill_rule == PolyFillRule::EvenOdd);
    result.fracture(true);
    for outline in 0..result.outline_count() {
        let ro = result.coutline(outline);
        let vertices = (0..ro.point_count())
            .map(|i| {
                let p = ro.cpoint(i);
                V2D::new(f64::from(p.x) * (orig_w / upscaled_w) + min_x, f64::from(p.y) * (orig_h / upscaled_h) + min_y)
            })
            .collect();
        shapes.push(ImportedShape::Polygon(ImportedPolygon { vertices, stroke, filled, fill_color, parent_shape_index: -1 }));
    }
    for path in open_paths {
        shapes.push(ImportedShape::Polygon(path.clone()));
    }
}
