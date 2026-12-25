// Port of KiCad 10.0.8 pcbnew/drc/drc_test_provider_diff_pair_coupling.cpp.

use std::cell::OnceCell;
use std::collections::{BTreeSet, HashMap};

use rayon::prelude::*;

use crate::geom::box2::Box2I;
use crate::geom::eda_angle::EdaAngle;
use crate::geom::seg::Seg;
use crate::geom::shape::ShapeRef;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_segment::ShapeSegment;
use crate::geom::trigo::calc_arc_center;
use crate::geom::util::{ki_round, rescale_l};
use crate::geom::vector2d::{V2, V2L};
use crate::libeval::drc_rule::{DrcConstraintType, MinOptMax, Severity};
use crate::pcb::track::Track;
use crate::properties::ItemRef;

use super::super::expr::ExprBoard;
use super::super::expr::item::ItemId;
use super::super::item::{PCB_ARC_T, PCB_TRACE_T, PCB_VIA_T};
use super::super::layer::{Lset, PcbLayerId};
use super::code::DrcCode;
use super::describe::{item_position, track_length};
use super::engine::DrcEngine;
use super::eval::is_net_a_diff_pair;
use super::provider::{DrcRun, for_each_geometry_item};

const MIN_PARALLEL_ANGLE: f64 = 0.001;

fn common_parallel_projection(p: Seg, n: Seg) -> Option<(Seg, Seg)> {
    let n_proj_p = Seg::new(p.line_project(n.a), p.line_project(n.b));
    let (mut t_a, mut t_b) = (0, p.tcoef(p.b));
    let (mut tproj_a, mut tproj_b) = (p.tcoef(n_proj_p.a), p.tcoef(n_proj_p.b));
    if t_b < t_a {
        std::mem::swap(&mut t_b, &mut t_a);
    }
    if tproj_b < tproj_a {
        std::mem::swap(&mut tproj_b, &mut tproj_a);
    }
    if t_b <= tproj_a || t_a >= tproj_b {
        return None;
    }
    let mut tv = [0, p.tcoef(p.b), p.tcoef(n_proj_p.a), p.tcoef(n_proj_p.b)];
    tv.sort();
    let p_len_sq = p.squared_length();
    let dp = p.b - p.a;
    let at = |t: i64| {
        V2::new(
            (i64::from(p.a.x) + rescale_l(i64::from(dp.x), t, p_len_sq)) as i32,
            (i64::from(p.a.y) + rescale_l(i64::from(dp.y), t, p_len_sq)) as i32,
        )
    };
    let p_clip = Seg::new(at(tv[1]), at(tv[2]));
    let n_clip = Seg::new(n.line_project(p_clip.a), n.line_project(p_clip.b));
    Some((p_clip, n_clip))
}

fn arc_radius(track: &Track) -> f64 {
    let center = arc_center(track);
    center.distance(track.start).min(f64::from(i32::MAX) / 2.0)
}

fn arc_center(track: &Track) -> V2 {
    calc_arc_center(track.start, track.mid.expect("an arc has a mid point"), track.end)
}

fn arc_is_ccw(track: &Track) -> bool {
    let start = V2L::from(track.start);
    let start_end = V2L::from(track.end) - start;
    let start_mid = V2L::from(track.mid.expect("an arc has a mid point")) - start;
    start_end.cross(start_mid) < 0
}

fn common_parallel_projection_arc(p: &Track, n: &Track) -> Option<(ShapeArc, ShapeArc)> {
    let (p_center, n_center) = (arc_center(p), arc_center(n));
    let (p_radius, n_radius) = (arc_radius(p), arc_radius(n));
    let (p_is_ccw, n_is_ccw) = (arc_is_ccw(p), arc_is_ccw(n));
    let radius_diff_ratio = (p_radius - n_radius).abs() / p_radius.max(n_radius);
    let center_distance = f64::from((p_center - n_center).euclidean_norm());
    if radius_diff_ratio > 0.5 || center_distance > p_radius.max(n_radius) * 0.5 {
        return None;
    }
    let ordered = |track: &Track, ccw: bool| if ccw { (track.start, track.end) } else { (track.end, track.start) };
    let (p_start, p_end) = ordered(p, p_is_ccw);
    let (n_start, n_end) = ordered(n, n_is_ccw);
    let mut p_arc = ShapeArc::new(p_start, p.mid.expect("an arc has a mid point"), p_end, 0);
    let mut n_arc = ShapeArc::new(n_start, n.mid.expect("an arc has a mid point"), n_end, 0);
    let p_start_angle = p_arc.start_angle();
    p_arc.rotate(p_start_angle, p_center);
    n_arc.rotate(p_start_angle, n_center);
    let p_end_angle = p_arc.end_angle();
    let n_start_angle = n_arc.start_angle();
    let n_end_angle = n_arc.end_angle();
    let zero = EdaAngle::degrees(0.0);
    if n_start_angle >= p_end_angle || n_end_angle <= zero {
        return None;
    }
    let mut clip_start_angle = if zero > n_start_angle { zero } else { n_start_angle };
    let mut clip_end_angle = if n_end_angle < p_end_angle { n_end_angle } else { p_end_angle };
    let clip_total_angle = clip_end_angle - clip_start_angle;
    clip_start_angle += p_start_angle;
    clip_end_angle += p_start_angle;
    clip_start_angle.normalize();
    clip_end_angle.normalize();
    if clip_total_angle <= EdaAngle::degrees(MIN_PARALLEL_ANGLE) {
        return None;
    }
    let clip = |center: V2, radius: f64, ccw: bool| {
        let angle = if ccw { clip_start_angle } else { clip_end_angle };
        let point = center + V2::new(ki_round(radius * angle.cos()), ki_round(radius * angle.sin()));
        ShapeArc::from_center(center, point, if ccw { clip_total_angle } else { -clip_total_angle }, 0)
    };
    let p_clip = clip(p_center, p_radius, p_is_ccw);
    let n_clip = clip(n_center, n_radius, n_is_ccw);
    if p_clip.length() < 1.0 || n_clip.length() < 1.0 {
        return None;
    }
    Some((p_clip, n_clip))
}

#[derive(Clone)]
struct DiffPairKey {
    net_p: i32,
    net_n: i32,
    gap_rule_name: String,
    uncoupled_rule_name: String,
    gap_constraint: Option<MinOptMax<i32>>,
    gap_rule: Option<usize>,
    uncoupled_constraint: Option<MinOptMax<i32>>,
    uncoupled_rule: Option<usize>,
}

fn key_less(a: &DiffPairKey, b: &DiffPairKey) -> bool {
    if a.net_p != b.net_p {
        return a.net_p < b.net_p;
    }
    if a.net_n != b.net_n {
        return a.net_n < b.net_n;
    }
    if a.gap_rule_name.is_empty() {
        return a.gap_rule_name < b.gap_rule_name;
    }
    a.uncoupled_rule_name < b.uncoupled_rule_name
}

struct CoupledSegments {
    coupled_n: Seg,
    coupled_p: Seg,
    is_arc: bool,
    coupled_arc_n: Option<ShapeArc>,
    parent_n: u32,
    parent_p: u32,
    computed_gap: i64,
    coupling_fail_min: bool,
    coupling_fail_max: bool,
}

#[derive(Default)]
struct DiffPairItems {
    items_p: BTreeSet<u32>,
    items_n: BTreeSet<u32>,
    coupled: Vec<CoupledSegments>,
}

fn is_in_tuning_pattern(run: &DrcRun, index: u32) -> bool {
    matches!(ItemId::Track(index).parent_group(run.board.board), Some(ItemId::Generator(_)))
}

fn track_of<'b>(run: &DrcRun<'b>, index: u32) -> Option<&'b Track> {
    match ItemId::Track(index).view(run.board.board) {
        ItemRef::Track(track) => Some(track),
        _ => None,
    }
}

fn of_kind<'b>(run: &DrcRun<'b>, items: &BTreeSet<u32>, want_arc: bool) -> Vec<(u32, &'b Track)> {
    items
        .iter()
        .filter_map(|&index| track_of(run, index).map(|t| (index, t)))
        .filter(|(index, t)| t.mid.is_some() == want_arc && !is_in_tuning_pattern(run, *index))
        .collect()
}

fn extract_diff_pair_coupled_items(run: &DrcRun, dp: &mut DiffPairItems) {
    let pcb = run.board.board;
    let max_error = run.board.design.max_error;
    let tree = run.caches.copper_item_tree(run.board);
    let pad_exits = |item: ItemId, track: &Track| match item.view(pcb) {
        ItemRef::Pad(pad) => pad.hit_test(track.start, 0, max_error) ^ pad.hit_test(track.end, 0, max_error),
        _ => false,
    };
    let segments_n = of_kind(run, &dp.items_n, false);
    for (ip, sp) in of_kind(run, &dp.items_p, false) {
        let mut coupled_vec = Vec::new();
        for &(in_, sn) in &segments_n {
            if sn.layer != sp.layer {
                continue;
            }
            let ssp = Seg::new(sp.start, sp.end);
            let ssn = Seg::new(sn.start, sn.end);
            if ssp.squared_length() > 2 && ssn.squared_length() > 2 && ssp.intersect(&ssn, false, true).is_none() {
                if let Some((coupled_p, coupled_n)) = common_parallel_projection(ssp, ssn) {
                    let (nearest_p, nearest_n, dist2) = coupled_p.nearest_points(&coupled_n);
                    let computed_gap = (dist2 as f64).sqrt() as i64 - i64::from((sp.width + sn.width) / 2);
                    coupled_vec.push((
                        CoupledSegments {
                            coupled_n,
                            coupled_p,
                            is_arc: false,
                            coupled_arc_n: None,
                            parent_n: in_,
                            parent_p: ip,
                            computed_gap,
                            coupling_fail_min: false,
                            coupling_fail_max: false,
                        },
                        nearest_n,
                        nearest_p,
                    ));
                }
            }
        }
        for (coupled, nearest_n, nearest_p) in coupled_vec {
            let (parent_n, parent_p) = (track_of(run, coupled.parent_n).unwrap(), track_of(run, coupled.parent_p).unwrap());
            let exclude_self = |item: ItemId| {
                if item == ItemId::Track(coupled.parent_n) || item == ItemId::Track(coupled.parent_p) {
                    return false;
                }
                let points = [coupled.coupled_n.a, coupled.coupled_n.b, coupled.coupled_p.a, coupled.coupled_p.b];
                match item.view(pcb) {
                    ItemRef::Track(t) => !points.iter().any(|&p| t.hit_test(p, 0)),
                    ItemRef::Via(v) => !points.iter().any(|&p| v.hit_test(p, 0)),
                    ItemRef::Pad(_) => !(pad_exits(item, parent_p) || pad_exits(item, parent_n)),
                    _ => true,
                }
            };
            let check_seg = ShapeSegment::new(nearest_n, nearest_p, 0);
            if !tree.check_colliding(ShapeRef::Segment(&check_seg), sp.layer, 0, Some(&exclude_self)) {
                dp.coupled.push(coupled);
            }
        }
    }
    let arcs_n = of_kind(run, &dp.items_n, true);
    for (ip, sp) in of_kind(run, &dp.items_p, true) {
        let mut coupled_vec = Vec::new();
        for &(in_, sn) in &arcs_n {
            if sn.layer != sp.layer {
                continue;
            }
            let sq_width = i64::from(sp.width) * i64::from(sp.width);
            if track_length(sp) > 2.0 && track_length(sn) > 2.0 && arc_center(sp).squared_distance(arc_center(sn)) < sq_width {
                if let Some((coupled_arc_p, coupled_arc_n)) = common_parallel_projection_arc(sp, sn) {
                    let (_, _, dist2) = coupled_arc_p.nearest_points_arc(&coupled_arc_n);
                    let computed_gap = (dist2 as f64).sqrt() as i64 - i64::from((sp.width + sn.width) / 2);
                    let mids = (coupled_arc_n.arc_mid(), coupled_arc_p.arc_mid());
                    coupled_vec.push((
                        CoupledSegments {
                            coupled_n: Seg::new(V2::ZERO, V2::ZERO),
                            coupled_p: Seg::new(V2::ZERO, V2::ZERO),
                            is_arc: true,
                            coupled_arc_n: Some(coupled_arc_n),
                            parent_n: in_,
                            parent_p: ip,
                            computed_gap,
                            coupling_fail_min: false,
                            coupling_fail_max: false,
                        },
                        mids,
                    ));
                }
            }
        }
        for (coupled, (mid_n, mid_p)) in coupled_vec {
            let (parent_n, parent_p) = (track_of(run, coupled.parent_n).unwrap(), track_of(run, coupled.parent_p).unwrap());
            let exclude_self = |item: ItemId| {
                if item == ItemId::Track(coupled.parent_n) || item == ItemId::Track(coupled.parent_p) {
                    return false;
                }
                match item.view(pcb) {
                    ItemRef::Track(t) => t.net != parent_n.net && t.net != parent_p.net,
                    ItemRef::Via(v) => v.net != parent_n.net && v.net != parent_p.net,
                    ItemRef::Pad(_) => !(pad_exits(item, parent_p) || pad_exits(item, parent_n)),
                    _ => true,
                }
            };
            let check_arc_mid = ShapeSegment::new(mid_n, mid_p, 0);
            if !tree.check_colliding(ShapeRef::Segment(&check_arc_mid), sp.layer, 0, Some(&exclude_self)) {
                dp.coupled.push(coupled);
            }
        }
    }
}

pub(super) fn diff_pair_boxes(board: &ExprBoard) -> HashMap<i32, Box2I> {
    let pcb = board.board;
    let mut pairs: HashMap<i32, bool> = HashMap::new();
    let mut boxes: HashMap<i32, Box2I> = HashMap::new();
    for_each_geometry_item(board, &[PCB_TRACE_T, PCB_VIA_T, PCB_ARC_T], Lset::all_cu_mask(pcb.copper_layer_count), &mut |item| {
        if let Some(net) = item.net(pcb).filter(|&net| *pairs.entry(net).or_insert_with(|| is_net_a_diff_pair(board, net).is_some())) {
            let bbox = board.bounding_box(item);
            boxes.entry(net).and_modify(|reach| {
                reach.merge(&bbox);
            }).or_insert(bbox);
        }
        true
    });
    boxes
}

pub(super) fn pair_reach(boxes: &HashMap<i32, Box2I>, (net_p, net_n): (i32, i32)) -> Option<Box2I> {
    let mut reach = [net_p, net_n].into_iter().filter_map(|net| boxes.get(&net).copied());
    let first = reach.next()?;
    Some(reach.fold(first, |mut union, bbox| *union.merge(&bbox)))
}

fn pair_examined(engine: &DrcEngine, board: &ExprBoard, boxes: &OnceCell<HashMap<i32, Box2I>>, pair: (i32, i32)) -> bool {
    engine.examines_net(pair.0) || engine.examines_net(pair.1) || pair_reach(boxes.get_or_init(|| diff_pair_boxes(board)), pair).is_some_and(|reach| engine.examines_near(|| reach))
}

fn layer_of(run: &DrcRun, index: u32) -> PcbLayerId {
    ItemId::Track(index).layer(run.board.board)
}

pub fn run(run: &mut DrcRun) -> bool {
    let pcb = run.board.board;
    let epsilon = i64::from(run.board.drc_epsilon());
    let copper = Lset::all_cu_mask(pcb.copper_layer_count);
    let mut dp_rule_matches: Vec<(DiffPairKey, DiffPairItems)> = Vec::new();
    if [DrcConstraintType::DiffPairGap, DrcConstraintType::MaxUncoupled].into_iter().all(|ty| !run.engine.has_rules_for_constraint_type(ty)) {
        return true;
    }
    run.board.rebuild_from_to_cache();
    let mut items = Vec::new();
    run.for_each_geometry_item(&[PCB_TRACE_T, PCB_VIA_T, PCB_ARC_T], copper, |item| {
        items.push(item);
        true
    });
    let mut pairs: HashMap<i32, Option<(i32, i32)>> = HashMap::new();
    let (boxes, mut examined) = (OnceCell::new(), HashMap::new());
    for item in items {
        let ItemId::Track(index) = item else { continue };
        let Some(ref_net) = item.net(pcb) else { continue };
        let Some((net_p, net_n)) = *pairs.entry(ref_net).or_insert_with(|| is_net_a_diff_pair(run.board, ref_net)) else { continue };
        if !*examined.entry((net_p, net_n)).or_insert_with(|| pair_examined(run.engine, run.board, &boxes, (net_p, net_n))) {
            continue;
        }
        let mut key = DiffPairKey {
            net_p,
            net_n,
            gap_rule_name: String::new(),
            uncoupled_rule_name: String::new(),
            gap_constraint: None,
            gap_rule: None,
            uncoupled_constraint: None,
            uncoupled_rule: None,
        };
        for ty in [DrcConstraintType::DiffPairGap, DrcConstraintType::MaxUncoupled] {
            let constraint = run.engine.eval_rules(run.board, ty, Some(item), None, item.layer(pcb));
            if constraint.is_null() || constraint.severity(run.engine) == Severity::Ignore {
                continue;
            }
            let rule_name = match constraint.parent_rule {
                Some(rule) => run.engine.rules[rule].name.clone(),
                None => constraint.name(run.engine),
            };
            if ty == DrcConstraintType::DiffPairGap {
                key.gap_constraint = Some(constraint.value);
                key.gap_rule = constraint.parent_rule;
                key.gap_rule_name = rule_name;
            } else {
                key.uncoupled_constraint = Some(constraint.value);
                key.uncoupled_rule = constraint.parent_rule;
                key.uncoupled_rule_name = rule_name;
            }
            let at = dp_rule_matches.partition_point(|(k, _)| key_less(k, &key));
            if at == dp_rule_matches.len() || key_less(&key, &dp_rule_matches[at].0) {
                dp_rule_matches.insert(at, (key.clone(), DiffPairItems::default()));
            }
            let entry = &mut dp_rule_matches[at].1;
            if ref_net == key.net_n {
                entry.items_n.insert(index);
            } else {
                entry.items_p.insert(index);
            }
        }
    }
    let shared = &*run;
    dp_rule_matches.par_iter_mut().for_each(|(_, item_set)| extract_diff_pair_coupled_items(shared, item_set));
    for (key, item_set) in &mut dp_rule_matches {
        let mut total_coupled = 0i32;
        let mut all_items = BTreeSet::new();
        let mut total_length = |indices: &BTreeSet<u32>| {
            let mut total = 0i32;
            for &index in indices {
                if is_in_tuning_pattern(run, index) || !all_items.insert(index) {
                    continue;
                }
                let length = track_of(run, index).map_or(0.0, track_length);
                total = (f64::from(total) + length) as i32;
            }
            total
        };
        let total_length_n = total_length(&item_set.items_n);
        let total_length_p = total_length(&item_set.items_p);
        for dp in &mut item_set.coupled {
            let length = match &dp.coupled_arc_n {
                Some(arc) if dp.is_arc => arc.length() as i32,
                _ => dp.coupled_n.length(),
            };
            if let Some(gap) = key.gap_constraint {
                if gap.has_min() && gap.min() >= 0 && dp.computed_gap < i64::from(gap.min()) - epsilon {
                    dp.coupling_fail_min = true;
                }
                if gap.has_max() && gap.max() >= 0 && dp.computed_gap > i64::from(gap.max()) + epsilon {
                    dp.coupling_fail_max = true;
                }
            }
            if !dp.coupling_fail_min && !dp.coupling_fail_max {
                total_coupled = total_coupled.wrapping_add(length);
            }
        }
        let total_len = total_length_n.max(total_length_p);
        let total_uncoupled = total_len.wrapping_sub(total_coupled);
        let mut uncoupled_violation = false;
        if let Some(value) = key.uncoupled_constraint.filter(|_| !item_set.items_p.is_empty() || !item_set.items_n.is_empty()) {
            if value.has_max() && value.max() >= 0 && total_uncoupled > value.max() {
                let detail = run.format_msg("(%s maximum uncoupled length %s; actual %s)", &key.uncoupled_rule_name, f64::from(value.max()), f64::from(total_uncoupled));
                let mut order: Vec<u32> = Vec::new();
                let (mut p_it, mut n_it) = (item_set.items_p.iter(), item_set.items_n.iter());
                let mut anchor = None;
                if let Some(&p) = p_it.next() {
                    anchor = Some(p);
                    order.push(p);
                }
                if let Some(&n) = n_it.next() {
                    anchor = Some(n);
                    order.push(n);
                }
                order.extend(p_it.copied());
                order.extend(n_it.copied());
                let anchor = ItemId::Track(anchor.expect("an uncoupled pair has items"));
                let items: Vec<ItemId> = order.into_iter().map(ItemId::Track).collect();
                let mut violation = run.item(DrcCode::DiffPairUncoupledLengthTooLong, &items, item_position(run.board, anchor), anchor.layer(pcb));
                violation.set_error_detail(&detail);
                violation.rule = key.uncoupled_rule.map(|rule| run.rule_of(rule));
                run.report_violation(violation);
                uncoupled_violation = true;
            }
        }
        if key.gap_constraint.is_some() && (uncoupled_violation || key.uncoupled_constraint.is_none()) {
            for dp in &mut item_set.coupled {
                if !dp.coupling_fail_min && !dp.coupling_fail_max {
                    continue;
                }
                let (parent_p, parent_n) = (ItemId::Track(dp.parent_p), ItemId::Track(dp.parent_n));
                let constraint = run.engine.eval_rules(run.board, DrcConstraintType::DiffPairGap, Some(parent_p), Some(parent_n), layer_of(run, dp.parent_p));
                let value = constraint.value;
                if !value.has_min() || value.min() < 0 || dp.computed_gap >= i64::from(value.min()) {
                    dp.coupling_fail_min = false;
                }
                if !value.has_max() || value.max() < 0 || dp.computed_gap <= i64::from(value.max()) {
                    dp.coupling_fail_max = false;
                }
                let detail = if dp.coupling_fail_min {
                    run.format_msg("(%s minimum gap %s; actual %s)", &key.gap_rule_name, f64::from(value.min()), dp.computed_gap as f64)
                } else if dp.coupling_fail_max {
                    run.format_msg("(%s maximum gap %s; actual %s)", &key.gap_rule_name, f64::from(value.max()), dp.computed_gap as f64)
                } else {
                    continue;
                };
                let n_track = track_of(run, dp.parent_n).expect("a coupled parent is a track");
                let focus = match n_track.mid {
                    Some(mid) => mid,
                    None => (n_track.start + n_track.end) / 2.0,
                };
                let mut violation = run.item(DrcCode::DiffPairGapOutOfRange, &[parent_p, parent_n], focus, n_track.layer);
                violation.set_error_detail(&detail);
                violation.rule = key.gap_rule.map(|rule| run.rule_of(rule));
                run.report_violation(violation);
            }
        }
    }
    true
}
