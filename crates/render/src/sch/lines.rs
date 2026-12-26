// Port of KiCad 10.0.8 eeschema/sch_painter.cpp: draw( SCH_JUNCTION ), draw( SCH_LINE ), draw( SCH_NO_CONNECT ),
// draw( SCH_BUS_ENTRY_BASE ), drawDanglingIndicator and drawLine, with the pen widths, colours and line styles of
// eeschema/sch_line.cpp, eeschema/sch_junction.cpp, eeschema/sch_no_connect.cpp and eeschema/sch_bus_entry.cpp.

use kelvin_engine::geom::eda_angle::EdaAngle;
use kelvin_engine::geom::trigo::calc_arc_center_d;
use kelvin_engine::geom::{V2, V2D};
use kelvin_engine::sch::hop_over::{build_wire_with_hop_shape, HopPiece};
use kelvin_engine::sch::screen::SchItem;
use kelvin_engine::sch::common::LineStyle;
use kelvin_engine::sch::format::mils_to_iu;
use kelvin_engine::sch::items::{BusEntry, Junction, Line, LineLayer, NoConnect};
use kelvin_engine::settings::color4d::Color4d;
use kelvin_engine::settings::layer_ids::*;

use super::shapes::draw_endings;
use super::gal::Prim;
use super::inputs::ItemState;
use super::painter::{color4d, ColorKey, Painter};
use super::settings::{DANGLING_SYMBOL_SIZE, DEFAULT_NOCONNECT_SIZE, UNSELECTED_END_SIZE};
use super::stroke::{stroke, StrokeShape};

#[derive(Clone)]
struct LineDraw<'l> {
    source: Option<&'l Line>,
    start: V2,
    end: V2,
    layer: i32,
    color: Color4d,
    width: f64,
    style: LineStyle,
    start_dangling: bool,
    end_dangling: bool,
    end_flags_set: bool,
}

pub fn line_layer(layer: LineLayer) -> i32 {
    match layer {
        LineLayer::Wire => LAYER_WIRE,
        LineLayer::Bus => LAYER_BUS,
        LineLayer::Notes => LAYER_NOTES,
    }
}

fn specified(color: Color4d, fallback: &Color4d) -> Color4d {
    if color != Color4d::UNSPECIFIED { color } else { fallback.clone() }
}

impl Painter<'_> {
    fn line_pen_width(&self, line: &Line) -> i32 {
        if line.stroke.width > 0 {
            return line.stroke.width;
        }
        let net = self.conn.net(line.uuid);
        match line.layer {
            LineLayer::Wire => net.wire_width,
            LineLayer::Bus => net.bus_width,
            LineLayer::Notes => self.schematic.default_line_width,
        }
    }

    fn line_color(&self, line: &Line) -> Color4d {
        match line.layer {
            LineLayer::Notes => color4d(line.stroke.color),
            _ => specified(color4d(line.stroke.color), &self.conn.net(line.uuid).color),
        }
    }

    fn line_style(&self, line: &Line) -> LineStyle {
        match (line.stroke.style, line.layer) {
            (LineStyle::Default, LineLayer::Notes) => LineStyle::Solid,
            (LineStyle::Default, _) => self.conn.net(line.uuid).line_style,
            (style, _) => style,
        }
    }

    pub fn draw_line(&self, out: &mut Vec<Prim>, item: usize, line: &Line, layer: i32) {
        let state = self.state(line.uuid);
        let shadows = layer == LAYER_SELECTION_SHADOWS;
        let line_layer = line_layer(line.layer);
        let pen = self.effective_pen_width(self.line_pen_width(line), false);
        let (start_dangling, end_dangling) = self.dangling.line_ends(line.uuid);
        if layer == LAYER_OP_VOLTAGES {
            self.draw_line_operating_point(out, item, line);
            return;
        }
        let draw = LineDraw {
            source: Some(line),
            start: line.start,
            end: line.end,
            layer: line_layer,
            color: self.render_color(&ColorKey::Line(self.line_color(line)), line_layer, state, shadows, false, false),
            width: self.line_width(pen, state, shadows),
            style: self.line_style(line),
            start_dangling: line.layer == LineLayer::Wire && start_dangling,
            end_dangling: line.layer == LineLayer::Wire && end_dangling,
            end_flags_set: false,
        };
        self.draw_line_draw(out, item, &draw, state, layer);
    }

    fn draw_line_draw(&self, out: &mut Vec<Prim>, item: usize, line: &LineDraw<'_>, state: ItemState, layer: i32) {
        let shadows = layer == LAYER_SELECTION_SHADOWS;
        let drawing_dangling = layer == LAYER_DANGLING;
        let drawing_highlights = layer == LAYER_NET_COLOR_HIGHLIGHT;
        let highlight_netclass_colors = self.settings.highlight_netclass_colors;
        let wire_or_bus = matches!(line.layer, LAYER_WIRE | LAYER_BUS);
        if layer == LAYER_OP_VOLTAGES {
            return;
        }
        if drawing_highlights && (!highlight_netclass_colors || !wire_or_bus || self.settings.override_item_colors) {
            return;
        }
        if self.settings.is_printing && shadows {
            return;
        }
        if shadows && !(state.brightened || state.selected) {
            return;
        }
        let mut owned = None;
        if highlight_netclass_colors && matches!(layer, LAYER_WIRE | LAYER_BUS) {
            owned = Some(LineDraw { color: self.settings.layer_color(layer), ..line.clone() });
        }
        if drawing_highlights {
            if wire_or_bus && line.color == self.settings.layer_color(line.layer) {
                return;
            }
            let thickness = f64::from(mils_to_iu(f64::from(self.settings.highlight_netclass_colors_thickness_mils)));
            let color = line.color.with_alpha(line.color.a * self.settings.highlight_netclass_colors_alpha);
            owned = Some(LineDraw { color, width: line.width + thickness, ..line.clone() });
        }
        let line = owned.as_ref().unwrap_or(line);
        if drawing_dangling || shadows {
            let selected_end = shadows && state.selected && !line.end_flags_set;
            for (point, dangling) in [(line.start, line.start_dangling), (line.end, line.end_dangling)] {
                if dangling || selected_end {
                    let mut indicator = line.color.clone();
                    if selected_end {
                        indicator = indicator.inverted();
                    }
                    self.draw_dangling_indicator(out, item, layer, point, &indicator, line.width.round() as i32, dangling, shadows, state.brightened);
                }
            }
        }
        if drawing_dangling {
            return;
        }
        let mut gal = self.gal(out, layer, item);
        gal.is_stroke = true;
        gal.is_fill = false;
        gal.stroke_color = line.color.clone();
        gal.line_width = line.width;
        let direct = matches!(line.style, LineStyle::Default | LineStyle::Solid) || shadows;
        let hop_over_scale = self.schematic.hop_over_scale();
        let pieces = match line.source {
            Some(source) if wire_or_bus && hop_over_scale > 0.0 => {
                let lines = self.sheet.items().iter().filter_map(|item| match item {
                    SchItem::Line(other) => Some(other),
                    _ => None,
                });
                build_wire_with_hop_shape(source, lines, f64::from(self.schematic.default_line_width) * hop_over_scale)
            }
            Some(source) => source.ending_body(line.width.round() as i32).map(|(start, end)| HopPiece::Segment { start, end }).into_iter().collect(),
            None => vec![HopPiece::Segment { start: line.start, end: line.end }],
        };
        for piece in pieces {
            match piece {
                HopPiece::Segment { start, end } if direct => gal.draw_line(V2D::from(start), V2D::from(end)),
                HopPiece::Segment { start, end } => stroke(
                    &StrokeShape::Segment(start, end),
                    line.style,
                    line.width.round() as i32,
                    &self.settings.dash_ratios(),
                    &mut |a, b| {
                        let a = if a == b { a + V2::new(1, 1) } else { a };
                        gal.draw_line(V2D::from(a), V2D::from(b));
                    },
                ),
                HopPiece::Arc { start, mid, end } => {
                    let (start, mid, end) = (V2D::from(start), V2D::from(mid), V2D::from(end));
                    let center = calc_arc_center_d(start, mid, end);
                    let start_angle = EdaAngle::from_vector_d(start - center);
                    let mid_angle = EdaAngle::from_vector_d(mid - center);
                    let end_angle = EdaAngle::from_vector_d(end - center);
                    let angle = (mid_angle - start_angle).normalized180() + (end_angle - mid_angle).normalized180();
                    gal.draw_arc(center, (start - center).euclidean_norm(), start_angle, angle);
                }
            }
        }
        if let Some(source) = line.source.filter(|_| !shadows) {
            draw_endings(&mut gal, &source.placed_endings(line.width.round() as i32), line.width, &line.color);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_dangling_indicator(&self, out: &mut Vec<Prim>, item: usize, layer: i32, pos: V2, color: &Color4d, width: i32, dangling: bool, shadows: bool, brightened: bool) {
        if self.settings.is_printing {
            return;
        }
        let size = if dangling { DANGLING_SYMBOL_SIZE } else { UNSELECTED_END_SIZE };
        let width = if dangling { width } else { width / 2 };
        let r = width + mils_to_iu(f64::from(size / 2));
        let mut gal = self.gal(out, layer, item);
        gal.stroke_color = color.brightened(0.3);
        gal.is_stroke = true;
        gal.is_fill = false;
        gal.line_width = if shadows { self.shadow_width(brightened) } else { self.settings.dangling_indicator_thickness() };
        gal.draw_rectangle(V2D::from(pos - V2::new(r, r)), V2D::from(pos + V2::new(r, r)));
    }

    fn junction_radius(&self, junction: &Junction) -> i32 {
        let mut diameter = if junction.diameter != 0 { junction.diameter } else { self.schematic.junction_size() };
        if diameter != 1 {
            diameter = diameter.max((f64::from(self.conn.net(junction.uuid).wire_width) * 1.7) as i32);
        }
        (diameter / 2).max(1)
    }

    pub fn junction_layer(&self, junction: &Junction) -> i32 {
        if self.conn.on_bus.contains(&junction.uuid) { LAYER_BUS_JUNCTION } else { LAYER_JUNCTION }
    }

    pub fn draw_junction(&self, out: &mut Vec<Prim>, item: usize, junction: &Junction, layer: i32) {
        let state = self.state(junction.uuid);
        let shadows = layer == LAYER_SELECTION_SHADOWS;
        if (self.settings.is_printing && shadows) || (shadows && !(state.brightened || state.selected)) {
            return;
        }
        let junction_layer = self.junction_layer(junction);
        let own = specified(color4d(junction.color), &self.conn.net(junction.uuid).color);
        let color = if self.settings.highlight_netclass_colors && layer == junction_layer {
            self.settings.layer_color(junction_layer)
        } else {
            self.render_color(&ColorKey::Line(own), junction_layer, state, shadows, false, false)
        };
        let junction_size = self.junction_radius(junction) * 2 / 2;
        if junction_size > 1 {
            let pen = self.effective_pen_width(0, false);
            let mut gal = self.gal(out, layer, item);
            gal.is_stroke = shadows;
            gal.line_width = self.line_width(pen, state, shadows);
            gal.stroke_color = color.clone();
            gal.is_fill = !shadows;
            gal.fill_color = color;
            gal.draw_circle(V2D::from(junction.position), f64::from(junction_size));
        }
    }

    pub fn draw_no_connect(&self, out: &mut Vec<Prim>, item: usize, no_connect: &NoConnect, layer: i32) {
        let state = self.state(no_connect.uuid);
        let shadows = layer == LAYER_SELECTION_SHADOWS;
        if (self.settings.is_printing && shadows) || (shadows && !(state.brightened || state.selected)) {
            return;
        }
        let pen = self.effective_pen_width(self.schematic.default_line_width.max(1), false);
        let color = self.render_color(&ColorKey::Plain, LAYER_NOCONNECT, state, shadows, false, false);
        let delta = f64::from(mils_to_iu(DEFAULT_NOCONNECT_SIZE).max(self.settings.default_pen_width * 3) / 2);
        let mut gal = self.gal(out, layer, item);
        gal.is_stroke = true;
        gal.line_width = self.line_width(pen, state, shadows);
        gal.stroke_color = color;
        gal.is_fill = false;
        let p = V2D::from(no_connect.position);
        gal.draw_line(p + V2D::new(-delta, -delta), p + V2D::new(delta, delta));
        gal.draw_line(p + V2D::new(-delta, delta), p + V2D::new(delta, -delta));
    }

    pub fn draw_bus_entry(&self, out: &mut Vec<Prim>, item: usize, entry: &BusEntry, layer: i32) {
        let state = self.state(entry.uuid);
        let shadows = layer == LAYER_SELECTION_SHADOWS;
        if self.settings.is_printing && shadows {
            return;
        }
        if shadows && !(state.brightened || state.selected) {
            return;
        }
        let net = self.conn.net(entry.uuid);
        let pen = if entry.stroke.width > 0 { entry.stroke.width } else { net.wire_width };
        let own = specified(color4d(entry.stroke.color), &net.color);
        let color = self.render_color(&ColorKey::Line(own), LAYER_WIRE, state, shadows, false, false);
        let line_pen = self.effective_pen_width(self.effective_pen_width(pen, false), false);
        let line_state = ItemState { selected: state.selected, brightened: state.brightened && !state.selected };
        let style = match entry.stroke.style {
            LineStyle::Default => net.line_style,
            style => style,
        };
        let draw = LineDraw {
            source: None,
            start: entry.position,
            layer: LAYER_WIRE,
            end: entry.position + entry.size,
            color: self.render_color(&ColorKey::Line(color), LAYER_WIRE, line_state, shadows, false, false),
            width: self.line_width(line_pen, line_state, shadows),
            style,
            start_dangling: false,
            end_dangling: false,
            end_flags_set: state.selected,
        };
        self.draw_line_draw(out, item, &draw, line_state, layer);
    }
}
