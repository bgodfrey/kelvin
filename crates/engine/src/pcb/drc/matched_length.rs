// Port of KiCad 10.0.8 pcbnew/drc/drc_test_provider_matched_length.cpp.

mod chain;

use std::collections::{BTreeMap, BTreeSet};

use rayon::prelude::*;

use crate::geom::shape::ErrorLoc;
use crate::geom::shape_circle::ShapeCircle;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::util::ki_round;
use crate::libeval::units::EdaDataType;
use crate::libeval::drc_rule::{ConstraintOption, DrcConstraintType, Severity};
use crate::project::project_file::NetClass as ProjectNetClass;
use crate::properties::ItemRef;
use crate::router::pns_kicad_iface::length_calculation_item;
use crate::router::pns_topology_dp::TuningBoardItems;

use super::super::board_connected_item::ItemRef as CnItemRef;
use super::super::expr::item::ItemId;
use super::super::expr::ExprBoard;
use super::super::item::{PCB_ARC_T, PCB_PAD_T, PCB_TRACE_T, PCB_VIA_T};
use super::super::layer::Lset;
use super::super::length_delay::length_delay_calculation::{LengthDelayCalculation, LengthDelayDomainOpt, LengthDelayLayerOpt, PathOptimisations};
use super::super::length_delay::length_delay_calculation_item::{ItemType, LengthPad, LengthVia};
use super::super::track::Via;
use super::geometry::flash_layer;
use super::code::DrcCode;
use super::describe::item_position;
use super::dp_suffix::match_dp_suffix;
use super::engine::{Constraint, DrcEngine};
use super::provider::{cn_item, DrcRun};
use super::report::MeasuredBound;

#[derive(Clone)]
pub(crate) struct Connection {
    pub(crate) netcode: i32,
    netname: String,
    items: Vec<ItemId>,
    via_count: i32,
    pub(crate) total: f64,
    pub(crate) total_delay: f64,
}

impl Connection {
    fn measure(&self, constraint: &Constraint) -> f64 {
        if is_time_domain(constraint) {
            self.total_delay
        } else {
            self.total
        }
    }
}

fn file_order(item: &ItemId) -> (u8, u32, u32) {
    match *item {
        ItemId::Pad { footprint, pad } => (0, footprint, pad),
        ItemId::Track(index) => (1, index, 0),
        _ => (2, 0, 0),
    }
}

fn length_pad(board: &ExprBoard, footprint: u32, pad: u32) -> LengthPad {
    let pcb = board.board;
    let fp = pcb.footprint(footprint);
    let data = &fp.pads[pad as usize];
    let item = ItemId::Pad { footprint, pad };
    let copper = pcb.enabled_layers.cu_stack();
    let polygon = |layer| {
        let mut poly = ShapePolySet::new();
        data.transform_shape_to_polygon(&mut poly, layer, 0, board.design.max_error, ErrorLoc::Inside, board.design.max_error);
        poly
    };
    LengthPad {
        position: data.pos,
        effective_polygons: copper.iter().map(|&layer| (layer, polygon(layer))).collect(),
        flashed_layers: Lset::of(&copper.iter().copied().filter(|&layer| flash_layer(board, item, layer)).collect::<Vec<_>>()),
        layer_set: data.padstack.layer_set,
        attribute: data.attribute,
        footprint_layer: fp.layer,
        pad_to_die_length: data.pad_to_die_length,
        pad_to_die_delay: data.pad_to_die_delay,
    }
}

fn length_via(board: &ExprBoard, index: u32, via: &Via) -> LengthVia {
    let pcb = board.board;
    let connected_pad = board.connectivity.connected_pads(CnItemRef::Track(index)).into_iter().find_map(|pad| match pad {
        CnItemRef::Pad { footprint, pad } => Some(length_pad(board, footprint, pad)),
        _ => None,
    });
    let (start, end) = (via.padstack.drill.start, via.padstack.drill.end);
    let copper = via.layer_set(pcb.copper_layer_count, false, false).cu_stack();
    LengthVia {
        position: via.pos,
        layer: start,
        start_layer: start,
        end_layer: end,
        top_layer: start,
        bottom_layer: end,
        flashed_shapes: copper.into_iter().map(|layer| (layer, ShapeCircle::new(via.pos, via.width(layer) / 2))).collect(),
        unique_layer_widths: via.padstack.unique_layers().into_iter().map(|layer| via.width(layer)).collect(),
        connected_pad,
    }
}

pub(crate) fn length_records<'i>(board: &ExprBoard, items: impl Iterator<Item = &'i ItemId>) -> TuningBoardItems {
    let pcb = board.board;
    let mut records = TuningBoardItems { pads: BTreeMap::new(), vias: BTreeMap::new() };
    for &item in items {
        match (item, item.view(pcb)) {
            (ItemId::Pad { footprint, pad }, ItemRef::Pad(data)) => {
                records.pads.entry(data.uuid).or_insert_with(|| length_pad(board, footprint, pad));
            }
            (ItemId::Track(index), ItemRef::Via(via)) => {
                records.vias.entry(via.uuid).or_insert_with(|| length_via(board, index, via));
            }
            _ => {}
        }
    }
    records
}

fn find_constraint(run: &DrcRun, rule: usize, ty: DrcConstraintType) -> Option<Constraint> {
    let source = run.engine.rules[rule].find_constraint(ty)?;
    Some(Constraint {
        ty: source.ty,
        value: source.value,
        disallow_flags: source.disallow_flags,
        zone_connection: source.zone_connection,
        implicit_min: source.implicit_min,
        parent_rule: Some(rule),
        name: source.name().to_string(),
        options: source.options(),
    })
}

fn is_time_domain(constraint: &Constraint) -> bool {
    constraint.options >> ConstraintOption::TimeDomain as u8 & 1 == 1
}

fn data_type(constraint: &Constraint) -> EdaDataType {
    if is_time_domain(constraint) {
        EdaDataType::Time
    } else {
        EdaDataType::Distance
    }
}

fn report(run: &mut DrcRun, code: DrcCode, constraint: &Constraint, ent: &Connection, items: &[ItemId], bound: MeasuredBound, detail: Result<String, String>) {
    let first = ent.items[0];
    let mut violation = run.item(code, items, item_position(run.board, first), first.layer(run.board.board));
    violation.measured_bound = Some(bound);
    match detail {
        Ok(detail) => violation.set_error_detail(&detail),
        Err(message) => violation.message = message,
    }
    violation.rule = run.violating_rule(constraint);
    run.report_violation(violation);
}

fn check_lengths(run: &mut DrcRun, constraint: &Constraint, connections: &[Connection]) {
    let value = constraint.value;
    let name = constraint.name(run.engine);
    for ent in connections {
        let actual = ent.measure(constraint);
        let (bound, detail) = if value.has_min() && actual < f64::from(value.min()) {
            (MeasuredBound::Min, run.format_msg_typed("(%s min length %s; actual %s)", &name, f64::from(value.min()), actual, data_type(constraint)))
        } else if value.has_max() && actual > f64::from(value.max()) {
            (MeasuredBound::Max, run.format_msg_typed("(%s max length %s; actual %s)", &name, f64::from(value.max()), actual, data_type(constraint)))
        } else {
            continue;
        };
        report(run, DrcCode::LengthOutOfRange, constraint, ent, &ent.items, bound, Ok(detail));
    }
}

fn check_skews_impl(run: &mut DrcRun, constraint: &Constraint, connections: &[Connection]) {
    let value = constraint.value;
    let mut reference: Option<usize> = None;
    let mut max_length = 0.0;
    for (index, ent) in connections.iter().enumerate() {
        if reference.is_none() || ent.measure(constraint) > max_length {
            max_length = ent.measure(constraint);
            reference = Some(index);
        }
    }
    let Some(reference) = reference else { return };
    let max_netname = connections[reference].netname.clone();
    let name = constraint.name(run.engine);
    for (index, ent) in connections.iter().enumerate() {
        let actual = ent.measure(constraint);
        let skew = ki_round(actual - max_length);
        let (bound, kind, limit) = if value.has_max() && skew.abs() > value.max() {
            (MeasuredBound::Max, "max", value.max())
        } else if value.has_min() && index != reference && skew.abs() < value.min() {
            (MeasuredBound::Min, "min", value.min())
        } else {
            continue;
        };
        let detail = format!(
            "({name} {kind} skew {}; actual {}; target net length {} (from {max_netname}); actual {})",
            run.message_text_of(f64::from(limit), data_type(constraint)),
            run.message_text_of(f64::from(skew), data_type(constraint)),
            run.message_text_of(max_length, data_type(constraint)),
            run.message_text_of(actual, data_type(constraint))
        );
        let last = *ent.items.last().expect("a connection has items");
        report(run, DrcCode::SkewOutOfRange, constraint, ent, &[last], bound, Ok(detail));
    }
}

fn check_skews(run: &mut DrcRun, constraint: &Constraint, connections: &[Connection]) {
    if constraint.options >> ConstraintOption::SkewWithinDiffPairs as u8 & 1 == 0 {
        check_skews_impl(run, constraint, connections);
        return;
    }
    let pcb = run.board.board;
    let mut netcode_map: BTreeMap<i32, Connection> = BTreeMap::new();
    for ent in connections {
        netcode_map.insert(ent.netcode, ent.clone());
    }
    let mut erased = BTreeSet::new();
    let mut matched_diff_pairs = Vec::new();
    for (&netcode, connection) in &netcode_map {
        if erased.contains(&netcode) {
            continue;
        }
        let (polarity, coupled_name, _) = match_dp_suffix(pcb.net_name(netcode));
        if polarity == 0 {
            continue;
        }
        let Some(matched) = pcb.nets.iter().position(|name| *name == coupled_name) else { continue };
        let matched = matched as i32;
        if let Some(other) = netcode_map.get(&matched).filter(|_| !erased.contains(&matched)) {
            matched_diff_pairs.push(vec![connection.clone(), other.clone()]);
            erased.insert(matched);
        }
    }
    for pair in matched_diff_pairs {
        check_skews_impl(run, constraint, &pair);
    }
}

fn check_via_counts(run: &mut DrcRun, constraint: &Constraint, connections: &[Connection]) {
    let value = constraint.value;
    let name = constraint.name(run.engine);
    for ent in connections {
        let (bound, message) = if value.has_max() && ent.via_count > value.max() {
            (MeasuredBound::Max, format!("Too many vias on a connection ({name} max count {}; actual {})", value.max(), ent.via_count))
        } else if value.has_min() && ent.via_count < value.min() {
            (MeasuredBound::Min, format!("Too few vias on a connection ({name} min count {}; actual {})", value.min(), ent.via_count))
        } else {
            continue;
        };
        let last = *ent.items.last().expect("a connection has items");
        report(run, DrcCode::ViaCountOutOfRange, constraint, ent, &[last], bound, Err(message));
    }
}

pub(crate) fn connection(board: &ExprBoard, calc: &LengthDelayCalculation, tuning_items: &TuningBoardItems, netcode: i32, mut net_items: Vec<ItemId>) -> Connection {
    let pcb = board.board;
    let optimisations = PathOptimisations { optimise_vias: true, merge_tracks: true, optimise_traces_in_pads: true, infer_via_in_pad: false };
    net_items.sort_by_key(file_order);
    let effective = board.effective_net_class(net_items[0]);
    let net_class = ProjectNetClass {
        name: effective.name(),
        tuning_profile: effective.has_tuning_profile().then(|| effective.tuning_profile.clone()),
        ..ProjectNetClass::default()
    };
    let mut length_items: Vec<_> = net_items
        .iter()
        .filter_map(|&item| cn_item(item))
        .map(|item| length_calculation_item(pcb, tuning_items, board.connectivity, item, Some(&net_class)))
        .filter(|item| item.type_() != ItemType::Unknown)
        .collect();
    let details = calc.calculate_length_details(
        &mut length_items,
        optimisations,
        None,
        None,
        LengthDelayLayerOpt::NoLayerDetail,
        LengthDelayDomainOpt::WithDelayDetail,
    );
    let total = details.track_length as f64 + f64::from(details.via_length) + f64::from(details.pad_to_die_length);
    let total_delay = details.track_delay as f64 + details.via_delay as f64 + details.pad_to_die_delay as f64;
    Connection { netcode, netname: pcb.net_name(netcode).to_string(), items: net_items, via_count: details.num_vias, total, total_delay }
}

const TYPES: [DrcConstraintType; 5] = [
    DrcConstraintType::Length,
    DrcConstraintType::Skew,
    DrcConstraintType::ViaCount,
    DrcConstraintType::ReturnPath,
    DrcConstraintType::StubLength,
];

pub(crate) fn matched_rules(engine: &DrcEngine, board: &ExprBoard, item: ItemId) -> Vec<usize> {
    TYPES.into_iter()
        .filter(|&ty| engine.has_rules_for_constraint_type(ty))
        .map(|ty| engine.eval_rules(board, ty, Some(item), None, item.layer(board.board)))
        .filter(|constraint| !constraint.is_null())
        .filter_map(|constraint| constraint.parent_rule)
        .collect()
}

pub fn run(run: &mut DrcRun) -> bool {
    let pcb = run.board.board;
    let copper = Lset::all_cu_mask(pcb.copper_layer_count);
    let mut item_sets: BTreeMap<usize, BTreeSet<ItemId>> = BTreeMap::new();
    if TYPES.into_iter().all(|ty| !run.engine.has_rules_for_constraint_type(ty)) {
        return run.report_progress(0, 0);
    }
    run.board.rebuild_from_to_cache();
    let mut items = Vec::new();
    run.for_each_geometry_item(&[PCB_TRACE_T, PCB_ARC_T, PCB_VIA_T, PCB_PAD_T], copper, |item| {
        items.push(item);
        true
    });
    let shared = &*run;
    let item_rules: Vec<Vec<usize>> = items.par_iter().map(|&item| matched_rules(shared.engine, shared.board, item)).collect();
    for (index, (&item, rules)) in items.iter().zip(item_rules).enumerate() {
        if !run.report_progress_every(index, items.len(), 100) {
            return false;
        }
        for rule in rules {
            item_sets.entry(rule).or_default().insert(item);
        }
    }
    let tuning_items = length_records(run.board, item_sets.values().flatten());
    let calc = &run.state.length_calculation;
    let mut matches: BTreeMap<usize, Vec<Connection>> = BTreeMap::new();
    for (&rule, rule_items) in &item_sets {
        let mut net_map: BTreeMap<i32, Vec<ItemId>> = BTreeMap::new();
        for &item in rule_items {
            net_map.entry(item.net(pcb).unwrap_or(0)).or_default().push(item);
        }
        for (netcode, net_items) in net_map {
            matches.entry(rule).or_default().push(connection(run.board, calc, &tuning_items, netcode, net_items));
        }
    }
    let rule_count = matches.len();
    for (index, (rule, mut connections)) in matches.into_iter().enumerate() {
        if !run.report_progress_every(index, rule_count, 100) {
            return false;
        }
        connections.sort_by(|a, b| a.netname.cmp(&b.netname));
        let checks: [(DrcConstraintType, fn(&mut DrcRun, &Constraint, &[Connection])); 5] = [
            (DrcConstraintType::Length, check_lengths),
            (DrcConstraintType::Skew, check_skews),
            (DrcConstraintType::ViaCount, check_via_counts),
            (DrcConstraintType::ReturnPath, chain::check_return_path),
            (DrcConstraintType::StubLength, chain::check_stub_lengths),
        ];
        for (ty, check) in checks {
            if let Some(constraint) = find_constraint(run, rule, ty) {
                if constraint.severity(run.engine) != Severity::Ignore {
                    check(run, &constraint, &connections);
                }
            }
        }
    }
    true
}
