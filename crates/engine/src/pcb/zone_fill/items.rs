// Port of KiCad 10.0.8 pcbnew/zone_filler.cpp (both addKnockout, addHoleKnockout) with the item geometry they
// call: PAD::CanFlashLayer, PCB_TRACK::TransformShapeToPolygon for vias, PCB_SHAPE::TransformShapeToPolygon with
// aIgnoreLineWidth, and the TransformShapeToPolygon of pcbnew/pcb_textbox.cpp, pcbnew/pcb_table.cpp and
// pcbnew/pcb_target.cpp.

use crate::geom::convert_basic_shapes_to_polygon::transform_circle_to_polygon;
use crate::geom::convex_hull::build_convex_hull_of_poly_set;
use crate::geom::eda_angle::EdaAngle;
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::properties::ItemRef;

use super::super::connectivity::pad_flash_layer;
use super::super::footprint_hull::transform_hole_to_polygon;
use super::super::expr::item::ItemId;
use super::super::layer::PcbLayerId;
use super::super::pad::Pad;
use super::super::padstack::PadShape;
use super::super::shape::{EdaShape, ShapeType};
use super::super::dimension_geom::dimension_to_polygon;
use super::super::table::Table;
use super::super::target::Target;
use super::super::text_polygons::{text_to_poly_set, text_to_polygon};
use super::super::textbox_geom::textbox_shape_to_polygon;
use super::super::trigo::ANGLE_45;
use super::super::units::ki_round;
use super::Filler;

pub(super) fn pad_can_flash_layer(pad: &Pad, layer: PcbLayerId) -> bool {
    pad_flash_layer(pad, layer, |_| true)
}

impl Filler<'_> {
    pub(super) fn add_item_knockout(&self, item: ItemId, layer: PcbLayerId, gap: i32, holes: &mut ShapePolySet) {
        match item.view(self.board()) {
            ItemRef::Pad(pad) => {
                if pad.padstack.copper_layer(layer).shape.shape == PadShape::Custom {
                    let mut poly = ShapePolySet::new();
                    pad.transform_shape_to_polygon(&mut poly, layer, gap, self.max_error, ErrorLoc::Outside, self.max_error);
                    if pad.padstack.custom_shape_in_zone_convexhull {
                        let mut hull = Vec::new();
                        build_convex_hull_of_poly_set(&mut hull, &poly, V2::default(), EdaAngle::degrees(0.0));
                        let outline = holes.new_outline();
                        for p in hull {
                            holes.append(p, outline, -1);
                        }
                    } else {
                        holes.append_set(&poly);
                    }
                } else {
                    pad.transform_shape_to_polygon(holes, layer, gap, self.max_error, ErrorLoc::Outside, self.max_error);
                }
            }
            ItemRef::Via(via) => transform_circle_to_polygon(holes, via.pos, via.width(layer) / 2 + gap, self.max_error, ErrorLoc::Outside),
            _ => unreachable!("a pad or via knockout names a pad or a via"),
        }
    }

    pub(super) fn add_hole_knockout(&self, pad: &Pad, gap: i32, holes: &mut ShapePolySet) {
        transform_hole_to_polygon(pad, holes, gap, self.max_error, ErrorLoc::Outside);
    }

    pub(super) fn add_graphic_knockout(&self, item: ItemId, layer: PcbLayerId, gap: i32, ignore_line_width: bool, holes: &mut ShapePolySet) {
        let board = self.board();
        let max_error = self.max_error;
        let footprint = item.parent_footprint().map(|f| &*board.footprints[f]);
        let text = match item.view(board) {
            ItemRef::PcbText(text) => text,
            ItemRef::PcbField(field) => &field.text,
            ItemRef::PcbShape(shape) => {
                shape_to_polygon(&shape.base, holes, gap, max_error, ErrorLoc::Outside, ignore_line_width);
                return;
            }
            ItemRef::PcbTextBox(text_box) => {
                textbox_shape_to_polygon(text_box, holes, gap, max_error, ErrorLoc::Outside);
                return;
            }
            ItemRef::PcbTable(table) => {
                table_to_polygon(table, holes, gap, max_error, ErrorLoc::Outside);
                return;
            }
            ItemRef::Target(target) => {
                target_to_polygon(target, holes, gap, max_error, ErrorLoc::Outside, ignore_line_width);
                return;
            }
            ItemRef::Barcode(barcode) => {
                barcode.bounding_hull(&barcode.assemble(board, footprint), holes, layer, gap);
                return;
            }
            ItemRef::Dimension(dimension) => {
                dimension_to_polygon(board, footprint, dimension, holes, gap, max_error, ErrorLoc::Outside);
                text_to_polygon(board, footprint, &dimension.text, holes, gap, max_error, ErrorLoc::Outside);
                return;
            }
            _ => return,
        };
        if text.base.visible {
            if text.knockout {
                text_to_poly_set(board, footprint, text, false, holes, 0, self.max_error, ErrorLoc::Inside);
            } else {
                text_to_polygon(board, footprint, text, holes, gap, self.max_error, ErrorLoc::Outside);
            }
        }
    }
}

pub(in crate::pcb) fn shape_to_polygon(shape: &EdaShape, buffer: &mut ShapePolySet, clearance: i32, max_error: i32, error_loc: ErrorLoc, ignore_line_width: bool) {
    if ignore_line_width && shape.stroke.width != 0 {
        let mut base = shape.clone();
        base.stroke.width = 0;
        base.transform_shape_to_polygon(buffer, clearance, max_error, error_loc, false);
    } else {
        shape.transform_shape_to_polygon(buffer, clearance, max_error, error_loc, false);
    }
}

pub(crate) fn table_to_polygon(table: &Table, buffer: &mut ShapePolySet, clearance: i32, max_error: i32, error_loc: ErrorLoc) {
    let mut gap = clearance;
    if table.stroke_columns || table.stroke_rows {
        gap = gap.max(clearance + table.separators_stroke.width / 2);
    }
    if table.stroke_external || table.stroke_header_separator {
        gap = gap.max(clearance + table.border_stroke.width / 2);
    }
    for cell in &table.cells {
        textbox_shape_to_polygon(&cell.textbox, buffer, gap, max_error, error_loc);
    }
}

pub(in crate::pcb) fn target_to_polygon(target: &Target, buffer: &mut ShapePolySet, clearance: i32, max_error: i32, error_loc: ErrorLoc, ignore_line_width: bool) {
    let size = ki_round(if target.is_x { f64::from(target.size) / 1.5 } else { f64::from(target.size) / 2.0 });
    let radius = ki_round(if target.is_x { f64::from(target.size) / 2.0 } else { f64::from(target.size) / 3.0 });
    let mut line1 = EdaShape::new(ShapeType::Segment);
    (line1.start, line1.end) = (V2::new(-size, 0), V2::new(size, 0));
    let mut line2 = EdaShape::new(ShapeType::Segment);
    (line2.start, line2.end) = (V2::new(0, -size), V2::new(0, size));
    let mut circle = EdaShape::new(ShapeType::Circle);
    circle.end.x = radius;
    if target.is_x {
        line1.rotate(V2::default(), ANGLE_45, max_error);
        line2.rotate(V2::default(), ANGLE_45, max_error);
    }
    for mut item in [line1, line2, circle] {
        item.stroke.width = target.width;
        item.move_by(target.pos);
        shape_to_polygon(&item, buffer, clearance, max_error, error_loc, ignore_line_width);
    }
}
