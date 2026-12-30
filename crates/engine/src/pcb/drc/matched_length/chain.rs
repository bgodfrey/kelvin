// Port of KiCad 11.0.0-rc1 pcbnew/drc/drc_test_provider_matched_length.cpp.

use std::collections::{BTreeMap, BTreeSet};

use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::shape::{ARC_HIGH_DEF, ErrorLoc};
use crate::geom::shape_poly_set::ShapePolySet;
use crate::libeval::units::wild_compare_string;
use crate::pcb::expr::ExprBoard;
use crate::pcb::expr::item::ItemId;
use crate::pcb::layer::PcbLayerId;
use crate::properties::ItemRef;

use super::{Connection, Constraint, DrcCode, DrcRun, MeasuredBound, data_type, report};

pub(super) fn check_stub_lengths(run: &mut DrcRun, constraint: &Constraint, connections: &[Connection]) {
    let range = constraint.value;
    for connection in connections {
        let Some(chain) = run.board.net_chain(connection.netcode) else { continue };
        let actual = connection.measure(constraint);
        let bound = if range.has_max() && actual > f64::from(range.max()) {
            MeasuredBound::Max
        } else if range.has_min() && actual < f64::from(range.min()) {
            MeasuredBound::Min
        } else {
            continue;
        };
        let value = run.message_text_of(actual, data_type(constraint));
        let message = format!("Stub length ({value}) out of range for net chain '{chain}' on net '{}'.", connection.netname);
        let mut ordered = connection.clone();
        ordered.items.sort_by_key(|item| item.uuid(run.board.board));
        report(run, DrcCode::NetChainStubLength, constraint, &ordered, &ordered.items, bound, Err(message));
    }
}

fn reference_copper(board: &ExprBoard, layer: PcbLayerId, pattern: &str) -> ShapePolySet {
    let mut copper = ShapePolySet::new();
    for (index, zone) in board.board.zones.iter().enumerate() {
        if zone.is_rule_area || !zone.layers.contains(layer) || !pattern.is_empty() && !wild_compare_string(pattern, board.board.net_name(zone.net), false) {
            continue;
        }
        let item = ItemId::Zone(index as u32);
        let fill = board.zone_fill(item, layer);
        if fill.outline_count() > 0 {
            copper.boolean_add(&fill);
        } else {
            copper.boolean_add(&board.zone_outline(item));
        }
    }
    copper.simplify();
    copper
}

struct Region {
    item: ItemId,
    poly: ShapePolySet,
}

fn root(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

fn adjacent(regions: Vec<Region>) -> BTreeMap<usize, Vec<Region>> {
    let mut parent: Vec<usize> = (0..regions.len()).collect();
    let bounds: Vec<_> = regions.iter().map(|region| region.poly.bbox(0)).collect();
    for (i, region) in regions.iter().enumerate() {
        let mut near = bounds[i];
        near.inflate(1, 1);
        for j in i + 1..regions.len() {
            if !near.intersects(&bounds[j]) {
                continue;
            }
            let mut probe = region.poly.clone();
            probe.inflate(1, CornerStrategy::RoundAllCorners, ARC_HIGH_DEF, false);
            probe.boolean_intersection(&regions[j].poly);
            probe.simplify();
            if probe.outline_count() > 0 {
                let a = root(&mut parent, i);
                parent[a] = root(&mut parent, j);
            }
        }
    }
    let mut groups = BTreeMap::new();
    for (i, region) in regions.into_iter().enumerate() {
        groups.entry(root(&mut parent, i)).or_insert_with(Vec::new).push(region);
    }
    groups
}

pub(super) fn check_return_path(run: &mut DrcRun, constraint: &Constraint, connections: &[Connection]) {
    let board = run.board;
    let Some(source) = constraint.parent_rule.and_then(|rule| run.engine.rules[rule].find_constraint(constraint.ty)) else { return };
    let name = &source.reference_layer;
    let Some(layer) = board.layer_choices.layer_id(name) else { return };
    let pattern = &source.reference_net;
    let copper = reference_copper(board, layer, pattern);
    let bounds = copper.bbox(0);
    let mut uncovered: BTreeMap<&str, Vec<Region>> = BTreeMap::new();
    for connection in connections {
        let Some(chain) = board.net_chain(connection.netcode) else { continue };
        for &item in &connection.items {
            if !matches!(item.view(board.board), ItemRef::Track(_)) {
                continue;
            }
            let mut poly = ShapePolySet::new();
            board.transform_shape_to_polygon(item, &mut poly, item.layer(board.board), 0, ARC_HIGH_DEF, ErrorLoc::Inside);
            if copper.outline_count() > 0 && bounds.intersects(&poly.bbox(0)) {
                poly.boolean_subtract(&copper);
                poly.simplify();
            }
            for index in 0..poly.outline_count() {
                uncovered.entry(chain).or_default().push(Region { item, poly: poly.unit_set(index) });
            }
        }
    }
    for (chain, regions) in uncovered {
        for group in adjacent(regions).into_values() {
            let mut area = ShapePolySet::new();
            let mut seen = BTreeSet::new();
            let mut items = Vec::new();
            for region in group {
                area.boolean_add(&region.poly);
                if seen.insert(region.item) {
                    items.push(region.item);
                }
            }
            area.simplify();
            let first = items[0];
            let at = if area.outline_count() > 0 { area.bbox(0).center() } else { super::item_position(board, first) };
            let mut violation = run.item(DrcCode::NetChainReturnPath, &items, at, first.layer(board.board));
            violation.message = format!("Net chain '{chain}' has no copper return path on reference layer '{name}'.");
            if !pattern.is_empty() {
                violation.message.push_str(&format!(" (net '{pattern}')"));
            }
            violation.rule = run.violating_rule(constraint);
            run.report_violation(violation);
        }
    }
}
