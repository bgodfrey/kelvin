use std::collections::BTreeMap;

use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::vector2d::V2;
use crate::geom::vector3::Vector3D;
use crate::pcb::layer::DWGS_USER;

use super::fold::{Folded, Place};
use super::layout::{Finding, Layout};
use super::{RigidFlex, Side};

type Point = [f64; 3];

const TOLERANCE_MM: f64 = 0.000001;

struct Prism {
    points: [Point; 6],
    low: Point,
    high: Point,
    at: V2,
}

fn edge(a: Point, b: Point) -> Vector3D {
    Vector3D::new(b[0] - a[0], b[1] - a[1], b[2] - a[2])
}

impl Prism {
    fn new(corners: [V2; 3], bottom: f64, top: f64, place: &impl Fn(V2) -> Place) -> Self {
        let mut points = [[0.0; 3]; 6];
        for (index, point) in corners.into_iter().enumerate() {
            let frame = place(point);
            for (offset, height) in [(0, bottom), (3, top)] {
                points[index + offset] = frame.world(f64::from(point.x) / 1e6, -f64::from(point.y) / 1e6, height / 1e6);
            }
        }
        let low = std::array::from_fn(|i| points.iter().map(|p| p[i]).fold(f64::INFINITY, f64::min));
        let high = std::array::from_fn(|i| points.iter().map(|p| p[i]).fold(f64::NEG_INFINITY, f64::max));
        Prism { points, low, high, at: corners[0] }
    }

    fn extent(&self, axis: Vector3D) -> (f64, f64) {
        self.points.iter().map(|p| axis.x * p[0] + axis.y * p[1] + axis.z * p[2])
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)))
    }

    fn edges(&self) -> [Vector3D; 9] {
        [(0, 1), (1, 2), (2, 0), (3, 4), (4, 5), (5, 3), (0, 3), (1, 4), (2, 5)].map(|(a, b)| edge(self.points[a], self.points[b]))
    }

    fn normals(&self) -> impl Iterator<Item = Vector3D> + '_ {
        [(0, 1, 2), (3, 4, 5), (0, 1, 4), (0, 4, 3), (1, 2, 5), (1, 5, 4), (2, 0, 3), (2, 3, 5)].into_iter().map(|(a, b, c)| {
            edge(self.points[a], self.points[b]).cross(edge(self.points[a], self.points[c]))
        })
    }

    fn separation(&self, other: &Prism, clearance: f64) -> Option<f64> {
        let mut apart = f64::NEG_INFINITY;
        let right = other.edges();
        let cross = self.edges().into_iter().flat_map(|a| right.into_iter().map(move |b| a.cross(b)));
        for axis in self.normals().chain(other.normals()).chain(cross) {
            let length = axis.euclidean_norm();
            if length < 1e-14 {
                continue;
            }
            let (a, b) = self.extent(axis);
            let (c, d) = other.extent(axis);
            apart = apart.max((a - d).max(c - b) / length);
            if apart + TOLERANCE_MM >= clearance {
                return None;
            }
        }
        apart.is_finite().then_some(apart)
    }
}

struct Body {
    panels: Vec<usize>,
    name: String,
    solids: Vec<Prism>,
}

impl Body {
    fn add(&mut self, mut polygon: ShapePolySet, bottom: f64, top: f64, place: impl Fn(V2) -> Place) {
        if polygon.outline_count() == 0 || bottom >= top {
            return;
        }
        polygon.cache_triangulation(false, false);
        for i in 0..polygon.triangulated_poly_count() {
            let mesh = polygon.triangulated_polygon(i as i32);
            for j in 0..mesh.get_triangle_count() {
                let (a, b, c) = mesh.get_triangle(j);
                self.solids.push(Prism::new([a, b, c], bottom, top, &place));
            }
        }
    }
}

fn bodies(flex: &RigidFlex, layout: &Layout, folded: &Folded) -> Vec<Body> {
    let mut bodies = Vec::new();
    for (index, piece) in folded.pieces.iter().enumerate() {
        let mut body = Body { panels: vec![index], name: format!("panel {}", index + 1), solids: Vec::new() };
        let mut rest = piece.polygon.clone_drop_triangulation();
        let mut add = |poly: ShapePolySet, bottom: f64, top: f64| {
            for patch in &layout.patches {
                let mut overlap = poly.clone_drop_triangulation();
                overlap.boolean_intersection(&patch.polygon);
                let stiffener = &flex.stiffeners[patch.stiffener];
                let height = f64::from(stiffener.thickness) + f64::from(stiffener.adhesive);
                let (from, to) = match stiffener.side {
                    Side::Top => (top, top + height),
                    Side::Bottom => (bottom - height, bottom),
                };
                body.add(overlap, from, to, |_| piece.place);
            }
            body.add(poly, bottom, top, |_| piece.place);
        };
        for area in &layout.areas {
            let mut region = rest.clone_drop_triangulation();
            region.boolean_intersection(&area.polygon);
            rest.boolean_subtract(&area.polygon);
            add(region, area.stack.bottom(), area.stack.top());
        }
        add(rest, layout.base.bottom(), layout.base.top());
        bodies.push(body);
    }
    for curl in &folded.curls {
        let band = &layout.bands[curl.band];
        let stack = &layout.areas[band.area].stack;
        let mut body = Body { panels: curl.sides.clone(), name: band.name.clone(), solids: Vec::new() };
        for strip in curl.strips(3.0) {
            body.add(strip, stack.bottom(), stack.top(), |p| curl.place_at(p));
        }
        bodies.push(body);
    }
    bodies
}

pub(crate) fn check(flex: &RigidFlex, layout: &Layout, folded: &Folded) -> Vec<Finding> {
    if folded.curls.is_empty() || !folded.problems.is_empty() {
        return Vec::new();
    }
    let limit = f64::from(flex.folded_clearance) / 1e6;
    let bodies = bodies(flex, layout, folded);
    let mut solids: Vec<_> = bodies.iter().enumerate().flat_map(|(i, body)| body.solids.iter().map(move |prism| (i, prism))).collect();
    solids.sort_unstable_by(|a, b| a.1.low[0].total_cmp(&b.1.low[0]));
    let mut hits = BTreeMap::new();
    for (index, &(i, a)) in solids.iter().enumerate() {
        for &(j, b) in &solids[index + 1..] {
            if b.low[0] >= a.high[0] + limit {
                break;
            }
            if i == j || bodies[i].panels.iter().any(|panel| bodies[j].panels.contains(panel)) {
                continue;
            }
            if (1..3).any(|axis| b.low[axis] >= a.high[axis] + limit || a.low[axis] >= b.high[axis] + limit) {
                continue;
            }
            let key = (i.min(j), i.max(j));
            if hits.get(&key).is_some_and(|&(collision, _)| collision) {
                continue;
            }
            if let Some(distance) = a.separation(b, limit) {
                hits.insert(key, (distance < -TOLERANCE_MM, a.at));
            }
        }
    }
    hits.into_iter().map(|((i, j), (collision, at))| {
        let left = &bodies[i].name;
        let right = &bodies[j].name;
        if collision {
            Finding::error(format!("Folded board collision between {left} and {right}."), at, vec![], DWGS_USER)
        } else {
            Finding::warning(format!("Check the folded gap between {left} and {right}. It may be below {limit:.3} mm."), at, vec![], DWGS_USER)
        }
    }).collect()
}
