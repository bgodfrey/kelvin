// Port of KiCad 10.0.8 common/plotters/GERBER_plotter.cpp, include/plotters/plotter_gerber.h, include/plotters/gbr_plotter_apertures.h and include/plotters/gbr_plotter_aperture_macros.h.

use crate::font::{Font, Metrics, TextAttributes};
use crate::geom::convert_basic_shapes_to_polygon::transform_round_chamfered_rect_to_polygon;
use crate::geom::eda_angle::{ANGLE_0, ANGLE_90, ANGLE_180, EdaAngle};
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::trigo::rotate_point;
use crate::geom::util::ki_round;
use crate::geom::{V2, V2D};
use crate::sch::common::LineStyle;
use crate::settings::color4d::Color4d;

use super::fmt::push_i32;
use super::gerber_metadata::{GbrApertureAttrib, GbrMetadata, GbrNetlistMetadata, format_aperture_attribute, format_net_attribute};
use super::plotter::{self, FillT, PlotData, PlotFormat, Plotter, PlotterBase, TextSpec};
use super::{DO_NOT_SET_LINE_WIDTH, USE_DEFAULT_LINE_WIDTH};

const APER_MACRO_ROUNDRECT_HEADER: &str = "%AMRoundRect*\n0 Rectangle with rounded corners*\n0 $1 Rounding radius*\n0 $2 $3 $4 $5 $6 $7 $8 $9 X,Y pos of 4 corners*\n0 Add a 4 corners polygon primitive as box body*\n4,1,4,$2,$3,$4,$5,$6,$7,$8,$9,$2,$3,0*\n0 Add four circle primitives for the rounded corners*\n1,1,$1+$1,$2,$3*\n1,1,$1+$1,$4,$5*\n1,1,$1+$1,$6,$7*\n1,1,$1+$1,$8,$9*\n0 Add four rect primitives between the rounded corners*\n20,1,$1+$1,$2,$3,$4,$5,0*\n20,1,$1+$1,$4,$5,$6,$7,0*\n20,1,$1+$1,$6,$7,$8,$9,0*\n20,1,$1+$1,$8,$9,$2,$3,0*%\n";
const APER_MACRO_ROT_RECT_HEADER: &str = "%AMRotRect*\n0 Rectangle, with rotation*\n0 The origin of the aperture is its center*\n0 $1 length*\n0 $2 width*\n0 $3 Rotation angle, in degrees counterclockwise*\n0 Add horizontal line*\n21,1,$1,$2,0,0,$3*%\n";
const APER_MACRO_SHAPE_OVAL_HEADER: &str = "%AMHorizOval*\n0 Thick line with rounded ends*\n0 $1 width*\n0 $2 $3 position (X,Y) of the first rounded end (center of the circle)*\n0 $4 $5 position (X,Y) of the second rounded end (center of the circle)*\n0 Add line between two ends*\n20,1,$1,$2,$3,$4,$5,0*\n0 Add two circle primitives to create the rounded ends*\n1,1,$1,$2,$3*\n1,1,$1,$4,$5*%\n";
const APER_MACRO_OUTLINE4P_HEADER: &str = "%AMOutline4P*\n0 Free polygon, 4 corners , with rotation*\n0 The origin of the aperture is its center*\n0 number of corners: always 4*\n0 $1 to $8 corner X, Y*\n0 $9 Rotation angle, in degrees counterclockwise*\n0 create outline with 4 corners*\n4,1,4,$1,$2,$3,$4,$5,$6,$7,$8,$1,$2,$9*%\n";
const APER_MACRO_OUTLINE5P_HEADER: &str = "%AMOutline5P*\n0 Free polygon, 5 corners , with rotation*\n0 The origin of the aperture is its center*\n0 number of corners: always 5*\n0 $1 to $10 corner X, Y*\n0 $11 Rotation angle, in degrees counterclockwise*\n0 create outline with 5 corners*\n4,1,5,$1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$1,$2,$11*%\n";
const APER_MACRO_OUTLINE6P_HEADER: &str = "%AMOutline6P*\n0 Free polygon, 6 corners , with rotation*\n0 The origin of the aperture is its center*\n0 number of corners: always 6*\n0 $1 to $12 corner X, Y*\n0 $13 Rotation angle, in degrees counterclockwise*\n0 create outline with 6 corners*\n4,1,6,$1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$1,$2,$13*%\n";
const APER_MACRO_OUTLINE7P_HEADER: &str = "%AMOutline7P*\n0 Free polygon, 7 corners , with rotation*\n0 The origin of the aperture is its center*\n0 number of corners: always 7*\n0 $1 to $14 corner X, Y*\n0 $15 Rotation angle, in degrees counterclockwise*\n0 create outline with 7 corners*\n4,1,7,$1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$1,$2,$15*%\n";
const APER_MACRO_OUTLINE8P_HEADER: &str = "%AMOutline8P*\n0 Free polygon, 8 corners , with rotation*\n0 The origin of the aperture is its center*\n0 number of corners: always 8*\n0 $1 to $16 corner X, Y*\n0 $17 Rotation angle, in degrees counterclockwise*\n0 create outline with 8 corners*\n4,1,8,$1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$1,$2,$17*%\n";

const GBR_MACRO_FOR_CUSTOM_PAD_MAX_CORNER_COUNT: usize = 4990;
const FIRST_DCODE_VALUE: i32 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApertureType {
    Circle,
    Rect,
    Plotting,
    Oval,
    RegularPoly(i32),
    RoundRect,
    RotRect,
    Outline4P,
    Outline5P,
    Outline6P,
    Outline7P,
    Outline8P,
    RotatedOval,
    FreePolygon,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Aperture {
    pub kind: ApertureType,
    pub size: V2,
    pub corners: Vec<V2>,
    pub radius: i32,
    pub rotation: EdaAngle,
    pub dcode: i32,
    pub aperture_attribute: GbrApertureAttrib,
    pub custom_attribute: String,
}

impl Aperture {
    pub fn diameter(&self) -> i32 {
        if matches!(self.kind, ApertureType::Circle | ApertureType::Plotting) { self.size.x } else { self.radius * 2 }
    }
}

fn poly_compare(polygon: &[V2], test: &[V2]) -> bool {
    const MARGIN: i32 = 2;
    polygon.len() == test.len() && polygon.iter().zip(test).all(|(a, b)| (a.x - b.x).abs() <= MARGIN && (a.y - b.y).abs() <= MARGIN)
}

pub struct GerberPlotter {
    pub base: PlotterBase,
    pub build_version: String,
    pub creation_date: String,
    object_attributes_dictionary: String,
    aperture_attribute: GbrApertureAttrib,
    pub apertures: Vec<Aperture>,
    current_aperture_idx: Option<usize>,
    has_aperture_round_rect: bool,
    has_aperture_rot_oval: bool,
    has_aperture_rot_rect: bool,
    has_aperture_outline4p: bool,
    has_aperture_chamfered_rect: bool,
    gerber_unit_inch: bool,
    gerber_unit_fmt: i32,
    pub disable_apert_macros: bool,
    pub use_x2_format: bool,
    pub use_net_attributes: bool,
    am_freepoly_list: Vec<Vec<V2>>,
}

impl Default for GerberPlotter {
    fn default() -> GerberPlotter {
        GerberPlotter {
            base: PlotterBase::default(),
            build_version: String::new(),
            creation_date: String::new(),
            object_attributes_dictionary: String::new(),
            aperture_attribute: GbrApertureAttrib::None,
            apertures: Vec::new(),
            current_aperture_idx: None,
            has_aperture_round_rect: false,
            has_aperture_rot_oval: false,
            has_aperture_rot_rect: false,
            has_aperture_outline4p: false,
            has_aperture_chamfered_rect: false,
            gerber_unit_inch: false,
            gerber_unit_fmt: 6,
            disable_apert_macros: false,
            use_x2_format: true,
            use_net_attributes: true,
            am_freepoly_list: Vec::new(),
        }
    }
}

fn apert_attrib(data: PlotData) -> (GbrApertureAttrib, String) {
    data.map_or((GbrApertureAttrib::None, String::new()), |m| (m.aperture_metadata.apert_attribute, m.aperture_metadata.custom_attribute.clone()))
}

impl GerberPlotter {
    fn write(&mut self, text: &str) {
        self.base.write(text);
    }

    fn device(&self, pos: V2) -> V2D {
        self.base.user_to_device_coordinates(pos)
    }

    fn emit_dcode(&mut self, pt: V2D, dcode: i32) {
        let out = &mut self.base.out;
        out.push(b'X');
        push_i32(out, ki_round(pt.x));
        out.push(b'Y');
        push_i32(out, ki_round(pt.y));
        out.extend_from_slice(if dcode < 10 { b"D0" } else { b"D" });
        push_i32(out, dcode);
        out.extend_from_slice(b"*\n");
    }

    fn td_line(&self) -> &'static str {
        if self.use_x2_format { "%TD*%\n" } else { "G04 #@! TD*\n" }
    }

    fn td_aper_function_line(&self) -> &'static str {
        if self.use_x2_format { "%TD.AperFunction*%\n" } else { "G04 #@! TD.AperFunction*\n" }
    }

    pub fn clear_all_attributes(&mut self) {
        let line = self.td_line();
        self.write(line);
        self.object_attributes_dictionary.clear();
    }

    fn clear_net_attribute(&mut self) {
        if self.object_attributes_dictionary.is_empty() {
            return;
        }
        let line = self.td_line();
        self.write(line);
        self.object_attributes_dictionary.clear();
    }

    fn format_net_attribute(&mut self, data: &GbrNetlistMetadata) {
        if !self.use_net_attributes {
            return;
        }
        let formatted = format_net_attribute(&mut self.object_attributes_dictionary, data, !self.use_x2_format);
        let Some((short_attribute, clear_dict)) = formatted else { return };
        if clear_dict {
            self.clear_net_attribute();
        }
        self.write(&short_attribute);
        if self.use_x2_format {
            self.write(&data.extra_data);
        }
    }

    fn format_metadata_net(&mut self, data: PlotData) {
        if let Some(metadata) = data {
            self.format_net_attribute(&metadata.netlist_metadata);
        }
    }

    pub fn get_or_create_aperture(&mut self, size: V2, radius: i32, rotation: EdaAngle, kind: ApertureType, attribute: GbrApertureAttrib, custom: &str) -> usize {
        let mut last_dcode = FIRST_DCODE_VALUE - 1;
        for (idx, tool) in self.apertures.iter().enumerate() {
            last_dcode = tool.dcode;
            if tool.kind == kind && tool.size == size && tool.radius == radius && tool.rotation == rotation && tool.aperture_attribute == attribute && tool.custom_attribute == custom {
                return idx;
            }
        }
        self.apertures.push(Aperture {
            kind,
            size,
            corners: Vec::new(),
            radius,
            rotation,
            dcode: last_dcode + 1,
            aperture_attribute: attribute,
            custom_attribute: custom.to_string(),
        });
        self.apertures.len() - 1
    }

    pub fn get_or_create_aperture_corners(&mut self, corners: &[V2], rotation: EdaAngle, kind: ApertureType, attribute: GbrApertureAttrib, custom: &str) -> usize {
        if kind == ApertureType::FreePolygon && self.find_am(corners).is_none() {
            self.am_freepoly_list.push(corners.to_vec());
        }
        let mut last_dcode = FIRST_DCODE_VALUE - 1;
        for (idx, tool) in self.apertures.iter().enumerate() {
            last_dcode = tool.dcode;
            if tool.kind == kind
                && tool.corners.len() == corners.len()
                && tool.rotation == rotation
                && tool.aperture_attribute == attribute
                && tool.custom_attribute == custom
                && poly_compare(&tool.corners, corners)
            {
                return idx;
            }
        }
        self.apertures.push(Aperture {
            kind,
            size: V2::ZERO,
            corners: corners.to_vec(),
            radius: 0,
            rotation,
            dcode: last_dcode + 1,
            aperture_attribute: attribute,
            custom_attribute: custom.to_string(),
        });
        self.apertures.len() - 1
    }

    fn find_am(&self, polygon: &[V2]) -> Option<usize> {
        self.am_freepoly_list.iter().position(|corners| poly_compare(corners, polygon))
    }

    fn select_aperture(&mut self, size: V2, radius: i32, rotation: EdaAngle, kind: ApertureType, attribute: GbrApertureAttrib, custom: &str) {
        let change = match self.current_aperture_idx.map(|idx| &self.apertures[idx]) {
            None => true,
            Some(tool) => {
                tool.kind != kind || tool.size != size || tool.radius != radius || tool.rotation != rotation || tool.aperture_attribute != attribute || tool.custom_attribute != custom
            }
        };
        if change {
            let idx = self.get_or_create_aperture(size, radius, rotation, kind, attribute, custom);
            self.current_aperture_idx = Some(idx);
            let dcode = self.apertures[idx].dcode;
            write!(self.base, "D{dcode}*\n");
        }
    }

    fn select_aperture_corners(&mut self, corners: &[V2], rotation: EdaAngle, kind: ApertureType, attribute: GbrApertureAttrib, custom: &str) {
        let change = match self.current_aperture_idx.map(|idx| &self.apertures[idx]) {
            None => true,
            Some(tool) => {
                tool.kind != kind
                    || tool.corners.len() != corners.len()
                    || tool.rotation != rotation
                    || tool.corners.as_slice() != corners
                    || tool.aperture_attribute != attribute
                    || tool.custom_attribute != custom
            }
        };
        if change {
            let idx = self.get_or_create_aperture_corners(corners, rotation, kind, attribute, custom);
            self.current_aperture_idx = Some(idx);
            let dcode = self.apertures[idx].dcode;
            write!(self.base, "D{dcode}*\n");
        }
    }

    fn select_aperture_with_attributes(&mut self, pos: V2, data: PlotData, size: V2, radius: i32, angle: EdaAngle, kind: ApertureType) {
        let pos_dev = self.device(pos);
        let (attribute, custom) = apert_attrib(data);
        self.select_aperture(size, radius, angle, kind, attribute, &custom);
        self.format_metadata_net(data);
        self.emit_dcode(pos_dev, 3);
    }

    fn macro_unit_scale(&self) -> f64 {
        let fscale = 0.0001 * self.base.plot_scale / self.base.ius_per_decimil;
        if self.gerber_unit_inch { fscale } else { fscale * 25.4 }
    }

    fn write_aperture_list(&mut self, out: &mut String) {
        let use_x1_structured_comment = !self.use_x2_format;
        let fscale = self.macro_unit_scale();
        for tool in &self.apertures {
            let attribute = tool.aperture_attribute;
            if attribute != self.aperture_attribute {
                out.push_str(&format_aperture_attribute(attribute, use_x1_structured_comment, &tool.custom_attribute));
            }
            out.push_str(&format!("%ADD{}", tool.dcode));
            let s = |v: i32| format!("{:.6}", f64::from(v) * fscale);
            match tool.kind {
                ApertureType::Circle => out.push_str(&format!("C,{}*%\n", s(tool.diameter()))),
                ApertureType::Rect => out.push_str(&format!("R,{}X{}*%\n", s(tool.size.x), s(tool.size.y))),
                ApertureType::Plotting => out.push_str(&format!("C,{}*%\n", s(tool.size.x))),
                ApertureType::Oval => out.push_str(&format!("O,{}X{}*%\n", s(tool.size.x), s(tool.size.y))),
                ApertureType::RegularPoly(count) => {
                    out.push_str(&format!("P,{}X{}X{:.6}*%\n", s(tool.diameter()), count, tool.rotation.as_degrees()));
                }
                ApertureType::RoundRect => {
                    let min_size_value = 10;
                    let half = V2::new((tool.size.x / 2 - tool.radius).max(min_size_value), (tool.size.y / 2 - tool.radius).max(min_size_value));
                    let mut corners = [V2::new(-half.x, -half.y), V2::new(half.x, -half.y), V2::new(half.x, half.y), V2::new(-half.x, half.y)];
                    for corner in &mut corners {
                        rotate_point(corner, -tool.rotation);
                    }
                    out.push_str(&format!("RoundRect,{}X", s(tool.radius)));
                    for corner in &corners {
                        out.push_str(&format!("{}X{}X", s(corner.x), s(corner.y)));
                    }
                    out.push_str("0*%\n");
                }
                ApertureType::RotRect => {
                    out.push_str(&format!("RotRect,{}X{}X{:.6}*%\n", s(tool.size.x), s(tool.size.y), tool.rotation.as_degrees()));
                }
                ApertureType::Outline4P | ApertureType::Outline5P | ApertureType::Outline6P | ApertureType::Outline7P | ApertureType::Outline8P => {
                    let name = match tool.kind {
                        ApertureType::Outline4P => "Outline4P",
                        ApertureType::Outline5P => "Outline5P",
                        ApertureType::Outline6P => "Outline6P",
                        ApertureType::Outline7P => "Outline7P",
                        _ => "Outline8P",
                    };
                    out.push_str(name);
                    out.push(',');
                    for corner in &tool.corners {
                        out.push_str(&format!("{}X{}X", s(corner.x), s(-corner.y)));
                    }
                    out.push_str(&format!("{:.6}*%\n", tool.rotation.as_degrees()));
                }
                ApertureType::RotatedOval => {
                    let seg_len = tool.size.x - tool.size.y;
                    let mut start = V2::new(seg_len / 2, 0);
                    let mut end = V2::new(-seg_len / 2, 0);
                    rotate_point(&mut start, tool.rotation);
                    rotate_point(&mut end, tool.rotation);
                    out.push_str(&format!("HorizOval,{}X{}X{}X{}X{}X0*%\n", s(tool.size.y), s(start.x), s(-start.y), s(end.x), s(-end.y)));
                }
                ApertureType::FreePolygon => {
                    let idx = self.find_am(&tool.corners).map_or(-1, |idx| idx as i64);
                    out.push_str(&format!("FreePoly{idx},{:.6}*%\n", tool.rotation.as_degrees()));
                }
            }
            self.aperture_attribute = attribute;
            if attribute != GbrApertureAttrib::None {
                out.push_str(self.td_line());
                self.aperture_attribute = GbrApertureAttrib::None;
            }
        }
    }

    fn format_freepoly_macros(&self, out: &mut String) {
        let scale = self.macro_unit_scale();
        for (id, corners) in self.am_freepoly_list.iter().enumerate() {
            out.push_str(&format!("%AMFreePoly{id}*\n"));
            out.push_str(&format!("4,1,{},", corners.len()));
            let mut curr_line_corner_count = 0;
            const CURR_LINE_COUNT_MAX: i32 = 20;
            for ii in 0..=corners.len() {
                let corner = corners[if ii >= corners.len() { 0 } else { ii }];
                out.push_str(&format!("{:.6},{:.6},", f64::from(corner.x) * scale, f64::from(-corner.y) * scale));
                curr_line_corner_count += 1;
                if curr_line_corner_count >= CURR_LINE_COUNT_MAX {
                    out.push('\n');
                    curr_line_corner_count = 0;
                }
            }
            out.push_str("$1*%\n");
        }
    }

    fn plot_arc_shape(&mut self, arc: &ShapeArc, plot_in_region: bool) {
        let (start, end, center) = (arc.p0(), arc.p1(), arc.center());
        if plot_in_region { self.line_to(start) } else { self.move_to(start) }
        let dev_end = self.device(end);
        let dev_rel_center = self.device(center) - self.device(start);
        let truncate = |v: V2D| V2::new(plotter::clamp_to_i32(v.x), plotter::clamp_to_i32(v.y));
        let device_arc = ShapeArc::new(truncate(self.device(start)), truncate(self.device(arc.arc_mid())), truncate(dev_end), 0);
        self.write("G75*\n");
        self.write(if device_arc.is_clockwise() { "G02*\n" } else { "G03*\n" });
        write!(self.base, "X{}Y{}I{}J{}D01*\n", ki_round(dev_end.x), ki_round(dev_end.y), ki_round(dev_rel_center.x), ki_round(dev_rel_center.y));
        self.write("G01*\n");
    }

    fn plot_arc(&mut self, center: V2, start_angle: EdaAngle, end_angle: EdaAngle, radius: f64, plot_in_region: bool) {
        let start = V2::new(ki_round(f64::from(center.x) + radius * start_angle.cos()), ki_round(f64::from(center.y) + radius * start_angle.sin()));
        if plot_in_region { self.line_to(start) } else { self.move_to(start) }
        let end = V2::new(ki_round(f64::from(center.x) + radius * end_angle.cos()), ki_round(f64::from(center.y) + radius * end_angle.sin()));
        let dev_end = self.device(end);
        let dev_rel_center = self.device(center) - self.device(start);
        self.write("G75*\n");
        self.write(if start_angle > end_angle { "G03*\n" } else { "G02*\n" });
        write!(self.base, "X{}Y{}I{}J{}D01*\n", ki_round(dev_end.x), ki_round(dev_end.y), ki_round(dev_rel_center.x), ki_round(dev_rel_center.y));
        self.write("G01*\n");
    }

    fn write_aperture_function(&mut self, data: PlotData) -> bool {
        let Some(metadata) = data else { return false };
        let attrib = metadata.aperture_metadata.format(!self.use_x2_format);
        if attrib.is_empty() {
            return false;
        }
        self.write(&attrib);
        true
    }

    pub fn plot_gerber_region_chain(&mut self, poly: &ShapeLineChain, data: PlotData) {
        if poly.point_count() <= 2 {
            return;
        }
        let clear = self.write_aperture_function(data);
        self.plot_poly_chain(poly, FillT::FilledShape, 0, data);
        if clear {
            let line = self.td_aper_function_line();
            self.write(line);
        }
    }

    pub fn plot_gerber_region(&mut self, corner_list: &[V2], data: PlotData) {
        if corner_list.len() <= 2 {
            return;
        }
        let clear = self.write_aperture_function(data);
        self.plot_poly(corner_list, FillT::FilledShape, 0, data);
        if clear {
            let line = self.td_aper_function_line();
            self.write(line);
        }
    }

    pub fn plot_poly_as_region(&mut self, poly: &ShapeLineChain, fill: FillT, width: i32, data: PlotData) {
        if width != 0 || fill == FillT::NoFill {
            self.plot_poly_chain(poly, FillT::NoFill, width, data);
        }
        if fill != FillT::NoFill {
            self.plot_gerber_region_chain(poly, data);
        }
    }

    fn plot_chain_points(&mut self, poly: &ShapeLineChain) {
        let mut ii = 1;
        while ii < poly.point_count() {
            let arc_index = poly.arc_index(ii as usize);
            if arc_index < 0 {
                self.line_to(poly.cpoint(ii));
            } else {
                let arc = poly.arc(arc_index as usize);
                self.plot_arc_shape(arc, true);
                while ii + 1 < poly.point_count() && arc_index == poly.arc_index((ii + 1) as usize) {
                    ii += 1;
                }
            }
            ii += 1;
        }
    }

    fn plot_round_rect_as_region(&mut self, rect_center: V2, size: V2, corner_radius: i32, orient: EdaAngle) {
        struct RrEdge {
            start: V2,
            end: V2,
            center: V2,
            arc_angle_start: EdaAngle,
        }
        let (hx, hy) = (size.x / 2, size.y / 2);
        let r = corner_radius;
        let mut outline = [
            RrEdge { start: V2::new(-hx, hy - r), end: V2::new(-hx, -hy + r), center: V2::new(-hx + r, -hy + r), arc_angle_start: orient + ANGLE_180 },
            RrEdge { start: V2::new(-hx + r, -hy), end: V2::new(hx - r, -hy), center: V2::new(hx - r, -hy + r), arc_angle_start: orient + ANGLE_90 },
            RrEdge { start: V2::new(hx, -hy + r), end: V2::new(hx, hy - r), center: V2::new(hx - r, hy - r), arc_angle_start: orient + ANGLE_0 },
            RrEdge { start: V2::new(hx - r, hy), end: V2::new(-hx + r, hy), center: V2::new(-hx + r, hy - r), arc_angle_start: orient - ANGLE_90 },
        ];
        let arc_last_angle = outline[3].arc_angle_start - ANGLE_90;
        let mut arc_last_center = V2::ZERO;
        for edge in &mut outline {
            rotate_point(&mut edge.start, orient);
            rotate_point(&mut edge.end, orient);
            rotate_point(&mut edge.center, orient);
            edge.start += rect_center;
            edge.end += rect_center;
            edge.center += rect_center;
            arc_last_center = edge.center;
        }
        let last_pt = V2::new(
            arc_last_center.x + ki_round(f64::from(corner_radius) * arc_last_angle.cos()),
            arc_last_center.y - ki_round(f64::from(corner_radius) * arc_last_angle.sin()),
        );
        self.write("G36*\n");
        self.write("G01*\n");
        self.move_to(last_pt);
        for edge in &outline {
            if corner_radius != 0 {
                self.plot_arc(edge.center, -edge.arc_angle_start, -edge.arc_angle_start + ANGLE_90, f64::from(corner_radius), true);
            } else {
                self.line_to(edge.end);
            }
        }
        self.write("G37*\n");
    }

    fn flash_free_polygon(&mut self, mut corner_list: Vec<V2>, pos: V2, orient: EdaAngle, metadata: &GbrMetadata) {
        for corner in &mut corner_list {
            *corner -= pos;
            rotate_point(corner, -orient);
        }
        let pos_dev = self.device(pos);
        let custom = metadata.aperture_metadata.custom_attribute.clone();
        self.select_aperture_corners(&corner_list, orient, ApertureType::FreePolygon, metadata.aperture_metadata.apert_attribute, &custom);
        self.format_net_attribute(&metadata.netlist_metadata);
        self.emit_dcode(pos_dev, 3);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn flash_pad_chamfer_round_rect(&mut self, shape_pos: V2, pad_size: V2, corner_radius: i32, chamfer_ratio: f64, chamfer_positions: i32, pad_orient: EdaAngle, data: PlotData) {
        let metadata = data.cloned().unwrap_or_default();
        let pos_device = self.device(shape_pos);
        let mut outline = ShapePolySet::new();
        let has_rounded_corner = corner_radius != 0 && chamfer_positions != 15;
        let high_def = self.base.plotter_arc_high_def();
        if has_rounded_corner || self.disable_apert_macros {
            transform_round_chamfered_rect_to_polygon(&mut outline, shape_pos, pad_size, pad_orient, corner_radius, chamfer_ratio, chamfer_positions, 0, high_def, ErrorLoc::Inside);
            let mut corner_list: Vec<V2> = outline.coutline(0).cpoints().to_vec();
            corner_list.push(corner_list[0]);
            if self.disable_apert_macros {
                self.plot_gerber_region(&corner_list, Some(&metadata));
            } else {
                self.flash_free_polygon(corner_list, shape_pos, pad_orient, &metadata);
            }
            return;
        }
        transform_round_chamfered_rect_to_polygon(&mut outline, V2::ZERO, pad_size, ANGLE_0, 0, chamfer_ratio, chamfer_positions, 0, high_def, ErrorLoc::Inside);
        let corner_list: Vec<V2> = outline.coutline(0).cpoints().to_vec();
        let kind = match corner_list.len() {
            4 => {
                self.has_aperture_outline4p = true;
                Some(ApertureType::Outline4P)
            }
            5..=8 => {
                self.has_aperture_chamfered_rect = true;
                Some([ApertureType::Outline5P, ApertureType::Outline6P, ApertureType::Outline7P, ApertureType::Outline8P][corner_list.len() - 5])
            }
            _ => None,
        };
        if let Some(kind) = kind {
            let custom = metadata.aperture_metadata.custom_attribute.clone();
            self.select_aperture_corners(&corner_list, pad_orient, kind, metadata.aperture_metadata.apert_attribute, &custom);
        }
        self.format_net_attribute(&metadata.netlist_metadata);
        self.emit_dcode(pos_device, 3);
    }
}

impl Plotter for GerberPlotter {
    fn base(&self) -> &PlotterBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut PlotterBase {
        &mut self.base
    }

    fn plotter_type(&self) -> PlotFormat {
        PlotFormat::Gerber
    }

    fn start_plot(&mut self, _page_number: &str) -> bool {
        self.has_aperture_round_rect = false;
        self.has_aperture_rot_oval = false;
        self.has_aperture_rot_rect = false;
        self.has_aperture_outline4p = false;
        self.has_aperture_chamfered_rect = false;
        self.am_freepoly_list.clear();
        for line in self.base.header_extra_lines.clone() {
            if !line.is_empty() {
                write!(self.base, "{line}\n");
            }
        }
        let leading = if self.gerber_unit_inch { 3 } else { 4 };
        let fmt = self.gerber_unit_fmt;
        write!(self.base, "%FSLAX{leading}{fmt}Y{leading}{fmt}*%\n");
        let unit = if self.gerber_unit_inch { "inch" } else { "mm" };
        write!(self.base, "G04 Gerber Fmt {leading}.{fmt}, Leading zero omitted, Abs format (unit {unit})*\n");
        let title = format!("{} {}", self.base.creator, self.build_version);
        let date = self.creation_date.clone();
        write!(self.base, "G04 Created by KiCad ({title}) date {date}*\n");
        self.write(if self.gerber_unit_inch { "%MOIN*%\n" } else { "%MOMM*%\n" });
        self.write("%LPD*%\n");
        self.write("G01*\n");
        self.write("G04 APERTURE LIST*\n");
        let pen_min = (0.1 * self.base.ius_per_decimil * 10000.0 / 25.4) as i32;
        let settings = &mut self.base.render_settings;
        settings.default_pen_width = settings.default_pen_width.max(pen_min);
        true
    }

    fn end_plot(&mut self) -> bool {
        self.write("M02*\n");
        let work = String::from_utf8(std::mem::take(&mut self.base.out)).unwrap_or_default();
        let mut out = String::with_capacity(work.len());
        for line in work.split_inclusive('\n') {
            out.push_str(line);
            if line.trim_end_matches(['\n', '\r']) == "G04 APERTURE LIST*" {
                if self.has_aperture_round_rect
                    || self.has_aperture_rot_oval
                    || self.has_aperture_outline4p
                    || self.has_aperture_rot_rect
                    || self.has_aperture_chamfered_rect
                    || !self.am_freepoly_list.is_empty()
                {
                    out.push_str("G04 Aperture macros list*\n");
                    if self.has_aperture_round_rect {
                        out.push_str(APER_MACRO_ROUNDRECT_HEADER);
                    }
                    if self.has_aperture_rot_oval {
                        out.push_str(APER_MACRO_SHAPE_OVAL_HEADER);
                    }
                    if self.has_aperture_rot_rect {
                        out.push_str(APER_MACRO_ROT_RECT_HEADER);
                    }
                    if self.has_aperture_outline4p {
                        out.push_str(APER_MACRO_OUTLINE4P_HEADER);
                    }
                    if self.has_aperture_chamfered_rect {
                        out.push_str(APER_MACRO_OUTLINE5P_HEADER);
                        out.push_str(APER_MACRO_OUTLINE6P_HEADER);
                        out.push_str(APER_MACRO_OUTLINE7P_HEADER);
                        out.push_str(APER_MACRO_OUTLINE8P_HEADER);
                    }
                    self.format_freepoly_macros(&mut out);
                    out.push_str("G04 Aperture macros list end*\n");
                }
                self.write_aperture_list(&mut out);
                out.push_str("G04 APERTURE END LIST*\n");
            }
        }
        self.base.out = out.into_bytes();
        true
    }

    fn set_viewport(&mut self, offset: V2, ius_per_decimil: f64, _scale: f64, _mirror: bool) {
        let base = &mut self.base;
        base.plot_mirror = false;
        base.plot_offset = offset;
        base.plot_scale = 1.0;
        base.ius_per_decimil = ius_per_decimil;
        base.iu_per_device_unit = 10f64.powi(self.gerber_unit_fmt) / (ius_per_decimil * 10000.0);
        base.paper_size = V2::ZERO;
    }

    fn set_gerber_coordinates_format(&mut self, resolution: i32, use_inches: bool) {
        self.gerber_unit_inch = use_inches;
        self.gerber_unit_fmt = resolution;
        self.base.iu_per_device_unit = 10f64.powi(resolution) / (self.base.ius_per_decimil * 10000.0);
        if !use_inches {
            self.base.iu_per_device_unit *= 25.4;
        }
    }

    fn set_current_line_width(&mut self, width: i32, data: PlotData) {
        let width = match width {
            DO_NOT_SET_LINE_WIDTH => return,
            USE_DEFAULT_LINE_WIDTH => self.base.render_settings.default_pen_width,
            other => other,
        };
        let (attribute, custom) = apert_attrib(data);
        self.select_aperture(V2::new(width, width), 0, ANGLE_0, ApertureType::Plotting, attribute, &custom);
        self.base.current_pen_width = width;
    }

    fn set_color(&mut self, _color: &Color4d) {}

    fn set_dash(&mut self, _line_width: i32, _line_style: LineStyle) {}

    fn start_block(&mut self, data: PlotData) {
        self.end_block(data);
    }

    fn end_block(&mut self, _data: PlotData) {
        self.clear_net_attribute();
    }

    fn set_layer_polarity(&mut self, positive: bool) {
        self.write(if positive { "%LPD*%\n" } else { "%LPC*%\n" });
    }

    fn pen_to(&mut self, pos: V2, plume: u8) {
        let pos_dev = self.device(pos);
        match plume {
            b'U' => self.emit_dcode(pos_dev, 2),
            b'D' => self.emit_dcode(pos_dev, 1),
            _ => {}
        }
        self.base.pen_state = plume;
    }

    fn rect(&mut self, p1: V2, p2: V2, fill: FillT, width: i32, _corner_radius: i32) {
        let corner_list = [p1, V2::new(p1.x, p2.y), p2, V2::new(p2.x, p1.y), p1];
        self.plot_poly(&corner_list, fill, width, None);
    }

    fn circle(&mut self, center: V2, diameter: i32, fill: FillT, width: i32) {
        let center = V2D { x: f64::from(center.x), y: f64::from(center.y) };
        let radius = f64::from(diameter / 2);
        self.arc(center, ANGLE_0, ANGLE_180, radius, fill, width);
        self.arc(center, ANGLE_180, ANGLE_180, radius, fill, width);
    }

    fn arc(&mut self, center: V2D, start_angle: EdaAngle, angle: EdaAngle, radius: f64, fill: FillT, width: i32) {
        self.set_current_line_width(width, None);
        let arc_length = (radius * angle.as_radians()).abs();
        if arc_length < 100.0 || angle.as_degrees().abs() < 0.1 {
            let pen = self.current_line_width();
            self.poly_arc(center, start_angle, angle, radius, fill, pen);
        } else {
            let center = V2::new(plotter::clamp_to_i32(center.x), plotter::clamp_to_i32(center.y));
            self.plot_arc(center, start_angle, start_angle + angle, radius, false);
        }
    }

    fn plot_poly_chain(&mut self, poly: &ShapeLineChain, fill: FillT, width: i32, data: PlotData) {
        if poly.cpoints().len() <= 1 {
            return;
        }
        self.format_metadata_net(data);
        if fill != FillT::NoFill {
            self.write("G36*\n");
            self.move_to(poly.cpoint(0));
            self.write("G01*\n");
            self.plot_chain_points(poly);
            if poly.cpoint(0) != poly.clast_point() {
                self.finish_to(poly.cpoint(0));
            }
            self.write("G37*\n");
        } else if width != 0 {
            self.set_current_line_width(width, data);
            self.move_to(poly.cpoint(0));
            self.plot_chain_points(poly);
            if poly.cpoint(0) != poly.clast_point() && poly.is_closed() {
                self.line_to(poly.cpoint(0));
            }
            self.pen_finish();
        }
    }

    fn plot_poly(&mut self, corner_list: &[V2], fill: FillT, width: i32, data: PlotData) {
        if corner_list.len() <= 1 {
            return;
        }
        self.format_metadata_net(data);
        let (first, last) = (corner_list[0], corner_list[corner_list.len() - 1]);
        if fill != FillT::NoFill {
            self.write("G36*\n");
            self.move_to(first);
            self.write("G01*\n");
            for &corner in &corner_list[1..] {
                self.line_to(corner);
            }
            if first != last {
                self.finish_to(first);
            }
            self.write("G37*\n");
        }
        if width != 0 || fill == FillT::NoFill {
            self.set_current_line_width(width, data);
            self.move_to(first);
            for &corner in &corner_list[1..] {
                self.line_to(corner);
            }
            if fill != FillT::NoFill && last != first {
                self.line_to(first);
            }
            self.pen_finish();
        }
    }

    fn thick_segment(&mut self, start: V2, end: V2, width: i32, data: PlotData) {
        self.format_metadata_net(data);
        self.set_current_line_width(width, data);
        if start == end {
            self.move_to(start);
            self.finish_to(end);
            return;
        }
        plotter::base_thick_segment(self, start, end, DO_NOT_SET_LINE_WIDTH, data);
    }

    fn thick_arc(&mut self, centre: V2D, start_angle: EdaAngle, angle: EdaAngle, radius: f64, width: i32, data: PlotData) {
        self.format_metadata_net(data);
        self.set_current_line_width(width, data);
        self.arc(centre, start_angle, angle, radius, FillT::NoFill, DO_NOT_SET_LINE_WIDTH);
    }

    fn thick_rect(&mut self, p1: V2, p2: V2, width: i32, data: PlotData) {
        self.format_metadata_net(data);
        self.set_current_line_width(width, data);
        self.rect(p1, p2, FillT::NoFill, DO_NOT_SET_LINE_WIDTH, 0);
    }

    fn thick_circle(&mut self, pos: V2, diametre: i32, width: i32, data: PlotData) {
        self.format_metadata_net(data);
        self.set_current_line_width(width, data);
        self.circle(pos, diametre, FillT::NoFill, DO_NOT_SET_LINE_WIDTH);
    }

    fn filled_circle(&mut self, pos: V2, diametre: i32, data: PlotData) {
        self.format_metadata_net(data);
        self.set_current_line_width(diametre / 2, data);
        self.circle(pos, diametre / 2, FillT::NoFill, DO_NOT_SET_LINE_WIDTH);
    }

    fn thick_poly(&mut self, poly: &ShapePolySet, width: i32, data: PlotData) {
        self.format_metadata_net(data);
        self.set_current_line_width(width, data);
        self.plot_poly_chain(poly.coutline(0), FillT::NoFill, DO_NOT_SET_LINE_WIDTH, data);
    }

    fn flash_pad_circle(&mut self, pos: V2, diametre: i32, data: PlotData) {
        self.select_aperture_with_attributes(pos, data, V2::new(diametre, diametre), 0, ANGLE_0, ApertureType::Circle);
    }

    fn flash_pad_oval(&mut self, pos: V2, size: V2, orient: EdaAngle, data: PlotData) {
        let mut size = size;
        let mut orient = orient;
        orient.normalize();
        if orient.is_cardinal() {
            if orient.is_cardinal90() {
                std::mem::swap(&mut size.x, &mut size.y);
            }
            self.select_aperture_with_attributes(pos, data, size, 0, ANGLE_0, ApertureType::Oval);
        } else if !self.disable_apert_macros {
            self.has_aperture_rot_oval = true;
            if size.x < size.y {
                std::mem::swap(&mut size.x, &mut size.y);
                orient += ANGLE_90;
                if orient > ANGLE_180 {
                    orient -= ANGLE_180;
                }
            }
            self.select_aperture_with_attributes(pos, data, size, 0, orient, ApertureType::RotatedOval);
        } else {
            self.flash_pad_round_rect(pos, size, size.x.min(size.y) / 2, orient, data);
        }
    }

    fn flash_pad_rect(&mut self, pos: V2, size: V2, orient: EdaAngle, data: PlotData) {
        let mut size = size;
        if orient.is_cardinal() {
            if orient.is_cardinal90() {
                std::mem::swap(&mut size.x, &mut size.y);
            }
            self.select_aperture_with_attributes(pos, data, size, 0, ANGLE_0, ApertureType::Rect);
        } else if !self.disable_apert_macros {
            self.has_aperture_rot_rect = true;
            self.select_aperture_with_attributes(pos, data, size, 0, orient, ApertureType::RotRect);
        } else {
            let coord = [
                V2::new(-size.x / 2, size.y / 2),
                V2::new(-size.x / 2, -size.y / 2),
                V2::new(size.x / 2, -size.y / 2),
                V2::new(size.x / 2, size.y / 2),
            ];
            self.flash_pad_trapez(pos, &coord, orient, data);
        }
    }

    fn flash_pad_round_rect(&mut self, pad_pos: V2, size: V2, corner_radius: i32, orient: EdaAngle, data: PlotData) {
        if !self.disable_apert_macros {
            self.has_aperture_round_rect = true;
            self.select_aperture_with_attributes(pad_pos, data, size, corner_radius, orient, ApertureType::RoundRect);
            return;
        }
        let mut clear = false;
        if let Some(metadata) = data {
            self.format_net_attribute(&metadata.netlist_metadata);
            clear = self.write_aperture_function(data);
        }
        self.plot_round_rect_as_region(pad_pos, size, corner_radius, orient);
        if clear {
            let line = self.td_aper_function_line();
            self.write(line);
        }
    }

    fn flash_pad_custom(&mut self, pad_pos: V2, _size: V2, orient: EdaAngle, polygons: &ShapePolySet, data: PlotData) {
        let metadata = data.cloned().unwrap_or_default();
        let polyshape = polygons.clone_drop_triangulation();
        for cnt in 0..polyshape.outline_count() {
            let mut corner_list: Vec<V2> = polyshape.coutline(cnt).cpoints().to_vec();
            corner_list.push(corner_list[0]);
            if self.disable_apert_macros || corner_list.len() > GBR_MACRO_FOR_CUSTOM_PAD_MAX_CORNER_COUNT {
                self.plot_gerber_region(&corner_list, Some(&metadata));
            } else {
                self.flash_free_polygon(corner_list, pad_pos, orient, &metadata);
            }
        }
    }

    fn flash_pad_trapez(&mut self, pad_pos: V2, corners: &[V2; 4], pad_orient: EdaAngle, data: PlotData) {
        let mut corner_list = corners.to_vec();
        for corner in &mut corner_list {
            rotate_point(corner, pad_orient);
            *corner += pad_pos;
        }
        corner_list.push(corner_list[0]);
        let metadata = data.cloned().unwrap_or_default();
        if !self.disable_apert_macros {
            self.has_aperture_outline4p = true;
            let pos_dev = self.device(pad_pos);
            let (attribute, custom) = apert_attrib(data);
            self.select_aperture_corners(corners, pad_orient, ApertureType::Outline4P, attribute, &custom);
            self.format_metadata_net(data);
            self.emit_dcode(pos_dev, 3);
            return;
        }
        self.plot_gerber_region(&corner_list, Some(&metadata));
    }

    fn flash_regular_polygon(&mut self, shape_pos: V2, diameter: i32, corner_count: i32, orient: EdaAngle, data: PlotData) {
        self.select_aperture_with_attributes(shape_pos, data, V2::ZERO, diameter / 2, orient, ApertureType::RegularPoly(corner_count));
    }

    fn text(&mut self, pos: V2, color: &Color4d, text: &str, spec: &TextSpec, data: PlotData) {
        self.format_metadata_net(data);
        plotter::base_text(self, pos, color, text, spec, data);
    }

    fn plot_text(&mut self, pos: V2, color: &Color4d, text: &str, attributes: &TextAttributes, font: Option<Font>, metrics: &Metrics, data: PlotData) {
        self.format_metadata_net(data);
        plotter::base_plot_text(self, pos, color, text, attributes, font, metrics, data);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plotter() -> GerberPlotter {
        let mut p = GerberPlotter { build_version: "10.0.8".into(), creation_date: "2026-11-17 00:00:00".into(), ..GerberPlotter::default() };
        p.base.creator = "Pcbnew".into();
        p.set_viewport(V2::ZERO, 2540.0, 1.0, false);
        p.set_gerber_coordinates_format(6, false);
        p
    }

    #[test]
    fn net_attributes_print_only_changes() {
        let mut p = plotter();
        let mut metadata = GbrMetadata::default();
        metadata.set_net_attrib_type(super::super::gerber_metadata::GBR_NETINFO_NET);
        metadata.set_net_name("GND");
        p.format_metadata_net(Some(&metadata));
        p.format_metadata_net(Some(&metadata));
        metadata.set_net_name("VCC*");
        p.format_metadata_net(Some(&metadata));
        p.end_block(None);
        assert_eq!(String::from_utf8(p.base.out).unwrap(), "%TO.N,GND*%\n%TO.N,VCC\\u002A*%\n%TD*%\n");
    }
}
