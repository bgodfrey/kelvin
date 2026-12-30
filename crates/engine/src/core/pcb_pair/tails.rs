use std::collections::BTreeSet;

use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::pad::Pad;
use crate::pcb::padstack::PadShape;
use crate::pcb::track::{BoardTrack, Track};

use super::direct::half_pad;
use super::grid::WAYS;

fn straight(item: &BoardTrack) -> Option<&Track> {
    match item {
        BoardTrack::Track(t) if !t.locked && t.mid.is_none() => Some(t),
        _ => None,
    }
}

pub(super) fn trail(items: &[BoardTrack], first: usize, t: &Track, tip: V2) -> (Vec<usize>, Vec<V2>, bool) {
    let mut edges = Vec::new();
    let mut points = vec![tip];
    let mut at = tip;
    loop {
        let via = items
            .iter()
            .any(|item| matches!(item, BoardTrack::Via(v) if v.net == t.net && v.pos == at));
        let mut next = items.iter().enumerate().filter_map(|(i, item)| {
            let s = straight(item)?;
            if s.net != t.net || s.layer != t.layer || edges.last() == Some(&i) {
                return None;
            }
            let to = if s.start == at {
                s.end
            } else if s.end == at {
                s.start
            } else {
                return None;
            };
            Some((i, s.width, to))
        });
        let Some((i, width, to)) = next.next() else {
            return (edges, points, via);
        };
        if (via && !edges.is_empty())
            || next.next().is_some()
            || width != t.width
            || edges.contains(&i)
            || (edges.is_empty() && i != first)
        {
            return (edges, points, false);
        }
        edges.push(i);
        points.push(to);
        at = to;
    }
}

fn direct(from: V2, centre: V2, half: V2) -> Option<V2> {
    let delta = centre - from;
    WAYS.into_iter()
        .filter_map(|(x, y)| {
            let mut step = 0;
            for (d, h, sign) in [(delta.x, half.x, x), (delta.y, half.y, y)] {
                step = step.max(d * sign - h);
            }
            let end = from + V2::new(x, y) * step;
            let off = end - centre;
            (step > 0 && off.x.abs() <= half.x && off.y.abs() <= half.y).then_some(end)
        })
        .min_by_key(|&end| (end - from).squared_euclidean_norm())
}

fn circle(points: &[V2], centre: V2, radius: i32, bevel: i32) -> Option<Vec<V2>> {
    let &[tip, bend, ..] = points else {
        return None;
    };
    if let &[_, _, turn, trunk, ..] = points {
        let a = turn - trunk;
        let b = tip - bend;
        let u = V2::new(a.x.signum(), a.y.signum());
        let v = V2::new(b.x.signum(), b.y.signum());
        let along = |p: V2| p.x * u.x + p.y * u.y;
        let across = |p: V2| p.x * v.x + p.y * v.y;
        let diagonal = bend - turn;
        if u.squared_euclidean_norm() == 1
            && v.squared_euclidean_norm() == 1
            && along(v) == 0
            && along(diagonal) == across(diagonal)
            && along(diagonal) > bevel
        {
            let offset = radius / 4;
            let span = (f64::from(radius).powi(2) - f64::from(offset).powi(2)).sqrt() as i32;
            let advance = along(centre - turn) + offset - bevel;
            let new_turn = turn + u * advance;
            let new_bend = new_turn + (u + v) * bevel;
            let end = centre + u * offset - v * span;
            if advance > 0 && across(end - new_bend) > 0 && across(end - tip) <= 0 {
                return Some(vec![end, new_bend, new_turn, trunk]);
            }
        }
    }
    let d = tip - bend;
    let mut hi = d.x.abs().max(d.y.abs());
    let unit = V2::new(d.x.signum(), d.y.signum());
    let inside = |p: V2| (p - centre).squared_euclidean_norm() <= i64::from(radius).pow(2);
    if unit * hi != d || inside(bend) || !inside(tip) {
        return None;
    }
    let mut lo = 0;
    while hi - lo > 1 {
        let mid = (lo + hi) / 2;
        if inside(bend + unit * mid) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    let end = bend + unit * hi;
    (end != tip).then_some(vec![end, bend])
}

fn repair(items: &mut Vec<BoardTrack>, pad: &Pad) -> bool {
    for (index, item) in items.iter().enumerate() {
        let Some(t) = straight(item) else { continue };
        if t.net != pad.net
            || !pad.padstack.layer_set.contains(t.layer)
            || pad.shape_pos(t.layer) != pad.pos
        {
            continue;
        }
        let bevel = (t.width + 1) / 2;
        let inset = bevel + 1000;
        for tip in [t.start, t.end] {
            let off = tip - pad.pos;
            if !pad.hit_test_on_layer(tip, 0, t.layer, super::super::pcb_route_auto::PAD_ERROR) {
                continue;
            }
            if items.iter().any(|item| matches!(item, BoardTrack::Via(v) if v.net == t.net && v.pos == tip)) {
                continue;
            }
            let (edges, points, via) = trail(items, index, t, tip);
            if edges.is_empty() {
                continue;
            }
            let path = match pad.shape(t.layer) {
                PadShape::Rectangle if via => {
                    let Some(half) = half_pad(pad, &[t.layer]) else {
                        continue;
                    };
                    let half = half - V2::new(inset, inset);
                    if off.x.abs() > half.x + 1000 || off.y.abs() > half.y + 1000 {
                        continue;
                    }
                    let from = points[edges.len()];
                    direct(from, pad.pos, half).map(|end| vec![end, from])
                }
                PadShape::Circle => {
                    let radius = pad.size(t.layer).x / 2 - inset;
                    if radius <= 0 || off.euclidean_norm() > radius {
                        continue;
                    }
                    circle(&points, pad.pos, radius, bevel)
                }
                _ => continue,
            };
            let Some(path) = path else { continue };
            let count = if via && pad.shape(t.layer) == PadShape::Rectangle {
                edges.len()
            } else {
                path.len() - 1
            };
            let length = |p: &[V2]| {
                p.windows(2)
                    .map(|w| i64::from((w[1] - w[0]).euclidean_norm()))
                    .sum::<i64>()
            };
            if length(&path) >= length(&points[..=count]) {
                continue;
            }
            for (&i, part) in edges.iter().zip(path.windows(2)) {
                let BoardTrack::Track(s) = &mut items[i] else {
                    unreachable!()
                };
                s.start = part[0];
                s.end = part[1];
            }
            let mut remove = edges[path.len() - 1..count].to_vec();
            remove.sort_unstable();
            for i in remove.into_iter().rev() {
                items.remove(i);
            }
            return true;
        }
    }
    false
}

pub(in crate::core) fn shorten(board: &Board, items: &mut Vec<BoardTrack>, nets: [i32; 2]) -> bool {
    let mut candidate = items.clone();
    let mut changed = false;
    for pad in board
        .footprints
        .iter()
        .flat_map(|fp| &fp.pads)
        .filter(|p| nets.contains(&p.net))
    {
        changed |= repair(&mut candidate, pad);
    }
    if !changed {
        return false;
    }
    let own: BTreeSet<_> = items.iter().map(BoardTrack::uuid).collect();
    let mut trial = board.clone();
    trial.tracks.retain(|item| !own.contains(&item.uuid()));
    trial.tracks.extend(candidate.iter().cloned());
    let groups = ConnectivityData::build_before_ratsnest(&mut trial)
        .0
        .pad_clusters(&mut trial);
    for net in nets {
        let mut group = None;
        for (f, fp) in board.footprints.iter().enumerate() {
            for (i, _) in fp.pads.iter().enumerate().filter(|(_, p)| p.net == net) {
                let Some(&id) = groups.get(&(f as u32, i as u32)) else {
                    return false;
                };
                if group.replace(id).is_some_and(|old| old != id) {
                    return false;
                }
            }
        }
    }
    *items = candidate;
    true
}
