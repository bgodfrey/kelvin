// Port of KiCad 10.0.8 common/import_gfx/svg_import_plugin.cpp (Import, DrawPath, DrawSplinePath, the Bezier
// segmentation, GetImageWidth, GetImageHeight).

use crate::geom::vector2d::V2D;
use crate::pcb::shape::LineStyle;
use crate::sch::common::Color;

use super::buffer::{Buffer, ImportedStroke, PolyFillRule};
use super::nanosvg::{FillRule, Image, Paint};

pub const SVG_DPI: f32 = 96.0;
const INCHES_TO_MM: f64 = 25.4;

pub fn image_width(image: &Image) -> f64 {
    f64::from(image.width / SVG_DPI) * INCHES_TO_MM
}

pub fn image_height(image: &Image) -> f64 {
    f64::from(image.height / SVG_DPI) * INCHES_TO_MM
}

fn paint_color(color: u32) -> Color {
    let channel = |shift: u32| f64::from((color >> shift) & 0xFF) / 255.0;
    let color = Color { r: channel(0), g: channel(8), b: channel(16), a: channel(24) };
    if color == Color::BLACK { Color::UNSPECIFIED } else { color }
}

fn dash_style(dash_array: &[f32], stroke_width: f32) -> LineStyle {
    let mut dot_count = 0;
    let mut dash_count = 0;
    let dash_threshold = stroke_width * 1.9;
    for dash in dash_array.iter().step_by(2) {
        if *dash < dash_threshold {
            dot_count += 1;
        } else {
            dash_count += 1;
        }
    }
    match (dot_count, dash_count) {
        (dots, 0) if dots > 0 => LineStyle::Dot,
        (0, dashes) if dashes > 0 => LineStyle::Dash,
        (1, 1) => LineStyle::DashDot,
        (2, 1) => LineStyle::DashDotDot,
        _ => LineStyle::Solid,
    }
}

pub fn import(image: &Image) -> Buffer {
    let mut buffer = Buffer::default();
    for shape in &image.shapes {
        if !shape.visible {
            continue;
        }
        if shape.stroke == Paint::None && shape.fill == Paint::None {
            continue;
        }
        let line_width = if shape.stroke != Paint::None { f64::from(shape.stroke_width) } else { -1.0 };
        let filled = match shape.fill {
            Paint::None => false,
            Paint::Color(color) => (color >> 24) > 0,
            Paint::LinearGradient | Paint::RadialGradient => true,
        };
        let fill_color = match shape.fill {
            Paint::Color(color) => paint_color(color),
            _ => Color::UNSPECIFIED,
        };
        let stroke_color = match shape.stroke {
            Paint::Color(color) => paint_color(color),
            _ => Color::UNSPECIFIED,
        };
        let style = if shape.stroke_dash_count > 0 { dash_style(&shape.stroke_dash_array[..shape.stroke_dash_count], shape.stroke_width) } else { LineStyle::Solid };
        let stroke = ImportedStroke { width: line_width, style, color: stroke_color };
        buffer.new_shape(match shape.fill_rule {
            FillRule::NonZero => PolyFillRule::NonZero,
            FillRule::EvenOdd => PolyFillRule::EvenOdd,
        });
        for path in &shape.paths {
            if filled && !path.closed {
                let no_stroke = ImportedStroke { width: -1.0, style: LineStyle::Solid, color: Color::UNSPECIFIED };
                draw_path(&mut buffer, &path.pts, true, no_stroke, true, fill_color);
                if stroke.width > 0.0 {
                    draw_path(&mut buffer, &path.pts, false, stroke, false, Color::UNSPECIFIED);
                }
            } else {
                let closed = path.closed || filled;
                draw_path(&mut buffer, &path.pts, closed, stroke, filled, fill_color);
            }
        }
    }
    buffer.postprocess_nested_polygons();
    buffer
}

fn gather_interpolated_cubic_bezier_curve(points: &[f32], generated: &mut Vec<V2D>) {
    let start = bezier_point(points, 0.0);
    let end = bezier_point(points, 1.0);
    let segmentation_threshold = segmentation_threshold(points);
    if generated.last() != Some(&start) {
        generated.push(start);
    }
    segment_bezier_curve(start, end, 0.0, 0.5, points, segmentation_threshold, generated);
    generated.push(end);
}

fn gather_interpolated_cubic_bezier_path(points: &[f32], generated: &mut Vec<V2D>) {
    let mut offset = 0;
    let mut remaining = points.len() / 2;
    while remaining >= 4 {
        gather_interpolated_cubic_bezier_curve(&points[offset..], generated);
        offset += 6;
        remaining -= 3;
    }
}

fn draw_path(buffer: &mut Buffer, points: &[f32], closed: bool, stroke: ImportedStroke, filled: bool, fill_color: Color) {
    let mut drew_polygon = false;
    if closed {
        let mut collected = Vec::new();
        if !points.is_empty() {
            gather_interpolated_cubic_bezier_path(points, &mut collected);
        }
        if collected.len() > 2 {
            buffer.add_polygon(&collected, stroke, filled, fill_color);
            drew_polygon = true;
        }
    }
    if !drew_polygon {
        draw_spline_path(buffer, points, stroke);
    }
}

fn draw_spline_path(buffer: &mut Buffer, coords: &[f32], stroke: ImportedStroke) {
    let mut offset = 0;
    let mut remaining = coords.len() / 2;
    while remaining >= 4 {
        let current = &coords[offset..];
        buffer.add_spline(point(current), point(&current[2..]), point(&current[4..]), point(&current[6..]), stroke);
        offset += 6;
        remaining -= 3;
    }
}

fn point(coordinates: &[f32]) -> V2D {
    V2D::new(f64::from(coordinates[0]), f64::from(coordinates[1]))
}

fn point_in_line(start: V2D, end: V2D, distance: f32) -> V2D {
    start + (end - start) * f64::from(distance)
}

fn bezier_point(points: &[f32], step: f32) -> V2D {
    let first_cubic = point(points);
    let second_cubic = point(&points[2..]);
    let third_cubic = point(&points[4..]);
    let fourth_cubic = point(&points[6..]);
    let first_quadratic = point_in_line(first_cubic, second_cubic, step);
    let second_quadratic = point_in_line(second_cubic, third_cubic, step);
    let third_quadratic = point_in_line(third_cubic, fourth_cubic, step);
    let first_linear = point_in_line(first_quadratic, second_quadratic, step);
    let second_linear = point_in_line(second_quadratic, third_quadratic, step);
    point_in_line(first_linear, second_linear, step)
}

fn segmentation_threshold(curve: &[f32]) -> f32 {
    let extremity = |compare: fn(f32, f32) -> f32| {
        let (mut x, mut y) = (curve[0], curve[1]);
        for index in 1..3 {
            x = compare(x, curve[2 * index]);
            y = compare(y, curve[2 * index + 1]);
        }
        V2D::new(f64::from(x), f64::from(y))
    };
    let minimum = extremity(f32::min);
    let maximum = extremity(f32::max);
    let dimensions = maximum - minimum;
    (0.001 * dimensions.x.max(dimensions.y)) as f32
}

fn distance_from_point_to_line(point: V2D, line_start: V2D, line_end: V2D) -> f32 {
    let line_direction = line_end - line_start;
    let line_normal = line_direction.perpendicular().resize(1.0);
    let line_start_to_point = point - line_start;
    line_normal.dot(line_start_to_point).abs() as f32
}

fn segment_bezier_curve(start: V2D, end: V2D, offset: f32, step: f32, curve: &[f32], threshold: f32, generated: &mut Vec<V2D>) {
    let middle = bezier_point(curve, offset + step);
    let distance_to_previous_segment = distance_from_point_to_line(middle, start, end);
    if distance_to_previous_segment > threshold {
        create_new_bezier_curve_segments(start, middle, end, offset, step, curve, threshold, generated);
    }
}

fn create_new_bezier_curve_segments(start: V2D, middle: V2D, end: V2D, offset: f32, step: f32, curve: &[f32], threshold: f32, generated: &mut Vec<V2D>) {
    let new_step = step / 2.0;
    let offset_after_middle = offset + step;
    segment_bezier_curve(start, middle, offset, new_step, curve, threshold, generated);
    generated.push(middle);
    segment_bezier_curve(middle, end, offset_after_middle, new_step, curve, threshold, generated);
}
