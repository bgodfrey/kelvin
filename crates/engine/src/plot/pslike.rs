// Port of KiCad 10.0.8 common/plotters/PS_plotter.cpp (the PSLIKE_PLOTTER part).

use crate::geom::convert_basic_shapes_to_polygon::transform_round_chamfered_rect_to_polygon;
use crate::geom::eda_angle::{ANGLE_90, EdaAngle};
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::trigo::{rotate_point, rotate_point_around};
use crate::geom::util::ki_round;
use crate::geom::V2;
use crate::settings::color4d::Color4d;

use super::plotter::{FillT, PlotData, Plotter};
use super::ps_font_widths::{HV_WIDTHS, HVB_WIDTHS, HVBO_WIDTHS, HVO_WIDTHS};

pub const POSTSCRIPT_TEXT_ASCENT: f64 = 0.718;

pub trait PsLike: Plotter {
    fn emit_set_rgb_color(&mut self, r: f64, g: f64, b: f64, a: f64);
}

pub fn get_fill_id(fill: FillT) -> i32 {
    match fill {
        FillT::NoFill => 0,
        FillT::FilledShape => 1,
        _ => 2,
    }
}

pub fn set_color<P: PsLike + ?Sized>(p: &mut P, color: &Color4d) {
    let base = p.base();
    let (color_mode, negative) = (base.color_mode, base.negative_mode);
    if color_mode {
        if negative {
            p.emit_set_rgb_color(1.0 - color.r, 1.0 - color.g, 1.0 - color.b, color.a);
        } else {
            p.emit_set_rgb_color(color.r, color.g, color.b, color.a);
        }
    } else {
        let k = if *color != Color4d::WHITE { 0.0 } else { 1.0 };
        if negative {
            p.emit_set_rgb_color(1.0 - k, 1.0 - k, 1.0 - k, 1.0);
        } else {
            p.emit_set_rgb_color(k, k, k, 1.0);
        }
    }
}

pub fn flash_pad_oval<P: Plotter + ?Sized>(p: &mut P, pad_pos: V2, size: V2, pad_orient: EdaAngle, data: PlotData) {
    let mut size = size;
    let mut orient = pad_orient;
    if size.x > size.y {
        std::mem::swap(&mut size.x, &mut size.y);
        orient += ANGLE_90;
    }
    let delta = size.y - size.x;
    let mut a = V2::new(0, -delta / 2);
    let mut b = V2::new(0, delta / 2);
    rotate_point(&mut a, orient);
    rotate_point(&mut b, orient);
    p.thick_segment(a + pad_pos, b + pad_pos, size.x, data);
}

pub fn flash_pad_circle<P: Plotter + ?Sized>(p: &mut P, pad_pos: V2, diameter: i32, _data: PlotData) {
    p.circle(pad_pos, diameter, FillT::FilledShape, 0);
}

pub fn flash_pad_rect<P: Plotter + ?Sized>(p: &mut P, pad_pos: V2, size: V2, pad_orient: EdaAngle, data: PlotData) {
    let dx = size.x / 2;
    let dy = size.y / 2;
    let mut corners = vec![
        pad_pos + V2::new(-dx, dy),
        pad_pos + V2::new(-dx, -dy),
        pad_pos + V2::new(dx, -dy),
        pad_pos + V2::new(dx, dy),
    ];
    for corner in &mut corners {
        rotate_point_around(corner, pad_pos, pad_orient);
    }
    corners.push(corners[0]);
    p.plot_poly(&corners, FillT::FilledShape, 0, data);
}

pub fn flash_pad_round_rect<P: Plotter + ?Sized>(p: &mut P, pad_pos: V2, size: V2, corner_radius: i32, orient: EdaAngle, data: PlotData) {
    let mut outline = ShapePolySet::new();
    let error = p.base().plotter_arc_high_def();
    transform_round_chamfered_rect_to_polygon(&mut outline, pad_pos, size, orient, corner_radius, 0.0, 0, 0, error, ErrorLoc::Inside);
    let mut corners: Vec<V2> = outline.coutline(0).cpoints().to_vec();
    corners.push(corners[0]);
    p.plot_poly(&corners, FillT::FilledShape, 0, data);
}

pub fn flash_pad_custom<P: Plotter + ?Sized>(p: &mut P, polygons: &ShapePolySet, data: PlotData) {
    for index in 0..polygons.outline_count() {
        let mut corners: Vec<V2> = polygons.coutline(index).cpoints().to_vec();
        corners.push(corners[0]);
        p.plot_poly(&corners, FillT::FilledShape, 0, data);
    }
}

pub fn flash_pad_trapez<P: Plotter + ?Sized>(p: &mut P, pad_pos: V2, corners: &[V2; 4], pad_orient: EdaAngle, data: PlotData) {
    let mut list: Vec<V2> = corners.to_vec();
    for corner in &mut list {
        rotate_point(corner, pad_orient);
        *corner += pad_pos;
    }
    list.push(list[0]);
    p.plot_poly(&list, FillT::FilledShape, 0, data);
}

pub fn encode_string_for_plotter(text: &str) -> Vec<u8> {
    let mut converted = vec![b'('];
    for ch in text.encode_utf16() {
        if ch < 256 {
            let byte = ch as u8;
            if matches!(byte, b'(' | b')' | b'\\') {
                converted.push(b'\\');
            }
            converted.push(byte);
        }
    }
    converted.push(b')');
    converted
}

pub fn return_postscript_text_width(text: &str, x_size: i32, italic: bool, bold: bool) -> i32 {
    let table = match (bold, italic) {
        (true, true) => &HVBO_WIDTHS,
        (true, false) => &HVB_WIDTHS,
        (false, true) => &HVO_WIDTHS,
        (false, false) => &HV_WIDTHS,
    };
    let mut tally = 0.0;
    for ch in text.encode_utf16() {
        if ch < 256 {
            tally += table[ch as usize];
        }
    }
    ki_round(f64::from(x_size) * tally / POSTSCRIPT_TEXT_ASCENT)
}
