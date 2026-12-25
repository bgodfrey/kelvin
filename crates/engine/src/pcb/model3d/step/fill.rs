use std::collections::HashMap;

use truck_meshalgo::prelude::*;
use truck_stepio::r#in::alias::{ElementarySurface, Surface};

use super::{boundary_points, project, Compressed};
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;

const UNITS_PER_MM: f64 = 1e5;
const COINCIDENT: f64 = 1e-9;
const SPHERE_STACKS: usize = 12;
const SPHERE_SLICES: usize = 24;
const SMALLEST_NORMAL: f64 = 1e-12;
const SURFACE_NORMAL_FLOOR: f64 = 0.5;

pub struct Fill {
    pub positions: Vec<[f64; 3]>,
    pub triangles: Vec<[usize; 3]>,
}

fn newell(points: &[Point3]) -> Option<Vector3> {
    let mut normal = Vector3::new(0.0, 0.0, 0.0);
    for (i, p) in points.iter().enumerate() {
        let q = points[(i + 1) % points.len()];
        normal.x += (p.y - q.y) * (p.z + q.z);
        normal.y += (p.z - q.z) * (p.x + q.x);
        normal.z += (p.x - q.x) * (p.y + q.y);
    }
    (normal.magnitude() > SMALLEST_NORMAL).then(|| normal.normalize())
}

fn outward_sign(piece: &Compressed, points: &[Point3], normal: Vector3) -> f64 {
    let face = &piece.faces[0];
    let side = if face.orientation { 1.0 } else { -1.0 };
    let mut hint = None;
    for &point in points {
        let Some((u, v)) = project(&face.surface, point, hint) else { continue };
        hint = Some((u, v));
        let surface_normal = face.surface.normal(u, v);
        if surface_normal.magnitude() > SURFACE_NORMAL_FLOOR {
            return side * surface_normal.dot(normal).signum();
        }
    }
    side
}

pub fn fill(piece: &Compressed, tolerance: f64) -> Option<Fill> {
    let face = &piece.faces[0];
    let [wire] = face.boundaries.as_slice() else { return None };
    let mut points = boundary_points(piece, tolerance, wire)?;
    points.dedup_by(|a, b| a.distance(*b) < COINCIDENT);
    if points.len() > 1 && points[0].distance(points[points.len() - 1]) < COINCIDENT {
        points.pop();
    }
    if points.len() < 3 {
        return None;
    }
    let normal = newell(&points)?;
    let centre = points.iter().fold(Vector3::new(0.0, 0.0, 0.0), |sum, p| sum + p.to_vec()) / points.len() as f64;
    if points.iter().any(|p| (p.to_vec() - centre).dot(normal).abs() > tolerance) {
        return None;
    }
    let outward = outward_sign(piece, &points, normal);
    let spare = if normal.x.abs() < 0.9 { Vector3::unit_x() } else { Vector3::unit_y() };
    let first_axis = normal.cross(spare).normalize();
    let second_axis = normal.cross(first_axis);
    let flat = |p: Point3| {
        let offset = p.to_vec() - centre;
        V2::new((offset.dot(first_axis) * UNITS_PER_MM).round() as i32, (offset.dot(second_axis) * UNITS_PER_MM).round() as i32)
    };
    let corners: Vec<V2> = points.iter().map(|&p| flat(p)).collect();
    let mut set = ShapePolySet::new();
    set.add_outline(&ShapeLineChain::from_points(&corners, true));
    set.cache_triangulation(false, false);
    let mut positions: Vec<[f64; 3]> = points.iter().map(|p| [p.x, p.y, p.z]).collect();
    let mut known: HashMap<V2, usize> = HashMap::new();
    for (index, &corner) in corners.iter().enumerate() {
        known.entry(corner).or_insert(index);
    }
    let mut vertex = |corner: V2| {
        *known.entry(corner).or_insert_with(|| {
            let lifted = centre + first_axis * (f64::from(corner.x) / UNITS_PER_MM) + second_axis * (f64::from(corner.y) / UNITS_PER_MM);
            positions.push([lifted.x, lifted.y, lifted.z]);
            positions.len() - 1
        })
    };
    let mut triangles = Vec::new();
    for polygon in 0..set.triangulated_poly_count() {
        let triangulated = set.triangulated_polygon(polygon as i32);
        for index in 0..triangulated.get_triangle_count() {
            let (a, b, c) = triangulated.get_triangle(index);
            let area = (i64::from(b.x) - i64::from(a.x)) * (i64::from(c.y) - i64::from(a.y)) - (i64::from(b.y) - i64::from(a.y)) * (i64::from(c.x) - i64::from(a.x));
            if area == 0 {
                continue;
            }
            let (a, b, c) = (vertex(a), vertex(b), vertex(c));
            triangles.push(if (area > 0) == (outward > 0.0) { [a, b, c] } else { [a, c, b] });
        }
    }
    (!triangles.is_empty()).then_some(Fill { positions, triangles })
}

pub fn whole_sphere(piece: &Compressed) -> Option<Fill> {
    let face = piece.faces.first()?;
    let Surface::ElementarySurface(kind) = &face.surface else { return None };
    let ElementarySurface::Sphere(sphere) = &**kind else { return None };
    if face.boundaries.iter().any(|wire| !wire.is_empty()) {
        return None;
    }
    let ((u_low, u_high), (v_low, v_high)) = sphere.try_range_tuple().0.zip(sphere.try_range_tuple().1)?;
    let at = |i: usize, j: usize| {
        let u = u_low + (u_high - u_low) * i as f64 / SPHERE_STACKS as f64;
        let v = v_low + (v_high - v_low) * j as f64 / SPHERE_SLICES as f64;
        sphere.subs(u, v)
    };
    let centre = sphere.transform().transform_point(Point3::origin());
    let positions: Vec<[f64; 3]> = (0..=SPHERE_STACKS).flat_map(|i| (0..=SPHERE_SLICES).map(move |j| (i, j))).map(|(i, j)| at(i, j).into()).collect();
    let row = SPHERE_SLICES + 1;
    let triangles = (0..SPHERE_STACKS)
        .flat_map(|i| (0..SPHERE_SLICES).map(move |j| i * row + j))
        .flat_map(|a| [[a, a + row, a + row + 1], [a, a + row + 1, a + 1]])
        .filter_map(|mut triangle| {
            let [a, b, c] = triangle.map(|index| Point3::from(positions[index]));
            let normal = (b - a).cross(c - a);
            if normal.magnitude() < SMALLEST_NORMAL {
                return None;
            }
            if (normal.dot(a - centre) < 0.0) == (face.orientation == sphere.orientation()) {
                triangle.swap(1, 2);
            }
            Some(triangle)
        })
        .collect();
    Some(Fill { positions, triangles })
}
