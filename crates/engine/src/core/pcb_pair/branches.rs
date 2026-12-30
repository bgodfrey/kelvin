use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::track::{BoardTrack, Track};

use super::super::pcb_route_auto::PAD_ERROR;
use super::tails::trail;

struct Tap {
    at: V2,
    margin: i32,
    remove: Vec<usize>,
}

fn tap(board: &Board, items: &[BoardTrack], trace: &Track, along: V2) -> Option<Tap> {
    let mut vias = items.iter().filter_map(|item| {
        let BoardTrack::Via(v) = item else { return None };
        if v.net != trace.net || !v.layer_set(board.copper_layer_count, false, false).contains(trace.layer) {
            return None;
        }
        let run = (v.pos - trace.start).dot(along);
        if run <= 0 || run >= (trace.end - trace.start).dot(along) {
            return None;
        }
        let at = trace.start + along * run as i32;
        let radius = v.padstack.copper_layer(trace.layer).shape.size.x / 2;
        let margin = radius - (trace.width + 1) / 2 - (v.pos - at).euclidean_norm();
        (margin >= 0).then_some((v.pos, at, margin))
    });
    let (centre, at, margin) = vias.next()?;
    if vias.next().is_some() {
        return None;
    }
    let mut remove = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let BoardTrack::Track(t) = item else { continue };
        if t.net != trace.net || t.layer != trace.layer || ![t.start, t.end].contains(&centre) {
            continue;
        }
        let (edges, line, _) = trail(items, i, t, centre);
        let pads = board
            .footprints
            .iter()
            .flat_map(|fp| &fp.pads)
            .filter(|p| p.net == t.net && p.padstack.layer_set.contains(t.layer));
        for pad in pads {
            let touches = |p| pad.hit_test_on_layer(p, 0, t.layer, PAD_ERROR);
            let Some(count) = (1..=edges.len().min(2)).rev().find(|&k| touches(line[k])) else {
                continue;
            };
            let branch = &edges[..count];
            if items.iter().enumerate().any(|(j, other)| {
                matches!(other, BoardTrack::Track(s) if !branch.contains(&j) && s.net == t.net && s.layer == t.layer && (touches(s.start) || touches(s.end)))
            }) {
                remove.extend_from_slice(branch);
                break;
            }
        }
    }
    Some(Tap { at, margin, remove })
}

pub(in crate::core) fn straighten(board: &Board, items: &mut Vec<BoardTrack>, nets: [i32; 2], target: i32) -> bool {
    let runs = |net| {
        items
            .iter()
            .enumerate()
            .filter_map(move |(i, item)| {
                let BoardTrack::Track(t) = item else { return None };
                if t.net != net || t.locked || t.mid.is_some() || !t.layer.is_external_copper() || t.width < 2 {
                    return None;
                }
                let d = t.end - t.start;
                let along = V2::new(d.x.signum(), d.y.signum());
                (along.squared_euclidean_norm() == 1 && d.dot(along) <= 20 * i64::from(t.width)).then_some((i, t, along))
            })
            .collect::<Vec<_>>()
    };
    let [p, n] = nets.map(runs);
    for &(i, a, u) in &p {
        for &(j, b, v) in &n {
            if a.layer != b.layer || a.width != b.width || u.dot(v) == 0 {
                continue;
            }
            let across = if u == v { b.start } else { b.end } - a.start;
            let pitch = across.euclidean_norm();
            if across.dot(u) != 0 || a.end - a.start != (b.end - b.start) * u.dot(v) as i32 || pitch <= a.width || pitch > 5 * a.width {
                continue;
            }
            let inward = V2::new(across.x.signum(), across.y.signum());
            let taps = [tap(board, items, a, u), tap(board, items, b, v)];
            let count = taps.iter().flatten().count() as i32;
            if count == 0 {
                continue;
            }
            let shift = (pitch - target).max(0) / count;
            let mut remove = Vec::new();
            let mut add = Vec::new();
            for ((index, t, along, side), tap) in [(i, a, u, inward), (j, b, v, -inward)].into_iter().zip(taps) {
                let Some(tap) = tap else { continue };
                let step = shift.min(tap.margin);
                let step = if step < t.width / 2 { 0 } else { step };
                if step == 0 && tap.remove.is_empty() {
                    continue;
                }
                let join = tap.at + side * step;
                let first = t.start + (along + side) * step;
                let last = t.end + (side - along) * step;
                if (join - first).dot(along) <= 0 || (last - join).dot(along) <= 0 || tap.remove.contains(&index) {
                    continue;
                }
                remove.push(index);
                remove.extend(tap.remove);
                for w in [t.start, first, join, last, t.end].windows(2) {
                    if w[0] != w[1] {
                        add.push(BoardTrack::Track(Track {
                            start: w[0],
                            end: w[1],
                            ..t.clone()
                        }));
                    }
                }
            }
            if !remove.is_empty() {
                remove.sort_unstable();
                remove.dedup();
                for k in remove.into_iter().rev() {
                    items.remove(k);
                }
                items.extend(add);
                return true;
            }
        }
    }
    false
}
