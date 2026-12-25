// Port of KiCad 10.0.8 pcbnew/plot_board_layers.cpp (PlotBoardLayers, PlotInteractiveLayer, PlotOneBoardLayer,
// PlotStandardLayer, PlotSolderMaskLayer, PlotPolySet, PlotLayer) and common/lset.cpp (SeqStackupForPlotting, UIOrder).

use crate::geom::box2::Box2I;
use crate::geom::shape::Shape as GeomShape;
use crate::geom::shape_compound::ShapeCompound;
use crate::pcb::pad_geom::PadEffectiveShape;
use crate::pcb::footprint::Footprint;
use crate::pcb::item::Drawing;
use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::trigo::rotate_point_around;
use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::connectivity::{layer_reads_connectivity, ConnectivityData};
use crate::pcb::footprint_courtyard::courtyard;
use crate::pcb::item_polygons::{geom_angle, merge_primitives_as_polygon};
use crate::pcb::layer::*;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::padstack::{PadShape, Primitive};
use crate::pcb::polyline::LineChain;
use crate::pcb::shape::{FillType, LineStyle, Shape, ShapeType, Stroke};
use crate::pcb::track::{BoardTrack, ViaType};
use crate::plot::gerber_metadata::{GbrApertureAttrib, GbrMetadata, GBR_NETINFO_NET, GBR_NETINFO_UNSPECIFIED};
use crate::plot::PlotFormat;
use crate::settings::color4d::Color4d;
use crate::settings::layer_ids::{LAYER_DNP_MARKER, LAYER_FOOTPRINTS_BK, LAYER_FOOTPRINTS_FR, LAYER_PADS, LAYER_TRACKS, LAYER_VIA_BLIND, LAYER_VIA_BURIED, LAYER_VIA_MICROVIA, LAYER_VIA_THROUGH, LAYER_VIAS, LAYER_ZONES};
use crate::geom::shape::ErrorLoc;

use crate::pcb::footprint_bbox::footprint_bbox;
use crate::pcb::text::FieldId;
use crate::pcb::text_vars::shown_text;

use super::brditems::{light_gray, metadata, BoardPlotter, BrdItemsPlotter};
use super::layer_outlines::plot_layer_outlines;
use super::layer_poly::{plot_clipped_silk_layer, plot_solder_mask_layer};
use super::params::{PlotParams, NO_DRILL_SHAPE};

fn footprint_effective_shape(board: &Board, footprint: &Footprint) -> ShapeCompound {
    let max_error = board.design.max_error;
    let mut compound = ShapeCompound::new();
    for pad in &footprint.pads {
        let shapes = pad.build_effective_shapes(max_error);
        compound.add_shape(match pad.effective_shape(&shapes, UNDEFINED_LAYER, true, board) {
            PadEffectiveShape::Null => GeomShape::Null,
            PadEffectiveShape::Hole(hole) => GeomShape::Segment(hole),
            PadEffectiveShape::Circle(circle) => GeomShape::Circle(circle),
            PadEffectiveShape::Layer(layer) => GeomShape::Compound(shapes.layers[&layer].clone()),
        });
    }
    for item in &footprint.drawings {
        match item {
            Drawing::Shape(shape) => compound.add_shape(GeomShape::Compound(shape.effective_shape(max_error))),
            Drawing::Barcode(barcode) => compound.add_shape(GeomShape::PolySet(Box::new(barcode.effective_shape(board, Some(footprint), UNDEFINED_LAYER)))),
            _ => {}
        }
    }
    compound
}

#[derive(Clone, Copy)]
pub enum PlotConnectivity<'a> {
    Built(&'a ConnectivityData),
    Unbuilt,
}

impl PlotConnectivity<'_> {
    pub fn flash_layer(&self, board: &Board, item: ItemRef, layer: PcbLayerId) -> bool {
        match self {
            PlotConnectivity::Built(connectivity) => connectivity.flash_layer(board, item, layer),
            PlotConnectivity::Unbuilt => {
                assert!(!layer_reads_connectivity(layer), "layer {layer:?} reads connectivity that the job did not build");
                static EMPTY: std::sync::LazyLock<ConnectivityData> = std::sync::LazyLock::new(ConnectivityData::default);
                EMPTY.flash_layer(board, item, layer)
            }
        }
    }

    pub fn built(&self) -> &ConnectivityData {
        match self {
            PlotConnectivity::Built(connectivity) => connectivity,
            PlotConnectivity::Unbuilt => panic!("the job read connectivity that it did not build"),
        }
    }
}

pub struct PlotBoard<'a> {
    pub board: &'a Board,
    pub board_path: &'a std::path::Path,
    pub project: Option<&'a crate::project::project_file::ProjectFile>,
    pub drawing_sheet: &'a crate::project::drawing_sheet::DrawingSheet,
    pub visibility: &'a crate::pcb::footprint_bbox::BoardVisibility,
    pub connectivity: PlotConnectivity<'a>,
    pub variant: &'a str,
    pub fab_line_width: i32,
    pub hidden_items: &'a [i32],
    pub kicad_version: Option<&'a str>,
}

impl PlotBoard<'_> {
    pub fn is_item_hidden(&self, item: i32) -> bool {
        self.hidden_items.contains(&item)
    }

    pub fn is_footprint_hidden(&self, footprint: &Footprint) -> bool {
        self.is_item_hidden(if footprint.layer == B_CU { LAYER_FOOTPRINTS_BK } else { LAYER_FOOTPRINTS_FR })
    }

    pub fn is_via_hidden(&self, via_type: ViaType) -> bool {
        self.is_item_hidden(LAYER_VIAS)
            || self.is_item_hidden(match via_type {
                ViaType::Micro => LAYER_VIA_MICROVIA,
                ViaType::Blind => LAYER_VIA_BLIND,
                ViaType::Buried => LAYER_VIA_BURIED,
                ViaType::Through => LAYER_VIA_THROUGH,
            })
    }
}

pub fn seq_stackup_for_plotting(set: Lset) -> Vec<PcbLayerId> {
    let mut seq = set.seq_of(&[B_CU, B_MASK, B_PASTE, B_SILKS, B_ADHES, B_CRTYD, B_FAB]);
    let copper: Vec<PcbLayerId> = set.seq().into_iter().filter(|l| l.is_copper() && *l != B_CU).collect();
    seq.extend(copper.into_iter().rev());
    seq.extend(set.seq_of(&[F_MASK, F_PASTE, F_SILKS, F_ADHES, F_CRTYD, F_FAB]));
    seq.extend(set.seq_of(&[DWGS_USER, CMTS_USER, ECO1_USER, ECO2_USER]));
    let user: Vec<PcbLayerId> = set.seq().into_iter().filter(|l| !l.is_copper() && l.0 >= USER_1.0).collect();
    seq.extend(user.into_iter().rev());
    seq.extend(set.seq_of(&[MARGIN, EDGE_CUTS]));
    seq
}

pub fn ui_order(set: Lset) -> Vec<PcbLayerId> {
    let mut order = set.cu_stack();
    order.extend(set.tech_and_user_ui_order());
    order
}

pub fn plot_board_layers(out: &mut BoardPlotter, ctx: &PlotBoard, layers: &[PcbLayerId], plot_options: &PlotParams) {
    if layers.is_empty() {
        return;
    }
    out.plotted_footprints.clear();
    let mut plot_options = plot_options.clone();
    if out.format() == PlotFormat::Gerber {
        plot_options.drill_marks = NO_DRILL_SHAPE;
    }
    for &layer in layers {
        plot_one_board_layer(out, ctx, layer, &plot_options, layer == layers[0]);
    }
    if plot_options.drill_marks != NO_DRILL_SHAPE {
        let mut itemplotter = BrdItemsPlotter::new(out, ctx.board, &plot_options, ctx.variant, Lset::of(layers));
        itemplotter.plot_drill_marks();
    }
}

pub fn plot_one_board_layer(out: &mut BoardPlotter, ctx: &PlotBoard, layer: PcbLayerId, plot_opt: &PlotParams, is_primary_layer: bool) {
    let mut plot_opt = plot_opt.clone();
    out.p().set_color(&Color4d::BLACK);
    out.p().set_text_mode(plot_opt.text_mode);
    let mut layer_mask = Lset::of(&[layer]);
    if layer.is_copper() {
        if plot_opt.plot_format() == PlotFormat::Dxf {
            plot_opt.dxf_polygon_mode = true;
        } else {
            plot_opt.skip_npth_pads = true;
        }
        plot_layer(out, ctx, layer_mask, &plot_opt);
        return;
    }
    match layer {
        B_MASK | F_MASK => {
            plot_opt.dxf_polygon_mode = true;
            plot_solder_mask_layer(out, ctx, layer_mask, &plot_opt);
        }
        B_ADHES | F_ADHES | B_PASTE | F_PASTE => {
            plot_opt.drill_marks = NO_DRILL_SHAPE;
            plot_opt.dxf_polygon_mode = true;
            plot_layer(out, ctx, layer_mask, &plot_opt);
        }
        F_SILKS | B_SILKS if plot_opt.subtract_mask_from_silk => {
            if out.format() == PlotFormat::Gerber && is_primary_layer {
                plot_standard_layer(out, ctx, layer_mask, &plot_opt);
                out.p().set_layer_polarity(false);
                plot_opt.drill_marks = NO_DRILL_SHAPE;
                layer_mask = if layer == F_SILKS { Lset::of(&[F_MASK]) } else { Lset::of(&[B_MASK]) };
                plot_solder_mask_layer(out, ctx, layer_mask, &plot_opt);
                out.p().set_layer_polarity(true);
            } else {
                plot_clipped_silk_layer(out, ctx, layer_mask, &plot_opt);
            }
        }
        _ => plot_layer(out, ctx, layer_mask, &plot_opt),
    }
}

pub(super) fn plot_layer(out: &mut BoardPlotter, ctx: &PlotBoard, layer_mask: Lset, plot_opts: &PlotParams) {
    if plot_opts.plot_format() == PlotFormat::Dxf && plot_opts.dxf_polygon_mode {
        plot_layer_outlines(out, ctx, layer_mask, plot_opts);
    } else {
        plot_standard_layer(out, ctx, layer_mask, plot_opts);
    }
}

pub fn plot_poly_set(out: &mut BoardPlotter, ctx: &PlotBoard, plot_opt: &PlotParams, poly_set: &mut ShapePolySet, layer: PcbLayerId) {
    let mut itemplotter = BrdItemsPlotter::new(out, ctx.board, plot_opt, ctx.variant, Lset::of(&[layer]));
    poly_set.fracture(true);
    itemplotter.plot_zone(layer.is_copper(), "", layer, poly_set);
}

fn lset_color(plot_opt: &PlotParams, layer: PcbLayerId) -> Color4d {
    plot_opt.colors.get_color(layer.0)
}

fn replace_primitives_with_poly(pad: &mut Pad, layer: PcbLayerId, poly: &ShapePolySet) {
    for props in pad.padstack.copper_props.values_mut() {
        props.custom_shapes.clear();
    }
    let mut poly_no_hole = poly.clone();
    if poly_no_hole.has_holes() {
        poly_no_hole.fracture(true);
    }
    let key = pad.padstack.effective_layer_for(layer);
    for ii in 0..poly_no_hole.outline_count() {
        let mut chain = LineChain::default();
        for &p in poly_no_hole.coutline(ii).cpoints() {
            chain.append(p);
        }
        chain.set_closed(true);
        let mut item = Shape::new(ShapeType::Poly);
        item.base.fill = FillType::FilledShape;
        item.base.poly = vec![vec![chain]];
        item.base.stroke = Stroke::new(0, LineStyle::Solid);
        pad.padstack.copper_layer_mut(key).custom_shapes.push(Primitive { shape: item, proxy: false });
    }
}

fn set_round_rect_corner_radius(pad: &mut Pad, layer: PcbLayerId, radius: f64) {
    let key = pad.padstack.effective_layer_for(layer);
    let shape = &mut pad.padstack.copper_layer_mut(key).shape;
    let min_r = shape.size.x.min(shape.size.y);
    if min_r > 0 {
        shape.round_rect_radius_ratio = radius / min_r as f64;
    }
}

#[allow(clippy::too_many_arguments)]
fn plot_pad_layer(
    itemplotter: &mut BrdItemsPlotter,
    footprint: usize,
    board_pad: &Pad,
    layer: PcbLayerId,
    color: Color4d,
    do_sketch_pads: bool,
    on: (bool, bool, bool),
    plot_opt: &PlotParams,
) {
    let (on_copper_layer, on_solder_mask_layer, on_solder_paste_layer) = (on.0, on.1, on.2);
    let board = itemplotter.board;
    let fp = &board.footprints[footprint];
    let max_error = board.design.max_error;
    let mut margin = V2::default();
    let mut width_adj = 0;
    if on_copper_layer {
        width_adj = itemplotter.fine_width_adj();
    }
    if on_solder_mask_layer {
        let m = board_pad.solder_mask_expansion(board, Some(fp), layer);
        margin = V2::new(m, m);
    }
    if on_solder_paste_layer {
        margin = board_pad.solder_paste_margin(board, Some(fp), layer);
    }
    let mask_clearance = margin.x;
    let same_xy_clearance = margin.x == margin.y;
    let pad_size = board_pad.size(layer);
    let pad_plots_size = V2::new(pad_size.x + margin.x * 2 + width_adj, pad_size.y + margin.y * 2 + width_adj);
    let pad_shape = board_pad.shape(layer);
    let pad_delta = board_pad.padstack.copper_layer(layer).shape.trapezoid_delta_size;
    if pad_shape != PadShape::Custom && (pad_plots_size.x <= 0 || pad_plots_size.y <= 0) {
        return;
    }
    let mut pad = board_pad.clone();
    let key = pad.padstack.effective_layer_for(layer);
    match pad_shape {
        PadShape::Circle | PadShape::Oval => {
            pad.padstack.copper_layer_mut(key).shape.size = pad_plots_size;
            if plot_opt.skip_npth_pads
                && plot_opt.drill_marks == NO_DRILL_SHAPE
                && pad.size(layer) == pad.padstack.drill.size
                && pad.attribute == PadAttrib::Npth
            {
                return;
            }
            itemplotter.plot_pad(footprint, &pad, layer, color, do_sketch_pads);
        }
        PadShape::Rectangle => {
            pad.padstack.copper_layer_mut(key).shape.size = pad_plots_size;
            if mask_clearance > 0 {
                pad.padstack.copper_layer_mut(key).shape.shape = PadShape::RoundRect;
                set_round_rect_corner_radius(&mut pad, layer, mask_clearance as f64);
            }
            itemplotter.plot_pad(footprint, &pad, layer, color, do_sketch_pads);
        }
        PadShape::Trapezoid => {
            if mask_clearance == 0 {
                itemplotter.plot_pad(footprint, &pad, layer, color, do_sketch_pads);
            } else {
                let mut dummy = pad.clone();
                {
                    let shape = &mut dummy.padstack.copper_layer_mut(key).shape;
                    shape.anchor_shape = PadShape::Circle;
                    shape.shape = PadShape::Custom;
                }
                let (dx, dy) = (pad_size.x / 2, pad_size.y / 2);
                let (ddx, ddy) = (pad_delta.x / 2, pad_delta.y / 2);
                let corners = [V2::new(-dx - ddy, dy + ddx), V2::new(dx + ddy, dy - ddx), V2::new(dx - ddy, -dy + ddx), V2::new(-dx + ddy, -dy - ddx)];
                let mut outline = ShapePolySet::new();
                outline.add_outline(&crate::geom::shape_line_chain::ShapeLineChain::from_points(&corners, true));
                outline.inflate_with_linked_holes(mask_clearance, CornerStrategy::RoundAllCorners, max_error);
                replace_primitives_with_poly(&mut dummy, layer, &outline);
                dummy.padstack.copper_layer_mut(key).shape.size = V2::default();
                itemplotter.plot_pad(footprint, &dummy, layer, color, do_sketch_pads);
            }
        }
        PadShape::RoundRect => {
            if same_xy_clearance {
                let original_radius = pad.padstack.round_rect_radius(layer);
                let new_radius = (original_radius + mask_clearance).max(0);
                pad.padstack.copper_layer_mut(key).shape.size = pad_plots_size;
                set_round_rect_corner_radius(&mut pad, layer, new_radius as f64);
            } else {
                let radius_ratio = pad.padstack.copper_layer(layer).shape.round_rect_radius_ratio;
                let shape = &mut pad.padstack.copper_layer_mut(key).shape;
                shape.size = pad_plots_size;
                shape.round_rect_radius_ratio = radius_ratio.clamp(0.0, 0.5);
            }
            itemplotter.plot_pad(footprint, &pad, layer, color, do_sketch_pads);
        }
        PadShape::ChamferedRect => {
            if mask_clearance <= 0 {
                pad.padstack.copper_layer_mut(key).shape.size = pad_plots_size;
                itemplotter.plot_pad(footprint, &pad, layer, color, do_sketch_pads);
            } else {
                let mut dummy = pad.clone();
                dummy.pos = V2::default();
                dummy.padstack.copper_layer_mut(key).shape.offset = V2::default();
                if !same_xy_clearance {
                    dummy.padstack.copper_layer_mut(key).shape.size = pad_plots_size;
                }
                dummy.padstack.orientation = crate::pcb::trigo::EdaAngle(0.0);
                let mut outline = ShapePolySet::new();
                dummy.transform_shape_to_polygon(&mut outline, layer, 0, max_error, ErrorLoc::Inside, max_error);
                if same_xy_clearance {
                    outline.inflate_with_linked_holes(mask_clearance, CornerStrategy::RoundAllCorners, max_error);
                }
                {
                    let shape = &mut dummy.padstack.copper_layer_mut(key).shape;
                    shape.anchor_shape = PadShape::Circle;
                    shape.shape = PadShape::Custom;
                }
                replace_primitives_with_poly(&mut dummy, layer, &outline);
                dummy.padstack.copper_layer_mut(key).shape.size = V2::default();
                dummy.pos = pad.pos;
                dummy.padstack.copper_layer_mut(key).shape.offset = pad.padstack.copper_layer(layer).shape.offset;
                dummy.padstack.orientation = pad.padstack.orientation;
                itemplotter.plot_pad(footprint, &dummy, layer, color, do_sketch_pads);
            }
        }
        PadShape::Custom => {
            let mut dummy = pad.clone();
            let mut shape = merge_primitives_as_polygon(&pad, layer, max_error, ErrorLoc::Inside);
            shape.inflate_with_linked_holes(mask_clearance, CornerStrategy::RoundAllCorners, max_error);
            replace_primitives_with_poly(&mut dummy, layer, &shape);
            if mask_clearance < 0 {
                dummy.padstack.copper_layer_mut(key).shape.size = V2::new(pad_plots_size.x.max(0), pad_plots_size.y.max(0));
            }
            itemplotter.plot_pad(footprint, &dummy, layer, color, do_sketch_pads);
        }
    }
}

pub fn plot_standard_layer(out: &mut BoardPlotter, ctx: &PlotBoard, layer_mask: Lset, plot_opt: &PlotParams) {
    let board = ctx.board;
    let mut itemplotter = BrdItemsPlotter::new(out, board, plot_opt, ctx.variant, layer_mask);
    let on_copper_layer = Lset::all_cu().and(layer_mask).any();
    let on_solder_mask_layer = Lset::of(&[F_MASK, B_MASK]).and(layer_mask).any();
    let on_solder_paste_layer = Lset::of(&[F_PASTE, B_PASTE]).and(layer_mask).any();
    let on_front_fab = layer_mask.contains(F_FAB);
    let on_back_fab = layer_mask.contains(B_FAB);
    let sketch_pads = (on_front_fab || on_back_fab) && plot_opt.sketch_pads_on_fab_layers;

    for item in &board.drawings {
        itemplotter.plot_board_graphic_item(item);
    }
    let shown_footprints = || (0..board.footprints.len()).filter(|&index| !ctx.is_footprint_hidden(&board.footprints[index]));
    for footprint in shown_footprints() {
        itemplotter.plot_footprint_text_items(footprint);
    }
    for footprint in shown_footprints() {
        itemplotter.plot_footprint_graphic_items(footprint);
    }
    for (fp_index, footprint) in board.footprints.iter().enumerate().filter(|(_, footprint)| !ctx.is_footprint_hidden(footprint)) {
        let dnp = footprint.dnp_for_variant(ctx.variant);
        itemplotter.out.p().start_block(None);
        for (pad_index, pad) in footprint.pads.iter().enumerate() {
            if ctx.is_item_hidden(LAYER_PADS) {
                continue;
            }
            let mut do_sketch_pads = false;
            let pad_layers = pad.padstack.layer_set;
            let sketch_this = sketch_pads && ((on_front_fab && pad_layers.contains(F_CU)) || (on_back_fab && pad_layers.contains(B_CU)));
            if !pad_layers.and(layer_mask).any() {
                if sketch_this {
                    do_sketch_pads = true;
                } else {
                    continue;
                }
            }
            if on_copper_layer && !pad.is_on_copper_layer() {
                continue;
            }
            let item = ItemRef::Pad { footprint: fp_index as u32, pad: pad_index as u32 };
            if on_copper_layer && !layer_mask.seq().into_iter().any(|l| ctx.connectivity.flash_layer(board, item, l)) {
                continue;
            }
            let mut color = Color4d::BLACK;
            if layer_mask.count() == 1 {
                color = lset_color(plot_opt, layer_mask.seq()[0]);
            } else {
                if pad_layers.and(layer_mask).contains(B_CU) {
                    color = lset_color(plot_opt, B_CU);
                }
                if pad_layers.and(layer_mask).contains(F_CU) {
                    color = color.legacy_mix(&lset_color(plot_opt, F_CU));
                }
                if sketch_pads && layer_mask.contains(F_FAB) {
                    color = lset_color(plot_opt, F_FAB);
                } else if sketch_pads && layer_mask.contains(B_FAB) {
                    color = lset_color(plot_opt, B_FAB);
                }
            }
            if sketch_this && plot_opt.plot_pad_numbers {
                itemplotter.plot_pad_number(pad, &color);
            }
            for layer in seq_stackup_for_plotting(layer_mask) {
                plot_pad_layer(
                    &mut itemplotter,
                    fp_index,
                    pad,
                    layer,
                    color.clone(),
                    do_sketch_pads,
                    (on_copper_layer, on_solder_mask_layer, on_solder_paste_layer),
                    plot_opt,
                );
            }
        }
        if dnp
            && !plot_opt.hide_dnp_fps_on_fab_layers
            && plot_opt.crossout_dnp_fps_on_fab_layers
            && ((on_front_fab && footprint.layer == F_CU) || (on_back_fab && footprint.layer == B_CU))
        {
            itemplotter.mark_footprint_plotted(fp_index);
            let crtyd = if footprint.layer == B_CU { B_CRTYD } else { F_CRTYD };
            let courtyard = courtyard(footprint, crtyd);
            let center = footprint.pos;
            let orient = geom_angle(footprint.orient);
            let local_rect: Box2I = if courtyard.is_empty() {
                let mut shape = footprint_effective_shape(ctx.board, footprint);
                shape.rotate(-orient, center);
                shape.bbox(0)
            } else {
                let mut temp = courtyard.clone();
                temp.rotate(-orient, center);
                temp.bbox(0)
            };
            let mut corners = [
                V2::new(local_rect.left(), local_rect.top()),
                V2::new(local_rect.right(), local_rect.top()),
                V2::new(local_rect.right(), local_rect.bottom()),
                V2::new(local_rect.left(), local_rect.bottom()),
            ];
            for corner in &mut corners {
                rotate_point_around(corner, center, orient);
            }
            let dnp_marker_color = plot_opt.colors.get_color(LAYER_DNP_MARKER);
            if dnp_marker_color != Color4d::UNSPECIFIED {
                itemplotter.out.p().set_color(&dnp_marker_color);
            } else {
                itemplotter.out.p().set_color(&lset_color(plot_opt, if on_front_fab { F_FAB } else { B_FAB }));
            }
            itemplotter.out.p().thick_segment(corners[0], corners[2], ctx.fab_line_width, None);
            itemplotter.out.p().thick_segment(corners[1], corners[3], ctx.fab_line_width, None);
        }
        itemplotter.out.p().end_block(None);
    }

    let mut gbr_metadata = GbrMetadata::default();
    if on_copper_layer {
        gbr_metadata.set_aperture_attrib(GbrApertureAttrib::ViaPad);
        gbr_metadata.set_net_attrib_type(GBR_NETINFO_NET);
    }
    let format = itemplotter.format;
    itemplotter.out.p().start_block(None);
    for (index, track) in board.tracks.iter().enumerate() {
        let BoardTrack::Via(via) = track else { continue };
        if ctx.is_via_hidden(via.via_type) {
            continue;
        }
        let via_mask_layer = via.board_layer_set(board);
        if !via_mask_layer.and(layer_mask).any() {
            continue;
        }
        let mut via_margin = 0;
        let mut width_adj = 0.0;
        if on_solder_mask_layer {
            via_margin = board.design.solder_mask_expansion;
        }
        if layer_mask.and(Lset::all_cu()).any() {
            width_adj = itemplotter.fine_width_adj() as f64;
        }
        let item = ItemRef::Track(index as u32);
        if on_copper_layer && !layer_mask.seq().into_iter().any(|l| ctx.connectivity.flash_layer(board, item, l)) {
            continue;
        }
        let mut diameter = 0;
        for layer in layer_mask.seq() {
            diameter = diameter.max(via.width(layer));
        }
        let diameter = (diameter as f64 + 2.0 * via_margin as f64 + width_adj) as i32;
        if diameter <= 0 {
            continue;
        }
        let net_name = board.net_name(via.net);
        gbr_metadata.netlist_metadata.not_in_net = net_name.is_empty();
        gbr_metadata.set_net_name(net_name);
        let mut color = if layer_mask.count() == 1 {
            lset_color(plot_opt, layer_mask.seq()[0])
        } else {
            let via_type = match via.via_type {
                crate::pcb::track::ViaType::Micro => 1,
                crate::pcb::track::ViaType::Blind => 2,
                crate::pcb::track::ViaType::Buried => 3,
                crate::pcb::track::ViaType::Through => 4,
            };
            plot_opt.colors.get_color(LAYER_VIAS + via_type)
        };
        if color == Color4d::UNSPECIFIED || color == Color4d::WHITE {
            color = light_gray();
        }
        itemplotter.out.p().set_color(&color);
        itemplotter.out.p().flash_pad_circle(via.pos, diameter, metadata(format, &gbr_metadata));
    }
    itemplotter.out.p().end_block(None);
    itemplotter.out.p().start_block(None);
    if on_copper_layer {
        gbr_metadata.set_aperture_attrib(GbrApertureAttrib::Conductor);
        gbr_metadata.set_net_attrib_type(GBR_NETINFO_NET);
    } else {
        gbr_metadata.set_aperture_attrib(GbrApertureAttrib::None);
        gbr_metadata.set_net_attrib_type(GBR_NETINFO_UNSPECIFIED);
    }
    for track in &board.tracks {
        let BoardTrack::Track(track) = track else { continue };
        if ctx.is_item_hidden(LAYER_TRACKS) || !layer_mask.and(track.layer_set()).any() {
            continue;
        }
        let net_name = board.net_name(track.net);
        gbr_metadata.netlist_metadata.not_in_net = net_name.is_empty();
        gbr_metadata.set_net_name(net_name);
        let mut margin = 0;
        if on_solder_mask_layer {
            margin = track.solder_mask_expansion(board);
        }
        let width = track.width + 2 * margin + itemplotter.fine_width_adj();
        let color = itemplotter.get_color(track.layer.0);
        itemplotter.out.p().set_color(&color);
        let md = metadata(format, &gbr_metadata);
        match track.mid {
            Some(mid) => {
                let arc = super::arc::PcbArc { start: track.start, mid, end: track.end };
                if !arc.is_degenerated(10) {
                    itemplotter.out.p().thick_arc(arc.center().to_v2d(), arc.arc_angle_start(), arc.angle(), arc.radius(), width, md);
                } else {
                    itemplotter.out.p().thick_segment(track.start, track.end, width, md);
                }
            }
            None => itemplotter.out.p().thick_segment(track.start, track.end, width, md),
        }
    }
    itemplotter.out.p().end_block(None);
    itemplotter.out.p().start_block(None);
    for zone in &board.zones {
        if zone.is_rule_area || ctx.is_item_hidden(LAYER_ZONES) {
            continue;
        }
        for layer in zone.layers.seq() {
            if !layer_mask.contains(layer) {
                continue;
            }
            let mut main_area = zone.fill_poly_set(layer);
            let mut islands = ShapePolySet::new();
            for i in (0..main_area.outline_count()).rev() {
                if zone.is_island(layer, i as usize) {
                    islands.add_outline(&main_area.cpolygon(i)[0]);
                    main_area.delete_polygon(i);
                }
            }
            let on_copper = zone.is_on_copper_layer();
            itemplotter.plot_zone(on_copper, board.net_name(zone.net), layer, &main_area);
            if !islands.is_empty() {
                itemplotter.plot_zone(on_copper, "", layer, &islands);
            }
        }
    }
    itemplotter.out.p().end_block(None);
}

pub fn plot_interactive_layer(out: &mut BoardPlotter, ctx: &PlotBoard, plot_opt: &PlotParams) {
    let board = ctx.board;
    for (index, fp) in board.footprints.iter().enumerate() {
        let on_back = fp.layer == B_CU;
        if !on_back && !plot_opt.pdf_front_fp_property_popups {
            continue;
        }
        if on_back && !plot_opt.pdf_back_fp_property_popups {
            continue;
        }
        if !out.plotted_footprints.contains(&index) {
            continue;
        }
        let field = |id| fp.fields.iter().find(|f| f.id == id).map(|f| shown_text(board, Some(fp), &f.text, 0)).unwrap_or_default();
        let mut properties = vec![
            format!("!Reference designator = {}", field(FieldId::Reference)),
            format!("!Value = {}", field(FieldId::Value)),
            format!("!Footprint = {}", fp.fpid.item),
        ];
        for field in fp.fields.iter().filter(|f| f.id != FieldId::Reference && f.id != FieldId::Value && !f.text.base.text.is_empty()) {
            properties.push(format!("!{} = {}", field.name(), field.text.base.text));
        }
        let offset = V2::default() - out.p().base().plot_offset;
        let mut bbox = footprint_bbox(board, ctx.visibility, fp, false);
        bbox.move_by(offset);
        out.p().hyperlink_menu(bbox, &properties);
        let mut bbox = footprint_bbox(board, ctx.visibility, fp, true);
        bbox.move_by(offset);
        bbox.inflate((bbox.width() / 2) as i32, (bbox.height() / 2) as i32);
        out.p().bookmark(bbox, &fp.reference(), "Footprints");
    }
}
