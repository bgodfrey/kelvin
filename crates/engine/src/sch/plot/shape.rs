// Port of KiCad 10.0.8 eeschema/sch_shape.cpp (SCH_SHAPE::Plot) and eeschema/sch_rule_area.cpp (SCH_RULE_AREA::Plot).

use crate::font;
use crate::geom::util::ki_round;
use crate::geom::{V2, V2D};
use crate::plot::Plotter;
use crate::plot::plotter::FillT;
use crate::sch::common::{FillType, LineStyle};
use crate::sch::items::RuleArea;
use crate::sch::shape::{Shape, ShapeKind};
use crate::sch::symbol::Transform;
use crate::settings::color4d::Color4d;
use crate::settings::layer_ids::*;

use super::{PlotContext, color4d, effective_lib_pen_width, effective_pen_width, transform_coordinate};

pub(in crate::sch) const SCH_MAX_ERROR: i32 = 200;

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
    let points = [start, c1, c2, end].map(|v| font::V2D::new(v.x as f64, v.y as f64)).to_vec();
    font::bezier::flatten(points, SCH_MAX_ERROR as f64).iter().map(|v| V2::new(ki_round(v.x), ki_round(v.y))).collect()
}

pub fn dim(color: &mut Color4d, ctx: &PlotContext, color_mode: bool) {
    let bg = ctx.render.plot_background(color_mode);
    color.desaturate();
    *color = color.mix(&bg, 0.5f32 as f64);
}

pub fn plot_shape(plotter: &mut dyn Plotter, shape: &Shape, background: bool, ctx: &PlotContext, frame: &Frame, body_style: i32) {
    if shape.private {
        return;
    }
    let mut pen_size = frame.pen_width(shape.stroke.width, ctx);
    let pt_list: Vec<V2> = match shape.kind {
        ShapeKind::Poly => shape.points.iter().map(|p| frame.point(*p)).collect(),
        ShapeKind::Bezier => bezier_points(shape.start, shape.bezier_c1, shape.bezier_c2, shape.end).iter().map(|p| frame.point(*p)).collect(),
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
                if !color_mode || color == Color4d::UNSPECIFIED {
                    color = ctx.render.layer_color(frame.layer);
                }
                color.a *= 0.4;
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
        return;
    }
    plotter.set_current_line_width(pen_size, None);
    plotter.set_dash(pen_size, line_style);
    let start = frame.point(shape.start);
    let end = frame.point(shape.end);
    match shape.kind {
        ShapeKind::Arc => {
            let mid = frame.point(shape.arc_mid());
            let d = |v: V2| V2D::new(v.x as f64, v.y as f64);
            plotter.arc_3pt(d(start), d(mid), d(end), fill, pen_size);
        }
        ShapeKind::Circle => {
            let center = frame.point(shape.start);
            plotter.circle(center, shape.radius() * 2, fill, pen_size);
        }
        ShapeKind::Rectangle => plotter.rect(start, end, fill, pen_size, shape.corner_radius),
        ShapeKind::Poly | ShapeKind::Bezier => plotter.plot_poly(&pt_list, fill, pen_size, None),
    }
    plotter.set_dash(pen_size, LineStyle::Solid);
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
