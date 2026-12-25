// Port of KiCad 10.0.8 pcbnew/pad.cpp (GetEffectivePolygon).

use crate::geom::shape::ErrorLoc;
use crate::geom::shape_poly_set::ShapePolySet;

use super::layer::PcbLayerId;
use super::pad::Pad;
use super::shape::EdaShape;

pub use super::shape_geom::geom_angle;

pub fn shape_to_polygon(shape: &EdaShape, buffer: &mut ShapePolySet, clearance: i32, error: i32, error_loc: ErrorLoc, proxy: bool) {
    shape.transform_shape_to_polygon(buffer, clearance, error, error_loc, proxy);
}

pub fn merge_primitives_as_polygon(pad: &Pad, layer: PcbLayerId, max_error: i32, error_loc: ErrorLoc) -> ShapePolySet {
    pad.merge_primitives_as_polygon(layer, max_error, error_loc)
}

pub fn pad_effective_polygon(pad: &Pad, layer: PcbLayerId, max_error: i32, error_loc: ErrorLoc) -> ShapePolySet {
    let mut polygon = ShapePolySet::new();
    pad.transform_shape_to_polygon(&mut polygon, layer, 0, max_error, error_loc, max_error);
    polygon
}
