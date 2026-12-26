// Port of KiCad 10.0.8 pcbnew/plot_brditems_plotter.cpp (PlotBoardGraphicItem, PlotDimension, PlotPcbTarget,
// PlotFootprintGraphicItems, PlotShape, PlotBarCode) and pcbnew/pcb_shape.cpp (GetSolderMaskExpansion).

use crate::geom::box2::Box2I;
use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::shape::Shape as GeomShape;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_rect::ShapeRect;
use crate::geom::V2;
use crate::pcb::barcode::Barcode;
use crate::pcb::board::Board;
use crate::pcb::dimension::Dimension;
use crate::pcb::dimension_geom::{dimension_shapes, DimShape};
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::polyline::file_poly;
use crate::pcb::shape::{FillType, LineStyle, Shape, ShapeType, Stroke};
use crate::pcb::shape_hatch::shape_hatching;
use crate::pcb::target::Target;
use crate::plot::gerber_metadata::{GbrApertureAttrib, GbrMetadata, GBR_NETINFO_CMP, GBR_NETINFO_NET};
use crate::plot::{FillT, PlotTextMode};

use super::brditems::{metadata, BrdItemsPlotter};
use super::brditems_text::poly_set;
use super::stroke::{stroke, stroke_ellipse};

pub(crate) fn shape_solder_mask_expansion(shape: &Shape, board: &Board) -> i32 {
    let mut margin = shape.local_solder_mask_margin.unwrap_or(board.design.solder_mask_expansion);
    if margin < 0 && !shape.base.is_solid_fill() {
        margin = margin.max(-shape.base.width() / 2);
    }
    margin
}

impl BrdItemsPlotter<'_> {
    pub fn plot_board_graphic_item(&mut self, item: &Drawing) {
        match item {
            Drawing::Shape(shape) => self.plot_shape(shape, None),
            Drawing::Text(text) => self.plot_text(text, None, text.layer, text.knockout, false),
            Drawing::Dimension(dim) => {
                self.out.p().set_text_mode(PlotTextMode::Stroke);
                self.plot_dimension(dim, None);
                self.out.p().set_text_mode(self.opts.text_mode);
            }
            Drawing::Target(target) => self.plot_pcb_target(target),
            Drawing::TextBox(textbox) => self.plot_textbox(textbox, None),
            Drawing::Table(table) => self.plot_table(table, None),
            Drawing::Barcode(barcode) => self.plot_bar_code(barcode, None),
            Drawing::ReferenceImage(_) => {}
        }
    }

    pub fn plot_dimension(&mut self, dim: &Dimension, footprint: Option<usize>) {
        let layer = dim.text.layer;
        if !self.layer_mask.contains(layer) {
            return;
        }
        let color = self.opts.colors.get_color(layer.0);
        self.out.p().set_color(&if color != crate::settings::color4d::Color4d::WHITE { color } else { super::brditems::light_gray() });
        self.plot_text(&dim.text, footprint, layer, false, false);
        let mut temp_item = Shape::new(ShapeType::Segment);
        temp_item.base.stroke = Stroke::new(dim.line_thickness, LineStyle::Solid);
        temp_item.set_layer(layer);
        let board = self.board;
        for shape in dimension_shapes(board, footprint.map(|i| &*board.footprints[i]), dim) {
            match shape {
                DimShape::Segment(seg) => {
                    temp_item.base.shape = ShapeType::Segment;
                    temp_item.base.start = seg.a;
                    temp_item.base.end = seg.b;
                }
                DimShape::Circle(center, radius) => {
                    temp_item.base.shape = ShapeType::Circle;
                    temp_item.base.fill = FillType::NoFill;
                    temp_item.base.start = center;
                    temp_item.base.end = V2::new(center.x + radius, center.y);
                }
            }
            self.plot_shape(&temp_item, None);
        }
    }

    pub fn plot_pcb_target(&mut self, mire: &Target) {
        if !self.layer_mask.contains(mire.layer) {
            return;
        }
        let color = self.get_color(mire.layer.0);
        self.out.p().set_color(&color);
        let mut temp_item = Shape::new(ShapeType::Circle);
        temp_item.base.fill = FillType::NoFill;
        temp_item.base.stroke = Stroke::new(mire.width, LineStyle::Solid);
        temp_item.set_layer(mire.layer);
        temp_item.base.start = mire.pos;
        let mut radius = mire.size / 3;
        if mire.is_x {
            radius = mire.size / 2;
        }
        temp_item.base.end = V2::new(temp_item.base.start.x + radius, temp_item.base.start.y);
        self.plot_shape(&temp_item, None);
        temp_item.base.shape = ShapeType::Segment;
        radius = mire.size / 2;
        let (mut dx1, mut dy1, mut dx2, mut dy2) = (radius, 0, 0, radius);
        if mire.is_x {
            dx1 = radius;
            dy1 = radius;
            dx2 = dx1;
            dy2 = -dy1;
        }
        let pos = mire.pos;
        temp_item.base.start = V2::new(pos.x - dx1, pos.y - dy1);
        temp_item.base.end = V2::new(pos.x + dx1, pos.y + dy1);
        self.plot_shape(&temp_item, None);
        temp_item.base.start = V2::new(pos.x - dx2, pos.y - dy2);
        temp_item.base.end = V2::new(pos.x + dx2, pos.y + dy2);
        self.plot_shape(&temp_item, None);
    }

    pub fn plot_footprint_graphic_items(&mut self, footprint: usize) {
        let fp = &self.board.footprints[footprint];
        let dnp = fp.dnp_for_variant(self.variant);
        for item in &fp.drawings {
            let item_layer = item.layer();
            if fp.private_layers.contains(item_layer) {
                continue;
            }
            if dnp && self.hide_dnp_items(item_layer) {
                continue;
            }
            if !self.layer_mask.and(item.layer_set()).any() {
                continue;
            }
            self.mark_footprint_plotted(footprint);
            match item {
                Drawing::Shape(shape) => self.plot_shape(shape, Some(footprint)),
                Drawing::Dimension(dim) => self.plot_dimension(dim, Some(footprint)),
                Drawing::TextBox(textbox) => self.plot_textbox(textbox, Some(footprint)),
                Drawing::Table(table) => self.plot_table(table, Some(footprint)),
                Drawing::Barcode(barcode) => self.plot_bar_code(barcode, Some(footprint)),
                Drawing::Text(_) | Drawing::Target(_) | Drawing::ReferenceImage(_) => {}
            }
        }
    }

    pub fn plot_bar_code(&mut self, barcode: &Barcode, footprint: Option<usize>) {
        if !self.layer_mask.contains(barcode.layer) {
            return;
        }
        let mut dummy = Shape::new(ShapeType::Poly);
        dummy.layer = barcode.layer;
        dummy.base.fill = FillType::FilledShape;
        dummy.base.stroke.width = 0;
        dummy.base.poly = file_poly(&barcode.plot_polygons(self.board, footprint.map(|index| &*self.board.footprints[index])));
        self.plot_shape(&dummy, footprint);
    }

    pub fn plot_shape(&mut self, shape: &Shape, parent: Option<usize>) {
        if !self.layer_mask.and(shape.layer_set()).any() {
            return;
        }
        let board = self.board;
        let eda = &shape.base;
        let mut thickness = eda.width();
        let mut margin = thickness;
        let line_style = eda.stroke.style;
        let on_copper_layer = Lset::all_cu().and(self.layer_mask).any();
        let on_solder_mask_layer = Lset::of(&[F_MASK, B_MASK]).and(self.layer_mask).any();
        let mut is_solid_fill = eda.is_solid_fill();
        let mut is_hatched_fill = eda.is_hatched_fill();
        if on_solder_mask_layer && shape.has_solder_mask && shape.layer.is_external_copper() {
            margin += 2 * shape_solder_mask_expansion(shape, board);
            thickness = margin.max(0);
            if is_hatched_fill {
                is_solid_fill = true;
                is_hatched_fill = false;
            }
        }
        let color = self.get_color(shape.layer.0);
        self.out.p().set_color(&color);
        let mut gbr_metadata = GbrMetadata::default();
        let parent_fp = parent.map(|i| &*board.footprints[i]);
        let parent_dnp = parent_fp.is_some_and(|fp| fp.dnp_for_variant(self.variant));
        if let Some(fp) = parent_fp {
            gbr_metadata.set_cmp_reference(fp.reference());
            gbr_metadata.set_net_attrib_type(GBR_NETINFO_CMP);
        }
        if parent_fp.is_some() && parent_dnp && self.opts.sketch_dnp_fps_on_fab_layers && (shape.layer == F_FAB || shape.layer == B_FAB) {
            thickness = self.opts.sketch_pad_line_width;
            is_solid_fill = false;
            is_hatched_fill = false;
        }
        if shape.layer == EDGE_CUTS {
            gbr_metadata.set_aperture_attrib(GbrApertureAttrib::EdgeCut);
        } else if on_copper_layer {
            if parent_fp.is_some() {
                gbr_metadata.set_aperture_attrib(GbrApertureAttrib::EtchedCmp);
                gbr_metadata.is_copper = true;
            } else if shape.net > 0 {
                gbr_metadata.is_copper = true;
                gbr_metadata.set_aperture_attrib(GbrApertureAttrib::Conductor);
                gbr_metadata.set_net_attrib_type(GBR_NETINFO_NET);
                gbr_metadata.set_net_name(board.net_name(shape.net));
            } else {
                gbr_metadata.set_aperture_attrib(GbrApertureAttrib::NonConductor);
            }
        }
        let format = self.format;
        let md = metadata(format, &gbr_metadata);
        if matches!(line_style, LineStyle::Default | LineStyle::Solid) {
            match eda.shape {
                _ if eda.shape != ShapeType::EllipseArc && (eda.has_line_endings() || board.kicad11.is_some()) && eda.open_body(thickness, board.design.max_error).is_some() => {
                    self.plot_open_body(eda, thickness, md)
                }
                ShapeType::Segment => self.out.p().thick_segment(eda.start, eda.end, thickness, md),
                ShapeType::Circle => {
                    if is_solid_fill {
                        let mut diameter = eda.radius() * 2 + thickness;
                        if margin < 0 {
                            diameter += margin;
                            diameter = diameter.max(0);
                        }
                        self.out.p().filled_circle(eda.start, diameter, md);
                    } else {
                        self.out.p().thick_circle(eda.start, eda.radius().wrapping_mul(2), thickness, md);
                    }
                }
                ShapeType::Arc => {
                    if eda.arc_angle().0.abs() == 360.0 {
                        self.out.p().thick_circle(eda.arc_center, eda.radius() * 2, thickness, md);
                    } else {
                        let d = |p: V2| p.to_v2d();
                        self.out.p().thick_arc_shape(d(eda.arc_center), d(eda.arc_mid()), d(eda.start), d(eda.end), md, thickness);
                    }
                }
                ShapeType::Bezier => self.out.p().bezier_curve(eda.start, eda.bezier_c1, eda.bezier_c2, eda.end, 0, thickness),
                ShapeType::Ellipse | ShapeType::EllipseArc => {
                    let closed = eda.shape == ShapeType::Ellipse;
                    let chain = ShapeLineChain::from_points(&eda.ellipse_points(board.design.max_error), closed);
                    let fill_mode = if closed && is_solid_fill { FillT::FilledShape } else { FillT::NoFill };
                    match self.out.gerber().filter(|_| closed) {
                        Some(gerber) => gerber.plot_poly_as_region(&chain, fill_mode, thickness, Some(&gbr_metadata)),
                        None => self.out.p().plot_poly_chain(&chain, fill_mode, thickness, md),
                    }
                }
                ShapeType::Poly => {
                    if eda.is_poly_shape_valid() {
                        let orig_poly = poly_set(&eda.poly);
                        if self.dxf_sketch() {
                            self.out.p().thick_poly(&orig_poly, thickness, md);
                        } else {
                            self.out.p().set_current_line_width(thickness, Some(&gbr_metadata));
                            if thickness > 0 {
                                for jj in 0..orig_poly.outline_count() {
                                    self.out.p().plot_poly_chain(orig_poly.coutline(jj), FillT::NoFill, thickness, md);
                                }
                            }
                            if is_solid_fill {
                                let mut tmp_poly = orig_poly.clone_drop_triangulation();
                                tmp_poly.fracture(true);
                                if margin < 0 {
                                    tmp_poly.inflate(margin / 2, CornerStrategy::RoundAllCorners, board.design.max_error, false);
                                }
                                for jj in 0..tmp_poly.outline_count() {
                                    let mut poly: ShapeLineChain = tmp_poly.coutline(jj).clone();
                                    poly.set_closed(true);
                                    if let Some(gerber) = self.out.gerber() {
                                        gerber.plot_poly_as_region(&poly, FillT::FilledShape, 0, Some(&gbr_metadata));
                                    } else {
                                        self.out.p().plot_poly_chain(&poly, FillT::FilledShape, 0, md);
                                    }
                                }
                            }
                        }
                    }
                }
                ShapeType::Rectangle => {
                    let mut radius = eda.corner_radius;
                    if radius == 0 && self.dxf_sketch() {
                        let pts = eda.rect_corners();
                        self.out.p().thick_rect(pts[0], pts[2], thickness, md);
                    } else {
                        let mut bbox = Box2I::from_size(eda.start, eda.end - eda.start);
                        bbox.normalize();
                        if margin < 0 {
                            bbox.inflate_by(margin);
                            radius += margin;
                        }
                        let mut rect = ShapeRect::from_box(&bbox);
                        rect.set_radius(radius);
                        let outline = rect.outline();
                        let fill_mode = if is_solid_fill { FillT::FilledShape } else { FillT::NoFill };
                        if let Some(gerber) = self.out.gerber() {
                            gerber.plot_poly_as_region(&outline, fill_mode, thickness, Some(&gbr_metadata));
                        } else {
                            self.out.p().plot_poly_chain(&outline, fill_mode, thickness, md);
                        }
                    }
                }
            }
        } else if eda.is_ellipse() && !(eda.shape == ShapeType::EllipseArc && eda.has_line_endings()) {
            let settings = self.out.p().render_settings().clone();
            let out = &mut *self.out;
            stroke_ellipse(&eda.ellipse, eda.shape == ShapeType::EllipseArc, line_style, eda.width(), &settings, &mut |a, b| out.p().thick_segment(a, b, thickness, md));
        } else {
            let shapes = if eda.shape == ShapeType::Bezier {
                vec![GeomShape::LineChain(Box::new(ShapeLineChain::from_points(&eda.bezier_points(board.design.max_error), false)))]
            } else {
                eda.make_stroking_shapes(true, false, board.design.max_error)
            };
            let settings = self.out.p().render_settings().clone();
            let width = eda.width();
            let out = &mut *self.out;
            for geom in &shapes {
                stroke(geom, line_style, width, &settings, &mut |a, b| out.p().thick_segment(a, b, thickness, md));
            }
        }
        self.plot_line_endings(eda, thickness, md);
        if is_hatched_fill {
            let hatching = shape_hatching(board, shape, parent_fp);
            for index in 0..hatching.outline_count() {
                if let Some(gerber) = self.out.gerber() {
                    gerber.plot_poly_as_region(hatching.coutline(index), FillT::FilledShape, 0, Some(&gbr_metadata));
                } else {
                    self.out.p().plot_poly_chain(hatching.coutline(index), FillT::FilledShape, 0, md);
                }
            }
        }
    }
}
