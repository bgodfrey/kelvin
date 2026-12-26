// Port of KiCad 10.0.8 common/stroke_params.cpp (STROKE_PARAMS::Stroke).

use crate::geom::ellipse_shape::EllipseShape;
use std::collections::BTreeSet;

use crate::geom::box2::Box2I;
use crate::geom::eda_angle::{EdaAngle, ANGLE_0, ANGLE_360};
use crate::geom::geometry_utils::clip_line;
use crate::geom::shape::Shape;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::util::ki_round;
use crate::geom::{V2, V2D};
use crate::plot::render_settings::RenderSettings;
use crate::pcb::shape::LineStyle;

pub fn stroke(shape: &Shape, line_style: LineStyle, width: i32, settings: &RenderSettings, stroker: &mut dyn FnMut(V2, V2)) {
    let (strokes, wrap_around) = pattern(line_style, width, settings);
    match shape {
        Shape::Rect(rect) => {
            let outline = rect.outline();
            let mut arcs_handled = BTreeSet::new();
            for ii in 0..outline.segment_count() {
                if outline.is_arc_segment(ii as usize) {
                    let arc_index = outline.arc_index(ii as usize) as usize;
                    if arcs_handled.insert(arc_index) {
                        stroke_arc(outline.arc(arc_index), line_style, &strokes, wrap_around, stroker);
                    }
                } else {
                    let seg = outline.csegment(ii);
                    stroke_segment(seg.a, seg.b, &strokes, wrap_around, stroker);
                }
            }
            for jj in 0..outline.arc_count() {
                stroke_arc(outline.arc(jj), line_style, &strokes, wrap_around, stroker);
            }
        }
        Shape::Simple(poly) => {
            let chain = poly.vertices();
            for ii in 0..chain.segment_count() {
                let seg = chain.csegment(ii);
                stroke_segment(seg.a, seg.b, &strokes, wrap_around, stroker);
            }
        }
        Shape::LineChain(chain) => stroke_chain(chain, &strokes, wrap_around, stroker),
        Shape::Segment(line) => stroke_segment(line.get_seg().a, line.get_seg().b, &strokes, wrap_around, stroker),
        Shape::Arc(arc) => stroke_arc(arc, line_style, &strokes, wrap_around, stroker),
        _ => panic!("Stroke has no case for this shape"),
    }
}

fn pattern(line_style: LineStyle, width: i32, settings: &RenderSettings) -> ([f64; 6], usize) {
    let mut strokes = [f64::from(width); 6];
    let wrap_around = match line_style {
        LineStyle::Dash => {
            strokes[0] = settings.dash_length(width);
            strokes[1] = settings.gap_length(width);
            2
        }
        LineStyle::Dot => {
            strokes[0] = settings.dot_length(width);
            strokes[1] = settings.gap_length(width);
            2
        }
        LineStyle::DashDot => {
            strokes[0] = settings.dash_length(width);
            strokes[1] = settings.gap_length(width);
            strokes[2] = settings.dot_length(width);
            strokes[3] = settings.gap_length(width);
            4
        }
        LineStyle::DashDotDot => {
            strokes[0] = settings.dash_length(width);
            strokes[1] = settings.gap_length(width);
            strokes[2] = settings.dot_length(width);
            strokes[3] = settings.gap_length(width);
            strokes[4] = settings.dot_length(width);
            strokes[5] = settings.gap_length(width);
            6
        }
        _ => panic!("Stroke is called only for patterned line styles"),
    };
    (strokes, wrap_around)
}

pub fn stroke_ellipse(ellipse: &EllipseShape, arc: bool, line_style: LineStyle, width: i32, settings: &RenderSettings, stroker: &mut dyn FnMut(V2, V2)) {
    const LUT_SIZE: usize = 1024;
    let (strokes, wrap_around) = pattern(line_style, width, settings);
    let ellipse = ellipse.normalized(arc);
    let (mut start, mut end) = if arc { (ellipse.start, ellipse.end) } else { (0.0, 360.0) };
    if end == start {
        end = start + 360.0;
    }
    if start > end {
        if end < 0.0 {
            end = end.rem_euclid(360.0);
        } else {
            start = start.rem_euclid(360.0) - 360.0;
        }
    }
    let (start_rad, end_rad) = (start.to_radians(), end.to_radians());
    let (sin, cos) = ellipse.rotation.to_radians().sin_cos();
    let (a, b) = (f64::from(ellipse.major), f64::from(ellipse.minor));
    let (cx, cy) = (f64::from(ellipse.center.x), f64::from(ellipse.center.y));
    let angle_at = |index: usize| start_rad + (end_rad - start_rad) * index as f64 / LUT_SIZE as f64;
    let at = |t: f64| {
        let (x, y) = (a * t.cos(), b * t.sin());
        V2D::new(cx + x * cos - y * sin, cy + x * sin + y * cos)
    };
    let mut lengths = vec![0.0; LUT_SIZE + 1];
    let mut previous = at(start_rad);
    for index in 1..=LUT_SIZE {
        let current = at(angle_at(index));
        lengths[index] = lengths[index - 1] + (current - previous).euclidean_norm();
        previous = current;
    }
    let total = lengths[LUT_SIZE];
    let angle_at_length = |length: f64| {
        if length >= total {
            return end_rad;
        }
        if length <= 0.0 {
            return start_rad;
        }
        let index = lengths.partition_point(|&l| l <= length) - 1;
        let segment = lengths[index + 1] - lengths[index];
        let fraction = if segment > 0.0 { (length - lengths[index]) / segment } else { 0.0 };
        angle_at(index) + fraction * (angle_at(index + 1) - angle_at(index))
    };
    let point = |degrees: f64| {
        let t = degrees.to_radians();
        let (x, y) = (a * t.cos(), b * t.sin());
        V2::new(ellipse.center.x + ki_round(x * cos - y * sin), ellipse.center.y + ki_round(x * sin + y * cos))
    };
    let mut current = 0.0;
    for index in 0..10000 {
        if current >= total {
            break;
        }
        let target = f64::min(current + strokes[index % wrap_around], total);
        if index % 2 == 0 {
            let (mut from, to) = (angle_at_length(current).to_degrees(), angle_at_length(target).to_degrees());
            while from < to {
                let next = f64::min(from + 0.5, to);
                stroker(point(from), point(next));
                from += 0.5;
            }
        }
        current = target;
    }
}

fn stroke_chain(chain: &ShapeLineChain, strokes: &[f64; 6], wrap_around: usize, stroker: &mut dyn FnMut(V2, V2)) {
    let pattern_length: f64 = strokes[..wrap_around].iter().sum();
    if pattern_length <= 0.0 {
        return;
    }
    let mut element = 0;
    let mut remaining = strokes[0];
    for ii in 0..chain.segment_count() {
        let seg = chain.csegment(ii);
        let seg_vec = (seg.b - seg.a).to_v2d();
        let seg_length = seg_vec.euclidean_norm();
        if seg_length == 0.0 {
            continue;
        }
        let step = seg_vec / seg_length;
        let mut start = seg.a.to_v2d();
        let mut walked = 0.0;
        while walked < seg_length {
            let length = remaining.min(seg_length - walked);
            let next = start + step * length;
            if element % 2 == 0 {
                stroker(start.round(), next.round());
            }
            walked += length;
            remaining -= length;
            start = next;
            if remaining <= 0.0 {
                element += 1;
                remaining = strokes[element % wrap_around];
            }
        }
    }
}

fn stroke_segment(a: V2, b: V2, strokes: &[f64; 6], wrap_around: usize, stroker: &mut dyn FnMut(V2, V2)) {
    let mut start = a.to_v2d();
    let end = b.to_v2d();
    let mut clip = Box2I::from_size(a, V2::new(ki_round(end.x - start.x), ki_round(end.y - start.y)));
    clip.normalize();
    let theta = (end.y - start.y).atan2(end.x - start.x);
    for i in 0..10000 {
        let next = V2D::new(start.x + strokes[i % wrap_around] * theta.cos(), start.y + strokes[i % wrap_around] * theta.sin());
        let mut a = start.round();
        let mut b = next.round();
        if clip_line(&clip, &mut a.x, &mut a.y, &mut b.x, &mut b.y) {
            break;
        } else if i % 2 == 0 {
            stroker(a, b);
        }
        start = next;
    }
}

fn stroke_arc(arc: &ShapeArc, line_style: LineStyle, strokes: &[f64; 6], wrap_around: usize, stroker: &mut dyn FnMut(V2, V2)) {
    let r = arc.radius();
    let c = 2.0 * std::f64::consts::PI * r;
    let center = arc.center();
    let mut start_angle = EdaAngle::from_vector_d((arc.p0() - center).to_v2d());
    let mut arc_end_angle = EdaAngle::from_vector_d((arc.p1() - center).to_v2d());
    if arc_end_angle == start_angle {
        arc_end_angle = start_angle + ANGLE_360;
    }
    if start_angle > arc_end_angle {
        if arc_end_angle < ANGLE_0 {
            arc_end_angle = arc_end_angle.normalized();
        } else {
            start_angle = start_angle.normalized() - ANGLE_360;
        }
    }
    let angle_increment = EdaAngle::degrees(0.5);
    let point = |angle: EdaAngle| V2::new(center.x + ki_round(r * angle.cos()), center.y + ki_round(r * angle.sin()));
    let mut i = 0;
    while i < 10000 && start_angle < arc_end_angle {
        let theta = ANGLE_360 * strokes[i % wrap_around] / c;
        let end_angle = if start_angle + theta < arc_end_angle { start_angle + theta } else { arc_end_angle };
        if i % 2 == 0 {
            let dashed = matches!(line_style, LineStyle::DashDot | LineStyle::DashDotDot) && i % wrap_around == 0;
            if dashed || line_style == LineStyle::Dash {
                let mut current_angle = start_angle;
                while current_angle < end_angle {
                    let mut next_angle = current_angle + angle_increment;
                    if next_angle > end_angle {
                        next_angle = end_angle;
                    }
                    stroker(point(current_angle), point(next_angle));
                    current_angle += angle_increment;
                }
            } else {
                stroker(point(start_angle), point(end_angle));
            }
        }
        start_angle = end_angle;
        i += 1;
    }
}
