// Port of KiCad 10.0.8 pcbnew/zone_utils.cpp (AutoAssignZonePriorities, findOverlappingPairs, computeConstraint,
// assignPrioritiesFromGraph).

use crate::geom::V2;
use crate::geom::shape::ShapeRef;
use crate::geom::shape_poly_set::ShapePolySet;

use super::board::Board;
use super::drc::geometry::zone_outline_poly_set;
use super::layer::Lset;
use super::track::BoardTrack;
use super::zone::Zone;

struct ZoneOverlapPair {
    zone_a: usize,
    zone_b: usize,
    shared_layers: Lset,
}

#[derive(Clone, Copy)]
struct ZonePriorityEdge {
    higher: usize,
    lower: usize,
    count_diff: i32,
    from_area: bool,
}

const SIMILARITY_THRESHOLD: f64 = 0.20;

fn eligible(zone: &Zone) -> bool {
    !zone.is_rule_area && !zone.is_teardrop_area() && zone.is_on_copper_layer()
}

fn find_overlapping_pairs(board: &Board, outlines: &[ShapePolySet]) -> Vec<ZoneOverlapPair> {
    let zones = &board.zones;
    let mut pairs = Vec::new();
    for i in 0..zones.len() {
        if !eligible(&zones[i]) {
            continue;
        }
        let bbox_a = outlines[i].bbox(0);
        for j in i + 1..zones.len() {
            if !eligible(&zones[j]) {
                continue;
            }
            let shared = zones[i].layers.and(zones[j].layers).and(Lset::all_cu());
            if !shared.any() || !outlines[j].bbox(0).intersects(&bbox_a) {
                continue;
            }
            let (a, b) = (&outlines[i], &outlines[j]);
            let first_vertex = |set: &ShapePolySet| set.cvertex_global(0).expect("a set with vertices has a first one");
            let overlaps = a.collide_shape(ShapeRef::PolySet(b), 0, None, None)
                || (b.total_vertices() > 0 && a.contains(first_vertex(b), -1, 0, false))
                || (a.total_vertices() > 0 && b.contains(first_vertex(a), -1, 0, false));
            if overlaps {
                pairs.push(ZoneOverlapPair { zone_a: i, zone_b: j, shared_layers: shared });
            }
        }
    }
    pairs
}

fn by_area(pair: &ZoneOverlapPair, outlines: &[ShapePolySet], count_diff: i32) -> Option<ZonePriorityEdge> {
    let (area_a, area_b) = (outlines[pair.zone_a].area(), outlines[pair.zone_b].area());
    if area_a == area_b {
        return None;
    }
    let (higher, lower) = if area_a < area_b { (pair.zone_a, pair.zone_b) } else { (pair.zone_b, pair.zone_a) };
    Some(ZonePriorityEdge { higher, lower, count_diff, from_area: true })
}

fn compute_constraint(pair: &ZoneOverlapPair, board: &Board, outlines: &[ShapePolySet]) -> Option<ZonePriorityEdge> {
    let mut poly_a = outlines[pair.zone_a].clone();
    let mut poly_b = outlines[pair.zone_b].clone();
    poly_a.clear_arcs();
    poly_b.clear_arcs();
    let mut intersection = ShapePolySet::new();
    intersection.boolean_intersection_from(&poly_a, &poly_b);
    if intersection.is_empty() {
        return None;
    }
    let net_code_a = board.zones[pair.zone_a].net;
    let net_code_b = board.zones[pair.zone_b].net;
    if net_code_a == net_code_b {
        return by_area(pair, outlines, 0);
    }
    let (mut count_a, mut count_b) = (0i32, 0i32);
    let mut count_if_in_overlap = |pos: V2, net_code: i32| {
        if intersection.contains(pos, -1, 0, false) {
            if net_code == net_code_a {
                count_a += 1;
            } else if net_code == net_code_b {
                count_b += 1;
            }
        }
    };
    let shared = pair.shared_layers.seq();
    for footprint in &board.footprints {
        for pad in &footprint.pads {
            if shared.iter().any(|&layer| pad.is_on_layer(layer)) {
                count_if_in_overlap(pad.pos, pad.net);
            }
        }
    }
    for track in &board.tracks {
        if let BoardTrack::Via(via) = track
            && shared.iter().any(|&layer| via.is_on_layer(layer, board))
        {
            count_if_in_overlap(via.pos, via.net);
        }
    }
    if count_a == 0 && count_b == 0 {
        return by_area(pair, outlines, 0);
    }
    let max_count = count_a.max(count_b);
    let diff = (count_a - count_b).abs();
    let ratio = f64::from(diff) / f64::from(max_count);
    if ratio < SIMILARITY_THRESHOLD {
        return by_area(pair, outlines, diff);
    }
    let (higher, lower) = if count_a > count_b { (pair.zone_a, pair.zone_b) } else { (pair.zone_b, pair.zone_a) };
    Some(ZonePriorityEdge { higher, lower, count_diff: diff, from_area: false })
}

fn assign_priorities_from_graph(board: &mut Board, edges: &[ZonePriorityEdge], all_zones: &[usize]) {
    let priority = |board: &Board, zone: usize| board.zones[zone].priority;
    let mut sorted_edges = edges.to_vec();
    sorted_edges.sort_by(|a, b| b.from_area.cmp(&a.from_area).then(a.count_diff.cmp(&b.count_diff)));
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); board.zones.len()];
    let mut in_degree = vec![0; board.zones.len()];
    for edge in &sorted_edges {
        adj[edge.higher].push(edge.lower);
        in_degree[edge.lower] += 1;
    }
    let mut queue: Vec<usize> = all_zones.iter().copied().filter(|&zone| in_degree[zone] == 0).collect();
    queue.sort_by_key(|&zone| priority(board, zone));
    let mut topo_order = Vec::with_capacity(all_zones.len());
    while !queue.is_empty() {
        let current = queue.remove(0);
        topo_order.push(current);
        adj[current].sort_by_key(|&zone| priority(board, zone));
        for &neighbor in &adj[current] {
            in_degree[neighbor] -= 1;
            if in_degree[neighbor] == 0 {
                queue.push(neighbor);
            }
        }
        queue.sort_by_key(|&zone| priority(board, zone));
    }
    if topo_order.len() < all_zones.len() {
        let mut remaining: Vec<usize> = all_zones.iter().copied().filter(|zone| !topo_order.contains(zone)).collect();
        remaining.sort_by_key(|&zone| priority(board, zone));
        topo_order.extend(remaining);
    }
    let count = topo_order.len();
    for (i, zone) in topo_order.into_iter().enumerate() {
        board.zones[zone].priority = (count - 1 - i) as u32;
    }
}

pub fn auto_assign_zone_priorities(board: &mut Board) -> bool {
    let eligible_zones: Vec<usize> = (0..board.zones.len()).filter(|&zone| eligible(&board.zones[zone])).collect();
    if eligible_zones.len() < 2 {
        return false;
    }
    let original_priorities: Vec<u32> = board.zones.iter().map(|zone| zone.priority).collect();
    let outlines: Vec<ShapePolySet> = board.zones.iter().map(|zone| zone_outline_poly_set(zone)).collect();
    let pairs = find_overlapping_pairs(board, &outlines);
    if pairs.is_empty() {
        return false;
    }
    let edges: Vec<ZonePriorityEdge> = pairs.iter().filter_map(|pair| compute_constraint(pair, board, &outlines)).collect();
    if edges.is_empty() {
        return false;
    }
    assign_priorities_from_graph(board, &edges, &eligible_zones);
    eligible_zones.iter().any(|&zone| board.zones[zone].priority != original_priorities[zone])
}
