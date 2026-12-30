use std::collections::BTreeSet;

use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::track::{BoardTrack, Track};

use super::super::pcb_route::RouterInputs;
use super::super::pcb_route_auto::{PAD_ERROR, Plan};
use super::super::pcb_route_spec::Spec;
use super::super::pcb_route_tune::measured;
use super::{compact, tails};

struct Branch {
    remove: Vec<usize>,
    shoulder: Vec<V2>,
    end: V2,
    radius: i32,
    along: V2,
    out: V2,
    trace: Track,
}

fn branch(board: &Board, items: &[BoardTrack], net: i32) -> Option<Branch> {
    let via_at = |at| {
        items.iter().enumerate().find_map(|(i, t)| match t {
            BoardTrack::Via(v) if v.net == net && !v.locked && v.pos == at => Some((i, v)),
            _ => None,
        })
    };
    for pad in board.footprints.iter().flat_map(|f| &f.pads).filter(|p| p.net == net) {
        let mut leads = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let BoardTrack::Track(t) = item else { continue };
            if t.net != net || !t.layer.is_external_copper() || !pad.padstack.layer_set.contains(t.layer) {
                continue;
            }
            for tip in [t.start, t.end] {
                if !pad.hit_test_on_layer(tip, 0, t.layer, PAD_ERROR) || via_at(tip).is_some() {
                    continue;
                }
                let (edges, points, via) = tails::trail(items, index, t, tip);
                if via && !edges.is_empty() {
                    leads.push((edges, *points.last()?));
                }
            }
        }
        if leads.len() != 2 {
            continue;
        }
        for (i, (lead, entry)) in leads.iter().enumerate() {
            let (via, _) = via_at(*entry)?;
            let (_, exit) = via_at(leads[1 - i].1)?;
            let incident: Vec<_> = items
                .iter()
                .enumerate()
                .filter_map(|(j, t)| match t {
                    BoardTrack::Track(t) if t.net == net && [t.start, t.end].contains(entry) => Some((j, t)),
                    _ => None,
                })
                .collect();
            if incident.len() != 2 {
                continue;
            }
            let Some(&(start, trace)) = incident.iter().find(|(_, t)| !t.layer.is_external_copper()) else { continue };
            if !exit.layer_set(board.copper_layer_count, false, false).contains(trace.layer) {
                continue;
            }
            let (mut remove, mut path, through) = tails::trail(items, start, trace, *entry);
            if !through || remove.len() < 3 {
                continue;
            }
            path.reverse();
            let longest = path.windows(2).map(|w| w[1] - w[0]).max_by_key(|v| v.squared_euclidean_norm())?;
            let along = V2::new(longest.x.signum(), longest.y.signum());
            if along.squared_euclidean_norm() != 1 || (exit.pos - *entry).dot(along) <= 0 {
                continue;
            }
            let Some(at) = path.windows(2).position(|p| (p[1] - p[0]).dot(along) == 0) else { continue };
            let d = path[at + 1] - path[at];
            let out = V2::new(d.x.signum(), d.y.signum());
            if out.squared_euclidean_norm() != 1 || (path[at] - exit.pos).dot(out) <= 0 && (*entry - exit.pos).dot(out) <= 0 {
                continue;
            }
            remove.extend(lead);
            remove.push(via);
            let radius = exit.padstack.copper_layer(trace.layer).shape.size.x / 2;
            return Some(Branch { remove, shoulder: path[..=at].to_vec(), end: exit.pos, radius, along, out, trace: trace.clone() });
        }
    }
    None
}

impl Branch {
    fn head(&self) -> V2 {
        *self.shoulder.last().unwrap()
    }
}

fn paths(pair: [&Branch; 2], pitch: i32, reach: i32) -> Option<[Vec<V2>; 2]> {
    let [p, n] = pair;
    let (a, b) = (p.along, p.out);
    let (start, other) = (p.head(), n.head());
    let w = p.trace.width;
    let bevel = w * 5 / 2;
    let margin = n.radius + w * 8 / 5;
    let step = (f64::from(pitch) * std::f64::consts::SQRT_2).round() as i32;
    let near = bevel + pitch + (start - other).dot(a) as i32 - step;
    let far = bevel + pitch + margin - step;
    let across = reach + pitch + (start - other).dot(b) as i32;
    let x = start + b * reach;
    let y = other + b * across;
    let right = x + a * ((p.end - x).dot(a) as i32 - margin);
    let outside = y + a * (n.end - y).dot(a) as i32;
    if reach <= bevel || across <= near || near <= 0 || far <= 0 || (outside - n.end).dot(b) <= i64::from(far) || (right - p.end).dot(b) <= i64::from(margin + bevel)
    {
        return None;
    }
    let mut inner = p.shoulder.clone();
    inner.extend([x - b * bevel, x + a * bevel, right - a * bevel, right - b * bevel, p.end + (b - a) * margin, p.end]);
    let mut outer = n.shoulder.clone();
    outer.extend([y - b * near, y + a * near, outside - a * far, outside - b * far, n.end]);
    Some([inner, outer])
}

fn reconnect(board: &Board, inputs: &RouterInputs, plan: &Plan, spec: &mut Spec, items: &[BoardTrack], nets: [i32; 2]) -> Option<Vec<BoardTrack>> {
    let mut candidate = items.to_vec();
    if !compact::condense(board, &mut candidate, nets) {
        return None;
    }
    let mut p = branch(board, &candidate, nets[0])?;
    let mut n = branch(board, &candidate, nets[1])?;
    if p.along != n.along || p.out != n.out || p.trace.layer != n.trace.layer || p.trace.width != n.trace.width || p.trace.width < 2 {
        return None;
    }
    if (p.shoulder[0] - n.shoulder[0]).dot(p.out) < 0 {
        std::mem::swap(&mut p, &mut n);
    }
    if (p.end - n.end).dot(p.out) >= 0 || (p.end - n.end).dot(p.along) != 0 {
        return None;
    }
    let pair = [&p, &n];
    let w = p.trace.width;
    let gap = pair.map(|arm| spec.sizes(arm.trace.net, arm.trace.layer, arm.head()).pair_gap_min).into_iter().max()?;
    let pitch = w + gap + 1000;
    let mut remove = p.remove.clone();
    remove.extend_from_slice(&n.remove);
    remove.sort_unstable();
    remove.dedup();
    for i in remove.into_iter().rev() {
        candidate.remove(i);
    }
    let keep: BTreeSet<_> = candidate.iter().map(BoardTrack::uuid).collect();
    let avail = pair.map(|arm| items.iter().filter(|t| t.net() == arm.trace.net && !keep.contains(&t.uuid())).map(BoardTrack::uuid).collect::<Vec<_>>());
    let apply = |lines: &[Vec<V2>; 2]| {
        let mut next = candidate.clone();
        for (i, line) in lines.iter().enumerate() {
            if line.len() - 1 > avail[i].len() {
                return None;
            }
            for (points, &uuid) in line.windows(2).zip(&avail[i]) {
                if points[0] == points[1] {
                    return None;
                }
                next.push(BoardTrack::Track(Track { start: points[0], end: points[1], uuid, ..pair[i].trace.clone() }));
            }
        }
        Some(next)
    };
    let mut trial = board.clone();
    let ids: BTreeSet<_> = items.iter().map(BoardTrack::uuid).collect();
    trial.tracks.retain(|t| !ids.contains(&t.uuid()));
    let base = trial.tracks.len();
    let start = 2 * w + ((n.end - p.head()).dot(p.out) as i32).max(10 * w);
    let sketch = paths(pair, pitch, start)?;
    trial.tracks.extend(apply(&sketch)?);
    let mut offsets = [0; 2];
    for (i, arm) in pair.iter().enumerate() {
        let net = arm.trace.net;
        let marker = avail[i][arm.shoulder.len() + 1];
        offsets[i] = plan.windows.get(&net)?.iter().find_map(|rule| {
            let span = measured(&trial, inputs, net, rule)?;
            if !span.items.contains(&marker) {
                return None;
            }
            Some(rule.min? + (rule.max? - rule.min?) / 2 - span.length)
        })?;
    }
    let reach = start + i32::try_from(offsets[0].min(offsets[1]) / 2).ok()?;
    let mut result = paths(pair, pitch, reach)?;
    let short = usize::from(offsets[0] < offsets[1]);
    let arm = pair[short];
    let missing = (offsets[0] - offsets[1]).abs();
    if missing > 2 {
        compact::bend(&mut result[short], arm.shoulder.len() + 1, arm.along, if short == 0 { -arm.out } else { arm.out }, w, missing as f64)?;
    }
    let routed = apply(&result)?;
    trial.tracks.truncate(base);
    trial.tracks.extend(routed.iter().cloned());
    for net in nets {
        for rule in plan.windows.get(&net)? {
            let length = measured(&trial, inputs, net, rule)?.length;
            if rule.min.is_some_and(|min| length < min) || rule.max.is_some_and(|max| length > max) {
                return None;
            }
        }
    }
    Some(routed)
}

pub(in crate::core) fn reunite(board: &Board, inputs: &RouterInputs, plan: &Plan, spec: &mut Spec, items: &mut Vec<BoardTrack>, nets: [i32; 2]) -> bool {
    let Some(proposal) = reconnect(board, inputs, plan, spec, items, nets) else { return false };
    *items = proposal;
    true
}
