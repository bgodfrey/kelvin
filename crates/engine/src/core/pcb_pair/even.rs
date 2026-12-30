use crate::geom::V2;

use super::super::pcb_escape::outline::segment_to_segment;
use super::super::pcb_escape::problem::apart;
use super::trace::Duo;
use super::world::{Piece, World};

const HEIGHTS: [f64; 4] = [3.0, 2.0, 1.0, 0.6];
const FLAT: f64 = 2.0;
const SMALLEST: f64 = 0.5;
const CLOSED: f64 = 10_000.0;
const COUPLED: f64 = 1.1;

struct Run {
    line: usize,
    at: usize,
    out: (f64, f64),
}

fn along(a: V2, b: V2) -> (f64, f64) {
    let length = apart(a, b);
    (f64::from(b.x - a.x) / length, f64::from(b.y - a.y) / length)
}

fn moved(at: V2, way: (f64, f64), by: f64) -> V2 {
    V2::new(at.x + (way.0 * by).round() as i32, at.y + (way.1 * by).round() as i32)
}

fn runs(world: &World, duo: &Duo, short: usize) -> Vec<Run> {
    let mut found = Vec::new();
    for (line, (layer, points)) in duo.strands[short].lines.iter().enumerate() {
        let near = f64::from(world.style.pitch(*layer)) * COUPLED;
        let mates: Vec<(V2, V2)> =
            duo.strands[1 - short].lines.iter().filter(|(on, _)| on == layer).flat_map(|(_, mate)| mate.windows(2).map(|pair| (pair[0], pair[1]))).collect();
        for (at, pair) in points.windows(2).enumerate() {
            let middle = V2::new(pair[0].x + (pair[1].x - pair[0].x) / 2, pair[0].y + (pair[1].y - pair[0].y) / 2);
            let (x, y) = along(pair[0], pair[1]);
            let beside = |out: (f64, f64)| {
                let probe = moved(middle, out, f64::from(world.style.pitch(*layer)));
                mates.iter().any(|&(a, b)| segment_to_segment(a, b, probe, probe) < near - f64::from(world.style.pitch(*layer)))
            };
            match (beside((-y, x)), beside((y, -x))) {
                (true, false) => found.push(Run { line, at, out: (y, -x) }),
                (false, true) => found.push(Run { line, at, out: (-y, x) }),
                _ => {}
            }
        }
    }
    found
}

fn bump(from: V2, way: (f64, f64), out: (f64, f64), high: f64, flat: f64) -> [V2; 4] {
    let top = |by: f64| moved(moved(from, way, by), out, high);
    [from, top(high), top(high + flat), moved(from, way, 2.0 * high + flat)]
}

fn compact(world: &World, duo: &mut Duo, short: usize, nets: [i32; 2], missing: f64, runs: &[Run], fits: &impl Fn(&Piece) -> bool) -> bool {
    let mut candidates: Vec<_> = runs.iter().collect();
    candidates.sort_by_key(|run| {
        let points = &duo.strands[short].lines[run.line].1;
        std::cmp::Reverse(apart(points[run.at], points[run.at + 1]) as i32)
    });
    for count in 2..=5 {
        for run in &candidates {
            let (layer, points) = &duo.strands[short].lines[run.line];
            let (a, b) = (points[run.at], points[run.at + 1]);
            let (way, len) = (along(a, b), apart(a, b));
            let width = f64::from(world.style.widths[*layer]);
            let c = width * 0.71;
            let flat = 3. * width;
            let gap = 6. * width;
            let span = 4. * c + flat;
            let used = span * count as f64 + gap * (count - 1) as f64;
            let h = missing / (2. * count as f64) + (4. - 2. * std::f64::consts::SQRT_2) * c;
            if h < 2. * c + 1.01 * width || h > 10. * width || used + 4. * width > len {
                continue;
            }
            let here = |u: f64, v: f64| moved(moved(a, way, u), run.out, v);
            let shape = [(0., 0.), (c, c), (c, h - c), (2. * c, h), (2. * c + flat, h), (3. * c + flat, h - c), (3. * c + flat, c), (4. * c + flat, 0.)];
            let last = len - used - 2. * width;
            let start = f64::min(10. * width, last);
            for (mut offset, end) in [(start, last), (2. * width, start - 1.)] {
                while offset <= end {
                    let mut points = Vec::new();
                    for i in 0..count {
                        points.extend(shape.map(|(u, v)| here(offset + (span + gap) * i as f64 + u, v)));
                    }
                    if points
                        .windows(2)
                        .all(|p| fits(&Piece { layer: Some(*layer), net: nets[short], a: p[0], b: p[1], radius: world.style.widths[*layer] / 2, gap: 0 }))
                    {
                        duo.strands[short].lines[run.line].1.splice(run.at + 1..run.at + 1, points);
                        return true;
                    }
                    offset += width;
                }
            }
        }
    }
    false
}

pub(super) fn even(world: &World, duo: &mut Duo, timed: bool, (nets, leads): ([i32; 2], [f64; 2]), fits: impl Fn(&Piece) -> bool) {
    let lengths = [0, 1].map(|side| duo.strands[side].length() + leads[side]);
    let short = usize::from(lengths[1] < lengths[0]);
    let mut missing = lengths[1 - short] - lengths[short];
    if missing <= CLOSED {
        return;
    }
    let mut runs = runs(world, duo, short);
    if timed && world.mode == super::world::Mode::Matched && compact(world, duo, short, nets, missing, &runs, &fits) {
        return;
    }
    if duo.uneven[1] > duo.uneven[0] {
        runs.reverse();
    }
    let gain = 2.0 * (std::f64::consts::SQRT_2 - 1.0);
    let mut added: Vec<(usize, usize, Vec<V2>)> = Vec::new();
    for run in runs {
        let (layer, points) = &duo.strands[short].lines[run.line];
        let (a, b) = (points[run.at], points[run.at + 1]);
        let width = f64::from(world.style.widths[*layer]);
        let (way, length) = (along(a, b), apart(a, b));
        let mut extra = Vec::new();
        let mut from = FLAT * width;
        while missing > CLOSED {
            let shape_of = |most: f64| {
                let count = (missing / (gain * most * width)).ceil();
                let high = (missing / gain / count).max(SMALLEST * width).min(missing / gain);
                let shape = bump(moved(a, way, from), way, run.out, high, FLAT * width);
                let ends = from + 2.0 * high + 2.0 * FLAT * width;
                let piece = |pair: &[V2]| Piece { layer: Some(*layer), net: nets[short], a: pair[0], b: pair[1], radius: world.style.widths[*layer] / 2, gap: 0 };
                (ends <= length && shape.windows(2).all(|pair| fits(&piece(pair)))).then_some((shape, ends))
            };
            let Some((shape, ends)) = HEIGHTS.into_iter().find_map(shape_of) else {
                from += width;
                if from > length {
                    break;
                }
                continue;
            };
            missing -= shape.windows(2).map(|pair| apart(pair[0], pair[1])).sum::<f64>() - apart(shape[0], shape[3]);
            extra.extend(shape);
            from = ends;
        }
        if !extra.is_empty() {
            added.push((run.line, run.at, extra));
        }
    }
    added.sort_by_key(|&(line, at, _)| std::cmp::Reverse((line, at)));
    for (line, at, extra) in added {
        duo.strands[short].lines[line].1.splice(at + 1..at + 1, extra);
    }
}
