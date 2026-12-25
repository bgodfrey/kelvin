// Port of KiCad 10.0.8 pcbnew/drc/drc_test_provider_connection_width.cpp.

use crate::pcb::board::indices;
use std::collections::{BTreeSet, HashMap, HashSet};

use crate::geom::shape::{ErrorLoc, ShapeRef, ARC_HIGH_DEF};
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::vector2d::V2;
use crate::geom::vertex_set::VertexSet;
use crate::libeval::drc_rule::DrcConstraintType;
use crate::properties::ItemRef;

use super::super::expr::item::ItemId;
use super::cache::{CopperRef, Spots};
use super::super::layer::{Lset, PcbLayerId};
use super::code::DrcCode;
use super::geometry::flash_layer;
use super::item_props::zone_of;
use super::provider::DrcRun;

const EXTRA_CLEARANCE: i32 = 500;

struct PolygonTest {
    set: VertexSet,
    limit: i32,
    hits: BTreeSet<(i32, i32)>,
}

impl PolygonTest {
    fn new(limit: i32) -> PolygonTest {
        PolygonTest { set: VertexSet::new(0), limit, hits: BTreeSet::new() }
    }

    fn find_pairs(&mut self, poly: &ShapeLineChain) -> bool {
        self.hits.clear();
        self.set.vertices.clear();
        self.set.bbox = poly.bbox(0);
        self.set.create_list(poly);
        self.set.update_list(0);
        let front = 0;
        let mut p = self.set.next(front);
        let mut all_hits: HashSet<usize> = HashSet::new();
        while p != front {
            if all_hits.is_empty() || !all_hits.contains(&p) {
                if let Some(matched) = self.get_kink(p) {
                    if !all_hits.contains(&matched) && self.hits.insert((self.set.v(p).i, self.set.v(matched).i)) {
                        all_hits.extend([p, matched, self.set.next(p), self.set.prev(p), self.set.next(matched), self.set.prev(matched)]);
                    }
                }
            }
            p = self.set.next(p);
        }
        !self.hits.is_empty()
    }

    fn is_substantial(&self, a: usize, b: usize) -> bool {
        let set = &self.set;
        let limit = f64::from(self.limit);
        let total_pts = set.vertices.len();
        let p0 = set.v(a);
        let walk = |step: &dyn Fn(usize) -> usize| {
            let (mut x_change, mut y_change) = (false, false);
            let mut checked = 0;
            let mut p = step(a);
            while !set.same_point(p, Some(b)) && !set.same_point(p, Some(a)) && checked < total_pts && !(x_change && y_change) {
                let v = set.v(p);
                if (v.x - p0.x).abs() > limit {
                    x_change = true;
                }
                if (v.y - p0.y).abs() > limit {
                    y_change = true;
                }
                p = step(p);
                checked += 1;
            }
            (p, x_change, y_change, checked < total_pts)
        };
        let (p, x_change, y_change, valid) = walk(&|v| set.get_next_outline_vertex(v));
        if !valid {
            return false;
        }
        if !set.same_point(p, Some(a)) && (!x_change || !y_change) {
            return false;
        }
        let (p, x_change, y_change, valid) = walk(&|v| set.get_prev_outline_vertex(v));
        if !valid {
            return false;
        }
        set.same_point(p, Some(a)) || (x_change && y_change)
    }

    fn get_kink(&self, pt: usize) -> Option<usize> {
        let set = &self.set;
        if set.locally_inside(set.prev(pt), set.next(pt)) {
            return None;
        }
        let v = *set.v(pt);
        let limit = f64::from(self.limit);
        let max_z = set.z_order(v.x + limit, v.y + limit);
        let min_z = set.z_order(v.x - limit, v.y - limit);
        let limit2 = i64::from(self.limit) * i64::from(self.limit);
        let mut min_dist = i64::MAX;
        let mut retval = None;
        let mut consider = |p: usize, min_dist: &mut i64| {
            let q = set.v(p);
            let delta_i = (q.i - v.i).abs();
            let (dx, dy) = (q.x - v.x, q.y - v.y);
            let dist2 = (dx * dx + dy * dy) as i64;
            if delta_i > 1
                && dist2 < limit2
                && dist2 < *min_dist
                && dist2 > 0
                && set.locally_inside(p, pt)
                && self.is_substantial(p, pt)
                && self.is_substantial(pt, p)
            {
                *min_dist = dist2;
                retval = Some(p);
            }
        };
        let mut p = v.next_z;
        while let Some(q) = p.filter(|&q| set.v(q).z <= max_z) {
            consider(q, &mut min_dist);
            p = set.v(q).next_z;
        }
        let mut p = v.prev_z;
        while let Some(q) = p.filter(|&q| set.v(q).z >= min_z) {
            consider(q, &mut min_dist);
            p = set.v(q).prev_z;
        }
        retval
    }
}

fn hit_test(run: &DrcRun, item: ItemId, position: V2, accuracy: i32) -> bool {
    match item.view(run.board.board) {
        ItemRef::Pad(pad) => pad.hit_test(position, accuracy, run.board.design.max_error),
        ItemRef::Track(track) => track.hit_test(position, accuracy),
        ItemRef::Via(via) => via.hit_test(position, accuracy),
        ItemRef::PcbShape(shape) => {
            ShapeRef::Compound(&shape.effective_shape(run.board.design.max_error)).collide_point(position, accuracy, None, None)
        }
        _ => false,
    }
}

fn narrow_spots(poly: &ShapePolySet, min_width: i32, epsilon: i32) -> Spots {
    let mut test = PolygonTest::new(min_width - epsilon);
    let mut spots = Vec::new();
    for ii in 0..poly.outline_count() {
        let chain = poly.coutline(ii);
        test.find_pairs(chain);
        spots.extend(test.hits.iter().map(|&(first, second)| (chain.cpoint(first), chain.cpoint(second))));
    }
    spots
}

fn min_checker(run: &mut DrcRun, spots: &[(V2, V2)], layer: PcbLayerId, min_width: i32) {
    if spots.is_empty() {
        return;
    }
    let copper_items = run.caches.copper_item_tree(run.board);
    for &(a, b) in spots {
        let location = (a + b) / 2.0;
        let dist = (a - b).euclidean_norm();
        let mut at: Vec<ItemId> = copper_items.objects_at(location, layer, min_width).into_iter().collect();
        at.sort();
        let mut contributing: Vec<ItemId> = at.into_iter().filter(|&item| hit_test(run, item, location, min_width)).collect();
        for &zone in &run.caches.copper_zones {
            if !zone_of(run.board.board, zone).is_some_and(|z| z.hit_test_filled_area(layer, location, min_width)) {
                continue;
            }
            let Some(query) = run.caches.copper_zone(run.board, zone) else { continue };
            if query.has_object_at(run.board, location, layer, min_width) {
                contributing.push(zone);
            }
        }
        let Some(&item1) = contributing.first() else { continue };
        let item2 = contributing.get(1).copied();
        let constraint = run.engine.eval_rules(run.board, DrcConstraintType::ConnectionWidth, Some(item1), item2, layer);
        if constraint.value.min() != min_width {
            continue;
        }
        let name = constraint.name(run.engine);
        let mut msg = run.format_msg("(%s minimum connection width %s; actual %s)", &name, f64::from(min_width), f64::from(dist));
        msg += &format!(" ({})", run.board.board.layer_name(layer));
        let mut violation = run.item(DrcCode::ConnectionWidth, &contributing, location, layer);
        violation.set_error_detail(&msg);
        violation.rule = run.violating_rule(&constraint);
        violation.path = Some((a, b));
        run.report_violation(violation);
    }
}

pub fn run(run: &mut DrcRun) -> bool {
    if run.is_error_limit_exceeded(DrcCode::ConnectionWidth) {
        return true;
    }
    let pcb = run.board.board;
    let epsilon = 2 * (run.board.drc_epsilon() + run.board.design.max_error + EXTRA_CLEARANCE);
    let distinct_min_widths = run.engine.query_distinct_constraints(DrcConstraintType::ConnectionWidth);
    let mut keys: Vec<(i32, PcbLayerId)> = Vec::new();
    let mut dataset: HashMap<(i32, PcbLayerId), Vec<ItemId>> = HashMap::new();
    let engine = run.engine;
    let mut add = |net: i32, layer: PcbLayerId, item: ItemId| {
        if !engine.examines_net(net) {
            return;
        }
        let items = dataset.entry((net, layer)).or_insert_with(|| {
            keys.push((net, layer));
            Vec::new()
        });
        if !items.contains(&item) {
            items.push(item);
        }
    };
    for layer in Lset::all_cu_mask(pcb.copper_layer_count).seq() {
        for &zone in &run.caches.copper_zones {
            let data = zone_of(pcb, zone).expect("a copper zone item names a zone");
            if !data.is_rule_area && zone.is_on_layer(pcb, layer) {
                add(data.net, layer, zone);
            }
        }
        for index in indices(&pcb.tracks) {
            let item = ItemId::Track(index);
            match item.view(pcb) {
                ItemRef::Via(via) if engine.examines_net(via.net) && flash_layer(run.board, item, layer) => add(via.net, layer, item),
                ItemRef::Track(track) if engine.examines_net(track.net) && item.is_on_layer(pcb, layer) => add(track.net, layer, item),
                _ => {}
            }
        }
        for (f, fp) in (0..).zip(pcb.footprints.iter()) {
            for (p, pad) in (0..).zip(fp.pads.iter()) {
                let item = ItemId::Pad { footprint: f, pad: p };
                if engine.examines_net(pad.net) && flash_layer(run.board, item, layer) {
                    add(pad.net, layer, item);
                }
            }
        }
    }
    let effort = |run: &DrcRun, key: &(i32, PcbLayerId)| -> usize {
        dataset[key].iter().map(|&item| if zone_of(pcb, item).is_some() { run.board.zone_fill(item, key.1).full_point_count().max(0) as usize } else { 4 }).sum()
    };
    let build_effort: usize = keys.iter().map(|key| effort(run, key)).sum();
    let total = build_effort + build_effort.max(1) * distinct_min_widths.len();
    if run.cancelled {
        return false;
    }
    let board = run.board;
    let mut done = 1;
    for key in &keys {
        done += effort(run, key);
        run.report_progress(done, total);
    }
    let mut units = Vec::new();
    for (index, key) in keys.iter().enumerate() {
        let mut widths = Vec::new();
        for &min_width in &distinct_min_widths {
            if min_width - epsilon <= 0 {
                continue;
            }
            done += effort(run, key);
            widths.push((min_width, done));
        }
        if !widths.is_empty() {
            units.push((index, widths));
        }
    }
    run.for_each_unit(&units, |run, (index, widths)| {
        let key = keys[*index];
        let items = &dataset[&key];
        let copper: Vec<CopperRef> = items
            .iter()
            .map(|&item| match (item, item.view(pcb)) {
                (ItemId::Pad { footprint, pad }, _) => CopperRef::Pad(pcb.footprint(footprint), pad as usize),
                (_, ItemRef::Zone(zone)) => CopperRef::Fill(zone.fills.contains_key(&key.1).then(|| board.zone_fill(item, key.1))),
                (ItemId::Track(index), _) => CopperRef::Track(pcb.track(index)),
                _ => unreachable!("a connection width unit holds pads, tracks, vias and zones"),
            })
            .collect();
        let min_widths: Vec<i32> = widths.iter().map(|&(min_width, _)| min_width).collect();
        let spots = run.caches.narrow_spots(key, &copper, board.design.max_error, &min_widths, epsilon, || {
            let mut poly = ShapePolySet::new();
            for &item in items {
                board.transform_shape_to_polygon(item, &mut poly, key.1, 0, ARC_HIGH_DEF, ErrorLoc::Outside);
            }
            poly.fracture(true);
            min_widths.iter().map(|&min_width| narrow_spots(&poly, min_width, epsilon)).collect()
        });
        for (&(min_width, done), spots) in widths.iter().zip(spots.iter()) {
            min_checker(run, spots, key.1, min_width);
            run.report_progress(done, total);
        }
    });
    !run.cancelled
}
