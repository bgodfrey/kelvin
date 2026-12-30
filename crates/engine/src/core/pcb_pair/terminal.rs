use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::connectivity::{ConnectivityData, UnconnectedEdge};
use crate::pcb::drc::geometry::zone_outline_poly_set;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::track::BoardTrack;
use crate::router::pns_kicad_iface::net_handle;
use crate::router::router_tool::RouterTool;

use super::super::CommandError;
use super::super::job::Job;
use super::super::pcb_escape::chip::signal_stack;
use super::super::pcb_escape::laid::{push_track, through_via};
use super::super::pcb_escape::problem::{Rules, apart};
use super::super::pcb_route::RouterInputs;
use super::super::pcb_route_auto::Plan;
use super::super::pcb_route_limits::{CopperIds, ViaBan};
use super::super::pcb_route_spec::Spec;

const ROWS: i32 = 32;

pub(in crate::core) fn complete_branch(
    plan: &Plan,
    board: &Board,
    inputs: &RouterInputs,
    spec: &mut Spec,
    nets: [i32; 2],
    pieces: [&mut Vec<BoardTrack>; 2],
    job: &Job,
) -> Result<bool, CommandError> {
    let first = board.tracks.len();
    let mut trial = board.clone();
    for section in &pieces {
        trial.tracks.extend(section.iter().cloned());
    }
    let graph = ConnectivityData::build(&mut trial);
    let edges = graph.unconnected_edges();
    let mut missing = edges.iter().filter(|edge| nets.contains(&edge.net));
    let (Some(a), Some(b), None) = (missing.next(), missing.next(), missing.next()) else { return Ok(false) };
    if a.net == b.net || job.cancelled() {
        return Ok(false);
    }
    let mut tool = inputs.build(&trial)?;
    tool.use_command_settings();
    let [Some((i, u, left)), Some((j, v, right))] = [a, b].map(|edge| terminal(&trial, &graph, edge, first, &mut tool, spec)) else { return Ok(false) };
    let split = first + pieces[0].len();
    if (i < split) != (j < split) || job.cancelled() {
        return Ok(false);
    }
    let branch = &mut *pieces[usize::from(i >= split)];
    let mut items = branch.clone();
    items.extend(left);
    items.extend(right);
    let design = crate::pcb::design_settings::BoardDesignSettings::load(inputs.project_file(), board);
    *branch = divert(plan, board, inputs, spec, &items, [(a.net, u), (b.net, v)], design.hole_clearance).unwrap_or(items);
    let mut ids = CopperIds::new(board, []);
    for item in pieces.into_iter().flatten() {
        ids.assign(item);
    }
    Ok(true)
}

fn terminal(
    board: &Board,
    graph: &ConnectivityData,
    edge: &UnconnectedEdge,
    first: usize,
    tool: &mut RouterTool,
    spec: &mut Spec,
) -> Option<(usize, V2, Vec<BoardTrack>)> {
    let net = edge.net;
    let rail = spec.net(net)?;
    if rail.partner.is_none() || rail.counted || !rail.length.is_empty() || rail.via_count_max == Some(0) {
        return None;
    }
    for (end, other) in [(edge.source, edge.target), (edge.target, edge.source)] {
        let ItemRef::Track(i) = end else { continue };
        let BoardTrack::Track(stub) = &board.tracks[i as usize] else { continue };
        if (i as usize) < first || stub.mid.is_some() {
            continue;
        }
        let Some(tip) = graph.test_track_endpoint_dangling(board, end, true) else { continue };
        let back = if tip == stub.start { stub.end } else { stub.start };
        let sizes = spec.sizes(net, stub.layer, tip);
        let (via, drill) = (sizes.via_diameter, sizes.via_drill);
        let gap = tool.hole_to_hole_min();
        let ban = ViaBan::of(board, &[], via, drill, gap);
        let handle = net_handle(net);
        let mut feeds = graph.connected_items_clean(board, other, false, true);
        feeds.sort_unstable();
        for item in feeds {
            let ItemRef::Track(j) = item else { continue };
            let BoardTrack::Track(feed) = &board.tracks[j as usize] else { continue };
            if (j as usize) < first || feed.layer == stub.layer || feed.mid.is_some() || feed.net != net {
                continue;
            }
            let axes = |p: V2| if feed.start.x == feed.end.x { p } else { V2::new(p.y, p.x) };
            let [mut a, mut b, t] = [feed.start, feed.end, tip].map(axes);
            if a.x != b.x || (a.x - t.x).abs() > via {
                continue;
            }
            if apart(t, a) > apart(t, b) {
                std::mem::swap(&mut a, &mut b);
            }
            if apart(t, a) > f64::from(4 * via) {
                continue;
            }
            for step in 1..=12 {
                let inset = step * via / 4;
                if inset >= (b.y - a.y).abs() {
                    break;
                }
                let y = a.y + (b.y - a.y).signum() * inset;
                for sign in [-1, 1] {
                    let x = a.x + sign * (via + feed.width) / 2;
                    let dy = (x - t.x).abs();
                    if dy > (y - t.y).abs() {
                        continue;
                    }
                    let at = axes(V2::new(x, y));
                    let join = axes(V2::new(a.x, y));
                    let bend = axes(V2::new(x, t.y + (y - t.y).signum() * dy));
                    let next = if bend == tip { at } else { bend };
                    if (next - tip).dot(back - tip) > 0 || !ban.clear(at) || !spec.permits_via(net, at, via, drill)
                        || !tool.via_free(at, handle, via, drill) || !tool.segment_free(at, join, feed.layer, handle, feed.width)
                        || ![tip, bend, at].windows(2).all(|p| p[0] == p[1] || tool.segment_free(p[0], p[1], stub.layer, handle, stub.width))
                    {
                        continue;
                    }
                    let mut copper = Vec::new();
                    push_track(&mut copper, tip, bend, stub.layer, stub.width, net);
                    push_track(&mut copper, bend, at, stub.layer, stub.width, net);
                    push_track(&mut copper, at, join, feed.layer, feed.width, net);
                    let rules = Rules { width: stub.width, clearance: sizes.clearance, via, drill, hole_gap: gap, hole_clearance: 0 };
                    copper.push(BoardTrack::Via(through_via(at, net, &rules)));
                    return Some((i as usize, at, copper));
                }
            }
        }
    }
    None
}

struct Run {
    net: i32,
    layer: PcbLayerId,
    width: i32,
    start: V2,
    end: V2,
    exit: V2,
    rest: Vec<usize>,
}

fn run(items: &[BoardTrack], (net, at): (i32, V2)) -> Option<Run> {
    let (first, track) = items.iter().enumerate().find_map(|(i, item)| match item {
        BoardTrack::Track(t) if t.net == net && !t.layer.is_external_copper() && [t.start, t.end].contains(&at) => Some((i, t)),
        _ => None,
    })?;
    let (edges, path, via) = super::tails::trail(items, first, track, at);
    if !via {
        return None;
    }
    let (i, line) = path.windows(2).enumerate().max_by_key(|(_, p)| (p[1] - p[0]).squared_euclidean_norm())?;
    Some(Run { net, layer: track.layer, width: track.width, start: line[0], end: line[1], exit: *path.last()?, rest: edges[i..].to_vec() })
}

fn divert(plan: &Plan, board: &Board, inputs: &RouterInputs, spec: &mut Spec, items: &[BoardTrack], taps: [(i32, V2); 2], hole_clearance: i32) -> Option<Vec<BoardTrack>> {
    let [Some(a), Some(b)] = taps.map(|tap| run(items, tap)) else { return None };
    let layer = a.layer;
    let vertical = a.start.x == a.end.x;
    let axes = |p: V2| if vertical { p } else { V2::new(p.y, p.x) };
    if layer != b.layer || axes(a.exit).x != axes(b.exit).x || [&a, &b].iter().any(|r| axes(r.start).x != axes(r.end).x) {
        return None;
    }
    let mut runs = [a, b];
    runs.sort_by_key(|r| axes(r.start).x);
    let [left, right] = &runs;
    let pitch = (axes(left.exit).y - axes(right.exit).y).abs();
    let dir = (axes(left.end).y - axes(left.start).y).signum();
    if pitch == 0 || axes(right.start).x - axes(left.start).x >= pitch || dir == 0 {
        return None;
    }
    let origin = axes(if dir * (axes(left.exit).y - axes(right.exit).y) < 0 { left.exit } else { right.exit });
    let center = axes(left.start).x + (axes(right.start).x - axes(left.start).x) / 2;
    let column = (center - origin.x).div_euclid(pitch);
    let zone = board.zones.iter().filter(|z| !z.is_rule_area && z.layers.contains(layer))
        .map(|z| zone_outline_poly_set(z)).find(|z| z.contains(left.end, -1, 0, false) && !z.contains(left.start, -1, 0, false))?;
    let entry = (1..=ROWS).find(|&n| {
        let Some(y) = pitch.checked_mul(n * dir).and_then(|d| origin.y.checked_sub(d)) else { return false };
        (axes(left.end).y - y) * dir > 0 && !zone.contains(axes(V2::new(axes(left.start).x, y)), -1, 0, false)
    })?;
    let size = spec.sizes(left.net, layer, left.exit);
    let (via, drill) = items.iter().find_map(|t| match t {
        BoardTrack::Via(v) if v.pos == left.exit => Some((v.padstack.copper_layer(layer).shape.size.x, v.padstack.drill.size.x)),
        _ => None,
    })?;
    let mut tool = inputs.build(board).ok()?;
    tool.use_command_settings();
    let gap = tool.hole_to_hole_min();
    let rules = Rules { width: left.width, clearance: size.clearance, via, drill, hole_gap: gap, hole_clearance };
    if pitch < rules.via_step() {
        return None;
    }
    let ban = ViaBan::of(board, &[], via, drill, gap);
    let mut layers = signal_stack(board);
    layers.retain(|&l| l != layer && !l.is_external_copper() && runs.iter().all(|r| plan.allows(r.net, l)));
    layers.sort_by_key(|l| (l.0 - layer.0).abs());
    for target in layers {
        let mut copper = items.to_vec();
        if !runs.iter().all(|r| r.rest[1..].iter().all(|&i| {
            let BoardTrack::Track(t) = &mut copper[i] else { return false };
            t.layer = target;
            spec.permits_track(r.net, target, t.start, t.width) && tool.segment_free(t.start, t.end, target, net_handle(r.net), t.width)
        })) {
            continue;
        }
        let outside = (entry..=ROWS).map(|n| (n, column));
        let beside = (entry..=ROWS).flat_map(|n| [(n, column + 1), (n, column - 1)]);
        let inside = (1..entry).rev().flat_map(|n| [(n, column), (n, column + 1), (n, column - 1)]);
        for (n, column) in outside.chain(beside).chain(inside) {
            let y = origin.y.checked_sub(pitch.checked_mul(n * dir)?)?;
            let sites = [0, 1].map(|side| V2::new(origin.x + (column + side) * pitch, y));
            let mut patch = Vec::new();
            if !runs.iter().zip(sites).all(|(r, site)| {
                let start = axes(r.start);
                let end = axes(r.end);
                let delta = (site.x - start.x).abs();
                if (y - start.y) * dir <= delta || (end.y - y) * dir <= delta {
                    return false;
                }
                let at = axes(site);
                let handle = net_handle(r.net);
                let before = axes(V2::new(start.x, y - dir * delta));
                let after = axes(V2::new(start.x, y + dir * delta));
                if !ban.clear(at) || !spec.permits_via(r.net, at, via, drill) || !spec.fits_via(r.net, at, via, drill)
                    || !tool.via_free(at, handle, via, drill)
                    || !spec.permits_track(r.net, target, at, r.width)
                    || !tool.segment_free(r.start, before, layer, handle, r.width)
                    || !tool.segment_free(before, at, layer, handle, r.width)
                    || !tool.segment_free(at, after, target, handle, r.width)
                    || !tool.segment_free(after, r.end, target, handle, r.width) {
                    return false;
                }
                let BoardTrack::Track(t) = &mut copper[r.rest[0]] else { return false };
                t.start = r.start;
                t.end = before;
                push_track(&mut patch, before, at, layer, r.width, r.net);
                push_track(&mut patch, at, after, target, r.width, r.net);
                push_track(&mut patch, after, r.end, target, r.width, r.net);
                patch.push(BoardTrack::Via(through_via(at, r.net, &rules)));
                true
            }) {
                continue;
            }
            copper.extend(patch);
            return Some(copper);
        }
    }
    None
}
