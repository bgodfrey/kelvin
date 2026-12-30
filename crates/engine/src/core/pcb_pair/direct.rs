use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::padstack::PadShape;
use crate::pcb::track::BoardTrack;

use super::gate::End;

pub(super) fn half_pad(pad: &Pad, layers: &[PcbLayerId]) -> Option<V2> {
    let &[layer] = layers else { return None };
    if pad.attribute != PadAttrib::Smd
        || pad.padstack.drill.size != V2::new(0, 0)
        || pad.shape_pos(layer) != pad.pos
        || !matches!(pad.shape(layer), PadShape::Rectangle | PadShape::RoundRect | PadShape::Oval | PadShape::Circle)
    {
        return None;
    }
    let size = pad.size(layer);
    match pad.padstack.orientation.degrees().rem_euclid(180.0) {
        0.0 => Some(V2::new(size.x / 2, size.y / 2)),
        90.0 => Some(V2::new(size.y / 2, size.x / 2)),
        _ => None,
    }
}

pub(super) fn parallel(ends: &[End; 2], width: i32, pitch: i32) -> Option<[Vec<V2>; 2]> {
    let delta = ends[1].at[0] - ends[0].at[0];
    let axes = |p: V2| if delta.x.abs() >= delta.y.abs() { p } else { V2::new(p.y, p.x) };
    let span = |end: &End| axes(end.at[1] - end.at[0]).y;
    let reverse = span(&ends[0]).abs() > span(&ends[1]).abs();
    let [near, far] = if reverse { [&ends[1], &ends[0]] } else { [&ends[0], &ends[1]] };
    let sign = span(near).signum();
    if span(near).abs() < pitch || span(far).signum() != sign {
        return None;
    }
    let radius = (width + 1) / 2;
    let mut lines = [Vec::new(), Vec::new()];
    for (side, line) in lines.iter_mut().enumerate() {
        let [a, b] = [near, far].map(|end| axes(end.at[side]));
        let [u, v] = [axes(near.half_pad[side]?), axes(far.half_pad[side]?)];
        if u.x.min(u.y).min(v.x).min(v.y) < radius {
            return None;
        }
        let inward = if side == 0 { sign } else { -sign };
        let y = a.y + inward * (u.y - radius).min((span(near).abs() - pitch) / 2);
        let z = b.y + inward * (v.y - radius).min((span(far).abs() - pitch) / 2);
        let start = z.clamp(a.y.min(y), a.y.max(y));
        let z = start.clamp(b.y.min(z), b.y.max(z));
        let turn = (start - z) * inward;
        if turn < 0 || a.x == b.x {
            return None;
        }
        line.push(axes(V2::new(a.x, start)));
        if turn > 0 {
            let run = b.x - a.x;
            if run.abs() <= v.x + turn {
                return None;
            }
            let edge = b.x - run.signum() * v.x;
            line.push(axes(V2::new(edge - run.signum() * turn, start)));
            line.push(axes(V2::new(edge, z)));
        }
        line.push(axes(V2::new(b.x, z)));
        if reverse {
            line.reverse();
        }
    }
    Some(lines)
}

pub(super) fn shifted(ends: &[End; 2], width: i32, pitch: i32, matched: bool) -> Vec<[Vec<V2>; 2]> {
    if ends[0].layers & ends[1].layers == 0 || pitch < width || width <= 0 {
        return Vec::new();
    }
    let mut candidates = sliding(ends, width, pitch, matched);
    if matched && let Some(lines) = tightened(ends, width, pitch) {
        candidates.push(lines);
    }
    candidates
}

fn tightened(ends: &[End; 2], width: i32, pitch: i32) -> Option<[Vec<V2>; 2]> {
    let [p, n] = parallel(ends, width, pitch)?;
    let (&[a, b], &[c, d]) = (p.as_slice(), n.as_slice()) else { return None };
    let run = b - a;
    let across = c - a;
    if run != d - c || run.x != 0 && run.y != 0 || run.dot(across) != 0 {
        return None;
    }
    let shift = (across.euclidean_norm() - pitch) / 2 - width / 3;
    if shift <= 0 || run.euclidean_norm() <= 2 * shift {
        return None;
    }
    let advance = run.resize(shift);
    let inward = across.resize(shift);
    Some([(a, b, inward), (c, d, -inward)].map(|(from, to, offset)| vec![from, from + advance + offset, to - advance + offset, to]))
}

fn sliding(ends: &[End; 2], width: i32, pitch: i32, matched: bool) -> Vec<[Vec<V2>; 2]> {
    let mut candidates = Vec::new();
    if !matched {
        candidates.extend(corner(ends, width, pitch));
    }
    let middle = ends.each_ref().map(|end| {
        let [a, b] = end.at;
        V2::new(a.x + (b.x - a.x) / 2, a.y + (b.y - a.y) / 2)
    });
    let delta = middle[1] - middle[0];
    let axes = |p: V2| if delta.x.abs() >= delta.y.abs() { p } else { V2::new(p.y, p.x) };
    let [a, b] = middle.map(axes);
    let order = axes(ends[0].at[1] - ends[0].at[0]).y.signum();
    if order == 0 {
        return candidates;
    }
    let narrow = (pitch + 1) / 2;
    let mut starts = [narrow; 2];
    let mut limits = [i32::MAX; 2];
    let pinch = !matched || ends.iter().all(|end| !end.half_pad.contains(&None)) && (a.y - b.y).abs() < width;
    for (i, (end, centre)) in ends.iter().zip([a, b]).enumerate() {
        for (side, sign) in [-order, order].into_iter().enumerate() {
            let offset = axes(end.at[side]) - centre;
            let Some(size) = end.half_pad[side].map(axes) else {
                if !pinch || offset.x != 0 || offset.y * sign < narrow {
                    return candidates;
                }
                starts[i] = starts[i].max(offset.y.abs());
                limits[i] = limits[i].min(offset.y.abs());
                continue;
            };
            let radius = size.x.min(size.y);
            let dx = (offset.x.abs() - (size.x - radius)).max(0);
            if dx >= radius || offset.y * sign < 0 {
                return candidates;
            }
            let chord = (f64::from(radius).powi(2) - f64::from(dx).powi(2)).sqrt() as i32;
            let reach = size.y - radius + chord - (width / 16).max(1);
            starts[i] = starts[i].max(offset.y.abs() - reach);
            limits[i] = limits[i].min(offset.y.abs() + reach);
        }
    }
    let common = starts[0].max(starts[1]);
    let limit = limits[0].min(limits[1]);
    let taper = pinch && (common > limit || common > narrow + width / 3);
    if (!taper && common > limit) || (0..2).any(|i| starts[i] > limits[i]) {
        return candidates;
    }
    let half = if taper { narrow } else { common };
    let [left, right] = starts.map(|offset| (offset - half).max(0));
    let direction = (b.x - a.x).signum();
    let [a, b] = [V2::new(a.x + direction * left, a.y), V2::new(b.x - direction * right, b.y)];
    let run = b.x - a.x;
    if run.signum() != direction {
        return candidates;
    }
    let rise = b.y - a.y;
    let stagger = (f64::from(half) * (std::f64::consts::SQRT_2 - 1.0)).ceil() as i32;
    let slack = run.abs() - rise.abs() - 2 * stagger;
    if run == 0 || (rise != 0 && slack < 0) {
        return candidates;
    }
    for eighth in [4, 2, 6, 1, 7, 3, 5, 0, 8] {
        let slide = (i64::from(slack) * eighth / 8) as i32;
        let lines = [-order, order].map(|sign| {
            let y = a.y + sign * half;
            let z = b.y + sign * half;
            let mut line = Vec::new();
            if left > 0 {
                line.push(axes(V2::new(a.x - direction * left, y + sign * left)));
            }
            line.push(axes(V2::new(a.x, y)));
            if rise != 0 {
                let x = a.x + run.signum() * (slide + stagger * (1 - sign * rise.signum()));
                let end = x + run.signum() * rise.abs();
                if x != a.x {
                    line.push(axes(V2::new(x, y)));
                }
                if end != b.x {
                    line.push(axes(V2::new(end, z)));
                }
            }
            line.push(axes(V2::new(b.x, z)));
            if right > 0 {
                line.push(axes(V2::new(b.x + direction * right, z + sign * right)));
            }
            line
        });
        if !candidates.contains(&lines) {
            candidates.push(lines);
        }
        if rise == 0 {
            break;
        }
    }
    candidates
}

fn corner(ends: &[End; 2], width: i32, pitch: i32) -> Vec<[Vec<V2>; 2]> {
    let mut results = Vec::new();
    let swap = ends[0].at[0].y == ends[0].at[1].y;
    let turn = |p: V2| if swap { V2::new(p.y, p.x) } else { p };
    let [launch_at, finish_at] = ends.each_ref().map(|end| end.at.map(turn));
    if launch_at[0].x != launch_at[1].x || finish_at[0].y != finish_at[1].y {
        return results;
    }
    let start = V2::new(launch_at[0].x, launch_at[0].y + (launch_at[1].y - launch_at[0].y) / 2);
    let end = V2::new(finish_at[0].x + (finish_at[1].x - finish_at[0].x) / 2, finish_at[0].y);
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    let [x, y] = [dx.signum(), dy.signum()];
    let order = (launch_at[1].y - launch_at[0].y).signum() * y;
    if order == 0 || order != -(finish_at[1].x - finish_at[0].x).signum() * x {
        return results;
    }
    let half = (pitch + 1) / 2;
    let mut launch = [half; 2];
    let mut catch = [half; 2];
    for side in 0..2 {
        let reach = |e: usize| {
            ends[e].half_pad[side].map(turn).map_or(0, |p| {
                let across = if e == 0 { p.y } else { p.x };
                (across - (width / 16).max(1)).max(0)
            })
        };
        let a = (launch_at[side].y - start.y).abs();
        let b = (finish_at[side].x - end.x).abs();
        if a + reach(0) < half || b + reach(1) < half {
            return results;
        }
        launch[side] = half.max(a - reach(0));
        catch[side] = half.max(b - reach(1));
    }
    let stagger = (f64::from(half) * (std::f64::consts::SQRT_2 - 1.)).ceil() as i32;
    let mut low = 0;
    let mut high = dx.abs();
    for (side, sign) in [-order, order].into_iter().enumerate() {
        low = low.max(launch[side] - half + sign * stagger);
        low = low.max(dx.abs() - dy.abs() + catch[side] - half + sign * stagger);
        high = high.min(dx.abs() - sign * (half - stagger));
    }
    if high < low {
        return results;
    }
    let at = |u, v| turn(start + V2::new(x * u, y * v));
    for k in [0, 1, 2, 4, 6, 8, 10, 12, 14, 16] {
        let slide = low + (i64::from(high - low) * k / 16) as i32;
        let lines = [0, 1].map(|side| {
            let sign = [-order, order][side];
            let a = sign * half;
            let b = dx.abs() - a;
            let line = [
                at(0, sign * launch[side]),
                at(launch[side] - half, a),
                at(slide - sign * stagger, a),
                at(b, dx.abs() - slide + sign * stagger),
                at(b, dy.abs() - catch[side] + half),
                at(dx.abs() - sign * catch[side], dy.abs()),
            ];
            super::super::pcb_escape::copper::straight(&line)
        });
        if !results.contains(&lines) {
            results.push(lines);
        }
    }
    results
}

pub(in crate::core) fn contact(board: &Board, items: &mut Vec<BoardTrack>, net: i32) -> bool {
    let mut moved = false;
    for i in 1..items.len() {
        let [BoardTrack::Track(a), BoardTrack::Track(b)] = &mut items[i - 1..=i] else { continue };
        if a.net != net || b.net != net || a.locked || b.locked || a.layer != b.layer || a.end != b.start || a.width != b.width || a.mid.is_some() || b.mid.is_some() {
            continue;
        }
        let joint = a.end;
        let diagonal = |v: V2| v.x.abs() == v.y.abs() && v.x != 0;
        let reverse = diagonal(b.end - joint);
        let (tip, far) = if reverse { (b.end, a.start) } else { (a.start, b.end) };
        let lead = joint - tip;
        let stem = far - joint;
        if !diagonal(lead) || stem.x != 0 && stem.y != 0 || lead.dot(stem) <= 0 {
            continue;
        }
        let touches = |p: &Pad, point| p.hit_test_on_layer(point, 0, a.layer, super::super::pcb_route_auto::PAD_ERROR);
        let Some(pad) = board.footprints.iter().flat_map(|f| &f.pads).find(|pad| pad.net == net && touches(pad, tip)) else { continue };
        let Some(half) = half_pad(pad, &[a.layer]) else { continue };
        let w = (a.width + 1) / 2;
        if half.x < w || half.y < w {
            continue;
        }
        let bounds = half - V2::new(w, w);
        let low = pad.pos - bounds;
        let high = pad.pos + bounds;
        let at = V2::new(far.x.clamp(low.x, high.x), far.y.clamp(low.y, high.y));
        let span = if stem.x == 0 { (far.x - at.x).abs() } else { (far.y - at.y).abs() };
        let turn = at + V2::new(lead.x.signum() * span, lead.y.signum() * span);
        if (far - turn).cross(stem) != 0 || (far - turn).dot(stem) <= 0 || !touches(pad, at) {
            continue;
        }
        if (turn - at).euclidean_norm() + (far - turn).euclidean_norm() >= lead.euclidean_norm() + stem.euclidean_norm() {
            continue;
        }
        if reverse {
            b.end = at;
        } else {
            a.start = at;
        }
        a.end = turn;
        b.start = turn;
        moved = true;
    }
    if moved {
        items.retain(|item| !matches!(item, BoardTrack::Track(t) if t.net == net && t.start == t.end));
    }
    moved
}
