use super::{Board, BoardChange, BoardTrack, END_INSET, Job, Measured, Seg, Track, V2, added, stretches};
use crate::core::pcb_route_limits::CopperIds;

const MAX_HEIGHT: i32 = 4_000_000;

struct Obstacle {
    line: Seg,
    reach: i32,
}

fn obstacles(board: &Board, changes: &[BoardChange], track: &Track, clearance: i32) -> Vec<Obstacle> {
    let mut obstacles = Vec::new();
    let axis = Seg::new(track.start, track.end);
    let mut add = |a: V2, b: V2, radius: i32| {
        let reach = radius + track.width / 2 + track.width.max(clearance);
        let line = Seg::new(a, b);
        if axis.distance_seg(&line) <= reach + MAX_HEIGHT {
            obstacles.push(Obstacle { line, reach });
        }
    };
    for item in board.tracks.iter().chain(changes.iter().filter_map(added)) {
        match item {
            BoardTrack::Track(t) if t.layer == track.layer && t.uuid != track.uuid => {
                add(t.start, t.end, t.width / 2);
            }
            BoardTrack::Via(v) if v.is_on_layer(track.layer, board) => add(v.pos, v.pos, v.width(track.layer) / 2),
            _ => {}
        }
    }
    for pad in board.footprints.iter().flat_map(|fp| &fp.pads).filter(|p| p.is_on_layer(track.layer)) {
        let size = pad.size(track.layer);
        let pos = pad.shape_pos(track.layer);
        add(pos, pos, size.x.max(size.y) / 2);
    }
    obstacles
}

fn clear(path: &[V2], obstacles: &[Obstacle]) -> bool {
    path.windows(2).all(|p| {
        let line = Seg::new(p[0], p[1]);
        obstacles.iter().all(|o| line.squared_distance_seg(&o.line) >= i64::from(o.reach).pow(2))
    })
}

fn fold(track: &Track, obstacles: &[Obstacle], gain: &mut i64, height_limit: i32, job: &Job) -> Vec<V2> {
    let d = track.end - track.start;
    let (x, y) = (d.x.signum(), d.y.signum());
    let scale = f64::from(x).hypot(f64::from(y));
    let step = ((0.75 * f64::from(track.width)).max(END_INSET) / scale).ceil() as i32;
    let point = |u, v| track.start + V2::new(x * u - y * v, y * u + x * v);
    let length = d.x.abs().max(d.y.abs());
    let mut path = vec![track.start];
    let mut at = 3 * step;
    let correction = (2.0 - std::f64::consts::SQRT_2) * 2.0 * f64::from(step);
    while at + 9 * step <= length && *gain > 0 && !job.cancelled() {
        let top = ((*gain as f64 / (2.0 * scale) + correction).round() as i32).min((f64::from(height_limit) / scale) as i32);
        let mut best = None;
        for sign in [1, -1] {
            let mut h = top;
            while h >= 2 * step && best.as_ref().is_none_or(|(height, _)| h > *height) {
                let points = [
                    point(at, 0),
                    point(at + step, sign * step),
                    point(at + step, sign * (h - step)),
                    point(at + 2 * step, sign * h),
                    point(at + 4 * step, sign * h),
                    point(at + 5 * step, sign * (h - step)),
                    point(at + 5 * step, sign * step),
                    point(at + 6 * step, 0),
                ];
                if clear(&points, obstacles) {
                    best = Some((h, points));
                    break;
                }
                h -= step;
            }
        }
        if let Some((height, points)) = best {
            path.extend(points);
            *gain -= ((f64::from(height) - correction) * 2.0 * scale).round() as i64;
            at += 8 * step;
        } else {
            at += 2 * step;
        }
    }
    path.push(track.end);
    path.dedup();
    path
}

pub(super) fn propose(board: &Board, current: &[BoardChange], laid: &[BoardChange], net: i32, measured: &Measured, target: std::ops::RangeInclusive<i64>, clearance: i32, job: &Job) -> Option<Vec<BoardChange>> {
    let candidates = stretches(current, laid, net, &measured.items);
    if clearance > 0 && candidates.iter().all(|t| t.width >= clearance) {
        return None;
    }
    let aim = *target.end();
    for height_limit in [1_000_000, 2_000_000, MAX_HEIGHT] {
        let mut next = current.to_vec();
        let mut ids = CopperIds::new(board, current);
        let mut gain = aim - measured.length;
        for track in &candidates {
            let d = track.end - track.start;
            if track.locked || !(1..=MAX_HEIGHT).contains(&track.width) || (d.x != 0 && d.y != 0 && d.x.abs() != d.y.abs()) {
                continue;
            }
            if job.cancelled() {
                return None;
            }
            let obstacles = obstacles(board, &next, track, clearance);
            let path = fold(track, &obstacles, &mut gain, height_limit, job);
            if path.len() == 2 {
                continue;
            }
            let index = next.iter().position(|c| added(c).is_some_and(|t| t.uuid() == track.uuid))?;
            let BoardChange::Add { group, .. } = next.remove(index) else { return None };
            for p in path.windows(2) {
                let mut item = BoardTrack::Track(Track { start: p[0], end: p[1], ..track.clone() });
                ids.assign(&mut item);
                next.push(BoardChange::Add { item, group });
            }
            if gain <= aim - target.start() {
                return Some(next);
            }
        }
    }
    None
}
