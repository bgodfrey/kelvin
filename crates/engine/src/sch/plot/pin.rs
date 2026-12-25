// Port of KiCad 10.0.8 eeschema/sch_pin.cpp (Plot, PlotPinType, PlotPinTexts, PinDrawOrient, FormatStackedPinForDisplay).

use crate::font::{self, Angle, Font, TextAttributes};
use crate::geom::V2;
use crate::geom::util::ki_round;
use crate::plot::Plotter;
use crate::plot::plotter::FillT;
use crate::sch::lib_symbol::{LibSymbol, Pin, PinOrientation, PinShape, PinType};
use crate::sch::bounding_box::pin_draw_orient;
use crate::sch::symbol::Transform;
use crate::settings::color4d::Color4d;
use crate::settings::layer_ids::*;

use super::shape::dim;
use super::{MILS, PlotContext, effective_lib_pen_width, transform_coordinate};

const PIN_TEXT_MARGIN_MILS: i32 = 4;
const TARGET_PIN_RADIUS: i32 = 15 * MILS;

pub struct PlotPin<'a> {
    pub pin: &'a Pin,
    pub name: String,
    pub kind: PinType,
    pub shape: PinShape,
}

fn internal_pin_deco_size(pin: &Pin, ctx: &PlotContext) -> i32 {
    if ctx.render.pin_symbol_size != 0 {
        return ctx.render.pin_symbol_size;
    }
    if pin.name_text_size != 0 { pin.name_text_size / 2 } else { pin.number_text_size / 2 }
}

fn external_pin_deco_size(pin: &Pin, ctx: &PlotContext) -> i32 {
    if ctx.render.pin_symbol_size != 0 {
        return ctx.render.pin_symbol_size;
    }
    pin.number_text_size / 2
}

pub fn plot_pin(plotter: &mut dyn Plotter, pin: &PlotPin, symbol: &LibSymbol, transform: &Transform, offset: V2, dimmed: bool, ctx: &PlotContext) {
    if !pin.pin.visible && !ctx.render.show_hidden_pins {
        return;
    }
    let orient = pin_draw_orient(pin.pin.orientation, transform);
    let pos = transform_coordinate(transform, pin.pin.position) + offset;
    plot_pin_type(plotter, pin, pos, orient, dimmed, ctx);
    plot_pin_texts(plotter, pin, pos, orient, symbol.pin_name_offset, symbol.show_pin_numbers, symbol.show_pin_names, transform, dimmed, ctx);
}

fn plot_pin_type(plotter: &mut dyn Plotter, plot_pin: &PlotPin, position: V2, orientation: PinOrientation, dimmed: bool, ctx: &PlotContext) {
    let pin = plot_pin.pin;
    let mut color = ctx.render.layer_color(LAYER_PIN);
    let pen_width = effective_lib_pen_width(0, ctx.render);
    let pin_length = pin.length;
    if dimmed {
        dim(&mut color, ctx, plotter.color_mode());
    }
    plotter.set_color(&color);
    plotter.set_current_line_width(pen_width, None);
    let (mut map_x1, mut map_y1) = (0, 0);
    let (mut x1, mut y1) = (position.x, position.y);
    match orientation {
        PinOrientation::Up => {
            y1 = position.y - pin_length;
            map_y1 = 1;
        }
        PinOrientation::Down => {
            y1 = position.y + pin_length;
            map_y1 = -1;
        }
        PinOrientation::Left => {
            x1 = position.x - pin_length;
            map_x1 = 1;
        }
        PinOrientation::Right => {
            x1 = position.x + pin_length;
            map_x1 = -1;
        }
    }
    let p = V2::new;
    let shape = plot_pin.shape;
    if matches!(shape, PinShape::Inverted | PinShape::InvertedClock) {
        let radius = external_pin_deco_size(pin, ctx);
        plotter.circle(p(map_x1 * radius + x1, map_y1 * radius + y1), radius * 2, FillT::NoFill, pen_width);
        plotter.move_to(p(map_x1 * radius * 2 + x1, map_y1 * radius * 2 + y1));
        plotter.finish_to(position);
    } else if shape == PinShape::FallingEdgeClock {
        let deco_size = internal_pin_deco_size(pin, ctx);
        if map_y1 == 0 {
            plotter.move_to(p(x1, y1 + deco_size));
            plotter.line_to(p(x1 + map_x1 * deco_size * 2, y1));
            plotter.finish_to(p(x1, y1 - deco_size));
        } else {
            plotter.move_to(p(x1 + deco_size, y1));
            plotter.line_to(p(x1, y1 + map_y1 * deco_size * 2));
            plotter.finish_to(p(x1 - deco_size, y1));
        }
        plotter.move_to(p(map_x1 * deco_size * 2 + x1, map_y1 * deco_size * 2 + y1));
        plotter.finish_to(position);
    } else {
        plotter.move_to(p(x1, y1));
        plotter.finish_to(position);
    }
    if matches!(shape, PinShape::Clock | PinShape::InvertedClock | PinShape::ClockLow) {
        let deco_size = internal_pin_deco_size(pin, ctx);
        if map_y1 == 0 {
            plotter.move_to(p(x1, y1 + deco_size));
            plotter.line_to(p(x1 - map_x1 * deco_size * 2, y1));
            plotter.finish_to(p(x1, y1 - deco_size));
        } else {
            plotter.move_to(p(x1 + deco_size, y1));
            plotter.line_to(p(x1, y1 - map_y1 * deco_size * 2));
            plotter.finish_to(p(x1 - deco_size, y1));
        }
    }
    if matches!(shape, PinShape::InputLow | PinShape::ClockLow) {
        let deco_size = external_pin_deco_size(pin, ctx);
        if map_y1 == 0 {
            plotter.move_to(p(x1 + map_x1 * deco_size * 2, y1));
            plotter.line_to(p(x1 + map_x1 * deco_size * 2, y1 - deco_size * 2));
            plotter.finish_to(p(x1, y1));
        } else {
            plotter.move_to(p(x1, y1 + map_y1 * deco_size * 2));
            plotter.line_to(p(x1 - deco_size * 2, y1 + map_y1 * deco_size * 2));
            plotter.finish_to(p(x1, y1));
        }
    }
    if shape == PinShape::OutputLow {
        let symbol_size = external_pin_deco_size(pin, ctx);
        if map_y1 == 0 {
            plotter.move_to(p(x1, y1 - symbol_size * 2));
            plotter.finish_to(p(x1 + map_x1 * symbol_size * 2, y1));
        } else {
            plotter.move_to(p(x1 - symbol_size * 2, y1));
            plotter.finish_to(p(x1, y1 + map_y1 * symbol_size * 2));
        }
    } else if shape == PinShape::NonLogic {
        let deco_size = external_pin_deco_size(pin, ctx);
        plotter.move_to(p(x1 - (map_x1 + map_y1) * deco_size, y1 - (map_y1 - map_x1) * deco_size));
        plotter.finish_to(p(x1 + (map_x1 + map_y1) * deco_size, y1 + (map_y1 - map_x1) * deco_size));
        plotter.move_to(p(x1 - (map_x1 - map_y1) * deco_size, y1 - (map_y1 + map_x1) * deco_size));
        plotter.finish_to(p(x1 + (map_x1 - map_y1) * deco_size, y1 + (map_y1 + map_x1) * deco_size));
    }
    if plot_pin.kind == PinType::Nc {
        let deco_size = TARGET_PIN_RADIUS;
        let (ex1, ey1) = (position.x, position.y);
        plotter.move_to(p(ex1 - deco_size, ey1 - deco_size));
        plotter.finish_to(p(ex1 + deco_size, ey1 + deco_size));
        plotter.move_to(p(ex1 + deco_size, ey1 - deco_size));
        plotter.finish_to(p(ex1 - deco_size, ey1 + deco_size));
    }
}

pub fn wx_string_split(text: &str, splitter: char) -> Vec<String> {
    let mut parts: Vec<String> = text.split(splitter).map(String::from).collect();
    if parts.last().is_some_and(String::is_empty) {
        parts.pop();
    }
    parts
}

pub(crate) fn format_stacked_pin_for_display(number: &str, pin_length: i32, text_size: i32, font: &Font, metrics: &font::Metrics) -> String {
    if !number.starts_with('[') || !number.ends_with(']') {
        return number.to_string();
    }
    let max_pin_text_width = pin_length.max(50 * MILS);
    let pen_width = font::text::pen_size_for_normal(text_size);
    let extents = font.string_boundary_limits(number, V2::new(text_size, text_size), pen_width, false, false, metrics);
    if extents.x <= max_pin_text_width {
        return number.to_string();
    }
    let inner = &number[1..number.len() - 1];
    let parts = wx_string_split(inner, ',');
    if parts.is_empty() {
        return number.to_string();
    }
    let lines: Vec<&str> = parts.iter().map(|part| part.trim_matches([' ', '\t', '\r', '\n'])).collect();
    format!("[{}]", lines.join("\n"))
}

fn stacked_text_side_flipped(orientation: PinOrientation, transform: &Transform) -> bool {
    let rule_side = |orient: PinOrientation| -> V2 {
        if matches!(orient, PinOrientation::Up | PinOrientation::Down) { V2::new(-1, 0) } else { V2::new(0, -1) }
    };
    let mapped = transform_coordinate(transform, rule_side(orientation));
    let drawn = rule_side(pin_draw_orient(orientation, transform));
    mapped == V2::new(-drawn.x, -drawn.y)
}

struct TextPlot<'a> {
    font: Font,
    metrics: &'a font::Metrics,
}

impl TextPlot<'_> {
    #[allow(clippy::too_many_arguments)]
    fn simple(&self, plotter: &mut dyn Plotter, x: i32, y: i32, vertical: bool, halign: font::HAlign, valign: font::VAlign, text: &str, size: i32, pen_width: i32, color: &Color4d) {
        let attributes = TextAttributes {
            stroke_width: pen_width,
            angle: Angle::from_degrees(if vertical { 90.0 } else { 0.0 }),
            size: V2::new(size, size),
            halign,
            valign,
            multiline: false,
            ..TextAttributes::default()
        };
        plotter.plot_text(V2::new(x, y), color, text, &attributes, Some(self.font.clone()), self.metrics, None);
    }
}

#[allow(clippy::too_many_arguments)]
fn plot_pin_texts(
    plotter: &mut dyn Plotter,
    plot_pin: &PlotPin,
    pin_pos: V2,
    pin_orient: PinOrientation,
    text_inside: i32,
    mut draw_pin_num: bool,
    mut draw_pin_name: bool,
    transform: &Transform,
    dimmed: bool,
    ctx: &PlotContext,
) {
    use font::{HAlign, VAlign};
    let pin = plot_pin.pin;
    let metrics = &font::Metrics::DEFAULT;
    let text = TextPlot { font: font::get_font(ctx.render.default_font(), false, false, &[]), metrics };
    let name = plot_pin.name.as_str();
    let mut number = pin.number.clone();
    if draw_pin_num && !number.is_empty() {
        number = format_stacked_pin_for_display(&number, pin.length, pin.number_text_size, &text.font, metrics);
    }
    if name.is_empty() || pin.name_text_size == 0 {
        draw_pin_name = false;
    }
    if number.is_empty() || pin.number_text_size == 0 {
        draw_pin_num = false;
    }
    if !draw_pin_num && !draw_pin_name {
        return;
    }
    let name_pen_width = ctx.render.default_pen_width();
    let num_pen_width = ctx.render.default_pen_width();
    let pin_text_offset = ki_round(24.0 * ctx.render.text_offset_ratio) * MILS;
    let name_offset = pin_text_offset + PIN_TEXT_MARGIN_MILS * MILS + name_pen_width;
    let num_offset = pin_text_offset + PIN_TEXT_MARGIN_MILS * MILS + num_pen_width;
    let mut name_color = ctx.render.layer_color(LAYER_PINNAM);
    let mut num_color = ctx.render.layer_color(LAYER_PINNUM);
    if dimmed {
        dim(&mut name_color, ctx, plotter.color_mode());
        dim(&mut num_color, ctx, plotter.color_mode());
    }
    let (mut x1, mut y1) = (pin_pos.x, pin_pos.y);
    match pin_orient {
        PinOrientation::Up => y1 -= pin.length,
        PinOrientation::Down => y1 += pin.length,
        PinOrientation::Left => x1 -= pin.length,
        PinOrientation::Right => x1 += pin.length,
    }
    let flip_stacked = number.contains('\n') && stacked_text_side_flipped(pin.orientation, transform);
    let number_size = pin.number_text_size;
    let name_size = pin.name_text_size;
    let multi_line = |plotter: &mut dyn Plotter, mut anchor_x: i32, mut anchor_y: i32, vertical: bool, mut valign: VAlign, allow_flip: bool| {
        if !number.starts_with('[') || !number.ends_with(']') || !number.contains('\n') {
            text.simple(plotter, anchor_x, anchor_y, vertical, HAlign::Center, valign, &number, number_size, num_pen_width, &num_color);
            return;
        }
        let content = &number[1..number.len() - 1];
        let lines = wx_string_split(content, '\n');
        if lines.len() <= 1 {
            text.simple(plotter, anchor_x, anchor_y, vertical, HAlign::Center, valign, content, number_size, num_pen_width, &num_color);
            return;
        }
        let text_size = number_size;
        let line_spacing = ki_round(f64::from(text_size) * 1.3);
        let num_lines = lines.len() as i32;
        if allow_flip && flip_stacked {
            if vertical {
                anchor_x = 2 * pin_pos.x - anchor_x;
            } else {
                anchor_y = 2 * pin_pos.y - anchor_y;
            }
            valign = valign.flipped();
        }
        let mut first_line_centre = match valign {
            VAlign::Bottom => -(2 * num_lines - 1) * line_spacing / 2,
            VAlign::Top => line_spacing / 2,
            VAlign::Center => -(num_lines - 1) * line_spacing / 2,
        };
        first_line_centre += if vertical { anchor_x } else { anchor_y };
        let mut max_line_width = 0;
        for (i, line) in lines.iter().enumerate() {
            let line = line.trim_matches([' ', '\t', '\r', '\n']);
            let extents = text.font.string_boundary_limits(line, V2::new(text_size, text_size), font::text::pen_size_for_normal(text_size), false, false, metrics);
            max_line_width = max_line_width.max(extents.x);
            let stack = first_line_centre + i as i32 * line_spacing;
            let (lx, ly) = if vertical { (stack, anchor_y) } else { (anchor_x, stack) };
            text.simple(plotter, lx, ly, vertical, HAlign::Center, VAlign::Center, line, text_size, num_pen_width, &num_color);
        }
        let brace_width = text_size / 3;
        let plot_brace = |plotter: &mut dyn Plotter, top: V2, bottom: V2, left_or_top: bool| {
            let mid = V2::new((top.x + bottom.x) / 2, (top.y + bottom.y) / 2);
            let (p1, p5) = (top, bottom);
            let (mut p2, mut p3, mut p4) = (top, mid, bottom);
            let offset = if left_or_top { -brace_width } else { brace_width };
            if vertical {
                p2.y += offset / 2;
                p3.y += offset;
                p4.y += offset / 2;
            } else {
                p2.x += offset / 2;
                p3.x += offset;
                p4.x += offset / 2;
            }
            for (a, b) in [(p1, p2), (p2, p3), (p3, p4), (p4, p5)] {
                plotter.move_to(a);
                plotter.finish_to(b);
            }
        };
        plotter.set_current_line_width(num_pen_width, None);
        let extra_height = text_size / 3;
        let brace_spacing = max_line_width / 2 + brace_width;
        let block_span = (num_lines - 1) * line_spacing;
        if vertical {
            let brace_start = V2::new(first_line_centre - 2 * extra_height, anchor_y);
            let brace_end = V2::new(first_line_centre + block_span, anchor_y);
            plot_brace(plotter, brace_start - V2::new(0, brace_spacing), brace_end - V2::new(0, brace_spacing), true);
            plot_brace(plotter, brace_start + V2::new(0, brace_spacing), brace_end + V2::new(0, brace_spacing), false);
        } else {
            let brace_start = V2::new(anchor_x, first_line_centre - 2 * extra_height);
            let brace_end = V2::new(anchor_x, first_line_centre + block_span);
            plot_brace(plotter, brace_start - V2::new(brace_spacing, 0), brace_end - V2::new(brace_spacing, 0), true);
            plot_brace(plotter, brace_start + V2::new(brace_spacing, 0), brace_end + V2::new(brace_spacing, 0), false);
        }
    };
    let horizontal = matches!(pin_orient, PinOrientation::Left | PinOrientation::Right);
    if text_inside != 0 {
        if horizontal {
            if draw_pin_name {
                if pin_orient == PinOrientation::Right {
                    text.simple(plotter, x1 + text_inside, y1, false, HAlign::Left, VAlign::Center, name, name_size, name_pen_width, &name_color);
                } else {
                    text.simple(plotter, x1 - text_inside, y1, false, HAlign::Right, VAlign::Center, name, name_size, name_pen_width, &name_color);
                }
            }
            if draw_pin_num {
                multi_line(plotter, (x1 + pin_pos.x) / 2, y1 - num_offset, false, VAlign::Bottom, true);
            }
        } else if pin_orient == PinOrientation::Down {
            if draw_pin_name {
                text.simple(plotter, x1, y1 + text_inside, true, HAlign::Right, VAlign::Center, name, name_size, name_pen_width, &name_color);
            }
            if draw_pin_num {
                multi_line(plotter, x1 - num_offset, (y1 + pin_pos.y) / 2, true, VAlign::Bottom, true);
            }
        } else {
            if draw_pin_name {
                text.simple(plotter, x1, y1 - text_inside, true, HAlign::Left, VAlign::Center, name, name_size, name_pen_width, &name_color);
            }
            if draw_pin_num {
                multi_line(plotter, x1 - num_offset, (y1 + pin_pos.y) / 2, true, VAlign::Bottom, true);
            }
        }
    } else if horizontal {
        if draw_pin_name && draw_pin_num {
            text.simple(plotter, (x1 + pin_pos.x) / 2, y1 - name_offset, false, HAlign::Center, VAlign::Bottom, name, name_size, name_pen_width, &name_color);
            multi_line(plotter, (x1 + pin_pos.x) / 2, y1 + num_offset, false, VAlign::Top, false);
        } else if draw_pin_name {
            text.simple(plotter, (x1 + pin_pos.x) / 2, y1 - name_offset, false, HAlign::Center, VAlign::Bottom, name, name_size, name_pen_width, &name_color);
        } else if draw_pin_num {
            multi_line(plotter, (x1 + pin_pos.x) / 2, y1 - name_offset, false, VAlign::Bottom, true);
        }
    } else if draw_pin_name && draw_pin_num {
        text.simple(plotter, x1 - name_offset, (y1 + pin_pos.y) / 2, true, HAlign::Center, VAlign::Bottom, name, name_size, name_pen_width, &name_color);
        multi_line(plotter, x1 + num_offset, (y1 + pin_pos.y) / 2, true, VAlign::Top, false);
    } else if draw_pin_name {
        text.simple(plotter, x1 - name_offset, (y1 + pin_pos.y) / 2, true, HAlign::Center, VAlign::Bottom, name, name_size, name_pen_width, &name_color);
    } else if draw_pin_num {
        multi_line(plotter, x1 - num_offset, (y1 + pin_pos.y) / 2, true, VAlign::Bottom, true);
    }
}
