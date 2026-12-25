// Port of KiCad 10.0.8 common/drawing_sheet/ds_painter.cpp (DS_PAINTER::draw, DrawBorder, DS_RENDER_SETTINGS::GetColor)
// and common/drawing_sheet/ds_proxy_view_item.cpp (buildDrawList, ViewDraw) as eeschema/sch_view.cpp sets them up.

use kelvin_engine::drawing_sheet::{build_draw_items, DrawItem, SheetContext as DsContext};
use kelvin_engine::font::{self, Metrics};
use kelvin_engine::geom::V2D;
use kelvin_engine::settings::color4d::Color4d;
use kelvin_engine::settings::layer_ids::*;

use super::build::DRAWING_SHEET_ITEM;
use super::gal::Prim;
use super::painter::Painter;

const DRAWING_SHEET_LINE_WIDTH: i32 = 100_000;

impl Painter<'_> {
    fn drawing_sheet_context(&self) -> DsContext {
        let sheet = self.sheet;
        let mut context = DsContext::schematic();
        context.default_pen_width = DRAWING_SHEET_LINE_WIDTH;
        context.page_number = sheet.page_number().to_string();
        context.sheet_count = sheet.sheet_count() as i32;
        context.file_name = sheet.schematic.screens[sheet.path.screen].file.to_string_lossy().into_owned();
        context.sheet_name = sheet.sheet_names.last().cloned().unwrap_or_default();
        context.sheet_path = sheet.path_human_readable();
        context.is_first_page = sheet.path.virtual_page_number == 1;
        context.project = sheet.project.clone();
        context.clock = sheet.clock.clone();
        context.kicad_version = Some("10.0.8".to_string());
        context
    }

    pub fn draw_drawing_sheet(&self, out: &mut Vec<Prim>) {
        let page_info = self.sheet.page_info();
        let items = build_draw_items(&self.sheet.drawing_sheet, &page_info, &self.sheet.screen.title_block, &self.drawing_sheet_context());
        let normal = self.settings.layer_color(LAYER_SCHEMATIC_DRAWINGSHEET);
        let default_pen = 0;
        let mut gal = self.gal(out, LAYER_DRAWINGSHEET, DRAWING_SHEET_ITEM);
        for item in &items {
            match item {
                DrawItem::Line(line) => {
                    gal.is_stroke = true;
                    gal.is_fill = false;
                    gal.stroke_color = normal.clone();
                    gal.line_width = f64::from(line.pen_width.max(default_pen));
                    gal.draw_line(V2D::from(line.start), V2D::from(line.end));
                }
                DrawItem::Rect(rect) => {
                    gal.is_stroke = true;
                    gal.is_fill = false;
                    gal.stroke_color = normal.clone();
                    gal.line_width = f64::from(rect.pen_width.max(default_pen));
                    gal.draw_rectangle(V2D::from(rect.start), V2D::from(rect.end));
                }
                DrawItem::Polygons(polygons) => {
                    gal.fill_color = normal.clone();
                    gal.is_fill = true;
                    gal.is_stroke = false;
                    for outline in &polygons.outlines {
                        let points: Vec<V2D> = outline.iter().map(|&p| V2D::from(p)).collect();
                        gal.draw_polygon(&points);
                    }
                }
                DrawItem::Text(text) => {
                    let color = match text.color {
                        Some(c) => Color4d::new(f64::from(c.r) / 255.0, f64::from(c.g) / 255.0, f64::from(c.b) / 255.0, c.a),
                        None => normal.clone(),
                    };
                    gal.stroke_color = color.clone();
                    gal.fill_color = color;
                    let mut text_item = text.text_item();
                    let font_name = if text.font_face.is_empty() { self.settings.default_font.clone() } else { text.font_face.clone() };
                    text_item.attributes.stroke_width = text_item.effective_pen_width(0).max(default_pen);
                    let face = font::get_font(&font_name, text.bold, text.italic, &[]);
                    let glyphs = face.draw(&text_item.shown_text, text_item.draw_pos, kelvin_engine::geom::V2::ZERO, &text_item.attributes, &Metrics::DEFAULT);
                    gal.line_width = f64::from(text_item.attributes.stroke_width);
                    gal.draw_glyphs(&glyphs);
                }
                DrawItem::Bitmap(bitmap) => self.draw_drawing_sheet_bitmap(&mut gal, bitmap),
            }
        }
        if self.settings.show_page_limits {
            gal.is_stroke = true;
            gal.stroke_color = self.settings.layer_color(LAYER_SCHEMATIC_PAGE_LIMITS);
            gal.is_fill = false;
            gal.line_width = 1.0;
            let size = self.sheet.page_size();
            let end = V2D::new(f64::from(size.x), f64::from(size.y));
            gal.draw_rectangle(V2D::new(0.0, 0.0), end);
        }
    }
}
