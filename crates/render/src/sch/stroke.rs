// Port of KiCad 10.0.8 common/stroke_params.cpp (STROKE_PARAMS::Stroke) and common/render_settings.cpp (dash, dot
// and gap lengths).

use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::geom::eda_angle::EdaAngle;
use kelvin_engine::geom::geometry_utils::clip_line;
use kelvin_engine::geom::util::ki_round;
use kelvin_engine::geom::{V2, V2D};
use kelvin_engine::sch::common::LineStyle;

pub enum StrokeShape {
    Segment(V2, V2),
    Chain(Vec<V2>),
    Arc { center: V2, start: V2, end: V2 },
}

pub struct DashRatios {
    pub dash: f64,
    pub gap: f64,
}

const CORRECTION: f64 = 1.0;

impl DashRatios {
    fn dash_length(&self, width: i32) -> f64 {
        (self.dash - CORRECTION).max(1.0) * f64::from(width)
    }

    fn dot_length(&self, width: i32) -> f64 {
        (1.0 - CORRECTION).max(0.2) * f64::from(width)
    }

    fn gap_length(&self, width: i32) -> f64 {
        (self.gap + CORRECTION).max(1.0) * f64::from(width)
    }
}

pub fn stroke(shape: &StrokeShape, style: LineStyle, width: i32, ratios: &DashRatios, stroker: &mut dyn FnMut(V2, V2)) {
    let mut strokes = [f64::from(width); 6];
    let wrap_around = match style {
        LineStyle::Dash => {
            strokes[0] = ratios.dash_length(width);
            strokes[1] = ratios.gap_length(width);
            2
        }
        LineStyle::Dot => {
            strokes[0] = ratios.dot_length(width);
            strokes[1] = ratios.gap_length(width);
            2
        }
        LineStyle::DashDot => {
            strokes[0] = ratios.dash_length(width);
            strokes[1] = ratios.gap_length(width);
            strokes[2] = ratios.dot_length(width);
            strokes[3] = ratios.gap_length(width);
            4
        }
        LineStyle::DashDotDot => {
            strokes[0] = ratios.dash_length(width);
            strokes[1] = ratios.gap_length(width);
            strokes[2] = ratios.dot_length(width);
            strokes[3] = ratios.gap_length(width);
            strokes[4] = ratios.dot_length(width);
            strokes[5] = ratios.gap_length(width);
            6
        }
        LineStyle::Solid | LineStyle::Default => unreachable!("only patterned lines are stroked"),
    };
    let round = |p: V2D| V2::new(ki_round(p.x), ki_round(p.y));
    match shape {
        StrokeShape::Chain(points) => {
            let pattern_length: f64 = strokes[..wrap_around].iter().sum();
            if pattern_length <= 0.0 {
                return;
            }
            let mut element = 0;
            let mut remaining = strokes[0];
            for &[a, b] in points.array_windows() {
                let seg = V2D::from(b - a);
                let seg_length = seg.euclidean_norm();
                if seg_length == 0.0 {
                    continue;
                }
                let step = seg / seg_length;
                let mut start = V2D::from(a);
                let mut walked = 0.0;
                while walked < seg_length {
                    let length = remaining.min(seg_length - walked);
                    let next = start + step * length;
                    if element % 2 == 0 {
                        stroker(round(start), round(next));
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
        StrokeShape::Segment(a, b) => {
            let mut start = V2D::from(*a);
            let end = V2D::from(*b);
            let mut clip = Box2I::from_size(*a, V2::new(ki_round(end.x - start.x), ki_round(end.y - start.y)));
            clip.normalize();
            let theta = (end.y - start.y).atan2(end.x - start.x);
            for i in 0..10000 {
                let next = V2D::new(start.x + strokes[i % wrap_around] * theta.cos(), start.y + strokes[i % wrap_around] * theta.sin());
                let mut a = round(start);
                let mut b = round(next);
                if clip_line(&clip, &mut a.x, &mut a.y, &mut b.x, &mut b.y) {
                    break;
                } else if i % 2 == 0 {
                    stroker(a, b);
                }
                start = next;
            }
        }
        StrokeShape::Arc { center, start, end } => {
            let r = V2D::from(*start - *center).euclidean_norm();
            let circumference = 2.0 * std::f64::consts::PI * r;
            let mut start_angle = EdaAngle::from_vector_d(V2D::from(*start - *center));
            let mut arc_end_angle = EdaAngle::from_vector_d(V2D::from(*end - *center));
            if arc_end_angle == start_angle {
                arc_end_angle = start_angle + EdaAngle::degrees(360.0);
            }
            if start_angle > arc_end_angle {
                if arc_end_angle < EdaAngle::degrees(0.0) {
                    arc_end_angle = arc_end_angle.normalized();
                } else {
                    start_angle = start_angle.normalized() - EdaAngle::degrees(360.0);
                }
            }
            let increment = EdaAngle::degrees(0.5);
            let at = |angle: EdaAngle| V2::new(center.x + ki_round(r * angle.cos()), center.y + ki_round(r * angle.sin()));
            let mut i = 0;
            while i < 10000 && start_angle < arc_end_angle {
                let theta = EdaAngle::degrees(360.0) * strokes[i % wrap_around] / circumference;
                let end_angle = if start_angle + theta < arc_end_angle { start_angle + theta } else { arc_end_angle };
                if i % 2 == 0 {
                    let solid = matches!(style, LineStyle::DashDot | LineStyle::DashDotDot) && i % wrap_around == 0;
                    if solid || style == LineStyle::Dash {
                        let mut current = start_angle;
                        while current < end_angle {
                            let mut next = current + increment;
                            if next > end_angle {
                                next = end_angle;
                            }
                            stroker(at(current), at(next));
                            current += increment;
                        }
                    } else {
                        stroker(at(start_angle), at(end_angle));
                    }
                }
                start_angle = end_angle;
                i += 1;
            }
        }
    }
}
