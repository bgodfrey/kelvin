use std::collections::HashMap;

use spade::{ConstrainedDelaunayTriangulation, HasPosition, Point2 as PlanePoint, Triangulation};
use truck_meshalgo::prelude::*;
use truck_stepio::r#in::alias::Surface;

use super::fill::Fill;
use super::{boundary_points, project, Compressed};

const COINCIDENT: f64 = 1e-9;
const CLOSED: f64 = 1e-6;
const CLOSURE_SAMPLES: u32 = 8;
const SAMPLES_PER_SPAN: usize = 4;
const LEAST_SAMPLES: usize = 24;
const NEAREST_TRIED: usize = 6;
const NEWTON_STEPS: usize = 30;
const NEWTON_HALVINGS: usize = 8;
const WHOLE_TURN: f64 = 1e-2;
const REFINE_PASSES: usize = 24;
const MOST_VERTICES: usize = 40_000;
const FLAT_SHARE: f64 = 1e-6;

type Uv = [f64; 2];

struct Sheet<'a> {
    surface: &'a Surface,
    low: [f64; 2],
    high: [f64; 2],
    bounded: [bool; 2],
    period: [Option<f64>; 2],
    samples: Vec<(Uv, Point3)>,
}

fn knot_spans(surface: &Surface) -> [usize; 2] {
    let spans = |knots: &[f64]| knots.windows(2).filter(|pair| pair[0] < pair[1]).count();
    match surface {
        Surface::BSplineSurface(surface) => [spans(surface.uknot_vec()), spans(surface.vknot_vec())],
        Surface::NurbsSurface(surface) => [spans(surface.uknot_vec()), spans(surface.vknot_vec())],
        Surface::ElementarySurface(_) | Surface::SweptCurve(_) => [1, 1],
    }
}

impl<'a> Sheet<'a> {
    fn of(surface: &'a Surface) -> Option<Sheet<'a>> {
        let spline = matches!(surface, Surface::BSplineSurface(_) | Surface::NurbsSurface(_));
        let (u, v) = surface.try_range_tuple();
        let mut sheet = Sheet { surface, low: [0.0; 2], high: [0.0; 2], bounded: [false; 2], period: [surface.u_period(), surface.v_period()], samples: Vec::new() };
        for (axis, range) in [u, v].into_iter().enumerate() {
            if let (true, Some((low, high))) = (spline, range) {
                (sheet.low[axis], sheet.high[axis], sheet.bounded[axis]) = (low, high, true);
            }
        }
        if !spline {
            return Some(sheet);
        }
        if sheet.bounded != [true; 2] {
            return None;
        }
        for axis in 0..2 {
            let closed = (0..=CLOSURE_SAMPLES).all(|step| {
                let across = sheet.low[1 - axis] + (sheet.high[1 - axis] - sheet.low[1 - axis]) * f64::from(step) / f64::from(CLOSURE_SAMPLES);
                let at = |along: f64| if axis == 0 { surface.subs(along, across) } else { surface.subs(across, along) };
                at(sheet.low[axis]).distance(at(sheet.high[axis])) < CLOSED
            });
            sheet.period[axis] = closed.then(|| sheet.high[axis] - sheet.low[axis]);
        }
        let counts = knot_spans(surface).map(|spans| (spans * SAMPLES_PER_SPAN).max(LEAST_SAMPLES));
        for i in 0..=counts[0] {
            for j in 0..=counts[1] {
                let uv = [sheet.low[0] + (sheet.high[0] - sheet.low[0]) * i as f64 / counts[0] as f64, sheet.low[1] + (sheet.high[1] - sheet.low[1]) * j as f64 / counts[1] as f64];
                sheet.samples.push((uv, surface.subs(uv[0], uv[1])));
            }
        }
        Some(sheet)
    }

    fn within(&self, mut uv: Uv) -> Uv {
        for axis in 0..2 {
            if self.bounded[axis] {
                if let Some(period) = self.period[axis] {
                    uv[axis] -= period * ((uv[axis] - self.low[axis]) / period).floor();
                }
                uv[axis] = uv[axis].clamp(self.low[axis], self.high[axis]);
            }
        }
        uv
    }

    fn at(&self, uv: Uv) -> Point3 {
        let [u, v] = self.within(uv);
        self.surface.subs(u, v)
    }

    fn descend(&self, point: Point3, from: Uv) -> (Uv, f64) {
        let mut best = self.within(from);
        let mut distance = self.at(best).distance(point);
        for _ in 0..NEWTON_STEPS {
            let (du, dv) = (self.surface.uder(best[0], best[1]), self.surface.vder(best[0], best[1]));
            let rest = point - self.at(best);
            let (uu, uv, vv, ru, rv) = (du.dot(du), du.dot(dv), dv.dot(dv), du.dot(rest), dv.dot(rest));
            let determinant = uu * vv - uv * uv;
            if determinant <= f64::EPSILON * uu * vv {
                break;
            }
            let step = [(ru * vv - rv * uv) / determinant, (rv * uu - ru * uv) / determinant];
            let better = (0..NEWTON_HALVINGS).find_map(|halving| {
                let share = 0.5_f64.powi(halving as i32);
                let next = self.within([best[0] + step[0] * share, best[1] + step[1] * share]);
                let reached = self.at(next).distance(point);
                (reached < distance).then_some((next, reached))
            });
            let Some((next, reached)) = better else { break };
            let gained = distance - reached;
            (best, distance) = (next, reached);
            if gained < COINCIDENT {
                break;
            }
        }
        (best, distance)
    }

    fn find(&self, point: Point3, hint: Option<Uv>, limit: f64) -> Option<Uv> {
        if self.samples.is_empty() {
            let (u, v) = project(self.surface, point, hint.map(|[u, v]| (u, v)))?;
            return (self.surface.subs(u, v).distance(point) <= limit).then_some([u, v]);
        }
        if let Some((found, _)) = hint.map(|hint| self.descend(point, hint)).filter(|(_, distance)| *distance <= limit / 10.0) {
            return Some(found);
        }
        let mut nearest: Vec<(f64, Uv)> = self.samples.iter().map(|(uv, sample)| (sample.distance2(point), *uv)).collect();
        let tried = NEAREST_TRIED.min(nearest.len() - 1);
        nearest.select_nth_unstable_by(tried, |a, b| a.0.total_cmp(&b.0));
        let (found, distance) = nearest[..tried].iter().map(|(_, uv)| self.descend(point, *uv)).min_by(|a, b| a.1.total_cmp(&b.1))?;
        (distance <= limit).then_some(found)
    }
}

struct Ring {
    corners: Vec<(Uv, Point3)>,
    turns: [i32; 2],
}

fn ring(sheet: &Sheet<'_>, points: &[Point3], limit: f64) -> Option<Ring> {
    let mut corners: Vec<(Uv, Point3)> = Vec::with_capacity(points.len());
    let mut hint = None;
    let near = |mut uv: Uv, last: Uv| {
        for axis in 0..2 {
            if let Some(period) = sheet.period[axis] {
                uv[axis] += period * ((last[axis] - uv[axis]) / period).round();
            }
        }
        uv
    };
    for &point in points {
        let raw = sheet.find(point, hint, limit)?;
        hint = Some(raw);
        corners.push((corners.last().map_or(raw, |&(last, _)| near(raw, last)), point));
    }
    let (first, last) = (corners.first()?.0, corners.last()?.0);
    let back = near(first, last);
    let turns = [0, 1].map(|axis| sheet.period[axis].map_or(0.0, |period| (back[axis] - first[axis]) / period));
    turns.iter().all(|turn| (turn - turn.round()).abs() < WHOLE_TURN).then_some(Ring { corners, turns: turns.map(|turn| turn.round() as i32) })
}

fn area(corners: &[(Uv, Point3)]) -> f64 {
    (0..corners.len()).map(|i| (corners[i].0, corners[(i + 1) % corners.len()].0)).map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum::<f64>() / 2.0
}

fn moved(corners: &[(Uv, Point3)], axis: usize, by: f64) -> Vec<(Uv, Point3)> {
    corners.iter().map(|&(mut uv, point)| {
        uv[axis] += by;
        (uv, point)
    }).collect()
}

fn cut_open(sheet: &Sheet<'_>, mut first: Ring, mut second: Ring, scale: [f64; 2], tolerance: f64) -> Option<Vec<(Uv, Point3)>> {
    let axis = usize::from(first.turns[0] == 0);
    if first.turns[axis].abs() != 1 || first.turns[1 - axis] != 0 || second.turns[1 - axis] != 0 || second.turns[axis].abs() != 1 {
        return None;
    }
    let period = sheet.period[axis]?;
    if second.turns[axis] == first.turns[axis] {
        second.corners.reverse();
    }
    let round = f64::from(first.turns[axis]) * period;
    let turned = |ring: &Ring, turn: usize, round: f64| -> Vec<(Uv, Point3)> { ring.corners[turn..].iter().copied().chain(moved(&ring.corners[..turn], axis, round)).collect() };
    let gap = |a: Uv, b: Uv| {
        let along = (b[axis] - a[axis]) / period;
        ((along - along.round()) * period * scale[axis]).hypot((b[1 - axis] - a[1 - axis]) * scale[1 - axis])
    };
    let pairs = (0..first.corners.len()).flat_map(|i| (0..second.corners.len()).map(move |j| (i, j)));
    let (i, j) = pairs.min_by(|&(a, b), &(c, d)| gap(first.corners[a].0, second.corners[b].0).total_cmp(&gap(first.corners[c].0, second.corners[d].0)))?;
    first.corners = turned(&first, i, round);
    let opened = turned(&second, j, -round);
    let start = first.corners[0];
    let end = start.0[axis] + round;
    let shift = ((end - opened[0].0[axis]) / period).round() * period;
    let opened = moved(&opened, axis, shift);
    let (from, to) = (start.0, { let mut back = opened[0].0; back[axis] -= round; back });
    let length = ((to[0] - from[0]) * scale[0]).hypot((to[1] - from[1]) * scale[1]);
    let mut count = 1;
    let seam = |step: usize, count: usize| [from[0] + (to[0] - from[0]) * step as f64 / count as f64, from[1] + (to[1] - from[1]) * step as f64 / count as f64];
    while length > tolerance * count as f64 && count < 256 && (0..count).any(|step| {
        let middle = seam(2 * step + 1, 2 * count);
        sheet.at(middle).distance(sheet.at(seam(step, count)).midpoint(sheet.at(seam(step + 1, count)))) > tolerance
    }) {
        count *= 2;
    }
    let between: Vec<(Uv, Point3)> = (1..count).map(|step| (seam(step, count), sheet.at(seam(step, count)))).collect();
    let mut outline = first.corners;
    outline.extend(moved(&[start], axis, round));
    outline.extend(moved(&between, axis, round));
    outline.extend(&opened);
    outline.extend(moved(&opened[..1], axis, -round));
    outline.extend(between.iter().rev());
    Some(outline)
}

struct Corner {
    place: PlanePoint<f64>,
    uv: Uv,
    index: usize,
}

impl HasPosition for Corner {
    type Scalar = f64;
    fn position(&self) -> PlanePoint<f64> {
        self.place
    }
}

type Mesh = ConstrainedDelaunayTriangulation<Corner>;

fn inside_faces(mesh: &Mesh) -> Vec<bool> {
    let mut parity: Vec<Option<bool>> = vec![None; mesh.num_all_faces()];
    let outer = mesh.outer_face().fix();
    parity[outer.index()] = Some(false);
    let mut open = Vec::new();
    for edge in mesh.convex_hull() {
        for side in [edge, edge.rev()] {
            if let Some(face) = side.face().as_inner() {
                let slot = &mut parity[face.fix().index()];
                if slot.is_none() {
                    *slot = Some(edge.is_constraint_edge());
                    open.push(face.fix());
                }
            }
        }
    }
    while let Some(face) = open.pop() {
        let here = parity[face.index()].unwrap_or(false);
        for edge in mesh.face(face).adjacent_edges() {
            if let Some(next) = edge.rev().face().as_inner() {
                let slot = &mut parity[next.fix().index()];
                if slot.is_none() {
                    *slot = Some(here != edge.is_constraint_edge());
                    open.push(next.fix());
                }
            }
        }
    }
    parity.into_iter().map(|inside| inside.unwrap_or(false)).collect()
}

fn refine(sheet: &Sheet<'_>, mesh: &mut Mesh, positions: &mut Vec<Point3>, offsets: &[f64], scale: [f64; 2], tolerance: f64) -> Option<()> {
    for _ in 0..REFINE_PASSES {
        let inside = inside_faces(mesh);
        let mut wanted: Vec<(f64, Uv, Vec<usize>)> = Vec::new();
        let given = |corner: &Corner| offsets.get(corner.index).copied().unwrap_or(0.0);
        let mut consider = |uv: Uv, flat: Point3, given: f64, faces: Vec<usize>| {
            let off = sheet.at(uv).distance(flat) - given;
            if off > tolerance {
                wanted.push((off, uv, faces));
            }
        };
        for edge in mesh.undirected_edges().filter(|edge| !edge.is_constraint_edge()) {
            let edge = edge.as_directed();
            let faces: Vec<usize> = [edge.face(), edge.rev().face()].iter().filter_map(|face| face.as_inner()).map(|face| face.fix().index()).collect();
            if !faces.iter().any(|&face| inside[face]) {
                continue;
            }
            let (a, b) = (edge.from(), edge.to());
            let (a, b) = (a.data(), b.data());
            let middle = [(a.uv[0] + b.uv[0]) / 2.0, (a.uv[1] + b.uv[1]) / 2.0];
            consider(middle, positions[a.index].midpoint(positions[b.index]), given(a).max(given(b)), faces);
        }
        for face in mesh.inner_faces().filter(|face| inside[face.fix().index()]) {
            let [a, b, c] = face.vertices();
            let (a, b, c) = (a.data(), b.data(), c.data());
            let middle = [(a.uv[0] + b.uv[0] + c.uv[0]) / 3.0, (a.uv[1] + b.uv[1] + c.uv[1]) / 3.0];
            let flat = Point3::from_vec((positions[a.index].to_vec() + positions[b.index].to_vec() + positions[c.index].to_vec()) / 3.0);
            consider(middle, flat, given(a).max(given(b)).max(given(c)), vec![face.fix().index()]);
        }
        if wanted.is_empty() {
            return Some(());
        }
        wanted.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut used = vec![false; mesh.num_all_faces()];
        for (_, uv, faces) in wanted {
            if faces.iter().any(|&face| used[face]) {
                continue;
            }
            faces.iter().for_each(|&face| used[face] = true);
            positions.push(sheet.at(uv));
            mesh.insert(Corner { place: PlanePoint::new(uv[0] * scale[0], uv[1] * scale[1]), uv, index: positions.len() - 1 }).ok()?;
        }
        if positions.len() > MOST_VERTICES {
            return None;
        }
    }
    Some(())
}

fn mean_speeds(sheet: &Sheet<'_>, rings: &[Ring]) -> Option<[f64; 2]> {
    let (mut sums, mut count) = ([0.0; 2], 0.0);
    for (uv, _) in rings.iter().flat_map(|ring| &ring.corners) {
        let [u, v] = sheet.within(*uv);
        sums[0] += sheet.surface.uder(u, v).magnitude();
        sums[1] += sheet.surface.vder(u, v).magnitude();
        count += 1.0;
    }
    sums.iter().all(|sum| *sum > 0.0 && sum.is_finite()).then(|| sums.map(|sum| sum / count))
}

pub fn sag(surface: &Surface, positions: &[[f64; 3]], triangles: &[[usize; 3]]) -> f64 {
    let Some(sheet) = Sheet::of(surface) else { return 0.0 };
    let place = |index: usize| Point3::from(positions[index]);
    let middles = triangles.iter().flat_map(|&[a, b, c]| [(a, b), (b, c), (c, a)]).map(|(a, b)| place(a).midpoint(place(b)));
    middles.filter_map(|middle| sheet.find(middle, None, f64::MAX).map(|uv| sheet.at(uv).distance(middle))).fold(0.0, f64::max)
}

pub fn trimmed(piece: &Compressed, tolerance: f64, limit: f64) -> Option<Fill> {
    let face = &piece.faces[0];
    let sheet = Sheet::of(&face.surface)?;
    let mut rings = Vec::new();
    for wire in &face.boundaries {
        let mut points = boundary_points(piece, tolerance, wire)?;
        points.dedup_by(|a, b| a.distance(*b) < COINCIDENT);
        if points.len() > 1 && points[0].distance(points[points.len() - 1]) < COINCIDENT {
            points.pop();
        }
        if points.len() < 3 {
            return None;
        }
        rings.push(ring(&sheet, &points, limit)?);
    }
    let scale = mean_speeds(&sheet, &rings)?;
    let (mut round, mut plain): (Vec<Ring>, Vec<Ring>) = rings.into_iter().partition(|ring| ring.turns != [0, 0]);
    let outline = match round.len() {
        0 => {
            let widest = (0..plain.len()).max_by(|&a, &b| area(&plain[a].corners).abs().total_cmp(&area(&plain[b].corners).abs()))?;
            plain.swap_remove(widest).corners
        }
        2 => {
            let second = round.pop()?;
            cut_open(&sheet, round.pop()?, second, scale, tolerance)?
        }
        _ => return None,
    };
    let middle = |corners: &[(Uv, Point3)], axis: usize| {
        let (low, high) = corners.iter().fold((f64::MAX, f64::MIN), |(low, high), (uv, _)| (low.min(uv[axis]), high.max(uv[axis])));
        (low + high) / 2.0
    };
    let mut loops = vec![outline];
    for hole in plain {
        let mut corners = hole.corners;
        for axis in 0..2 {
            if let Some(period) = sheet.period[axis] {
                let by = ((middle(&loops[0], axis) - middle(&corners, axis)) / period).round() * period;
                corners = moved(&corners, axis, by);
            }
        }
        loops.push(corners);
    }
    let mut mesh = Mesh::new();
    let mut positions = Vec::new();
    for corners in &loops {
        let mut handles = Vec::with_capacity(corners.len());
        for &(uv, point) in corners {
            positions.push(point);
            handles.push(mesh.insert(Corner { place: PlanePoint::new(uv[0] * scale[0], uv[1] * scale[1]), uv, index: positions.len() - 1 }).ok()?);
        }
        for i in 0..handles.len() {
            let (from, to) = (handles[i], handles[(i + 1) % handles.len()]);
            if from != to && !mesh.can_add_constraint(from, to) {
                return None;
            }
            if from != to {
                mesh.add_constraint(from, to);
            }
        }
    }
    let offsets: Vec<f64> = loops.iter().flatten().map(|&(uv, point)| sheet.at(uv).distance(point)).collect();
    refine(&sheet, &mut mesh, &mut positions, &offsets, scale, tolerance)?;
    let inside = inside_faces(&mesh);
    let mut triangles = Vec::new();
    let mut outward = 0.0;
    for triangle in mesh.inner_faces().filter(|face| inside[face.fix().index()]) {
        let corners = triangle.vertices().map(|vertex| vertex.data().index);
        let [a, b, c] = corners.map(|index| positions[index]);
        let normal = (b - a).cross(c - a);
        if normal.magnitude() <= FLAT_SHARE * a.distance2(b).max(b.distance2(c)).max(c.distance2(a)) {
            continue;
        }
        let uvs = triangle.vertices().map(|vertex| vertex.data().uv);
        let [u, v] = sheet.within([(uvs[0][0] + uvs[1][0] + uvs[2][0]) / 3.0, (uvs[0][1] + uvs[1][1] + uvs[2][1]) / 3.0]);
        outward += normal.dot(face.surface.normal(u, v));
        triangles.push(corners);
    }
    if (outward < 0.0) == face.orientation {
        triangles.iter_mut().for_each(|corners| corners.swap(1, 2));
    }
    (!triangles.is_empty()).then(|| Fill { positions: positions.iter().map(|p| [p.x, p.y, p.z]).collect(), triangles })
}
