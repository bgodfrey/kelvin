use std::collections::HashMap;

use truck_meshalgo::prelude::*;
use truck_stepio::r#in::alias::{ElementarySurface, Surface};

use super::fill::Fill;
use super::{boundary_points, project, Compressed};
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;

const SLABS_PER_PERIOD: f64 = 24.0;
const V_CELLS_PER_PERIOD: f64 = 48.0;
const U_UNITS: f64 = 1e6;
const V_UNITS: f64 = 1e5;
const PERIODIC_V_UNITS: f64 = 1e7;
const AREA_AGREEMENT: f64 = 0.02;
const COINCIDENT: f64 = 1e-9;
const DOMAIN_U_CELLS: f64 = 8.0;
const DOMAIN_V_CELLS: f64 = 48.0;
const SHEET_CELLS: f64 = 256.0;
const SHEET_PROBES: usize = 5;
const SHEET_SHARE: f64 = 0.3;
const CLOSURE: f64 = 1e-3;
const UNDIVIDED: f64 = 1e6;
const FULL_TURN_SLACK: f64 = 1e-9;

type Uv = (f64, f64);

pub fn straight_in_v(surface: &Surface) -> bool {
    matches!(surface, Surface::ElementarySurface(kind) if matches!(**kind, ElementarySurface::CylindricalSurface(_) | ElementarySurface::ConicalSurface(_)))
}

fn closed_revolution(surface: &Surface) -> bool {
    matches!(surface, Surface::SweptCurve(_)) && surface.u_period().is_some() && surface.v_period().is_some()
}

pub fn round_in_v(surface: &Surface) -> bool {
    matches!(surface, Surface::ElementarySurface(kind) if matches!(**kind, ElementarySurface::ToroidalSurface(_))) || closed_revolution(surface)
}

fn unwrapped(surface: &Surface, points: &[Point3], period: f64, v_period: Option<f64>, limit: f64) -> Option<Vec<Uv>> {
    let mut parameters: Vec<Uv> = Vec::with_capacity(points.len());
    let mut hint = None;
    for &point in points {
        let (raw, raw_v) = project(surface, point, hint)?;
        if surface.subs(raw, raw_v).distance(point) > limit {
            return None;
        }
        hint = Some((raw, raw_v));
        let u = parameters.last().map_or(raw, |&(previous, _)| raw + period * ((previous - raw) / period).round());
        let v = match (v_period, parameters.last()) {
            (Some(round), Some(&(_, previous))) => raw_v + round * ((previous - raw_v) / round).round(),
            _ => raw_v,
        };
        parameters.push((u, v));
    }
    let (first, last) = (parameters.first()?, parameters.last()?);
    let turns = (first.0 - last.0) / period;
    let v_closed = v_period.is_none_or(|round| ((first.1 - last.1) / round).round() == 0.0);
    (v_closed && (turns - turns.round()).abs() * period < CLOSURE).then_some(parameters)
}

fn signed_area(polygon: &[Uv]) -> f64 {
    (0..polygon.len())
        .map(|i| {
            let (a, b) = (polygon[i], polygon[(i + 1) % polygon.len()]);
            a.0 * b.1 - b.0 * a.1
        })
        .sum::<f64>()
        / 2.0
}

fn crossing(a: Uv, b: Uv, edge: f64) -> Uv {
    (edge, a.1 + (b.1 - a.1) * (edge - a.0) / (b.0 - a.0))
}

fn clip(polygon: &[Uv], edge: f64, keep_above: bool) -> Vec<Uv> {
    let inside = |p: Uv| if keep_above { p.0 >= edge } else { p.0 <= edge };
    let mut clipped = Vec::new();
    for i in 0..polygon.len() {
        let (a, b) = (polygon[i], polygon[(i + 1) % polygon.len()]);
        match (inside(a), inside(b)) {
            (true, true) => clipped.push(b),
            (true, false) => clipped.push(crossing(a, b, edge)),
            (false, true) => {
                clipped.push(crossing(a, b, edge));
                clipped.push(b);
            }
            (false, false) => {}
        }
    }
    clipped
}

fn v_cells(strip: &[Uv], slab: f64) -> Vec<Vec<Uv>> {
    let swapped: Vec<Uv> = strip.iter().map(|&(u, v)| (v, u)).collect();
    let (low, high) = swapped.iter().fold((f64::MAX, f64::MIN), |(low, high), p| (low.min(p.0), high.max(p.0)));
    (((low / slab).floor() as i64)..((high / slab).ceil() as i64))
        .map(|index| {
            let (start, end) = (index as f64 * slab, (index + 1) as f64 * slab);
            clip(&clip(&swapped, start, true), end, false).into_iter().map(|(v, u)| (u, v)).collect::<Vec<Uv>>()
        })
        .filter(|cell| cell.len() >= 3)
        .collect()
}

fn grid(parameter: Uv, v_units: f64) -> V2 {
    V2::new((parameter.0 * U_UNITS).round() as i32, (parameter.1 * v_units).round() as i32)
}

struct Parameters {
    polygon: Vec<Uv>,
    u_slab: f64,
    v_slab: Option<f64>,
}

fn parameter_polygon(piece: &Compressed, tolerance: f64, limit: f64) -> Option<Parameters> {
    let face = &piece.faces[0];
    let surface = &face.surface;
    let turned = straight_in_v(surface) && surface.u_period().is_none();
    let period = if turned { UNDIVIDED } else { surface.u_period().filter(|_| straight_in_v(surface) || round_in_v(surface))? };
    let v_period = surface.v_period().filter(|_| turned || round_in_v(surface));
    let [wire] = face.boundaries.as_slice() else { return None };
    let mut points = boundary_points(piece, tolerance, wire)?;
    points.dedup_by(|a, b| a.distance(*b) < COINCIDENT);
    if points.len() < 3 {
        return None;
    }
    let looped: Vec<Point3> = points.iter().chain(points.first()).copied().collect();
    let closed = unwrapped(surface, &looped, period, v_period, limit).filter(|polygon| (polygon[0].0 - polygon[polygon.len() - 1].0).abs() < CLOSURE).map(|mut polygon| {
        polygon.pop();
        polygon
    });
    let polygon = closed.or_else(|| unwrapped(surface, &points, period, v_period, limit))?;
    let v_cells = if turned { SLABS_PER_PERIOD } else { V_CELLS_PER_PERIOD };
    Some(Parameters { polygon, u_slab: period / SLABS_PER_PERIOD, v_slab: v_period.map(|round| round / v_cells) })
}

fn domain_polygon(piece: &Compressed, tolerance: f64) -> Option<Parameters> {
    let face = &piece.faces[0];
    let surface = &face.surface;
    if !matches!(surface, Surface::BSplineSurface(_) | Surface::NurbsSurface(_)) {
        return None;
    }
    let (Some(u_range), Some(v_range)) = surface.try_range_tuple() else { return None };
    let [wire] = face.boundaries.as_slice() else { return None };
    let mut points = boundary_points(piece, tolerance, wire)?;
    points.dedup_by(|a, b| a.distance(*b) < COINCIDENT);
    if points.len() < 3 {
        return None;
    }
    let mut polygon: Vec<Uv> = Vec::with_capacity(points.len());
    let mut hint = None;
    for point in points {
        let (u, v) = project(surface, point, hint)?;
        hint = Some((u, v));
        let corner = (u.clamp(u_range.0, u_range.1), v.clamp(v_range.0, v_range.1));
        if polygon.last().is_none_or(|&last| last != corner) {
            polygon.push(corner);
        }
    }
    (polygon.len() >= 3).then_some(Parameters {
        polygon,
        u_slab: (u_range.1 - u_range.0) / DOMAIN_U_CELLS,
        v_slab: Some((v_range.1 - v_range.0) / DOMAIN_V_CELLS),
    })
}

fn cells_across(tolerance: f64, at: impl Fn(f64, f64) -> Point3) -> f64 {
    let mut cells = 2.0;
    while cells < SHEET_CELLS && (0..SHEET_PROBES * cells as usize).any(|i| {
        let (start, other) = ((i / SHEET_PROBES) as f64, (i % SHEET_PROBES) as f64 / (SHEET_PROBES - 1) as f64);
        at((start + 0.5) / cells, other).distance(at(start / cells, other).midpoint(at((start + 1.0) / cells, other))) > tolerance
    }) {
        cells *= 2.0;
    }
    cells
}

pub fn unroll_sheet(piece: &Compressed, tolerance: f64) -> Option<Fill> {
    let surface = &piece.faces[0].surface;
    let parameters = domain_polygon(piece, tolerance)?;
    let (Some((u0, u1)), Some((v0, v1))) = surface.try_range_tuple() else { return None };
    if signed_area(&parameters.polygon).abs() < SHEET_SHARE * (u1 - u0) * (v1 - v0) {
        return None;
    }
    let point = |u: f64, v: f64| surface.subs(u0 + (u1 - u0) * u, v0 + (v1 - v0) * v);
    let u_slab = (u1 - u0) / cells_across(tolerance, point);
    let v_slab = Some((v1 - v0) / cells_across(tolerance, |v, u| point(u, v)));
    unrolled(piece, Parameters { u_slab, v_slab, ..parameters })
}

fn u_span(polygon: &[Uv]) -> f64 {
    let (low, high) = polygon.iter().fold((f64::MAX, f64::MIN), |(low, high), p| (low.min(p.0), high.max(p.0)));
    high - low
}

pub fn winds_round(piece: &Compressed, tolerance: f64, limit: f64) -> bool {
    let surface = &piece.faces[0].surface;
    let closed = closed_revolution(surface);
    (straight_in_v(surface) || closed)
        && parameter_polygon(piece, tolerance, limit).is_some_and(|parameters| {
            let (span, full_turn) = (u_span(&parameters.polygon), parameters.u_slab * SLABS_PER_PERIOD);
            if closed { span >= full_turn * (1.0 - FULL_TURN_SLACK) } else { span > full_turn }
        })
}

pub fn unroll(piece: &Compressed, tolerance: f64, limit: f64) -> Option<Fill> {
    unrolled(piece, parameter_polygon(piece, tolerance, limit).or_else(|| domain_polygon(piece, tolerance))?)
}

fn unrolled(piece: &Compressed, Parameters { polygon, u_slab: slab, v_slab }: Parameters) -> Option<Fill> {
    let face = &piece.faces[0];
    let surface = &face.surface;
    let area = signed_area(&polygon).abs();
    let (low, high) = polygon.iter().fold((f64::MAX, f64::MIN), |(low, high), p| (low.min(p.0), high.max(p.0)));
    let v_reach = polygon.iter().fold(0.0_f64, |reach, p| reach.max(p.1.abs()));
    let v_units = if v_slab.is_some() && v_reach * PERIODIC_V_UNITS < f64::from(i32::MAX) / 2.0 { PERIODIC_V_UNITS } else { V_UNITS };
    let side = if face.orientation { 1.0 } else { -1.0 };
    let mut positions: Vec<[f64; 3]> = Vec::new();
    let mut triangles: Vec<[usize; 3]> = Vec::new();
    let mut known: HashMap<V2, usize> = HashMap::new();
    let mut covered = 0.0;
    let mut cells: Vec<Vec<Uv>> = Vec::new();
    for index in (low / slab).floor() as i64..(high / slab).ceil() as i64 {
        let (start, end) = (index as f64 * slab, (index + 1) as f64 * slab);
        let strip = clip(&clip(&polygon, start, true), end, false);
        if strip.len() < 3 {
            continue;
        }
        match v_slab {
            None => cells.push(strip),
            Some(v_slab) => cells.extend(v_cells(&strip, v_slab)),
        }
    }
    for piece_polygon in cells {
        let corners: Vec<V2> = piece_polygon.iter().map(|&p| grid(p, v_units)).collect();
        let mut set = ShapePolySet::new();
        set.add_outline(&ShapeLineChain::from_points(&corners, true));
        set.cache_triangulation(false, false);
        for polygon_index in 0..set.triangulated_poly_count() {
            let triangulated = set.triangulated_polygon(polygon_index as i32);
            for triangle in 0..triangulated.get_triangle_count() {
                let (a, b, c) = triangulated.get_triangle(triangle);
                let doubled = (i64::from(b.x) - i64::from(a.x)) * (i64::from(c.y) - i64::from(a.y)) - (i64::from(b.y) - i64::from(a.y)) * (i64::from(c.x) - i64::from(a.x));
                if doubled == 0 {
                    continue;
                }
                covered += (doubled as f64).abs() / 2.0 / (U_UNITS * v_units);
                let mut vertex = |corner: V2| {
                    *known.entry(corner).or_insert_with(|| {
                        let lifted = surface.subs(f64::from(corner.x) / U_UNITS, f64::from(corner.y) / v_units);
                        positions.push([lifted.x, lifted.y, lifted.z]);
                        positions.len() - 1
                    })
                };
                let (u, v) = (f64::from(a.x + b.x + c.x) / 3.0 / U_UNITS, f64::from(a.y + b.y + c.y) / 3.0 / v_units);
                let (a, b, c) = (vertex(a), vertex(b), vertex(c));
                let [pa, pb, pc] = [a, b, c].map(|i| Point3::new(positions[i][0], positions[i][1], positions[i][2]));
                let outward = side * (pb - pa).cross(pc - pa).dot(surface.normal(u, v));
                triangles.push(if outward >= 0.0 { [a, b, c] } else { [a, c, b] });
            }
        }
    }
    ((covered - area).abs() <= area * AREA_AGREEMENT && !triangles.is_empty()).then_some(Fill { positions, triangles })
}
