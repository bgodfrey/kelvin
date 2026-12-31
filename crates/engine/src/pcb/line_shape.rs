use crate::geom::V2;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;

type Point = [f64; 2];

pub const DEFAULT_MITER: f64 = 50.0;
const LARGEST_MITER: f64 = 80.0;
const STRAIGHT: f64 = 0.01;
const SHARPEST_POINT: f64 = 150.0 * std::f64::consts::PI / 180.0;
const REACH: f64 = 1_000.0;
const TIDY: i32 = 50;
const BRIDGE_INSET: f64 = 20.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ends {
    Round,
    Square,
    Truncate,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Corners {
    Round,
    Square,
    Miter(f64),
    Adaptive(f64),
    Curve(i32),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Leg {
    pub start: V2,
    pub mid: Option<V2>,
    pub end: V2,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Taper {
    pub width: i32,
    pub length: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub path: Vec<Leg>,
    pub width: i32,
    pub taper: Option<Taper>,
    pub ends: Ends,
    pub corners: Corners,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Corner {
    pub at: V2,
    pub cut_percent: f64,
    pub limited: bool,
}

#[derive(Debug, Clone)]
pub struct Outline {
    pub copper: ShapePolySet,
    pub corners: Vec<Corner>,
}

fn float(at: V2) -> Point {
    [f64::from(at.x), f64::from(at.y)]
}

fn whole([x, y]: Point) -> V2 {
    V2::new(x.round() as i32, y.round() as i32)
}

fn moved(from: Point, along: Point, by: f64) -> Point {
    [from[0] + along[0] * by, from[1] + along[1] * by]
}

fn less(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

fn cross(a: Point, b: Point) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn length(a: Point) -> f64 {
    a[0].hypot(a[1])
}

fn unit(a: Point) -> Point {
    let long = length(a);
    [a[0] / long, a[1] / long]
}

fn left([x, y]: Point) -> Point {
    [-y, x]
}

fn meeting(a: Point, along_a: Point, b: Point, along_b: Point) -> Option<Point> {
    let slant = cross(along_a, along_b);
    (slant.abs() > 1e-9).then(|| moved(a, along_a, cross(less(b, a), along_b) / slant))
}

fn turn(before: Point, after: Point) -> f64 {
    cross(before, after).atan2(dot(before, after))
}

struct Circle {
    center: Point,
    radius: f64,
    from: f64,
    sweep: f64,
}

fn circle(start: Point, mid: Point, end: Point) -> Option<Circle> {
    let (first, second) = (less(mid, start), less(end, mid));
    let halfway = |a: Point, b: Point| [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    let center = meeting(halfway(start, mid), left(first), halfway(mid, end), left(second))?;
    let angle = |at: Point| (at[1] - center[1]).atan2(at[0] - center[0]);
    let turned = |from: f64, to: f64| (to - from).rem_euclid(std::f64::consts::TAU);
    let (from, forward, all) = (angle(start), turned(angle(start), angle(mid)), turned(angle(start), angle(end)));
    let sweep = if forward <= all { all } else { all - std::f64::consts::TAU };
    Some(Circle { center, radius: length(less(start, center)), from, sweep })
}

impl Circle {
    fn at(&self, part: f64) -> Point {
        let angle = self.from + self.sweep * part;
        [self.center[0] + self.radius * angle.cos(), self.center[1] + self.radius * angle.sin()]
    }

    fn steps(&self, outside: f64, max_error: i32) -> usize {
        let step = 2.0 * (1.0 - (f64::from(max_error) / (self.radius + outside)).min(0.5)).acos();
        (self.sweep.abs() / step).ceil().max(1.0) as usize
    }

    fn direction(&self, part: f64) -> Point {
        let angle = self.from + self.sweep * part;
        let forward = self.sweep.signum();
        [-angle.sin() * forward, angle.cos() * forward]
    }
}

fn directions(leg: &Leg) -> (Point, Point) {
    let straight = unit(less(float(leg.end), float(leg.start)));
    match leg.mid.and_then(|mid| circle(float(leg.start), float(mid), float(leg.end))) {
        Some(circle) => (circle.direction(0.0), circle.direction(1.0)),
        None => (straight, straight),
    }
}

fn joined(path: &[Leg]) -> Vec<Leg> {
    let mut legs: Vec<Leg> = Vec::new();
    for leg in path.iter().filter(|leg| leg.start != leg.end) {
        match legs.last_mut() {
            Some(last) if last.mid.is_none() && leg.mid.is_none() && turn(directions(last).1, directions(leg).0).abs() < 1e-6 => last.end = leg.end,
            _ => legs.push(*leg),
        }
    }
    legs
}

pub fn curved(path: &[Leg], radius: i32) -> (Vec<Leg>, Vec<Corner>) {
    let legs = joined(path);
    let bends = |index: usize| {
        let (Some(before), Some(after)) = (legs.get(index), legs.get(index + 1)) else { return None };
        let angle = turn(directions(before).1, directions(after).0);
        (before.mid.is_none() && after.mid.is_none() && angle.abs() > STRAIGHT && angle.abs() < SHARPEST_POINT).then_some(angle)
    };
    let room = |index: usize| {
        let whole = length(less(float(legs[index].end), float(legs[index].start)));
        let shared = index > 0 && bends(index - 1).is_some() && bends(index).is_some();
        if shared { whole / 2.0 } else { whole }
    };
    let (mut made, mut corners): (Vec<Leg>, Vec<Corner>) = (Vec::new(), Vec::new());
    let mut start = legs.first().map(|leg| leg.start).unwrap_or_default();
    for (index, leg) in legs.iter().enumerate() {
        let Some(angle) = bends(index) else {
            made.push(Leg { start, ..*leg });
            start = leg.end;
            continue;
        };
        let next = &legs[index + 1];
        let half = (angle.abs() / 2.0).tan();
        let wanted = f64::from(radius) * half;
        let back = wanted.min(room(index)).min(room(index + 1));
        let (along, onward, at) = (directions(leg).1, directions(next).0, float(leg.end));
        let (enter, leave) = (whole(moved(at, along, -back)), whole(moved(at, onward, back)));
        let bent = back / half;
        let inward = unit(less(onward, along));
        let center = moved(at, inward, bent.hypot(back));
        let mid = whole(moved(center, inward, -bent));
        if start != enter {
            made.push(Leg { start, mid: None, end: enter });
        }
        made.push(Leg { start: enter, mid: Some(mid), end: leave });
        corners.push(Corner { at: leg.end, cut_percent: 0.0, limited: back < wanted - 1.0 });
        start = leave;
    }
    made.retain(|leg| leg.start != leg.end);
    (made, corners)
}

struct Node {
    at: Point,
    half: f64,
    corner: bool,
}

fn nodes(line: &Line, path: &[Leg], max_error: i32) -> Vec<Node> {
    let widest = f64::from(line.taper.map_or(line.width, |taper| taper.width.max(line.width))) / 2.0;
    let mut points: Vec<(Point, bool)> = Vec::new();
    for (index, leg) in path.iter().enumerate() {
        let corner = index > 0 && turn(directions(&path[index - 1]).1, directions(leg).0).abs() > STRAIGHT;
        points.push((float(leg.start), corner));
        if let Some(circle) = leg.mid.and_then(|mid| circle(float(leg.start), float(mid), float(leg.end))) {
            let steps = circle.steps(widest, max_error);
            points.extend((1..steps).map(|step| (circle.at(step as f64 / steps as f64), false)));
        }
    }
    points.extend(path.last().map(|leg| (float(leg.end), false)));
    let total: f64 = points.windows(2).map(|pair| length(less(pair[1].0, pair[0].0))).sum();
    let half = f64::from(line.width) / 2.0;
    let (begins, end) = match line.taper {
        Some(Taper { width, length: 0 }) => (0.0, f64::from(width) / 2.0),
        Some(Taper { width, length }) => ((total - f64::from(length)).max(0.0), f64::from(width) / 2.0),
        None => (total, half),
    };
    let half_at = |walked: f64| if walked <= begins || total <= begins { half } else { half + (end - half) * (walked - begins) / (total - begins) };
    let (mut nodes, mut walked): (Vec<Node>, f64) = (Vec::new(), 0.0);
    for (index, &(at, corner)) in points.iter().enumerate() {
        if let Some(&(before, _)) = index.checked_sub(1).and_then(|before| points.get(before)) {
            let step = length(less(at, before));
            if walked < begins - 1.0 && begins + 1.0 < walked + step {
                nodes.push(Node { at: moved(before, unit(less(at, before)), begins - walked), half, corner: false });
            }
            walked += step;
        }
        nodes.push(Node { at, half: half_at(walked), corner });
    }
    nodes
}

fn add(copper: &mut ShapePolySet, points: &[Point]) {
    let mut points: Vec<V2> = points.iter().copied().map(whole).collect();
    points.dedup();
    let area: f64 = (0..points.len()).map(|index| cross(float(points[index]), float(points[(index + 1) % points.len()]))).sum();
    if points.len() < 3 || area == 0.0 {
        return;
    }
    if area < 0.0 {
        points.reverse();
    }
    copper.add_outline(&ShapeLineChain::from_points(&points, true));
}

fn disc(copper: &mut ShapePolySet, at: Point, radius: f64, max_error: i32) {
    let circle = Circle { center: at, radius, from: 0.0, sweep: std::f64::consts::TAU };
    let steps = circle.steps(0.0, max_error).max(8).next_multiple_of(4);
    let points: Vec<Point> = (0..steps).map(|step| circle.at(step as f64 / steps as f64)).collect();
    add(copper, &points);
}

struct Edge {
    start: Point,
    end: Point,
}

impl Edge {
    fn along(&self) -> Point {
        less(self.end, self.start)
    }
}

fn edge(from: &Node, to: &Node, side: f64) -> Edge {
    let across = left(unit(less(to.at, from.at)));
    Edge { start: moved(from.at, across, side * from.half), end: moved(to.at, across, side * to.half) }
}

fn best_miter(width: f64, height: f64, angle: f64) -> f64 {
    let right_angle = 52.0 + 65.0 * (-1.35 * width / height).exp();
    right_angle.min(LARGEST_MITER) * (2.0 * (angle / 2.0).sin().powi(2)).min(1.0)
}

fn cut_away(cut: &mut ShapePolySet, nodes: &[Node], index: usize, outer: [&Edge; 2], tip: Point, inside: Point, wanted: f64) -> Corner {
    let diagonal = less(inside, tip);
    let (before, after) = (unit(outer[0].along()), unit(outer[1].along()));
    let slope = dot(unit(diagonal), after);
    let room = |edge: &Edge, far: Point, shared: bool| {
        let whole = length(less(tip, far)).max(length(edge.along()));
        if shared { whole / 2.0 } else { whole }
    };
    let bends = |at: Option<&Node>| at.is_some_and(|node| node.corner);
    let limit = room(outer[0], outer[0].start, index > 0 && bends(nodes.get(index - 1))).min(room(outer[1], outer[1].end, bends(nodes.get(index + 1))));
    let run = (wanted / 100.0 * length(diagonal) / slope).min(limit);
    let (first, second) = (moved(tip, before, -run), moved(tip, after, run));
    let (chord, outward) = (unit(less(second, first)), unit(less(tip, inside)));
    let (first, second) = (moved(first, chord, -REACH), moved(second, chord, REACH));
    let out = run * slope + REACH;
    add(cut, &[first, second, moved(second, outward, out), moved(first, outward, out)]);
    let percent = 100.0 * run * slope / length(diagonal);
    Corner { at: whole(nodes[index].at), cut_percent: percent, limited: percent < wanted - 0.1 }
}

pub fn outline(line: &Line, max_error: i32) -> Outline {
    let (path, mut corners) = match line.corners {
        Corners::Curve(radius) => curved(&line.path, radius),
        _ => (joined(&line.path), Vec::new()),
    };
    let nodes = nodes(line, &path, max_error);
    let (mut copper, mut cut) = (ShapePolySet::new(), ShapePolySet::new());
    for pair in nodes.windows(2) {
        let (one, other) = (edge(&pair[0], &pair[1], 1.0), edge(&pair[0], &pair[1], -1.0));
        add(&mut copper, &[one.start, one.end, other.end, other.start]);
    }
    for (index, three) in nodes.windows(3).enumerate() {
        let node = &three[1];
        let angle = turn(less(node.at, three[0].at), less(three[2].at, node.at));
        if angle.abs() < STRAIGHT {
            let along = unit(less(node.at, three[0].at));
            let across = left(along);
            let corner = |forward: f64, side: f64| moved(moved(node.at, along, forward * REACH), across, side * (node.half - BRIDGE_INSET));
            add(&mut copper, &[corner(-1.0, 1.0), corner(1.0, 1.0), corner(1.0, -1.0), corner(-1.0, -1.0)]);
        }
        let outside = -angle.signum();
        let outer = [edge(&three[0], node, outside), edge(node, &three[2], outside)];
        let tip = meeting(outer[0].end, outer[0].along(), outer[1].start, outer[1].along());
        let Some(tip) = tip.filter(|_| angle.abs() < SHARPEST_POINT && !(node.corner && line.corners == Corners::Round)) else {
            if angle.abs() > 1e-9 {
                disc(&mut copper, node.at, node.half, max_error);
            }
            continue;
        };
        let (before, after) = (unit(outer[0].along()), unit(outer[1].along()));
        let within = moved(node.at, unit(less(node.at, tip)), REACH);
        add(&mut copper, &[within, moved(outer[0].end, before, -REACH), tip, moved(outer[1].start, after, REACH)]);
        let wanted = match line.corners {
            Corners::Miter(percent) => percent,
            Corners::Adaptive(height) => best_miter(2.0 * node.half, height, angle.abs()),
            _ => 0.0,
        };
        if node.corner && wanted > 0.0 {
            let inner = [edge(&three[0], node, -outside), edge(node, &three[2], -outside)];
            let inside = meeting(inner[0].end, inner[0].along(), inner[1].start, inner[1].along()).unwrap_or(node.at);
            corners.push(cut_away(&mut cut, &nodes, index + 1, [&outer[0], &outer[1]], tip, inside, wanted));
        }
    }
    if let [first, second, ..] = &nodes[..]
        && let [.., before, last] = &nodes[..]
    {
        for (node, away) in [(first, unit(less(first.at, second.at))), (last, unit(less(last.at, before.at)))] {
            let across = left(away);
            let (one, other) = (moved(node.at, across, node.half), moved(node.at, across, -node.half));
            match line.ends {
                Ends::Round => disc(&mut copper, node.at, node.half, max_error),
                Ends::Square => add(&mut copper, &[one, moved(one, away, node.half), moved(other, away, node.half), other]),
                Ends::Truncate => {}
            }
        }
    }
    copper.simplify();
    if !cut.is_empty() {
        cut.simplify();
        copper.boolean_subtract(&cut);
    }
    copper.simplify_outlines(TIDY);
    Outline { copper, corners }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MM: f64 = 1e6;

    fn at(x: f64, y: f64) -> V2 {
        whole([x * MM, y * MM])
    }

    fn straight(start: V2, end: V2) -> Leg {
        Leg { start, mid: None, end }
    }

    fn square_mm(path: &[Leg], ends: Ends, corners: Corners, taper: Option<Taper>) -> f64 {
        let made = outline(&Line { path: path.to_vec(), width: 1_000_000, taper, ends, corners }, 5_000);
        assert_eq!(made.copper.outline_count(), 1, "{ends:?} {corners:?} {path:?}");
        assert!(!made.copper.has_holes(), "{ends:?} {corners:?} {path:?}");
        made.copper.area() / (MM * MM)
    }

    #[test]
    fn a_shaped_trace_is_one_piece_with_the_area_worked_out_by_hand() {
        let line = [straight(at(0.0, 0.0), at(10.0, 0.0))];
        let bend = [line[0], straight(at(10.0, 0.0), at(10.0, 10.0))];
        let narrow = |length| Some(Taper { width: 500_000, length });
        for (path, ends, corners, taper, wanted) in [
            (&line[..], Ends::Truncate, Corners::Round, None, 10.0),
            (&line[..], Ends::Square, Corners::Round, None, 11.0),
            (&line[..], Ends::Round, Corners::Square, None, 10.0 + std::f64::consts::FRAC_PI_4),
            (&line[..], Ends::Truncate, Corners::Round, narrow(0), 7.5),
            (&line[..], Ends::Truncate, Corners::Round, narrow(4_000_000), 9.0),
            (&bend[..], Ends::Truncate, Corners::Square, None, 20.0),
            (&bend[..], Ends::Truncate, Corners::Round, None, 19.75 + std::f64::consts::PI / 16.0),
            (&bend[..], Ends::Truncate, Corners::Miter(50.0), None, 19.5),
            (&bend[..], Ends::Truncate, Corners::Adaptive(1e12), None, 20.0 - 0.8 * 0.8 * 2.0),
            (&bend[..], Ends::Truncate, Corners::Curve(3_000_000), None, 14.0 + 1.5 * std::f64::consts::PI),
        ] {
            let found = square_mm(path, ends, corners, taper);
            assert!((found - wanted).abs() < 0.01, "{ends:?} {corners:?} {taper:?}: {found} mm2, not {wanted}");
        }
        for degrees in 0..90 {
            let turned = |x: f64, y: f64| {
                let (sin, cos) = f64::from(degrees).to_radians().sin_cos();
                at(x * cos - y * sin, x * sin + y * cos)
            };
            let half = 3.0 * std::f64::consts::FRAC_1_SQRT_2;
            let arc = Leg { start: turned(10.0, 0.0), mid: Some(turned(10.0 + half, 3.0 - half)), end: turned(13.0, 3.0) };
            let path = [straight(turned(0.0, 0.0), arc.start), arc, straight(arc.end, turned(13.0, 9.0))];
            let bend = [path[0], straight(arc.start, turned(10.0, 10.0))];
            for (corners, wanted) in [(Corners::Square, 20.0), (Corners::Miter(50.0), 19.5), (Corners::Curve(3_000_000), 14.0 + 1.5 * std::f64::consts::PI)] {
                let found = square_mm(&bend, Ends::Truncate, corners, None);
                assert!((found - wanted).abs() < 0.01, "{degrees} degrees, {corners:?}: {found} mm2, not {wanted}");
            }
            let found = square_mm(&path, Ends::Truncate, Corners::Round, None);
            assert!((found - 16.0 - 1.5 * std::f64::consts::PI).abs() < 0.01, "{degrees} degrees: {found} mm2");
        }
    }
}
