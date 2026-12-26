// Port of KiCad 10.0.8 eeschema/sch_shape.cpp (SCH_SHAPE::Plot) and eeschema/sch_rule_area.cpp (SCH_RULE_AREA::Plot).

use crate::geom::shape_poly_set::ShapePolySet;
use crate::font;
use crate::geom::{V2, V2D};
use crate::plot::Plotter;
use crate::plot::plotter::FillT;
use crate::sch::common::{FillType, LineStyle};
use crate::sch::items::RuleArea;
use crate::sch::shape::{Shape, ShapeKind};
use crate::sch::symbol::Transform;
use crate::settings::color4d::Color4d;
use crate::settings::layer_ids::*;

use crate::pcb::line_ending::{EndingStyle, PlacedEnding};
use crate::plot::PlotFormat;
use crate::sch::line_ending::has_endings;
use super::{PlotContext, color4d, effective_lib_pen_width, effective_pen_width, transform_coordinate};

pub(in crate::sch) const SCH_MAX_ERROR: i32 = 200;
const LIB_DEFAULT_LINE_WIDTH: i32 = 6 * 254;

#[derive(Debug, Clone, Copy)]
pub struct Frame {
    pub transform: Transform,
    pub offset: V2,
    pub layer: i32,
    pub in_lib_symbol: bool,
    pub dimmed: bool,
}

impl Frame {
    pub fn schematic(layer: i32) -> Frame {
        Frame { transform: Transform::IDENTITY, offset: V2::ZERO, layer, in_lib_symbol: false, dimmed: false }
    }

    pub fn point(&self, point: V2) -> V2 {
        transform_coordinate(&self.transform, point) + self.offset
    }

    pub fn pen_width(&self, width: i32, ctx: &PlotContext) -> i32 {
        if self.in_lib_symbol { effective_lib_pen_width(width, ctx.render) } else { effective_pen_width(width, ctx.render) }
    }
}

pub fn fill_t(kind: FillType) -> FillT {
    match kind {
        FillType::None => FillT::NoFill,
        FillType::Outline => FillT::FilledShape,
        FillType::Background => FillT::FilledWithBgBodycolor,
        FillType::Color => FillT::FilledWithColor,
        FillType::Hatch => FillT::Hatch,
        FillType::ReverseHatch => FillT::ReverseHatch,
        FillType::CrossHatch => FillT::CrossHatch,
    }
}

pub fn bezier_points(start: V2, c1: V2, c2: V2, end: V2) -> Vec<V2> {
    font::bezier::cubic_points([start, c1, c2, end], SCH_MAX_ERROR)
}

pub fn dim(color: &mut Color4d, ctx: &PlotContext, color_mode: bool) {
    let bg = ctx.render.plot_background(color_mode);
    color.desaturate();
    *color = color.mix(&bg, f64::from(0.5f32));
}

pub fn plot_shape(plotter: &mut dyn Plotter, shape: &Shape, background: bool, ctx: &PlotContext, frame: &Frame, body_style: i32) {
    if shape.private {
        return;
    }
    let mut pen_size = frame.pen_width(shape.stroke.width, ctx);
    let pt_list: Vec<V2> = match shape.kind {
        ShapeKind::Poly => shape.points.iter().map(|p| frame.point(*p)).collect(),
        ShapeKind::Bezier => bezier_points(shape.start, shape.bezier_c1, shape.bezier_c2, shape.end).iter().map(|p| frame.point(*p)).collect(),
        ShapeKind::Ellipse | ShapeKind::EllipseArc => {
            let mut points: Vec<V2> = shape.ellipse.polyline(shape.kind == ShapeKind::EllipseArc, SCH_MAX_ERROR).iter().map(|p| frame.point(*p)).collect();
            if shape.kind == ShapeKind::Ellipse {
                points.extend(points.first().copied());
            }
            points
        }
        _ => Vec::new(),
    };
    let color_mode = plotter.color_mode();
    let mut color = color4d(shape.stroke.color);
    let mut line_style = shape.stroke.style;
    let mut fill = fill_t(shape.fill.kind);
    if background {
        match fill {
            FillT::FilledShape => return,
            FillT::Hatch | FillT::ReverseHatch | FillT::CrossHatch => {
                let kicad11 = ctx.screen().kicad11.is_some();
                if kicad11 {
                    color = color4d(shape.fill.color);
                }
                if !color_mode || color == Color4d::UNSPECIFIED {
                    color = ctx.render.layer_color(frame.layer);
                }
                if !kicad11 {
                    color.a *= 0.4;
                }
            }
            FillT::FilledWithColor => {
                if !color_mode && pen_size > 0 {
                    return;
                }
                color = color4d(shape.fill.color);
                if color == Color4d::UNSPECIFIED {
                    color = ctx.render.layer_color(frame.layer);
                }
            }
            FillT::FilledWithBgBodycolor => {
                if !color_mode {
                    return;
                }
                color = ctx.render.layer_color(LAYER_DEVICE_BACKGROUND);
            }
            FillT::NoFill => return,
        }
        pen_size = 0;
        line_style = LineStyle::Solid;
    } else {
        if !color_mode || color == Color4d::UNSPECIFIED {
            color = ctx.render.layer_color(frame.layer);
        }
        if line_style == LineStyle::Default {
            line_style = LineStyle::Solid;
        }
        fill = if fill == FillT::FilledShape { fill } else { FillT::NoFill };
        pen_size = if body_style == -1 { 0 } else { frame.pen_width(shape.stroke.width, ctx) };
    }
    if frame.dimmed {
        dim(&mut color, ctx, color_mode);
    }
    plotter.set_color(&color);
    if background && matches!(fill, FillT::Hatch | FillT::ReverseHatch | FillT::CrossHatch) {
        plot_hatching(plotter, shape, fill, ctx, frame);
        return;
    }
    plotter.set_current_line_width(pen_size, None);
    plotter.set_dash(pen_size, line_style);
    if has_endings(&shape.endings) {
        let mut placed = shape.with_points(|p| frame.point(p));
        if shape.kind == ShapeKind::EllipseArc {
            placed.points = pt_list;
        }
        plot_open_shape(plotter, &placed, fill, pen_size);
        return;
    }
    let start = frame.point(shape.start);
    let end = frame.point(shape.end);
    match shape.kind {
        ShapeKind::Arc => {
            let mid = frame.point(shape.arc_mid());
            let d = |v: V2| V2D::new(f64::from(v.x), f64::from(v.y));
            plotter.arc_3pt(d(start), d(mid), d(end), fill, pen_size);
        }
        ShapeKind::Circle => {
            let center = frame.point(shape.start);
            plotter.circle(center, shape.radius() * 2, fill, pen_size);
        }
        ShapeKind::Rectangle => plotter.rect(start, end, fill, pen_size, shape.corner_radius),
        ShapeKind::Poly | ShapeKind::Bezier | ShapeKind::Ellipse | ShapeKind::EllipseArc => plotter.plot_poly(&pt_list, fill, pen_size, None),
    }
    plotter.set_dash(pen_size, LineStyle::Solid);
}

fn plot_hatching(plotter: &mut dyn Plotter, shape: &Shape, fill: FillT, ctx: &PlotContext, frame: &Frame) {
    let effective = match shape.stroke.width {
        width @ 1.. => width,
        0 if frame.in_lib_symbol => LIB_DEFAULT_LINE_WIDTH,
        0 => ctx.settings.default_line_width,
        _ => 0,
    };
    let line_width = effective / 2;
    let kicad11 = ctx.screen().kicad11.is_some();
    let mut eda = shape.to_eda();
    eda.fill = match fill {
        FillT::Hatch => crate::pcb::shape::FillType::Hatch,
        FillT::ReverseHatch => crate::pcb::shape::FillType::ReverseHatch,
        _ => crate::pcb::shape::FillType::CrossHatch,
    };
    if let Some(outline) = eda.poly.first_mut().and_then(|polygon| polygon.first_mut()) {
        outline.closed = kicad11 && shape.points.len() > 2;
    }
    let hatching = eda.hatching_sized(line_width, line_width * 40, kicad11, &ShapePolySet::new(), SCH_MAX_ERROR);
    for polygon in hatching.cpolygons() {
        let Some(outline) = polygon.first() else { continue };
        let mut points: Vec<V2> = outline.cpoints().to_vec();
        if kicad11 {
            points.iter_mut().for_each(|point| *point = frame.point(*point));
        }
        points.extend(points.first().copied());
        plotter.plot_poly(&points, FillT::FilledShape, 0, None);
    }
}

fn plot_open_shape(plotter: &mut dyn Plotter, shape: &Shape, fill: FillT, pen_size: i32) {
    if let Some(body) = shape.ending_body(pen_size) {
        let d = |v: V2| V2D::new(f64::from(v.x), f64::from(v.y));
        match body.kind {
            ShapeKind::Arc => plotter.arc_3pt(d(body.start), d(body.arc_mid()), d(body.end), fill, pen_size),
            ShapeKind::Bezier if plotter.plotter_type() == PlotFormat::Svg => plotter.bezier_curve(body.start, body.bezier_c1, body.bezier_c2, body.end, SCH_MAX_ERROR, pen_size),
            ShapeKind::Bezier => plotter.plot_poly(&bezier_points(body.start, body.bezier_c1, body.bezier_c2, body.end), fill, pen_size, None),
            _ => plotter.plot_poly(&body.points, fill, pen_size, None),
        }
    }
    plotter.set_dash(pen_size, LineStyle::Solid);
    plot_endings(plotter, &shape.placed_endings(pen_size), pen_size);
}

pub(super) fn plot_endings(plotter: &mut dyn Plotter, endings: &[PlacedEnding], pen_size: i32) {
    for placed in endings {
        let polygon = placed.ending.polygon(placed.point, placed.tangent, pen_size);
        let stroke = placed.ending.stroke_width;
        if placed.ending.style == EndingStyle::ArrowOpen {
            plotter.plot_poly(&polygon, FillT::NoFill, if stroke > 0 { stroke } else { pen_size }, None);
        } else {
            plotter.plot_poly(&polygon, FillT::FilledShape, stroke.max(0), None);
        }
    }
}

pub fn plot_sch_shape(plotter: &mut dyn Plotter, shape: &Shape, background: bool, ctx: &PlotContext) {
    plot_shape(plotter, shape, background, ctx, &Frame::schematic(LAYER_NOTES), 0);
}

pub fn plot_rule_area(plotter: &mut dyn Plotter, area: &RuleArea, background: bool, ctx: &PlotContext) {
    let shape = &area.polyline;
    if shape.private {
        return;
    }
    if shape.kind != ShapeKind::Poly {
        plot_shape(plotter, shape, background, ctx, &Frame::schematic(LAYER_RULE_AREAS), 0);
        return;
    }
    let Some(first) = shape.points.first() else { return };
    let mut pt_list = shape.points.clone();
    pt_list.push(*first);
    let color_mode = plotter.color_mode();
    let mut color = color4d(shape.stroke.color);
    let mut line_style = shape.stroke.style;
    let mut fill = fill_t(shape.fill.kind);
    let pen_size;
    if background {
        if !color_mode {
            return;
        }
        match fill {
            FillT::FilledWithColor => color = color4d(shape.fill.color),
            FillT::FilledWithBgBodycolor => color = ctx.render.layer_color(LAYER_DEVICE_BACKGROUND),
            _ => return,
        }
        pen_size = 0;
        line_style = LineStyle::Solid;
    } else {
        if !color_mode || color == Color4d::UNSPECIFIED {
            color = ctx.render.layer_color(LAYER_RULE_AREAS);
        }
        if line_style == LineStyle::Default {
            line_style = LineStyle::Solid;
        }
        fill = if fill == FillT::FilledShape { fill } else { FillT::NoFill };
        pen_size = effective_pen_width(shape.stroke.width, ctx.render);
    }
    plotter.set_color(&color);
    plotter.set_current_line_width(pen_size, None);
    plotter.set_dash(pen_size, line_style);
    plotter.plot_poly(&pt_list, fill, pen_size, None);
    plotter.set_dash(pen_size, LineStyle::Solid);
}
