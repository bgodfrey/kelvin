// Port of KiCad 10.0.8 pcbnew/pcb_dimension.cpp (updateGeometry of each dimension, drawAnArrow, segPolyIntersection,
// segCircleIntersection, CollectKnockedOutSegments, GetBoundingBox and TransformShapeToPolygon).

use crate::font::{Metrics, TextItem};
use crate::geom::box2::Box2I;
use crate::geom::circle::Circle;
use crate::geom::convert_basic_shapes_to_polygon::{transform_circle_to_polygon, transform_oval_to_polygon};
use crate::geom::shape::{ErrorLoc, Shape};
use crate::geom::shape_compound::ShapeCompound;
use crate::geom::seg::Seg;
use crate::geom::shape_circle::ShapeCircle;
use crate::geom::shape_segment::ShapeSegment;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;

use super::board::Board;
use super::dimension::{resize, scale, vector_norm, ArrowDirection, Dimension, DimensionKind, ARROW_ANGLE_DEGREES};
use super::footprint::Footprint;
use super::shape_geom::geom_angle;
use super::text_polygons::{attributes, effective_text_shape};
use super::text_vars::shown_text;
use super::trigo::{rotate_point, EdaAngle};

const INWARD_ARROW_LENGTH_TO_HEAD_RATIO: i32 = 2;

const TEXT_BORDER_RECTANGLE: i32 = 1;
const TEXT_BORDER_CIRCLE: i32 = 2;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DimShape {
    Segment(Seg),
    Circle(V2, i32),
}

pub(crate) fn squared_distance(a: V2, b: V2) -> i64 {
    let (dx, dy) = (i64::from(a.x) - i64::from(b.x), i64::from(a.y) - i64::from(b.y));
    dx * dx + dy * dy
}

fn poly_segments(poly: &ShapePolySet) -> Vec<Seg> {
    (0..poly.outline_count())
        .flat_map(|outline| {
            let chain = poly.coutline(outline);
            (0..chain.segment_count()).map(|index| chain.segment(index)).collect::<Vec<_>>()
        })
        .collect()
}

fn seg_poly_intersection(poly: &ShapePolySet, seg: &Seg, from_a: bool) -> Option<V2> {
    let (start, mut endpoint) = if from_a { (seg.a, seg.b) } else { (seg.b, seg.a) };
    if poly.contains(start, -1, 0, false) {
        return None;
    }
    for edge in poly_segments(poly) {
        if let Some(intersection) = edge.intersect(seg, false, false) {
            if squared_distance(intersection, start) < squared_distance(endpoint, start) {
                endpoint = intersection;
            }
        }
    }
    if start == endpoint { None } else { Some(endpoint) }
}

fn seg_circle_intersection(circle: &mut Circle, seg: &Seg) -> Option<V2> {
    let (start, mut endpoint) = (seg.a, seg.b);
    if circle.contains_mut(start) {
        return None;
    }
    for intersection in circle.intersect_seg(seg) {
        if squared_distance(intersection, start) < squared_distance(endpoint, start) {
            endpoint = intersection;
        }
    }
    if start == endpoint { None } else { Some(endpoint) }
}

fn collect_knocked_out_segments(poly: &ShapePolySet, seg: Seg, shapes: &mut Vec<DimShape>) {
    let contains_a = poly.contains(seg.a, -1, 0, false);
    let contains_b = poly.contains(seg.b, -1, 0, false);
    let endpoint_a = seg_poly_intersection(poly, &seg, true);
    let endpoint_b = seg_poly_intersection(poly, &seg, false);
    if let Some(a) = endpoint_a {
        shapes.push(DimShape::Segment(Seg::new(seg.a, a)));
    }
    if let Some(b) = endpoint_b {
        let can_add = match endpoint_a {
            Some(a) => !((b == seg.a && a == seg.b) || (a == b && seg.a == seg.b)),
            None => true,
        };
        if can_add {
            shapes.push(DimShape::Segment(Seg::new(b, seg.b)));
        }
    }
    if !contains_a && !contains_b && endpoint_a.is_none() && endpoint_b.is_none() {
        shapes.push(DimShape::Segment(seg));
    }
}

fn vector_angle(v: V2) -> EdaAngle {
    EdaAngle::from_vector(f64::from(v.x), f64::from(v.y))
}

fn draw_an_arrow(dim: &Dimension, shapes: &mut Vec<DimShape>, start: V2, angle: EdaAngle, length: i32) {
    if length != 0 {
        let tail_end = rotate_point(V2::new(length, 0), EdaAngle(-angle.0));
        shapes.push(DimShape::Segment(Seg::new(start, start + tail_end)));
    }
    let arrow_end_pos = rotate_point(V2::new(dim.arrow_length, 0), EdaAngle(-angle.0 + ARROW_ANGLE_DEGREES));
    let arrow_end_neg = rotate_point(V2::new(dim.arrow_length, 0), EdaAngle(-angle.0 - ARROW_ANGLE_DEGREES));
    shapes.push(DimShape::Segment(Seg::new(start, start + arrow_end_pos)));
    shapes.push(DimShape::Segment(Seg::new(start, start + arrow_end_neg)));
}

fn draw_crossbar_arrows(dim: &Dimension, shapes: &mut Vec<DimShape>, crossbar_start: V2, crossbar_end: V2, angle: EdaAngle) {
    let reversed = EdaAngle(angle.0 + 180.0);
    if dim.arrow_direction == ArrowDirection::Inward {
        let length = dim.arrow_length * INWARD_ARROW_LENGTH_TO_HEAD_RATIO;
        draw_an_arrow(dim, shapes, crossbar_start, reversed, length);
        draw_an_arrow(dim, shapes, crossbar_end, angle, length);
    } else {
        draw_an_arrow(dim, shapes, crossbar_start, angle, 0);
        draw_an_arrow(dim, shapes, crossbar_end, reversed, 0);
    }
}

fn text_box(board: &Board, footprint: Option<&Footprint>, dim: &Dimension, dx: i32, dy: i32) -> Box2I {
    let base = &dim.text.base;
    let item = TextItem { shown_text: shown_text(board, footprint, &dim.text, 0), draw_pos: base.pos, attributes: attributes(base, base.angle) };
    let font_box = item.text_box(-1, &Metrics::DEFAULT);
    let mut rect = font_box.geom();
    rect.inflate(dx, dy);
    rect
}

fn poly_box(dim: &Dimension, rect: &Box2I) -> ShapePolySet {
    let mut poly = ShapePolySet::new();
    poly.new_outline();
    let (origin, end) = (rect.origin(), rect.end());
    for point in [origin, V2::new(origin.x, end.y), end, V2::new(end.x, origin.y)] {
        poly.append(point, -1, -1);
    }
    poly.rotate(geom_angle(dim.text.base.angle), rect.center());
    poly
}

pub fn dimension_shapes(board: &Board, footprint: Option<&Footprint>, dim: &Dimension) -> Vec<DimShape> {
    let mut shapes = Vec::new();
    let text_width = dim.text.base.size.x;
    let pen_width = dim.text.base.effective_pen_width();
    match dim.kind {
        DimensionKind::Aligned { height, extension_height } => {
            let dimension = dim.end - dim.start;
            let extension =
                if height > 0 { V2::new(-dimension.y, dimension.x) } else { V2::new(dimension.y, -dimension.x) };
            let ext_height = height.abs() - dim.extension_offset + extension_height;
            for point in [dim.start, dim.end] {
                let ext_start = point + resize(extension, dim.extension_offset);
                shapes.push(DimShape::Segment(Seg::new(ext_start, ext_start + resize(extension, ext_height))));
            }
            let distance = scale(resize(extension, height), height.signum());
            let (crossbar_start, crossbar_end) = (dim.start + distance, dim.end + distance);
            let poly = poly_box(dim, &text_box(board, footprint, dim, text_width / 2, -pen_width));
            collect_knocked_out_segments(&poly, Seg::new(crossbar_start, crossbar_end), &mut shapes);
            draw_crossbar_arrows(dim, &mut shapes, crossbar_start, crossbar_end, vector_angle(dimension));
        }
        DimensionKind::Orthogonal { height, extension_height, vertical } => {
            let extension = if vertical { V2::new(height, 0) } else { V2::new(0, height) };
            let ext_height = height.abs() - dim.extension_offset + extension_height;
            let ext_start = dim.start + resize(extension, dim.extension_offset);
            shapes.push(DimShape::Segment(Seg::new(ext_start, ext_start + resize(extension, ext_height))));
            let crossbar_start = dim.start + scale(resize(extension, height), height.signum());
            let crossbar_end =
                if vertical { V2::new(crossbar_start.x, dim.end.y) } else { V2::new(dim.end.x, crossbar_start.y) };
            let extension =
                if vertical { V2::new(dim.end.x - crossbar_end.x, 0) } else { V2::new(0, dim.end.y - crossbar_end.y) };
            let ext_height = vector_norm(extension) - dim.extension_offset + extension_height;
            let ext_start = crossbar_end - resize(extension, extension_height);
            shapes.push(DimShape::Segment(Seg::new(ext_start, ext_start + resize(extension, ext_height))));
            let poly = poly_box(dim, &text_box(board, footprint, dim, text_width / 2, pen_width));
            collect_knocked_out_segments(&poly, Seg::new(crossbar_start, crossbar_end), &mut shapes);
            draw_crossbar_arrows(dim, &mut shapes, crossbar_start, crossbar_end, vector_angle(crossbar_end - crossbar_start));
        }
        DimensionKind::Leader { text_border } => {
            let rect = text_box(board, footprint, dim, text_width / 2, pen_width * 2);
            let poly = poly_box(dim, &rect);
            let first_line = dim.end - dim.start;
            let start = dim.start + resize(first_line, dim.extension_offset);
            let arrow_seg = Seg::new(dim.start, dim.end);
            let text_seg = Seg::new(dim.end, dim.text.base.pos);
            let radius = rect.width() as f64 / 2.0 - f64::from(pen_width) / 2.0;
            let (arrow_seg_end, text_seg_end) = if text_border == TEXT_BORDER_CIRCLE {
                let mut circle = Circle::new(rect.center(), radius as i32);
                (seg_circle_intersection(&mut circle, &arrow_seg), seg_circle_intersection(&mut circle, &text_seg))
            } else {
                (seg_poly_intersection(&poly, &arrow_seg, true), seg_poly_intersection(&poly, &text_seg, true))
            };
            let arrow_seg_end = arrow_seg_end.unwrap_or(dim.end);
            shapes.push(DimShape::Segment(Seg::new(start, arrow_seg_end)));
            draw_an_arrow(dim, &mut shapes, start, vector_angle(first_line), 0);
            if !dim.text.base.text.is_empty() {
                if text_border == TEXT_BORDER_RECTANGLE {
                    shapes.extend(poly_segments(&poly).into_iter().map(DimShape::Segment));
                } else if text_border == TEXT_BORDER_CIRCLE {
                    shapes.push(DimShape::Circle(rect.center(), radius as i32));
                }
            }
            if let Some(text_seg_end) = text_seg_end {
                if arrow_seg_end == dim.end {
                    shapes.push(DimShape::Segment(Seg::new(dim.end, text_seg_end)));
                }
            }
        }
        DimensionKind::Radial { leader_length } => {
            let center = dim.start;
            let center_arm = V2::new(0, dim.arrow_length);
            shapes.push(DimShape::Segment(Seg::new(center - center_arm, center + center_arm)));
            let center_arm = rotate_point(center_arm, EdaAngle(-90.0));
            shapes.push(DimShape::Segment(Seg::new(center - center_arm, center + center_arm)));
            let poly = poly_box(dim, &text_box(board, footprint, dim, text_width / 2, pen_width));
            let radial = resize(dim.end - dim.start, leader_length);
            let arrow_seg = Seg::new(dim.end, dim.end + radial);
            let text_seg = Seg::new(arrow_seg.b, dim.text.base.pos);
            collect_knocked_out_segments(&poly, arrow_seg, &mut shapes);
            collect_knocked_out_segments(&poly, text_seg, &mut shapes);
            draw_an_arrow(dim, &mut shapes, dim.end, vector_angle(radial), 0);
        }
        DimensionKind::Center => {
            let center = dim.start;
            let arm = dim.end - dim.start;
            shapes.push(DimShape::Segment(Seg::new(center - arm, center + arm)));
            let arm = rotate_point(arm, EdaAngle(-90.0));
            shapes.push(DimShape::Segment(Seg::new(center - arm, center + arm)));
        }
    }
    shapes
}

pub fn dimension_bbox(board: &Board, footprint: Option<&Footprint>, dim: &Dimension) -> Box2I {
    let mut bbox = text_box(board, footprint, dim, 0, 0);
    let (mut xmin, mut xmax, mut ymin, mut ymax) = (bbox.x(), bbox.right(), bbox.y(), bbox.bottom());
    for shape in dimension_shapes(board, footprint, dim) {
        let mut shape_box = match shape {
            DimShape::Segment(seg) => ShapeSegment::from_seg(seg, 0).bbox(0),
            DimShape::Circle(center, radius) => ShapeCircle::new(center, radius).bbox(0),
        };
        shape_box.inflate_by(dim.line_thickness / 2);
        xmin = xmin.min(shape_box.origin().x);
        xmax = xmax.max(shape_box.end().x);
        ymin = ymin.min(shape_box.origin().y);
        ymax = ymax.max(shape_box.end().y);
    }
    bbox.set_x(xmin);
    bbox.set_y(ymin);
    bbox.set_width(i64::from(xmax - xmin + 1));
    bbox.set_height(i64::from(ymax - ymin + 1));
    bbox.normalize();
    bbox
}

pub fn dimension_to_polygon(
    board: &Board,
    footprint: Option<&Footprint>,
    dim: &Dimension,
    buffer: &mut ShapePolySet,
    clearance: i32,
    error: i32,
    error_loc: ErrorLoc,
) {
    for shape in dimension_shapes(board, footprint, dim) {
        match shape {
            DimShape::Circle(center, radius) => {
                transform_circle_to_polygon(buffer, center, radius + dim.line_thickness / 2 + clearance, error, error_loc)
            }
            DimShape::Segment(seg) => {
                transform_oval_to_polygon(buffer, seg.a, seg.b, dim.line_thickness + 2 * clearance, error, error_loc, 0)
            }
        }
    }
}

pub fn dimension_effective_shape(board: &Board, footprint: Option<&Footprint>, dim: &Dimension) -> ShapeCompound {
    let mut compound = ShapeCompound::new();
    compound.add_shape(Shape::Compound(effective_text_shape(board, footprint, &dim.text)));
    for shape in dimension_shapes(board, footprint, dim) {
        compound.add_shape(match shape {
            DimShape::Segment(seg) => Shape::Segment(ShapeSegment::new(seg.a, seg.b, 0)),
            DimShape::Circle(center, radius) => Shape::Circle(ShapeCircle::new(center, radius)),
        });
    }
    compound
}
