// Port of KiCad 10.0.8 eeschema/sch_line.cpp, eeschema/sch_junction.cpp, eeschema/sch_no_connect.cpp,
// eeschema/sch_bus_entry.cpp and eeschema/sch_bitmap.cpp (Plot and the values it reads).

use std::collections::HashMap;

use crate::plot::Plotter;
use crate::plot::plotter::FillT;
use crate::geom::box2::Box2I;
use crate::geom::{V2, V2L};
use crate::kiid::Kiid;
use crate::sch::common::{Color, LineStyle, Stroke};
use crate::sch::items::{Bitmap, BusEntry, Junction, Line, LineLayer, NoConnect};
use crate::sch::hop_over::{build_wire_with_hop_shape, HopPiece};
use crate::sch::shape::{Shape, ShapeKind};
use crate::settings::color4d::Color4d;
use crate::settings::layer_ids::*;

use super::shape::{plot_endings, plot_shape, Frame};
use super::{Connectivity, PlotContext, color4d, effective_pen_width};

const DEFAULT_NOCONNECT_SIZE_MILS: i32 = 48;

pub fn line_pen_width(line: &Line, ctx: &PlotContext) -> i32 {
    match line.layer {
        LineLayer::Notes => {
            if line.stroke.width > 0 { line.stroke.width } else { ctx.settings.default_line_width }
        }
        LineLayer::Wire => {
            if line.stroke.width > 0 { line.stroke.width } else { ctx.net_class(line.uuid).wire_width }
        }
        LineLayer::Bus => {
            if line.stroke.width > 0 { line.stroke.width } else { ctx.net_class(line.uuid).bus_width }
        }
    }
}

fn line_layer(line: &Line) -> i32 {
    match line.layer {
        LineLayer::Wire => LAYER_WIRE,
        LineLayer::Bus => LAYER_BUS,
        LineLayer::Notes => LAYER_NOTES,
    }
}

fn line_color(line: &Line, ctx: &PlotContext) -> Color4d {
    let stroke = color4d(line.stroke.color);
    if stroke != Color4d::UNSPECIFIED {
        stroke
    } else if line.layer == LineLayer::Notes {
        Color4d::UNSPECIFIED
    } else {
        ctx.net_class(line.uuid).color.clone()
    }
}

fn line_style(line: &Line, ctx: &PlotContext) -> LineStyle {
    if line.stroke.style != LineStyle::Default {
        line.stroke.style
    } else if line.layer == LineLayer::Notes {
        LineStyle::Solid
    } else {
        ctx.net_class(line.uuid).line_style
    }
}

pub fn line_bbox(line: &Line, ctx: &PlotContext) -> Box2I {
    let width = line_pen_width(line, ctx) / 2;
    let min = V2::new(line.start.x.min(line.end.x) - width, line.start.y.min(line.end.y) - width);
    let max = V2::new(line.start.x.max(line.end.x) + width + 1, line.start.y.max(line.end.y) + width + 1);
    Box2I::new(min, V2L::new(i64::from(max.x - min.x), i64::from(max.y - min.y)))
}

pub fn plot_line_with_hops<'a>(plotter: &mut dyn Plotter, line: &Line, overlapping: impl IntoIterator<Item = &'a Line>, ctx: &PlotContext) {
    let line_width = effective_pen_width(line_pen_width(line, ctx), ctx.render);
    plotter.set_current_line_width(line_width, None);
    let arc_radius = f64::from(ctx.settings.default_line_width) * ctx.settings.hop_over_scale();
    let resolved = line_color(line, ctx);
    let color = Color { r: resolved.r, g: resolved.g, b: resolved.b, a: resolved.a };
    let style = line_style(line, ctx);
    let unconnected = Connectivity { default_net_class: ctx.connectivity.default_net_class.clone(), items: HashMap::new() };
    let unconnected_ctx = PlotContext { connectivity: &unconnected, ..*ctx };
    for piece in build_wire_with_hop_shape(line, overlapping, arc_radius) {
        match piece {
            HopPiece::Segment { start, end } => {
                let copy = Line { start, end, stroke: Stroke { color, style, ..line.stroke }, ..line.clone() };
                plot_line(plotter, &copy, false, &unconnected_ctx);
            }
            HopPiece::Arc { start, mid, end } => {
                let mut arc = Shape::new(ShapeKind::Arc, Kiid::NIL);
                arc.stroke = Stroke { width: line_width, style: LineStyle::Solid, color };
                arc.set_arc_geometry(start, mid, end);
                plot_shape(plotter, &arc, false, ctx, &Frame::schematic(line_layer(line)), 0);
            }
        }
    }
}

pub fn plot_line(plotter: &mut dyn Plotter, line: &Line, background: bool, ctx: &PlotContext) {
    if background {
        return;
    }
    let pen_width = effective_pen_width(line_pen_width(line, ctx), ctx.render);
    let mut color = line_color(line, ctx);
    if color == Color4d::UNSPECIFIED {
        color = ctx.render.layer_color(line_layer(line));
    }
    plotter.set_color(&color);
    plotter.set_current_line_width(pen_width, None);
    plotter.set_dash(pen_width, line_style(line, ctx));
    if let Some((start, end)) = line.ending_body(pen_width) {
        plotter.move_to(start);
        plotter.finish_to(end);
    }
    plotter.set_dash(pen_width, LineStyle::Solid);
    plot_endings(plotter, &line.placed_endings(pen_width), pen_width);
    if !ctx.opts.pdf_property_popups {
        return;
    }
    let net = ctx.net(line.uuid);
    let properties: Vec<String> = match line.layer {
        LineLayer::Wire => super::label::net_menu_entries(net),
        LineLayer::Bus => net.map_or_else(Vec::new, |net| net.members.iter().map(|member| format!("!{member}")).collect()),
        LineLayer::Notes => Vec::new(),
    };
    if !properties.is_empty() {
        let mut bbox = line_bbox(line, ctx);
        bbox.inflate(pen_width * 3, pen_width * 3);
        plotter.hyperlink_menu(bbox, &properties);
    }
}

fn junction_diameter(junction: &Junction, ctx: &PlotContext) -> i32 {
    let net_class = ctx.net_class(junction.uuid);
    let mut diameter =
        if junction.diameter != 0 { junction.diameter } else { ctx.settings.junction_size(&ctx.connectivity.default_net_class) };
    if diameter != 1 {
        diameter = diameter.max((f64::from(net_class.wire_width) * 1.7) as i32);
    }
    (diameter / 2).max(1) * 2
}

pub fn plot_junction(plotter: &mut dyn Plotter, junction: &Junction, background: bool, ctx: &PlotContext) {
    if background {
        return;
    }
    let own = color4d(junction.color);
    let mut color = if own != Color4d::UNSPECIFIED { own } else { ctx.net_class(junction.uuid).color.clone() };
    if color == Color4d::UNSPECIFIED {
        let bus = ctx.net(junction.uuid).is_some_and(|net| net.bus_junction);
        color = ctx.render.layer_color(if bus { LAYER_BUS_JUNCTION } else { LAYER_JUNCTION });
    }
    plotter.set_color(&color);
    plotter.circle(junction.position, junction_diameter(junction, ctx), FillT::FilledShape, 0);
}

pub fn plot_no_connect(plotter: &mut dyn Plotter, no_connect: &NoConnect, background: bool, ctx: &PlotContext) {
    if background {
        return;
    }
    let delta = DEFAULT_NOCONNECT_SIZE_MILS * super::MILS / 2;
    let (x, y) = (no_connect.position.x, no_connect.position.y);
    let pen_width = effective_pen_width(ctx.settings.default_line_width.max(1), ctx.render);
    plotter.set_current_line_width(pen_width, None);
    plotter.set_color(&ctx.render.layer_color(LAYER_NOCONNECT));
    plotter.move_to(V2::new(x - delta, y - delta));
    plotter.finish_to(V2::new(x + delta, y + delta));
    plotter.move_to(V2::new(x + delta, y - delta));
    plotter.finish_to(V2::new(x - delta, y + delta));
}

pub fn bus_entry_pen_width(entry: &BusEntry, ctx: &PlotContext) -> i32 {
    if entry.stroke.width > 0 { entry.stroke.width } else { ctx.net_class(entry.uuid).wire_width }
}

pub fn plot_bus_entry(plotter: &mut dyn Plotter, entry: &BusEntry, background: bool, ctx: &PlotContext) {
    if background {
        return;
    }
    let net_class = ctx.net_class(entry.uuid);
    let stroke = color4d(entry.stroke.color);
    let entry_color = if stroke != Color4d::UNSPECIFIED { stroke } else { net_class.color.clone() };
    let color = if entry_color == Color4d::UNSPECIFIED { ctx.render.layer_color(LAYER_WIRE) } else { entry_color };
    let pen = bus_entry_pen_width(entry, ctx);
    let pen_width = if pen == 0 { ctx.render.default_pen_width() } else { pen }.max(ctx.render.min_pen_width());
    let style = if entry.stroke.style != LineStyle::Default { entry.stroke.style } else { net_class.line_style };
    plotter.set_current_line_width(pen_width, None);
    plotter.set_color(&color);
    plotter.set_dash(pen_width, style);
    plotter.move_to(entry.position);
    plotter.finish_to(entry.position + entry.size);
    plotter.set_dash(pen_width, LineStyle::Solid);
}

pub fn plot_bitmap(plotter: &mut dyn Plotter, bitmap: &Bitmap, background: bool, ctx: &PlotContext) {
    if !background {
        return;
    }
    let Some(mut image) = crate::sch::wx_image::load_for_plot(&bitmap.data).map(|image| crate::sch::wx_image::turned(&image, bitmap.rotation)) else { return };
    image.opacity = bitmap.opacity;
    plotter.set_color(&ctx.render.layer_color(LAYER_NOTES));
    plotter.set_current_line_width(ctx.render.default_pen_width(), None);
    let pixel_size_iu = f64::from(1000 * super::MILS) / f64::from(bitmap.ppi);
    plotter.plot_image(&image, bitmap.position, pixel_size_iu * bitmap.scale);
}
