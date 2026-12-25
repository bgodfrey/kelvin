// Port of KiCad 10.0.8 pcbnew/plot_board_layers.cpp (PlotLayerOutlines) with pcbnew/board.cpp
// (ConvertBrdLayerToPolygonalContours), pcbnew/footprint.cpp (TransformPadsToPolySet, TransformFPShapesToPolySet),
// pcbnew/pcb_track.cpp (PCB_TRACK::TransformShapeToPolygon), pcbnew/pcb_dimension.cpp
// (PCB_DIMENSION_BASE::TransformShapeToPolygon) and pcbnew/pcb_table.cpp (TransformGraphicItemsToPolySet).

use crate::geom::convert_basic_shapes_to_polygon::{transform_arc_to_polygon, transform_circle_to_polygon, transform_oval_to_polygon};
use crate::geom::shape::{ErrorLoc, Shape as GeomShape};
use crate::geom::shape_segment::ShapeSegment;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::dimension::Dimension;
use crate::pcb::dimension_geom::dimension_to_polygon;
use crate::pcb::footprint::Footprint;
use crate::pcb::item::Drawing;
use crate::pcb::item_polygons::geom_angle;
use crate::pcb::text_polygons::draw_rotation;
use crate::pcb::shape::LineStyle;
use crate::pcb::shape_hatch::transform_shape_to_poly_set;
use crate::pcb::table::Table;
use crate::pcb::table_geom::draw_borders;
use crate::pcb::text_vars::{shown_text, table_cell_shown_text, textbox_shown_text};
use crate::pcb::layer::*;
use crate::pcb::padstack::PadShape;
use crate::pcb::track::BoardTrack;
use crate::pcb::track_geom::is_solder_mask_layer;
use crate::plot::plotter::FillT;
use crate::plot::render_settings::RenderSettings;
use crate::plot::USE_DEFAULT_LINE_WIDTH;

use super::brditems::BoardPlotter;
use super::brditems_text::text_to_poly_set;
use super::brditems_textbox::textbox_text_to_poly_set;
use super::layers::{seq_stackup_for_plotting, PlotBoard};
use super::params::{PlotParams, NO_DRILL_SHAPE, SMALL_DRILL_SHAPE};
use super::stroke::stroke;

const SMALL_DRILL_MARK_SIZE_MM: f64 = 0.35;

pub fn track_to_polygon(board: &Board, track: &BoardTrack, buffer: &mut ShapePolySet, layer: PcbLayerId, clearance: i32, error: i32, error_loc: ErrorLoc) {
    match track {
        BoardTrack::Via(via) => {
            let radius = via.width(layer) / 2 + clearance;
            transform_circle_to_polygon(buffer, via.pos, radius, error, error_loc);
        }
        BoardTrack::Track(track) => {
            let mut width = track.width + 2 * clearance;
            if is_solder_mask_layer(layer) {
                width += 2 * track.solder_mask_expansion(board);
            }
            match track.mid {
                Some(mid) => transform_arc_to_polygon(buffer, track.start, mid, track.end, width, error, error_loc),
                None => transform_oval_to_polygon(buffer, track.start, track.end, width, error, error_loc, 0),
            }
        }
    }
}

pub(super) fn transform_pads_to_poly_set(ctx: &PlotBoard, fp_index: usize, buffer: &mut ShapePolySet, layer: PcbLayerId, clearance: i32, max_error: i32, error_loc: ErrorLoc) {
    let board = ctx.board;
    let flashed = |pad: usize| ctx.connectivity.flash_layer(board, ItemRef::Pad { footprint: fp_index as u32, pad: pad as u32 }, layer);
    footprint_pads_to_poly_set(board, fp_index, buffer, layer, clearance, max_error, error_loc, flashed);
}

#[allow(clippy::too_many_arguments)]
pub fn footprint_pads_to_poly_set(
    board: &Board,
    fp_index: usize,
    buffer: &mut ShapePolySet,
    layer: PcbLayerId,
    clearance: i32,
    max_error: i32,
    error_loc: ErrorLoc,
    flashed: impl Fn(usize) -> bool,
) {
    let footprint = &board.footprints[fp_index];
    for (pad_index, pad) in footprint.pads.iter().enumerate() {
        if !flashed(pad_index) {
            continue;
        }
        let mut pad_clearance = V2::new(clearance, clearance);
        match layer {
            F_MASK | B_MASK => {
                let expansion = pad.solder_mask_expansion(board, Some(footprint), layer);
                pad_clearance = pad_clearance + V2::new(expansion, expansion);
            }
            F_PASTE | B_PASTE => {
                pad_clearance = pad_clearance + pad.solder_paste_margin(board, Some(footprint), layer);
            }
            _ => {}
        }
        if (pad_clearance.x < 0 || pad_clearance.x != pad_clearance.y) && pad.shape(layer) != PadShape::Custom {
            let dummy_size = pad.size(layer) + pad_clearance + pad_clearance;
            if dummy_size.x <= 0 || dummy_size.y <= 0 {
                continue;
            }
            let mut dummy = pad.clone();
            dummy.padstack.copper_layer_mut(layer).shape.size = dummy_size;
            dummy.transform_shape_to_polygon(buffer, layer, 0, max_error, error_loc, max_error);
        } else {
            pad.transform_shape_to_polygon(buffer, layer, pad_clearance.x, max_error, error_loc, max_error);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn transform_fp_shapes_to_poly_set(
    board: &Board,
    footprint: &Footprint,
    buffer: &mut ShapePolySet,
    layer: PcbLayerId,
    clearance: i32,
    error: i32,
    error_loc: ErrorLoc,
    include_text: bool,
    include_shapes: bool,
    include_private_items: bool,
) {
    let on_layer = |item_layer: PcbLayerId| layer == UNDEFINED_LAYER || item_layer == layer;
    for item in &footprint.drawings {
        if footprint.private_layers.contains(item.layer()) && !include_private_items {
            continue;
        }
        match item {
            Drawing::Text(text) if include_text && on_layer(text.layer) => {
                let shown = shown_text(board, Some(footprint), text, 0);
                buffer.append_set(&text_to_poly_set(text, &shown, draw_rotation(&text.base, true), clearance, error, error_loc));
            }
            Drawing::TextBox(textbox) if include_text && on_layer(textbox.layer) => {
                if textbox.border_enabled {
                    textbox.shape.transform_shape_to_polygon(buffer, 0, error, error_loc, false);
                }
                let shown = textbox_shown_text(board, Some(footprint), textbox, 0);
                buffer.append_set(&textbox_text_to_poly_set(board, textbox, &shown, error));
            }
            Drawing::Shape(shape) if include_shapes && on_layer(shape.layer) => {
                transform_shape_to_poly_set(board, shape, Some(footprint), buffer, 0, error, error_loc);
            }
            Drawing::Barcode(barcode) if include_shapes && on_layer(barcode.layer) => {
                barcode.transform_shape_to_polygon(board, Some(footprint), buffer, layer, 0, error, error_loc);
            }
            _ => {}
        }
    }
    if include_text {
        for field in &footprint.fields {
            if on_layer(field.text.layer) && field.text.base.visible {
                let shown = shown_text(board, Some(footprint), &field.text, 0);
                buffer.append_set(&text_to_poly_set(&field.text, &shown, draw_rotation(&field.text.base, true), clearance, error, error_loc));
            }
        }
    }
}

fn dimension_to_poly_set(ctx: &PlotBoard, dim: &Dimension, buffer: &mut ShapePolySet, error: i32, error_loc: ErrorLoc) {
    dimension_to_polygon(ctx.board, None, dim, buffer, 0, error, error_loc);
    let shown = shown_text(ctx.board, None, &dim.text, 0);
    buffer.append_set(&text_to_poly_set(&dim.text, &shown, draw_rotation(&dim.text.base, false), 0, error, error_loc));
}

pub fn convert_brd_layer_to_polygonal_contours(ctx: &PlotBoard, layer: PcbLayerId, outlines: &mut ShapePolySet, settings: &RenderSettings) {
    let board = ctx.board;
    let max_error = board.design.max_error;
    for track in &board.tracks {
        let on_layer = match track {
            BoardTrack::Via(via) => via.is_on_layer(layer, board),
            BoardTrack::Track(track) => track.is_on_layer(layer),
        };
        if on_layer {
            track_to_polygon(board, track, outlines, layer, 0, max_error, ErrorLoc::Inside);
        }
    }
    for (fp_index, footprint) in board.footprints.iter().enumerate() {
        transform_pads_to_poly_set(ctx, fp_index, outlines, layer, 0, max_error, ErrorLoc::Inside);
        transform_fp_shapes_to_poly_set(board, footprint, outlines, layer, 0, max_error, ErrorLoc::Inside, true, true, false);
        for zone in &footprint.zones {
            if zone.layers.contains(layer) {
                outlines.append_set(&zone.fill_poly_set(layer));
            }
        }
    }
    for zone in &board.zones {
        if zone.layers.contains(layer) {
            outlines.append_set(&zone.fill_poly_set(layer));
        }
    }
    for item in &board.drawings {
        if !item.layer_set().contains(layer) {
            continue;
        }
        match item {
            Drawing::Shape(shape) => shape.base.transform_shape_to_polygon(outlines, 0, max_error, ErrorLoc::Inside, false),
            Drawing::Text(text) => {
                let shown = shown_text(board, None, text, 0);
                outlines.append_set(&text_to_poly_set(text, &shown, draw_rotation(&text.base, false), 0, max_error, ErrorLoc::Inside));
            }
            Drawing::Dimension(dim) => dimension_to_poly_set(ctx, dim, outlines, max_error, ErrorLoc::Inside),
            Drawing::TextBox(textbox) => {
                textbox.shape.transform_shape_to_polygon(outlines, 0, max_error, ErrorLoc::Inside, false);
                let shown = textbox_shown_text(board, None, textbox, 0);
                outlines.append_set(&textbox_text_to_poly_set(board, textbox, &shown, max_error));
            }
            Drawing::Table(table) => table_graphic_items_to_poly_set(ctx, table, None, outlines, max_error, ErrorLoc::Inside, Some(settings)),
            Drawing::Barcode(barcode) => barcode.transform_shape_to_polygon(board, None, outlines, layer, 0, max_error, ErrorLoc::Inside),
            Drawing::Target(_) | Drawing::ReferenceImage(_) => {}
        }
    }
}

pub(super) fn table_graphic_items_to_poly_set(
    ctx: &PlotBoard,
    table: &Table,
    footprint: Option<&Footprint>,
    buffer: &mut ShapePolySet,
    max_error: i32,
    error_loc: ErrorLoc,
    settings: Option<&RenderSettings>,
) {
    let board = ctx.board;
    for (a, b, line) in draw_borders(board, table) {
        let width = line.width;
        match settings.filter(|_| !matches!(line.style, LineStyle::Default | LineStyle::Solid)) {
            None => transform_oval_to_polygon(buffer, a, b, width, max_error, error_loc, 0),
            Some(settings) => {
                let segment = GeomShape::Segment(ShapeSegment::new(a, b, 0));
                stroke(&segment, line.style, width, settings, &mut |p, q| {
                    if p == q {
                        transform_circle_to_polygon(buffer, p, width / 2, max_error, error_loc);
                    } else {
                        transform_oval_to_polygon(buffer, p + V2::new(1, 1), q, width, max_error, error_loc, 0);
                    }
                });
            }
        }
    }
    for (index, cell) in table.cells.iter().enumerate() {
        let shown = table_cell_shown_text(board, footprint, table, index, 0);
        buffer.append_set(&textbox_text_to_poly_set(board, &cell.textbox, &shown, max_error));
    }
}

pub fn plot_layer_outlines(out: &mut BoardPlotter, ctx: &PlotBoard, layer_mask: Lset, plot_opt: &PlotParams) {
    let board = ctx.board;
    let small_drill = (SMALL_DRILL_MARK_SIZE_MM * 1e6).round() as i32;
    let mut outlines = ShapePolySet::new();
    let settings = out.p().render_settings().clone();
    for layer in layer_mask.seq_of(&seq_stackup_for_plotting(layer_mask)) {
        outlines.remove_all_contours();
        convert_brd_layer_to_polygonal_contours(ctx, layer, &mut outlines, &settings);
        outlines.simplify();
        for ii in 0..outlines.outline_count() {
            for kk in 0..=outlines.hole_count(ii) {
                let path = if kk == 0 { outlines.coutline(ii) } else { outlines.chole(ii, kk - 1) };
                out.p().plot_poly_chain(path, FillT::NoFill, USE_DEFAULT_LINE_WIDTH, None);
            }
        }
        if plot_opt.drill_marks != NO_DRILL_SHAPE {
            for footprint in &board.footprints {
                for pad in &footprint.pads {
                    let drill = pad.padstack.drill.size;
                    if drill.x == 0 || drill.y == 0 {
                        continue;
                    }
                    if drill.x == drill.y {
                        let mut drill = drill.x;
                        if plot_opt.drill_marks == SMALL_DRILL_SHAPE {
                            drill = small_drill.min(drill);
                        }
                        out.p().thick_circle(pad.shape_pos(layer), drill, USE_DEFAULT_LINE_WIDTH, None);
                    } else {
                        out.p().thick_oval(pad.shape_pos(layer), pad.size(layer), geom_angle(pad.padstack.orientation), USE_DEFAULT_LINE_WIDTH, None);
                    }
                }
            }
        }
        for track in &board.tracks {
            if let BoardTrack::Via(via) = track {
                if via.board_layer_set(board).contains(layer) {
                    out.p().circle(via.pos, via.drill_value(&board.legacy, board.net_name(via.net)), FillT::NoFill, USE_DEFAULT_LINE_WIDTH);
                }
            }
        }
    }
}
