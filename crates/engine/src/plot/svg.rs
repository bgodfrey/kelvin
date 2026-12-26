// Port of KiCad 10.0.8 common/plotters/SVG_plotter.cpp.

use crate::font::{self, Font, Metrics, TextAttributes};
use crate::geom::box2::Box2D;
use crate::geom::eda_angle::{ANGLE_180, EdaAngle};
use crate::geom::trigo::rotate_point_d;
use crate::geom::{V2, V2D};
use crate::sch::common::LineStyle;
use crate::settings::color4d::Color4d;

use super::fmt::{f6, fixed, write_fixed};
use super::plotter::{self, FillT, HAlign, PlotData, PlotFormat, PlotImage, PlotTextMode, Plotter, PlotterBase, TextSpec, VAlign};
use super::pslike::{self, PsLike};
use super::{DO_NOT_SET_LINE_WIDTH, USE_DEFAULT_LINE_WIDTH};

fn xml_esc(text: &str, is_attribute: bool) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '&' => escaped.push_str("&amp;"),
            '\r' => escaped.push_str("&#xD;"),
            '"' if is_attribute => escaped.push_str("&quot;"),
            '\t' if is_attribute => escaped.push_str("&#x9;"),
            '\n' if is_attribute => escaped.push_str("&#xA;"),
            _ => escaped.push(c),
        }
    }
    escaped
}

pub struct SvgPlotter {
    pub base: PlotterBase,
    pub text_mode: PlotTextMode,
    fill_mode: FillT,
    pen_rgb_color: u32,
    brush_rgb_color: u32,
    brush_alpha: f64,
    graphics_changed: bool,
    dashed: LineStyle,
    precision: usize,
    pub date: String,
}

impl SvgPlotter {
    pub fn new() -> SvgPlotter {
        SvgPlotter {
            base: PlotterBase::default(),
            text_mode: PlotTextMode::Stroke,
            fill_mode: FillT::NoFill,
            pen_rgb_color: 0,
            brush_rgb_color: 0,
            brush_alpha: 1.0,
            graphics_changed: true,
            dashed: LineStyle::Solid,
            precision: 4,
            date: String::new(),
        }
    }

    fn set_fill_mode(&mut self, fill: FillT) {
        if self.fill_mode != fill {
            self.graphics_changed = true;
            self.fill_mode = fill;
        }
    }

    fn set_svg_plot_style(&mut self, line_width: i32, is_group: bool, extra_style: &str) {
        let precision = self.precision;
        let mut s = String::new();
        if is_group {
            s.push_str("</g>\n<g ");
        }
        s.push_str("style=\"");
        if self.fill_mode == FillT::NoFill {
            s.push_str("fill:none; ");
        } else {
            s.push_str(&format!("fill:#{:06X}; ", self.brush_rgb_color));
            if matches!(self.fill_mode, FillT::FilledShape | FillT::FilledWithBgBodycolor | FillT::FilledWithColor) {
                s.push_str(&format!("fill-opacity:{}; ", fixed(self.brush_alpha, precision)));
            }
        }
        let pen_w = self.base.user_to_device_size(f64::from(line_width));
        if pen_w <= 0.0 {
            s.push_str("stroke:none;");
        } else {
            s.push_str(&format!("\nstroke:#{:06X}; stroke-width:{}; stroke-opacity:1; \n", self.pen_rgb_color, fixed(pen_w, precision)));
            s.push_str("stroke-linecap:round; stroke-linejoin:round;");
            let b = &self.base;
            match self.dashed {
                LineStyle::Dash => s.push_str(&format!(
                    "stroke-dasharray:{},{};",
                    fixed(b.dash_mark_len_iu(line_width), precision),
                    fixed(b.dash_gap_len_iu(line_width), precision)
                )),
                LineStyle::Dot => {
                    s.push_str(&format!("stroke-dasharray:{},{};", f6(b.dot_mark_len_iu(line_width)), f6(b.dash_gap_len_iu(line_width))));
                }
                LineStyle::DashDot => s.push_str(&format!(
                    "stroke-dasharray:{},{},{},{};",
                    f6(b.dash_mark_len_iu(line_width)),
                    f6(b.dash_gap_len_iu(line_width)),
                    f6(b.dot_mark_len_iu(line_width)),
                    f6(b.dash_gap_len_iu(line_width))
                )),
                LineStyle::DashDotDot => s.push_str(&format!(
                    "stroke-dasharray:{},{},{},{},{},{};",
                    f6(b.dash_mark_len_iu(line_width)),
                    f6(b.dash_gap_len_iu(line_width)),
                    f6(b.dot_mark_len_iu(line_width)),
                    f6(b.dash_gap_len_iu(line_width)),
                    f6(b.dot_mark_len_iu(line_width)),
                    f6(b.dash_gap_len_iu(line_width))
                )),
                LineStyle::Default | LineStyle::Solid => {}
            }
        }
        s.push_str(extra_style);
        s.push('"');
        if is_group {
            s.push('>');
            self.graphics_changed = false;
        }
        s.push('\n');
        self.base.write(&s);
    }

    fn flush_style(&mut self) {
        if self.graphics_changed {
            let width = self.current_line_width();
            self.set_svg_plot_style(width, true, "");
        }
    }

    pub fn start_layer(&mut self, layer_name: &str) {
        self.flush_style();
        self.base.write(&format!("<g id=\"{layer_name}\" inkscape:label=\"{layer_name}\" inkscape:groupmode=\"layer\">\n"));
    }

    pub fn end_layer(&mut self) {
        self.base.write("</g>\n");
        self.base.write("</g>\n");
        self.graphics_changed = true;
    }

    fn write_point(&mut self, lead: &str, x: f64, y: f64) {
        let mut line = String::with_capacity(48);
        line.push_str(lead);
        write_fixed(&mut line, x, self.precision);
        line.push(' ');
        write_fixed(&mut line, y, self.precision);
        line.push('\n');
        self.base.write(&line);
    }

    fn p(&self, value: f64) -> String {
        fixed(value, self.precision)
    }
}

impl Default for SvgPlotter {
    fn default() -> SvgPlotter {
        SvgPlotter::new()
    }
}

impl PsLike for SvgPlotter {
    fn emit_set_rgb_color(&mut self, r: f64, g: f64, b: f64, a: f64) {
        let red = (255.0 * r) as u32;
        let green = (255.0 * g) as u32;
        let blue = (255.0 * b) as u32;
        let rgb_color = (red << 16) | (green << 8) | blue;
        if self.pen_rgb_color != rgb_color || self.brush_alpha != a {
            self.graphics_changed = true;
            self.pen_rgb_color = rgb_color;
            self.brush_rgb_color = rgb_color;
            self.brush_alpha = a;
        }
    }
}

impl Plotter for SvgPlotter {
    fn base(&self) -> &PlotterBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut PlotterBase {
        &mut self.base
    }

    fn plotter_type(&self) -> PlotFormat {
        PlotFormat::Svg
    }

    fn set_text_mode(&mut self, mode: PlotTextMode) {
        if mode != PlotTextMode::Default {
            self.text_mode = mode;
        }
    }

    fn set_viewport(&mut self, offset: V2, ius_per_decimil: f64, scale: f64, mirror: bool) {
        self.base.plot_mirror = mirror;
        self.base.yaxis_reversed = true;
        self.base.plot_offset = offset;
        self.base.plot_scale = scale;
        self.base.ius_per_decimil = ius_per_decimil;
        self.base.set_paper_size_from_page(ius_per_decimil);
        let ius_per_mm = self.base.ius_per_decimil / 2.54 * 1000.0;
        self.base.iu_per_device_unit = 1.0 / ius_per_mm;
        self.set_svg_coordinates_format(4);
    }

    fn set_svg_coordinates_format(&mut self, precision: usize) {
        self.precision = precision;
    }

    fn set_current_line_width(&mut self, width: i32, _data: PlotData) {
        let width = match width {
            DO_NOT_SET_LINE_WIDTH => return,
            USE_DEFAULT_LINE_WIDTH => self.base.render_settings.default_pen_width,
            width => width,
        };
        if width != self.base.current_pen_width {
            self.graphics_changed = true;
            self.base.current_pen_width = width;
        }
    }

    fn set_color(&mut self, color: &Color4d) {
        pslike::set_color(self, color);
    }

    fn set_dash(&mut self, _line_width: i32, line_style: LineStyle) {
        if self.dashed != line_style {
            self.graphics_changed = true;
            self.dashed = line_style;
        }
    }

    fn rect(&mut self, p1: V2, p2: V2, fill: FillT, width: i32, corner_radius: i32) {
        let mut rect = crate::geom::box2::Box2I::from_size(p1, V2::new(p2.x - p1.x, p2.y - p1.y));
        rect.normalize();
        let org_dev = self.base.user_to_device_coordinates(rect.origin());
        let end_dev = self.base.user_to_device_coordinates(rect.end());
        let size_dev = end_dev - org_dev;
        let mut rect_dev = Box2D::new(org_dev, size_dev);
        rect_dev.normalize();
        self.set_fill_mode(fill);
        self.set_current_line_width(width, None);
        self.flush_style();
        if rect_dev.size().x == 0.0 || rect_dev.size().y == 0.0 {
            let (pos, end) = (rect_dev.position(), rect_dev.position() + rect_dev.size());
            let line = format!("<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" />\n", self.p(pos.x), self.p(pos.y), self.p(end.x), self.p(end.y));
            self.base.write(&line);
        } else {
            let line = format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" />\n",
                f6(rect_dev.position().x),
                f6(rect_dev.position().y),
                f6(rect_dev.size().x),
                f6(rect_dev.size().y),
                f6(self.base.user_to_device_size(f64::from(corner_radius)))
            );
            self.base.write(&line);
        }
    }

    fn circle(&mut self, pos: V2, diametre: i32, fill: FillT, width: i32) {
        let pos_dev = self.base.user_to_device_coordinates(pos);
        let mut radius = self.base.user_to_device_size(f64::from(diametre) / 2.0);
        self.set_fill_mode(fill);
        self.set_current_line_width(width, None);
        self.flush_style();
        if fill == FillT::NoFill && diametre < self.current_line_width() {
            self.set_fill_mode(FillT::FilledShape);
            let width = self.current_line_width();
            self.set_current_line_width(0, None);
            radius = self.base.user_to_device_size(f64::from(diametre) / 2.0 + f64::from(width) / 2.0);
        }
        let line = format!("<circle cx=\"{}\" cy=\"{}\" r=\"{}\" /> \n", self.p(pos_dev.x), self.p(pos_dev.y), self.p(radius));
        self.base.write(&line);
    }

    fn arc(&mut self, center: V2D, start_angle: EdaAngle, angle: EdaAngle, radius: f64, fill: FillT, width: i32) {
        if radius <= 0.0 {
            self.circle(center.to_v2(), width, FillT::FilledShape, 0);
            return;
        }
        let mut start_angle_v = -start_angle;
        let mut end_angle = start_angle_v - angle;
        if end_angle < start_angle_v {
            std::mem::swap(&mut start_angle_v, &mut end_angle);
        }
        let centre_device = self.base.user_to_device_coordinates(center.to_v2());
        let radius_device = self.base.user_to_device_size(radius);
        if self.base.plot_mirror {
            if self.base.mirror_is_horizontal {
                std::mem::swap(&mut start_angle_v, &mut end_angle);
                start_angle_v = ANGLE_180 - start_angle_v;
                end_angle = ANGLE_180 - end_angle;
            } else {
                start_angle_v = -start_angle_v;
                end_angle = -end_angle;
            }
        }
        let mut start = V2D { x: radius_device, y: 0.0 };
        rotate_point_d(&mut start, start_angle_v);
        let mut end = V2D { x: radius_device, y: 0.0 };
        rotate_point_d(&mut end, end_angle);
        start += centre_device;
        end += centre_device;
        let mut theta1 = start_angle_v.as_radians();
        if theta1 < 0.0 {
            theta1 += std::f64::consts::PI * 2.0;
        }
        let mut theta2 = end_angle.as_radians();
        if theta2 < 0.0 {
            theta2 += std::f64::consts::PI * 2.0;
        }
        if theta2 < theta1 {
            theta2 += std::f64::consts::PI * 2.0;
        }
        let flg_arc = i32::from((theta2 - theta1).abs() > std::f64::consts::PI);
        let flg_sweep = 0;
        if fill != FillT::NoFill {
            self.set_fill_mode(fill);
            self.set_current_line_width(0, None);
            self.flush_style();
            let line = format!(
                "<path d=\"M{} {} A{} {} 0.0 {} {} {} {} L {} {} Z\" />\n",
                self.p(start.x),
                self.p(start.y),
                self.p(radius_device),
                self.p(radius_device),
                flg_arc,
                flg_sweep,
                self.p(end.x),
                self.p(end.y),
                self.p(centre_device.x),
                self.p(centre_device.y)
            );
            self.base.write(&line);
        }
        self.set_fill_mode(FillT::NoFill);
        self.set_current_line_width(width, None);
        self.flush_style();
        let line = format!(
            "<path d=\"M{} {} A{} {} 0.0 {} {} {} {}\" />\n",
            self.p(start.x),
            self.p(start.y),
            self.p(radius_device),
            self.p(radius_device),
            flg_arc,
            flg_sweep,
            self.p(end.x),
            self.p(end.y)
        );
        self.base.write(&line);
    }

    fn bezier_curve(&mut self, start: V2, control1: V2, control2: V2, end: V2, _tolerance: i32, line_thickness: i32) {
        self.set_fill_mode(FillT::NoFill);
        self.set_current_line_width(line_thickness, None);
        self.flush_style();
        let b = &self.base;
        let (s, c1, c2, e) =
            (b.user_to_device_coordinates(start), b.user_to_device_coordinates(control1), b.user_to_device_coordinates(control2), b.user_to_device_coordinates(end));
        let line = format!(
            "<path d=\"M{},{} C{},{} {},{} {},{}\" />\n",
            self.p(s.x),
            self.p(s.y),
            self.p(c1.x),
            self.p(c1.y),
            self.p(c2.x),
            self.p(c2.y),
            self.p(e.x),
            self.p(e.y)
        );
        self.base.write(&line);
    }

    fn plot_poly(&mut self, corner_list: &[V2], fill: FillT, width: i32, _data: PlotData) {
        if corner_list.len() <= 1 {
            return;
        }
        self.set_fill_mode(fill);
        self.set_current_line_width(width, None);
        self.base.write("<path ");
        match fill {
            FillT::NoFill | FillT::Hatch | FillT::ReverseHatch | FillT::CrossHatch => self.set_svg_plot_style(width, false, "fill:none"),
            FillT::FilledWithBgBodycolor | FillT::FilledShape | FillT::FilledWithColor => {
                self.set_svg_plot_style(width, false, "fill-rule:evenodd;");
            }
        }
        let pos = self.base.user_to_device_coordinates(corner_list[0]);
        let mut s = format!("d=\"M {},{}\n", self.p(pos.x), self.p(pos.y));
        for corner in &corner_list[1..corner_list.len() - 1] {
            let pos = self.base.user_to_device_coordinates(*corner);
            write_fixed(&mut s, pos.x, self.precision);
            s.push(',');
            write_fixed(&mut s, pos.y, self.precision);
            s.push('\n');
        }
        if corner_list.first() == corner_list.last() {
            s.push_str("Z\" /> \n");
        } else {
            let pos = self.base.user_to_device_coordinates(*corner_list.last().expect("two corners"));
            s.push_str(&format!("{},{}\n\" /> \n", self.p(pos.x), self.p(pos.y)));
        }
        self.base.write(&s);
    }

    fn plot_image(&mut self, image: &PlotImage, pos: V2, scale_factor: f64) {
        let draw_size = V2D { x: scale_factor * f64::from(image.width), y: scale_factor * f64::from(image.height) };
        let start = V2D::new(f64::from(pos.x) - draw_size.x / 2.0, f64::from(pos.y) - draw_size.y / 2.0).to_v2();
        if draw_size.x == 0.0 || draw_size.y == 0.0 {
            plotter::base_plot_image(self, image, pos, scale_factor);
            return;
        }
        let png = crate::sch::wx_image::plot_png(image, self.base.color_mode);
        // Forced by KiCad: base64::encode (libs/core/base64.cpp) writes no padding.
        let encoded = crate::sch::items::base64_encode(&png).trim_end_matches('=').to_string();
        let pos_dev = self.base.user_to_device_coordinates(start);
        let mut s = format!("<image x=\"{}\" y=\"{}\" xlink:href=\"data:image/png;base64,", f6(pos_dev.x), f6(pos_dev.y));
        for (i, c) in encoded.chars().enumerate() {
            s.push(c);
            if i % 64 == 63 {
                s.push('\n');
            }
        }
        s.push_str(&format!(
            "\"\npreserveAspectRatio=\"none\" width=\"{}\" height=\"{}\"",
            self.p(self.base.user_to_device_size(draw_size.x)),
            self.p(self.base.user_to_device_size(draw_size.y))
        ));
        if image.opacity < 1.0 {
            s.push_str(&format!(" opacity=\"{}\"", self.p(image.opacity)));
        }
        s.push_str(" />");
        self.base.write(&s);
    }

    fn pen_to(&mut self, pos: V2, plume: u8) {
        if plume == b'Z' {
            if self.base.pen_state != b'Z' {
                self.base.write("\" />\n");
                self.base.pen_state = b'Z';
                self.base.pen_lastpos = V2::new(-1, -1);
            }
            return;
        }
        if self.base.pen_state == b'Z' {
            let pos_dev = self.base.user_to_device_coordinates(pos);
            if self.fill_mode != FillT::NoFill {
                self.set_fill_mode(FillT::NoFill);
            }
            self.flush_style();
            self.write_point("<path d=\"M", pos_dev.x, pos_dev.y);
        } else if self.base.pen_state != plume || pos != self.base.pen_lastpos {
            self.flush_style();
            let pos_dev = self.base.user_to_device_coordinates(pos);
            self.write_point("L", pos_dev.x, pos_dev.y);
        }
        self.base.pen_state = plume;
        self.base.pen_lastpos = pos;
    }

    fn start_plot(&mut self, _page_number: &str) -> bool {
        let header = "<?xml version=\"1.0\" standalone=\"no\"?>\n \
                      <!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" \n \
                      \"http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd\"> \n\
                      <svg\n  \
                      xmlns:svg=\"http://www.w3.org/2000/svg\"\n  \
                      xmlns=\"http://www.w3.org/2000/svg\"\n  \
                      xmlns:xlink=\"http://www.w3.org/1999/xlink\"\n  \
                      xmlns:inkscape=\"http://www.inkscape.org/namespaces/inkscape\"\n  \
                      version=\"1.1\"\n";
        self.base.write(header);
        let b = &self.base;
        let line = format!(
            "  width=\"{}mm\" height=\"{}mm\" viewBox=\"{} {} {} {}\">\n",
            self.p(f64::from(b.paper_size.x) / b.ius_per_decimil * 2.54 / 1000.0),
            self.p(f64::from(b.paper_size.y) / b.ius_per_decimil * 2.54 / 1000.0),
            self.p(0.0),
            self.p(0.0),
            self.p(f64::from(b.paper_size.x) * b.iu_per_device_unit),
            self.p(f64::from(b.paper_size.y) * b.iu_per_device_unit)
        );
        self.base.write(&line);
        let file_name = std::path::Path::new(&self.base.filename).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let line = format!("<title>SVG Image created as {} date {} </title>\n", xml_esc(&file_name, false), self.date);
        self.base.write(&line);
        let line = format!("  <desc>Image generated by {} </desc>\n", xml_esc(&self.base.creator, false));
        self.base.write(&line);
        let line = format!(
            "<g style=\"fill:#{:06X}; fill-opacity:{};stroke:#{:06X}; stroke-opacity:{};\n",
            self.brush_rgb_color,
            self.p(self.brush_alpha),
            self.pen_rgb_color,
            self.p(1.0)
        );
        self.base.write(&line);
        self.base.write("stroke-linecap:round; stroke-linejoin:round;\"\n");
        self.base.write(" transform=\"translate(0 0) scale(1 1)\">\n");
        true
    }

    fn end_plot(&mut self) -> bool {
        self.base.write("</g> \n</svg>\n");
        true
    }

    fn text(&mut self, pos: V2, color: &Color4d, text: &str, spec: &TextSpec, data: PlotData) {
        self.set_fill_mode(FillT::NoFill);
        self.set_color(color);
        self.set_current_line_width(spec.pen_width, None);
        self.flush_style();
        let mut text_pos = pos;
        let hjust = match spec.h_justify {
            HAlign::Center => "middle",
            HAlign::Right => "end",
            HAlign::Left => "start",
        };
        match spec.v_justify {
            VAlign::Center => text_pos.y += spec.size.y / 2,
            VAlign::Top => text_pos.y += spec.size.y,
            VAlign::Bottom => {}
        }
        let width_font = spec.font.clone().unwrap_or_else(|| font::get_font("", false, false, &[]));
        let text_width = ki_round_width(&width_font, text, spec.size, self.current_line_width(), spec.bold, spec.italic, spec.metrics);
        let text_size = V2::new(text_width.abs(), (spec.size.x * 4 / 3).abs());
        let anchor_pos_dev = self.base.user_to_device_coordinates(pos);
        let text_pos_dev = self.base.user_to_device_coordinates(text_pos);
        let sz_dev = self.base.user_to_device_size_v(text_size);
        let mut s = String::new();
        if !spec.orient.is_zero() {
            let degrees = if self.base.plot_mirror { spec.orient.as_degrees() } else { -spec.orient.as_degrees() };
            s.push_str(&format!("<g transform=\"rotate({} {} {})\">\n", f6(degrees), self.p(anchor_pos_dev.x), self.p(anchor_pos_dev.y)));
        }
        s.push_str(&format!("<text x=\"{}\" y=\"{}\"\n", self.p(text_pos_dev.x), self.p(text_pos_dev.y)));
        if self.base.plot_mirror != (spec.size.x < 0) {
            s.push_str(&format!("transform=\"scale(-1 1) translate({} 0)\"\n", f6(-2.0 * text_pos_dev.x)));
        }
        s.push_str(&format!(
            "textLength=\"{}\" font-size=\"{}\" lengthAdjust=\"spacingAndGlyphs\"\ntext-anchor=\"{}\" opacity=\"0\" stroke-opacity=\"0\">{}</text>\n",
            self.p(sz_dev.x),
            self.p(sz_dev.y),
            hjust,
            xml_esc(text, false)
        ));
        if !spec.orient.is_zero() {
            s.push_str("</g>\n");
        }
        s.push_str(&format!("<g class=\"stroked-text\"><desc>{}</desc>\n", xml_esc(text, false)));
        self.base.write(&s);
        let mut inner = spec.clone();
        inner.pen_width = self.current_line_width();
        plotter::base_text(self, pos, color, text, &inner, data);
        self.base.write("</g>");
    }

    fn plot_text(&mut self, pos: V2, color: &Color4d, text: &str, attributes: &TextAttributes, font: Option<Font>, metrics: &Metrics, data: PlotData) {
        let mut size = attributes.size;
        if attributes.mirrored {
            size.x = -size.x;
        }
        let spec = TextSpec {
            orient: EdaAngle::degrees(attributes.angle.degrees),
            size,
            h_justify: attributes.halign,
            v_justify: attributes.valign,
            pen_width: attributes.stroke_width,
            italic: attributes.italic,
            bold: attributes.bold,
            multiline: attributes.multiline,
            font,
            metrics,
        };
        self.text(pos, color, text, &spec, data);
    }
}

pub fn ki_round_width(font: &Font, text: &str, size: V2, thickness: i32, bold: bool, italic: bool, metrics: &Metrics) -> i32 {
    font.string_boundary_limits(&crate::text_eval::evaluate_expressions(text), size, thickness, bold, italic, metrics).x
}
