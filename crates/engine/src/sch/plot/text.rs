// Port of KiCad 10.0.8 eeschema/sch_text.cpp (Plot, GetSchematicTextOffset, GetOffsetToMatchSCH_FIELD),
// eeschema/sch_textbox.cpp (Plot, GetDrawPos, GetShownText), eeschema/sch_tablecell.cpp and eeschema/sch_table.cpp
// (Plot, DrawBorders).

use crate::font::{Angle, TextItem};
use crate::geom::V2;
use crate::geom::eda_angle::{ANGLE_HORIZONTAL, ANGLE_VERTICAL, EdaAngle};
use crate::geom::util::ki_round;
use crate::plot::Plotter;
use crate::sch::common::{EdaText, HAlign, LineStyle, Stroke, VAlign};
use crate::sch::items::Table;
use crate::sch::lib_symbol::LibSymbol;
use crate::sch::shape::{Shape, ShapeKind};
use crate::sch::symbol::{Symbol, Transform};
use crate::sch::text::{Text, TextBox, TextBoxLayer};
use crate::settings::color4d::Color4d;
use crate::settings::layer_ids::*;

use super::eda_text::{self, effective_text_pen_width, rotate_point, text_angle};
use super::pin::wx_string_split;
use super::shape::{Frame, dim, plot_shape};
use super::{PlotContext, color4d};

fn text_color(text: &EdaText, layer: i32, color_mode: bool, ctx: &PlotContext) -> Color4d {
    let color = color4d(text.color);
    if !color_mode || color == Color4d::UNSPECIFIED { ctx.render.layer_color(layer) } else { color }
}

fn text_pen_width(text: &EdaText, ctx: &PlotContext) -> i32 {
    effective_text_pen_width(text, ctx.render.default_pen_width()).max(ctx.render.min_pen_width())
}

fn line_positions(text: &EdaText, shown: &str, draw_pos: V2, count: usize, ctx: &PlotContext, metrics: &crate::font::Metrics) -> Vec<V2> {
    let mut item: TextItem = eda_text::text_item(text, shown, ctx.render.default_font());
    item.draw_pos = draw_pos;
    item.line_positions(count as i32, metrics)
}

fn offset_to_match_field(text: &EdaText, shown: &str, ctx: &PlotContext) -> V2 {
    if !eda_text::draw_font(text, ctx.render.default_font()).is_outline() {
        return V2::ZERO;
    }
    let first_line = eda_text::text_box(text, shown, ctx.render.default_font(), 0, &ctx.settings.font_metrics);
    let size_diff = first_line.height() as i32 - text.size.y;
    let adjust = ki_round(f64::from(size_diff) * 0.4);
    rotate_point(V2::new(0, -adjust), V2::ZERO, text_angle(text))
}

pub fn plot_text(plotter: &mut dyn Plotter, text: &Text, background: bool, ctx: &PlotContext) {
    if background || text.private {
        return;
    }
    let color = text_color(&text.text, LAYER_NOTES, plotter.color_mode(), ctx);
    let pen_width = text_pen_width(&text.text, ctx);
    plotter.set_current_line_width(pen_width, None);
    let font = eda_text::draw_font(&text.text, ctx.render.default_font());
    let mut attributes = eda_text::attributes(&text.text, ctx.render.default_font());
    attributes.stroke_width = pen_width;
    let shown = ctx.text_shown_text(&text.text.text, None);
    let offset = V2::new(0, -2500) + offset_to_match_field(&text.text, &shown, ctx);
    let lines = wx_string_split(&shown, '\n');
    let positions = line_positions(&text.text, &shown, text.text.pos, lines.len(), ctx, &ctx.settings.font_metrics);
    attributes.multiline = false;
    for (line, position) in lines.iter().zip(positions) {
        plotter.plot_text(position + offset, &color, line, &attributes, Some(font.clone()), &ctx.settings.font_metrics, None);
    }
    if !text.text.hyperlink.is_empty() {
        plotter.hyperlink_box(super::bbox::text_bbox(&text.text, &shown, ctx, &ctx.settings.font_metrics), &text.text.hyperlink);
    }
}

fn body_text(raw: &str, symbol: Option<&Symbol>, lib: &LibSymbol, ctx: &PlotContext) -> String {
    match symbol {
        Some(symbol) => ctx.text_shown_text(raw, Some(symbol)),
        None => ctx.lib_text_shown_text(raw, lib),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn plot_lib_text(plotter: &mut dyn Plotter, text: &Text, background: bool, frame: &Frame, symbol: Option<&Symbol>, lib: &LibSymbol, ctx: &PlotContext) {
    if background || text.private {
        return;
    }
    let color_mode = plotter.color_mode();
    let mut color = text_color(&text.text, LAYER_DEVICE, color_mode, ctx);
    if !text.text.visible {
        let bg = ctx.render.layer_color(LAYER_HIDDEN);
        if frame.dimmed {
            color.desaturate();
            color = color.mix(&bg, 0.5);
        }
    } else if frame.dimmed {
        dim(&mut color, ctx, color_mode);
    }
    let pen_width = text_pen_width(&text.text, ctx);
    plotter.set_current_line_width(pen_width, None);
    let font = eda_text::draw_font(&text.text, ctx.render.default_font());
    let mut attributes = eda_text::attributes(&text.text, ctx.render.default_font());
    attributes.stroke_width = pen_width;
    let t = frame.transform;
    let orig_horiz = text_angle(&text.text) == ANGLE_HORIZONTAL;
    let angle = if (t.x1 != 0) ^ !orig_horiz { ANGLE_HORIZONTAL } else { ANGLE_VERTICAL };
    attributes.angle = Angle::from_degrees(angle.as_degrees());
    let screen_horiz = angle == ANGLE_HORIZONTAL;
    let flip_h = if orig_horiz {
        if screen_horiz { t.x1 < 0 } else { t.x2 > 0 }
    } else if screen_horiz {
        t.y1 > 0
    } else {
        t.y2 < 0
    };
    if flip_h {
        attributes.halign = match attributes.halign {
            crate::font::HAlign::Left => crate::font::HAlign::Right,
            crate::font::HAlign::Right => crate::font::HAlign::Left,
            other => other,
        };
    }
    let det = t.x1 * t.y2 - t.x2 * t.y1;
    if det < 0 && orig_horiz == (t.x1 > 0) {
        attributes.valign = match attributes.valign {
            crate::font::VAlign::Top => crate::font::VAlign::Bottom,
            crate::font::VAlign::Bottom => crate::font::VAlign::Top,
            other => other,
        };
    }
    let shown = body_text(&text.text.text, symbol, lib, ctx);
    let lines = wx_string_split(&shown, '\n');
    let mut line_pos = frame.point(text.text.pos);
    let metrics = crate::font::Metrics::DEFAULT;
    let interline = eda_text::text_item(&text.text, &shown, ctx.render.default_font()).interline(&metrics);
    let line_count = lines.len() as i32;
    if line_count > 1 {
        let block_shift = match attributes.valign {
            crate::font::VAlign::Center => (line_count - 1) * interline / 2,
            crate::font::VAlign::Bottom => (line_count - 1) * interline,
            crate::font::VAlign::Top => 0,
        };
        if screen_horiz {
            line_pos.y -= block_shift;
        } else {
            line_pos.x -= block_shift;
        }
    }
    attributes.multiline = false;
    for line in &lines {
        plotter.plot_text(line_pos, &color, line, &attributes, Some(font.clone()), &metrics, None);
        if screen_horiz {
            line_pos.y += interline;
        } else {
            line_pos.x += interline;
        }
    }
}

fn text_box_shape(text_box: &TextBox) -> Shape {
    let mut shape = Shape::new(ShapeKind::Rectangle, text_box.uuid);
    shape.start = text_box.start;
    shape.end = text_box.end;
    shape.stroke = text_box.stroke;
    shape.fill = text_box.fill;
    shape.private = text_box.private;
    shape.unit = text_box.unit;
    shape.body_style = text_box.body_style;
    shape
}

fn text_box_draw_pos(text: &EdaText, start: V2, end: V2, margins: [i32; 4]) -> V2 {
    let [margin_left, margin_top, margin_right, margin_bottom] = margins;
    let (left, right) = (start.x.min(end.x), start.x.max(end.x));
    let (top, bottom) = (start.y.min(end.y), start.y.max(end.y));
    let mut pos = V2::new(left + margin_left, bottom - margin_bottom);
    if text_angle(text).is_vertical() {
        pos.y = match text.h_align {
            HAlign::Left => bottom - margin_bottom,
            HAlign::Center => (top + bottom) / 2,
            HAlign::Right => top + margin_top,
        };
        pos.x = match text.v_align {
            VAlign::Top => left + margin_left,
            VAlign::Center => (left + right) / 2,
            VAlign::Bottom => right - margin_right,
        };
    } else {
        pos.x = match text.h_align {
            HAlign::Left => left + margin_left,
            HAlign::Center => (left + right) / 2,
            HAlign::Right => right - margin_right,
        };
        pos.y = match text.v_align {
            VAlign::Top => top + margin_top,
            VAlign::Center => (top + bottom) / 2,
            VAlign::Bottom => bottom - margin_bottom,
        };
    }
    pos
}

fn text_box_shown_text(text_box: &TextBox, resolved: &str, ctx: &PlotContext) -> String {
    let text = &text_box.text;
    let size = text_box.end - text_box.start;
    let [margin_left, margin_top, margin_right, margin_bottom] = text_box.margins;
    let column_width =
        if text_angle(text).is_vertical() { size.y.abs() - (margin_top + margin_bottom) } else { size.x.abs() - (margin_left + margin_right) };
    eda_text::draw_font(text, ctx.render.default_font()).linebreak_text(
        resolved,
        column_width,
        text.size,
        effective_text_pen_width(text, 0),
        text.bold,
        text.italic,
    )
}

fn plot_text_box_in(plotter: &mut dyn Plotter, text_box: &TextBox, background: bool, frame: &Frame, body_style: i32, resolved: &str, ctx: &PlotContext) {
    if text_box.private {
        return;
    }
    plot_shape(plotter, &text_box_shape(text_box), background, ctx, frame, body_style);
    if background {
        return;
    }
    let text = &text_box.text;
    let color_mode = plotter.color_mode();
    let mut color = text_color(text, frame.layer, color_mode, ctx);
    if frame.dimmed {
        dim(&mut color, ctx, color_mode);
    }
    let pen_width = text_pen_width(text, ctx);
    plotter.set_current_line_width(pen_width, None);
    let font = eda_text::draw_font(text, ctx.render.default_font());
    let shown = crate::font::strings::restore_escaped_markers(&text_box_shown_text(text_box, resolved, ctx));
    let lines = wx_string_split(&shown, '\n');
    let mut placed = text.clone();
    let (start, end) = if frame.transform != Transform::IDENTITY || frame.offset != V2::ZERO {
        if frame.transform.y1 != 0 {
            placed.angle = if text_angle(text) == ANGLE_HORIZONTAL { 90.0 } else { 0.0 };
        }
        (frame.point(text_box.start), frame.point(text_box.end))
    } else {
        (text_box.start, text_box.end)
    };
    let draw_pos = text_box_draw_pos(&placed, start, end, text_box.margins);
    let metrics = if frame.in_lib_symbol { crate::font::Metrics::DEFAULT } else { ctx.settings.font_metrics };
    let positions = line_positions(&placed, &shown, draw_pos, lines.len(), ctx, &metrics);
    let mut attributes = eda_text::attributes(&placed, ctx.render.default_font());
    attributes.stroke_width = pen_width;
    attributes.multiline = false;
    for (line, position) in lines.iter().zip(positions) {
        plotter.plot_text(position, &color, line, &attributes, Some(font.clone()), &metrics, None);
    }
    if !text.hyperlink.is_empty() {
        plotter.hyperlink_box(super::bbox::text_box_bbox(text_box), &text.hyperlink);
    }
}

fn text_box_layer(text_box: &TextBox) -> i32 {
    match text_box.layer {
        TextBoxLayer::Device => LAYER_DEVICE,
        TextBoxLayer::Notes => LAYER_NOTES,
    }
}

pub fn plot_text_box(plotter: &mut dyn Plotter, text_box: &TextBox, background: bool, ctx: &PlotContext) {
    let resolved = ctx.text_shown_text(&text_box.text.text, None);
    plot_text_box_in(plotter, text_box, background, &Frame::schematic(text_box_layer(text_box)), 0, &resolved, ctx);
}

#[allow(clippy::too_many_arguments)]
pub fn plot_lib_text_box(
    plotter: &mut dyn Plotter,
    text_box: &TextBox,
    background: bool,
    frame: &Frame,
    symbol: Option<&Symbol>,
    lib: &LibSymbol,
    ctx: &PlotContext,
) {
    let resolved = body_text(&text_box.text.text, symbol, lib, ctx);
    plot_text_box_in(plotter, text_box, background, frame, 0, &resolved, ctx);
}

fn corners_in_sequence(cell: &TextBox, angle: EdaAngle) -> [V2; 4] {
    let (left, right) = (cell.start.x.min(cell.end.x), cell.start.x.max(cell.end.x));
    let (top, bottom) = (cell.start.y.min(cell.end.y), cell.start.y.max(cell.end.y));
    let (tl, tr, br, bl) = (V2::new(left, top), V2::new(right, top), V2::new(right, bottom), V2::new(left, bottom));
    match angle.normalized().as_degrees() as i32 {
        90 => [bl, tl, tr, br],
        180 => [br, bl, tl, tr],
        270 => [tr, br, bl, tl],
        _ => [tl, tr, br, bl],
    }
}

pub fn plot_table(plotter: &mut dyn Plotter, table: &Table, background: bool, ctx: &PlotContext) {
    for cell in &table.cells {
        let (col_span, row_span) = cell.span.unwrap_or((1, 1));
        if col_span >= 1 && row_span >= 1 {
            let resolved = ctx.text_shown_text(&cell.text.text, None);
            plot_text_box_in(plotter, cell, background, &Frame::schematic(LAYER_NOTES), -1, &resolved, ctx);
        }
    }
    if background || table.cells.is_empty() {
        return;
    }
    let cols = table.column_count.max(1);
    let rows = table.row_count();
    let cell = |row: i32, col: i32| &table.cells[(row * cols + col) as usize];
    let angle = text_angle(&cell(0, 0).text);
    let color_mode = plotter.color_mode();
    let border = |plotter: &mut dyn Plotter, a: V2, b: V2, stroke: &Stroke| {
        let mut line_width = stroke.width;
        if line_width == 0 {
            line_width = ctx.settings.default_line_width;
        }
        if line_width < ctx.render.min_pen_width() {
            line_width = ctx.render.min_pen_width();
        }
        let mut color = color4d(stroke.color);
        if !color_mode || color == Color4d::UNSPECIFIED {
            color = ctx.render.layer_color(LAYER_NOTES);
        }
        let style = if stroke.style == LineStyle::Default { LineStyle::Solid } else { stroke.style };
        plotter.set_color(&color);
        plotter.set_dash(line_width, style);
        plotter.move_to(a);
        plotter.finish_to(b);
    };
    let span = |cell: &TextBox| cell.span.unwrap_or((1, 1));
    for col in 0..cols - 1 {
        for row in 0..rows {
            let stroke = if row == 0 && table.stroke_header_separator {
                table.border_stroke
            } else if table.stroke_columns {
                table.separators_stroke
            } else {
                continue;
            };
            let c = cell(row, col);
            if span(c).0 == 0 || col + span(c).0 == cols {
                continue;
            }
            let corners = corners_in_sequence(c, angle);
            border(plotter, corners[1], corners[2], &stroke);
        }
    }
    for row in 0..rows - 1 {
        let stroke = if row == 0 && table.stroke_header_separator {
            table.border_stroke
        } else if table.stroke_rows {
            table.separators_stroke
        } else {
            continue;
        };
        for col in 0..cols {
            let c = cell(row, col);
            if span(c).1 == 0 || row + span(c).1 == rows {
                continue;
            }
            let corners = corners_in_sequence(c, angle);
            border(plotter, corners[2], corners[3], &stroke);
        }
    }
    if table.stroke_external && table.border_stroke.width >= 0 {
        let top_left = corners_in_sequence(cell(0, 0), angle);
        let bottom_left = corners_in_sequence(cell(rows - 1, 0), angle);
        let top_right = corners_in_sequence(cell(0, cols - 1), angle);
        let bottom_right = corners_in_sequence(cell(rows - 1, cols - 1), angle);
        border(plotter, top_left[0], top_right[1], &table.border_stroke);
        border(plotter, top_right[1], bottom_right[2], &table.border_stroke);
        border(plotter, bottom_right[2], bottom_left[3], &table.border_stroke);
        border(plotter, bottom_left[3], top_left[0], &table.border_stroke);
    }
}
