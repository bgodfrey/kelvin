use std::cmp::Reverse;
use std::collections::BinaryHeap;

use super::super::Job;
use super::{Link, Seg, V2};

pub(super) const STEP: i32 = 100_000;
const DIR: [(i32, i32); 8] = [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)];

struct Grid {
    cols: i32,
    points: Vec<V2>,
    banned: Vec<u8>,
}

pub(super) fn margin(link: &Link) -> i32 {
    let rate = link.traces[0].rate.min(link.traces[1].rate);
    let reach = (i64::from(link.max) * 1_000_000 / i64::from(rate) / i64::from(STEP)).min(512) as i32;
    (reach / if link.changes_layer() { 5 } else { 3 }).max(4)
}

impl Grid {
    fn new(link: &Link, obstacles: &[(Seg, i32)]) -> Option<(Self, usize, usize)> {
        let [a, b] = link.ends;
        let d = b - a;
        let x = (d.x as f64 / STEP as f64).round() as i32;
        let y = (d.y as f64 / STEP as f64).round() as i32;
        let margin = margin(link);
        let (cols, rows) = (x.abs() + 2 * margin + 1, y + 2 * margin + 1);
        if i64::from(cols) * i64::from(rows) > 250_000 {
            return None;
        }

        let origin = V2::new(a.x.checked_sub((margin - x.min(0)) * STEP)?, a.y.checked_sub(margin * STEP)?);
        let start = (margin * cols + margin - x.min(0)) as usize;
        let goal = (start as i32 + y * cols + x) as usize;
        if start == goal {
            return None;
        }
        origin.x.checked_add(cols * STEP)?;
        origin.y.checked_add(rows * STEP)?;
        let mut points: Vec<_> = (0..rows * cols).map(|i| origin + V2::new(i % cols * STEP, i / cols * STEP)).collect();
        points[goal] = b;
        let mut banned = vec![0; points.len()];
        for &(line, radius) in obstacles {
            let range = |u: i32, v: i32, o: i32, n: i32| {
                let edge = |value: i32, extra: i32| {
                    ((i64::from(value) - i64::from(o) + i64::from(extra)).div_euclid(i64::from(STEP))).clamp(0, i64::from(n)) as i32
                };
                edge(u.min(v), -radius - 2 * STEP)..edge(u.max(v), radius + 3 * STEP)
            };
            let xs = range(line.a.x, line.b.x, origin.x, cols);
            for row in range(line.a.y, line.b.y, origin.y, rows) {
                for col in xs.clone() {
                    let i = (row * cols + col) as usize;
                    let p = points[i];
                    let distance = line.distance(p);
                    if distance < radius {
                        banned[i] = u8::MAX;
                    } else if distance <= radius + 2 * STEP {
                        for (k, (dx, dy)) in DIR.iter().copied().enumerate() {
                            let j = (i as i32 + dx + dy * cols) as usize;
                            if let Some(&q) = points.get(j)
                                && line.distance_seg(&Seg::new(p, q)) < radius
                            {
                                banned[i] |= 1 << k;
                            }
                        }
                    }
                }
            }
        }
        Some((Self { cols, points, banned }, start, goal))
    }

    fn search(&self, start: usize, job: &Job) -> Option<Vec<(i64, usize)>> {
        let mut paths = vec![(i64::MAX, usize::MAX); self.points.len()];
        let mut queue = BinaryHeap::from([Reverse((0i64, 0, start, start))]);
        let mut seq = 0;
        while let Some(Reverse((cost, _, i, prev))) = queue.pop() {
            if paths[i].0 != i64::MAX || self.banned[i] == u8::MAX {
                continue;
            }
            if job.cancelled() {
                return None;
            }
            paths[i] = (cost, prev);
            let col = i as i32 % self.cols;
            for (k, (dx, dy)) in DIR.iter().copied().enumerate() {
                if self.banned[i] & (1 << k) != 0 || !(0..self.cols).contains(&(col + dx)) {
                    continue;
                }
                let j = (i as i32 + dx + dy * self.cols) as usize;
                if j >= paths.len() || paths[j].0 != i64::MAX || self.banned[j] == u8::MAX {
                    continue;
                }
                seq += 1;
                let turn = if j + prev == 2 * i { 0 } else { STEP / 25 };
                queue.push(Reverse((cost + i64::from(V2::new(dx * STEP, dy * STEP).euclidean_norm() + turn), seq, j, i)));
            }
        }
        Some(paths)
    }
}

fn simplify(path: &[V2], width: i32) -> Option<Vec<V2>> {
    if path.len() < 2 || path.windows(5).any(|w| (w[4] - w[0]).euclidean_norm() < STEP * 5 / 2) {
        return None;
    }
    let mut points = vec![path[0]];
    for w in path.windows(3) {
        if (w[1] - w[0]).cross(w[2] - w[1]) != 0 || (w[1] - w[0]).dot(w[2] - w[1]) <= 0 {
            points.push(w[1]);
        }
    }
    points.push(*path.last()?);
    let runs: Vec<_> = points.windows(2).map(|w| Seg::new(w[0], w[1])).collect();
    runs.iter().enumerate().all(|(j, s)| {
        runs.iter().enumerate().skip(j + 2)
            .all(|(k, t)| s.distance_seg(t) >= width || k == j + 2 && s.distance_seg(t) == (s.b - t.a).euclidean_norm())
    }).then_some(points)
}

pub(super) fn route(
    link: &Link,
    obstacles: &[(Seg, i32)],
    other: Option<&[(Seg, i32)]>,
    job: &Job,
    mut via_fits: impl FnMut(V2) -> bool,
) -> Option<[Vec<V2>; 2]> {
    let blocked = |point: V2, obstacles: &[(Seg, i32)]| obstacles.iter().any(|(line, radius)| line.distance(point) < *radius);
    if blocked(link.ends[0], obstacles) || blocked(link.ends[1], other.unwrap_or(obstacles)) {
        return None;
    }
    let (grid, start, goal) = Grid::new(link, obstacles)?;
    let a = grid.search(start, job)?;
    let b = if let Some(other) = other {
        Grid::new(link, other)?.0.search(goal, job)?
    } else {
        if a[goal].0 == i64::MAX {
            return None;
        }
        grid.search(goal, job)?
    };
    let [first, last] = link.traces;
    let target = (i64::from(link.min) + i64::from(link.max)) / 2;
    let mut meets = Vec::new();
    for i in 0..a.len() {
        if a[i].0 == i64::MAX || b[i].0 == i64::MAX {
            continue;
        }
        let delay = (i128::from(a[i].0) * i128::from(first.rate) + i128::from(b[i].0) * i128::from(last.rate)) / 1_000_000;
        let error = (delay - i128::from(target)).abs();
        if error <= i128::from((target / 4).max(i64::from(link.max) - target)) {
            meets.push((error, i));
        }
    }
    meets.sort_unstable();
    let mut best = None;
    let mut score = i64::MAX;
    for (_, mid) in meets {
        if job.cancelled() {
            return None;
        }
        let mut path = vec![grid.points[mid]];
        let mut i = mid;
        while i != start {
            i = a[i].1;
            path.push(grid.points[i]);
        }
        path.reverse();
        let split = path.len() - 1;
        i = mid;
        while i != goal {
            i = b[i].1;
            path.push(grid.points[i]);
        }
        let points = if link.changes_layer() {
            let Some(left) = simplify(&path[..=split], first.width) else { continue };
            let Some(right) = simplify(&path[split..], last.width) else { continue };
            [left, right]
        } else {
            let Some(points) = simplify(&path, first.width) else { continue };
            [points, Vec::new()]
        };
        let delay: i64 = points.iter().zip(link.traces).map(|(run, trace)| {
            run.windows(2).map(|w| i64::from((w[1] - w[0]).euclidean_norm()) * i64::from(trace.rate) / 1_000_000).sum::<i64>()
        }).sum();
        if !(i64::from(link.min)..=i64::from(link.max)).contains(&delay) {
            continue;
        }
        let cost = (delay - target).abs() + (points[0].len() + points[1].len()) as i64 * i64::from(first.rate) / 10;
        if cost < score && (!link.changes_layer() || via_fits(grid.points[mid])) {
            score = cost;
            best = Some(points);
        }
    }
    best
}
