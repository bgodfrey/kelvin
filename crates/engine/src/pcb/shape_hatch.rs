// Port of KiCad 10.0.8 common/eda_shape.cpp (UpdateHatching) and pcbnew/pcb_shape.cpp (getHatchingKnockouts).

use crate::geom::convert_basic_shapes_to_polygon::{transform_circle_to_polygon, transform_oval_to_polygon};
use crate::geom::eda_angle::{EdaAngle, ANGLE_45};
use crate::geom::roundrect::RoundRect;
use crate::font::bezier::cubic_points;
use crate::geom::shape::{ErrorLoc, ARC_LOW_DEF};
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::shape_rect::ShapeRect;
use crate::geom::V2;

use super::board::Board;
use super::footprint::Footprint;
use super::footprint_courtyard::courtyard;
use super::item::Drawing;
use super::item_bbox::text_bbox;
use super::layer::{B_CRTYD, F_CRTYD};
use super::plot::brditems_text::poly_set;
use super::shape::{EdaShape, FillType, Shape, ShapeType};
use super::text_polygons::text_to_polygon;
use super::textbox_geom::textbox_shape_to_polygon;

impl EdaShape {
    pub fn hatch_line_spacing(&self) -> i32 {
        self.width() * 10
    }

    pub fn hatching(&self, knockouts: &ShapePolySet, max_error: i32) -> ShapePolySet {
        self.hatching_sized(self.width(), self.hatch_line_spacing(), false, knockouts, max_error)
    }

    pub fn hatching_sized(&self, line_width: i32, mut spacing: i32, curves: bool, knockouts: &ShapePolySet, max_error: i32) -> ShapePolySet {
        let mut hatching = ShapePolySet::new();
        let slopes: &[f64] = match self.fill {
            FillType::CrossHatch => &[1.0, -1.0],
            FillType::Hatch => &[-1.0],
            FillType::ReverseHatch => &[1.0],
            _ => return hatching,
        };
        if spacing == 0 {
            return hatching;
        }
        let mut shape_buffer = ShapePolySet::new();
        match self.shape {
            ShapeType::Segment => return hatching,
            ShapeType::Arc | ShapeType::Bezier | ShapeType::EllipseArc if !curves => return hatching,
            ShapeType::Arc => {
                let mut chain = ShapeArc::new(self.start, self.arc_mid(), self.end, 0).convert_to_polyline(max_error, None);
                chain.append(self.center(), false);
                chain.set_closed(true);
                shape_buffer.add_outline(&chain);
            }
            ShapeType::Bezier | ShapeType::EllipseArc => {
                let points = if self.shape == ShapeType::Bezier {
                    cubic_points([self.start, self.bezier_c1, self.bezier_c2, self.end], max_error)
                } else {
                    self.ellipse_points(max_error)
                };
                if points.len() < 3 {
                    return hatching;
                }
                shape_buffer.add_outline(&ShapeLineChain::from_points(&points, true));
            }
            ShapeType::Ellipse => {
                shape_buffer.new_outline();
                for point in self.ellipse_points(max_error) {
                    shape_buffer.append(point, -1, -1);
                }
            }
            ShapeType::Rectangle => {
                let (w, h) = (self.end.x - self.start.x, self.end.y - self.start.y);
                RoundRect::new(ShapeRect::from_pos_size(self.start, w, h), self.corner_radius, false).transform_to_polygon(&mut shape_buffer, max_error);
            }
            ShapeType::Circle => transform_circle_to_polygon(&mut shape_buffer, self.start, self.radius(), max_error, ErrorLoc::Inside),
            ShapeType::Poly => {
                if !self.poly.first().and_then(|p| p.first()).is_some_and(|outline| outline.closed) {
                    return hatching;
                }
                shape_buffer = poly_set(&self.poly);
            }
        }
        shape_buffer.clear_arcs();
        let extents = shape_buffer.bbox(0);
        let major_axis = extents.width().max(extents.height()) as i32;
        if major_axis / spacing > 100 {
            spacing = major_axis / 100;
        }
        if !knockouts.is_empty() {
            shape_buffer.boolean_subtract(knockouts);
            shape_buffer.fracture(true);
        }
        if self.fill != FillType::CrossHatch {
            for seg in shape_buffer.generate_hatch_lines(slopes, spacing, -1) {
                transform_oval_to_polygon(&mut hatching, seg.a, seg.b, line_width, line_width, ErrorLoc::Inside, 0);
            }
            hatching.fracture(true);
            return hatching;
        }
        let grid_size = spacing;
        let hole_size = grid_size - line_width;
        hatching = shape_buffer.clone_drop_triangulation();
        hatching.rotate(EdaAngle::degrees(-ANGLE_45.as_degrees()), V2::ZERO);
        let bbox = hatching.bbox(0);
        let mut holes = ShapePolySet::new();
        let x_offset = bbox.x() - bbox.x() % grid_size - grid_size;
        let y_offset = bbox.y() - bbox.y() % grid_size - grid_size;
        let mut xx = x_offset;
        while xx <= bbox.right() {
            let mut yy = y_offset;
            while yy <= bbox.bottom() {
                let corners = [V2::new(xx, yy), V2::new(xx + hole_size, yy), V2::new(xx + hole_size, yy + hole_size), V2::new(xx, yy + hole_size)];
                holes.add_outline(&ShapeLineChain::from_points(&corners, true));
                yy += grid_size;
            }
            xx += grid_size;
        }
        hatching.boolean_subtract(&holes);
        hatching.fracture(true);
        hatching.rotate(ANGLE_45, V2::ZERO);
        if !knockouts.is_empty() {
            hatching.boolean_subtract(knockouts);
            hatching.fracture(true);
        }
        hatching
    }
}

pub fn shape_hatching(board: &Board, shape: &Shape, parent: Option<&Footprint>) -> ShapePolySet {
    let knockouts = hatching_knockouts(board, shape, parent);
    shape.base.hatching(&knockouts, board.design.max_error)
}

fn hatching_knockouts(board: &Board, shape: &Shape, parent: Option<&Footprint>) -> ShapePolySet {
    let mut knockouts = ShapePolySet::new();
    let layer = shape.layer;
    let max_error = board.design.max_error;
    let bbox = shape.base.bounding_box(max_error);
    let margin = shape.base.hatch_line_spacing() / 2;
    for item in &board.drawings {
        match item {
            Drawing::Shape(other) if !std::ptr::eq(other, shape) && other.layer == layer && other.base.bounding_box(max_error).intersects(&bbox) => {
                other.base.transform_shape_to_polygon(&mut knockouts, margin, ARC_LOW_DEF, ErrorLoc::Outside, false);
            }
            Drawing::Text(text) if text.layer == layer && text_bbox(board, None, text).intersects(&bbox) => {
                text_to_polygon(board, None, text, &mut knockouts, margin, ARC_LOW_DEF, ErrorLoc::Outside);
            }
            Drawing::TextBox(textbox) if textbox.layer == layer && textbox.shape.bounding_box(max_error).intersects(&bbox) => {
                textbox_shape_to_polygon(textbox, &mut knockouts, 0, ARC_LOW_DEF, ErrorLoc::Outside);
            }
            _ => {}
        }
    }
    for footprint in &board.footprints {
        if parent.is_some_and(|parent| std::ptr::eq(parent, &**footprint)) {
            continue;
        }
        if layer == F_CRTYD || layer == B_CRTYD {
            knockouts.append_set(&courtyard(footprint, layer));
        }
        for field in &footprint.fields {
            if field.text.layer == layer && field.text.base.visible && text_bbox(board, Some(footprint), &field.text).intersects(&bbox) {
                text_to_polygon(board, Some(footprint), &field.text, &mut knockouts, margin, ARC_LOW_DEF, ErrorLoc::Outside);
            }
        }
        for item in &footprint.drawings {
            if let Drawing::Shape(other) = item {
                if other.layer == layer && other.base.bounding_box(max_error).intersects(&bbox) {
                    other.base.transform_shape_to_polygon(&mut knockouts, margin, ARC_LOW_DEF, ErrorLoc::Outside, false);
                }
            }
        }
    }
    knockouts
}

pub fn transform_shape_to_poly_set(board: &Board, shape: &Shape, parent: Option<&Footprint>, buffer: &mut ShapePolySet, clearance: i32, error: i32, error_loc: ErrorLoc) {
    shape.base.transform_shape_to_polygon_with_fill(buffer, clearance, error, error_loc, false, true);
    if shape.base.is_hatched_fill() {
        let hatching = shape_hatching(board, shape, parent);
        for index in 0..hatching.outline_count() {
            buffer.add_outline(hatching.coutline(index));
        }
    }
}
