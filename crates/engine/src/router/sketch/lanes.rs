// Port of Backplane KiCad bp.17.3 pcbnew/router/pns_sketch_router.cpp (SKETCH_ROUTER::guideReversed,
// orientedCorridor, laneCorridor and bendInnerness).

use std::f64::consts::PI;
use std::time::Instant;

use crate::geom::seg::Seg;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::vector2d::{V2, V2D};

use super::geometry::{
    diagonal, dir_length, directed_path, nearest_direction, offset_polyline, opposite, sample_segment, simplify_exact, step, turn_steps,
};
use super::{trace, Connection, SketchExit, SketchRouter};

pub(super) struct Lane {
    pub path: ShapeLineChain,
    pub start_room: i32,
    pub end_room: i32,
}

#[derive(Clone, Copy)]
struct Join {
    pt: V2,
    segment: i32,
    along: f64,
}

struct LaneFit {
    body: ShapeLineChain,
    sketched: ShapeLineChain,
    vertex_along: Vec<f64>,
    joins: Vec<Join>,
    lane_pitch: i32,
    orthogonal: bool,
    deadline: Instant,
}

fn heading(seg: &Seg) -> Option<u8> {
    nearest_direction((seg.b - seg.a).to_v2d())
}

fn turn_between(a: &Seg, b: &Seg) -> u8 {
    match (heading(a), heading(b)) {
        (Some(a), Some(b)) => turn_steps(a, b),
        _ => 0,
    }
}

pub(super) fn exit_tip(pad: V2, exit: &SketchExit) -> V2 {
    let steps = (f64::from(exit.length) / dir_length(exit.dir)).ceil() as i32;
    pad + step(exit.dir) * steps
}

fn fanout(pad: V2, exits: &[SketchExit], lane_end: V2, arrive_dir: u8, orthogonal: bool) -> Option<(ShapeLineChain, i32)> {
    if exits.is_empty() {
        let mut best: Option<ShapeLineChain> = None;
        for dir in (0..8).filter(|dir| !(orthogonal && diagonal(*dir))) {
            let path = directed_path(pad, dir, lane_end, arrive_dir, orthogonal);
            if path.point_count() >= 2 && best.as_ref().is_none_or(|best| path.length() < best.length()) {
                best = Some(path);
            }
        }
        return best.map(|path| (path, 0));
    }

    let mut best = None;
    let mut best_score = i64::MAX;
    for exit in exits {
        let tail = directed_path(exit_tip(pad, exit), exit.dir, lane_end, arrive_dir, orthogonal);
        if tail.point_count() < 2 {
            continue;
        }
        let mut path = ShapeLineChain::new();
        path.append(pad, false);
        path.append_chain(&tail);
        let score = path.length() + i64::from(exit.penalty);
        if score < best_score {
            best_score = score;
            best = Some((path, exit.penalty));
        }
    }
    best
}

fn fanout_or_line(pad: V2, exits: &[SketchExit], join: V2, arrive_dir: Option<u8>, orthogonal: bool) -> ShapeLineChain {
    if let Some((path, _)) = arrive_dir.and_then(|dir| fanout(pad, exits, join, dir, orthogonal)).filter(|(path, _)| path.point_count() >= 2) {
        return path;
    }
    let toward = (join - pad).to_v2d().resize(1.0);
    let mut best = None;
    let mut best_dot = -2.0;
    for exit in exits {
        let dot = step(exit.dir).to_v2d().resize(1.0).dot(toward);
        if dot > best_dot {
            best_dot = dot;
            best = Some(exit);
        }
    }
    let mut path = ShapeLineChain::new();
    path.append(pad, false);
    if let Some(exit) = best {
        path.append(exit_tip(pad, exit), false);
    }
    path.append(join, false);
    path
}

fn extend(end: V2, next: V2, pad: V2) -> V2 {
    let dir = (end - next).to_v2d();
    if dir.euclidean_norm() == 0.0 {
        return end;
    }
    let reach = (pad - end).to_v2d().dot(dir.resize(1.0));
    if reach <= 0.0 { end } else { (end.to_v2d() + dir.resize(reach)).round() }
}

impl LaneFit {
    fn new(lane: &ShapeLineChain, lane_pitch: i32, orthogonal: bool, deadline: Instant) -> LaneFit {
        let mut body = ShapeLineChain::new();
        for i in 1..lane.point_count() - 1 {
            body.append(lane.cpoint(i), false);
        }
        while body.point_count() >= 3 && turn_between(&body.csegment(0), &body.csegment(1)) >= 3 {
            body.remove_one(0);
        }
        while body.point_count() >= 3 && turn_between(&body.csegment(-2), &body.csegment(-1)) >= 3 {
            body.remove_one(body.point_count() - 1);
        }
        let sketched = body.clone();
        let ends = [lane.cpoint(0), lane.clast_point()];

        if body.point_count() >= 2 {
            let mut extended = ShapeLineChain::new();
            extended.append(extend(body.cpoint(0), body.cpoint(1), ends[0]), false);
            extended.append_chain(&body);
            extended.append(extend(body.clast_point(), body.cpoint(-2), ends[1]), false);
            body = simplify_exact(&extended);
        }

        let mut vertex_along = vec![0.0];
        let mut joins = Vec::new();
        let spacing = f64::from((lane_pitch / 4).max(1000));
        let mut total = 0.0;
        for i in 0..body.segment_count() {
            let seg = body.csegment(i);
            let len = f64::from(seg.length());
            let samples = ((len / spacing) as i32).max(1);
            for j in 0..=samples {
                let pt = sample_segment(&seg, i64::from(j), i64::from(samples));
                joins.push(Join { pt, segment: i, along: total + len * f64::from(j) / f64::from(samples) });
            }
            for pad in ends {
                let pt = seg.nearest_point(pad);
                joins.push(Join { pt, segment: i, along: total + f64::from((pt - seg.a).euclidean_norm()) });
            }
            total += len;
            vertex_along.push(total);
        }
        LaneFit { body, sketched, vertex_along, joins, lane_pitch, orthogonal, deadline }
    }

    fn exit_joins(&self, pad: V2, exit: &SketchExit, out: &mut Vec<Join>) {
        let from = exit_tip(pad, exit).to_v2d();
        let dir = step(exit.dir).to_v2d().resize(1.0);
        let mut along = 0.0;
        for i in 0..self.body.segment_count() {
            let seg = self.body.csegment(i);
            let ab = (seg.b - seg.a).to_v2d();
            let len = f64::from(seg.length());
            let det = dir.x * -ab.y - dir.y * -ab.x;
            if det.abs() > 1e-9 {
                let rhs = seg.a.to_v2d() - from;
                let t = (rhs.x * -ab.y - rhs.y * -ab.x) / det;
                let u = (dir.x * rhs.y - dir.y * rhs.x) / det;
                if t >= 0.0 && (0.0..=1.0).contains(&u) {
                    out.push(Join { pt: (from + dir * t).round(), segment: i, along: along + u * len });
                }
            }
            along += len;
        }
    }

    fn skipped_turn(&self, from: f64, to: f64) -> i32 {
        (1..self.body.point_count() - 1)
            .filter(|v| self.vertex_along[*v as usize] > from + 1000.0 && self.vertex_along[*v as usize] < to - 1000.0)
            .map(|v| i32::from(turn_between(&self.body.csegment(v - 1), &self.body.csegment(v))))
            .sum()
    }

    fn strays(&self, path: &ShapeLineChain, max_stray: f64) -> bool {
        (0..path.segment_count()).any(|i| {
            let seg = path.csegment(i);
            let samples = (seg.length() / self.lane_pitch.max(1000)).max(1);
            (0..=samples).any(|j| {
                let pt = sample_segment(&seg, i64::from(j), i64::from(samples));
                (0..self.body.segment_count()).all(|k| f64::from(self.body.csegment(k).distance(pt)) > max_stray)
            })
        })
    }

    fn crosses(&self, path: &ShapeLineChain, join: V2) -> bool {
        (0..path.segment_count()).any(|f| {
            (0..self.sketched.segment_count()).any(|k| {
                let crossing = path.csegment(f).intersect(&self.sketched.csegment(k), false, false);
                crossing.is_some_and(|at| (at - join).euclidean_norm() > self.lane_pitch / 2)
            })
        })
    }

    fn pick_join(&self, pad: V2, exits: &[SketchExit], at_start: bool, min_along: f64) -> Join {
        let mut candidates = self.joins.clone();
        for exit in exits {
            self.exit_joins(pad, exit, &mut candidates);
        }

        let mut nearest = candidates[0];
        let mut nearest_dist = f64::MAX;
        for candidate in &candidates {
            let dist = f64::from((candidate.pt - pad).euclidean_norm());
            if dist < nearest_dist {
                nearest_dist = dist;
                nearest = *candidate;
            }
        }

        let pitch = f64::from(self.lane_pitch);
        let max_stray = nearest_dist + 2.0 * pitch;
        let body_length = self.body.length() as f64;
        let mut best = None;
        let mut best_score = f64::MAX;
        let mut best_fanout = f64::MAX;

        for (i, join) in candidates.iter().enumerate() {
            if i & 255 == 0 && Instant::now() > self.deadline {
                break;
            }
            if join.along <= min_along {
                continue;
            }

            let lane_length = if at_start { body_length - join.along } else { join.along };
            let lower = (join.pt - pad).to_v2d().euclidean_norm() - 4.0;
            let bound = lower + lane_length + if lower > 0.0 { 0.5 * pitch } else { 0.0 };
            if bound > best_score + 1000.0 || (bound >= best_score - 1000.0 && lower >= best_fanout) {
                continue;
            }

            let Some(lane_dir) = heading(&self.body.csegment(join.segment)) else { continue };
            let arrive = if at_start { lane_dir } else { opposite(lane_dir) };
            let Some((mut path, penalty)) = fanout(pad, exits, join.pt, arrive, self.orthogonal) else { continue };
            if path.point_count() < 2 {
                continue;
            }
            path.simplify(0);

            let inner = &self.vertex_along[1..self.vertex_along.len() - 1];
            let ahead = |at: &&f64| if at_start { **at > join.along + 1000.0 } else { **at < join.along - 1000.0 };
            let lane_corners = inner.iter().filter(ahead).count() as i32;
            let fanout_length = path.length() as f64;
            let score = fanout_length + lane_length + f64::from(penalty) + 0.5 * pitch * f64::from(path.segment_count() + lane_corners);

            if score > best_score + 1000.0 || ((score - best_score).abs() <= 1000.0 && fanout_length >= best_fanout) {
                continue;
            }
            let (from, to) = if at_start { (0.0, join.along) } else { (join.along, body_length) };
            if self.skipped_turn(from, to) > 1 || self.strays(&path, max_stray) || self.crosses(&path, join.pt) {
                continue;
            }

            best_score = best_score.min(score);
            best_fanout = fanout_length;
            best = Some(*join);
        }

        if best.is_none() {
            trace(|| format!("no fanout from {pad:?}, {} candidates, nearest {nearest_dist:.0}, {} exits", candidates.len(), exits.len()));
        }
        best.unwrap_or(nearest)
    }
}

impl SketchRouter<'_> {
    pub(super) fn guide_reversed(&self, conn: &Connection) -> bool {
        let (first, last) = (self.guide.cpoint(0), self.guide.clast_point());
        let apart = |a: V2, b: V2| i64::from((a - b).euclidean_norm());
        apart(first, conn.start_pos) + apart(last, conn.end_pos) > apart(first, conn.end_pos) + apart(last, conn.start_pos)
    }

    pub(super) fn oriented_corridor(&self, conn: &Connection, lane_offset: f64) -> ShapeLineChain {
        let mut guide = if lane_offset == 0.0 { self.guide.clone() } else { offset_polyline(&self.guide, lane_offset) };
        if self.guide_reversed(conn) {
            guide = guide.reverse();
        }
        let mut corridor = ShapeLineChain::new();
        corridor.append(conn.start_pos, false);
        corridor.append_chain(&guide);
        corridor.append(conn.end_pos, false);
        corridor
    }

    pub(super) fn lane_corridor(&self, conn: &Connection, lane_offset: f64, start_exits: &[SketchExit], end_exits: &[SketchExit]) -> Lane {
        let lane = self.oriented_corridor(conn, lane_offset);
        if lane.point_count() < 4 {
            return Lane { path: lane, start_room: 0, end_room: 0 };
        }

        let fit = LaneFit::new(&lane, self.lane_pitch, self.orthogonal, self.deadline);
        let (first, last) = (lane.cpoint(0), lane.clast_point());
        if fit.joins.is_empty() {
            return Lane { path: lane, start_room: 0, end_room: 0 };
        }
        let mut start = fit.pick_join(first, start_exits, true, -1.0);
        let mut end = fit.pick_join(last, end_exits, false, start.along);
        if start.along >= end.along {
            (start.segment, start.pt) = (0, fit.body.cpoint(0));
            (end.segment, end.pt) = (fit.body.segment_count() - 1, fit.body.clast_point());
        }

        let start_dir = heading(&fit.body.csegment(start.segment));
        let end_dir = heading(&fit.body.csegment(end.segment)).map(opposite);
        let mut path = fanout_or_line(first, start_exits, start.pt, start_dir, self.orthogonal);
        for i in start.segment + 1..=end.segment {
            path.append(fit.body.cpoint(i), false);
        }
        path.append_chain(&fanout_or_line(last, end_exits, end.pt, end_dir, self.orthogonal).reverse());

        Lane {
            path,
            start_room: (start.pt - first).euclidean_norm() + self.lane_pitch,
            end_room: (end.pt - last).euclidean_norm() + self.lane_pitch,
        }
    }

    pub(super) fn bend_innerness(&self, conn: &Connection) -> f64 {
        let corridor = self.oriented_corridor(conn, 0.0);
        let n = corridor.point_count();
        if n < 4 {
            return 0.0;
        }

        let dirs: Vec<V2D> = (1..n - 2)
            .map(|i| (corridor.cpoint(i + 1) - corridor.cpoint(i)).to_v2d())
            .filter(|d| d.euclidean_norm() > 0.0)
            .map(|d| d / d.euclidean_norm())
            .collect();
        let (Some(first), Some(last)) = (dirs.first(), dirs.last()) else { return 0.0 };

        let mut turn = 0.0;
        for pair in dirs.windows(2) {
            turn += pair[0].cross(pair[1]).atan2(pair[0].dot(pair[1]));
        }
        if turn.abs() < PI / 6.0 {
            return 0.0;
        }

        let start_offset = (corridor.cpoint(0) - corridor.cpoint(1)).to_v2d();
        let end_offset = (corridor.cpoint(n - 1) - corridor.cpoint(n - 2)).to_v2d();
        let lateral = first.cross(start_offset) + last.cross(end_offset);
        if turn > 0.0 { lateral } else { -lateral }
    }
}
