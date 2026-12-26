// Port of KiCad 10.0.8 common/plotters/PS_plotter.cpp (PS_PLOTTER and PSLIKE_PLOTTER::computeTextParameters).

use crate::font::{Font, Metrics, TextAttributes};
use crate::geom::box2::Box2I;
use crate::geom::eda_angle::{ANGLE_0, EdaAngle};
use crate::geom::shape_rect::ShapeRect;
use crate::geom::trigo::rotate_point;
use crate::geom::util::ki_round;
use crate::geom::{V2, V2D};
use crate::sch::common::LineStyle;
use crate::settings::color4d::Color4d;

use super::fmt::general;
use super::plotter::{self, FillT, HAlign, PlotData, PlotFormat, PlotImage, PlotTextMode, Plotter, PlotterBase, TextSpec, VAlign};
use super::pslike::{self, POSTSCRIPT_TEXT_ASCENT, PsLike, encode_string_for_plotter, get_fill_id, return_postscript_text_width};
use super::{DO_NOT_SET_LINE_WIDTH, USE_DEFAULT_LINE_WIDTH};

const PS_MACRO: &str = "%%BeginProlog\n\
/line { newpath moveto lineto stroke } bind def\n\
/cir0 { newpath 0 360 arc stroke } bind def\n\
/cir1 { newpath 0 360 arc gsave fill grestore stroke } bind def\n\
/cir2 { newpath 0 360 arc gsave fill grestore stroke } bind def\n\
/arc0 { newpath arc stroke } bind def\n\
/arc1 { newpath 4 index 4 index moveto arc closepath gsave fill\n    grestore stroke } bind def\n\
/arc2 { newpath 4 index 4 index moveto arc closepath gsave fill\n    grestore stroke } bind def\n\
/poly0 { stroke } bind def\n\
/poly1 { closepath gsave fill grestore stroke } bind def\n\
/poly2 { closepath gsave fill grestore stroke } bind def\n\
/rect0 { rectstroke } bind def\n\
/rect1 { rectfill } bind def\n\
/rect2 { rectfill } bind def\n\
/linemode0 { 0 setlinecap 0 setlinejoin 0 setlinewidth } bind def\n\
/linemode1 { 1 setlinecap 1 setlinejoin } bind def\n\
/dashedline { [200] 100 setdash } bind def\n\
/solidline { [] 0 setdash } bind def\n\
/phantomshow { moveto\n    /KicadFont findfont 0.000001 scalefont setfont\n    show } bind def\n\
/textshow { gsave\n    findfont exch scalefont setfont concat 1 scale 0 0 moveto show\n    } bind def\n\
/reencodefont {\n  findfont dup length dict begin\n  { 1 index /FID ne\n    { def }\n    { pop pop } ifelse\n  } forall\n  /Encoding ISOLatin1Encoding def\n  currentdict\n  end } bind def\n\
/KicadFont /Helvetica reencodefont definefont pop\n\
/KicadFont-Bold /Helvetica-Bold reencodefont definefont pop\n\
/KicadFont-Oblique /Helvetica-Oblique reencodefont definefont pop\n\
/KicadFont-BoldOblique /Helvetica-BoldOblique reencodefont definefont pop\n\
%%EndProlog\n";

fn g(value: f64) -> String {
    general(value, 6)
}

use crate::ctext::to_v2i;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextParameters {
    pub widening_factor: f64,
    pub ctm: [f64; 6],
    pub height_factor: f64,
}

#[allow(clippy::too_many_arguments)]
pub fn compute_text_parameters(
    base: &PlotterBase,
    pos: V2,
    text: &str,
    orient: EdaAngle,
    size: V2,
    mirror: bool,
    h_justify: HAlign,
    v_justify: VAlign,
    width: i32,
    italic: bool,
) -> TextParameters {
    let tw = return_postscript_text_width(text, size.x, italic, width != 0);
    let th = size.y;
    let dx = match h_justify {
        HAlign::Center => -tw / 2,
        HAlign::Right => -tw,
        HAlign::Left => 0,
    };
    let dy = match v_justify {
        VAlign::Center => th / 2,
        VAlign::Top => th,
        VAlign::Bottom => 0,
    };
    let mut delta = V2::new(dx, dy);
    rotate_point(&mut delta, orient);
    let pos_dev = base.user_to_device_coordinates(pos + delta);
    let sz_dev = base.user_to_device_size_v(size);
    let mut widening_factor = sz_dev.x / sz_dev.y;
    if base.plot_mirror ^ mirror {
        widening_factor = -widening_factor;
    }
    let alpha = if base.plot_mirror { orient.invert().as_radians() } else { orient.as_radians() };
    let (sinalpha, cosalpha) = (alpha.sin(), alpha.cos());
    TextParameters {
        widening_factor,
        ctm: [cosalpha, sinalpha, -sinalpha, cosalpha, pos_dev.x, pos_dev.y],
        height_factor: sz_dev.y / POSTSCRIPT_TEXT_ASCENT,
    }
}

pub struct PsPlotter {
    pub base: PlotterBase,
    pub text_mode: PlotTextMode,
    pub plot_scale_adj_x: f64,
    pub plot_scale_adj_y: f64,
    pub creation_date: String,
}

impl PsPlotter {
    pub fn new() -> PsPlotter {
        PsPlotter {
            base: PlotterBase::default(),
            text_mode: PlotTextMode::Stroke,
            plot_scale_adj_x: 1.0,
            plot_scale_adj_y: 1.0,
            creation_date: String::new(),
        }
    }

    fn write_bytes(&mut self, bytes: &[u8]) {
        self.base.out.extend_from_slice(bytes);
    }

    fn phantom_text(&mut self, pos: V2, text: &str) {
        if self.text_mode == PlotTextMode::Phantom {
            let mut line = encode_string_for_plotter(text);
            let pos_dev = self.base.user_to_device_coordinates(pos);
            line.extend_from_slice(format!(" {} {} phantomshow\n", g(pos_dev.x), g(pos_dev.y)).as_bytes());
            self.write_bytes(&line);
        }
    }
}

impl Default for PsPlotter {
    fn default() -> PsPlotter {
        PsPlotter::new()
    }
}

impl PsLike for PsPlotter {
    fn emit_set_rgb_color(&mut self, r: f64, g: f64, b: f64, a: f64) {
        let (mut r, mut g, mut b) = (r, g, b);
        if a < 1.0 {
            r = (r * a) + (1.0 - a);
            g = (g * a) + (1.0 - a);
            b = (b * a) + (1.0 - a);
        }
        let line = format!("{} {} {} setrgbcolor\n", general(r, 3), general(g, 3), general(b, 3));
        self.base.write(&line);
    }
}

impl Plotter for PsPlotter {
    fn base(&self) -> &PlotterBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut PlotterBase {
        &mut self.base
    }

    fn plotter_type(&self) -> PlotFormat {
        PlotFormat::Post
    }

    fn set_text_mode(&mut self, mode: PlotTextMode) {
        if mode != PlotTextMode::Default {
            self.text_mode = mode;
        }
    }

    fn set_viewport(&mut self, offset: V2, ius_per_decimil: f64, scale: f64, mirror: bool) {
        self.base.plot_mirror = mirror;
        self.base.plot_offset = offset;
        self.base.plot_scale = scale;
        self.base.ius_per_decimil = ius_per_decimil;
        self.base.iu_per_device_unit = 1.0 / ius_per_decimil;
        self.base.set_paper_size_from_page(ius_per_decimil);
    }

    fn set_current_line_width(&mut self, width: i32, _data: PlotData) {
        let width = match width {
            DO_NOT_SET_LINE_WIDTH => return,
            USE_DEFAULT_LINE_WIDTH => self.base.render_settings.default_pen_width,
            0 => 1,
            width => width,
        };
        if width != self.current_line_width() {
            let line = format!("{} setlinewidth\n", g(self.base.user_to_device_size(f64::from(width))));
            self.base.write(&line);
        }
        self.base.current_pen_width = width;
    }

    fn set_color(&mut self, color: &Color4d) {
        pslike::set_color(self, color);
    }

    fn set_dash(&mut self, line_width: i32, line_style: LineStyle) {
        let b = &self.base;
        let (dash, gap, dot) =
            (b.dash_mark_len_iu(line_width) as i32, b.dash_gap_len_iu(line_width) as i32, b.dot_mark_len_iu(line_width) as i32);
        let line = match line_style {
            LineStyle::Dash => format!("[{dash} {gap}] 0 setdash\n"),
            LineStyle::Dot => format!("[{dot} {gap}] 0 setdash\n"),
            LineStyle::DashDot => format!("[{dash} {gap} {dot} {gap}] 0 setdash\n"),
            LineStyle::DashDotDot => format!("[{dash} {gap} {dot} {gap} {dot} {gap}] 0 setdash\n"),
            LineStyle::Default | LineStyle::Solid => "solidline\n".to_string(),
        };
        self.base.write(&line);
    }

    fn rect(&mut self, p1: V2, p2: V2, fill: FillT, width: i32, corner_radius: i32) {
        self.set_current_line_width(width, None);
        if fill == FillT::NoFill && self.current_line_width() <= 0 {
            return;
        }
        if corner_radius > 0 {
            let mut bbox = Box2I::from_size(p1, V2::new(p2.x - p1.x, p2.y - p1.y));
            bbox.normalize();
            let mut rect = ShapeRect::from_box(&bbox);
            rect.set_radius(corner_radius);
            self.plot_poly_chain(&rect.outline(), fill, width, None);
            return;
        }
        let p1_dev = self.base.user_to_device_coordinates(p1);
        let p2_dev = self.base.user_to_device_coordinates(p2);
        let line = format!("{} {} {} {} rect{}\n", g(p1_dev.x), g(p1_dev.y), g(p2_dev.x - p1_dev.x), g(p2_dev.y - p1_dev.y), get_fill_id(fill));
        self.base.write(&line);
    }

    fn circle(&mut self, pos: V2, diametre: i32, fill: FillT, width: i32) {
        self.set_current_line_width(width, None);
        if fill == FillT::NoFill && self.current_line_width() <= 0 {
            return;
        }
        let pos_dev = self.base.user_to_device_coordinates(pos);
        let radius = self.base.user_to_device_size(f64::from(diametre) / 2.0);
        let line = format!("{} {} {} cir{}\n", g(pos_dev.x), g(pos_dev.y), g(radius), get_fill_id(fill));
        self.base.write(&line);
    }

    fn arc(&mut self, center: V2D, start_angle: EdaAngle, angle: EdaAngle, radius: f64, fill: FillT, width: i32) {
        let center_device = self.base.user_to_device_coordinates(to_v2i(center));
        let radius_device = self.base.user_to_device_size(radius);
        let end_a = start_angle + angle;
        let start = V2D { x: radius * start_angle.cos(), y: radius * start_angle.sin() } + center;
        let end = V2D { x: radius * end_a.cos(), y: radius * end_a.sin() } + center;
        let start_device = self.base.user_to_device_coordinates(to_v2i(start));
        let end_device = self.base.user_to_device_coordinates(to_v2i(end));
        let mut start_angle_dev = EdaAngle::from_vector_d(start_device - center_device);
        let mut end_angle_dev = EdaAngle::from_vector_d(end_device - center_device);
        if !self.base.plot_mirror ^ (angle < ANGLE_0) {
            std::mem::swap(&mut start_angle_dev, &mut end_angle_dev);
        }
        self.set_current_line_width(width, None);
        let line = format!(
            "{} {} {} {} {} arc{}\n",
            g(center_device.x),
            g(center_device.y),
            g(radius_device),
            g(start_angle_dev.as_degrees()),
            g(end_angle_dev.as_degrees()),
            get_fill_id(fill)
        );
        self.base.write(&line);
    }

    fn plot_poly(&mut self, corner_list: &[V2], fill: FillT, width: i32, _data: PlotData) {
        self.set_current_line_width(width, None);
        if fill == FillT::NoFill && self.current_line_width() <= 0 {
            return;
        }
        if corner_list.len() <= 1 {
            return;
        }
        let pos = self.base.user_to_device_coordinates(corner_list[0]);
        let mut s = format!("newpath\n{} {} moveto\n", g(pos.x), g(pos.y));
        for corner in &corner_list[1..] {
            let pos = self.base.user_to_device_coordinates(*corner);
            s.push_str(&format!("{} {} lineto\n", g(pos.x), g(pos.y)));
        }
        s.push_str(&format!("poly{}\n", get_fill_id(fill)));
        self.base.write(&s);
    }

    fn plot_image(&mut self, image: &PlotImage, pos: V2, scale_factor: f64) {
        let pix_size = V2::new(image.width, image.height);
        let draw_size = V2D { x: scale_factor * f64::from(pix_size.x), y: scale_factor * f64::from(pix_size.y) };
        let start = V2D::new(f64::from(pos.x) - draw_size.x / 2.0, f64::from(pos.y) + draw_size.y / 2.0).to_v2();
        let end = V2D::new(f64::from(start.x) + draw_size.x, f64::from(start.y) - draw_size.y).to_v2();
        let mut s = String::from("/origstate save def\n");
        s.push_str(&format!("/pix {} string def\n", pix_size.x));
        let start_dev = self.base.user_to_device_coordinates(start);
        s.push_str(&format!("{} {} translate\n", g(start_dev.x), g(start_dev.y)));
        let end_dev = self.base.user_to_device_coordinates(end);
        s.push_str(&format!("{} {} scale\n", g((end_dev.x - start_dev.x).abs()), g((end_dev.y - start_dev.y).abs())));
        s.push_str(&format!("{} {} 8", pix_size.x, pix_size.y));
        s.push_str(&format!(" [{} 0 0 {} 0 {}]\n", pix_size.x, -pix_size.y, pix_size.y));
        s.push_str("{currentfile pix readhexstring pop}\n");
        s.push_str(if self.base.color_mode { "false 3 colorimage\n" } else { "image\n" });
        let mut jj = 0;
        for yy in 0..pix_size.y {
            for xx in 0..pix_size.x {
                if jj >= 16 {
                    jj = 0;
                    s.push('\n');
                }
                jj += 1;
                let index = ((yy * pix_size.x + xx) * 4) as usize;
                let pixel = &image.rgba[index..index + 4];
                let (mut red, mut green, mut blue) = (i32::from(pixel[0]), i32::from(pixel[1]), i32::from(pixel[2]));
                if image.opacity < 1.0 {
                    let alpha = image.opacity * if image.has_alpha { f64::from(pixel[3]) / 255.0 } else { 1.0 };
                    let over_white = |value: i32| ki_round(f64::from(value) * alpha + 255.0 * (1.0 - alpha)) as i32;
                    (red, green, blue) = (over_white(red), over_white(green), over_white(blue));
                } else if image.has_alpha && pixel[3] < 0xFF {
                    let a = (1.0 - (f64::from(pixel[3]) / 255.0)) as f32;
                    red = ((red as f32 + a * 255.0) as i32) & 0xFF;
                    green = ((green as f32 + a * 255.0) as i32) & 0xFF;
                    blue = ((blue as f32 + a * 255.0) as i32) & 0xFF;
                }
                if image.mask.is_some_and(|mask| mask.map(i32::from) == [red, green, blue]) {
                    (red, green, blue) = (0xFF, 0xFF, 0xFF);
                }
                if self.base.color_mode {
                    s.push_str(&format!("{red:02X}{green:02X}{blue:02X}"));
                } else {
                    let grey = ki_round(f64::from(red) * 0.2126 + f64::from(green) * 0.7152 + f64::from(blue) * 0.0722) as u8;
                    s.push_str(&format!("{grey:02X}"));
                }
            }
        }
        s.push('\n');
        s.push_str("origstate restore\n");
        self.base.write(&s);
    }

    fn pen_to(&mut self, pos: V2, plume: u8) {
        if plume == b'Z' {
            if self.base.pen_state != b'Z' {
                self.base.write("stroke\n");
                self.base.pen_state = b'Z';
                self.base.pen_lastpos = V2::new(-1, -1);
            }
            return;
        }
        if self.base.pen_state == b'Z' {
            self.base.write("newpath\n");
        }
        if self.base.pen_state != plume || pos != self.base.pen_lastpos {
            let pos_dev = self.base.user_to_device_coordinates(pos);
            let line = format!("{} {} {}to\n", g(pos_dev.x), g(pos_dev.y), if plume == b'D' { "line" } else { "move" });
            self.base.write(&line);
        }
        self.base.pen_state = plume;
        self.base.pen_lastpos = pos;
    }

    fn start_plot(&mut self, page_number: &str) -> bool {
        const BIG_PTS_PER_MIL: f64 = 0.072;
        self.base.write("%!PS-Adobe-3.0\n");
        let line = format!("%%Creator: {}\n", self.base.creator);
        self.base.write(&line);
        let line = format!("%%CreationDate: {}", self.creation_date);
        self.base.write(&line);
        let mut title = b"%%Title: ".to_vec();
        title.extend_from_slice(&encode_string_for_plotter(&self.base.title));
        title.push(b'\n');
        self.write_bytes(&title);
        self.base.write("%%Pages: 1\n");
        self.base.write("%%PageOrder: Ascend\n");
        let page = &self.base.page_info;
        let mut ps_paper_size = page.size_mils.to_v2();
        if !page.portrait {
            ps_paper_size = V2D::new(page.size_mils.y, page.size_mils.x).to_v2();
        }
        let page_type = if page.is_custom() { "Custom".to_string() } else { page.type_name.clone() };
        let portrait = page.portrait;
        let line = format!(
            "%%BoundingBox: 0 0 {} {}\n",
            (f64::from(ps_paper_size.x) * BIG_PTS_PER_MIL).ceil() as i32,
            (f64::from(ps_paper_size.y) * BIG_PTS_PER_MIL).ceil() as i32
        );
        self.base.write(&line);
        let line = format!(
            "%%DocumentMedia: {} {} {} 0 () ()\n",
            page_type,
            ki_round(f64::from(ps_paper_size.x) * BIG_PTS_PER_MIL),
            ki_round(f64::from(ps_paper_size.y) * BIG_PTS_PER_MIL)
        );
        self.base.write(&line);
        self.base.write(if portrait { "%%Orientation: Portrait\n" } else { "%%Orientation: Landscape\n" });
        self.base.write("%%EndComments\n");
        self.base.write(PS_MACRO);
        let mut line = b"%%Page: ".to_vec();
        line.extend_from_slice(&encode_string_for_plotter(page_number));
        line.extend_from_slice(b" 1\n");
        self.write_bytes(&line);
        self.base.write("%%BeginPageSetup\ngsave\n0.0072 0.0072 scale\nlinemode1\n");
        if !portrait {
            let line = format!("{} 0 translate 90 rotate\n", 10 * ps_paper_size.x);
            self.base.write(&line);
        }
        if self.plot_scale_adj_x != 1.0 || self.plot_scale_adj_y != 1.0 {
            let line = format!("{} {} scale\n", g(self.plot_scale_adj_x), g(self.plot_scale_adj_y));
            self.base.write(&line);
        }
        let line = format!("{} setlinewidth\n", g(self.base.user_to_device_size(f64::from(self.base.render_settings.default_pen_width))));
        self.base.write(&line);
        self.base.write("%%EndPageSetup\n");
        true
    }

    fn end_plot(&mut self) -> bool {
        self.base.write("showpage\ngrestore\n%%EOF\n");
        true
    }

    fn text(&mut self, pos: V2, color: &Color4d, text: &str, spec: &TextSpec, data: PlotData) {
        self.set_current_line_width(spec.pen_width, None);
        self.set_color(color);
        self.phantom_text(pos, text);
        let mut inner = spec.clone();
        inner.pen_width = self.current_line_width();
        plotter::base_text(self, pos, color, text, &inner, data);
    }

    fn plot_text(&mut self, pos: V2, color: &Color4d, text: &str, attributes: &TextAttributes, font: Option<Font>, metrics: &Metrics, data: PlotData) {
        self.set_current_line_width(attributes.stroke_width, None);
        self.set_color(color);
        self.phantom_text(pos, text);
        plotter::base_plot_text(self, pos, color, text, attributes, font, metrics, data);
    }
}

pub fn ctime(seconds: i64) -> String {
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let days = seconds.div_euclid(86_400);
    let second_of_day = seconds.rem_euclid(86_400);
    let (year, month, day) = crate::drawing_sheet::civil_from_days(days);
    format!(
        "{} {}{:3} {:02}:{:02}:{:02} {}\n",
        DAYS[(days + 4).rem_euclid(7) as usize],
        MONTHS[(month - 1) as usize],
        day,
        second_of_day / 3600,
        second_of_day / 60 % 60,
        second_of_day % 60,
        year
    )
}
