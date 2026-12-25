// Port of KiCad 10.0.8 common/plotters/common_plot_functions.cpp (PlotDrawingSheet).

use crate::drawing_sheet::DrawItem;
use crate::font::{self, Metrics};
use crate::geom::eda_angle::EdaAngle;
use crate::geom::V2;
use crate::project::drawing_sheet::{DrawingSheet, DsItemKind};
use crate::settings::color4d::{Color4d, EdaColor};

use super::plotter::{FillT, Plotter, TextSpec};

pub fn plot_drawing_sheet(plotter: &mut dyn Plotter, sheet: &DrawingSheet, items: &[DrawItem], color: &Color4d) {
    let mut plot_color = if plotter.color_mode() { color.clone() } else { Color4d::BLACK };
    let default_pen_width = plotter.render_settings().default_pen_width;
    let default_font = plotter.render_settings().default_font.clone();
    if plot_color == Color4d::UNSPECIFIED {
        plot_color = Color4d::from_eda_color(EdaColor::Red);
    }
    for item in items {
        let DrawItem::Bitmap(bitmap) = item else { continue };
        let DsItemKind::Bitmap(data) = &sheet.items[bitmap.peer.item].kind else { continue };
        let Some(image) = crate::sch::wx_image::load_for_plot(&data.image) else { continue };
        plotter.set_color(&plot_color);
        plotter.set_current_line_width(default_pen_width, None);
        plotter.plot_image(&image, bitmap.position, bitmap.scaling_factor);
    }
    for item in items {
        if matches!(item, DrawItem::Bitmap(_)) {
            continue;
        }
        plotter.set_color(&plot_color);
        match item {
            DrawItem::Line(line) => {
                plotter.set_current_line_width(line.pen_width.max(default_pen_width), None);
                plotter.move_to(line.start);
                plotter.finish_to(line.end);
            }
            DrawItem::Rect(rect) => {
                plotter.set_current_line_width(rect.pen_width.max(default_pen_width), None);
                plotter.move_to(rect.start);
                plotter.line_to(V2::new(rect.end.x, rect.start.y));
                plotter.line_to(V2::new(rect.end.x, rect.end.y));
                plotter.line_to(V2::new(rect.start.x, rect.end.y));
                plotter.finish_to(rect.start);
            }
            DrawItem::Text(text) => {
                let item = text.text_item();
                let attributes = &item.attributes;
                let font_name = if text.font_face.is_empty() { default_font.as_str() } else { text.font_face.as_str() };
                let font = font::get_font(font_name, text.bold, text.italic, &[]);
                let mut color = plot_color.clone();
                if let Some(c) = text.color
                    && plotter.color_mode()
                {
                    let text_color = Color4d::new(f64::from(c.r) / 255.0, f64::from(c.g) / 255.0, f64::from(c.b) / 255.0, c.a);
                    if text_color != Color4d::UNSPECIFIED {
                        color = text_color;
                    }
                }
                let pen_width = item.effective_pen_width(0).max(default_pen_width);
                let metrics = Metrics::DEFAULT;
                let spec = |multiline: bool| TextSpec {
                    orient: EdaAngle::degrees(text.angle_degrees),
                    size: text.size,
                    h_justify: attributes.halign,
                    v_justify: attributes.valign,
                    pen_width,
                    italic: text.italic,
                    bold: text.bold,
                    multiline,
                    font: Some(font.clone()),
                    metrics: &metrics,
                };
                let shown = &item.shown_text;
                if text.multiline && shown.contains('\n') {
                    let mut lines: Vec<&str> = shown.split('\n').collect();
                    if lines.last() == Some(&"") {
                        lines.pop();
                    }
                    let positions = item.line_positions(lines.len() as i32, &metrics);
                    for (line, position) in lines.iter().zip(positions) {
                        plotter.text(position, &color, line, &spec(false), None);
                    }
                } else {
                    plotter.text(text.position, &color, shown, &spec(text.multiline), None);
                }
            }
            DrawItem::Polygons(polygons) => {
                let pen_width = polygons.pen_width.max(default_pen_width);
                for outline in &polygons.outlines {
                    plotter.plot_poly(outline, FillT::FilledShape, pen_width, None);
                }
            }
            DrawItem::Bitmap(_) => {}
        }
    }
}
