use std::collections::BTreeSet;

use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::pad::Pad;
use crate::pcb::padstack::PadShape;
use crate::pcb::track::{BoardTrack, Track};

use super::super::pcb_route_auto::PAD_ERROR;
use super::super::pcb_route_couple::paired_lengths;
use super::super::pcb_route_spec::Spec;
use super::branches::straighten;
use super::tails::trail;

struct End<'a> {
    pad: &'a Pad,
    trace: &'a Track,
    edges: Vec<usize>,
    points: Vec<V2>,
}

fn end<'a>(items: &'a [BoardTrack], pad: &'a Pad) -> Option<End<'a>> {
    for (i, item) in items.iter().enumerate() {
        let BoardTrack::Track(t) = item else { continue };
        if t.net != pad.net || t.locked || t.mid.is_some() || !pad.is_on_layer(t.layer) || pad.shape_pos(t.layer) != pad.pos {
            continue;
        }
        for tip in [t.start, t.end] {
            if !pad.hit_test_on_layer(tip, 0, t.layer, PAD_ERROR) || items.iter().any(|item| matches!(item, BoardTrack::Via(v) if v.net == t.net && v.pos == tip)) {
                continue;
            }
            let (edges, points, _) = trail(items, i, t, tip);
            if !edges.is_empty() {
                return Some(End { pad, trace: t, edges, points });
            }
        }
    }
    None
}

#[derive(Default)]
struct Edit {
    remove: BTreeSet<usize>,
    add: Vec<BoardTrack>,
}

impl Edit {
    fn replace(&mut self, arm: &End<'_>, count: usize, points: &[V2]) {
        self.remove.extend(&arm.edges[..count]);
        for w in points.windows(2) {
            if w[0] != w[1] {
                self.add.push(BoardTrack::Track(Track { start: w[0], end: w[1], ..arm.trace.clone() }));
            }
        }
    }

    fn apply(self, old: &[BoardTrack]) -> Vec<BoardTrack> {
        let mut next: Vec<_> = old.iter().enumerate().filter(|(i, _)| !self.remove.contains(i)).map(|(_, t)| t.clone()).collect();
        next.extend(self.add);
        next
    }
}

fn direction(d: V2) -> V2 {
    V2::new(d.x.signum(), d.y.signum())
}

fn converge(arms: [&End<'_>; 2], pitch: i32) -> Option<Edit> {
    let [a, b] = arms;
    let &[tip, corner, far, ..] = a.points.as_slice() else { return None };
    let &[start, bend, along, ..] = b.points.as_slice() else { return None };
    let u = direction(corner - tip);
    let v = direction(start - tip);
    let shift = (bend - tip).dot(v) as i32 - pitch;
    let diagonal = u + v;
    let step = (far - corner).dot(u) as i32;
    if u.squared_euclidean_norm() != 1
        || v.squared_euclidean_norm() != 1
        || u.dot(v) != 0
        || direction(along - bend) != u
        || direction(bend - start) != u - v
        || shift <= 0
        || step <= shift
        || far - corner != diagonal * step
        || (corner + diagonal * shift - bend).dot(u) <= 0
    {
        return None;
    }
    let mut edit = Edit::default();
    edit.replace(a, 2, &[tip, tip + diagonal * shift, corner + diagonal * shift, far]);
    Some(edit)
}

fn narrow_exit(arms: [&End<'_>; 2], pitch: i32) -> Option<Edit> {
    let [a, b] = arms;
    let &[tip, corner, far, ..] = a.points.as_slice() else { return None };
    let &[start, bend, last, ..] = b.points.as_slice() else { return None };
    let u = direction(corner - tip);
    let v = direction(start - tip);
    if u.squared_euclidean_norm() != 1
        || v.squared_euclidean_norm() != 1
        || u.dot(v) != 0
        || direction(bend - start) != u
        || direction(far - corner) != u - v
        || direction(last - bend) != u - v
    {
        return None;
    }
    let shorten = |arm: &End<'_>| {
        let half = super::direct::half_pad(arm.pad, &[arm.trace.layer])?;
        let width = half.dot(v).abs();
        let inset = half.dot(u).abs() - width;
        let offset = arm.points[0] - arm.pad.pos;
        if inset <= 0 || inset <= offset.dot(u) || offset.dot(v).abs() * 2 + i64::from(arm.trace.width) > width * 2 {
            return None;
        }
        Some(arm.points[0] + u * ((inset - offset.dot(u)) as i32))
    };
    let x = shorten(a)?;
    let y = shorten(b)?;
    let shift = (start - tip).dot(v) as i32 - pitch;
    let turn = corner - (u - v) * shift;
    if shift <= 0 || (turn - x).dot(u) <= i64::from(shift) || (bend - y).dot(u) <= 0 {
        return None;
    }
    let mut edit = Edit::default();
    edit.replace(a, 2, &[x, x + (u + v) * shift, turn, far]);
    edit.replace(b, 1, &[y, bend]);
    Some(edit)
}

fn staggered(arms: [&End<'_>; 2], pitch: i32, reach: i32) -> Option<Edit> {
    let [a, b] = arms;
    let &[_, corner, start, ..] = a.points.as_slice() else { return None };
    let &[_, _, bend, other, ..] = b.points.as_slice() else { return None };
    let u = direction(corner - start);
    if u.squared_euclidean_norm() != 1 || direction(bend - other) != u {
        return None;
    }
    let axis = V2::new(-u.y, u.x);
    let v = axis * (other - start).dot(axis).signum() as i32;
    if v == V2::default() || (other - start).dot(v) != i64::from(pitch) || direction(a.points[0] - corner) != u + v || direction(b.points[0] - b.points[1]) != v {
        return None;
    }
    let point = |x, y| start + u * x + v * y;
    let x = |p: V2| (p - start).dot(u) as i32;
    let y = |p: V2| (p - start).dot(v) as i32;
    let first = a.pad.pos - u * reach;
    let edge = (f64::from(reach) / std::f64::consts::SQRT_2).floor() as i32;
    let second = b.pad.pos + (u - v) * edge;
    let cut = x(first) - y(first);
    let inner = cut + pitch - (f64::from(pitch) * std::f64::consts::SQRT_2).ceil() as i32;
    let rise = x(second) - inner;
    if cut <= 0 || y(first) <= pitch || inner <= x(other) || rise <= 0 || y(second) < pitch + rise {
        return None;
    }
    let mut edit = Edit::default();
    edit.replace(a, 2, &[start, point(cut, 0), first]);
    edit.replace(b, 3, &[other, point(inner, pitch), point(x(second), pitch + rise), second]);
    Some(edit)
}

fn shift_bend(arm: &End<'_>) -> Option<Edit> {
    let &[tip, bend, corner, far, ..] = arm.points.as_slice() else { return None };
    let rising = bend - tip;
    let along = corner - bend;
    if direction(rising).squared_euclidean_norm() != 2
        || direction(far - corner) != direction(rising)
        || direction(along).squared_euclidean_norm() != 1
        || along.dot(rising) <= 0
    {
        return None;
    }
    let mut edit = Edit::default();
    edit.replace(arm, 3, &[tip, tip + along, far]);
    Some(edit)
}

struct Fork {
    centre: V2,
    along: V2,
    across: V2,
    pitch: i32,
    radius: i32,
    bevel: i32,
    spacing: i32,
}

impl Fork {
    fn point(&self, x: i32, y: i32) -> V2 {
        self.centre + self.along * x + self.across * y
    }

    fn local(&self, p: V2) -> V2 {
        let d = p - self.centre;
        V2::new(d.dot(self.along) as i32, d.dot(self.across) as i32)
    }

    fn split(&self, arms: [&End<'_>; 2], count: [usize; 2]) -> Option<Edit> {
        let mut edit = Edit::default();
        let [a, b] = [0, 1].map(|i| self.local(arms[i].points[count[i]]));
        let [u, v] = [0, 1].map(|i| direction(self.local(arms[i].points[count[i] - 1]) - self.local(arms[i].points[count[i]])));
        if u != v || u.x != 1 {
            return None;
        }
        let middle = if u.y == 0 {
            if a.y - b.y < self.pitch || a.y - b.y > self.pitch + self.bevel {
                return None;
            }
            [a.y, b.y]
        } else {
            let separation = (a.y - b.y) - u.y * (a.x - b.x);
            if (separation - self.pitch * 2).abs() > self.pitch {
                return None;
            }
            [self.pitch - self.pitch / 2, -self.pitch / 2]
        };
        for (i, sign) in [1, -1].into_iter().enumerate() {
            let anchor = arms[i].points[count[i]];
            let here = self.local(anchor);
            let y = middle[i];
            let join = here.x + u.y * (y - here.y);
            let tip = sign * (self.spacing - self.radius + self.bevel);
            if join < here.x || join >= -self.bevel || sign * (tip - y) <= self.bevel {
                return None;
            }
            edit.replace(arms[i], count[i], &[anchor, self.point(join, y), self.point(-self.bevel, y), self.point(0, y + sign * self.bevel), self.point(0, tip)]);
        }
        Some(edit)
    }

    fn around(&self, arms: [&End<'_>; 2], count: [usize; 2]) -> Option<Edit> {
        let mut edit = Edit::default();
        let mut arrival = [0; 2];
        for (i, sign) in [1, -1].into_iter().enumerate() {
            let anchor = arms[i].points[count[i]];
            let start = self.local(anchor);
            let front = self.local(arms[i].points[count[i] - 1]);
            if direction(front - start) != V2::new(1, 1) || start.y >= -self.spacing {
                return None;
            }
            let x = -self.radius - self.pitch - self.bevel - if i == 0 { self.pitch } else { 0 };
            let y = sign * self.pitch / 2;
            let bend = if i == 0 { self.bevel + (f64::from(self.pitch) * (2.0 - std::f64::consts::SQRT_2)).ceil() as i32 } else { self.bevel };
            let tip = sign * (self.spacing - self.radius + self.bevel);
            arrival[i] = start.y + x - start.x;
            if x <= start.x || arrival[i] >= y - bend || x + bend >= -self.bevel || sign * (tip - y) <= self.bevel {
                return None;
            }
            edit.replace(
                arms[i],
                count[i],
                &[
                    anchor,
                    self.point(x, arrival[i]),
                    self.point(x, y - bend),
                    self.point(x + bend, y),
                    self.point(-self.bevel, y),
                    self.point(0, y + sign * self.bevel),
                    self.point(0, tip),
                ],
            );
        }
        ((arrival[0] - arrival[1]).abs() <= self.pitch).then_some(edit)
    }
}

fn trim(arms: [&End<'_>; 2], radius: i32) -> Option<Edit> {
    let mut edit = Edit::default();
    for arm in arms {
        let inside = |p: V2| (p - arm.pad.pos).squared_euclidean_norm() <= i64::from(radius).pow(2);
        let count = arm.points.iter().position(|&p| !inside(p))?;
        if count == 0 {
            return None;
        }
        let from = arm.points[count];
        let delta = arm.points[count - 1] - from;
        let d = direction(delta);
        let mut hi = delta.x.abs().max(delta.y.abs());
        if d * hi != delta {
            return None;
        }
        let mut lo = 0;
        while hi - lo > 1 {
            let mid = lo + (hi - lo) / 2;
            if inside(from + d * mid) {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        edit.replace(arm, count, &[from, from + d * hi]);
    }
    Some(edit)
}

fn alternatives(arms: [&End<'_>; 2], pitch: i32, offer: &mut impl FnMut(Edit)) {
    let [a, b] = arms;
    let layer = a.trace.layer;
    let width = a.trace.width;
    if layer != b.trace.layer || width != b.trace.width {
        return;
    }
    if arms.iter().all(|arm| super::direct::half_pad(arm.pad, &[layer]).is_some()) {
        for pair in [arms, [b, a]] {
            if let Some(edit) = narrow_exit(pair, pitch) {
                offer(edit);
            }
            if let Some(edit) = shift_bend(pair[0]) {
                offer(edit);
            }
            if let Some(edit) = converge(pair, pitch) {
                offer(edit);
            }
        }
        return;
    }
    let radius = a.pad.size(layer).x / 2;
    let bevel = (width + 1) / 2 + 10_000;
    if radius <= bevel
        || arms.iter().any(|arm| {
            arm.pad.shape(layer) != PadShape::Circle || arm.pad.size(layer).x / 2 != radius || arm.pad.padstack.drill.size.x / 2 + width / 2 > radius - bevel
        })
    {
        return;
    }
    if let Some(edit) = trim(arms, radius - bevel) {
        offer(edit);
    }
    for pair in [arms, [b, a]] {
        if let Some(edit) = staggered(pair, pitch, radius - bevel) {
            offer(edit);
        }
    }
    let apart = a.pad.pos - b.pad.pos;
    let across = direction(apart);
    let spacing = apart.euclidean_norm() / 2;
    if across.squared_euclidean_norm() != 1 || spacing < radius + pitch / 2 {
        return;
    }
    let centre = b.pad.pos + across * spacing;
    let axis = V2::new(across.y, -across.x);
    for along in [axis, -axis] {
        for (ends, across) in [(arms, across), ([b, a], -across)] {
            let fork = Fork { centre, along, across, pitch, radius, bevel, spacing };
            for i in 1..=ends[0].edges.len().min(4) {
                for j in 1..=ends[1].edges.len().min(4) {
                    let count = [i, j];
                    if let Some(edit) = fork.split(ends, count) {
                        offer(edit);
                    }
                    if let Some(edit) = fork.around(ends, count) {
                        offer(edit);
                    }
                }
            }
        }
    }
}

fn better(items: &[BoardTrack], trial: &[BoardTrack], nets: [i32; 2], pitch: i32) -> bool {
    let reach = (i64::from(pitch) * 13 / 10) as i32;
    let (before, paired) = paired_lengths(items, nets, reach);
    let (after, shared) = paired_lengths(trial, nets, reach);
    after > 0.0 && after - shared + 1.0 < before - paired && shared * before > paired * after
}

fn pitch_at(spec: &mut Spec, t: &Track, at: V2) -> i32 {
    let sizes = spec.sizes(t.net, t.layer, at);
    t.width + sizes.pair_gap.unwrap_or(sizes.clearance).max(sizes.pair_gap_min)
}

pub(in crate::core) fn gather(board: &Board, spec: &mut Spec, nets: [i32; 2], items: &mut Vec<BoardTrack>) -> bool {
    let mut changed = false;
    let [p, n] = nets.map(|net| board.footprints.iter().flat_map(|fp| &fp.pads).filter(|pad| pad.net == net).collect::<Vec<_>>());
    let distance = |a: &Pad, b: &Pad| (a.pos - b.pos).squared_euclidean_norm();
    for &a in &p {
        let Some(&b) = n.iter().min_by_key(|b| distance(a, b)) else { continue };
        if p.iter().any(|other| distance(other, b) < distance(a, b)) {
            continue;
        }
        let (Some(first), Some(second)) = (end(items, a), end(items, b)) else { continue };
        let arms = [&first, &second];
        let pitch = arms.iter().map(|arm| pitch_at(spec, arm.trace, arm.pad.pos)).max().unwrap();
        if distance(a, b) > (i64::from(pitch) * 16).pow(2) {
            continue;
        }
        let mut best = None::<Vec<BoardTrack>>;
        alternatives(arms, pitch, &mut |edit| {
            let trial = edit.apply(items);
            if better(best.as_deref().unwrap_or(items), &trial, nets, pitch) {
                best = Some(trial);
            }
        });
        if let Some(trial) = best {
            *items = trial;
            changed = true;
        }
    }
    let pitch = items
        .iter()
        .filter_map(|item| {
            let BoardTrack::Track(t) = item else { return None };
            t.layer.is_external_copper().then(|| pitch_at(spec, t, t.start))
        })
        .max()
        .unwrap_or_default();
    let mut trial = items.clone();
    if pitch > 0 && straighten(board, &mut trial, nets, pitch) && better(items, &trial, nets, pitch) {
        *items = trial;
        changed = true;
    }
    changed
}
