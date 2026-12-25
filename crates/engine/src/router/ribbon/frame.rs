use crate::geom::V2;

const COMPASS: [(i64, i64); 8] = [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::router) struct Heading(u8);

impl Heading {
    pub(in crate::router) fn all() -> impl Iterator<Item = Heading> {
        (0..8).map(Heading)
    }

    pub(in crate::router) fn of(from: V2, to: V2) -> Option<Heading> {
        let (dx, dy) = (i64::from(to.x) - i64::from(from.x), i64::from(to.y) - i64::from(from.y));
        Heading::all().find(|heading| {
            let (x, y) = heading.step();
            (dx * y - dy * x).abs() <= 2 && dx * x + dy * y > 0
        })
    }

    pub(in crate::router) fn nearest(from: V2, to: V2) -> Heading {
        let (dx, dy) = (f64::from(to.x) - f64::from(from.x), f64::from(to.y) - f64::from(from.y));
        Heading((dy.atan2(dx) / std::f64::consts::FRAC_PI_4).round().rem_euclid(8.0) as u8 % 8)
    }

    pub(in crate::router) fn index(self) -> usize {
        self.0 as usize
    }

    pub(in crate::router) fn step(self) -> (i64, i64) {
        COMPASS[self.0 as usize]
    }

    pub(in crate::router) fn turned(self, eighths: i8) -> Heading {
        Heading((self.0 as i8 + eighths).rem_euclid(8) as u8)
    }

    pub(in crate::router) fn is_diagonal(self) -> bool {
        self.0 % 2 == 1
    }

    pub(in crate::router) fn step_length(self) -> f64 {
        if self.is_diagonal() { std::f64::consts::SQRT_2 } else { 1.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Frame {
    pub(super) origin: V2,
    pub(super) heading: Heading,
}

impl Frame {
    fn steps(&self, heading: Heading, at: V2) -> i64 {
        let (x, y) = heading.step();
        let along = (i64::from(at.x) - i64::from(self.origin.x)) * x + (i64::from(at.y) - i64::from(self.origin.y)) * y;
        if heading.is_diagonal() { along.div_euclid(2) } else { along }
    }

    pub(super) fn ahead(&self, at: V2) -> i64 {
        self.steps(self.heading, at)
    }

    pub(super) fn aside(&self, at: V2) -> i64 {
        self.steps(self.heading.turned(2), at)
    }

    pub(super) fn point(&self, ahead: i64, aside: i64) -> V2 {
        let ((ax, ay), (sx, sy)) = (self.heading.step(), self.heading.turned(2).step());
        self.origin + V2::new((ax * ahead + sx * aside) as i32, (ay * ahead + sy * aside) as i32)
    }

    pub(super) fn steps_for(&self, length: f64) -> i64 {
        (length / self.heading.step_length()).ceil() as i64
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Lanes {
    straight: Vec<i64>,
    diagonal: Vec<i64>,
}

impl Lanes {
    pub(super) fn new(gaps: &[i32]) -> Lanes {
        let whole = |length: f64| (length / 4.0).ceil() as i64 * 4;
        let running = |gap: &dyn Fn(i32) -> i64| {
            let mut at = vec![0];
            gaps.iter().for_each(|&wanted| at.push(at[at.len() - 1] + gap(wanted)));
            let middle = at[at.len() - 1] / 2;
            at.iter_mut().for_each(|lane| *lane -= middle);
            at
        };
        Lanes { straight: running(&|gap| whole(f64::from(gap))), diagonal: running(&|gap| whole(f64::from(gap) * std::f64::consts::SQRT_2)) }
    }

    pub(super) fn aside(&self, lane: usize, heading: Heading) -> i64 {
        if heading.is_diagonal() { self.diagonal[lane] / 2 } else { self.straight[lane] }
    }

    fn line_shift(&self, lane: usize, from: V2, to: V2) -> (f64, f64, f64) {
        match Heading::of(from, to) {
            Some(heading) => {
                let (x, y) = heading.turned(2).step();
                let shift = if heading.is_diagonal() { self.diagonal[lane] } else { self.straight[lane] };
                (x as f64, y as f64, shift as f64)
            }
            None => {
                let (dx, dy) = (f64::from(to.x) - f64::from(from.x), f64::from(to.y) - f64::from(from.y));
                let length = dx.hypot(dy).max(1.0);
                (-dy / length, dx / length, self.straight[lane] as f64)
            }
        }
    }

    pub(super) fn beside(&self, lane: usize, guide: &[V2]) -> Option<Vec<V2>> {
        let mut sides: Vec<(V2, V2)> = guide.windows(2).filter(|pair| pair[0] != pair[1]).map(|pair| (pair[0], pair[1])).collect();
        loop {
            let lines: Vec<_> = sides.iter().map(|&(from, to)| self.line_shift(lane, from, to)).collect();
            let square = |at: V2, (x, y, shift): (f64, f64, f64)| {
                let scale = shift / (x * x + y * y);
                at + V2::new((x * scale).round() as i32, (y * scale).round() as i32)
            };
            let mut points = vec![square(sides.first()?.0, lines[0])];
            for index in 1..sides.len() {
                points.push(corner(sides[index - 1], lines[index - 1], sides[index], lines[index])?);
            }
            points.push(square(sides[sides.len() - 1].1, lines[lines.len() - 1]));
            let backward = |index: &usize| {
                let ((from, to), made) = (sides[*index], points[index + 1] - points[*index]);
                i64::from(made.x) * (i64::from(to.x) - i64::from(from.x)) + i64::from(made.y) * (i64::from(to.y) - i64::from(from.y)) < 0
            };
            let Some(tight) = (0..sides.len()).find(backward) else { return Some(points) };
            if tight == 0 || tight == sides.len() - 1 {
                return None;
            }
            sides.remove(tight);
        }
    }
}

fn corner(before: (V2, V2), a: (f64, f64, f64), after: (V2, V2), b: (f64, f64, f64)) -> Option<V2> {
    let origin = before.1;
    let at_origin = |side: (V2, V2), line: (f64, f64, f64)| {
        line.2 + line.0 * (f64::from(side.0.x) - f64::from(origin.x)) + line.1 * (f64::from(side.0.y) - f64::from(origin.y))
    };
    let (c1, c2) = (a.2 + a.0 * (f64::from(before.1.x) - f64::from(origin.x)) + a.1 * (f64::from(before.1.y) - f64::from(origin.y)), at_origin(after, b));
    let across = a.0 * b.1 - a.1 * b.0;
    if across.abs() < 1e-6 {
        return None;
    }
    let (x, y) = ((c1 * b.1 - c2 * a.1) / across, (a.0 * c2 - b.0 * c1) / across);
    Some(origin + V2::new(x.round() as i32, y.round() as i32))
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Anchor {
    pub(super) at: V2,
    pub(super) jog: i64,
    pub(super) straight: i64,
}

impl Anchor {
    pub(super) fn bare(at: V2) -> Anchor {
        Anchor { at, jog: 0, straight: 0 }
    }
}

pub(super) struct Fan {
    pub(super) strands: Vec<Vec<V2>>,
    pub(super) depth: i64,
}

pub(super) fn fan(frame: &Frame, anchors: &[Anchor], gaps: &[i32], to: &[i64], front: Option<i64>) -> Fan {
    let count = anchors.len();
    let from: Vec<(i64, i64)> = anchors.iter().map(|anchor| (frame.ahead(anchor.at) + anchor.jog.abs(), frame.aside(anchor.at) + anchor.jog)).collect();
    let mut bend: Vec<i64> = anchors.iter().map(|anchor| frame.ahead(anchor.at) + anchor.straight.max(anchor.jog.abs())).collect();
    let step_back = |lane: usize| (f64::from(gaps[lane]) * std::f64::consts::SQRT_2 / frame.heading.step_length()).ceil() as i64;
    for lane in (0..count.saturating_sub(1)).rev() {
        if to[lane] > from[lane].1 && to[lane + 1] > from[lane + 1].1 {
            bend[lane] = bend[lane].max(bend[lane + 1] + step_back(lane) - (from[lane + 1].1 - from[lane].1));
        }
    }
    for lane in 1..count {
        if to[lane] < from[lane].1 && to[lane - 1] < from[lane - 1].1 {
            bend[lane] = bend[lane].max(bend[lane - 1] + step_back(lane - 1) - (from[lane].1 - from[lane - 1].1));
        }
    }
    let shift = |lane: usize| to[lane] - from[lane].1;
    let depth = front.unwrap_or_else(|| (0..count).map(|lane| bend[lane] + shift(lane).abs()).max().unwrap_or(0));
    let strands = (0..count)
        .map(|lane| {
            let bend = bend[lane].min(depth);
            let run = shift(lane).abs().min(depth - bend);
            let aside = from[lane].1 + shift(lane).signum() * run;
            let mut strand = vec![anchors[lane].at, frame.point(from[lane].0.min(depth), from[lane].1), frame.point(bend, from[lane].1), frame.point(bend + run, aside), frame.point(depth, aside)];
            strand.dedup();
            strand
        })
        .collect();
    Fan { strands, depth }
}
