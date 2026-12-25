// Port of KiCad 10.0.8 eeschema/sch_painter.cpp: getOperatingPointTextSize, knockoutText and the operating point
// texts of draw( SCH_LINE ) and draw( SCH_PIN ).

use kelvin_engine::font::{self, Angle, Glyph, HAlign, Metrics, TextAttributes, VAlign};
use kelvin_engine::geom::convert_basic_shapes_to_polygon::transform_oval_to_polygon;
use kelvin_engine::geom::shape::ErrorLoc;
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::geom::{V2, V2D};
use kelvin_engine::sch::format::mils_to_iu;
use kelvin_engine::sch::items::Line;
use kelvin_engine::settings::layer_ids::*;

use super::gal::Prim;
use super::painter::Painter;
use super::pins::pin_root;
use kelvin_engine::sch::lib_symbol::Pin;

const OP_LOD_HEIGHT: i32 = 50_000;
const OP_LOD_WIDTH: i32 = 150_000;
const SCREEN_DPI: f64 = 91.0;
const SCH_WORLD_UNIT: f64 = 1e-7 / 0.0254;

fn pen_size_for_demi_bold(text_size: i32) -> i32 {
    (f64::from(text_size) / 6.0).round() as i32
}

impl Painter<'_> {
    fn operating_point_text_size(&self) -> i32 {
        let doc_text_size = mils_to_iu(50.0);
        let screen_text_size = ((self.settings.world_per_pixel as i32) * 7).abs();
        (f64::from(doc_text_size + screen_text_size * 2) / 3.0).round() as i32
    }

    fn op_attributes(&self, text_size: i32, halign: HAlign, valign: VAlign, angle: f64) -> TextAttributes {
        TextAttributes {
            halign,
            valign,
            angle: Angle::from_degrees(angle),
            size: V2::new(text_size, text_size),
            stroke_width: pen_size_for_demi_bold(text_size),
            ..TextAttributes::default()
        }
    }

    fn line_op_voltage_shown(&self, line: &Line) -> bool {
        if line.start == line.end {
            return false;
        }
        if self.settings.is_printing {
            return true;
        }
        let height = (line.end.y - line.start.y).abs();
        let (what, threshold) = if height > 0 { (height, OP_LOD_HEIGHT) } else { ((line.end.x - line.start.x).abs(), OP_LOD_WIDTH) };
        let view_scale = 1.0 / (self.settings.world_per_pixel * SCREEN_DPI * SCH_WORLD_UNIT);
        f64::from(threshold) / f64::from(what) < view_scale
    }

    pub fn draw_line_operating_point(&self, out: &mut Vec<Prim>, item: usize, line: &Line) {
        let Some(text) = self.conn.operating_points.get(&line.uuid).filter(|t| !t.is_empty()) else { return };
        if !self.line_op_voltage_shown(line) {
            return;
        }
        let text_size = self.operating_point_text_size();
        let mut pos = (line.start + line.end) / 2.0;
        let text_offset = (f64::from(text_size) * 0.22).round() as i32;
        let attrs = if line.start.y == line.end.y {
            pos.y -= text_offset;
            self.op_attributes(text_size, HAlign::Center, VAlign::Bottom, 0.0)
        } else {
            pos.x += (f64::from(text_offset) * 1.2).round() as i32;
            self.op_attributes(text_size, HAlign::Left, VAlign::Center, 0.0)
        };
        self.knockout_text(out, item, LAYER_OP_VOLTAGES, text, pos, &attrs);
    }

    pub fn draw_pin_operating_point(&self, out: &mut Vec<Prim>, item: usize, pin: &Pin, uuid: kelvin_engine::kiid::Kiid) {
        let Some(text) = self.conn.operating_points.get(&uuid).filter(|t| !t.is_empty()) else { return };
        let text_size = self.operating_point_text_size();
        if pin.length <= text_size {
            return;
        }
        let pos = pin.position;
        let p0 = pin_root(pin);
        let mut mid = (p0 + pos) / 2.0;
        let shift = (f64::from((f64::from(text_size) * 0.22).round() as i32) * 1.2).round() as i32;
        let angle = if pos.x == p0.x {
            mid.x += shift;
            0.0
        } else {
            mid.y -= shift;
            90.0
        };
        let attrs = self.op_attributes(text_size, HAlign::Left, VAlign::Center, angle);
        self.knockout_text(out, item, LAYER_OP_CURRENTS, text, mid, &attrs);
    }

    fn knockout_text(&self, out: &mut Vec<Prim>, item: usize, layer: i32, text: &str, position: V2, attrs: &TextAttributes) {
        let face = font::get_font("", attrs.bold, attrs.italic, &[]);
        let glyphs = face.draw(text, position, V2::ZERO, attrs, &Metrics::DEFAULT);
        let width = attrs.stroke_width;
        let mut knockouts = ShapePolySet::new();
        for glyph in &glyphs {
            let Glyph::Stroke(stroke) = glyph else { continue };
            for points in &stroke.strokes {
                for &[from, to] in points.array_windows() {
                    let a = V2D::new(from.x, from.y).round();
                    let b = V2D::new(to.x, to.y).round();
                    let mut oval = ShapePolySet::new();
                    transform_oval_to_polygon(&mut oval, a, b, width, width / 180, ErrorLoc::Inside, 0);
                    knockouts.add_outline(oval.coutline(0));
                }
            }
        }
        let bbox = knockouts.bbox(width * 2);
        let mut result = ShapePolySet::new();
        let outline = result.new_outline();
        for corner in [V2::new(bbox.left(), bbox.top()), V2::new(bbox.right(), bbox.top()), V2::new(bbox.right(), bbox.bottom()), V2::new(bbox.left(), bbox.bottom())] {
            result.append(corner, outline, -1);
        }
        result.boolean_subtract(&knockouts);
        let mut gal = self.gal(out, layer, item);
        gal.is_stroke = false;
        gal.is_fill = true;
        gal.fill_color = self.settings.layer_color(layer);
        for k in 0..result.outline_count() {
            let outline = result.coutline(k).cpoints().to_vec();
            let holes = (0..result.hole_count(k)).map(|h| result.chole(k, h).cpoints().to_vec()).collect();
            gal.draw_polygon_with_holes(outline, holes);
        }
    }
}
