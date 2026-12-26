// Port of KiCad 10.0.8 pcbnew/drc/drc_test_provider_library_parity.cpp (the comparisons of FOOTPRINT::FootprintNeedsUpdate
// that need no reporter: primitiveNeedsUpdate, shapeNeedsUpdate and the layer tests) and pcbnew/pcb_shape.cpp
// (NormalizeForCompare). The footprint compare itself is in footprint_diff.

use crate::geom::V2;

use super::super::board::Board;
use super::super::footprint::Footprint;
use super::super::layer::{B_CU, F_CU, Lset};
use super::super::padstack::Primitive;
use super::super::shape::{EdaShape, ShapeType, poly_set_total_vertices};
use super::super::shape_geom::geom_chain;
use super::super::units::mm_to_iu;
use super::super::zone::Zone;
use super::footprint_diff::footprint_diff;

const EPSILON: i32 = 10;
const EPSILON_D: f64 = 0.000010;

pub(super) fn differs_pt(a: V2, b: V2) -> bool {
    (i64::from(a.x) - i64::from(b.x)).abs() > i64::from(EPSILON) || (i64::from(a.y) - i64::from(b.y)).abs() > i64::from(EPSILON)
}

pub(super) fn differs_d(a: f64, b: f64) -> bool {
    (a - b).abs() > EPSILON_D
}

pub(super) fn board_normalized(layers: Lset, board: &Board) -> Lset {
    layers.and(board.enabled_layers)
}

pub(super) fn layers_match(item: Lset, lib: Lset, allow_expansion: bool) -> bool {
    if !allow_expansion {
        return item == lib;
    }
    let non_cu = Lset(u128::MAX).without(Lset::all_cu());
    let item_non_cu = item.and(non_cu);
    let lib_non_cu = lib.and(non_cu);
    if item_non_cu != lib_non_cu {
        return false;
    }
    let external = Lset::of(&[F_CU, B_CU]);
    if item.and(external) != lib.and(external) {
        return false;
    }
    let item_inner = item.and(Lset::all_cu()).without(external);
    let lib_inner = lib.and(Lset::all_cu()).without(external);
    lib_inner.without(item_inner).count() == 0
}

fn box_of(shape: &EdaShape) -> (V2, V2) {
    (V2::new(shape.start.x.min(shape.end.x), shape.start.y.min(shape.end.y)), V2::new(shape.start.x.max(shape.end.x), shape.start.y.max(shape.end.y)))
}

pub(super) fn normalize_for_compare(shape: &mut EdaShape) {
    if shape.shape == ShapeType::Segment {
        let (start, end) = (shape.start, shape.end);
        if start.x > end.x || (start.x == end.x && start.y < end.y) {
            shape.start = end;
            shape.end = start;
        }
    } else {
        shape.normalize();
    }
}

fn polygons_differ(a: &EdaShape, b: &EdaShape) -> bool {
    if poly_set_total_vertices(&a.poly) != poly_set_total_vertices(&b.poly) {
        return true;
    }
    for (index, a_polygon) in a.poly.iter().enumerate() {
        let (Some(a_outline), Some(b_outline)) = (a_polygon.first(), b.poly.get(index).and_then(|polygon| polygon.first())) else { return true };
        if !geom_chain(a_outline).compare_geometry(&geom_chain(b_outline), true, EPSILON) {
            return true;
        }
    }
    false
}

fn geometry_differs(a: &EdaShape, b: &EdaShape) -> bool {
    if a.shape != b.shape {
        return true;
    }
    match a.shape {
        ShapeType::Rectangle => {
            let ((a_origin, a_end), (b_origin, b_end)) = (box_of(a), box_of(b));
            differs_pt(a_origin, b_origin) || differs_pt(a_end, b_end)
        }
        ShapeType::Segment | ShapeType::Circle => differs_pt(a.start, b.start) || differs_pt(a.end, b.end),
        ShapeType::Arc => {
            if differs_pt(a.start, b.start) || differs_pt(a.end, b.end) {
                return true;
            }
            let (a_mid, b_mid) = (a.arc_mid(), b.arc_mid());
            let (dx, dy) = (f64::from(a_mid.x - b_mid.x), f64::from(a_mid.y - b_mid.y));
            dx.hypot(dy) > f64::from(mm_to_iu(0.0005))
        }
        ShapeType::Bezier => differs_pt(a.start, b.start) || differs_pt(a.end, b.end) || differs_pt(a.bezier_c1, b.bezier_c1) || differs_pt(a.bezier_c2, b.bezier_c2),
        ShapeType::Poly => polygons_differ(a, b),
        ShapeType::Ellipse | ShapeType::EllipseArc => a.ellipse != b.ellipse,
    }
}

pub(super) fn primitive_needs_update(a: &Primitive, b: &Primitive) -> bool {
    let (a, b) = (&a.shape.base, &b.shape.base);
    geometry_differs(a, b) || a.stroke != b.stroke || a.fill != b.fill
}

pub(super) fn shape_needs_update(a: &super::super::shape::Shape, b: &super::super::shape::Shape) -> bool {
    if geometry_differs(&a.base, &b.base) {
        return true;
    }
    if a.layer.is_copper() && a.base.stroke != b.base.stroke {
        return true;
    }
    a.base.fill != b.base.fill || a.layer != b.layer
}

pub(super) fn zone_corners_differ(a: &Zone, b: &Zone) -> bool {
    a.outline.len() != b.outline.len() || a.outline.iter().zip(&b.outline).any(|(x, y)| !geom_chain(x).compare_geometry(&geom_chain(y), true, EPSILON))
}

pub fn footprint_needs_update(board: &Board, footprint: &Footprint, library: &Footprint, max_error: i32) -> Option<bool> {
    footprint_diff(board, footprint, library, max_error, super::footprint_diff::COMPARE_DRC, None)
}
