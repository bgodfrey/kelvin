// Port of KiCad 10.0.8 common/plotters/plotter.cpp and include/plotters/plotter.h.

use crate::font::{self, Font, Glyph, Metrics, TextAttributes};
use crate::geom::eda_angle::{ANGLE_0, ANGLE_180, ANGLE_90, EdaAngle};
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::trigo::{calc_arc_center_d, rotate_point};
use crate::geom::util::ki_round;
use crate::geom::{V2, V2D};
use crate::sch::common::LineStyle;
use crate::settings::color4d::Color4d;

use super::pslike;
use super::render_settings::RenderSettings;
use super::{DO_NOT_SET_LINE_WIDTH, USE_DEFAULT_LINE_WIDTH};

pub use crate::font::{HAlign, VAlign};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlotFormat {
    Hpgl,
    Gerber,
    Post,
    Dxf,
    Pdf,
    Svg,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FillT {
    NoFill = 1,
    FilledShape,
    FilledWithBgBodycolor,
    FilledWithColor,
    Hatch,
    ReverseHatch,
    CrossHatch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlotTextMode {
    Stroke,
    Native,
    Phantom,
    Default,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PageSettings {
    pub size_mils: V2D,
    pub type_name: String,
    pub portrait: bool,
}

impl Default for PageSettings {
    fn default() -> PageSettings {
        PageSettings { size_mils: V2D { x: 11693.0, y: 8268.0 }, type_name: "A4".to_string(), portrait: false }
    }
}

impl PageSettings {
    pub fn is_custom(&self) -> bool {
        self.type_name == "User"
    }
}

pub type PlotData<'a> = Option<&'a super::gerber_metadata::GbrMetadata>;

#[derive(Clone)]
pub struct TextSpec<'a> {
    pub orient: EdaAngle,
    pub size: V2,
    pub h_justify: HAlign,
    pub v_justify: VAlign,
    pub pen_width: i32,
    pub italic: bool,
    pub bold: bool,
    pub multiline: bool,
    pub font: Option<Font>,
    pub metrics: &'a Metrics,
}

#[derive(Debug, Clone)]
pub struct PlotterBase {
    pub plot_scale: f64,
    pub ius_per_decimil: f64,
    pub iu_per_device_unit: f64,
    pub plot_offset: V2,
    pub plot_mirror: bool,
    pub mirror_is_horizontal: bool,
    pub yaxis_reversed: bool,
    pub color_mode: bool,
    pub negative_mode: bool,
    pub current_pen_width: i32,
    pub pen_state: u8,
    pub pen_lastpos: V2,
    pub creator: String,
    pub filename: String,
    pub title: String,
    pub author: String,
    pub subject: String,
    pub page_info: PageSettings,
    pub paper_size: V2,
    pub header_extra_lines: Vec<String>,
    pub render_settings: RenderSettings,
    pub layer: i32,
    pub out: Vec<u8>,
}

impl Default for PlotterBase {
    fn default() -> PlotterBase {
        PlotterBase {
            plot_scale: 1.0,
            ius_per_decimil: 1.0,
            iu_per_device_unit: 1.0,
            plot_offset: V2::ZERO,
            plot_mirror: false,
            mirror_is_horizontal: true,
            yaxis_reversed: false,
            color_mode: false,
            negative_mode: false,
            current_pen_width: -1,
            pen_state: b'Z',
            pen_lastpos: V2::ZERO,
            creator: String::new(),
            filename: String::new(),
            title: String::new(),
            author: String::new(),
            subject: String::new(),
            page_info: PageSettings::default(),
            paper_size: V2::ZERO,
            header_extra_lines: Vec::new(),
            render_settings: RenderSettings::default(),
            layer: -1,
            out: Vec::new(),
        }
    }
}

impl PlotterBase {
    pub fn write(&mut self, text: &str) {
        self.out.extend_from_slice(text.as_bytes());
    }

    pub fn write_fmt(&mut self, text: std::fmt::Arguments) {
        std::io::Write::write_fmt(&mut self.out, text).expect("a Vec takes every byte");
    }

    pub fn user_to_device_coordinates(&self, coordinate: V2) -> V2D {
        let pos = coordinate - self.plot_offset;
        let mut x = f64::from(pos.x) * self.plot_scale;
        let mut y = f64::from(self.paper_size.y) - f64::from(pos.y) * self.plot_scale;
        if self.plot_mirror {
            if self.mirror_is_horizontal {
                x = f64::from(self.paper_size.x) - f64::from(pos.x) * self.plot_scale;
            } else {
                y = f64::from(pos.y) * self.plot_scale;
            }
        }
        if self.yaxis_reversed {
            y = f64::from(self.paper_size.y) - y;
        }
        V2D { x: x * self.iu_per_device_unit, y: y * self.iu_per_device_unit }
    }

    pub fn user_to_device_size_v(&self, size: V2) -> V2D {
        V2D { x: f64::from(size.x) * self.plot_scale * self.iu_per_device_unit, y: f64::from(size.y) * self.plot_scale * self.iu_per_device_unit }
    }

    pub fn user_to_device_size(&self, size: f64) -> f64 {
        size * self.plot_scale * self.iu_per_device_unit
    }

    pub fn dot_mark_len_iu(&self, line_width: i32) -> f64 {
        self.user_to_device_size(self.render_settings.dot_length(line_width))
    }

    pub fn dash_mark_len_iu(&self, line_width: i32) -> f64 {
        self.user_to_device_size(self.render_settings.dash_length(line_width))
    }

    pub fn dash_gap_len_iu(&self, line_width: i32) -> f64 {
        self.user_to_device_size(self.render_settings.gap_length(line_width))
    }

    pub fn plotter_arc_low_def(&self) -> i32 {
        (self.ius_per_decimil * 8.0) as i32
    }

    pub fn plotter_arc_high_def(&self) -> i32 {
        (self.ius_per_decimil * 2.0) as i32
    }

    pub fn set_paper_size_from_page(&mut self, ius_per_decimil: f64) {
        let factor = (10.0 * ius_per_decimil) as i32;
        let mils = self.page_info.size_mils;
        self.paper_size = V2::new(clamp_to_i32(mils.x).wrapping_mul(factor), clamp_to_i32(mils.y).wrapping_mul(factor));
    }
}

pub fn clamp_to_i32(value: f64) -> i32 {
    value.clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
}

pub trait Plotter {
    fn base(&self) -> &PlotterBase;
    fn base_mut(&mut self) -> &mut PlotterBase;

    fn plotter_type(&self) -> PlotFormat;
    fn start_plot(&mut self, page_number: &str) -> bool;
    fn end_plot(&mut self) -> bool;

    fn set_negative(&mut self, negative: bool) {
        self.base_mut().negative_mode = negative;
    }

    fn set_color_mode(&mut self, color_mode: bool) {
        self.base_mut().color_mode = color_mode;
    }

    fn color_mode(&self) -> bool {
        self.base().color_mode
    }

    fn set_render_settings(&mut self, settings: RenderSettings) {
        self.base_mut().render_settings = settings;
    }

    fn render_settings(&self) -> &RenderSettings {
        &self.base().render_settings
    }

    fn set_page_settings(&mut self, page: PageSettings) {
        self.base_mut().page_info = page;
    }

    fn set_plot_mirrored(&mut self, mirror: bool) {
        self.base_mut().plot_mirror = mirror;
    }

    fn set_current_line_width(&mut self, width: i32, data: PlotData);

    fn current_line_width(&self) -> i32 {
        self.base().current_pen_width
    }

    fn set_color(&mut self, color: &Color4d);
    fn set_dash(&mut self, line_width: i32, line_style: LineStyle);

    fn set_creator(&mut self, creator: &str) {
        self.base_mut().creator = creator.to_string();
    }

    fn set_title(&mut self, title: &str) {
        self.base_mut().title = title.to_string();
    }

    fn set_author(&mut self, author: &str) {
        self.base_mut().author = author.to_string();
    }

    fn set_subject(&mut self, subject: &str) {
        self.base_mut().subject = subject.to_string();
    }

    fn add_line_to_header(&mut self, line: &str) {
        self.base_mut().header_extra_lines.push(line.to_string());
    }

    fn set_viewport(&mut self, offset: V2, ius_per_decimil: f64, scale: f64, mirror: bool);

    fn open_file(&mut self, full_filename: &str) -> bool {
        self.base_mut().filename = full_filename.to_string();
        true
    }

    fn ius_per_decimil(&self) -> f64 {
        self.base().ius_per_decimil
    }

    fn rect(&mut self, p1: V2, p2: V2, fill: FillT, width: i32, corner_radius: i32);
    fn circle(&mut self, pos: V2, diametre: i32, fill: FillT, width: i32);

    fn arc_3pt(&mut self, start: V2D, mid: V2D, end: V2D, fill: FillT, width: i32) {
        base_arc_3pt(self, start, mid, end, fill, width);
    }

    fn arc(&mut self, center: V2D, start_angle: EdaAngle, angle: EdaAngle, radius: f64, fill: FillT, width: i32) {
        self.poly_arc(center, start_angle, angle, radius, fill, width);
    }

    fn bezier_curve(&mut self, start: V2, control1: V2, control2: V2, end: V2, tolerance: i32, line_thickness: i32) {
        base_bezier_curve(self, start, control1, control2, end, tolerance, line_thickness);
    }

    fn pen_to(&mut self, pos: V2, plume: u8);

    fn move_to(&mut self, pos: V2) {
        self.pen_to(pos, b'U');
    }

    fn line_to(&mut self, pos: V2) {
        self.pen_to(pos, b'D');
    }

    fn finish_to(&mut self, pos: V2) {
        self.pen_to(pos, b'D');
        self.pen_to(pos, b'Z');
    }

    fn pen_finish(&mut self) {
        self.pen_to(V2::ZERO, b'Z');
    }

    fn plot_poly(&mut self, corner_list: &[V2], fill: FillT, width: i32, data: PlotData);

    fn plot_poly_chain(&mut self, line_chain: &ShapeLineChain, fill: FillT, width: i32, data: PlotData) {
        base_plot_poly_chain(self, line_chain, fill, width, data);
    }

    fn plot_image(&mut self, image: &PlotImage, pos: V2, scale_factor: f64) {
        base_plot_image(self, image, pos, scale_factor);
    }

    fn thick_segment(&mut self, start: V2, end: V2, width: i32, data: PlotData) {
        base_thick_segment(self, start, end, width, data);
    }

    fn thick_arc_shape(&mut self, center: V2D, mid: V2D, start: V2D, end: V2D, data: PlotData, width: i32) {
        let start_angle = EdaAngle::from_vector_d(start - center);
        let end_angle = EdaAngle::from_vector_d(end - center);
        let mut angle = end_angle - start_angle;
        let det = (end - start).cross(mid - start);
        if det <= 0.0 {
            angle.normalize();
        } else {
            angle.normalize_negative();
        }
        let radius = (start - center).euclidean_norm();
        self.thick_arc(center, start_angle, angle, radius, width, data);
    }

    fn thick_arc(&mut self, centre: V2D, start_angle: EdaAngle, angle: EdaAngle, radius: f64, width: i32, _data: PlotData) {
        self.arc(centre, start_angle, angle, radius, FillT::NoFill, width);
    }

    fn thick_rect(&mut self, p1: V2, p2: V2, width: i32, _data: PlotData) {
        self.rect(p1, p2, FillT::NoFill, width, 0);
    }

    fn thick_circle(&mut self, pos: V2, diametre: i32, width: i32, _data: PlotData) {
        self.circle(pos, diametre, FillT::NoFill, width);
    }

    fn filled_circle(&mut self, pos: V2, diametre: i32, _data: PlotData) {
        self.circle(pos, diametre, FillT::FilledShape, 0);
    }

    fn thick_oval(&mut self, pos: V2, size: V2, orient: EdaAngle, width: i32, data: PlotData) {
        base_thick_oval(self, pos, size, orient, width, data);
    }

    fn thick_poly(&mut self, poly: &ShapePolySet, width: i32, data: PlotData) {
        self.plot_poly_chain(poly.coutline(0), FillT::NoFill, width, data);
    }

    fn flash_pad_circle(&mut self, pad_pos: V2, diameter: i32, data: PlotData) {
        pslike::flash_pad_circle(self, pad_pos, diameter, data);
    }

    fn flash_pad_oval(&mut self, pad_pos: V2, size: V2, pad_orient: EdaAngle, data: PlotData) {
        pslike::flash_pad_oval(self, pad_pos, size, pad_orient, data);
    }

    fn flash_pad_rect(&mut self, pad_pos: V2, size: V2, pad_orient: EdaAngle, data: PlotData) {
        pslike::flash_pad_rect(self, pad_pos, size, pad_orient, data);
    }

    fn flash_pad_round_rect(&mut self, pad_pos: V2, size: V2, corner_radius: i32, orient: EdaAngle, data: PlotData) {
        pslike::flash_pad_round_rect(self, pad_pos, size, corner_radius, orient, data);
    }

    fn flash_pad_custom(&mut self, _pad_pos: V2, _size: V2, _pad_orient: EdaAngle, polygons: &ShapePolySet, data: PlotData) {
        pslike::flash_pad_custom(self, polygons, data);
    }

    fn flash_pad_trapez(&mut self, pad_pos: V2, corners: &[V2; 4], pad_orient: EdaAngle, data: PlotData) {
        pslike::flash_pad_trapez(self, pad_pos, corners, pad_orient, data);
    }

    fn flash_regular_polygon(&mut self, _shape_pos: V2, _diameter: i32, _corner_count: i32, _orient: EdaAngle, _data: PlotData) {}

    fn text(&mut self, pos: V2, color: &Color4d, text: &str, spec: &TextSpec, data: PlotData) {
        base_text(self, pos, color, text, spec, data);
    }

    fn plot_text(&mut self, pos: V2, color: &Color4d, text: &str, attributes: &TextAttributes, font: Option<Font>, metrics: &Metrics, data: PlotData) {
        base_plot_text(self, pos, color, text, attributes, font, metrics, data);
    }

    fn hyperlink_box(&mut self, _box: crate::geom::box2::Box2I, _destination_url: &str) {}

    fn hyperlink_menu(&mut self, _box: crate::geom::box2::Box2I, _dest_urls: &[String]) {}

    fn bookmark(&mut self, _box: crate::geom::box2::Box2I, _name: &str, _group_name: &str) {}

    fn marker(&mut self, position: V2, diametre: i32, shape_id: u32) {
        base_marker(self, position, diametre, shape_id);
    }

    fn set_layer_polarity(&mut self, _positive: bool) {}

    fn set_text_mode(&mut self, _mode: PlotTextMode) {}

    fn set_gerber_coordinates_format(&mut self, _resolution: i32, _use_inches: bool) {}

    fn set_svg_coordinates_format(&mut self, _precision: usize) {}

    fn start_block(&mut self, _data: PlotData) {}

    fn end_block(&mut self, _data: PlotData) {}

    fn poly_arc(&mut self, center: V2D, start_angle: EdaAngle, angle: EdaAngle, radius: f64, fill: FillT, width: i32) {
        base_poly_arc(self, center, start_angle, angle, radius, fill, width);
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlotImage {
    pub kind: BitmapType,
    pub width: i32,
    pub height: i32,
    pub rgba: Vec<u8>,
    pub has_alpha: bool,
    pub mask: Option<[u8; 3]>,
    pub palette: bool,
    pub resolution: Option<ImageResolution>,
    pub opacity: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BitmapType {
    Png,
    Jpeg,
    Bmp,
    Gif,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageResolution {
    pub x: u32,
    pub y: u32,
    pub per_cm: bool,
}

pub fn base_arc_3pt<P: Plotter + ?Sized>(p: &mut P, start: V2D, mid: V2D, end: V2D, fill: FillT, width: i32) {
    let center = calc_arc_center_d(start, mid, end);
    let start_angle = EdaAngle::from_vector_d(start - center);
    let end_angle = EdaAngle::from_vector_d(end - center);
    let det = (end - start).cross(mid - start);
    let cw = det <= 0.0;
    let mut angle = end_angle - start_angle;
    if cw {
        angle.normalize();
    } else {
        angle.normalize_negative();
    }
    let radius = (start - center).euclidean_norm();
    p.arc(center, start_angle, angle, radius, fill, width);
}

pub fn base_poly_arc<P: Plotter + ?Sized>(p: &mut P, center: V2D, start_angle: EdaAngle, angle: EdaAngle, radius: f64, fill: FillT, width: i32) {
    let mut start_angle = start_angle;
    let mut end_angle = start_angle + angle;
    let delta = EdaAngle::degrees(5.0);
    if angle < ANGLE_0 {
        std::mem::swap(&mut start_angle, &mut end_angle);
    }
    p.set_current_line_width(width, None);
    let start = V2::new(ki_round(center.x + radius * start_angle.cos()), ki_round(center.y + radius * start_angle.sin()));
    let center_i = V2::new(clamp_to_i32(center.x), clamp_to_i32(center.y));
    if fill != FillT::NoFill {
        p.move_to(center_i);
        p.line_to(start);
    } else {
        p.move_to(start);
    }
    let mut ii = start_angle + delta;
    while ii < end_angle {
        let end = V2::new(ki_round(center.x + radius * ii.cos()), ki_round(center.y + radius * ii.sin()));
        p.line_to(end);
        ii += delta;
    }
    let end = V2::new(ki_round(center.x + radius * end_angle.cos()), ki_round(center.y + radius * end_angle.sin()));
    if fill != FillT::NoFill {
        p.line_to(end);
        p.finish_to(center_i);
    } else {
        p.finish_to(end);
    }
}

pub fn base_bezier_curve<P: Plotter + ?Sized>(p: &mut P, start: V2, control1: V2, control2: V2, end: V2, tolerance: i32, line_thickness: i32) {
    let approx = font::bezier::cubic_points([start, control1, control2, end], tolerance);
    p.set_current_line_width(line_thickness, None);
    p.move_to(start);
    if approx.len() > 2 {
        for point in &approx[1..approx.len() - 1] {
            p.line_to(*point);
        }
    }
    p.finish_to(end);
}

pub fn base_plot_image<P: Plotter + ?Sized>(p: &mut P, image: &PlotImage, pos: V2, scale_factor: f64) {
    let size = V2D::new(f64::from(image.width) * scale_factor, f64::from(image.height) * scale_factor).to_v2();
    let start = V2::new(pos.x - size.x / 2, pos.y - size.y / 2);
    let end = start + size;
    p.rect(start, end, FillT::NoFill, USE_DEFAULT_LINE_WIDTH, 0);
}

pub fn base_marker<P: Plotter + ?Sized>(p: &mut P, position: V2, diametre: i32, shape_id: u32) {
    const MARKER_PATTERNS: [u8; 58] = [
        0o003, 0o100, 0o014, 0o040, 0o020, 0o103, 0o017, 0o043, 0o023, 0o114, 0o140, 0o120, 0o054, 0o034, 0o060, 0o117,
        0o143, 0o123, 0o057, 0o037, 0o063, 0o154, 0o134, 0o074, 0o174, 0o163, 0o157, 0o137, 0o077, 0o177, 0o110, 0o104,
        0o101, 0o050, 0o044, 0o041, 0o030, 0o024, 0o021, 0o150, 0o144, 0o141, 0o130, 0o124, 0o121, 0o070, 0o064, 0o061,
        0o170, 0o164, 0o161, 0o102, 0o042, 0o022, 0o142, 0o122, 0o062, 0o162,
    ];
    let radius = diametre / 2;
    let Some(&pat) = MARKER_PATTERNS.get(shape_id as usize) else {
        marker_circle(p, position, radius);
        return;
    };
    if pat & 0o001 != 0 {
        p.move_to(V2::new(position.x - radius, position.y - radius));
        p.finish_to(V2::new(position.x + radius, position.y + radius));
    }
    if pat & 0o002 != 0 {
        p.move_to(V2::new(position.x + radius, position.y - radius));
        p.finish_to(V2::new(position.x - radius, position.y + radius));
    }
    if pat & 0o004 != 0 {
        p.move_to(V2::new(position.x, position.y - radius));
        p.finish_to(V2::new(position.x, position.y + radius));
    }
    if pat & 0o010 != 0 {
        p.move_to(V2::new(position.x - radius, position.y));
        p.finish_to(V2::new(position.x + radius, position.y));
    }
    if pat & 0o020 != 0 {
        let corners = [
            V2::new(position.x, position.y + radius),
            V2::new(position.x + radius, position.y),
            V2::new(position.x, position.y - radius),
            V2::new(position.x - radius, position.y),
            V2::new(position.x, position.y + radius),
        ];
        let width = p.current_line_width();
        p.plot_poly(&corners, FillT::NoFill, width, None);
    }
    if pat & 0o040 != 0 {
        let r = ki_round(f64::from(radius) / 1.4142);
        let corners = [
            V2::new(position.x + r, position.y + r),
            V2::new(position.x + r, position.y - r),
            V2::new(position.x - r, position.y - r),
            V2::new(position.x - r, position.y + r),
            V2::new(position.x + r, position.y + r),
        ];
        let width = p.current_line_width();
        p.plot_poly(&corners, FillT::NoFill, width, None);
    }
    if pat & 0o100 != 0 {
        marker_circle(p, position, radius);
    }
}

fn marker_circle<P: Plotter + ?Sized>(p: &mut P, position: V2, radius: i32) {
    let width = p.current_line_width();
    p.circle(position, radius * 2, FillT::NoFill, width);
}

pub fn base_thick_oval<P: Plotter + ?Sized>(p: &mut P, pos: V2, size: V2, orient: EdaAngle, width: i32, data: PlotData) {
    p.set_current_line_width(width, data);
    let mut orient = orient;
    let mut size = size;
    if size.x > size.y {
        std::mem::swap(&mut size.x, &mut size.y);
        orient += ANGLE_90;
    }
    let deltaxy = size.y - size.x;
    let radius = size.x / 2;
    let half_height = deltaxy / 2;
    let mut corners = [
        V2::new(-radius, -half_height),
        V2::new(-radius, half_height),
        V2::new(0, half_height),
        V2::new(radius, half_height),
        V2::new(radius, -half_height),
        V2::new(0, -half_height),
    ];
    for corner in &mut corners {
        rotate_point(corner, orient);
        *corner += pos;
    }
    p.move_to(corners[0]);
    p.finish_to(corners[1]);
    p.arc(V2D::from(corners[2]), -orient, ANGLE_180, f64::from(radius), FillT::NoFill, width);
    p.move_to(corners[3]);
    p.finish_to(corners[4]);
    p.arc(V2D::from(corners[5]), -orient, -ANGLE_180, f64::from(radius), FillT::NoFill, width);
}

pub fn base_thick_segment<P: Plotter + ?Sized>(p: &mut P, start: V2, end: V2, width: i32, data: PlotData) {
    if start == end {
        let mut diameter = width;
        if width == USE_DEFAULT_LINE_WIDTH {
            p.set_current_line_width(width, data);
            diameter = p.current_line_width();
        } else if width == DO_NOT_SET_LINE_WIDTH {
            diameter = p.current_line_width();
        }
        if diameter < 0 {
            return;
        }
        p.circle(start, diameter, FillT::FilledShape, 0);
    } else {
        p.set_current_line_width(width, None);
        p.move_to(start);
        p.finish_to(end);
    }
}

pub fn base_plot_poly_chain<P: Plotter + ?Sized>(p: &mut P, line_chain: &ShapeLineChain, fill: FillT, width: i32, data: PlotData) {
    let mut corners: Vec<V2> = line_chain.cpoints().to_vec();
    if line_chain.is_closed() && corners.first() != corners.last() {
        corners.push(line_chain.cpoint(0));
    }
    p.plot_poly(&corners, fill, width, data);
}

fn draw_glyphs<P: Plotter + ?Sized>(p: &mut P, glyphs: &[Glyph], mut stroke: impl FnMut(&mut P, V2, V2), data: PlotData) {
    for glyph in glyphs {
        match glyph {
            Glyph::Stroke(_) => {
                for segment in glyph.stroke_segments() {
                    stroke(p, segment.start, segment.end);
                }
            }
            Glyph::Outline(outline) => {
                let mut set = ShapePolySet::new();
                for polygon in &outline.polygons {
                    let index = set.add_outline(&ShapeLineChain::from_points(&polygon.outline, true));
                    for hole in &polygon.holes {
                        set.add_hole(&ShapeLineChain::from_points(hole, true), index);
                    }
                }
                if set.has_holes() {
                    set.fracture(true);
                }
                for index in 0..set.outline_count() {
                    let chain = set.coutline(index).clone();
                    p.plot_poly_chain(&chain, FillT::FilledShape, 0, data);
                }
            }
        }
    }
}

fn resolve_font(p: &(impl Plotter + ?Sized), font: Option<Font>) -> Font {
    font.unwrap_or_else(|| font::get_font(&p.render_settings().default_font, false, false, &[]))
}

pub fn base_text<P: Plotter + ?Sized>(p: &mut P, pos: V2, color: &Color4d, text: &str, spec: &TextSpec, data: PlotData) {
    p.set_color(color);
    let mut pen_width = spec.pen_width;
    if pen_width == 0 && spec.bold {
        pen_width = font::text::pen_size_for_bold(spec.size.x.min(spec.size.y));
    }
    if pen_width < 0 {
        pen_width = -pen_width;
    }
    let mut attributes = TextAttributes {
        angle: font::Angle { degrees: spec.orient.as_degrees() },
        stroke_width: pen_width,
        italic: spec.italic,
        bold: spec.bold,
        halign: spec.h_justify,
        valign: spec.v_justify,
        size: spec.size,
        ..TextAttributes::default()
    };
    if attributes.size.x < 0 {
        attributes.size.x = -attributes.size.x;
        attributes.mirrored = true;
    }
    let font = resolve_font(p, spec.font.clone());
    let glyphs = font.draw(&crate::text_eval::evaluate_expressions(text), pos, V2::ZERO, &attributes, spec.metrics);
    draw_glyphs(
        p,
        &glyphs,
        |p, a, b| {
            p.set_current_line_width(pen_width, None);
            p.move_to(a);
            p.line_to(b);
            p.pen_finish();
        },
        data,
    );
}

#[allow(clippy::too_many_arguments)]
pub fn base_plot_text<P: Plotter + ?Sized>(
    p: &mut P,
    pos: V2,
    color: &Color4d,
    text: &str,
    attributes: &TextAttributes,
    font: Option<Font>,
    metrics: &Metrics,
    data: PlotData,
) {
    let mut attributes = attributes.clone();
    let mut pen_width = attributes.stroke_width;
    p.set_color(color);
    p.set_current_line_width(pen_width, data);
    if pen_width == 0 && attributes.bold {
        pen_width = font::text::pen_size_for_bold(attributes.size.x.min(attributes.size.y));
    }
    if pen_width < 0 {
        pen_width = -pen_width;
    }
    attributes.stroke_width = pen_width;
    let font = resolve_font(p, font);
    let glyphs = font.draw(&crate::text_eval::evaluate_expressions(text), pos, V2::ZERO, &attributes, metrics);
    draw_glyphs(
        p,
        &glyphs,
        |p, a, b| {
            p.move_to(a);
            p.line_to(b);
            p.pen_finish();
        },
        data,
    );
}
