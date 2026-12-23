use kelvin_engine::geom::V2;

const SAME: i64 = 10;
const MAX_LINES: usize = 2;
const MAX_MET: usize = 3;
const MAX_GAPS: usize = 4;
const MAX_SLANTS: usize = 3;
const NEAREST: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Extent {
    pub lo: V2,
    pub hi: V2,
    pub origin: Option<V2>,
}

impl Extent {
    pub fn new(a: V2, b: V2) -> Extent {
        Extent { lo: V2::new(a.x.min(b.x), a.y.min(b.y)), hi: V2::new(a.x.max(b.x), a.y.max(b.y)), origin: None }
    }

    pub fn moved(self, by: V2) -> Extent {
        Extent { lo: self.lo + by, hi: self.hi + by, origin: self.origin.map(|origin| origin + by) }
    }

    pub fn mirrored_x(self) -> Extent {
        let flip = |p: V2| V2::new(-p.x, p.y);
        Extent { origin: self.origin.map(flip), ..Extent::new(flip(self.lo), flip(self.hi)) }
    }

    pub fn union(self, other: Extent) -> Extent {
        Extent {
            lo: V2::new(self.lo.x.min(other.lo.x), self.lo.y.min(other.lo.y)),
            hi: V2::new(self.hi.x.max(other.hi.x), self.hi.y.max(other.hi.y)),
            origin: None,
        }
    }

    fn range(&self, axis: usize) -> [i64; 2] {
        [along(self.lo, axis), along(self.hi, axis)]
    }

    fn size(&self, axis: usize) -> i64 {
        let [lo, hi] = self.range(axis);
        hi - lo
    }

    fn anchor(&self, axis: usize) -> i64 {
        self.origin.map_or_else(|| self.mid(axis), |origin| along(origin, axis))
    }

    pub fn pivot(&self) -> V2 {
        V2::new(clamp(self.anchor(0)), clamp(self.anchor(1)))
    }

    fn mid(&self, axis: usize) -> i64 {
        let [lo, hi] = self.range(axis);
        lo + (hi - lo) / 2
    }

    fn features(&self, axis: usize) -> impl Iterator<Item = (i64, Feature)> {
        let [lo, hi] = self.range(axis);
        let flat = lo == hi;
        [
            Some((lo, Feature::Edge)),
            (!flat).then_some((hi, Feature::Edge)),
            (!flat).then(|| (self.mid(axis), Feature::Centre)),
            self.origin.map(|origin| (along(origin, axis), Feature::Centre)),
        ]
        .into_iter()
        .flatten()
    }

    fn grown(&self, by: i64) -> Extent {
        let shift = |v: i32, by: i64| clamp(i64::from(v) + by);
        Extent { lo: V2::new(shift(self.lo.x, -by), shift(self.lo.y, -by)), hi: V2::new(shift(self.hi.x, by), shift(self.hi.y, by)), origin: None }
    }

    pub fn touches(&self, other: &Extent) -> bool {
        (0..2).all(|axis| {
            let ([a, b], [c, d]) = (self.range(axis), other.range(axis));
            a <= d + SAME && c <= b + SAME
        })
    }

    fn overlaps(&self, other: &Extent, axis: usize) -> bool {
        let ([a, b], [c, d]) = (self.range(axis), other.range(axis));
        b.min(d) > a.max(c)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Feature {
    Edge,
    Centre,
}

#[derive(Clone, Copy, Debug)]
pub struct Target {
    pub extent: Extent,
    pub axes: [bool; 2],
    pub spaced: bool,
    pub centres_only: bool,
}

impl Target {
    fn features(&self, axis: usize) -> impl Iterator<Item = (i64, Feature)> {
        let centres_only = self.centres_only;
        self.extent.features(axis).filter(move |&(_, kind)| !centres_only || kind == Feature::Centre)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Solid {
    pub extent: Extent,
    pub back: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub axis: usize,
    pub at: i32,
    pub span: [i32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gap {
    pub axis: usize,
    pub from: i32,
    pub to: i32,
    pub cross: i32,
    pub span: [i32; 2],
    pub pitch: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slant {
    Diagonal,
    Axis,
    Bisector,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ray {
    pub through: V2,
    pub along: [i64; 2],
    pub kind: Slant,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slanted {
    pub rays: [Option<Ray>; MAX_SLANTS],
    pub middle: Option<V2>,
    pub pins: [Option<V2>; 2],
    pub at: V2,
    pub placed: [V2; 2],
}

pub struct Slanting<'a> {
    pub parts: &'a [Target],
    pub pins: [Option<V2>; 2],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Guided {
    pub by: V2,
    pub lines: Vec<Line>,
    pub gaps: Vec<Gap>,
    pub held: [bool; 2],
    pub slanted: Slanted,
}

pub struct Request<'a> {
    pub moving: Extent,
    pub targets: &'a [Target],
    pub bodies: &'a [Solid],
    pub obstacles: &'a [Solid],
    pub raw: V2,
    pub grid: V2,
    pub tolerance: i32,
    pub magnet: [bool; 2],
}

fn along(p: V2, axis: usize) -> i64 {
    i64::from(if axis == 0 { p.x } else { p.y })
}

fn clamp(v: i64) -> i32 {
    v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

pub fn solve(request: &Request) -> Guided {
    let (by, held) = orthogonal(request, &apart(request));
    finish(request, by, held, Slanted::default())
}

pub fn solve_slanted(request: &Request, slanting: &Slanting) -> Guided {
    let apart = apart(request);
    let (by, held) = orthogonal(request, &apart);
    match slanted(request, slanting, &apart) {
        Some((by, shown)) => finish(request, by, [by.x != request.grid.x, by.y != request.grid.y], shown),
        None => {
            let pinned = slanting.pins.iter().any(Option::is_some);
            finish(request, by, held, if pinned { staged(request, by, slanting.pins) } else { Slanted::default() })
        }
    }
}

fn staged(request: &Request, by: V2, pins: [Option<V2>; 2]) -> Slanted {
    let placed = request.moving.moved(by);
    Slanted { rays: [None; MAX_SLANTS], middle: middle(pins), pins, at: placed.pivot(), placed: [placed.lo, placed.hi] }
}

fn clear(apart: &[(Extent, Extent)], by: V2) -> bool {
    !apart.iter().any(|(body, obstacle)| body.moved(by).touches(obstacle))
}

fn orthogonal(request: &Request, apart: &[(Extent, Extent)]) -> (V2, [bool; 2]) {
    let mut by = [along(request.grid, 0), along(request.grid, 1)];
    let mut held = [false; 2];
    for axis in 0..2 {
        if !request.magnet[axis] {
            continue;
        }
        let free = |offset: i64| {
            let mut moved = by;
            moved[axis] = offset;
            clear(apart, V2::new(clamp(moved[0]), clamp(moved[1])))
        };
        if let Some(offset) = snap_axis(request, axis, free) {
            held[axis] = offset != by[axis];
            by[axis] = offset;
        }
    }
    (V2::new(clamp(by[0]), clamp(by[1])), held)
}

fn finish(request: &Request, by: V2, held: [bool; 2], slanted: Slanted) -> Guided {
    let placed = request.moving.moved(by);
    Guided { by, lines: lines(&placed, request.targets), gaps: gaps(&placed, request.targets), held, slanted }
}

fn middle(pins: [Option<V2>; 2]) -> Option<V2> {
    let [Some(a), Some(b)] = pins else { return None };
    Some(V2::new(clamp((i64::from(a.x) + i64::from(b.x)) / 2), clamp((i64::from(a.y) + i64::from(b.y)) / 2)))
}

fn rays<'a>(slanting: &'a Slanting) -> impl Iterator<Item = Ray> + 'a {
    let diagonals = |through: V2| [[1, -1], [1, 1]].map(|along| Ray { through, along, kind: Slant::Diagonal });
    let of_pins = slanting.pins.iter().flatten().flat_map(move |&pin| diagonals(pin));
    let between = match (slanting.pins, middle(slanting.pins)) {
        ([Some(a), Some(b)], Some(mid)) if a != b => {
            let d = [i64::from(b.x) - i64::from(a.x), i64::from(b.y) - i64::from(a.y)];
            Some([Ray { through: a, along: d, kind: Slant::Axis }, Ray { through: mid, along: [-d[1], d[0]], kind: Slant::Bisector }])
        }
        _ => None,
    };
    between.into_iter().flatten().chain(of_pins).chain(slanting.parts.iter().flat_map(move |target| diagonals(target.extent.pivot())))
}

fn gap_to(ray: &Ray, p: [f64; 2]) -> f64 {
    let (d, t) = ([ray.along[0] as f64, ray.along[1] as f64], [f64::from(ray.through.x), f64::from(ray.through.y)]);
    ((p[0] - t[0]) * d[1] - (p[1] - t[1]) * d[0]).abs() / d[0].hypot(d[1])
}

fn onto(ray: &Ray, p: [f64; 2]) -> [f64; 2] {
    let (d, t) = ([ray.along[0] as f64, ray.along[1] as f64], [f64::from(ray.through.x), f64::from(ray.through.y)]);
    let k = ((p[0] - t[0]) * d[0] + (p[1] - t[1]) * d[1]) / (d[0] * d[0] + d[1] * d[1]);
    [t[0] + d[0] * k, t[1] + d[1] * k]
}

fn crossing(a: &Ray, b: &Ray) -> Option<[f64; 2]> {
    let (d, e) = ([a.along[0] as f64, a.along[1] as f64], [b.along[0] as f64, b.along[1] as f64]);
    let turn = d[0] * e[1] - d[1] * e[0];
    if turn == 0.0 || a.through == b.through {
        return None;
    }
    let (t, u) = ([f64::from(a.through.x), f64::from(a.through.y)], [f64::from(b.through.x), f64::from(b.through.y)]);
    let k = ((u[0] - t[0]) * e[1] - (u[1] - t[1]) * e[0]) / turn;
    Some([t[0] + d[0] * k, t[1] + d[1] * k])
}

fn slanted(request: &Request, slanting: &Slanting, apart: &[(Extent, Extent)]) -> Option<(V2, Slanted)> {
    let pivot = request.moving.pivot();
    let at = |offset: V2| [f64::from(pivot.x) + f64::from(offset.x), f64::from(pivot.y) + f64::from(offset.y)];
    let (raw, grid) = (at(request.raw), at(request.grid));
    let reach = f64::from(request.tolerance);
    let mut nearest: [Option<(f64, Ray)>; NEAREST] = [None; NEAREST];
    for ray in rays(slanting) {
        let away = gap_to(&ray, raw);
        if away > reach {
            continue;
        }
        let worst = nearest.iter_mut().max_by(|a, b| a.map_or(f64::INFINITY, |(d, _)| d).total_cmp(&b.map_or(f64::INFINITY, |(d, _)| d))).expect("a fixed array");
        if worst.is_none_or(|(d, _)| away < d) {
            *worst = Some((away, ray));
        }
    }
    let kept = || nearest.iter().flatten();
    let distance = |p: [f64; 2]| (p[0] - raw[0]).hypot(p[1] - raw[1]);
    let mid = middle(slanting.pins);
    let to_middle = mid.map(|m| [f64::from(m.x), f64::from(m.y)]).filter(|&m| distance(m) <= reach);
    let crossed = kept().flat_map(|(_, a)| kept().filter_map(move |(_, b)| crossing(a, b))).filter(|&p| distance(p) <= reach).min_by(|a, b| distance(*a).total_cmp(&distance(*b)));
    let ray = kept().min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, ray)| ray);
    let target = to_middle.or(crossed).or_else(|| ray.map(|ray| onto(ray, grid)))?;
    let by = V2::new(clamp(target[0].round() as i64 - i64::from(pivot.x)), clamp(target[1].round() as i64 - i64::from(pivot.y)));
    if !clear(apart, by) {
        return None;
    }
    let landed = [f64::from(pivot.x) + f64::from(by.x), f64::from(pivot.y) + f64::from(by.y)];
    let mut shown = staged(request, by, slanting.pins);
    let on = rays(slanting).filter(|ray| gap_to(ray, landed) <= SAME as f64);
    for (slot, ray) in shown.rays.iter_mut().zip(on) {
        *slot = Some(ray);
    }
    shown.rays.iter().any(Option::is_some).then_some((by, shown))
}

fn apart(request: &Request) -> Vec<(Extent, Extent)> {
    let slip = (0..2).map(|axis| (along(request.raw, axis) - along(request.grid, axis)).abs()).max().unwrap_or(0);
    let reach = i64::from(request.tolerance) + slip;
    let mut pairs = Vec::new();
    for body in request.bodies {
        let placed = body.extent.moved(request.grid);
        let around = placed.grown(reach);
        for obstacle in request.obstacles.iter().filter(|o| o.back == body.back) {
            if around.touches(&obstacle.extent) && !placed.touches(&obstacle.extent) {
                pairs.push((body.extent, obstacle.extent));
            }
        }
    }
    pairs
}

fn snap_axis(request: &Request, axis: usize, free: impl Fn(i64) -> bool) -> Option<i64> {
    let moving = &request.moving;
    let raw = along(request.raw, axis);
    let grid = along(request.grid, axis);
    let tolerance = i64::from(request.tolerance);
    let mut best: Option<(bool, i64, i64)> = None;
    let mut offer = |offset: i64| {
        let distance = (offset - raw).abs();
        if distance > tolerance || !free(offset) {
            return;
        }
        let candidate = ((offset - grid).abs() > SAME, distance, offset);
        if best.is_none_or(|kept| (candidate.0, candidate.1) < (kept.0, kept.1)) {
            best = Some(candidate);
        }
    };
    for target in request.targets.iter().filter(|t| t.axes[axis]) {
        for (from, kind) in moving.features(axis) {
            for (to, _) in target.features(axis).filter(|(_, k)| *k == kind) {
                offer(to - from);
            }
        }
    }
    let mut probe = [along(request.grid, 0), along(request.grid, 1)];
    probe[axis] = raw;
    let probe = moving.moved(V2::new(clamp(probe[0]), clamp(probe[1])));
    let row = row(&probe, request.targets, axis);
    let [lo, hi] = moving.range(axis);
    let before = row.iter().filter(|t| t.mid(axis) < probe.mid(axis)).max_by_key(|t| t.range(axis)[1]);
    let after = row.iter().filter(|t| t.mid(axis) > probe.mid(axis)).min_by_key(|t| t.range(axis)[0]);
    if let (Some(before), Some(after)) = (before, after) {
        let room = after.range(axis)[0] - before.range(axis)[1] - moving.size(axis);
        if room > 2 * SAME {
            offer(before.range(axis)[1] + room / 2 - lo);
        }
    }
    for pair in row.windows(2) {
        let gap = pair[1].range(axis)[0] - pair[0].range(axis)[1];
        if gap <= SAME {
            continue;
        }
        if let Some(before) = before {
            offer(before.range(axis)[1] + gap - lo);
        }
        if let Some(after) = after {
            offer(after.range(axis)[0] - gap - hi);
        }
    }
    best.map(|(_, _, offset)| offset)
}

fn row(placed: &Extent, targets: &[Target], axis: usize) -> Vec<Extent> {
    let mut row: Vec<Extent> = targets.iter().filter(|t| t.spaced && placed.overlaps(&t.extent, 1 - axis)).map(|t| t.extent).collect();
    row.sort_by_key(|e| e.range(axis));
    row
}

struct Match {
    at: i64,
    centred: bool,
    met: Vec<(i64, Extent)>,
}

fn lines(placed: &Extent, targets: &[Target]) -> Vec<Line> {
    let mut out = Vec::new();
    for axis in 0..2 {
        let across = 1 - axis;
        let mut found: Vec<Match> = Vec::new();
        for target in targets.iter().filter(|t| t.axes[axis]) {
            for (mine, kind) in placed.features(axis) {
                for (theirs, _) in target.features(axis).filter(|(_, k)| *k == kind) {
                    if (theirs - mine).abs() > SAME {
                        continue;
                    }
                    let index = found.iter().position(|m| (m.at - theirs).abs() <= SAME).unwrap_or_else(|| {
                        found.push(Match { at: theirs, centred: false, met: Vec::new() });
                        found.len() - 1
                    });
                    let entry = &mut found[index];
                    entry.centred |= kind == Feature::Centre;
                    let away = (target.extent.mid(across) - placed.mid(across)).abs();
                    if !entry.met.iter().any(|(_, extent)| *extent == target.extent) {
                        entry.met.push((away, target.extent));
                    }
                }
            }
        }
        found.sort_by(|a, b| b.centred.cmp(&a.centred).then(b.met.len().cmp(&a.met.len())).then(a.at.cmp(&b.at)));
        let shown = if found.first().is_some_and(|m| m.centred) { 1 } else { MAX_LINES };
        for mut m in found.into_iter().take(shown) {
            m.met.sort_by_key(|&(away, _)| away);
            let mut boxes = vec![placed.range(across)];
            boxes.extend(m.met.iter().take(MAX_MET).map(|(_, extent)| extent.range(across)));
            boxes.sort_unstable();
            let mut end = boxes[0][1];
            for &[lo, hi] in &boxes[1..] {
                if end < lo {
                    out.push(Line { axis, at: clamp(m.at), span: [clamp(end), clamp(lo)] });
                }
                end = end.max(hi);
            }
        }
    }
    out
}

fn gaps(placed: &Extent, targets: &[Target]) -> Vec<Gap> {
    let mut out: Vec<Gap> = Vec::new();
    for axis in 0..2 {
        let row = row(placed, targets, axis);
        let before = row.iter().filter(|t| t.range(axis)[1] <= placed.range(axis)[0] + SAME).max_by_key(|t| t.range(axis)[1]);
        let after = row.iter().filter(|t| t.range(axis)[0] >= placed.range(axis)[1] - SAME).min_by_key(|t| t.range(axis)[0]);
        let mine_before = before.map(|b| (b, placed, placed.range(axis)[0] - b.range(axis)[1]));
        let mine_after = after.map(|a| (placed, a, a.range(axis)[0] - placed.range(axis)[1]));
        let mut found: Vec<Gap> = Vec::new();
        for (low, high, gap) in [mine_before, mine_after].into_iter().flatten() {
            if gap <= SAME {
                continue;
            }
            let others = row.windows(2).filter(|pair| (pair[1].range(axis)[0] - pair[0].range(axis)[1] - gap).abs() <= 2 * SAME);
            let mirrored = [mine_before, mine_after].into_iter().flatten().filter(|(l, _, g)| !std::ptr::eq(*l, low) && (g - gap).abs() <= 2 * SAME);
            let matching: Vec<(Extent, Extent)> = others.map(|pair| (pair[0], pair[1])).chain(mirrored.map(|(l, h, _)| (*l, *h))).collect();
            if matching.is_empty() {
                continue;
            }
            for (low, high) in std::iter::once((*low, *high)).chain(matching) {
                let across = 1 - axis;
                let ([a, b], [c, d]) = (low.range(across), high.range(across));
                let span = [a.max(c), b.min(d)];
                let cross = (span[0] + span[1]) / 2;
                let gap = Gap { axis, from: clamp(low.range(axis)[1]), to: clamp(high.range(axis)[0]), cross: clamp(cross), span: span.map(clamp), pitch: clamp(if low.origin.is_some() && high.origin.is_some() { (high.anchor(axis) - low.anchor(axis)).abs() } else { (high.mid(axis) - low.mid(axis)).abs() }) };
                if !found.iter().any(|g| g.from == gap.from && g.to == gap.to) {
                    found.push(gap);
                }
            }
        }
        found.sort_by_key(|g| (i64::from(g.from) - placed.mid(axis)).abs());
        found.truncate(MAX_GAPS);
        out.extend(found);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const MM: i32 = 1_000_000;

    fn body(x: i32, y: i32, w: i32, h: i32) -> Extent {
        Extent::new(V2::new(x * MM, y * MM), V2::new((x + w) * MM, (y + h) * MM))
    }

    fn part(x: i32, y: i32, w: i32, h: i32) -> Target {
        Target { extent: body(x, y, w, h), axes: [true; 2], spaced: true, centres_only: false }
    }

    fn ask(moving: Extent, targets: &[Target], raw: V2, grid: V2) -> Guided {
        solve(&Request { moving, targets, bodies: &[], obstacles: &[], raw, grid, tolerance: MM / 2, magnet: [true; 2] })
    }

    #[test]
    fn guides_snap_cases() {
        let cases: &[(&str, fn())] = &[
            ("without_a_guide_in_reach_the_part_goes_where_the_grid_snap_puts_it", || {
        let targets = [part(40, 40, 3, 3)];
        let guided = ask(body(0, 0, 4, 2), &targets, V2::new(10_130_000, 7_870_000), V2::new(10_000_000, 8_000_000));
        assert_eq!(guided.by, V2::new(10_000_000, 8_000_000));
        assert!(guided.lines.is_empty() && guided.gaps.is_empty() && guided.held == [false, false]);
    }),
            ("an_edge_within_reach_pulls_the_part_off_the_grid_onto_the_line", || {
        let targets = [part(20, 20, 3, 3)];
        let raw = V2::new(19_800_000, 5 * MM);
        let guided = ask(body(0, 0, 4, 2), &targets, raw, V2::new(19 * MM, 5 * MM));
        assert_eq!(guided.by.x, 20 * MM, "the left edge of the part lands on the left edge of the target");
        assert_eq!(guided.held, [true, false]);
        let line = guided.lines.iter().find(|l| l.axis == 0).expect("a vertical line");
        assert_eq!(line.at, 20 * MM);
        assert_eq!(line.span, [7 * MM, 20 * MM], "the guide stops at the facing edges");
    }),
            ("a_centre_aligns_to_a_centre_and_never_to_an_edge", || {
        let targets = [part(20, 20, 4, 4)];
        let moving = body(0, 0, 2, 2);
        let centred = ask(moving, &targets, V2::new(20_700_000, 0), V2::new(20_700_000, 0));
        assert_eq!(centred.by.x, 21 * MM);
        let mid_to_edge = ask(moving, &targets, V2::new(18_900_000, 0), V2::new(18_900_000, 0));
        assert_eq!(mid_to_edge.by.x, 18_900_000, "the centre of the part is not pulled to an edge");
    }),
            ("a_part_between_two_neighbours_snaps_to_equal_gaps_and_marks_both", || {
        let targets = [part(0, 0, 2, 2), part(20, 0, 2, 2)];
        let moving = body(0, 0, 4, 2);
        let raw = V2::new(8_800_000, 0);
        let guided = ask(moving, &targets, raw, V2::new(8_500_000, 0));
        assert_eq!(guided.by.x, 9 * MM, "7 mm of room on each side");
        let widths: Vec<i32> = guided.gaps.iter().filter(|g| g.axis == 0).map(|g| g.to - g.from).collect();
        assert_eq!(widths, [7 * MM, 7 * MM]);
    }),
            ("a_gap_carries_the_centre_pitch_of_its_two_parts_apart_from_the_edge_clearance", || {
        let origin = |extent: Extent, at: V2| Extent { origin: Some(at), ..extent };
        let low = Target { extent: origin(body(0, 0, 2, 2), V2::new(MM / 2, MM)), ..part(0, 0, 2, 2) };
        let high = Target { extent: origin(body(20, 0, 2, 2), V2::new(21 * MM, MM)), ..part(20, 0, 2, 2) };
        let moving = origin(body(0, 0, 4, 2), V2::new(2 * MM, MM));
        let guided = ask(moving, &[low, high], V2::new(8_800_000, 0), V2::new(8_500_000, 0));
        let gaps: Vec<(i32, i32)> = guided.gaps.iter().filter(|g| g.axis == 0).map(|g| (g.to - g.from, g.pitch)).collect();
        assert!(gaps.contains(&(7 * MM, 10 * MM + MM / 2)) && gaps.contains(&(7 * MM, 10 * MM)), "{gaps:?}: the pitch runs between the anchors, the gap between the edges");
    }),
            ("a_part_continues_the_rhythm_of_a_row", || {
        let targets = [part(0, 0, 2, 2), part(5, 0, 2, 2)];
        let moving = body(0, 0, 2, 2);
        let guided = ask(moving, &targets, V2::new(9_700_000, 0), V2::new(9_500_000, 0));
        assert_eq!(guided.by.x, 10 * MM, "the same 3 mm gap again");
        let gaps: Vec<[i32; 2]> = guided.gaps.iter().filter(|g| g.axis == 0).map(|g| [g.from, g.to]).collect();
        assert!(gaps.contains(&[7 * MM, 10 * MM]) && gaps.contains(&[2 * MM, 5 * MM]), "{gaps:?}");
    }),
            ("an_alignment_that_the_grid_already_meets_wins_over_a_closer_one_off_the_grid", || {
        let targets = [part(20, 30, 3, 3), Target { extent: Extent::new(V2::new(19_700_000, 40 * MM), V2::new(19_700_000, 41 * MM)), axes: [true, false], spaced: false, centres_only: false }];
        let guided = ask(body(0, 0, 4, 2), &targets, V2::new(19_750_000, 0), V2::new(20 * MM, 0));
        assert_eq!(guided.by.x, 20 * MM);
        assert_eq!(guided.held, [false, false]);
        assert!(guided.lines.iter().any(|l| l.axis == 0 && l.at == 20 * MM));
    }),
            ("a_locked_axis_keeps_the_grid_but_still_shows_what_it_meets", || {
        let targets = [part(20, 0, 3, 3), part(40, 0, 3, 3)];
        let request = Request { moving: body(0, 0, 4, 2), targets: &targets, bodies: &[], obstacles: &[], raw: V2::new(19_800_000, 100_000), grid: V2::new(19_500_000, 0), tolerance: MM / 2, magnet: [false, false] };
        let guided = solve(&request);
        assert_eq!(guided.by, V2::new(19_500_000, 0));
        assert!(guided.lines.iter().any(|l| l.axis == 1 && l.at == 0 && l.span == [23_500_000, 40 * MM]), "the guide clears both overlapping boxes");
    }),
            ("the_magnet_never_makes_two_courtyards_of_one_side_touch", || {
        let targets = [part(20, 0, 3, 3)];
        let moving = body(0, 0, 4, 2);
        let (raw, grid) = (V2::new(15_800_000, 0), V2::new(15_500_000, 0));
        let on = |back: bool| Solid { extent: targets[0].extent, back };
        let mine = [Solid { extent: moving, back: false }];
        let ask = |obstacles: &[Solid], raw: V2, grid: V2| solve(&Request { moving, targets: &targets, bodies: &mine, obstacles, raw, grid, tolerance: MM / 2, magnet: [true; 2] });
        assert_eq!(ask(&[], raw, grid).by.x, 16 * MM, "nothing in the way: the part abuts");
        assert_eq!(ask(&[on(false)], raw, grid).by.x, grid.x, "abutting courtyards count as a clash, so the grid keeps the part");
        assert_eq!(ask(&[on(true)], raw, grid).by.x, 16 * MM, "a courtyard on the other side is no clash");
        let inside = V2::new(18_800_000, 5 * MM);
        let stacked = ask(&[on(false)], inside, V2::new(18_500_000, 5 * MM));
        assert_eq!(stacked.by.x, 19 * MM, "clear of it on the other axis, the edges still line up");
        let dragged_across = ask(&[on(false)], V2::new(19_800_000, 0), V2::new(19_400_000, 0));
        assert_eq!(dragged_across.by.x, 20 * MM, "where the grid already overlaps, the magnet adds no new clash");
    }),
            ("a_part_of_the_other_side_offers_its_centre_and_not_its_edges", || {
        let targets = [Target { spaced: false, centres_only: true, ..part(20, 20, 4, 4) }];
        let moving = body(0, 0, 2, 2);
        let centred = ask(moving, &targets, V2::new(20_700_000, 0), V2::new(20_700_000, 0));
        assert_eq!(centred.by.x, 21 * MM);
        let edge = ask(moving, &targets, V2::new(19_800_000, 0), V2::new(19_800_000, 0));
        assert_eq!(edge.by.x, 19_800_000);
        assert!(edge.lines.is_empty());
    }),
        ];
        for (label, case) in cases {
            if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(*case)) {
                let message = if let Some(text) = payload.downcast_ref::<String>() {
                    text.clone()
                } else if let Some(text) = payload.downcast_ref::<&str>() {
                    (*text).to_owned()
                } else {
                    String::new()
                };
                panic!("{label}: {message}");
            }
        }
    }








    fn ask_slanted(moving: Extent, parts: &[Target], pins: [Option<V2>; 2], obstacles: &[Solid], raw: V2, grid: V2) -> Guided {
        let mine = [Solid { extent: moving, back: false }];
        let request = Request { moving, targets: parts, bodies: &mine, obstacles, raw, grid, tolerance: MM / 2, magnet: [true; 2] };
        solve_slanted(&request, &Slanting { parts, pins })
    }

    fn at(x: i32, y: i32) -> V2 {
        V2::new(x * MM, y * MM)
    }

    fn placed(guided: &Guided, moving: Extent) -> V2 {
        let pivot = moving.pivot();
        V2::new(pivot.x + guided.by.x, pivot.y + guided.by.y)
    }

    #[test]
    fn a_slant_never_makes_two_courtyards_of_one_side_touch() {
        let parts = [part(18, 18, 4, 4)];
        let moving = body(0, 0, 2, 2);
        let obstacle = Solid { extent: Extent::new(at(23, 12), V2::new(25_200_000, 16 * MM)), back: false };
        let (raw, grid) = (V2::new(25_100_000, 13_000_000), V2::new(25_300_000, 13_000_000));
        let guided = ask_slanted(moving, &parts, [None; 2], &[obstacle], raw, grid);
        let p = placed(&guided, moving);
        assert_ne!(i64::from(p.x) + i64::from(p.y), 40 * i64::from(MM), "the line runs through the neighbour, so it is not offered");
        assert!(guided.slanted.rays.iter().all(Option::is_none));
    }
}
