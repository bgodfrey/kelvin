// Port of KiCad 10.0.8 pcbnew/board.cpp (ConvertBrdLayerToPolygonalContours), pcbnew/footprint.cpp
// (TransformPadsToPolySet, TransformFPShapesToPolySet) and pcbnew/pcb_track.cpp (PCB_TRACK::TransformShapeToPolygon).

use crate::geom::convert_basic_shapes_to_polygon::{transform_arc_to_polygon, transform_circle_to_polygon, transform_oval_to_polygon};
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::expr::item::ItemId;
use crate::pcb::footprint::Footprint;
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::padstack::PadShape;
use crate::pcb::text_polygons::text_to_poly_set;
use crate::pcb::track::BoardTrack;
use crate::pcb::track_geom::is_solder_mask_layer;

use super::super::ExportError;

fn unported(what: &str, board: &Board, layer: PcbLayerId) -> ExportError {
    ExportError { message: format!("{what} on layer {} is not ported to Kelvin's 3D export", board.layer_name(layer)) }
}

pub(crate) fn transform_pads_to_poly_set(
    board: &Board,
    connectivity: &ConnectivityData,
    fp_index: usize,
    buffer: &mut ShapePolySet,
    layer: PcbLayerId,
    max_error: i32,
    error_loc: ErrorLoc,
) {
    let footprint = &board.footprints[fp_index];
    for (pad_index, pad) in (0..).zip(footprint.pads.iter()) {
        let item = ItemRef::Pad { footprint: fp_index as u32, pad: pad_index };
        if !connectivity.flash_layer(board, item, layer) {
            continue;
        }
        let mut clearance = V2::new(0, 0);
        match layer {
            F_MASK | B_MASK => {
                let expansion = pad.solder_mask_expansion(board, Some(footprint), layer);
                clearance += V2::new(expansion, expansion);
            }
            F_PASTE | B_PASTE => clearance += pad.solder_paste_margin(board, Some(footprint), layer),
            _ => {}
        }
        if (clearance.x < 0 || clearance.x != clearance.y) && pad.shape(layer) != PadShape::Custom {
            let dummy_size = pad.size(layer) + clearance + clearance;
            if dummy_size.x <= 0 || dummy_size.y <= 0 {
                continue;
            }
            let mut dummy = pad.clone();
            dummy.padstack.set_size(dummy_size, layer);
            dummy.transform_shape_to_polygon(buffer, layer, 0, max_error, error_loc, board.design.max_error);
        } else {
            pad.transform_shape_to_polygon(buffer, layer, clearance.x, max_error, error_loc, board.design.max_error);
        }
    }
}

fn transform_fp_shapes_to_poly_set(
    board: &Board,
    footprint: &Footprint,
    buffer: &mut ShapePolySet,
    layer: PcbLayerId,
    error: i32,
    error_loc: ErrorLoc,
) -> Result<(), ExportError> {
    for item in &footprint.drawings {
        if footprint.private_layers.contains(item.layer()) || item.layer() != layer {
            continue;
        }
        match item {
            Drawing::Text(text) => text_to_poly_set(board, Some(footprint), text, text.knockout, buffer, 0, error, error_loc),
            Drawing::Shape(shape) if shape.base.is_hatched_fill() => return Err(unported("A hatched footprint shape", board, layer)),
            Drawing::Shape(shape) => shape.base.transform_shape_to_polygon(buffer, 0, error, error_loc, false),
            Drawing::TextBox(_) => return Err(unported("A footprint text box", board, layer)),
            Drawing::Barcode(barcode) => barcode.transform_shape_to_polygon(board, Some(footprint), buffer, layer, 0, error, error_loc),
            _ => {}
        }
    }
    for field in &footprint.fields {
        if field.text.layer == layer && field.text.base.visible {
            text_to_poly_set(board, Some(footprint), &field.text, field.text.knockout, buffer, 0, error, error_loc);
        }
    }
    Ok(())
}

pub fn convert_brd_layer_to_polygonal_contours(
    board: &Board,
    connectivity: &ConnectivityData,
    layer: PcbLayerId,
    outlines: &mut ShapePolySet,
    max_error: i32,
) -> Result<(), ExportError> {
    let error_loc = ErrorLoc::Inside;
    for track in &board.tracks {
        match track {
            BoardTrack::Via(via) if via.is_on_layer(layer, board) => {
                transform_circle_to_polygon(outlines, via.pos, via.width(layer) / 2, max_error, error_loc);
            }
            BoardTrack::Track(track) if track.is_on_layer(layer) => {
                let mut width = track.width;
                if is_solder_mask_layer(layer) {
                    width += 2 * track.solder_mask_expansion(board);
                }
                match track.mid {
                    Some(mid) => transform_arc_to_polygon(outlines, track.start, mid, track.end, width, max_error, error_loc),
                    None => transform_oval_to_polygon(outlines, track.start, track.end, width, max_error, error_loc, 0),
                }
            }
            _ => {}
        }
    }
    for (fp_index, footprint) in board.footprints.iter().enumerate() {
        transform_pads_to_poly_set(board, connectivity, fp_index, outlines, layer, max_error, error_loc);
        transform_fp_shapes_to_poly_set(board, footprint, outlines, layer, max_error, error_loc)?;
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
    for (index, item) in (0..).zip(board.drawings.iter()) {
        if !ItemId::Drawing(index).is_on_layer(board, layer) {
            continue;
        }
        match item {
            Drawing::Shape(shape) => shape.base.transform_shape_to_polygon(outlines, 0, max_error, error_loc, false),
            Drawing::Text(text) => text_to_poly_set(board, None, text, text.knockout, outlines, 0, max_error, error_loc),
            Drawing::TextBox(_) => return Err(unported("A text box", board, layer)),
            Drawing::Table(_) => return Err(unported("A table", board, layer)),
            Drawing::Dimension(_) => return Err(unported("A dimension", board, layer)),
            Drawing::Barcode(barcode) => barcode.transform_shape_to_polygon(board, None, outlines, layer, 0, max_error, error_loc),
            Drawing::Target(_) | Drawing::ReferenceImage(_) => {}
        }
    }
    Ok(())
}
