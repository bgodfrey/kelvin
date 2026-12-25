use crate::geom::V2;

use super::frame::Heading;

const MISS: f64 = 3.0;

pub(super) struct Way {
    pub(super) cost: f64,
    pub(super) points: Vec<V2>,
}

pub(super) struct Bends {
    pub(super) lead: f64,
    pub(super) link: f64,
    pub(super) corner: f64,
}

fn turns(first: Heading, last: Option<Heading>) -> Vec<Vec<Heading>> {
    let mut found = Vec::new();
    for side in [1i8, -1] {
        for most in 0..=4i8 {
            if most > 0 || side == 1 {
                found.push((0..=most).map(|turn| first.turned(side * turn)).collect::<Vec<_>>());
            }
        }
        for peak in 1..=2i8 {
            for back in 0..peak {
                found.push((0..=peak).chain((back..peak).rev()).map(|turn| first.turned(side * turn)).collect());
            }
        }
    }
    found.retain(|way| last.is_none_or(|last| way[way.len() - 1] == last));
    found
}

fn stretched(way: &[Heading], from: V2, to: V2, bends: &Bends, offer: &mut impl FnMut(Vec<V2>)) {
    let count = way.len();
    let least = |index: usize| if index == 0 || index == count - 1 { bends.lead } else { bends.link };
    let least: Vec<i64> = (0..count).map(|index| (least(index) / way[index].step_length()).ceil() as i64).collect();
    let (mut x, mut y) = (i64::from(to.x) - i64::from(from.x), i64::from(to.y) - i64::from(from.y));
    for (heading, steps) in way.iter().zip(&least) {
        x -= heading.step().0 * steps;
        y -= heading.step().1 * steps;
    }
    let walk = |lengths: &[i64]| {
        let mut points = vec![from];
        for (heading, steps) in way.iter().zip(lengths) {
            let at = points[points.len() - 1];
            points.push(at + V2::new((heading.step().0 * steps) as i32, (heading.step().1 * steps) as i32));
        }
        points
    };
    for first in 0..count {
        for second in first + 1..count {
            let ((ux, uy), (vx, vy)) = (way[first].step(), way[second].step());
            let across = ux * vy - uy * vx;
            if across == 0 {
                continue;
            }
            let (a, b) = (x * vy - y * vx, ux * y - uy * x);
            if a * across < 0 || b * across < 0 || a % across != 0 || b % across != 0 {
                continue;
            }
            let mut lengths = least.clone();
            lengths[first] += a / across;
            lengths[second] += b / across;
            offer(walk(&lengths));
        }
    }
}

pub(super) fn ways(from: V2, heading: Heading, to: V2, last: Option<Heading>, bends: &Bends) -> Vec<Way> {
    let mut found: Vec<Way> = Vec::new();
    let mut offer = |mut points: Vec<V2>| {
        points.dedup();
        let length: f64 = points.windows(2).map(|pair| f64::from(pair[1].x - pair[0].x).hypot(f64::from(pair[1].y - pair[0].y))).sum();
        let end = points[points.len() - 1];
        let miss = f64::from(to.x - end.x).hypot(f64::from(to.y - end.y));
        found.push(Way { cost: length + bends.corner * points.len() as f64 + MISS * miss, points });
    };
    for way in turns(heading, last) {
        stretched(&way, from, to, bends, &mut offer);
    }
    let (x, y) = heading.step();
    let along = (i64::from(to.x) - i64::from(from.x)) * x + (i64::from(to.y) - i64::from(from.y)) * y;
    let steps = if heading.is_diagonal() { along / 2 } else { along };
    let least = (bends.lead / heading.step_length()).ceil() as i64;
    if last.is_none_or(|last| last == heading) && steps >= least {
        let end = from + V2::new((x * steps) as i32, (y * steps) as i32);
        if last.is_none() || end == to {
            offer(vec![from, end]);
        }
    }
    found.sort_by(|a, b| a.cost.total_cmp(&b.cost));
    found.dedup_by(|a, b| a.points == b.points);
    found
}
