// Port of KiCad 10.0.8 pcbnew/drc/drc_test_provider_zone_connections.cpp.

use std::collections::{BTreeSet, VecDeque};

use crate::geom::shape::{ErrorLoc, ARC_LOW_DEF};
use crate::geom::shape_line_chain::Intersection;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::vector2d::V2;
use crate::libeval::drc_rule::{DrcConstraintType, Severity, ZoneConnection};
use crate::properties::ItemRef;

use super::super::connectivity::items::ItemId as CnId;
use super::super::expr::item::ItemId;
use super::super::item::{PCB_SHAPE_T, PCB_ZONE_T};
use super::super::layer::PcbLayerId;
use super::super::padstack::PadShape;
use super::super::shape::ShapeType;
use super::code::DrcCode;
use super::geometry::flash_layer;
use super::item_props::is_teardrop_area;
use super::provider::{cn_item, item_of, DrcRun};

fn connected_items_without_zones(run: &DrcRun, item: ItemId) -> BTreeSet<ItemId> {
    let pcb = run.board.board;
    let algo = &run.board.connectivity.algo;
    let items = &algo.list.items;
    let Some(cn) = cn_item(item) else { return BTreeSet::new() };
    let net = item.net(pcb).unwrap_or(0);
    let mut visited: BTreeSet<CnId> = BTreeSet::new();
    let mut queue: VecDeque<CnId> = VecDeque::new();
    for &root in algo.item_entry(cn) {
        if items[root].valid() && net > 0 && visited.insert(root) {
            queue.push_back(root);
        }
    }
    while let Some(current) = queue.pop_front() {
        for &next in items[current].connected_items() {
            let other = &items[next];
            if other.net() != net || other.kicad_type == PCB_ZONE_T || !other.valid() {
                continue;
            }
            if visited.insert(next) {
                queue.push_back(next);
            }
        }
    }
    visited.into_iter().map(|id| item_of(items[id].parent)).collect()
}

fn connected_tracks(run: &DrcRun, item: ItemId) -> Vec<(V2, V2)> {
    let pcb = run.board.board;
    let Some(cn) = cn_item(item) else { return Vec::new() };
    run.board
        .connectivity
        .connected_tracks(cn)
        .into_iter()
        .filter_map(|track| match item_of(track).view(pcb) {
            ItemRef::Track(track) => Some((track.start, track.end)),
            ItemRef::Via(via) => Some((via.pos, via.pos)),
            _ => None,
        })
        .collect()
}

fn test_zone_layer(run: &mut DrcRun, zone: ItemId, layer: PcbLayerId) {
    let board = run.board;
    let pcb = board.board;
    let zone_fill = board.zone_fill(zone, layer);
    let single_connection_outlines: Vec<i32> = match zone {
        ItemId::Zone(index) => run
            .state
            .isolated_islands
            .get(&index)
            .and_then(|layers| layers.get(&layer))
            .map(|islands| islands.single_connection_outlines.clone())
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    let zone_net = zone.net(pcb).unwrap_or(0);
    let zone_bbox = board.bounding_box(zone);
    let layer_name = pcb.layer_name(layer);
    for (f, footprint) in (0..).zip(pcb.footprints.iter()) {
        for (p, pad) in (0..).zip(footprint.pads.iter()) {
            if run.is_error_limit_exceeded(DrcCode::StarvedThermal) {
                return;
            }
            let pad_item = ItemId::Pad { footprint: f, pad: p };
            if pad.net != zone_net || pad.net <= 0 {
                continue;
            }
            if !board.bounding_box(pad_item).intersects(&zone_bbox) {
                continue;
            }
            if !flash_layer(board, pad_item, layer) {
                continue;
            }
            if run.engine.eval_zone_connection(board, pad_item, zone, layer).zone_connection != ZoneConnection::Thermal {
                continue;
            }
            let constraint = run.engine.eval_rules(board, DrcConstraintType::MinResolvedSpokes, Some(pad_item), Some(zone), layer);
            let min_count = constraint.value.min();
            if constraint.severity(run.engine) == Severity::Ignore || min_count <= 0 {
                continue;
            }
            let gap = run.engine.eval_rules(board, DrcConstraintType::ThermalReliefGap, Some(pad_item), Some(zone), layer);
            let mid_gap = gap.value.min() / 2;
            let named = if pcb.kicad11.is_some() { &constraint } else { &gap };
            let mut pad_poly = ShapePolySet::new();
            board.transform_shape_to_polygon(pad_item, &mut pad_poly, layer, mid_gap, ARC_LOW_DEF, ErrorLoc::Outside);
            let pad_outline = pad_poly.coutline(0);
            let pad_bbox = pad_outline.bbox(0);
            let mut spokes = 0;
            let mut ignored_spokes = 0;
            let mut ignored_spoke_pos = V2::ZERO;
            for jj in 0..zone_fill.outline_count() {
                let mut intersections: Vec<Intersection> = Vec::new();
                zone_fill.coutline(jj).intersect_chain(pad_outline, &mut intersections, true, Some(&pad_bbox));
                let mut unique: Vec<Intersection> = Vec::new();
                for i in intersections {
                    if !unique.iter().any(|j| j.p == i.p) {
                        unique.push(i);
                    }
                }
                if unique.len() >= 2 {
                    if single_connection_outlines.contains(&jj) {
                        ignored_spokes += unique.len() as i32 / 2;
                        ignored_spoke_pos = (unique[0].p + unique[1].p) / 2.0;
                    } else {
                        spokes += unique.len() as i32 / 2;
                    }
                }
            }
            if spokes == 0 && ignored_spokes == 0 {
                continue;
            }
            let mut custom_spokes = 0;
            if pad.shape(layer) == PadShape::Custom {
                custom_spokes = pad
                    .padstack
                    .copper_layer(layer)
                    .custom_shapes
                    .iter()
                    .filter(|primitive| primitive.proxy && primitive.shape.base.shape == ShapeType::Segment)
                    .count() as i32;
            }
            let island_detail = |ignored: i32| format!("(layer {layer_name}; {ignored} spokes connected to isolated island)");
            if custom_spokes > 0 {
                if spokes < custom_spokes {
                    let (detail, pos) = if ignored_spokes != 0 {
                        (island_detail(ignored_spokes), ignored_spoke_pos)
                    } else {
                        let name = named.name(run.engine);
                        (format!("(layer {layer_name}; {name} custom spoke count {custom_spokes}; actual {spokes})"), pad.pos)
                    };
                    let mut violation = run.item(DrcCode::StarvedThermal, &[zone, pad_item], pos, layer);
                    violation.set_error_detail(&detail);
                    violation.rule = run.violating_rule(named);
                    run.report_violation(violation);
                }
                continue;
            }
            if spokes >= min_count {
                continue;
            }
            let in_pad = |point: V2| pad_outline.point_inside(point, 0, false);
            let in_fill = |point: V2| zone_fill.collide_point(point, 0, None, None);
            for (start, end) in connected_tracks(run, pad_item) {
                if in_pad(start) {
                    if in_fill(end) {
                        spokes += 1;
                    }
                } else if in_pad(end) && in_fill(start) {
                    spokes += 1;
                }
            }
            for item in connected_items_without_zones(run, pad_item) {
                if item.kicad_type(pcb) != PCB_SHAPE_T || !item.is_on_layer(pcb, layer) {
                    continue;
                }
                let ItemRef::PcbShape(shape) = item.view(pcb) else { continue };
                let points = shape.connection_points(board.design.max_error);
                if let Some(&pt) = points.iter().find(|&&pt| in_pad(pt)) {
                    if points.iter().any(|&other| other != pt && in_fill(other)) {
                        spokes += 1;
                    }
                }
            }
            if spokes == 0 {
                spokes += ignored_spokes;
                ignored_spokes = 0;
            }
            if spokes < min_count {
                let (detail, pos) = if ignored_spokes != 0 {
                    (island_detail(ignored_spokes), ignored_spoke_pos)
                } else {
                    let name = named.name(run.engine);
                    (format!("(layer {layer_name}; {name} min spoke count {min_count}; actual {spokes})"), pad.pos)
                };
                let mut violation = run.item(DrcCode::StarvedThermal, &[zone, pad_item], pos, layer);
                violation.set_error_detail(&detail);
                violation.rule = run.violating_rule(named);
                run.report_violation(violation);
            }
        }
    }
}

pub fn run(run: &mut DrcRun) -> bool {
    let pcb = run.board.board;
    let mut zone_layers = Vec::new();
    for &zone in &run.caches.copper_zones {
        if !is_teardrop_area(pcb, zone) && run.engine.examines_net(zone.net(pcb).unwrap_or(0)) {
            for layer in zone.layer_set(pcb).seq() {
                zone_layers.push((zone, layer));
            }
        }
    }
    let total = zone_layers.iter().map(|&(zone, layer)| run.board.zone_fill(zone, layer).full_point_count().max(0) as usize).sum::<usize>().max(1);
    let mut done = 1;
    for (zone, layer) in zone_layers {
        if run.cancelled {
            break;
        }
        test_zone_layer(run, zone, layer);
        done += run.board.zone_fill(zone, layer).full_point_count().max(0) as usize;
        run.report_progress(done, total);
    }
    !run.cancelled
}
