use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::track::BoardTrack;

use super::super::pcb_escape::outline::point_to_segment;
use super::super::pcb_escape::problem::apart;

fn direction(d: V2) -> V2 {
    V2::new(d.x.signum(), d.y.signum())
}

fn length(line: &[V2], width: i32) -> f64 {
    line.windows(2).map(|p| apart(p[0], p[1])).filter(|&d| d >= f64::from(width)).sum()
}

struct Arm {
    edges: Vec<usize>,
    line: Vec<V2>,
    at: usize,
    tail: usize,
    diagonal_turn: V2,
    along: V2,
    out: V2,
    width: i32,
    target: f64,
}

fn arms(board: &Board, items: &[BoardTrack], net: i32) -> Vec<Arm> {
    let vias: Vec<_> = board
        .tracks
        .iter()
        .filter_map(|item| match item {
            BoardTrack::Via(v) if v.net == net => Some(v.pos),
            _ => None,
        })
        .collect();
    let mut found = Vec::new();
    for item in items {
        let BoardTrack::Track(t) = item else { continue };
        if t.net != net || t.layer.is_external_copper() || t.width < 2 {
            continue;
        }
        for start in [t.start, t.end].into_iter().filter(|p| vias.contains(p)) {
            let mut edges = Vec::new();
            let mut line = vec![start];
            let mut at = start;
            loop {
                let mut next = items.iter().enumerate().filter_map(|(i, item)| {
                    let BoardTrack::Track(s) = item else { return None };
                    if s.net != net || s.layer != t.layer || edges.last() == Some(&i) {
                        return None;
                    }
                    let end = if s.start == at {
                        s.end
                    } else if s.end == at {
                        s.start
                    } else {
                        return None;
                    };
                    Some((i, s, end))
                });
                let Some((i, s, end)) = next.next() else { break };
                if next.next().is_some() || s.mid.is_some() || s.locked || s.width != t.width || edges.contains(&i) {
                    break;
                }
                edges.push(i);
                line.push(end);
                at = end;
                if vias.contains(&at) {
                    if let Some(arm) = folded(edges, line, t.width) {
                        found.push(arm);
                    }
                    break;
                }
            }
        }
    }
    found
}

fn folded(edges: Vec<usize>, line: Vec<V2>, width: i32) -> Option<Arm> {
    let dirs: Vec<_> = line.windows(2).map(|p| direction(p[1] - p[0])).collect();
    let turn = |d: &[V2]| {
        let (a, b) = (d[3], d[1]);
        a.dot(b) == 0 && d == [direction(a + b), b, direction(a + b), a, direction(a - b), -b, direction(a - b)]
    };
    let at = dirs.windows(9).position(|d| d[0] == d[8] && d[0] == d[4] && d[0].squared_euclidean_norm() == 1 && turn(&d[1..8]))?;
    let (along, out) = (dirs[at], dirs[at + 2]);
    let angle = along - out;
    if at == 0 || dirs[at - 1] != angle || dirs.get(at + 9) != Some(&angle) {
        return None;
    }
    let last = dirs.iter().rposition(|&d| d == angle)?;
    let diagonal = at + 9 + dirs[at + 9..last].windows(7).position(|d| d[3] == angle && turn(d))?;
    let diagonal_turn = line[diagonal + 3];
    if (line[last + 1] - line[at + 9]).cross(angle).abs() > i64::from(width) {
        return None;
    }
    let target = length(&line, width);
    Some(Arm { edges, line, at, tail: last + 1, diagonal_turn, along, out, width, target })
}

impl Arm {
    fn route(&self, shift: i32, drop: i32) -> Option<(usize, Vec<V2>)> {
        let Self { along: a, out: b, at, width: w, .. } = *self;
        let mut p = self.line[..at].to_vec();
        if at >= 2 && apart(p[at - 1], self.line[at]) < f64::from(w) && direction(p[at - 1] - p[at - 2]) == a - b {
            p.pop();
        }
        let i = p.len();
        p.extend(self.line[at..at + 9].iter().enumerate().map(|(j, &v)| v + (a - b) * shift - b * if j >= 7 { drop } else { 0 }));
        let end = self.line[self.tail];
        let delta = end - p[i + 8];
        let span = (delta.dot(a) + delta.dot(b)) as i32;
        if span <= w || delta.dot(b) >= -i64::from(w) {
            return None;
        }
        p.push(p[i + 8] + a * span);
        p.extend_from_slice(&self.line[self.tail..]);
        Some((i, p))
    }
}

fn tune(p: &mut Vec<V2>, i: usize, arm: &Arm) -> Option<()> {
    let (w, a, b) = (arm.width, arm.along, arm.out);
    let missing = arm.target - length(p, w);
    if missing.abs() <= 2. {
        return Some(());
    }
    bend(p, i + 2, b, -a, w, missing)
}

pub(super) fn bend(p: &mut Vec<V2>, at: usize, along: V2, out: V2, w: i32, missing: f64) -> Option<()> {
    let c = (0.71 * f64::from(w)).round() as i32;
    let h = (missing / 2. + (4. - 2. * std::f64::consts::SQRT_2) * f64::from(c)).round() as i32;
    let top = 3 * w;
    if h < 2 * c + w || h > 10 * w || apart(p[at], p[at + 1]) < f64::from(12 * w + top + 4 * c) {
        return None;
    }
    let from = p[at] + along * (10 * w);
    let shape = [(0, 0), (c, c), (h - c, c), (h, 2 * c), (h, 2 * c + top), (h - c, 3 * c + top), (c, 3 * c + top), (0, 4 * c + top)];
    p.splice(at + 1..at + 1, shape.map(|(x, y)| from + out * x + along * y));
    Some(())
}

fn fit(board: &Board, layer: PcbLayerId, pair: [&Arm; 2]) -> Option<[Vec<V2>; 2]> {
    let [p, n] = pair;
    let w = p.width;
    let vias: Vec<_> = board
        .tracks
        .iter()
        .filter_map(|item| {
            let BoardTrack::Via(v) = item else { return None };
            if !v.layer_set(board.copper_layer_count, false, false).contains(layer) {
                return None;
            }
            Some((v.pos, f64::from(v.padstack.copper_layer(layer).shape.size.x + 3 * w) / 2.))
        })
        .collect();
    for shift in (0..=p.width * 3).step_by((w / 2) as usize) {
        for drop in (0..=w * 12).step_by((w / 2) as usize) {
            let (Some((i, mut left)), Some((j, mut right))) = (p.route(shift, drop), n.route(shift, drop)) else { continue };
            let lift = ((p.target - length(&left, w)) / 2.).round() as i32;
            if lift <= 0 {
                continue;
            }
            for point in left[i + 3..i + 7].iter_mut().chain(&mut right[j + 3..j + 7]) {
                *point = *point + p.out * lift;
            }
            if tune(&mut right, j, n).is_none() || (length(&right, w) - n.target).abs() > 2. || (length(&left, w) - p.target).abs() > 2. {
                continue;
            }
            let clear = |path: &[V2]| path.windows(2).all(|s| vias.iter().all(|&(v, r)| point_to_segment(v, s[0], s[1]) >= r));
            if clear(&left[i..i + 10]) && clear(&right[j..right.len() - (n.line.len() - n.tail)]) {
                return Some([left, right]);
            }
        }
    }
    None
}

pub(in crate::core) fn condense(board: &Board, items: &mut Vec<BoardTrack>, nets: [i32; 2]) -> bool {
    let [positive, negative] = nets.map(|net| arms(board, items, net));
    let layer = |a: &Arm| items[a.edges[0]].layer();
    let Some(pair) = positive
        .iter()
        .flat_map(|p| negative.iter().map(move |n| [p, n]))
        .filter(|&[p, n]| {
            let pitch = p.line[p.at + 3] - n.line[n.at + 3];
            layer(p) == layer(n)
                && p.width == n.width
                && p.along == n.along
                && p.out == n.out
                && apart(p.diagonal_turn, n.diagonal_turn) <= 5. * f64::from(p.width)
                && pitch.dot(p.along) > 0
                && pitch.euclidean_norm() <= 5 * p.width
        })
        .max_by_key(|[p, n]| (p.target + n.target) as i64)
    else {
        return false;
    };
    let Some(paths) = fit(board, layer(pair[0]), pair) else { return false };
    if pair.iter().zip(&paths).any(|(arm, path)| path.len() > arm.line.len()) {
        return false;
    }
    let mut remove = Vec::new();
    for (arm, path) in pair.into_iter().zip(paths) {
        for (&index, seg) in arm.edges.iter().zip(path.windows(2)) {
            let BoardTrack::Track(t) = &mut items[index] else { unreachable!() };
            (t.start, t.end) = (seg[0], seg[1]);
        }
        remove.extend_from_slice(&arm.edges[path.len() - 1..]);
    }
    remove.sort_unstable();
    for index in remove.into_iter().rev() {
        items.remove(index);
    }
    true
}
