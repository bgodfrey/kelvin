// Port of KiCad 10.0.8 eeschema/sch_painter.cpp (draw( SCH_TEXTBOX ), draw( SCH_TABLE )), eeschema/sch_textbox.cpp
// (GetDrawPos, GetShownText) and eeschema/sch_table.cpp (DrawBorders, ViewGetLayers).

use kelvin_engine::font::Angle;
use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::geom::{V2, V2D};
use kelvin_engine::sch::common::{HAlign, LineStyle, Stroke, VAlign};
use kelvin_engine::sch::items::Table;
use kelvin_engine::sch::shape::{Shape, ShapeKind};
use kelvin_engine::sch::text::TextBox;
use kelvin_engine::settings::color4d::Color4d;
use kelvin_engine::settings::layer_ids::*;

use super::context::Owner;
use super::gal::{tag_part, Gal, Prim};
use super::painter::{color4d, ColorKey, Painter};
use super::shapes::{is_solid_fill, shape_bounding_box, stroking_shapes};
use super::stroke::{stroke, StrokeShape};
use super::text::stroke_text;

pub const TABLE_LAYERS: [i32; 3] = [LAYER_NOTES, LAYER_NOTES_BACKGROUND, LAYER_SELECTION_SHADOWS];

fn text_box_shape(text_box: &TextBox) -> Shape {
    Shape {
        start: text_box.start,
        end: text_box.end,
        stroke: text_box.stroke,
        fill: text_box.fill,
        private: text_box.private,
        ..Shape::new(ShapeKind::Rectangle, text_box.uuid)
    }
}

fn draw_pos(text_box: &TextBox) -> V2 {
    let mut bbox = Box2I::by_corners(text_box.start, text_box.end);
    bbox.normalize();
    let [left, top, right, bottom] = text_box.margins;
    let text = &text_box.text;
    let h = match text.h_align {
        HAlign::Left => 0,
        HAlign::Center => 1,
        HAlign::Right => 2,
    };
    let v = match text.v_align {
        VAlign::Top => 0,
        VAlign::Center => 1,
        VAlign::Bottom => 2,
    };
    if text.angle == 90.0 || text.angle == 270.0 {
        let y = [bbox.bottom() - bottom, (bbox.top() + bbox.bottom()) / 2, bbox.top() + top][h];
        let x = [bbox.left() + left, (bbox.left() + bbox.right()) / 2, bbox.right() - right][v];
        V2::new(x, y)
    } else {
        let x = [bbox.left() + left, (bbox.left() + bbox.right()) / 2, bbox.right() - right][h];
        let y = [bbox.top() + top, (bbox.top() + bbox.bottom()) / 2, bbox.bottom() - bottom][v];
        V2::new(x, y)
    }
}

fn draw_stroked_line(gal: &mut Gal, style: LineStyle, width: i32, ratios: &super::stroke::DashRatios, shape: &StrokeShape) {
    stroke(shape, style, width, ratios, &mut |a, b| {
        if a == b {
            gal.draw_line(V2D::from(a + V2::new(1, 1)), V2D::from(b));
        } else {
            gal.draw_line(V2D::from(a), V2D::from(b));
        }
    });
}

impl Painter<'_> {
    #[allow(clippy::too_many_arguments)]
    pub fn draw_text_box(&self, out: &mut Vec<Prim>, item: usize, text_box: &TextBox, owner: Owner, base_layer: i32, layer: i32, dimmed: bool, cell: bool) {
        if text_box.span.is_some_and(|(cols, rows)| cols == 0 || rows == 0) || text_box.private {
            return;
        }
        let shadows = layer == LAYER_SELECTION_SHADOWS;
        if self.settings.is_printing && shadows {
            return;
        }
        let state = self.state(text_box.uuid);
        let symbol_child = base_layer == LAYER_DEVICE;
        let key = ColorKey::TextBox { text: color4d(text_box.text.color), fill: color4d(text_box.fill.color), symbol_child };
        let color = self.render_color(&key, layer, state, shadows, dimmed, false);
        let border_width = f64::from(self.effective_pen_width(text_box.stroke.width, symbol_child));
        if shadows && !(state.brightened || state.selected) {
            return;
        }
        let transparent = !shadows && color.a <= 0.0;
        let corners = (V2D::from(text_box.start), V2D::from(text_box.end));
        if shadows {
            let mut gal = self.gal(out, layer, item);
            gal.fill_color = color;
            gal.is_fill = true;
            gal.is_stroke = false;
            gal.draw_rectangle(corners.0, corners.1);
        } else if matches!(layer, LAYER_DEVICE_BACKGROUND | LAYER_NOTES_BACKGROUND | LAYER_SHAPES_BACKGROUND) {
            if !transparent && is_solid_fill(text_box.fill.kind) && !self.settings.print_black_and_white {
                let mut gal = self.gal(out, layer, item);
                gal.fill_color = color;
                gal.is_fill = true;
                gal.is_stroke = false;
                gal.draw_rectangle(corners.0, corners.1);
            }
        } else if matches!(layer, LAYER_DEVICE | LAYER_NOTES | LAYER_PRIVATE_NOTES) {
            let mut gal = self.gal(out, layer, item);
            gal.fill_color = color.clone();
            gal.stroke_color = color;
            if !transparent {
                self.draw_text_box_text(&mut gal, text_box, owner);
            }
            if !cell && border_width > 0.0 {
                let mut border = color4d(text_box.stroke.color);
                if self.settings.override_item_colors || state.brightened || border == Color4d::UNSPECIFIED {
                    border = self.settings.layer_color(layer);
                }
                if dimmed {
                    border = border.mix(&self.settings.layer_color(LAYER_SCHEMATIC_BACKGROUND), 0.5);
                    border.desaturate();
                }
                gal.is_fill = false;
                gal.is_stroke = true;
                gal.stroke_color = border;
                gal.line_width = border_width;
                let style = if text_box.stroke.style == LineStyle::Default { LineStyle::Solid } else { text_box.stroke.style };
                if style == LineStyle::Solid {
                    gal.draw_rectangle(corners.0, corners.1);
                } else {
                    let ratios = self.settings.dash_ratios();
                    for part in stroking_shapes(&text_box_shape(text_box)) {
                        draw_stroked_line(&mut gal, style, border_width.round() as i32, &ratios, &part);
                    }
                }
            }
        }
    }

    fn draw_text_box_text(&self, gal: &mut Gal, text_box: &TextBox, owner: Owner) {
        let text = &text_box.text;
        let mut shown = self.sheet.text_shown(&text.text, owner);
        let size = text_box.end - text_box.start;
        let [left, top, right, bottom] = text_box.margins;
        let column = if text.angle == 90.0 || text.angle == 270.0 { size.y.abs() - (top + bottom) } else { size.x.abs() - (left + right) };
        let face = self.font(text);
        let mut item = kelvin_engine::sch::bounding_box::text_item(text, "");
        let pen = item.effective_pen_width(0);
        shown = face.linebreak_text(&shown, column, text.size, pen, text.bold, text.italic);
        item.attributes.stroke_width = item.effective_pen_width(self.settings.default_pen_width);
        item.attributes.angle = Angle::from_degrees(text.angle);
        stroke_text(gal, &face, &shown, draw_pos(text_box), &item.attributes);
    }

    pub fn draw_table(&self, out: &mut Vec<Prim>, item: usize, table: &Table, layer: i32) {
        if table.cells.is_empty() {
            return;
        }
        for (index, cell) in table.cells.iter().enumerate() {
            let start = out.len();
            self.draw_text_box(out, item, cell, Owner::Page, LAYER_NOTES, layer, false, true);
            tag_part(out, start, index);
        }
        if layer == LAYER_SELECTION_SHADOWS {
            return;
        }
        let cols = table.column_count.max(1) as usize;
        let rows = table.cells.len() / cols;
        let cell = |row: usize, col: usize| &table.cells[row * cols + col];
        let corners = |c: &TextBox| -> [V2; 4] {
            let bbox = shape_bounding_box(&text_box_shape(c));
            let (l, t, r, b) = (bbox.left(), bbox.top(), bbox.right(), bbox.bottom());
            match c.text.angle as i32 {
                90 => [V2::new(l, b), V2::new(l, t), V2::new(r, t), V2::new(r, b)],
                180 => [V2::new(r, b), V2::new(l, b), V2::new(l, t), V2::new(r, t)],
                270 => [V2::new(r, t), V2::new(r, b), V2::new(l, b), V2::new(l, t)],
                _ => [V2::new(l, t), V2::new(r, t), V2::new(r, b), V2::new(l, b)],
            }
        };
        let mut gal = self.gal(out, layer, item);
        let ratios = self.settings.dash_ratios();
        let line = |gal: &mut Gal, a: V2, b: V2, stroke_params: &Stroke| {
            let width = if stroke_params.width == 0 { self.settings.default_pen_width } else { stroke_params.width };
            let mut color = color4d(stroke_params.color);
            if color == Color4d::UNSPECIFIED {
                color = self.settings.layer_color(LAYER_NOTES);
            }
            let style = if stroke_params.style == LineStyle::Default { LineStyle::Solid } else { stroke_params.style };
            gal.is_fill = false;
            gal.is_stroke = true;
            gal.stroke_color = color;
            gal.line_width = f64::from(width);
            if style == LineStyle::Solid {
                gal.draw_line(V2D::from(a), V2D::from(b));
            } else {
                draw_stroked_line(gal, style, width, &ratios, &StrokeShape::Segment(a, b));
            }
        };
        let span = |c: &TextBox| c.span.unwrap_or((1, 1));
        for col in 0..cols.saturating_sub(1) {
            for row in 0..rows {
                let stroke_params = if row == 0 && table.stroke_header_separator {
                    &table.border_stroke
                } else if table.stroke_columns {
                    &table.separators_stroke
                } else {
                    continue;
                };
                let c = cell(row, col);
                let (col_span, _) = span(c);
                if col_span == 0 || col + col_span as usize == cols {
                    continue;
                }
                let k = corners(c);
                line(&mut gal, k[1], k[2], stroke_params);
            }
        }
        for row in 0..rows.saturating_sub(1) {
            let stroke_params = if row == 0 && table.stroke_header_separator {
                &table.border_stroke
            } else if table.stroke_rows {
                &table.separators_stroke
            } else {
                continue;
            };
            for col in 0..cols {
                let c = cell(row, col);
                let (_, row_span) = span(c);
                if row_span == 0 || row + row_span as usize == rows {
                    continue;
                }
                let k = corners(c);
                line(&mut gal, k[2], k[3], stroke_params);
            }
        }
        if table.stroke_external && table.border_stroke.width >= 0 && rows > 0 {
            let top_left = corners(cell(0, 0));
            let bottom_left = corners(cell(rows - 1, 0));
            let top_right = corners(cell(0, cols - 1));
            let bottom_right = corners(cell(rows - 1, cols - 1));
            line(&mut gal, top_left[0], top_right[1], &table.border_stroke);
            line(&mut gal, top_right[1], bottom_right[2], &table.border_stroke);
            line(&mut gal, bottom_right[2], bottom_left[3], &table.border_stroke);
            line(&mut gal, bottom_left[3], top_left[0], &table.border_stroke);
        }
    }
}

pub fn text_box_view_layers(text_box: &TextBox, base_layer: i32) -> Vec<i32> {
    super::shapes::shape_view_layers(&text_box_shape(text_box), base_layer)
}
