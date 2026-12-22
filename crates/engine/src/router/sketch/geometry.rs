// Port of Backplane KiCad bp.17.3 pcbnew/router/pns_sketch_router.cpp (the geometry of octilinear paths).

use std::f64::consts::SQRT_2;

use crate::geom::direction45::{CornerMode, Direction45};
use crate::geom::seg::Seg;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::vector2d::{V2, V2D};

use super::SketchExit;

pub(super) const DIR_NONE: u8 = 8;
pub(super) const DX: [i32; 8] = [1, 1, 0, -1, -1, -1, 0, 1];
pub(super) const DY: [i32; 8] = [0, 1, 1, 1, 0, -1, -1, -1];

pub(super) fn sample_segment(seg: &Seg, index: i64, count: i64) -> V2 {
    let start = seg.a.to_v2l();
    let delta = seg.b.to_v2l() - start;
    (start + delta * index / count as f64).to_v2()
}

pub(super) fn direction_of(vec: V2) -> Option<u8> {
    if vec == V2::ZERO || (vec.x != 0 && vec.y != 0 && vec.x.abs() != vec.y.abs()) {
        return None;
    }
    let (sx, sy) = (vec.x.signum(), vec.y.signum());
    (0..8).find(|d| DX[*d] == sx && DY[*d] == sy).map(|d| d as u8)
}

pub(super) fn opposite(dir: u8) -> u8 {
    (dir + 4) % 8
}

pub(super) fn turn_steps(from: u8, to: u8) -> u8 {
    let t = (to + 8 - from) % 8;
    if t > 4 { 8 - t } else { t }
}

pub(super) fn turn_allowed(steps: u8, orthogonal: bool) -> bool {
    if orthogonal { steps == 0 || steps == 2 } else { steps <= 1 }
}

pub(super) fn diagonal(dir: u8) -> bool {
    dir & 1 != 0
}

pub(super) fn dir_length(dir: u8) -> f64 {
    if diagonal(dir) { SQRT_2 } else { 1.0 }
}

pub(super) fn step(dir: u8) -> V2 {
    V2::new(DX[dir as usize], DY[dir as usize])
}

fn unit(dir: u8) -> V2D {
    step(dir).to_v2d().resize(1.0)
}

pub(super) fn mitered(orthogonal: bool) -> CornerMode {
    if orthogonal { CornerMode::Mitered90 } else { CornerMode::Mitered45 }
}

pub(super) fn simplify_exact(chain: &ShapeLineChain) -> ShapeLineChain {
    let mut pts: Vec<V2> = Vec::new();
    for &p in chain.cpoints() {
        if pts.last() == Some(&p) {
            continue;
        }
        while let [.., p0, p1] = pts[..] {
            let a = p1.to_v2l() - p0.to_v2l();
            let b = p.to_v2l() - p1.to_v2l();
            if a.cross(b) != 0 || a.dot(b) <= 0 {
                break;
            }
            pts.pop();
        }
        pts.push(p);
    }
    let mut out = ShapeLineChain::new();
    for p in pts {
        out.append(p, false);
    }
    out
}

fn is_octilinear(chain: &ShapeLineChain, orthogonal: bool) -> bool {
    (0..chain.segment_count()).all(|i| {
        let seg = chain.csegment(i);
        direction_of(seg.b - seg.a).is_some_and(|dir| !(orthogonal && diagonal(dir)))
    })
}

fn add_path(paths: &mut Vec<ShapeLineChain>, path: &ShapeLineChain, orthogonal: bool) {
    let path = simplify_exact(path);
    if path.point_count() < 2 || !is_octilinear(&path, orthogonal) {
        return;
    }
    if !paths.iter().any(|other| other.compare_geometry(&path, false, 0)) {
        paths.push(path);
    }
}

fn exit_corner(delta: V2, d: u8, exit: &SketchExit) -> Option<(i64, i64)> {
    let e = step(exit.dir).to_v2l();
    let dv = step(d).to_v2l();
    let delta = delta.to_v2l();
    let det = dv.y * e.x - dv.x * e.y;
    if det == 0 {
        if delta.x * e.y - delta.y * e.x != 0 {
            return None;
        }
        return Some((0, if e.x != 0 { -delta.x / e.x } else { -delta.y / e.y }));
    }
    let a_num = delta.y * e.x - delta.x * e.y;
    let s_num = delta.y * dv.x - delta.x * dv.y;
    if a_num % det != 0 || s_num % det != 0 {
        return None;
    }
    Some((a_num / det, s_num / det))
}

pub(super) fn approach_paths(from: V2, to: V2, exits: &[SketchExit], orthogonal: bool, min_segment: i32) -> Vec<ShapeLineChain> {
    let mut paths = Vec::new();

    if from == to {
        if exits.is_empty() {
            let mut single = ShapeLineChain::new();
            single.append(to, false);
            paths.push(single);
        }
        return paths;
    }

    if exits.is_empty() {
        for diagonal_first in [false, true] {
            let path = Direction45::default().build_initial_trace(from, to, diagonal_first, mitered(orthogonal));
            if (0..path.segment_count()).all(|i| path.csegment(i).length() >= min_segment) {
                add_path(&mut paths, &path, orthogonal);
            }
        }
        return paths;
    }

    let delta = to - from;
    for exit in exits {
        for d in 0..8 {
            if (orthogonal && diagonal(d)) || !turn_allowed(turn_steps(d, opposite(exit.dir)), orthogonal) {
                continue;
            }
            let Some((a, s)) = exit_corner(delta, d, exit) else { continue };
            if a < 0 || (s as f64 * dir_length(exit.dir)) < f64::from(exit.min_length()) {
                continue;
            }
            if a > 0 && (a as f64 * dir_length(d)) < f64::from(min_segment) {
                continue;
            }
            let e = step(exit.dir).to_v2l();
            let corner = V2::new((i64::from(to.x) + s * e.x) as i32, (i64::from(to.y) + s * e.y) as i32);
            let mut path = ShapeLineChain::new();
            path.append(from, false);
            path.append(corner, false);
            path.append(to, false);
            add_path(&mut paths, &path, orthogonal);
        }
    }
    paths
}

pub(super) fn offset_polyline(path: &ShapeLineChain, offset: f64) -> ShapeLineChain {
    let pts = path.cpoints();
    let mut normals: Vec<V2D> = Vec::new();
    for pair in pts.windows(2) {
        let d = (pair[1] - pair[0]).to_v2d();
        let len = d.euclidean_norm();
        normals.push(if len > 0.0 {
            V2D::new(-d.y / len, d.x / len)
        } else {
            normals.last().copied().unwrap_or(V2D::new(0.0, 0.0))
        });
    }

    let mut out = ShapeLineChain::new();
    for (j, p) in pts.iter().enumerate() {
        let side = match (normals.first(), normals.last()) {
            (Some(first), Some(last)) => {
                if j == 0 {
                    *first
                } else if j == pts.len() - 1 {
                    *last
                } else {
                    let (a, b) = (normals[j - 1], normals[j]);
                    (a + b) / (1.0 + a.dot(b)).max(0.25)
                }
            }
            _ => V2D::new(0.0, 0.0),
        };
        out.append((p.to_v2d() + side * offset).round(), false);
    }
    out
}

pub(super) fn nearest_direction(vec: V2D) -> Option<u8> {
    if vec.euclidean_norm() == 0.0 {
        return None;
    }
    let mut best = None;
    let mut best_dot = -2.0;
    let along = vec.resize(1.0);
    for d in 0..8 {
        let dot = along.dot(unit(d));
        if dot > best_dot {
            best_dot = dot;
            best = Some(d);
        }
    }
    best
}

pub(super) fn octilinear_guide(guide: &ShapeLineChain, orthogonal: bool, tolerance: i32) -> ShapeLineChain {
    let mut simple = guide.clone();
    simple.simplify(tolerance);
    if simple.point_count() < 2 {
        return simple;
    }

    let mut out = ShapeLineChain::new();
    let mut last_dir = None;
    out.append(simple.cpoint(0), false);

    for i in 1..simple.point_count() {
        let a = out.clast_point();
        let b = simple.cpoint(i);
        if a == b {
            continue;
        }
        let mut pick = ShapeLineChain::new();
        for diagonal_first in [false, true] {
            let path = Direction45::default().build_initial_trace(a, b, diagonal_first, mitered(orthogonal));
            if pick.point_count() == 0 {
                pick = path.clone();
            }
            let first = path.csegment(0);
            if last_dir.is_some() && nearest_direction((first.b - first.a).to_v2d()) == last_dir {
                pick = path;
            }
        }
        for j in 1..pick.point_count() {
            out.append(pick.cpoint(j), false);
        }
        let last = pick.csegment(-1);
        last_dir = nearest_direction((last.b - last.a).to_v2d());
    }
    simplify_exact(&out)
}

pub(super) fn cut_tight_loops(guide: &ShapeLineChain, min_gap: i32) -> ShapeLineChain {
    let total = guide.length() as f64;
    if guide.point_count() < 3 || min_gap <= 0 || total <= 0.0 {
        return guide.clone();
    }

    let gap_limit = f64::from(min_gap);
    let step = (gap_limit / 4.0).max(total / 600.0);
    let mut pts: Vec<V2> = Vec::new();
    let mut along: Vec<f64> = Vec::new();
    let mut done = 0.0;

    for i in 0..guide.segment_count() {
        let seg = guide.csegment(i);
        let len = f64::from(seg.length());
        let mut t = along.last().map_or(0.0, |last| last + step - done);
        while t < len {
            pts.push(seg.a + ((seg.b - seg.a).to_v2d() * (t / len)).round());
            along.push(done + t);
            t += step;
        }
        done += len;
    }
    pts.push(guide.clast_point());
    along.push(total);

    let max_cut = 4.0 * gap_limit;
    let n = pts.len();
    let mut out = ShapeLineChain::new();
    out.append(pts[0], false);

    let mut i = 0;
    while i < n - 1 {
        let next = (i + 2..n)
            .rev()
            .find(|j| {
                let stretch = along[*j] - along[i];
                let gap = f64::from((pts[*j] - pts[i]).euclidean_norm());
                stretch <= max_cut && gap < gap_limit && stretch > 2.0 * gap + step
            })
            .unwrap_or(i + 1);
        out.append(pts[next], false);
        i = next;
    }
    out
}

fn solve(u: V2D, v: V2D, delta: V2D) -> Option<(f64, f64)> {
    let det = u.x * v.y - u.y * v.x;
    if det.abs() < 1e-9 {
        return None;
    }
    Some(((delta.x * v.y - delta.y * v.x) / det, (u.x * delta.y - u.y * delta.x) / det))
}

struct Directed {
    best: ShapeLineChain,
    segments: usize,
    length: f64,
}

impl Directed {
    fn consider(&mut self, points: &[V2D]) {
        let mut length = 0.0;
        for pair in points.windows(2) {
            length += (pair[1] - pair[0]).euclidean_norm();
        }
        let segments = points.len() - 1;
        if segments < self.segments || (segments == self.segments && length < self.length) {
            self.best.clear();
            for pt in points {
                self.best.append(pt.round(), false);
            }
            self.segments = segments;
            self.length = length;
        }
    }
}

pub(super) fn directed_path(from_pt: V2, dir: u8, to_pt: V2, arrive_dir: u8, orthogonal: bool) -> ShapeLineChain {
    let delta = (to_pt - from_pt).to_v2d();
    let mut path = Directed { best: ShapeLineChain::new(), segments: usize::MAX, length: f64::MAX };
    let arrives = |d: u8| d == arrive_dir || turn_allowed(turn_steps(d, arrive_dir), orthogonal);

    if delta.euclidean_norm() == 0.0 {
        return path.best;
    }

    let (from, to) = (from_pt.to_v2d(), to_pt.to_v2d());
    let u0 = unit(dir);

    if u0.cross(delta).abs() < 1.0 && u0.dot(delta) > 0.0 && arrives(dir) {
        path.best.append(from_pt, false);
        path.best.append(to_pt, false);
        return path.best;
    }

    for d1 in 0..8 {
        if d1 == dir || (orthogonal && diagonal(d1)) || !turn_allowed(turn_steps(dir, d1), orthogonal) {
            continue;
        }
        let u1 = unit(d1);

        if arrives(d1) {
            if let Some((l0, _)) = solve(u0, u1, delta).filter(|(l0, l1)| *l0 >= 0.0 && *l1 > 0.0) {
                path.consider(&[from, from + u0 * l0, to]);
            }
        }
        if path.segments == 2 {
            continue;
        }

        for d2 in 0..8 {
            if d2 == d1 || (orthogonal && diagonal(d2)) || !arrives(d2) || !turn_allowed(turn_steps(d1, d2), orthogonal) {
                continue;
            }
            let u2 = unit(d2);
            let Some((a, b)) = solve(u0, u2, delta).filter(|(a, b)| *a >= 0.0 && *b > 0.0) else { continue };
            let Some((ca, cb)) = solve(u0, u2, u1) else { continue };

            let mut c_max = f64::MAX;
            if ca > 1e-9 {
                c_max = c_max.min(a / ca);
            }
            if cb > 1e-9 {
                c_max = c_max.min(b / cb);
            }
            if c_max == f64::MAX || c_max <= 0.0 {
                continue;
            }

            let c = c_max / 2.0;
            let p1 = from + u0 * (a - c * ca);
            let p2 = p1 + u1 * c;
            path.consider(&[from, p1, p2, to]);
        }
    }
    path.best
}

pub(super) fn exits_respected(chain: &ShapeLineChain, start_exits: Option<&[SketchExit]>, end_exits: Option<&[SketchExit]>) -> bool {
    let check = |a: V2, b: V2, exits: Option<&[SketchExit]>| {
        let Some(exits) = exits.filter(|exits| !exits.is_empty()) else { return true };
        let dir = direction_of(b - a);
        let length = Seg::new(a, b).length();
        exits.iter().any(|exit| Some(exit.dir) == dir && length >= exit.min_length() - 1)
    };

    if chain.segment_count() < 1 {
        return false;
    }
    let first = chain.csegment(0);
    let last = chain.csegment(-1);
    check(first.a, first.b, start_exits) && check(last.b, last.a, end_exits)
}
