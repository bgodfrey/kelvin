// Port of KiCad 10.0.8 pcbnew/drc/drc_test_provider_sliver_checker.cpp.

use std::sync::Arc;

use rayon::prelude::*;

use crate::geom::shape::{ErrorLoc, ARC_LOW_DEF};
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::trigo::deg2rad;
use crate::geom::vector2d::{V2, V2L};
use crate::properties::ItemRef;

use super::super::expr::ExprBoard;
use super::super::layer::{Lset, PcbLayerId};
use super::super::text_polygons::text_to_polygon;
use super::cache::RunCaches;
use super::code::DrcCode;
use super::item_props::zone_of;
use super::misc::ALL_BASIC_ITEMS;
use super::provider::{for_each_geometry_item, DrcRun};

const SLIVER_WIDTH_TOLERANCE: i64 = 80_000;
const SLIVER_MINIMUM_LENGTH: i32 = 800;
const SLIVER_ANGLE_TOLERANCE: f64 = 20.0;
const SLIVER_LAYERS_AT_ONCE: usize = 4;

fn layer_copper(board: &ExprBoard, layer: PcbLayerId) -> ShapePolySet {
    let pcb = board.board;
    let mut poly = ShapePolySet::new();
    let mut layer_set = Lset::default();
    layer_set.set(layer);
    for_each_geometry_item(board, &ALL_BASIC_ITEMS, layer_set, &mut |item| {
        let footprint = item.parent_footprint().map(|fp| &*pcb.footprints[fp]);
        match item.view(pcb) {
            ItemRef::Zone(_) => {
                let zone = zone_of(pcb, item).expect("a zone item names a zone");
                if !zone.is_rule_area && zone.fills.contains_key(&layer) {
                    poly.append_set(&zone.fill_poly_set(layer));
                }
            }
            ItemRef::PcbText(text) => text_to_polygon(pcb, footprint, text, &mut poly, 0, ARC_LOW_DEF, ErrorLoc::Inside),
            ItemRef::PcbField(field) => text_to_polygon(pcb, footprint, &field.text, &mut poly, 0, ARC_LOW_DEF, ErrorLoc::Inside),
            _ => board.transform_shape_to_polygon(item, &mut poly, layer, 0, ARC_LOW_DEF, ErrorLoc::Inside),
        }
        true
    });
    poly
}

fn area(p: V2, q: V2, r: V2) -> i64 {
    (i64::from(q.y) - i64::from(p.y)) * (i64::from(r.x) - i64::from(q.x)) - (i64::from(q.x) - i64::from(p.x)) * (i64::from(r.y) - i64::from(q.y))
}

fn slivers(pts: &[V2]) -> Vec<V2> {
    let squared_width = SLIVER_WIDTH_TOLERANCE * SLIVER_WIDTH_TOLERANCE;
    let cos_angle_tol = 2.0 * deg2rad(SLIVER_ANGLE_TOLERANCE).cos();
    let min_len = SLIVER_MINIMUM_LENGTH;
    let pt_count = pts.len();
    let is_locally_inside = |a: usize, b: usize| {
        let prev = (pt_count + a - 1) % pt_count;
        let next = (a + 1) % pt_count;
        if area(pts[prev], pts[a], pts[next]) < 0 {
            area(pts[a], pts[b], pts[next]) >= 0 && area(pts[a], pts[prev], pts[b]) >= 0
        } else {
            area(pts[a], pts[b], pts[prev]) < 0 || area(pts[a], pts[next], pts[b]) < 0
        }
    };
    let mut found = Vec::new();
    if pt_count <= 5 {
        return found;
    }
    let mut kk = 0;
    while kk < pt_count {
        let prior_index = (pt_count + kk - 1) % pt_count;
        let mut next_index = (kk + 1) % pt_count;
        let mut pt = pts[kk];
        let pt_prior = pts[prior_index];
        let mut v_prior = pt_prior - pt;
        let mut forward_offset = 1;
        let mut offset = 1;
        while v_prior.x.abs() < min_len && v_prior.y.abs() < min_len && offset < pt_count {
            pt = pts[(kk + offset) % pt_count];
            offset += 1;
            v_prior = pt_prior - pt;
        }
        if offset >= pt_count {
            break;
        }
        let mut pt_after = pts[next_index];
        let mut v_after = pt_after - pt;
        while v_after.x.abs() < min_len && v_after.y.abs() < min_len && forward_offset < pt_count {
            next_index = (kk + forward_offset) % pt_count;
            forward_offset += 1;
            pt_after = pts[next_index];
            v_after = pt_after - pt;
        }
        kk += offset;
        if V2L::from(v_prior).dot(V2L::from(v_after)) <= 0 || !is_locally_inside(prior_index, next_index) {
            continue;
        }
        let v_included = pt_after - pt_prior;
        let arm1 = V2L::from(v_prior).squared_euclidean_norm() as f64;
        let arm2 = V2L::from(v_after).squared_euclidean_norm() as f64;
        let opp = V2L::from(v_included).squared_euclidean_norm() as f64;
        let cos_ang = ((opp - arm1 - arm2) / (arm1.sqrt() * arm2.sqrt())).abs();
        if cos_ang > cos_angle_tol && 2.0 - cos_ang > f64::from(f32::EPSILON) && opp > squared_width as f64 {
            found.push(pt);
        }
    }
    found
}

fn layer_slivers(board: &ExprBoard, layer: PcbLayerId, caches: Option<&RunCaches>) -> Arc<Vec<V2>> {
    let find = |mut poly: ShapePolySet| {
        poly.simplify();
        (0..poly.outline_count()).flat_map(|jj| slivers(poly.coutline(jj).cpoints())).collect()
    };
    let poly = layer_copper(board, layer);
    match caches {
        Some(caches) => caches.slivers(layer, poly, find),
        None => Arc::new(find(poly)),
    }
}

pub fn find_slivers(board: &ExprBoard, examined: Lset, caches: Option<&RunCaches>) -> Vec<Arc<Vec<V2>>> {
    let layers = Lset::all_cu_mask(board.board.copper_layer_count);
    let wanted: Vec<PcbLayerId> = layers.and(examined).seq().collect();
    let mut found = wanted
        .chunks(SLIVER_LAYERS_AT_ONCE)
        .flat_map(|chunk| chunk.par_iter().map(|&layer| layer_slivers(board, layer, caches)).collect::<Vec<_>>())
        .collect::<Vec<_>>()
        .into_iter();
    layers.seq().map(|layer| if examined.contains(layer) { found.next().expect("each examined layer has its result") } else { Arc::default() }).collect()
}

pub fn run(run: &mut DrcRun) -> bool {
    if run.is_error_limit_exceeded(DrcCode::CopperSliver) {
        return true;
    }
    let pcb = run.board.board;
    let layers = Lset::all_cu_mask(pcb.copper_layer_count);
    let on_layer = |layer: PcbLayerId| pcb.zones.iter().filter(|zone| !zone.is_rule_area && zone.layers.contains(layer)).count();
    let zone_layer_count: usize = layers.seq().map(on_layer).sum();
    if run.cancelled {
        return false;
    }
    let caches = run.caches;
    let found = caches.copper_slivers(run.board);
    let mut done = 1;
    for layer in layers.seq() {
        done += on_layer(layer);
        run.report_progress(zone_layer_count, done);
    }
    if run.cancelled {
        return false;
    }
    for (layer, found) in layers.seq().zip(found) {
        if run.is_error_limit_exceeded(DrcCode::CopperSliver) {
            continue;
        }
        for &pt in found.iter() {
            let mut violation = run.item(DrcCode::CopperSliver, &[], pt, layer);
            violation.set_error_detail(&format!("({})", pcb.layer_name(layer)));
            run.report_violation(violation);
        }
    }
    true
}
