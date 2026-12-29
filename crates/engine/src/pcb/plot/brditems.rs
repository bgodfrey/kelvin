// Port of KiCad 10.0.8 pcbnew/plot_brditems_plotter.cpp.

use std::collections::BTreeSet;

use crate::font::strings::{printable_char_count, unescape_string};
use crate::font::{Angle, Metrics, TextAttributes};
use crate::geom::box2::Box2I;
use crate::geom::eda_angle::ANGLE_0;
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;
use crate::pcb::item_polygons::{geom_angle, pad_effective_polygon};
use crate::pcb::layer::*;
use crate::pcb::pad::{Pad, PadAttrib, PadProp};
use crate::pcb::padstack::{DrillShape, PadShape};
use crate::pcb::shape::ShapeType;
use crate::pcb::trigo::rotate_point;
use crate::pcb::units::{ki_round, mm_to_iu};
use crate::pcb::track::BoardTrack;
use crate::plot::dxf::DxfPlotter;
use crate::plot::gerber::GerberPlotter;
use crate::plot::gerber_metadata::{GbrApertureAttrib, GbrMetadata, GBR_NETINFO_ALL, GBR_NETINFO_CMP, GBR_NETINFO_NET};
use crate::plot::pdf::PdfPlotter;
use crate::plot::ps::PsPlotter;
use crate::plot::svg::SvgPlotter;
use crate::plot::{FillT, PlotData, PlotFormat, Plotter};
use crate::settings::color4d::{Color4d, EdaColor};

use super::params::{DxfOutlineMode, PlotParams, SMALL_DRILL_SHAPE};

pub enum AnyPlotter {
    Gerber(GerberPlotter),
    Svg(SvgPlotter),
    Ps(PsPlotter),
    Dxf(DxfPlotter),
    Pdf(PdfPlotter),
}

pub struct BoardPlotter {
    pub plotter: AnyPlotter,
    pub plotted_footprints: BTreeSet<usize>,
}

impl BoardPlotter {
    pub fn new(plotter: AnyPlotter) -> BoardPlotter {
        BoardPlotter { plotter, plotted_footprints: BTreeSet::new() }
    }

    pub fn p(&mut self) -> &mut dyn Plotter {
        match &mut self.plotter {
            AnyPlotter::Gerber(p) => p,
            AnyPlotter::Svg(p) => p,
            AnyPlotter::Ps(p) => p,
            AnyPlotter::Dxf(p) => p,
            AnyPlotter::Pdf(p) => p,
        }
    }

    pub fn gerber(&mut self) -> Option<&mut GerberPlotter> {
        match &mut self.plotter {
            AnyPlotter::Gerber(p) => Some(p),
            _ => None,
        }
    }

    pub fn format(&self) -> PlotFormat {
        match &self.plotter {
            AnyPlotter::Gerber(_) => PlotFormat::Gerber,
            AnyPlotter::Svg(_) => PlotFormat::Svg,
            AnyPlotter::Ps(_) => PlotFormat::Post,
            AnyPlotter::Dxf(_) => PlotFormat::Dxf,
            AnyPlotter::Pdf(_) => PlotFormat::Pdf,
        }
    }

    pub fn write_output(&mut self, path: &std::path::Path) -> std::io::Result<()> {
        let binary = matches!(self.plotter, AnyPlotter::Pdf(_));
        let output = self.take_output();
        if binary { crate::atomic_file::write_output(path, &output) } else { crate::richio::write_text_output(path, &output) }
    }

    pub fn take_output(&mut self) -> Vec<u8> {
        if let AnyPlotter::Pdf(p) = &mut self.plotter {
            return std::mem::take(&mut p.output);
        }
        std::mem::take(&mut self.p().base_mut().out)
    }
}

pub fn light_gray() -> Color4d {
    Color4d::from_eda_color(EdaColor::LightGray)
}

pub fn external_cu_mask() -> Lset {
    Lset::of(&[F_CU, B_CU])
}

pub fn metadata(format: PlotFormat, gbr: &GbrMetadata) -> PlotData<'_> {
    match format {
        PlotFormat::Gerber | PlotFormat::Dxf => Some(gbr),
        _ => None,
    }
}

pub struct BrdItemsPlotter<'a> {
    pub out: &'a mut BoardPlotter,
    pub board: &'a Board,
    pub opts: &'a PlotParams,
    pub variant: &'a str,
    pub layer_mask: Lset,
    pub format: PlotFormat,
}

impl<'a> BrdItemsPlotter<'a> {
    pub fn new(out: &'a mut BoardPlotter, board: &'a Board, opts: &'a PlotParams, variant: &'a str, layer_mask: Lset) -> Self {
        let format = out.format();
        BrdItemsPlotter { out, board, opts, variant, layer_mask, format }
    }

    pub fn get_color(&self, layer: i32) -> Color4d {
        let color = self.opts.colors.get_color(layer);
        if color == Color4d::WHITE { light_gray() } else { color }
    }

    pub fn plot_pad_number(&mut self, pad: &Pad, color: &Color4d) {
        let pad_number = unescape_string(&pad.number);
        if pad_number.is_empty() {
            return;
        }
        let pad_bbox = pad.build_effective_shapes(self.board.design.max_error).bbox;
        let mut position = pad_bbox.centre();
        let size = pad_bbox.size();
        let mut padsize = size.to_v2();
        if pad.shape(F_CU) == PadShape::Custom {
            let primitive = pad.padstack.copper_layer(F_CU).custom_shapes.iter().find(|p| p.proxy && p.shape.base.shape == ShapeType::Rectangle);
            if let Some(primitive) = primitive {
                let shape = &primitive.shape.base;
                position = rotate_point(Box2I::by_corners(shape.start, shape.end).centre(), pad.padstack.orientation) + pad.shape_pos(F_CU);
                padsize = V2::new((shape.end.x - shape.start.x).abs(), (shape.end.y - shape.start.y).abs());
            }
        }
        if pad.shape(F_CU) != PadShape::Custom {
            let pad_size = pad.size(F_CU);
            let limit = ki_round(f64::from(pad_size.x.min(pad_size.y)) * 1.1);
            if padsize.x > limit && padsize.y > limit {
                padsize = V2::new(limit, limit);
            }
        }
        let mut attrs = TextAttributes { mirrored: self.out.p().base().plot_mirror, ..TextAttributes::default() };
        if f64::from(padsize.x) < f64::from(padsize.y) * 0.95 {
            attrs.angle = Angle::from_degrees(90.0);
            padsize = V2::new(padsize.y, padsize.x);
        }
        let mut tsize = padsize.x / printable_char_count(&pad_number).max(3);
        tsize = tsize.min(padsize.y);
        tsize = tsize.min(mm_to_iu(5.0));
        attrs.size = V2::new(tsize, tsize);
        attrs.stroke_width = ki_round(f64::from(tsize) / 12.0);
        self.out.p().plot_text(position, color, &pad_number, &attrs, None, &Metrics::DEFAULT, None);
    }

    pub fn fine_width_adj(&self) -> i32 {
        if self.opts.plot_format() == PlotFormat::Post { self.opts.width_adjust } else { 0 }
    }

    pub fn hide_dnp_items(&self, layer: PcbLayerId) -> bool {
        self.opts.hide_dnp_fps_on_fab_layers && (layer == F_FAB || layer == B_FAB)
    }

    pub fn crossout_dnp_items(&self, layer: PcbLayerId) -> bool {
        self.opts.crossout_dnp_fps_on_fab_layers && (layer == F_FAB || layer == B_FAB)
    }

    pub fn dxf_sketch(&self) -> bool {
        self.format == PlotFormat::Dxf && self.opts.dxf_plot_mode == DxfOutlineMode::Sketch
    }

    pub fn mark_footprint_plotted(&mut self, footprint: usize) {
        self.out.plotted_footprints.insert(footprint);
    }

    fn footprint(&self, index: usize) -> &'a Footprint {
        &self.board.footprints[index]
    }

    pub fn plot_pad(&mut self, footprint: usize, pad: &Pad, layer: PcbLayerId, color: Color4d, sketch_mode: bool) {
        let shape_pos = pad.shape_pos(layer);
        let mut metadata = GbrMetadata::default();
        self.mark_footprint_plotted(footprint);
        let plot_on_copper_layer = self.layer_mask.and(Lset::all_cu()).any();
        let plot_on_external_copper_layer = self.layer_mask.and(external_cu_mask()).any();
        metadata.set_cmp_reference(self.footprint(footprint).reference());
        if plot_on_copper_layer {
            metadata.set_net_attrib_type(GBR_NETINFO_ALL);
            metadata.is_copper = true;
            metadata.set_aperture_attrib(GbrApertureAttrib::Conductor);
            metadata.set_pad_name(&pad.number, false, false);
            if !pad.number.is_empty() {
                metadata.set_pad_pin_function(&pad.pin_function, false, false);
            }
            metadata.set_net_name(self.board.net_name(pad.net));
            if pad.attribute == PadAttrib::Npth || pad.number.is_empty() {
                metadata.netlist_metadata.not_in_net = true;
            }
            if !plot_on_external_copper_layer {
                metadata.set_net_attrib_type(GBR_NETINFO_NET | GBR_NETINFO_CMP);
            }
            match pad.attribute {
                PadAttrib::Npth => metadata.set_aperture_attrib(GbrApertureAttrib::WasherPad),
                PadAttrib::Pth => metadata.set_aperture_attrib(GbrApertureAttrib::ComponentPad),
                PadAttrib::Conn if plot_on_external_copper_layer => metadata.set_aperture_attrib(GbrApertureAttrib::ConnectorPad),
                PadAttrib::Smd if plot_on_external_copper_layer => metadata.set_aperture_attrib(GbrApertureAttrib::SmdPadCuDef),
                _ => {}
            }
            match pad.property {
                PadProp::Bga if plot_on_external_copper_layer => metadata.set_aperture_attrib(GbrApertureAttrib::BgaPadCuDef),
                PadProp::FiducialGlbl => metadata.set_aperture_attrib(GbrApertureAttrib::FiducialGlbl),
                PadProp::FiducialLocal => metadata.set_aperture_attrib(GbrApertureAttrib::FiducialLocal),
                PadProp::Testpoint if plot_on_external_copper_layer => metadata.set_aperture_attrib(GbrApertureAttrib::TestPoint),
                PadProp::Heatsink => metadata.set_aperture_attrib(GbrApertureAttrib::HeatsinkPad),
                PadProp::Castellated => metadata.set_aperture_attrib(GbrApertureAttrib::CastellatedPad),
                _ => {}
            }
            if pad.attribute == PadAttrib::Npth {
                metadata.set_aperture_attrib(GbrApertureAttrib::WasherPad);
            }
        } else {
            metadata.set_net_attrib_type(GBR_NETINFO_CMP);
        }
        self.out.p().set_color(&if color != Color4d::WHITE { color } else { light_gray() });
        let orient = geom_angle(pad.padstack.orientation);
        let size = pad.size(layer);
        let data = Some(&metadata);
        if sketch_mode {
            let width = self.opts.sketch_pad_line_width;
            match pad.shape(layer) {
                PadShape::Circle => self.out.p().thick_circle(shape_pos, size.x, width, None),
                PadShape::Oval => self.out.p().thick_oval(shape_pos, size, orient, width, None),
                _ => {
                    let mut outline = ShapePolySet::new();
                    let arc_high_def = (self.out.p().ius_per_decimil() * 2.0) as i32;
                    pad.transform_shape_to_polygon(&mut outline, layer, 0, arc_high_def, ErrorLoc::Inside, self.board.design.max_error);
                    self.out.p().thick_poly(&outline, width, None);
                }
            }
            return;
        }
        match pad.shape(layer) {
            PadShape::Circle => self.out.p().flash_pad_circle(shape_pos, size.x, data),
            PadShape::Oval => self.out.p().flash_pad_oval(shape_pos, size, orient, data),
            PadShape::Rectangle => self.out.p().flash_pad_rect(shape_pos, size, orient, data),
            PadShape::RoundRect => {
                self.out.p().flash_pad_round_rect(shape_pos, size, pad.padstack.round_rect_radius(layer), orient, data);
            }
            PadShape::Trapezoid => {
                let half_size = V2::new(size.x / 2, size.y / 2);
                let delta = pad.padstack.copper_layer(layer).shape.trapezoid_delta_size;
                let trap_delta = V2::new(delta.x / 2, delta.y / 2);
                let coord = [
                    V2::new(-half_size.x - trap_delta.y, half_size.y + trap_delta.x),
                    V2::new(half_size.x + trap_delta.y, half_size.y - trap_delta.x),
                    V2::new(half_size.x - trap_delta.y, -half_size.y + trap_delta.x),
                    V2::new(-half_size.x + trap_delta.y, -half_size.y - trap_delta.x),
                ];
                self.out.p().flash_pad_trapez(shape_pos, &coord, orient, data);
            }
            shape => {
                let props = &pad.padstack.copper_layer(layer).shape;
                if shape == PadShape::ChamferedRect {
                    if let Some(gerber) = self.out.gerber() {
                        gerber.flash_pad_chamfer_round_rect(
                            shape_pos,
                            size,
                            pad.padstack.round_rect_radius(layer),
                            props.chamfered_rect_ratio,
                            props.chamfered_rect_positions,
                            orient,
                            data,
                        );
                        return;
                    }
                }
                let polygons = pad_effective_polygon(pad, layer, self.board.design.max_error, ErrorLoc::Inside);
                if polygons.outline_count() > 0 {
                    self.out.p().flash_pad_custom(shape_pos, size, orient, &polygons, data);
                }
            }
        }
    }

    pub fn plot_zone(&mut self, on_copper: bool, net_name: &str, layer: PcbLayerId, polys: &ShapePolySet) {
        if polys.is_empty() {
            return;
        }
        let mut gbr_metadata = GbrMetadata::default();
        if on_copper {
            gbr_metadata.set_net_name(net_name);
            gbr_metadata.is_copper = true;
            if net_name.is_empty() {
                gbr_metadata.set_aperture_attrib(GbrApertureAttrib::NonConductor);
            } else {
                gbr_metadata.set_aperture_attrib(GbrApertureAttrib::Conductor);
                gbr_metadata.set_net_attrib_type(GBR_NETINFO_NET);
            }
        }
        let color = self.get_color(layer.0);
        self.out.p().set_color(&color);
        self.out.p().start_block(None);
        for idx in 0..polys.outline_count() {
            let outline = polys.coutline(idx);
            match self.format {
                PlotFormat::Gerber => self.out.gerber().expect("a Gerber plotter").plot_gerber_region_chain(outline, Some(&gbr_metadata)),
                PlotFormat::Dxf => {
                    if self.opts.dxf_plot_mode == DxfOutlineMode::Filled {
                        self.out.p().plot_poly_chain(outline, FillT::FilledShape, 0, metadata(self.format, &gbr_metadata));
                    }
                }
                _ => self.out.p().plot_poly_chain(outline, FillT::FilledShape, 0, metadata(self.format, &gbr_metadata)),
            }
        }
        self.out.p().end_block(None);
    }

    fn plot_one_drill_mark(&mut self, drill_shape: DrillShape, drill_pos: V2, drill_size: V2, pad_size: V2, orientation: crate::geom::eda_angle::EdaAngle, small_drill: i32) {
        let mut drill_size = drill_size;
        if small_drill != 0 && drill_shape == DrillShape::Circle {
            drill_size.x = small_drill.min(drill_size.x);
        }
        drill_size.x -= self.fine_width_adj();
        drill_size.x = crate::pcb::zone_fill::spokes::clamp(drill_size.x, 1, pad_size.x - 1);
        if drill_shape == DrillShape::Oblong {
            drill_size.y -= self.fine_width_adj();
            drill_size.y = crate::pcb::zone_fill::spokes::clamp(drill_size.y, 1, pad_size.y - 1);
            self.out.p().flash_pad_oval(drill_pos, drill_size, orientation, None);
        } else {
            self.out.p().flash_pad_circle(drill_pos, drill_size.x, None);
        }
    }

    pub fn plot_drill_marks(&mut self) {
        const SMALL_DRILL_MARK_SIZE_MM: f64 = 0.35;
        let small_drill = if self.opts.drill_marks == SMALL_DRILL_SHAPE { (SMALL_DRILL_MARK_SIZE_MM * 1e6).round() as i32 } else { 0 };
        let knockout = self.format != PlotFormat::Dxf || self.opts.dxf_plot_mode == DxfOutlineMode::Filled;
        if knockout {
            self.out.p().set_color(&Color4d::WHITE);
        }
        let board = self.board;
        for track in &board.tracks {
            if let BoardTrack::Via(via) = track {
                if !via.board_layer_set(board).and(self.layer_mask).any() {
                    continue;
                }
                let width = via.padstack.copper_layer(F_CU).shape.size.x;
                self.plot_one_drill_mark(DrillShape::Circle, via.pos, V2::new(via.drill_value(&board.legacy, board.net_name(via.net)), 0), V2::new(width, 0), ANGLE_0, small_drill);
            }
        }
        for footprint in &board.footprints {
            for pad in &footprint.pads {
                let drill = pad.padstack.drill.size;
                if drill.x == 0 {
                    continue;
                }
                if self.format == PlotFormat::Gerber && !pad.padstack.layer_set.and(self.layer_mask).any() {
                    continue;
                }
                if knockout {
                    self.out.p().set_color(&Color4d::BLACK);
                    for layer in self.layer_mask.seq() {
                        if !pad.is_on_layer(layer) {
                            continue;
                        }
                        let pad_size = pad.size(layer);
                        if pad_size.x > drill.x || pad_size.y > drill.y {
                            self.out.p().set_color(&Color4d::WHITE);
                            break;
                        }
                    }
                }
                let shape = if pad.padstack.drill.shape == DrillShape::Oblong { DrillShape::Oblong } else { DrillShape::Circle };
                self.plot_one_drill_mark(shape, pad.pos, drill, pad.size(F_CU), geom_angle(pad.padstack.orientation), small_drill);
            }
        }
        if knockout {
            self.out.p().set_color(&Color4d::BLACK);
        }
    }
}

